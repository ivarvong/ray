//! The whole way from a scene file to light on the film, against Mitsuba 3
//! reading the same file on its own: units, lens, glass, metal, sky.
#![cfg(feature = "render")]
use crate::{
    image::{blocks, compare},
    report::Check,
    stats::{mean_p, t_p, Acc},
};
use render::stage::Stage;
use std::path::Path;
use std::sync::Arc;

pub const TABLE: &str = include_str!("../scenes/table.json");
/// Shapes given as triangles: a flint gem and a leaning block.
pub const GEM: &str = include_str!("../scenes/gem.json");
pub const GEM_REF: &str = include_str!("../refs/gem.txt");
pub const TABLE_REF: &str = include_str!("../refs/table.txt");
/// One picture on four shapes, matte and coated.
pub const PICTURES: &str = include_str!("../scenes/pictures.json");
pub const PICTURES_REF: &str = include_str!("../refs/pictures.txt");
/// The files those scenes name, wherever the checks run.
struct Named;
impl spectra::host::Files for Named {
    fn read(&self, name: &str) -> std::io::Result<Vec<u8>> {
        if name == "patches.png" {
            Ok(include_bytes!("../scenes/patches.png").to_vec())
        } else {
            Path::new(".").read(name)
        }
    }
}
/// Shiny things beside each other, for `both_ways`.
pub const GLOSS: &str = include_str!("../scenes/gloss.json");
/// A bare floor of albedo 0.6 under a sky of 1200 nits at the horizon and 300
/// overhead, even in the height of the direction between.
const FLOOR: &str = r#"{ "film": { "width": 64, "height": 36, "adaptive": false }, "camera": { "views": [{ "eye": [0, -0.6, 0.2], "target": [0, 0, 0] }] },
  "sky": { "gradient": { "horizon": { "nits": 1200 }, "zenith": { "nits": 300 } } },
  "materials": { "floor": { "matte": { "color": 0.6 } } }, "objects": [{ "name": "floor", "shape": { "plane": {} }, "material": "floor" }] }"#;

/// Luminance in, luminance out: 0.6 (1200/3 + 300 * 2/3) = 360 nits exactly.
pub fn nits(subject: &str, change: impl Fn(&mut trace::Settings)) -> Check {
    let stage = Stage::read(FLOOR, Path::new(".")).ok().expect("a good scene");
    let (world, camera) = (stage.world(0), stage.camera(0));
    let bare = trace::World::new(vec![], Arc::new(trace::basic::EvenSky(Arc::new(1.0))));
    let mean =
        |f: &spectra::Frame| f.xyz.iter().map(|p| p[1] as f64).sum::<f64>() / f.xyz.len() as f64;
    let mut a = Acc::default();
    for seed in 0..16 {
        let mut s = trace::Settings { seed, samples: 512, filter: 0.5, ..stage.settings(0) };
        change(&mut s);
        // The lens darkens corners by a law of its own; the same rays through an
        // even sky take that out.
        a.push(
            mean(&trace::render(&world, &camera, &s).frame)
                / mean(&trace::render(&bare, &camera, &s).frame)
                * look::color::luminance_unit(),
        );
    }
    // The two CIE tables, 1 nm and 5 nm, agree to 0.006%.
    Check::p(
        subject,
        "floor under a sky, in nits",
        mean_p(&a, 360.0, 1e-4),
        format!("{:.3} ± {:.3}, exact 360", a.mean, a.sem()),
    )
}

const BALL: &str = r#"{ "name": "ball", "shape": { "sphere": { "radius": 1 } }, "material": "m" }"#;
/// Radiance known on paper, over an even sky of 1 seen by the same rays, which
/// takes the lens's falloff out. The view is 0.0007 radians across, so the
/// answer at its middle holds all over.
pub fn exact() -> Vec<(&'static str, String, f64)> {
    let scene = |sky: f64, eye: &str, at: &str, materials: &str, objects: &str| {
        format!(
            r#"{{ "film": {{ "width": 16, "height": 16, "bounces": 200, "adaptive": false }},
        "camera": {{ "focal_mm": 50, "sensor_mm": 0.036, "f_number": 100000, "views": [{{ "eye": {eye}, "target": {at} }}] }},
        "sky": {{ "even": {{ "nits": {sky} }} }}, "materials": {{ {materials} }}, "objects": [{objects}] }}"#
        )
    };
    let furnace = |m: &str, at: &str| scene(100.0, "[0, -4, 0]", at, &format!(r#""m": {m}"#), BALL);
    let floor = r#"{ "name": "floor", "shape": { "plane": {} }, "material": "grey" }"#;
    let lit = |x: f64, lamp: &str| {
        scene(
            0.0,
            &format!("[{x}, -3, 1]"),
            &format!("[{x}, 0, 0]"),
            r#""grey": { "matte": { "color": 0.5 } }, "lamp": { "light": { "light": { "nits": 100 } } }"#,
            &format!(r#"{floor}, {{ "name": "lamp", "shape": {lamp}, "material": "lamp" }}"#),
        )
    };
    let sphere = r#"{ "sphere": { "center": [0, 0, 2], "radius": 0.5 } }"#;
    // Fully visible ball of radius r at distance d: E = πL (r/d)² cosθ.
    let e = |x: f64| {
        let d = (4.0 + x * x).sqrt();
        0.5 * (0.25 / (d * d)) * (2.0 / d)
    };
    // Disk facing the floor: E = πL r²/(r² + h²).
    let disk = 0.5 * 0.25 / (0.25 + 4.0);
    // One corner of a facing a×b rectangle right overhead at height h.
    let (a, b, h) = (1.5f64, 0.8f64, 1.0f64);
    let corner = {
        let (p, q) = ((a * a + h * h).sqrt(), (b * b + h * h).sqrt());
        0.5 / (2.0 * std::f64::consts::PI) * (a / p * (b / p).atan() + b / q * (a / q).atan())
    };
    vec![
        (
            "white furnace, matte, albedo 1",
            furnace(r#"{ "matte": { "color": 1 } }"#, "[0, 0, 0]"),
            1.0,
        ),
        (
            "white furnace, matte, albedo 0.5",
            furnace(r#"{ "matte": { "color": 0.5 } }"#, "[0, 0, 0]"),
            0.5,
        ),
        (
            "flint ball in a furnace is invisible",
            furnace(r#"{ "glass": { "kind": "flint" } }"#, "[0.6, 0, 0]"),
            1.0,
        ),
        (
            "the same near its rim",
            furnace(r#"{ "glass": { "kind": "flint" } }"#, "[0.96, 0, 0]"),
            1.0,
        ),
        (
            "clear coat on white in a furnace",
            furnace(r#"{ "glossy": { "color": 1 } }"#, "[0.6, 0, 0]"),
            1.0,
        ),
        (
            "satin coat on white in a furnace",
            furnace(r#"{ "glossy": { "color": 1, "roughness": 0.3 } }"#, "[0.6, 0, 0]"),
            1.0,
        ),
        ("round lamp, overhead", lit(0.0, sphere), e(0.0)),
        ("round lamp, 45 degrees", lit(2.0, sphere), e(2.0)),
        (
            "disk lamp, overhead",
            lit(0.0, r#"{ "disk": { "center": [0, 0, 2], "normal": [0, 0, -1], "radius": 0.5 } }"#),
            disk,
        ),
        (
            "corner of a quad lamp",
            lit(0.0, r#"{ "quad": { "corner": [0, 0, 1], "u": [0, 0.8, 0], "v": [1.5, 0, 0] } }"#),
            corner,
        ),
    ]
}

/// Relative differences under `rounding` pass. `run` gives blocks for each of `reps` seeds, or says what it cannot do; those
/// words come back beside the checks.
pub fn exact_checks(
    subject: &str,
    rounding: f64,
    run: impl Fn(&Stage, u32, u32) -> Result<Vec<Vec<[f64; 3]>>, String>,
) -> (Vec<Check>, Vec<String>) {
    let mean = |runs: &[Vec<[f64; 3]>]| {
        let mut a = Acc::default();
        runs.iter().for_each(|r| a.push(r.iter().map(|b| b[1]).sum::<f64>() / r.len() as f64));
        a
    };
    let read = |text: &str| {
        Stage::read(text, Path::new(".")).unwrap_or_else(|p| {
            panic!("{:?}\n{text}", p.iter().map(|p| p.to_string()).collect::<Vec<_>>())
        })
    };
    let (mut checks, mut refused) = (vec![], vec![]);
    for (name, text, want) in exact() {
        // The same view of an empty sky: what the lens lets through depends on
        // where it is focused.
        let view = text.split("\"camera\"").nth(1).unwrap().split("\"sky\"").next().unwrap();
        let bare = read(&format!(
            r#"{{ "film": {{ "width": 16, "height": 16, "adaptive": false }}, "camera"{view}"sky": {{ "even": {{ "nits": 100 }} }}, "materials": {{}}, "objects": [] }}"#
        ));
        match run(&read(&text), 4096, 16).and_then(|r| Ok((r, run(&bare, 256, 4)?))) {
            Ok((r, bare)) => {
                let (a, unit) = (mean(&r), mean(&bare).mean);
                let (got, error) = (a.mean / unit, a.sem() / unit);
                let off = (got - want).abs();
                let p = if off <= rounding * want { 1.0 } else { t_p(off / error, a.n - 1.0) };
                checks.push(Check::p(
                    subject,
                    name,
                    p,
                    format!("{got:.6} ± {error:.6}, exact {want:.6}"),
                ));
            }
            Err(e) => refused.push(format!("{name}: {e}")),
        }
    }
    (checks, refused)
}

/// `change` may alter the settings the scene asks for.
pub fn check(
    subject: &str,
    what: &str,
    scene: &str,
    reference: &str,
    first: u32,
    reps: u32,
    change: impl Fn(&mut trace::Settings),
) -> Vec<Check> {
    let stage = Stage::read(scene, Named)
        .unwrap_or_else(|p| panic!("{:?}", p.iter().map(|p| p.to_string()).collect::<Vec<_>>()));
    let (world, camera) = (stage.world(0), stage.camera(0));
    let ours: Vec<_> = (0..reps)
        .map(|k| {
            let mut s = stage.settings(0);
            // The reference has a box filter.
            s.filter = 0.5;
            s.seed = (first + k) as u64;
            change(&mut s);
            blocks(&trace::render(&world, &camera, &s).frame, [1.0; 3])
        })
        .collect();
    against(subject, what, &ours, reference)
}

/// One entry of `ours` per seed.
pub fn against(subject: &str, what: &str, ours: &[Vec<[f64; 3]>], reference: &str) -> Vec<Check> {
    let mut lines = reference.lines();
    let head: Vec<usize> = lines.next().unwrap().split(' ').map(|x| x.parse().unwrap()).collect();
    let rows: Vec<[f64; 3]> = lines
        .map(|l| {
            let mut v = l.split(' ').map(|x| x.parse().unwrap());
            std::array::from_fn(|_| v.next().unwrap())
        })
        .collect();
    let theirs: Vec<_> = rows.chunks(head[0] * head[1] / 16).map(|c| c.to_vec()).collect();
    (0..3)
        .map(|c| {
            compare(
                subject,
                &format!("{what}, {}", ["X", "Y", "Z"][c]),
                ours,
                &theirs,
                head[0] / 4,
                c,
            )
        })
        .collect()
}

/// Paths from the camera alone against paths from both ends. They share only
/// the materials, so light that one of them loses or counts twice shows, and it
/// needs no other renderer. `[camera, both]` give samples to each pixel.
pub fn both_ways(
    subject: &str,
    what: &str,
    scene: &str,
    samples: [u32; 2],
    reps: u32,
    change: impl Fn(&mut trace::Settings),
) -> Vec<Check> {
    let stage = Stage::read(scene, Named)
        .unwrap_or_else(|p| panic!("{:?}", p.iter().map(|p| p.to_string()).collect::<Vec<_>>()));
    let (world, camera) = (stage.world(0), stage.camera(0));
    let runs = |first: u64, samples: u32, light_paths: Option<f64>| -> Vec<_> {
        (0..reps)
            .map(|k| {
                let mut s = trace::Settings {
                    filter: 0.5,
                    seed: first + k as u64,
                    samples,
                    ..stage.settings(0)
                };
                if let Some(l) = light_paths {
                    s.light_paths = l
                }
                change(&mut s);
                blocks(&trace::render(&world, &camera, &s).frame, [1.0; 3])
            })
            .collect()
    };
    let (camera_only, both) = (runs(1000, samples[0], Some(0.0)), runs(2000, samples[1], None));
    (0..3)
        .map(|c| {
            compare(
                subject,
                &format!("{what}, {}", ["X", "Y", "Z"][c]),
                &both,
                &camera_only,
                stage.scene.film.width as usize / 4,
                c,
            )
        })
        .collect()
}

/// Differences in Y by block, percent of the reference, for a look.
pub fn map(scene: &str, reference: &str, samples: u32, reps: u32) {
    let stage = Stage::read(scene, Named).ok().expect("a good scene");
    let (world, camera) = (stage.world(0), stage.camera(0));
    let runs: Vec<_> = (0..reps)
        .map(|k| {
            blocks(
                &trace::render(
                    &world,
                    &camera,
                    &trace::Settings {
                        filter: 0.5,
                        seed: 50 + k as u64,
                        samples,
                        ..stage.settings(0)
                    },
                )
                .frame,
                [1.0; 3],
            )
        })
        .collect();
    let rows: Vec<f64> =
        reference.lines().skip(1).map(|l| l.split(' ').nth(1).unwrap().parse().unwrap()).collect();
    let n = runs[0].len();
    for b in 0..n {
        let o = runs.iter().map(|r| r[b][1]).sum::<f64>() / runs.len() as f64;
        let t = rows.iter().skip(b).step_by(n).sum::<f64>() / (rows.len() / n) as f64;
        print!(
            "{:6.2}{}",
            (o / t - 1.0) * 100.0,
            if (b + 1) % (stage.scene.film.width as usize / 4) == 0 { "\n" } else { "" }
        );
    }
}
