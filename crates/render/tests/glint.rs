//! `trace::glint`: the light stays what it was, and the noise goes.

use look::{
    material::{Conductor, Dielectric},
    optics::{Index, Metal},
};
use spectra::*;
use std::sync::Arc;
use trace::basic::{EvenSky, Glow, Pinhole};
use trace::{render::Tracer, *};

fn object(shape: impl Shape + 'static, material: impl Material + 'static) -> Object {
    Object { shape: Arc::new(shape), material: Arc::new(material) }
}

/// Mean light of the picture with the error of it, and the variance of its pixels.
fn measure(w: &World, light_paths: f64, tracer: &Option<Arc<dyn Tracer>>) -> [f64; 3] {
    const RUNS: usize = 24;
    let camera = Pinhole::look_at(
        vec3(0.0, -1.0, 0.7),
        vec3(0.0, 0.0, 0.05),
        vec3(0.0, 0.0, 1.0),
        45.0,
        1.5,
    );
    let runs: Vec<Vec<f64>> = (0..RUNS)
        .map(|k| {
            let s = Settings {
                width: 48,
                height: 32,
                samples: 32,
                light_paths,
                max_depth: 6,
                seed: 7 + k as u64,
                stratified: false,
                adaptive: false,
                tracer: tracer.clone(),
                ..Settings::default()
            };
            render(w, &camera, &s).frame.xyz.iter().map(|p| p[1] as f64).collect()
        })
        .collect();
    let spread = |v: &dyn Fn(usize) -> f64| {
        let mean = (0..RUNS).map(v).sum::<f64>() / RUNS as f64;
        (mean, (0..RUNS).map(|k| (v(k) - mean).powi(2)).sum::<f64>() / (RUNS - 1) as f64)
    };
    let n = runs[0].len();
    let (mean, var) = spread(&|k| runs[k].iter().sum::<f64>() / n as f64);
    [
        mean,
        (var / RUNS as f64).sqrt(),
        (0..n).map(|i| spread(&|k| runs[k][i]).1).sum::<f64>() / n as f64,
    ]
}

/// The same light with the search and without, sure to `sure` of it, and less
/// than `noise` of the variance. Where light paths help, they see to large lamps
/// well enough here.
fn agree(name: &str, make: &dyn Fn() -> World, sure: f64, noise: f64) {
    for (kind, tracer) in [
        ("one at a time", None),
        ("batches", Some(Arc::new(stream::Stream::default()) as Arc<dyn Tracer>)),
    ] {
        for (light_paths, noise) in [(0.0, noise), (64.0, 1.03)] {
            let (new, mut old) = (make(), make());
            assert!(new.has_glints(), "{name}");
            old.forget_mirrors();
            let ([a, da, va], [b, db, vb]) =
                (measure(&new, light_paths, &tracer), measure(&old, light_paths, &tracer));
            let error = da.hypot(db);
            println!("{name}, {kind}, {light_paths} light paths: {a:.6} against {b:.6} +- {error:.6}, {:.1} errors; {:.4} of the noise", (a - b) / error, va / vb);
            assert!((a - b).abs() < 4.0 * error, "{name}");
            assert!(error < sure * a, "{name}: {error} is too much to tell");
            assert!(va < noise * vb, "{name}: {}", va / vb);
        }
    }
}

/// A disk, as light paths start only from flat lamps.
fn lamp(radius: f64) -> Object {
    object(
        Disk { center: vec3(-0.6, -0.5, 1.1), normal: vec3(0.5, 0.5, -0.7).normalized(), radius },
        Glow { radiance: Arc::new(0.1 / (radius * radius)), two_sided: true },
    )
}
fn sheet(alpha: f64) -> Object {
    object(
        Plane { point: vec3(0.0, 0.0, 0.0), normal: vec3(0.0, 0.0, 1.0) },
        Conductor::new(Metal::Silver, alpha),
    )
}
fn dim() -> Arc<dyn Environment> {
    Arc::new(EvenSky(Arc::new(0.02)))
}

#[test]
fn a_ball_on_brushed_silver() {
    agree(
        "ball",
        &|| {
            World::new(
                vec![
                    sheet(0.05),
                    object(
                        Sphere { center: vec3(0.0, 0.0, 0.2), radius: 0.2 },
                        Conductor::new(Metal::Silver, 0.0),
                    ),
                    lamp(0.08),
                ],
                dim(),
            )
        },
        0.05,
        0.75,
    );
}

/// An egg, so not round, of triangles with smooth normals.
#[test]
fn a_smooth_mesh() {
    const N: u32 = 24;
    let mut data = MeshData::default();
    for i in 0..=N {
        for j in 0..=2 * N {
            let (a, b) = (
                std::f64::consts::PI * i as f64 / N as f64,
                std::f64::consts::PI * j as f64 / N as f64,
            );
            let n = vec3(a.sin() * b.cos(), a.sin() * b.sin(), a.cos());
            data.positions.push(vec3(0.15 * n.x, 0.15 * n.y, 0.22 + 0.2 * n.z));
            data.normals.push(vec3(n.x / 0.15, n.y / 0.15, n.z / 0.2).normalized());
            if i < N && j < 2 * N {
                let k = i * (2 * N + 1) + j;
                data.triangles
                    .extend([[k, k + 2 * N + 1, k + 1], [k + 1, k + 2 * N + 1, k + 2 * N + 2]]);
            }
        }
    }
    let egg = Mesh::new(data).unwrap();
    agree(
        "egg",
        &|| {
            World::new(
                vec![
                    sheet(0.05),
                    object(egg.clone(), Conductor::new(Metal::Silver, 0.0)),
                    lamp(0.08),
                ],
                dim(),
            )
        },
        0.05,
        0.75,
    );
}

/// What it is for: a lamp the size of a plum, in a glass ball.
#[test]
fn a_small_lamp_leaves_no_specks() {
    let make = || {
        World::new(
            vec![
                sheet(0.1),
                object(
                    Sphere { center: vec3(0.0, 0.0, 0.2), radius: 0.2 },
                    Dielectric::polished(Index::N_BK7),
                ),
                lamp(0.03),
            ],
            dim(),
        )
    };
    let mut old = make();
    old.forget_mirrors();
    let tracer = Some(Arc::new(stream::Stream::default()) as Arc<dyn Tracer>);
    let (a, b) = (measure(&make(), 8.0, &tracer), measure(&old, 8.0, &tracer));
    println!(
        "{:.5} +- {:.5} against {:.5} +- {:.5}, {:.4} of the noise",
        a[0],
        a[1],
        b[0],
        b[1],
        a[2] / b[2]
    );
    assert!(a[2] < 0.5 * b[2]);
}

/// How much light reaches a surface's `wo` by way of the mirror, found either
/// way alone: by the search, and by chance bounces that the search knows of.
#[test]
fn both_ways_alone_agree() {
    let smooth = |alpha| Conductor::new(Metal::Silver, alpha);
    for (name, alpha, at, radius) in [
        ("close by", 0.3, vec3(-0.3, 0.1, 0.0), 0.15),
        ("far off", 0.3, vec3(-0.5, 0.9, 0.0), 0.3),
        ("near the rim", 0.5, vec3(0.5, -0.9, 0.0), 0.3),
        ("satin", 0.1, vec3(-0.35, -0.3, 0.0), 0.3),
    ] {
        let w = World::new(
            vec![
                sheet(alpha),
                object(Sphere { center: vec3(0.0, 0.0, 0.25), radius: 0.25 }, smooth(0.0)),
                lamp(radius),
            ],
            dim(),
        );
        let (l, hit) = (
            Wavelengths::sample(0.4),
            Hit {
                t: 1.0,
                p: at,
                ng: vec3(0.0, 0.0, 1.0),
                ns: vec3(0.0, 0.0, 1.0),
                uv: [0.0; 2],
                time: 0.0,
            },
        );
        let material = &*w.objects[0].material;
        // The way that mirrors towards the ball.
        let to = (vec3(0.0, 0.0, 0.25) - at).normalized();
        let wo = vec3(-to.x, -to.y, to.z);
        const N: u32 = 400_000;
        let mean = |f: &mut dyn FnMut(u32) -> f64| {
            let (mut a, mut b) = (0.0, 0.0);
            for k in 0..N {
                let v = f(k);
                a += v;
                b += v * v;
            }
            let n = N as f64;
            (a / n, ((b / n - (a / n).powi(2)) / n).sqrt())
        };
        let search = mean(&mut |k| {
            let mut rng = Rng::new(1, 0, 0, k);
            let Some(g) = w.glint(&hit, 0, wo, 0.0, &l, &mut rng) else { return 0.0 };
            // Nothing stands before the mirror here, and it must not itself.
            assert!(!w.occluded(&g.shadows[0]), "{name}: the mirror is in its own way");
            if w.occluded(&g.shadows[1]) {
                return 0.0;
            }
            (material.eval(&hit, wo, g.shadows[0].dir, &l).0 * g.value)[0] / g.pdf
        });
        let mut unknown = 0.0;
        let chance = mean(&mut |k| {
            let mut rng = Rng::new(2, 0, 0, k);
            let Some(s) = material.sample(&hit, wo, &l, &mut rng) else { return 0.0 };
            let Some((m, 1)) = w.hit(&trace::world::leave(&hit, s.dir, 0.0)) else { return 0.0 };
            let Some(on) = w.objects[1].material.sample(&m, -s.dir, &l, &mut rng) else {
                return 0.0;
            };
            let Some((end, 2)) = w.hit(&trace::world::leave(&m, on.dir, 0.0)) else { return 0.0 };
            let v = (s.weight * on.weight * w.objects[2].material.emitted(&end, -on.dir, &l))[0];
            if w.glint_pdf(hit.p, 0, (1, m.p), (2, end.p, end.ng), 0.0) > 0.0 {
                v
            } else {
                unknown += v / N as f64;
                0.0
            }
        });
        println!("{name}: {:.5} +- {:.5} by search, {:.5} +- {:.5} by chance, {:.2}% unknown to the search", search.0, search.1, chance.0, chance.1, 100.0 * unknown / chance.0);
        assert!((search.0 - chance.0).abs() < 4.0 * search.1.hypot(chance.1), "{name}");
    }
}

/// Light that skims past a ball: it must not stand in its own way.
#[test]
fn a_ball_is_not_in_its_own_way() {
    let mut found = 0;
    for k in 0..200 {
        let y = 0.26 + 0.002 * k as f64;
        let w = World::new(
            vec![
                sheet(0.3),
                object(
                    Sphere { center: vec3(0.0, 0.0, 0.25), radius: 0.25 },
                    Conductor::new(Metal::Silver, 0.0),
                ),
                object(
                    Disk { center: vec3(-3.0, y, 0.5), normal: vec3(1.0, 0.0, 0.0), radius: 0.01 },
                    Glow { radiance: Arc::new(1.0), two_sided: true },
                ),
            ],
            dim(),
        );
        let hit = Hit {
            t: 1.0,
            p: vec3(3.0, y, 0.0),
            ng: vec3(0.0, 0.0, 1.0),
            ns: vec3(0.0, 0.0, 1.0),
            uv: [0.0; 2],
            time: 0.0,
        };
        for n in 0..20 {
            let Some(g) = w.glint(
                &hit,
                0,
                vec3(0.95, 0.0, 0.3).normalized(),
                0.0,
                &Wavelengths::sample(0.4),
                &mut Rng::new(1, 0, k, n),
            ) else {
                continue;
            };
            found += 1;
            assert!(
                !w.occluded(&g.shadows[0]) && !w.occluded(&g.shadows[1]),
                "past the ball at {y}"
            );
        }
    }
    assert!(found > 1000, "{found}");
}

/// Which mirrors a quick look keeps, over many seeds: 24 yes or no.
fn kept(w: &World, camera: &dyn Camera, s: &Settings) -> usize {
    (0..24)
        .filter(|k| {
            trace::weigh::mirrors(w, camera, &Settings { seed: 1000 + k, ..s.clone() })
                .unwrap_or_else(|| w.clone())
                .has_glints()
        })
        .count()
}

/// A small lamp in a silver ball is searched for, a large one is not: luck
/// finds it as well. Nor is a ball that the camera never sees anything of.
#[test]
fn a_quick_look_tells_where_to_search() {
    let camera = Pinhole::look_at(
        vec3(0.0, -1.0, 0.7),
        vec3(0.0, 0.0, 0.05),
        vec3(0.0, 0.0, 1.0),
        45.0,
        1.5,
    );
    let make = |at: f64, radius: f64| {
        World::new(
            vec![
                sheet(0.1),
                object(
                    Sphere { center: vec3(0.0, at, 0.2), radius: 0.2 },
                    Conductor::new(Metal::Silver, 0.0),
                ),
                lamp(radius),
            ],
            dim(),
        )
    };
    let s = Settings {
        width: 48,
        height: 32,
        samples: 32,
        light_paths: 0.0,
        max_depth: 6,
        ..Settings::default()
    };
    let n = [make(0.0, 0.02), make(0.0, 0.5), make(-40.0, 0.02)].map(|w| kept(&w, &camera, &s));
    println!("small lamp {}, large lamp {}, out of sight {} of 24", n[0], n[1], n[2]);
    assert!(n == [24, 0, 0], "{n:?}");
}

/// A quarter of the light on the near ring of `scenes/gimbal.json` is lamps
/// seen in the gem, by one path in thousands: without the search that light
/// is missing from all but the longest renders. So the look must never miss it.
#[test]
fn the_ring_up_close_keeps_its_highlight() {
    let text = include_str!("../../../scenes/gimbal.json");
    let mut scene = text.to_string();
    for (old, new) in [
        (
            r#""film": { "samples": 64 }"#,
            r#""film": { "width": 128, "height": 72, "samples": 32 }"#,
        ),
        (r#""focal_mm": 65"#, r#""focal_mm": 260"#),
        (r#""f_number": 5.6"#, r#""f_number": 22.4"#),
        (
            r#""target": [0.02, -0.02, 0.094], "focus": [0, -0.02, 0.118]"#,
            r#""target": [0.03, -0.02, 0.118]"#,
        ),
    ] {
        assert!(scene.matches(old).count() == 1, "{old}");
        scene = scene.replace(old, new);
    }
    let stage = ::render::stage::Stage::read(
        &scene,
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../scenes")),
    )
    .unwrap_or_else(|p| panic!("{}", p[0]));
    let world = stage.world(0);
    assert!(world.has_glints());
    let n = kept(&world, &stage.camera(0), &stage.settings(0));
    assert!(n == 24, "{n} of 24");
}

/// Turning the search off by scene changes no light: `spread` has it done.
#[test]
fn the_choice_changes_no_light() {
    let camera = Pinhole::look_at(
        vec3(0.0, -1.0, 0.7),
        vec3(0.0, 0.0, 0.05),
        vec3(0.0, 0.0, 1.0),
        45.0,
        1.5,
    );
    let w = World::new(
        vec![
            sheet(0.1),
            object(
                Sphere { center: vec3(0.0, 0.0, 0.2), radius: 0.2 },
                Conductor::new(Metal::Silver, 0.0),
            ),
            lamp(0.12),
        ],
        dim(),
    );
    let mean = |spread: bool| {
        let v: Vec<f64> = (0..48)
            .map(|k| {
                let s = Settings {
                    width: 48,
                    height: 32,
                    samples: 32,
                    light_paths: 0.0,
                    max_depth: 6,
                    seed: 90 + k,
                    spread,
                    tracer: Some(Arc::new(stream::Stream::default())),
                    ..Settings::default()
                };
                render(&w, &camera, &s).frame.xyz.iter().map(|p| p[1] as f64).sum::<f64>() / 1536.0
            })
            .collect();
        let m = v.iter().sum::<f64>() / v.len() as f64;
        (
            m,
            (v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / (v.len() * (v.len() - 1)) as f64)
                .sqrt(),
        )
    };
    let (a, b) = (mean(true), mean(false));
    println!("{:.6} +- {:.6} by choice, {:.6} +- {:.6} always searched", a.0, a.1, b.0, b.1);
    assert!((a.0 - b.0).abs() < 4.0 * a.1.hypot(b.1) && a.1.hypot(b.1) < 0.01 * a.0);
}
