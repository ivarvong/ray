//! Light that metal or glass throws on a matte surface, seen by way of a mirror
//! or through glass: added up from what landed close by, against paths that find
//! the lamp themselves. As `render/tests/near.rs` does for `trace`.

use gpu::{
    agree,
    device::{Device, Reference},
    picture::Renderer,
    scene::{flatten, Flat},
    standin::{StandIn, Way},
    vulkan::Vulkan,
};
use kernel::Tiny;
use std::path::Path;

fn scene(
    camera: &str,
    sky: f64,
    ball: &str,
    lamp: f64,
    objects: &[(&str, &str, &str)],
    size: (u32, u32),
) -> Flat {
    let objects: Vec<String> = objects
        .iter()
        .map(|(name, shape, material)| {
            format!(r#"{{ "name": "{name}", "shape": {shape}, "material": "{material}" }}"#)
        })
        .collect();
    let text = format!(
        r#"{{ "camera": {{ {camera} }}, "sky": {{ "even": {{ "nits": {sky} }} }},
        "materials": {{ "table": {{ "matte": {{ "color": 0.6 }} }}, "ball": {ball}, "mirror": {{ "metal": {{ "kind": "silver", "roughness": 0 }} }}, "lamp": {{ "light": {{ "light": {{ "color": {{ "blackbody": 5600 }}, "nits": {lamp} }} }} }} }},
        "objects": [{}] }}"#,
        objects.join(",")
    );
    flatten(&agree::stage(&text, Path::new("."), Some(size)).unwrap(), 0, Path::new(".")).unwrap()
}
const GLASS: &str = r#"{ "glass": { "kind": "flint", "roughness": 0 } }"#;
const GOLD: &str = r#"{ "metal": { "kind": "gold", "roughness": 0.1 } }"#;
/// The mirror shows the camera a table that light from the ball falls on.
fn mirror(ball: &str, size: (u32, u32)) -> Flat {
    scene(
        r#""focal_mm": 190, "f_number": 1000, "views": [{ "eye": [0, -4, 2.6], "target": [1, 4, 0] }]"#,
        6.0,
        ball,
        9000.0,
        &[
            (
                "table",
                r#"{ "disk": { "center": [0, 0, 0], "normal": [0, 0, 1], "radius": 1.8 } }"#,
                "table",
            ),
            ("ball", r#"{ "sphere": { "center": [0, 0, 0.7], "radius": 0.4 } }"#, "ball"),
            (
                "mirror",
                r#"{ "disk": { "center": [0, 2, 1], "normal": [0, -1, 0], "radius": 2 } }"#,
                "mirror",
            ),
            (
                "lamp",
                r#"{ "disk": { "center": [-2, 0, 2.2], "normal": [1.3, 0, -1], "radius": 0.5 } }"#,
                "lamp",
            ),
        ],
        size,
    )
}

/// Every pixel's mean over many small pictures, and the variance of one.
fn pixels(flat: &Flat, gather: bool, samples: u32, light: f32, runs: u32) -> Vec<[f64; 2]> {
    let mut flat = flat.clone();
    assert!(flat.gathers);
    flat.gathers = gather;
    let d = StandIn::open(Way::Simd(8)).unwrap();
    let mut r = Renderer::new(&d, &flat).unwrap();
    assert!(r.follow_light(&d, &flat, light / samples as f32).unwrap());
    let seen: Vec<Vec<f64>> = (0..runs)
        .map(|k| r.render(7 + k, samples).unwrap().frame.xyz.iter().map(|p| p[1] as f64).collect())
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
fn agrees(name: &str, flat: &Flat, noise: f64) {
    const RUNS: u32 = 16;
    const SAMPLES: [u32; 2] = [128, 64];
    let (slow, fast) =
        (pixels(flat, false, SAMPLES[0], 16.0, RUNS), pixels(flat, true, SAMPLES[1], 16.0, RUNS));
    let sum = |p: &[[f64; 2]], j: usize| p.iter().map(|p| p[j]).sum::<f64>();
    let (a, b, va, vb) = (sum(&slow, 0), sum(&fast, 0), sum(&slow, 1), sum(&fast, 1));
    let left = vb * SAMPLES[1] as f64 / (va * SAMPLES[0] as f64);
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
    assert!((b / a - 1.0).abs() < 4.0 * error + 0.003, "{name}: {a} against {b}");
    assert!(moved < 0.05, "{name}: pixels are {:.1}% off", 100.0 * moved);
    assert!(left < noise, "{name}: {left} of the noise is left");
}
#[test]
fn glass_ball_on_a_table() {
    agrees("glass", &mirror(GLASS, (96, 64)), 1.2);
}
#[test]
fn metal_ball_on_a_table() {
    agrees("metal", &mirror(GOLD, (96, 64)), 0.8);
}

/// A clear ball on a table, by a lamp so many metres wide: the variance of its colours.
fn clear_ball(lamp: f64, gather: bool, samples: u32) -> f64 {
    let flat = scene(
        r#""focal_mm": 500, "f_number": 1000, "views": [{ "eye": [0, -0.98, 0.66], "target": [0, 0, 0.03] }]"#,
        100.0,
        r#"{ "glass": { "kind": "crown", "roughness": 0 } }"#,
        1500.0 / (lamp * lamp),
        &[
            ("table", r#"{ "plane": {} }"#, "table"),
            ("ball", r#"{ "sphere": { "center": [0, 0, 0.03], "radius": 0.03 } }"#, "ball"),
            // Out of sight, takes most light paths, as the rest of a real scene does.
            ("mirror", r#"{ "sphere": { "center": [0, 4, 1], "radius": 1 } }"#, "mirror"),
            (
                "lamp",
                &format!(
                    r#"{{ "disk": {{ "center": [-0.7, 0, 0.4], "normal": [0.85, 0, -0.5], "radius": {} }} }}"#,
                    lamp / 2.0
                ),
                "lamp",
            ),
        ],
        (48, 32),
    );
    let mut flat = flat;
    flat.gathers = gather;
    let d = StandIn::open(Way::Simd(8)).unwrap();
    let mut r = Renderer::new(&d, &flat).unwrap();
    r.follow_light(&d, &flat, 16f32.max(samples as f32 / 6.0) / samples as f32).unwrap();
    const RUNS: usize = 16;
    let runs: Vec<Vec<[f32; 3]>> =
        (0..RUNS).map(|k| r.render(40 + k as u32, samples).unwrap().frame.xyz).collect();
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
/// Large lamps are easy to find from the camera, and what landed is the same for
/// all samples of a pixel: it must not stand in for them.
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

/// Whole pictures, with light that landed: the same on every device.
#[test]
fn pictures_match_bit_for_bit() {
    let base = Path::new(".");
    let small =
        |text: &str| flatten(&agree::stage(text, base, Some((32, 18))).unwrap(), 0, base).unwrap();
    let all = [
        ("mirror", mirror(GOLD, (32, 18))),
        ("gem", small(proof::pipeline::GEM)),
        ("kinds", small(agree::KINDS)),
        ("moving", small(agree::MOVING)),
    ];
    std::thread::scope(|s| {
        for (name, flat) in &all {
            s.spawn(move || {
                let shot = |d: &dyn Device, gather: bool| {
                    let mut flat = flat.clone();
                    flat.gathers &= gather;
                    let mut r = Renderer::new(d, &flat).unwrap();
                    r.follow_light(d, &flat, 1.0).unwrap();
                    let s = r.adapt(3, 32).unwrap();
                    (
                        s.frame.xyz.iter().flatten().map(|v| v.to_bits()).collect::<Vec<u32>>(),
                        s.rays,
                    )
                };
                let want = shot(&Reference(Tiny::Keep), true);
                println!("{name}: gathers {}, {} rays", flat.gathers, want.1);
                if flat.gathers {
                    assert!(
                        want != shot(&StandIn::open(Way::Simd(4)).unwrap(), false),
                        "{name}: nothing was gathered"
                    );
                }
                let mut devices: Vec<Box<dyn Device>> = vec![
                    Box::new(StandIn::open(Way::Metal).unwrap()),
                    Box::new(StandIn::open(Way::Simd(4)).unwrap()),
                ];
                for n in [8, 16] {
                    if let Ok(s) = StandIn::open(Way::Simd(n)) {
                        devices.push(Box::new(s));
                    }
                }
                if let Ok(v) = Vulkan::open() {
                    devices.push(Box::new(v));
                }
                for d in devices {
                    let start = std::time::Instant::now();
                    assert!(shot(&*d, true) == want, "{name}: {}", d.name());
                    println!("  {name}: {:.1} s on {}", start.elapsed().as_secs_f64(), d.name());
                }
            });
        }
    });
}
