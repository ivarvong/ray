//! Light that metal or glass throws on a matte surface, seen by way of a
//! mirror: added up from what landed close by, against paths that find the lamp
//! themselves. Lamps are large, so that those manage in the end.

use look::{
    material::{Conductor, Dielectric, Diffuse},
    optics::{Index, Metal},
};
use spectra::*;
use std::sync::Arc;
use trace::basic::{EvenSky, Glow, Pinhole};
use trace::*;

fn object(shape: impl Shape + 'static, material: impl Material + 'static) -> Object {
    Object { shape: Arc::new(shape), material: Arc::new(material) }
}

/// The mirror shows the camera a table that light from the ball falls on.
fn scene(table: impl Shape + 'static, ball: impl Material + 'static) -> World {
    World::new(
        vec![
            object(table, Diffuse::new(0.6)),
            object(Sphere { center: vec3(0.0, 0.0, 0.7), radius: 0.4 }, ball),
            object(
                Disk { center: vec3(0.0, 2.0, 1.0), normal: vec3(0.0, -1.0, 0.0), radius: 2.0 },
                Conductor::new(Metal::Silver, 0.0),
            ),
            object(
                Disk {
                    center: vec3(-2.0, 0.0, 2.2),
                    normal: vec3(1.3, 0.0, -1.0).normalized(),
                    radius: 0.5,
                },
                Glow { radiance: Arc::new(30.0), two_sided: false },
            ),
        ],
        Arc::new(EvenSky(Arc::new(0.02))),
    )
}
fn table() -> Disk {
    Disk { center: vec3(0.0, 0.0, 0.0), normal: vec3(0.0, 0.0, 1.0), radius: 1.8 }
}

const SIZE: (usize, usize) = (96, 64);

/// Every pixel's mean over many small pictures, and the variance of one.
fn pixels(w: &World, shutter: f64, gather: bool, samples: u32, runs: u32) -> Vec<[f64; 2]> {
    // Where the light falls, as the mirror shows it, and past the ball.
    let mut cam =
        Pinhole::look_at(vec3(0.0, -4.0, 2.6), vec3(1.0, 4.0, 0.0), vec3(0.0, 0.0, 1.0), 7.0, 1.5);
    cam.shutter = (0.0, shutter);
    let seen: Vec<Vec<f64>> = (0..runs)
        .map(|k| {
            let s = Settings {
                width: SIZE.0,
                height: SIZE.1,
                samples,
                light_paths: 16.0,
                max_depth: 8,
                stratified: false,
                gather,
                seed: 7 + k as u64,
                ..Settings::default()
            };
            render(w, &cam, &s).frame.xyz.iter().map(|p| p[1] as f64).collect()
        })
        .collect();
    (0..seen[0].len())
        .map(|i| {
            let mean = seen.iter().map(|v| v[i]).sum::<f64>() / runs as f64;
            [mean, seen.iter().map(|v| (v[i] - mean).powi(2)).sum::<f64>() / (runs - 1) as f64]
        })
        .collect()
}

/// Checks that light is neither lost nor moved by much, and that less than
/// `noise` of the variance is left at the same number of paths.
fn agree(name: &str, w: World, shutter: f64, noise: f64) {
    const RUNS: u32 = 16;
    const SAMPLES: [u32; 2] = [128, 64];
    let (slow, fast) =
        (pixels(&w, shutter, false, SAMPLES[0], RUNS), pixels(&w, shutter, true, SAMPLES[1], RUNS));
    let sum = |p: &[[f64; 2]], j: usize| p.iter().map(|p| p[j]).sum::<f64>();
    let (a, b, va, vb) = (sum(&slow, 0), sum(&fast, 0), sum(&slow, 1), sum(&fast, 1));
    let left = vb * SAMPLES[1] as f64 / (va * SAMPLES[0] as f64);
    // What the noise does not explain of the squared difference, pixel by pixel.
    let apart = slow.iter().zip(&fast).map(|(s, f)| (s[0] - f[0]).powi(2)).sum::<f64>()
        - (va + vb) / RUNS as f64;
    let moved = (apart.max(0.0) / slow.len() as f64).sqrt() / (a / slow.len() as f64);
    let error = ((va + vb) / RUNS as f64).sqrt() / a;
    println!(
        "{name}: light in ratio {:.4} +- {error:.4}, moved {:.2}%, noise left {left:.3}",
        b / a,
        100.0 * moved
    );
    // Near an edge of the table, what would have landed past it is missed.
    assert!((b / a - 1.0).abs() < 4.0 * error + 0.005, "{name}: {a} against {b}");
    assert!(moved < 0.05, "{name}: pixels are {:.1}% off", 100.0 * moved);
    assert!(left < noise, "{name}: {left} of the noise is left");
}

/// So much light in one place, from so large a lamp, is easy for both.
#[test]
fn glass_ball_on_a_table() {
    agree("glass", scene(table(), Dielectric::polished(Index::N_SF11)), 0.0, 1.2);
}
#[test]
fn metal_ball_on_a_table() {
    agree("metal", scene(table(), Conductor::new(Metal::Gold, 0.1)), 0.0, 0.7);
}

/// A plate cast in a glass ball: what lands there has come in and not gone out.
#[test]
fn a_plate_inside_glass() {
    agree(
        "inside",
        World::new(
            vec![
                object(
                    Disk { center: vec3(1.0, 4.0, 0.0), normal: vec3(0.0, 0.0, 1.0), radius: 0.9 },
                    Diffuse::new(0.6),
                ),
                object(
                    Sphere { center: vec3(1.0, 4.0, 0.0), radius: 1.0 },
                    Dielectric::polished(Index::N_SF11),
                ),
                object(
                    Disk { center: vec3(1.0, 4.0, 3.0), normal: vec3(0.0, 0.0, -1.0), radius: 0.5 },
                    Glow { radiance: Arc::new(30.0), two_sided: false },
                ),
            ],
            Arc::new(EvenSky(Arc::new(0.02))),
        ),
        0.0,
        0.6,
    );
}

fn sliding(way: f64) -> World {
    let at = |x: f64| Pose { translate: vec3(x, 0.0, 0.0), ..Pose::IDENTITY };
    let table = Instance::moving(
        Arc::new(Disk { radius: 0.5, ..table() }),
        vec![(0.0, at(1.0 - 0.5 * way)), (0.02, at(1.0 + 0.5 * way))],
        (0.0, 0.02),
    )
    .expect("two keys");
    scene(table, Conductor::new(Metal::Gold, 0.1))
}
#[test]
fn a_table_that_slides_a_little() {
    agree("slow", sliding(0.05), 0.02, 0.75);
}
/// By its own width: most of the time any place on its way is empty.
#[test]
fn a_table_that_slides_away() {
    agree("fast", sliding(1.0), 0.02, 2.0);
}

/// Noise of a small picture of a clear ball on a table, lit by a lamp so many
/// metres wide, as the variance of its colours.
fn clear_ball(lamp: f64, gather: bool, samples: u32) -> f64 {
    let w = World::new(
        vec![
            object(
                Plane { point: vec3(0.0, 0.0, 0.0), normal: vec3(0.0, 0.0, 1.0) },
                Diffuse::new(0.5),
            ),
            object(
                Sphere { center: vec3(0.0, 0.0, 0.03), radius: 0.03 },
                Dielectric::polished(Index::N_BK7),
            ),
            // Out of sight, takes most light paths, as the rest of a real scene does.
            object(
                Sphere { center: vec3(0.0, 4.0, 1.0), radius: 1.0 },
                Conductor::new(Metal::Silver, 0.0),
            ),
            object(
                Disk {
                    center: vec3(-0.7, 0.0, 0.4),
                    normal: vec3(0.85, 0.0, -0.5).normalized(),
                    radius: lamp / 2.0,
                },
                Glow { radiance: Arc::new(5.0 / (lamp * lamp)), two_sided: true },
            ),
        ],
        Arc::new(EvenSky(Arc::new(0.3))),
    );
    let cam = Pinhole::look_at(
        vec3(0.0, -0.98, 0.66),
        vec3(0.0, 0.0, 0.03),
        vec3(0.0, 0.0, 1.0),
        2.2,
        1.5,
    );
    const RUNS: usize = 12;
    let runs: Vec<Vec<[f32; 3]>> = (0..RUNS)
        .map(|k| {
            let s = Settings {
                width: 48,
                height: 32,
                samples,
                light_paths: 16f64.max(samples as f64 / 6.0),
                seed: 40 + k as u64,
                gather,
                ..Settings::default()
            };
            render(&w, &cam, &s).frame.xyz
        })
        .collect();
    (0..runs[0].len())
        .map(|i| {
            let light = runs.iter().map(|r| r[i][1] as f64).sum::<f64>() / RUNS as f64;
            [0, 2]
                .map(|c| {
                    let m = runs.iter().map(|r| r[i][c] as f64).sum::<f64>() / RUNS as f64;
                    runs.iter().map(|r| ((r[i][c] as f64 - m) / light).powi(2)).sum::<f64>()
                })
                .iter()
                .sum::<f64>()
        })
        .sum::<f64>()
        / (runs[0].len() * (RUNS - 1)) as f64
}

/// Large lamps are easy to find from the camera. What landed is the same for all
/// samples of a pixel, so it must not stand in for them: that left coloured
/// blotches in clear glass which no number of samples removed.
#[test]
fn a_large_lamp_leaves_no_blotches() {
    let (alone, few, many) =
        (clear_ball(0.6, false, 512), clear_ball(0.6, true, 128), clear_ball(0.6, true, 512));
    println!("large lamp: {:.2} times the variance of camera paths alone, {:.2} of it left at 4 times the samples", many / alone, many / few);
    assert!(many < 1.15 * alone, "{many} against {alone}");
    assert!(many < 0.35 * few, "{many} against {few}");
}

/// Small ones are left to what landed, and more of that comes with more samples.
#[test]
fn a_small_lamp_gets_cleaner_with_samples() {
    let (few, many) = (clear_ball(0.02, true, 128), clear_ball(0.02, true, 512));
    println!("small lamp: {:.2} of the variance left at 4 times the samples", many / few);
    assert!(many < 0.5 * few, "{many} against {few}");
}

/// Big pictures and many samples take rounds, so that landed light needs no more
/// room, and none of it spreads further than a pixel.
#[test]
fn no_wider_than_a_pixel_at_any_size() {
    for (width, height) in [(960, 540), (1920, 1080), (3840, 2160), (7680, 4320)] {
        for samples in [64, 96, 256, 600, 4096] {
            let s = Settings {
                width,
                height,
                samples,
                light_paths: 16f64.max(samples as f64 / 6.0),
                ..Settings::default()
            };
            let plan = near::Plan::of(&s);
            // At 8K a few samples are too few for all the rounds.
            let most = if width > 3840 && samples < 256 { 2.05 } else { 1.001 };
            assert!(
                plan.reach <= most && plan.paths <= 1 << 21,
                "{width}x{height}, {samples} samples: {plan:?}"
            );
        }
    }
}

/// Rounds bring the light that one big one does, whoever works on them.
#[test]
fn rounds_add_up() {
    let w = scene(table(), Conductor::new(Metal::Gold, 0.1));
    let cam =
        Pinhole::look_at(vec3(0.0, -4.0, 2.6), vec3(1.0, 4.0, 0.0), vec3(0.0, 0.0, 1.0), 7.0, 1.5);
    let s = Settings {
        width: SIZE.0,
        height: SIZE.1,
        samples: 256,
        adaptive: true,
        gather: true,
        round: 2000,
        ..Settings::default()
    };
    assert_eq!(near::Plan::of(&s).rounds, 13);
    let sum = |i: &Image| i.frame.xyz.iter().map(|p| p[1] as f64).sum::<f64>();
    let of = |round: u32| -> Vec<f64> {
        (0..12)
            .map(|k| sum(&render(&w, &cam, &Settings { round, seed: 70 + k, ..s.clone() })))
            .collect()
    };
    let mean = |v: &[f64]| {
        let m = v.iter().sum::<f64>() / v.len() as f64;
        (m, v.iter().map(|x| (x - m).powi(2)).sum::<f64>() / (v.len() - 1) as f64 / v.len() as f64)
    };
    let ((a, va), (b, vb)) = (mean(&of(1 << 21)), mean(&of(2000)));
    println!("one round {a:.1} +- {:.1}, 13 rounds {b:.1} +- {:.1}", va.sqrt(), vb.sqrt());
    assert!(
        (a - b).abs() < 4.0 * (va + vb).sqrt() && (va + vb).sqrt() < 0.01 * a,
        "{a} against {b}"
    );
    let (one, many) =
        (render(&w, &cam, &Settings { round: 1 << 21, ..s.clone() }), render(&w, &cam, &s));
    assert_eq!(many.frame.xyz, render(&w, &cam, &Settings { threads: 3, ..s }).frame.xyz);
    assert!(
        (many.stats.paths as f64 / one.stats.paths as f64 - 1.0).abs() < 0.02,
        "{:?} {:?}",
        many.stats,
        one.stats
    );
}

/// Light that crosses two polished surfaces is only as clean as the number of
/// light paths, so that number has to follow the samples unless a scene sets it.
#[test]
fn light_paths_follow_the_samples() {
    let paths = |film: &str| {
        ::render::stage::Stage::read(&format!(r#"{{ "film": {film}, "camera": {{ "views": [{{ "eye": [0, -1, 1], "target": [0, 0, 0] }}] }}, "materials": {{ "m": {{ "matte": {{ "color": 0.5 }} }} }}, "objects": [{{ "name": "a", "shape": {{ "plane": {{}} }}, "material": "m" }}] }}"#), spectra::host::Handed::default()).unwrap_or_else(|p| panic!("{p:?}")).settings(0).light_paths
    };
    assert_eq!(
        [
            paths(r#"{ "samples": 64 }"#),
            paths(r#"{ "samples": 600 }"#),
            paths(r#"{ "samples": 600, "light_paths": 0 }"#)
        ],
        [16.0, 100.0, 0.0]
    );
}

/// Batches followed one at a time, in any order and as bytes, make the same.
#[test]
fn pieces_make_the_same() {
    use trace::near::{Near, Piece};
    let w = scene(table(), Conductor::new(Metal::Silver, 0.0));
    let cam =
        Pinhole::look_at(vec3(0.0, -4.0, 2.6), vec3(1.0, 4.0, 0.0), vec3(0.0, 0.0, 1.0), 7.0, 1.5);
    let s = Settings {
        width: SIZE.0,
        height: SIZE.1,
        samples: 128,
        light_paths: 64.0,
        round: 10_000,
        gather: true,
        ..Settings::default()
    };
    let shot = Shot::new(&w, &cam, &s);
    let n = Near::batches(&s);
    assert!(shot.rounds() > 2 && n == 3, "{} rounds of {n}", shot.rounds());
    for round in 0..3 {
        let mut pieces: Vec<Piece> = (0..n).rev().map(|k| Near::follow(&shot, round, k)).collect();
        pieces.reverse();
        assert_eq!(pieces[1], Near::follow(&shot, round, 1));
        let whole = Near::new(&shot, round, &()).unwrap();
        assert!(Near::of(&shot, &pieces).unwrap() == whole);
        // At most one from each path.
        assert!(
            pieces.iter().map(|p| p.landed.len()).sum::<usize>() > 0
                && pieces.iter().all(|p| p.landed.len() <= 4096 * 68)
        );
        // What was cut off, is missing or is no number at all is refused.
        assert!(Near::of(&shot, &pieces[1..]).is_none());
        let mut bad = pieces.clone();
        bad[0].landed.pop();
        assert!(Near::of(&shot, &bad).is_none());
        let mut bad = pieces.clone();
        bad[0].landed[..4].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(Near::of(&shot, &bad).is_none());
    }
}

/// How far to look is a pixel's width through a real lens too. Taken from rays
/// that were not neighbours it was twenty times that, which smeared the light,
/// lost some, and took most of the time.
#[test]
fn a_real_lens_looks_no_further() {
    let text = include_str!("../../../scenes/first.json")
        .replace(r#""f_number": 4"#, r#""f_number": 4, "lens": "double gauss""#);
    assert!(text.contains("double gauss"), "the scene has another camera now");
    let stage =
        ::render::stage::Stage::read(&text, std::path::Path::new(".")).expect("a good scene");
    let (world, camera) = (stage.world(0), stage.camera(0));
    const RUNS: u64 = 24;
    let light = |gather: bool| {
        let runs: Vec<f64> = (0..RUNS)
            .map(|k| {
                let s = Settings {
                    width: 96,
                    height: 54,
                    samples: 64,
                    light_paths: 64.0,
                    adaptive: false,
                    gather,
                    seed: 300 + k,
                    ..stage.settings(0)
                };
                render(&world, &camera, &s).frame.xyz.iter().map(|p| p[1] as f64).sum()
            })
            .collect();
        let mean = runs.iter().sum::<f64>() / RUNS as f64;
        [mean, runs.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / ((RUNS - 1) * RUNS) as f64]
    };
    let (a, b) = (light(false), light(true));
    let (ratio, error) = (b[0] / a[0], (a[1] + b[1]).sqrt() / a[0]);
    println!("through a real lens: light in ratio {ratio:.4} +- {error:.4}");
    assert!((ratio - 1.0).abs() < 3.0 * error + 0.001, "{ratio} +- {error}");
}

/// Light thrown by a mirror on the floor and seen in another, from a lamp of this
/// radius. As bright at any size.
fn mirrors(lens: &str, f: f64, lamp: f64) -> ::render::stage::Stage {
    let text = format!(
        r#"{{ "film": {{ "adaptive": false, "light_paths": 64 }}, "camera": {{ {lens} "focal_mm": 40, "f_number": {f}, "views": [{{ "eye": [-0.03, -0.45, 0.06], "target": [-0.03, 0.2, 0.13] }}] }},
        "sky": {{ "even": {{ "nits": 0 }} }},
        "materials": {{ "floor": {{ "matte": {{ "color": 0.6 }} }}, "silver": {{ "metal": {{ "kind": "silver" }} }}, "lamp": {{ "light": {{ "light": {{ "nits": {} }} }} }} }},
        "objects": [{{ "name": "floor", "shape": {{ "plane": {{}} }}, "material": "floor" }},
            {{ "name": "thrower", "shape": {{ "quad": {{ "corner": [-0.15, -0.05, 0.02], "u": [0, 0.1, 0], "v": [0, 0, 0.08] }} }}, "material": "silver" }},
            {{ "name": "lamp", "shape": {{ "sphere": {{ "center": [0.25, 0, 0.3], "radius": {lamp} }} }}, "material": "lamp" }},
            {{ "name": "shown", "shape": {{ "quad": {{ "corner": [-0.23, 0.2, 0.05], "u": [0.4, 0, 0], "v": [0, -0.12, 0.2] }} }}, "material": "silver" }}] }}"#,
        40.0 / (lamp * lamp)
    );
    ::render::stage::Stage::read(&text, std::path::Path::new("."))
        .unwrap_or_else(|p| panic!("{:?}", p.iter().map(|p| p.to_string()).collect::<Vec<_>>()))
}
fn seen(
    stage: &::render::stage::Stage,
    camera: &dyn Camera,
    gather: bool,
    samples: u32,
) -> Vec<[f32; 3]> {
    render(
        &stage.world(0),
        camera,
        &Settings { width: 96, height: 54, samples, gather, ..stage.settings(0) },
    )
    .frame
    .xyz
}

/// A real lens stops many rays itself. When the ones that say how wide a pixel is
/// were among them, nothing that landed was kept, at most openings: of a lamp too
/// small for camera paths to find, a mirror then showed next to nothing.
#[test]
fn a_real_lens_keeps_what_landed_at_every_opening() {
    const TINY: f64 = 0.0002;
    /// Large enough for camera paths to find.
    const LARGE: f64 = 0.02;
    let total = |s: &::render::stage::Stage, gather: bool, samples: u32| {
        seen(s, &s.camera(0), gather, samples).iter().map(|p| p[1] as f64).sum::<f64>()
    };
    let ideal = [LARGE, TINY].map(|lamp| total(&mirrors("", 8.0, lamp), true, 256));
    for f in [2.0, 2.8, 4.0, 5.6, 8.0, 11.0, 16.0, 22.0] {
        let [large, tiny] =
            [LARGE, TINY].map(|lamp| mirrors(r#""lens": "double gauss","#, f, lamp));
        for width in [96, 960, 1920, 3840] {
            let (w, c, s) = (
                tiny.world(0),
                tiny.camera(0),
                Settings { width, height: width * 9 / 16, round: 5000, ..tiny.settings(0) },
            );
            assert!(
                near::Near::new(&Shot::new(&w, &c, &s), 0, &()).is_some_and(|n| n.rays > 0),
                "f/{f}, {width} wide: nothing is kept"
            );
        }
        // What the lens lets through, found without: wide open its barrel darkens the picture.
        let lets = total(&large, false, 512) / ideal[0];
        let kept = [total(&large, true, 128) / ideal[0], total(&tiny, true, 128) / ideal[1]];
        println!("f/{f}: {lets:.3} of the light through an ideal lens by camera paths, {:.3} with what landed, {:.3} from a tiny lamp", kept[0], kept[1]);
        assert!(
            kept.iter().all(|k| (k / lets - 1.0).abs() < 0.03),
            "f/{f}: {kept:?} against {lets}"
        );
    }
}

/// Shows only what `through` lets by. `shy` is blocked for the wavelengths that
/// `near` asks with, as if no ray of its own got past.
struct Masked<C> {
    lens: C,
    through: fn([f64; 2]) -> bool,
    shy: bool,
}
impl<C: Camera> Camera for Masked<C> {
    fn ray(&self, film: [f64; 2], l: &Wavelengths, rng: &mut Rng) -> Option<(Ray, f64)> {
        if !(self.through)(film) || self.shy && *l == Wavelengths::sample(0.5) {
            return None;
        }
        self.lens.ray(film, l, rng)
    }
    fn connect(&self, p: Vec3, time: f64, l: &Wavelengths, rng: &mut Rng) -> Option<Connection> {
        self.lens.connect(p, time, l, rng).filter(|c| (self.through)(c.film))
    }
    fn connects(&self) -> bool {
        self.lens.connects()
    }
    fn shutter(&self) -> (f64, f64) {
        self.lens.shutter()
    }
}

/// A lens that shows nothing in the middle is asked elsewhere, and one that is
/// never seen to let a ray by leaves all of the light to camera paths.
#[test]
fn a_lens_that_blocks_the_middle_or_all() {
    let stage = mirrors("", 8.0, 0.0002);
    let total = |through: fn([f64; 2]) -> bool| {
        let all = seen(&stage, &stage.camera(0), true, 64);
        let (masked, mut light) = (
            seen(&stage, &Masked { lens: stage.camera(0), through, shy: false }, true, 64),
            [0.0; 2],
        );
        for (i, (a, m)) in all.iter().zip(&masked).enumerate() {
            // Away from the mask's own edge.
            let film = [((i % 96) as f64 + 0.5) / 96.0, ((i / 96) as f64 + 0.5) / 54.0];
            if [-0.03, 0.03].iter().all(|d| through([film[0] + d, film[1]])) {
                light[0] += a[1] as f64;
                light[1] += m[1] as f64;
            }
        }
        light[1] / light[0]
    };
    let left = total(|film| film[0] < 0.4);
    println!("a lens blocked from the middle on: {left:.3} of the light in what it shows");
    assert!((left - 1.0).abs() < 0.03, "{left}");
    let shy = |gather| {
        seen(&stage, &Masked { lens: stage.camera(0), through: |_| true, shy: true }, gather, 16)
    };
    assert!(shy(true) == shy(false));
}
