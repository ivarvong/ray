//! Checks against answers known without rendering.

use spectra::*;
use std::f64::consts::PI;
use std::sync::Arc;
use trace::basic::*;
use trace::*;

fn flat(v: f64) -> Curve {
    Arc::new(v)
}
fn object(shape: impl Shape + 'static, material: impl Material + 'static) -> Object {
    Object { shape: Arc::new(shape), material: Arc::new(material) }
}
fn world(objects: Vec<Object>, sky: f64) -> World {
    World::new(objects, Arc::new(EvenSky(flat(sky))))
}

/// Straight down at a spot of about a millimetre, so one pixel sees one point.
fn spot(eye: Vec3, target: Vec3) -> Pinhole {
    Pinhole::look_at(eye, target, vec3(0.0, 1.0, 0.0), 0.01, 1.0)
}
fn one_pixel(samples: u32) -> Settings {
    Settings {
        width: 1,
        height: 1,
        samples,
        stratified: false,
        max_depth: 64,
        ..Settings::default()
    }
}

/// Mean Y must be within five standard errors, and the error must be small.
fn expect(w: &World, cam: &Pinhole, samples: u32, truth: f64) {
    let f = render(w, cam, &one_pixel(samples)).frame;
    let (y, e) = (f.xyz[0][1] as f64, (f.variance_y[0] as f64).sqrt());
    assert!(e < 0.02 * truth, "too noisy to judge: {y} ± {e}");
    assert!((y - truth).abs() < 5.0 * e + 1e-5 * truth, "got {y} ± {e}, want {truth}");
}

struct Line(f64, f64);
impl SpectralFn for Line {
    fn at(&self, nm: f64) -> f64 {
        self.0 + self.1 / (nm * nm)
    }
}
fn dispersive() -> Curve {
    Arc::new(Line(1.6, 12_000.0))
}

#[test]
fn matte_ball_under_even_sky_shows_its_albedo() {
    let w = world(
        vec![object(Sphere { center: vec3(0.0, 0.0, 0.0), radius: 1.0 }, Matte(flat(0.5)))],
        1.0,
    );
    expect(&w, &spot(vec3(0.3, 0.2, 5.0), vec3(0.3, 0.2, 0.0)), 4000, 0.5);
}

#[test]
fn lossless_glass_vanishes_under_even_sky() {
    for ior in [flat(1.5), dispersive()] {
        let w = world(
            vec![object(Sphere { center: vec3(0.0, 0.0, 0.0), radius: 1.0 }, ClearGlass { ior })],
            1.0,
        );
        expect(&w, &spot(vec3(0.6, 0.2, 5.0), vec3(0.6, 0.2, 0.0)), 60_000, 1.0);
    }
}

/// Light seen through two bounces of dispersive glass, twice over: a second
/// ball behind the first must not brighten the path again.
#[test]
fn two_dispersive_balls_keep_their_energy() {
    let ball = |z| {
        object(Sphere { center: vec3(0.0, 0.0, z), radius: 1.0 }, ClearGlass { ior: dispersive() })
    };
    let w = world(vec![ball(0.0), ball(-3.0)], 1.0);
    expect(&w, &spot(vec3(0.2, 0.1, 5.0), vec3(0.2, 0.1, 0.0)), 60_000, 1.0);
}

#[test]
fn sphere_lamp_lights_the_floor_by_the_textbook() {
    // Irradiance π L (r/d)² under the lamp; matte floor reflects albedo/π of it.
    let (r, d) = (0.5, 2.0);
    let w = world(
        vec![
            object(
                Plane { point: vec3(0.0, 0.0, 0.0), normal: vec3(0.0, 0.0, 1.0) },
                Matte(flat(0.8)),
            ),
            object(
                Sphere { center: vec3(0.0, 0.0, d), radius: r },
                Glow { radiance: flat(10.0), two_sided: false },
            ),
        ],
        0.0,
    );
    expect(
        &w,
        &spot(vec3(4.0, 0.0, 1.0), vec3(0.0, 0.0, 0.0)),
        20_000,
        0.8 * 10.0 * (r / d) * (r / d),
    );
}

/// Form factor from a point to a parallel rectangle with a corner overhead.
fn corner_factor(a: f64, b: f64, d: f64) -> f64 {
    let (x, y) = (a / d, b / d);
    let (p, q) = ((1.0 + x * x).sqrt(), (1.0 + y * y).sqrt());
    (x / p * (y / p).atan() + y / q * (x / q).atan()) / (2.0 * PI)
}

#[test]
fn square_lamp_lights_the_floor_by_the_textbook_however_it_is_made() {
    let (s, d) = (1.0, 1.5);
    let truth = 0.8 * 3.0 * 4.0 * corner_factor(s, s, d);
    // Edges ordered so that u × v points down at the floor.
    let quad =
        Quad::new(vec3(-s, -s, d), vec3(0.0, 2.0 * s, 0.0), vec3(2.0 * s, 0.0, 0.0)).unwrap();
    let mesh = Mesh::new(MeshData {
        positions: vec![vec3(-s, -s, d), vec3(-s, s, d), vec3(s, s, d), vec3(s, -s, d)],
        triangles: vec![[0, 1, 2], [0, 2, 3]],
        ..MeshData::default()
    })
    .unwrap();
    let small = Quad::new(vec3(-1.0, -1.0, 0.0), vec3(0.0, 2.0, 0.0), vec3(2.0, 0.0, 0.0)).unwrap();
    let placed = Instance::still(
        Arc::new(small),
        Pose {
            translate: vec3(0.0, 0.0, d),
            rotate: Quat::turn(vec3(0.0, 0.0, 1.0), 90.0),
            scale: vec3(s, s, 1.0),
        },
    )
    .unwrap();
    let shapes: [Arc<dyn Shape>; 4] =
        [Arc::new(quad), Arc::new(mesh), Arc::new(placed), Arc::new(Unsampled(quad))];
    for shape in shapes {
        let w = world(
            vec![
                object(
                    Plane { point: vec3(0.0, 0.0, 0.0), normal: vec3(0.0, 0.0, 1.0) },
                    Matte(flat(0.8)),
                ),
                Object {
                    shape,
                    material: Arc::new(Glow { radiance: flat(3.0), two_sided: false }),
                },
            ],
            0.0,
        );
        expect(&w, &spot(vec3(4.0, 0.0, 1.0), vec3(0.0, 0.0, 0.0)), 20_000, truth);
    }
}

/// Hides a shape's own sampling, leaving only bounces to find it.
struct Unsampled(Quad);
impl Shape for Unsampled {
    fn bounds(&self) -> Option<Aabb> {
        self.0.bounds()
    }
    fn hit(&self, r: &Ray) -> Option<Hit> {
        self.0.hit(r)
    }
}

#[test]
fn every_shape_density_integrates_to_one_and_matches_its_samples() {
    let ball = Arc::new(Sphere { center: vec3(0.0, 0.0, 0.0), radius: 0.7 });
    let tetra = MeshData {
        positions: vec![
            vec3(0.0, 0.0, 0.0),
            vec3(1.0, 0.0, 0.0),
            vec3(0.0, 1.0, 0.0),
            vec3(0.0, 0.0, 1.0),
        ],
        triangles: vec![[0, 2, 1], [0, 1, 3], [0, 3, 2], [1, 2, 3]],
        ..MeshData::default()
    };
    let egg = Pose {
        translate: vec3(0.2, 0.0, 0.3),
        rotate: Quat::turn(vec3(1.0, 1.0, 0.0), 40.0),
        scale: vec3(1.5, 0.6, 1.0),
    };
    let shapes: Vec<(&str, Box<dyn Shape>)> = vec![
        ("sphere", Box::new(*ball)),
        (
            "disk",
            Box::new(Disk {
                center: vec3(0.0, 0.0, 0.0),
                normal: vec3(0.6, 0.0, 0.8),
                radius: 1.0,
            }),
        ),
        (
            "quad",
            Box::new(
                Quad::new(vec3(-1.0, -0.5, 0.0), vec3(2.0, 0.0, 0.3), vec3(0.3, 1.0, 0.0)).unwrap(),
            ),
        ),
        ("mesh", Box::new(Mesh::new(tetra).unwrap())),
        ("scaled instance", Box::new(Instance::still(ball, egg).unwrap())),
    ];
    let from = vec3(1.2, -2.0, 1.7);
    for (name, s) in &shapes {
        let n = 400_000;
        let mut rng = Rng::new(5, 0, 0, 0);
        let (mut total, mut mean) = (0.0, vec3(0.0, 0.0, 0.0));
        for _ in 0..n {
            let [u, v] = rng.pair();
            let z = 1.0 - 2.0 * u;
            let r = (1.0 - z * z).sqrt();
            let d = vec3(r * (2.0 * PI * v).cos(), r * (2.0 * PI * v).sin(), z);
            let p = s.pdf(from, d, 0.0) * 4.0 * PI / n as f64;
            total += p;
            mean = mean + d * p;
        }
        assert!((total - 1.0).abs() < 0.03, "{name}: density integrates to {total}");
        let mut drawn = vec3(0.0, 0.0, 0.0);
        for _ in 0..20_000 {
            let (d, p) = s.sample(from, 0.0, &mut rng).unwrap();
            let q = s.pdf(from, d, 0.0);
            assert!((p - q).abs() < 1e-6 * p, "{name}: sample says {p}, pdf says {q}");
            drawn = drawn + d / 20_000.0;
        }
        assert!(
            (drawn - mean).length() < 0.03,
            "{name}: samples lean {drawn:?}, density says {mean:?}"
        );
    }
}

fn soup(n: usize, seed: u64) -> Vec<[Vec3; 3]> {
    let mut r = Rng::new(seed, 0, 0, 0);
    let mut p = |k: f64| vec3(r.f64() - 0.5, r.f64() - 0.5, r.f64() - 0.5) * k;
    (0..n)
        .map(|_| {
            let c = p(10.0);
            [c, c + p(1.0), c + p(1.0)]
        })
        .collect()
}
fn mesh_of(tris: &[[Vec3; 3]]) -> Mesh {
    Mesh::new(MeshData {
        positions: tris.iter().flatten().copied().collect(),
        triangles: (0..tris.len() as u32).map(|i| [3 * i, 3 * i + 1, 3 * i + 2]).collect(),
        ..MeshData::default()
    })
    .unwrap()
}

#[test]
fn hierarchy_finds_what_brute_force_finds() {
    let tris = soup(3000, 1);
    let whole = mesh_of(&tris);
    let single: Vec<Mesh> = tris.iter().map(|t| mesh_of(&[*t])).collect();
    let w = world(tris.iter().map(|t| object(mesh_of(&[*t]), Matte(flat(0.5)))).collect(), 0.0);
    let mut rng = Rng::new(2, 0, 0, 0);
    let mut hits = 0;
    for k in 0..2000 {
        let mut p = || vec3(rng.f64() - 0.5, rng.f64() - 0.5, rng.f64() - 0.5);
        // Some rays run exactly along an axis, where slab tests divide by zero.
        let dir = match k % 8 {
            0 => vec3(0.0, 0.0, 1.0),
            1 => vec3(-1.0, 0.0, 0.0),
            _ => p().normalized(),
        };
        let ray = Ray { origin: p() * 12.0, dir, t_max: f64::INFINITY, time: 0.0 };
        let brute =
            single.iter().filter_map(|m| m.hit(&ray)).map(|h| h.t).fold(f64::INFINITY, f64::min);
        let found = |h: Option<Hit>| h.map_or(f64::INFINITY, |h| h.t);
        assert_eq!(found(whole.hit(&ray)), brute);
        assert_eq!(found(w.hit(&ray).map(|h| h.0)), brute);
        assert_eq!(whole.occludes(&ray), brute.is_finite());
        assert_eq!(w.occluded(&ray), brute.is_finite());
        if brute.is_finite() {
            hits += 1;
            let up_to = Ray { t_max: brute * 0.999_999, ..ray };
            assert!(whole.hit(&up_to).is_none() && !w.occluded(&up_to));
        }
    }
    assert!(hits > 500, "{hits}");
}

#[test]
fn spinning_shape_stays_inside_its_bounds() {
    let stick =
        Arc::new(mesh_of(&[[vec3(0.0, -0.1, 0.0), vec3(5.0, 0.0, 0.0), vec3(0.0, 0.1, 0.0)]]));
    let turn = |deg| Pose { rotate: Quat::turn(vec3(0.0, 0.0, 1.0), deg), ..Pose::IDENTITY };
    let i =
        Instance::moving(stick, vec![(0.0, turn(0.0)), (1.0, turn(170.0))], (0.0, 1.0)).unwrap();
    let b = i.bounds().unwrap();
    for k in 0..1000 {
        let a = (170.0 * k as f64 / 1000.0).to_radians();
        let tip = vec3(4.99 * a.cos(), 4.99 * a.sin(), 0.0);
        let ray = Ray {
            origin: tip + vec3(0.0, 0.0, 1.0),
            dir: vec3(0.0, 0.0, -1.0),
            t_max: 9.0,
            time: k as f64 / 1000.0,
        };
        assert!(i.hit(&ray).is_some(), "missed at {k}");
        assert!(tip.x >= b.min.x && tip.x <= b.max.x && tip.y >= b.min.y && tip.y <= b.max.y);
    }
}

#[test]
fn moving_light_blurs_to_the_average() {
    // A sky-sized sheet present for the first quarter of the shutter only.
    let sheet = Arc::new(
        Quad::new(vec3(-50.0, -50.0, 0.0), vec3(100.0, 0.0, 0.0), vec3(0.0, 100.0, 0.0)).unwrap(),
    );
    let at = |x: f64| Pose { translate: vec3(x, 0.0, 0.0), ..Pose::IDENTITY };
    let moving =
        Instance::moving(sheet, vec![(0.0, at(-25.0)), (1.0, at(-125.0))], (0.0, 1.0)).unwrap();
    let w = world(vec![object(moving, Glow { radiance: flat(2.0), two_sided: true })], 0.0);
    let cam = Pinhole { shutter: (0.0, 1.0), ..spot(vec3(0.0, 0.0, 5.0), vec3(0.0, 0.0, 0.0)) };
    expect(&w, &cam, 40_000, 0.5);
}

fn little_scene() -> (World, Pinhole) {
    let w = world(
        vec![
            object(
                Plane { point: vec3(0.0, 0.0, 0.0), normal: vec3(0.0, 0.0, 1.0) },
                Matte(flat(0.6)),
            ),
            object(
                Sphere { center: vec3(-0.6, 0.0, 0.5), radius: 0.5 },
                ClearGlass { ior: dispersive() },
            ),
            object(Sphere { center: vec3(0.6, 0.0, 0.5), radius: 0.5 }, Matte(flat(0.4))),
            object(
                Disk { center: vec3(0.0, 0.0, 3.0), normal: vec3(0.0, 0.0, -1.0), radius: 0.5 },
                Glow { radiance: flat(20.0), two_sided: false },
            ),
        ],
        0.1,
    );
    (w, Pinhole::look_at(vec3(0.0, -4.0, 1.5), vec3(0.0, 0.0, 0.4), vec3(0.0, 0.0, 1.0), 40.0, 1.5))
}

#[test]
fn image_ignores_thread_count_and_crop_matches_the_whole() {
    let (w, cam) = little_scene();
    let s = Settings { width: 60, height: 40, samples: 4, ..Settings::default() };
    let whole = render(&w, &cam, &Settings { threads: 1, ..s.clone() });
    let threaded = render(&w, &cam, &Settings { threads: 7, ..s.clone() });
    assert_eq!(whole.frame.xyz, threaded.frame.xyz);
    assert_eq!(whole.guides.normal, threaded.guides.normal);
    let c = Crop { x0: 21, y0: 9, x1: 50, y1: 33 };
    let part = render(&w, &cam, &Settings { crop: Some(c), ..s });
    for y in 0..part.frame.height {
        for x in 0..part.frame.width {
            assert_eq!(
                part.frame.xyz[y * part.frame.width + x],
                whole.frame.xyz[(y + c.y0) * 60 + x + c.x0]
            );
        }
    }
}

#[test]
fn adaptive_sampling_keeps_the_picture_and_its_budget() {
    let (w, cam) = little_scene();
    let s = Settings { width: 60, height: 40, samples: 512, ..Settings::default() };
    let even = render(&w, &cam, &s);
    let some = render(&w, &cam, &Settings { adaptive: true, ..s.clone() });
    let again = render(&w, &cam, &Settings { adaptive: true, threads: 3, ..s });
    assert_eq!(some.frame.xyz, again.frame.xyz);
    let sum = |f: &Frame| f.xyz.iter().map(|p| p[1] as f64).sum::<f64>();
    assert!((sum(&some.frame) / sum(&even.frame) - 1.0).abs() < 0.01);
    assert!(
        (some.stats.paths as f64 / even.stats.paths as f64 - 1.0).abs() < 0.02,
        "{:?} {:?}",
        some.stats,
        even.stats
    );
    let worst = |f: &Frame| {
        let mut v = f.variance_y.clone();
        v.sort_by(f32::total_cmp);
        v[v.len() * 98 / 100]
    };
    assert!(
        worst(&some.frame) < worst(&even.frame),
        "{} {}",
        worst(&some.frame),
        worst(&even.frame)
    );
    // What the rule aims for: less noise against brightness for the same rays.
    let dark = 0.25 * sum(&even.frame) / 2400.0;
    let work = |i: &Image| {
        let noise: f64 = i
            .frame
            .variance_y
            .iter()
            .zip(&i.frame.xyz)
            .map(|(v, p)| (*v as f64).sqrt() / (p[1] as f64 + dark))
            .sum();
        noise * noise * i.stats.rays as f64
    };
    assert!(work(&some) < 0.95 * work(&even), "{}", work(&some) / work(&even));
}

#[test]
fn explanation_adds_up_to_the_pixel() {
    let (w, cam) = little_scene();
    // Explanations trace every route from the camera.
    let s =
        Settings { width: 60, height: 40, samples: 64, light_paths: 0.0, ..Settings::default() };
    let whole = render(&w, &cam, &s);
    for (x, y) in [(20, 22), (40, 22), (30, 35), (30, 2)] {
        let e = explain(&w, &cam, &s, x, y);
        assert_eq!(e.xyz.map(|v| v as f32), whole.frame.xyz[y * 60 + x]);
        let sum: f64 = e.routes.iter().map(|r| r.value).sum();
        assert!((sum - e.xyz[1]).abs() < 1e-9 * (1.0 + sum));
        // Row 2 looks over the horizon; the other pixels always meet something.
        let met: f64 = e.first_hits.iter().map(|h| h.share).sum();
        assert_eq!(met, if y == 2 { 0.0 } else { 1.0 });
    }
}

#[test]
fn stratified_and_independent_agree_and_stratified_is_quieter() {
    let (w, cam) = little_scene();
    let base = Settings { width: 30, height: 20, samples: 64, ..Settings::default() };
    let truth = render(&w, &cam, &Settings { samples: 8192, seed: 99, ..base.clone() }).frame;
    // The glass caustic throws rare bright samples that no pattern tames, so
    // judge the typical pixel, not the mean square.
    let miss = |stratified| {
        let f = render(&w, &cam, &Settings { stratified, ..base.clone() }).frame;
        let d: Vec<f64> = f.xyz.iter().zip(&truth.xyz).map(|(a, b)| (a[1] - b[1]) as f64).collect();
        let mut size: Vec<f64> = d.iter().map(|v| v.abs()).collect();
        size.sort_by(f64::total_cmp);
        (d.iter().sum::<f64>() / d.len() as f64, size[size.len() / 2])
    };
    let ((bias_s, mid_s), (bias_i, mid_i)) = (miss(true), miss(false));
    println!("typical error: stratified {mid_s:.3e}, independent {mid_i:.3e}");
    assert!(bias_s.abs() < 0.02 && bias_i.abs() < 0.02, "{bias_s} {bias_i}");
    assert!(mid_s < 0.8 * mid_i, "{mid_s} {mid_i}");
}

/// A polished metal stand-in: a mirror that keeps 90%, blurred by nothing.
struct Mirror;
impl Material for Mirror {
    fn sample(&self, h: &Hit, wo: Vec3, _: &Wavelengths, _: &mut Rng) -> Option<Scatter> {
        Some(Scatter {
            dir: (h.ns * (2.0 * wo.dot(h.ns)) - wo).normalized(),
            weight: Spectrum::ONE * 0.9,
            pdf: None,
            dispersive: false,
        })
    }
    fn eval(&self, _: &Hit, _: Vec3, _: Vec3, _: &Wavelengths) -> (Spectrum, f64) {
        (Spectrum::ZERO, 0.0)
    }
    fn is_delta(&self) -> bool {
        true
    }
}

/// Light traced from the lamp and light found from the camera must agree, for
/// every kind of lamp, through dispersive glass, off mirrors, at any filter.
#[test]
fn caustics_from_the_lamp_match_caustics_from_the_camera() {
    let egg = Pose {
        translate: vec3(-0.6, 0.0, 0.5),
        rotate: Quat::turn(vec3(0.0, 1.0, 0.0), 30.0),
        scale: vec3(0.5, 0.4, 0.45),
    };
    let ball = Arc::new(Sphere { center: vec3(0.0, 0.0, 0.0), radius: 1.0 });
    let lamp: Vec<Arc<dyn Shape>> = vec![
        Arc::new(Disk { center: vec3(-0.5, 0.0, 3.0), normal: vec3(0.0, 0.0, -1.0), radius: 0.6 }),
        Arc::new(Sphere { center: vec3(-0.5, 0.3, 3.0), radius: 0.4 }),
        Arc::new(
            Instance::still(
                ball.clone(),
                Pose {
                    translate: vec3(-0.5, 0.0, 3.0),
                    rotate: Quat::IDENTITY,
                    scale: vec3(0.6, 0.3, 0.2),
                },
            )
            .unwrap(),
        ),
        Arc::new(mesh_of(&[[vec3(-1.2, -0.5, 3.0), vec3(0.0, 0.8, 3.1), vec3(0.4, -0.4, 2.9)]])),
    ];
    for (i, lamp) in lamp.into_iter().enumerate() {
        let w = world(
            vec![
                object(
                    Plane { point: vec3(0.0, 0.0, 0.0), normal: vec3(0.0, 0.0, 1.0) },
                    Matte(flat(0.6)),
                ),
                object(
                    Instance::still(ball.clone(), egg).unwrap(),
                    ClearGlass { ior: dispersive() },
                ),
                object(Sphere { center: vec3(0.6, 0.3, 0.4), radius: 0.4 }, Mirror),
                object(Sphere { center: vec3(0.2, -0.7, 0.25), radius: 0.25 }, Matte(flat(0.4))),
                Object {
                    shape: lamp,
                    material: Arc::new(Glow { radiance: flat(20.0), two_sided: i == 3 }),
                },
            ],
            0.05,
        );
        let cam = ThinLens {
            poses: vec![(
                0.0,
                Pinhole::look_at(
                    vec3(0.0, -4.0, 2.2),
                    vec3(0.0, 0.0, 0.2),
                    vec3(0.0, 0.0, 1.0),
                    40.0,
                    1.5,
                )
                .pose,
            )],
            focus: vec![4.0],
            tan_half: [0.45, 0.3],
            radius: 0.05,
            shutter: (0.0, 0.0),
        };
        let s = Settings {
            width: 24,
            height: 16,
            samples: 6000,
            seed: 4,
            filter: if i % 2 == 0 { 1.0 } else { 0.5 },
            ..Settings::default()
        };
        let slow = render(&w, &cam, &Settings { light_paths: 0.0, ..s.clone() });
        let fast = render(&w, &cam, &Settings { light_paths: 2000.0, samples: 1500, ..s });
        assert_ne!(slow.frame.xyz, fast.frame.xyz);
        let sum = |f: &Frame, j: usize| f.xyz.iter().map(|p| p[j] as f64).sum::<f64>();
        for j in 0..3 {
            let (a, b) = (sum(&slow.frame, j), sum(&fast.frame, j));
            assert!((a / b - 1.0).abs() < 0.01, "lamp {i} channel {j}: camera {a}, lamp {b}");
        }
        // Pixel by pixel, within the noise each side claims.
        let far = slow
            .frame
            .xyz
            .iter()
            .zip(&fast.frame.xyz)
            .zip(slow.frame.variance_y.iter().zip(&fast.frame.variance_y))
            .filter(|((a, b), (va, vb))| {
                (a[1] - b[1]).abs() > 4.0 * (*va + *vb).sqrt() + 0.01 * b[1]
            })
            .count();
        assert!(far <= 6, "lamp {i}: {far} of 384 pixels disagree");
    }
}

/// Light leaves glass around a lamp once more than it enters.
#[test]
fn a_lamp_sealed_in_glass_is_as_bright_from_both_sides() {
    let ball = |z, radius| Sphere { center: vec3(0.0, 0.0, z), radius };
    let w = world(
        vec![
            object(
                Plane { point: vec3(0.0, 0.0, 0.0), normal: vec3(0.0, 0.0, 1.0) },
                Matte(flat(0.6)),
            ),
            object(ball(0.8, 0.5), ClearGlass { ior: dispersive() }),
            Object {
                shape: Arc::new(ball(0.8, 0.25)),
                material: Arc::new(Glow { radiance: flat(20.0), two_sided: false }),
            },
        ],
        0.0,
    );
    let cam = Pinhole::look_at(
        vec3(0.0, -2.0, 1.4),
        vec3(0.0, -1.0, 0.0),
        vec3(0.0, 0.0, 1.0),
        40.0,
        1.5,
    );
    let light = |light_paths| {
        let f = render(
            &w,
            &cam,
            &Settings {
                width: 24,
                height: 16,
                samples: 3000,
                light_paths,
                seed: 9,
                filter: 0.5,
                ..Settings::default()
            },
        )
        .frame;
        f.xyz.iter().map(|p| p[1] as f64).sum::<f64>()
    };
    let (slow, fast) = (light(0.0), light(20000.0));
    assert!((slow / fast - 1.0).abs() < 0.01, "camera {slow}, lamp {fast}");
}

/// The camera and what it sees are under glass, the lamp is not.
#[test]
fn light_that_comes_into_glass_is_as_bright_from_both_sides() {
    let w = world(
        vec![
            object(
                Disk { center: vec3(0.0, 0.0, -0.5), normal: vec3(0.0, 0.0, 1.0), radius: 1.5 },
                Matte(flat(0.6)),
            ),
            object(
                Sphere { center: vec3(0.0, 0.0, 0.0), radius: 2.0 },
                ClearGlass { ior: dispersive() },
            ),
            Object {
                shape: Arc::new(Disk {
                    center: vec3(0.5, 0.0, 5.0),
                    normal: vec3(0.0, 0.0, -1.0),
                    radius: 1.0,
                }),
                material: Arc::new(Glow { radiance: flat(20.0), two_sided: false }),
            },
        ],
        0.0,
    );
    let cam = Pinhole::look_at(
        vec3(0.0, -1.2, 0.8),
        vec3(0.0, 0.0, -0.5),
        vec3(0.0, 0.0, 1.0),
        40.0,
        1.5,
    );
    let light = |light_paths| {
        let f = render(
            &w,
            &cam,
            &Settings {
                width: 24,
                height: 16,
                samples: 3000,
                light_paths,
                seed: 9,
                filter: 0.5,
                ..Settings::default()
            },
        )
        .frame;
        f.xyz.iter().map(|p| p[1] as f64).sum::<f64>()
    };
    let (slow, fast) = (light(0.0), light(2000.0));
    assert!(slow > 0.0 && (slow / fast - 1.0).abs() < 0.01, "camera {slow}, lamp {fast}");
}

/// A pinhole that shifts each colour sideways, as a poor lens does.
struct Shifting(Pinhole);
impl Shifting {
    fn shift(l: &Wavelengths) -> f64 {
        4e-4 * (l.0[0] - 550.0)
    }
}
impl Camera for Shifting {
    fn ray(&self, [x, y]: [f64; 2], l: &Wavelengths, rng: &mut Rng) -> Option<(Ray, f64)> {
        self.0.ray([x - Self::shift(l), y], l, rng)
    }
    fn connect(&self, p: Vec3, time: f64, l: &Wavelengths, rng: &mut Rng) -> Option<Connection> {
        let c = self.0.connect(p, time, l, rng)?;
        Some(Connection { film: [c.film[0] + Self::shift(l), c.film[1]], ..c })
    }
    fn connects(&self) -> bool {
        true
    }
    fn disperses(&self) -> bool {
        true
    }
}

/// A lens that parts colours must do it in the right place, for light found
/// from either end, and leave plain areas white.
#[test]
fn a_lens_that_parts_colours_moves_them_and_keeps_white_white() {
    let see = |w: &World, light_paths: f64, samples: u32, seed: u64| {
        let cam = Shifting(Pinhole::look_at(
            vec3(0.0, -4.0, 2.4),
            vec3(0.0, 0.0, 0.2),
            vec3(0.0, 0.0, 1.0),
            30.0,
            1.5,
        ));
        render(
            w,
            &cam,
            &Settings {
                width: 24,
                height: 16,
                samples,
                light_paths,
                seed,
                max_depth: 6,
                stratified: light_paths == 0.0,
                ..Settings::default()
            },
        )
        .frame
    };
    let sum = |f: &Frame, keep: &dyn Fn(usize) -> bool| -> [f64; 3] {
        std::array::from_fn(|j| {
            f.xyz.iter().enumerate().filter(|(i, _)| keep(i % 24)).map(|(_, p)| p[j] as f64).sum()
        })
    };
    // Equal energy light, so all three channels alike.
    let sky = sum(&see(&world(vec![], 1.0), 0.0, 4096, 1), &|_| true);
    for v in sky {
        assert!((v / 384.0 - 1.0).abs() < 2e-3, "{sky:?}");
    }

    let ball = |m: Arc<dyn Material>| Object {
        shape: Arc::new(Sphere { center: vec3(0.0, 0.3, 0.6), radius: 0.45 }),
        material: m,
    };
    let w = world(
        vec![
            object(
                Plane { point: vec3(0.0, 0.0, 0.0), normal: vec3(0.0, 0.0, 1.0) },
                Matte(flat(0.6)),
            ),
            ball(Arc::new(ClearGlass { ior: dispersive() })),
            object(
                Disk {
                    center: vec3(-1.0, 0.5, 3.0),
                    normal: vec3(0.3, 0.0, -1.0).normalized(),
                    radius: 0.35,
                },
                Glow { radiance: flat(30.0), two_sided: false },
            ),
        ],
        0.0,
    );
    // The bright spot under the glass, left and right part, colour by colour.
    let (slow, fast) = (see(&w, 0.0, 30_000, 2), see(&w, 600.0, 3000, 3));
    for (name, keep) in [
        ("left", &(|x: usize| (8..14).contains(&x)) as &dyn Fn(usize) -> bool),
        ("right", &|x: usize| (14..20).contains(&x)),
    ] {
        let (a, b) = (sum(&slow, keep), sum(&fast, keep));
        println!("{name}: camera {a:.3?}, lamp {b:.3?}");
        for j in 0..3 {
            assert!((a[j] / b[j] - 1.0).abs() < 0.015, "{name} channel {j}: {a:?} against {b:?}");
        }
    }
}
