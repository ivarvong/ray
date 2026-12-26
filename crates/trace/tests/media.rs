//! Light through fog and the like, held against what is known of it.

use spectra::*;
use std::f64::consts::PI;
use std::sync::Arc;
use trace::basic::*;
use trace::medium::*;
use trace::*;

fn flat(v: f64) -> Curve {
    Arc::new(v)
}
/// A curve that is far from even: `1` at 550 nm and four times that at 400.
struct Steep(f64);
impl SpectralFn for Steep {
    fn at(&self, nm: f64) -> f64 {
        self.0 * (550.0 / nm).powi(4)
    }
}
fn steep(v: f64) -> Curve {
    Arc::new(Steep(v))
}

fn object(shape: impl Shape + 'static, material: impl Material + 'static) -> Object {
    Object { shape: Arc::new(shape), material: Arc::new(material) }
}
fn ball(center: Vec3, radius: f64, material: impl Material + 'static) -> Object {
    object(Sphere { center, radius }, material)
}
fn haze(scatter: Curve, absorb: Curve, lean: f64) -> Arc<dyn Medium> {
    Arc::new(Haze { scatter, absorb, glow: None, lean })
}
fn loose(m: Arc<dyn Medium>) -> Loose {
    Loose(m)
}
/// All in the middle of a box: thickest in the middle, and gone at the walls.
fn grid(low: Vec3, high: Vec3, n: usize, f: impl Fn(Vec3) -> f64) -> Arc<dyn Density> {
    let at = |i: usize, k: usize| k as f64 + 0.0 * i as f64;
    let values = (0..n * n * n)
        .map(|i| {
            let g = [i % n, i / n % n, i / n / n];
            let u = |k: usize| at(i, g[k]) / (n - 1) as f64;
            let d = high - low;
            f(low + vec3(d.x * u(0), d.y * u(1), d.z * u(2))) as f32
        })
        .collect();
    Arc::new(Grid::new(low, high, [n; 3], values).expect("a sound grid"))
}

const O: Vec3 = vec3(0.0, 0.0, 0.0);
fn spot(eye: Vec3, target: Vec3) -> Pinhole {
    Pinhole::look_at(eye, target, vec3(0.0, 1.0, 0.0), 0.01, 1.0)
}

/// Mean X, Y, Z of one ray's light, and their errors.
fn look(w: &World, cam: &Pinhole, samples: u32) -> [(f64, f64); 3] {
    const RUNS: u64 = 32;
    let runs: Vec<[f32; 3]> = (0..RUNS)
        .map(|seed| {
            let s = Settings {
                width: 1,
                height: 1,
                samples: samples / RUNS as u32,
                seed,
                max_depth: 64,
                ..Settings::default()
            };
            let i = render(w, cam, &s);
            assert_eq!(i.stats.broken, 0);
            i.frame.xyz[0]
        })
        .collect();
    std::array::from_fn(|c| {
        let n = RUNS as f64;
        let mean = runs.iter().map(|r| r[c] as f64).sum::<f64>() / n;
        let var = runs.iter().map(|r| (r[c] as f64 - mean).powi(2)).sum::<f64>() / (n - 1.0) / n;
        (mean, var.sqrt())
    })
}
/// X, Y, Z of a spectrum that is known.
fn known(f: impl Fn(f64) -> f64) -> [f64; 3] {
    const N: usize = 4096;
    let mut sum = [0.0; 3];
    for i in 0..N {
        let l = Wavelengths::sample((i as f64 + 0.5) / N as f64);
        let v = l.to_xyz(Spectrum(l.0.map(&f)));
        for c in 0..3 {
            sum[c] += v[c] / N as f64;
        }
    }
    sum
}
#[track_caller]
fn expect(got: [(f64, f64); 3], truth: [f64; 3], within: f64) {
    for c in 0..3 {
        let ((v, e), t) = (got[c], truth[c]);
        println!(
            "{} got {v:.6} ± {e:.6}, true {t:.6}: {:+.3}% ± {:.3}%",
            ["X", "Y", "Z"][c],
            100.0 * (v / t - 1.0),
            100.0 * e / t
        );
        assert!((v - t).abs() < 4.0 * e + 1e-5 * t.abs(), "channel {c}: {v} ± {e}, not {t}");
        assert!(e < within * t.abs(), "channel {c}: ± {e} says little about {t}");
    }
}
#[track_caller]
fn agree(a: [(f64, f64); 3], b: [(f64, f64); 3], within: f64) {
    for c in 0..3 {
        let e = a[c].1.hypot(b[c].1);
        println!(
            "{} {:.6} against {:.6}: {:+.3}% ± {:.3}%",
            ["X", "Y", "Z"][c],
            a[c].0,
            b[c].0,
            100.0 * (a[c].0 / b[c].0 - 1.0),
            100.0 * e / b[c].0
        );
        assert!((a[c].0 - b[c].0).abs() < 4.0 * e, "channel {c}: {:?} and {:?}", a[c], b[c]);
        assert!(e < within * b[c].0, "channel {c}: ± {e} says little about {}", b[c].0);
    }
}

/// A sky that is dark but for a round sun `half` radians wide each way.
struct Sun {
    to: Vec3,
    half: f64,
    radiance: f64,
}
impl Environment for Sun {
    fn radiance(&self, ray: &Ray, _: &Wavelengths) -> Spectrum {
        if ray.dir.dot(self.to) >= self.half.cos() {
            Spectrum::ONE * self.radiance
        } else {
            Spectrum::ZERO
        }
    }
    fn sample(&self, _: Vec3, _: f64, rng: &mut Rng) -> Option<(Vec3, f64)> {
        let [u, v] = rng.pair();
        let (cap, (a, b)) = (1.0 - self.half.cos(), self.to.tangents());
        let cos = 1.0 - u * cap * (1.0 - 1e-9);
        let (sin, phi) = ((1.0 - cos * cos).sqrt(), 2.0 * PI * v);
        Some((
            (a * (sin * phi.cos()) + b * (sin * phi.sin()) + self.to * cos).normalized(),
            1.0 / (2.0 * PI * cap),
        ))
    }
    fn pdf(&self, _: Vec3, dir: Vec3, _: f64) -> f64 {
        if dir.dot(self.to) >= self.half.cos() {
            1.0 / (2.0 * PI * (1.0 - self.half.cos()))
        } else {
            0.0
        }
    }
}

#[test]
fn light_through_it_falls_off_as_beer_says() {
    let cam = spot(vec3(0.0, 0.0, 5.0), O);
    for grey in [true, false] {
        let absorb = || if grey { flat(0.9) } else { steep(0.9) };
        let w = World::new(
            vec![ball(O, 1.0, loose(haze(flat(0.0), absorb(), 0.0)))],
            Arc::new(EvenSky(flat(1.0))),
        );
        expect(look(&w, &cam, 1 << 16), known(|nm| (-2.0 * absorb().at(nm)).exp()), 0.01);
        // The same as a grid, twice as thick in the middle and none at the ends.
        let tent = |p: Vec3| (2.0 - 2.0 * p.z.abs()).max(0.0);
        let d = Drift {
            of: haze(flat(0.0), absorb(), 0.0),
            density: grid(vec3(-1.0, -1.0, -1.0), vec3(1.0, 1.0, 1.0), 33, tent),
        };
        let w = World::new(vec![ball(O, 3.0, loose(Arc::new(d)))], Arc::new(EvenSky(flat(1.0))));
        expect(look(&w, &cam, 1 << 18), known(|nm| (-2.0 * absorb().at(nm)).exp()), 0.01);
    }
}

/// Between two planes, light that turned once has a formula (Chandrasekhar 1950).
/// It turns so little and is lost so much that twice hardly matters.
#[test]
fn sun_on_a_thin_layer_by_the_textbook() {
    let (s, a, thick, lean) = (2e-6, 1.3, 0.8, 0.6);
    for (degrees, side) in [(20.0f64, 1.0), (65.0, 1.0), (40.0, -1.0)] {
        let sun = Sun {
            to: vec3(degrees.to_radians().sin(), 0.0, side * degrees.to_radians().cos()),
            half: 0.004,
            radiance: 1e5,
        };
        let flux = sun.radiance * PI * (sun.half.sin()).powi(2);
        let (mu, k) = (degrees.to_radians().cos(), s + a);
        // Seen straight down from above; the sun is above, or below and shines through.
        let phase = trace::medium::lean(lean, -sun.to.z);
        let seen = if side > 0.0 {
            mu / (mu + 1.0) * (1.0 - (-k * thick * (1.0 / mu + 1.0)).exp())
        } else {
            mu / (1.0 - mu) * ((-k * thick).exp() - (-k * thick / mu).exp())
        };
        let truth = s / k * flux * phase * seen;
        let wide = 1000.0;
        let slab = mesh_box(vec3(-wide, -wide, 0.0), vec3(wide, wide, thick));
        let w = World::new(vec![object(slab, loose(haze(flat(s), flat(a), lean)))], Arc::new(sun));
        expect(look(&w, &spot(vec3(0.0, 0.0, 5.0), O), 1 << 21), known(|_| truth), 0.02);
    }
}

fn mesh_box(low: Vec3, high: Vec3) -> Mesh {
    let p: Vec<Vec3> = (0..8)
        .map(|i| {
            vec3(
                if i & 1 == 0 { low.x } else { high.x },
                if i & 2 == 0 { low.y } else { high.y },
                if i & 4 == 0 { low.z } else { high.z },
            )
        })
        .collect();
    let triangles = vec![
        [0, 2, 1],
        [1, 2, 3],
        [4, 5, 6],
        [5, 7, 6],
        [0, 1, 4],
        [1, 5, 4],
        [2, 6, 3],
        [3, 6, 7],
        [0, 4, 2],
        [2, 4, 6],
        [1, 3, 5],
        [3, 7, 5],
    ];
    Mesh::new(MeshData { positions: p, triangles, ..MeshData::default() }).expect("a sound box")
}

/// A small lamp in endless fog, seen past: one integral along the line of sight.
#[test]
fn glow_round_a_lamp_by_the_textbook() {
    let (s, a, r, e) = (4e-7, 0.15, 0.002, 1e5);
    let k = s + a;
    let past = 0.5;
    let n = 400_000;
    // Radiance of the lamp times its solid angle, as from a point.
    let truth: f64 = (0..n)
        .map(|i| {
            let t = 40.0 * (i as f64 + 0.5) / n as f64;
            let d2 = past * past + (t - 5.0) * (t - 5.0);
            (-k * (t + d2.sqrt() - 2.0 / 3.0 * r)).exp() * s / (4.0 * PI)
                * e
                * 2.0
                * PI
                * (1.0 - (1.0 - r * r / d2).sqrt())
        })
        .sum::<f64>()
        * 40.0
        / n as f64;
    let fog = || object(Sphere { center: O, radius: 100.0 }, loose(haze(flat(s), flat(a), 0.0)));
    let w = World::new(
        vec![fog(), ball(O, r, Glow { radiance: flat(e), two_sided: false })],
        Arc::new(EvenSky(flat(0.0))),
    );
    expect(
        look(&w, &spot(vec3(past, 0.0, 5.0), vec3(past, 0.0, 0.0)), 1 << 21),
        known(|_| truth),
        0.02,
    );
}

/// Where nothing is lost, an even sky is even everywhere, in and behind it all.
#[test]
fn what_loses_nothing_vanishes_under_an_even_sky() {
    let glass = || ClearGlass { ior: flat(1.5) };
    let lump = |p: Vec3| (3.0 - 3.0 * p.length()).max(0.0) * (2.0 + (9.0 * p.x).sin());
    let drift = |of| -> Arc<dyn Medium> {
        Arc::new(Drift { of, density: grid(vec3(-1.0, -1.0, -1.0), vec3(1.0, 1.0, 1.0), 20, lump) })
    };
    let white = || Matte(flat(1.0));
    let cases: Vec<(&str, Vec<Object>)> = vec![
        ("thin", vec![ball(O, 1.0, loose(haze(flat(0.5), flat(0.0), 0.0)))]),
        ("thick, leaning on", vec![ball(O, 1.0, loose(haze(steep(8.0), flat(0.0), 0.8)))]),
        ("a grid", vec![ball(O, 1.0, loose(drift(haze(steep(3.0), flat(0.0), -0.3))))]),
        (
            "two at once",
            vec![
                ball(O, 1.0, loose(haze(steep(2.0), flat(0.0), 0.5))),
                ball(vec3(0.5, 0.0, 0.2), 1.0, loose(drift(haze(flat(1.0), flat(0.0), 0.0)))),
            ],
        ),
        (
            "with things in it",
            vec![
                ball(O, 1.0, loose(haze(steep(2.0), flat(0.0), 0.5))),
                ball(vec3(0.0, 0.1, 0.3), 0.3, white()),
                ball(vec3(0.1, 0.0, -0.5), 0.3, glass()),
            ],
        ),
        (
            "on a floor",
            vec![
                object(Plane { point: vec3(0.0, 0.0, -0.5), normal: vec3(0.0, 0.0, 1.0) }, white()),
                object(
                    mesh_box(vec3(-1.0, -1.0, -0.5), vec3(1.0, 1.0, 0.5)),
                    loose(haze(steep(2.0), flat(0.0), 0.0)),
                ),
            ],
        ),
        (
            "milk in glass",
            vec![ball(
                O,
                1.0,
                Filled { surface: Arc::new(glass()), with: haze(steep(3.0), flat(0.0), 0.4) },
            )],
        ),
        (
            "under an endless top",
            vec![
                object(
                    Plane { point: vec3(0.0, 0.0, 0.5), normal: vec3(0.0, 0.0, 1.0) },
                    loose(haze(flat(2.0), flat(0.0), 0.0)),
                ),
                object(Plane { point: vec3(0.0, 0.0, -0.5), normal: vec3(0.0, 0.0, 1.0) }, white()),
            ],
        ),
    ];
    for (name, objects) in cases {
        for eye in [vec3(0.2, 0.3, 4.0), vec3(0.0, -0.6, 0.1)] {
            println!("{name}, from {eye:?}");
            let w = World::new(objects.clone(), Arc::new(EvenSky(flat(1.0))));
            // In glass, light is packed closer by the index squared.
            let packed =
                if name == "milk in glass" && eye.length() < 1.0 { 1.5 * 1.5 } else { 1.0 };
            expect(look(&w, &spot(eye, vec3(0.05, 0.0, 0.0)), 1 << 14), known(|_| packed), 0.02);
        }
    }
}

/// `Shine` is a lamp that nobody aims at: only luck finds it.
#[test]
fn lamps_aimed_at_are_as_bright_as_those_found_by_luck() {
    let lump = |p: Vec3| 2.0 * (1.0 - p.length()).max(0.0) + if p.x > 0.0 { 0.7 } else { 0.0 };
    for (name, m) in [
        ("even", haze(steep(0.8), flat(0.1), 0.5)),
        (
            "a grid",
            Arc::new(Drift {
                of: haze(steep(0.8), flat(0.1), 0.5),
                density: grid(vec3(-1.0, -1.0, -1.0), vec3(1.0, 1.0, 1.0), 9, lump),
            }) as Arc<dyn Medium>,
        ),
    ] {
        let glow = || Glow { radiance: flat(5.0), two_sided: false };
        let scene = |lamp: Object| {
            World::new(
                vec![
                    ball(O, 1.7, loose(m.clone())),
                    lamp,
                    ball(vec3(0.0, -0.4, 0.0), 0.4, Matte(flat(0.7))),
                    ball(vec3(-0.9, 0.0, 0.3), 1.2, loose(haze(flat(0.3), flat(0.0), 0.0))),
                ],
                Arc::new(EvenSky(flat(0.0))),
            )
        };
        let cam = spot(vec3(0.3, 0.2, 4.0), vec3(0.1, -0.15, 0.0));
        println!("{name}");
        let at = vec3(0.4, 0.8, 0.2);
        agree(
            look(&scene(ball(at, 0.35, glow())), &cam, 1 << 19),
            look(&scene(ball(at, 0.35, Shine(glow()))), &cam, 1 << 21),
            0.02,
        );
    }
}

/// Fog, a floor and a lamp, against a walk of the plainest kind: one wavelength,
/// no aiming, nothing shared with the renderer but the shapes.
#[test]
fn a_plain_walk_finds_the_same() {
    let (g, lamp, lamp_r, floor) = (0.6, vec3(0.5, 0.0, 1.2), 0.5, -0.8);
    let (s, a) = (steep(1.4), flat(0.15));
    let density = |p: Vec3| if p.length() > 1.5 { 0.0 } else { 0.5 + 0.5 * p.x.abs().min(1.0) };
    let most = 1.0;
    let nm = 480.0;
    let (sn, an) = (s.at(nm), a.at(nm));
    let mut rng = Rng::new(7, 7, 7, 7);
    let (n, mut sum, mut sq) = (3_000_000, 0.0, 0.0);
    let (eye, to) =
        (vec3(0.0, -3.0, 0.4), (vec3(0.0, 0.0, 0.0) - vec3(0.0, -3.0, 0.4)).normalized());
    for _ in 0..n {
        let (mut p, mut d, mut carries) = (eye, to, 1.0);
        let got = loop {
            // Nearest of the lamp and the floor.
            let oc = p - lamp;
            let (b, c) = (oc.dot(d), oc.dot(oc) - lamp_r * lamp_r);
            let root = b * b - c;
            let lit = if root > 0.0 && -b - root.sqrt() > 1e-9 {
                -b - root.sqrt()
            } else {
                f64::INFINITY
            };
            let down =
                if d.z < 0.0 && p.z > floor + 1e-12 { (floor - p.z) / d.z } else { f64::INFINITY };
            let end = lit.min(down).min(20.0);
            let mut t = 0.0;
            let turned = loop {
                t += -(1.0 - rng.f64()).ln() / (most * (sn + an));
                if t >= end {
                    break false;
                }
                if rng.f64() < density(p + d * t) / most {
                    break true;
                }
            };
            if turned {
                if rng.f64() < an / (sn + an) {
                    break 0.0;
                }
                p = p + d * t;
                d = leaning(g, d, &mut rng).0;
                continue;
            }
            if lit < down {
                break 3.0 * carries;
            }
            if !down.is_finite() {
                break 0.0;
            }
            p = p + d * down;
            p.z = floor;
            carries *= 0.5;
            if carries < 1e-3 {
                break 0.0;
            }
            let [u, v] = rng.pair();
            let (r, phi) = (u.sqrt(), 2.0 * PI * v);
            d = vec3(r * phi.cos(), r * phi.sin(), (1.0 - u).sqrt());
        };
        sum += got;
        sq += got * got;
    }
    let mean = sum / n as f64;
    let error = ((sq / n as f64 - mean * mean) / n as f64).sqrt();

    // The same fog as something that is thicker here and thinner there.
    struct Here<F>(F);
    impl<F: Fn(Vec3) -> f64 + Send + Sync> Density for Here<F> {
        fn at(&self, p: Vec3, _: f64) -> f64 {
            (self.0)(p)
        }
        fn most(&self, _: &Ray) -> (f64, f64) {
            (1.3, 0.37)
        }
    }
    let fog = Drift { of: haze(s, a, g), density: Arc::new(Here(density)) };
    let w = World::new(
        vec![
            ball(O, 1.6, loose(Arc::new(fog))),
            ball(lamp, lamp_r, Glow { radiance: flat(3.0), two_sided: false }),
            object(
                Plane { point: vec3(0.0, 0.0, floor), normal: vec3(0.0, 0.0, 1.0) },
                Matte(flat(0.5)),
            ),
        ],
        Arc::new(EvenSky(flat(0.0))),
    );
    // Four wavelengths, of which only the first is the one, share a path.
    let l = Wavelengths([nm, 610.0, 430.0, 550.0]);
    let limit =
        trace::path::Limit { max_depth: 64, split: None, near: None, one_wavelength: false };
    let (m, mut sum, mut sq) = (1_000_000, 0.0, 0.0);
    for i in 0..m {
        // Each of the four decides in turn, as in a picture.
        let turned = Wavelengths(std::array::from_fn(|j| l.0[(i as usize + j) % 4]));
        let v = trace::through::trace(
            &w,
            Ray { origin: eye, dir: to, t_max: f64::INFINITY, time: 0.0 },
            1.0,
            &turned,
            &mut Rng::new(1, 0, i, 0),
            limit,
            &mut (),
        )
        .radiance[(4 - i as usize % 4) % 4];
        sum += v;
        sq += v * v;
    }
    let ours = sum / m as f64;
    let e = ((sq / m as f64 - ours * ours) / m as f64).sqrt();
    println!(
        "ours {ours:.6} ± {e:.6}, plain {mean:.6} ± {error:.6}: {:+.2}% ± {:.2}%",
        100.0 * (ours / mean - 1.0),
        100.0 * e.hypot(error) / mean
    );
    assert!((ours - mean).abs() < 4.0 * e.hypot(error), "{ours} ± {e}, plain {mean} ± {error}");
    assert!(e.hypot(error) < 0.01 * mean);
}

/// Out of sight, a medium changes nothing, to the last bit.
#[test]
fn paths_that_meet_none_are_as_they_were() {
    let scene = |fog: bool| {
        let mut objects = vec![
            object(
                Plane { point: vec3(0.0, 0.0, -1.0), normal: vec3(0.0, 0.0, 1.0) },
                Matte(steep(0.3)),
            ),
            ball(O, 1.0, ClearGlass { ior: flat(1.5) }),
            ball(vec3(2.0, 0.0, 0.0), 1.0, Matte(flat(0.7))),
            ball(vec3(0.0, 0.0, 4.0), 0.5, Glow { radiance: flat(9.0), two_sided: false }),
        ];
        if fog {
            objects.push(ball(vec3(0.0, 0.0, -9.0), 2.0, loose(haze(flat(1.0), flat(1.0), 0.0))));
        }
        World::new(objects, Arc::new(EvenSky(flat(0.4))))
    };
    let cam = Pinhole::look_at(vec3(1.0, -6.0, 1.0), O, vec3(0.0, 0.0, 1.0), 40.0, 1.5);
    let s =
        Settings { width: 48, height: 32, samples: 16, light_paths: 0.0, ..Settings::default() };
    let (a, b) = (render(&scene(false), &cam, &s), render(&scene(true), &cam, &s));
    assert!(scene(true).has_media() && !scene(false).has_media());
    assert_eq!(a.frame.xyz, b.frame.xyz);
    assert_eq!(a.guides.albedo, b.guides.albedo);
}

/// A lit gas: what it gives off along a ray, less what it takes back.
#[test]
fn what_glows_by_itself_is_as_bright_as_it_should_be() {
    let (a, g) = (0.8, 0.5);
    let of = |lit: f64| -> Arc<dyn Medium> {
        Arc::new(Haze { scatter: flat(0.0), absorb: steep(a), glow: Some(flat(lit)), lean: 0.0 })
    };
    let truth = known(|nm| {
        let k = steep(a).at(nm);
        g / k * (1.0 - (-2.0 * k).exp())
    });
    let cam = spot(vec3(0.0, 0.0, 5.0), O);
    let dark = || Arc::new(EvenSky(flat(0.0)));
    expect(look(&World::new(vec![ball(O, 1.0, loose(of(g)))], dark()), &cam, 1 << 14), truth, 0.01);
    let d = Drift {
        of: of(g / 2.0),
        density: grid(vec3(-1.0, -1.0, -1.0), vec3(1.0, 1.0, 1.0), 9, |_| 1.0),
    };
    let two = [
        ball(O, 5.0, loose(Arc::new(d))),
        object(
            mesh_box(vec3(-1.0, -1.0, -1.0), vec3(1.0, 1.0, 1.0)),
            loose(Arc::new(Haze {
                scatter: flat(0.0),
                absorb: flat(0.0),
                glow: Some(flat(0.0)),
                lean: 0.0,
            })),
        ),
    ];
    // Half the glow and all of the loss.
    let half = known(|nm| {
        let k = steep(a).at(nm);
        0.5 * g / k * (1.0 - (-2.0 * k).exp())
    });
    expect(look(&World::new(two.to_vec(), dark()), &cam, 1 << 18), half, 0.01);
}
