//! The settings a scene gets if it says nothing: more samples where it is noisy, and light
//! that only luck finds, by way of several polished surfaces, spread over the pixels around.
//! That moves light from pixel to pixel and must neither make nor lose any, so the same
//! scenes are drawn with one plain path after another too. Glint searches that a scene would
//! gain little by are left out as well, which only `spread` does.
#![cfg(feature = "render")]
use crate::{
    glints,
    report::Check,
    routes::*,
    stats::{t_p, Acc},
};
use std::fmt::Write;
use trace::Settings;

/// Two brushed balls that see a small lamp in each other, a glass one and one behind it:
/// most of what lights them comes by luck.
pub fn brushed() -> String {
    r#"{ "film": { "width": 48, "height": 28, "samples": 256, "denoise": false }, "sky": { "even": { "nits": 5 } },
  "camera": { "focal_mm": 45, "f_number": 11, "views": [{ "eye": [0.02, -0.55, 0.25], "target": [0, 0, 0.045] }] },
  "materials": { "floor": { "matte": { "color": 0.3 } }, "silver": { "metal": { "kind": "silver", "roughness": 0.05 } }, "gold": { "metal": { "kind": "gold", "roughness": 0.08 } }, "crown": { "glass": { "kind": "crown" } },
    "lamp": { "light": { "light": { "color": { "blackbody": 5000 }, "nits": 40000 } } } },
  "objects": [ { "name": "floor", "shape": { "plane": {} }, "material": "floor" },
    { "name": "a", "shape": { "sphere": { "center": [-0.055, 0.03, 0.05], "radius": 0.05 } }, "material": "silver" },
    { "name": "b", "shape": { "sphere": { "center": [0.055, 0.03, 0.05], "radius": 0.05 } }, "material": "gold" },
    { "name": "c", "shape": { "sphere": { "center": [0.0, -0.09, 0.03], "radius": 0.03 } }, "material": "crown" },
    { "name": "lamp", "shape": { "sphere": { "center": [-0.2, -0.1, 0.35], "radius": 0.02 } }, "material": "lamp" } ] }"#.into()
}
pub fn scenes() -> Vec<(&'static str, String)> {
    [("brushed balls and a small lamp", brushed())].into_iter().chain(glints::scenes()).collect()
}

/// As `render` has it, but for `gather`, which blurs over a pixel, and these pictures are small.
pub fn usual(s: &mut Settings, spread: bool) {
    s.adaptive = true;
    s.spread = spread;
    s.gather = false;
}

/// What plain paths make of a scene, which takes minutes: `examples/luck answers` keeps it in
/// `refs/luck.txt`, one part for each scene, under a number made from the scene.
pub fn answer(text: &str) -> Vec<Vec<[f64; 3]>> {
    let s = stage(text);
    (0..24).map(|k| plain(&s, 4096, 170_000 + k).blocks).collect()
}
fn mark(text: &str) -> String {
    format!(
        "scene {:016x}",
        text.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3))
    )
}
pub fn answers() -> String {
    let mut out = String::new();
    for (_, text) in scenes() {
        writeln!(out, "{}", mark(&text)).unwrap();
        for r in answer(&text) {
            writeln!(
                out,
                "{}",
                r.iter().flatten().map(|v| format!("{v:.5e}")).collect::<Vec<_>>().join(" ")
            )
            .unwrap();
        }
    }
    out
}
fn stored(text: &str) -> Vec<Vec<[f64; 3]>> {
    let mark = mark(text);
    let part = include_str!("../refs/luck.txt")
        .lines()
        .skip_while(|l| *l != mark)
        .skip(1)
        .take_while(|l| !l.starts_with("scene"));
    let runs: Vec<Vec<[f64; 3]>> = part
        .map(|l| {
            l.split(' ')
                .map(|v| v.parse().unwrap())
                .collect::<Vec<f64>>()
                .chunks(3)
                .map(|c| [c[0], c[1], c[2]])
                .collect()
        })
        .collect();
    assert!(!runs.is_empty(), "this scene changed: `luck answers > crates/proof/refs/luck.txt`");
    runs
}

pub fn check(subject: &str, runs: u32, change: impl Fn(&mut Settings)) -> Vec<Check> {
    scenes()
        .iter()
        .flat_map(|(what, text)| {
            let s = stage(text);
            verdicts(
                subject,
                &format!("usual settings: {what}"),
                &rendered(&s, 256, 108_000, runs, |s| {
                    usual(s, true);
                    change(s)
                }),
                &stored(text),
            )
        })
        .chain(kept(subject, 1600))
        .collect()
}

/// The same samples with that light spread and not: all other noise is gone, so this sees a
/// loss of a quarter of what was spread, which the pictures themselves can't show: it is
/// half a percent of their light.
pub fn kept(subject: &str, runs: u64) -> Vec<Check> {
    let s = stage(&brushed());
    let (w, c) = (s.world(0), s.camera(0));
    let (mut d, mut all) = ([Acc::default(); 3], [Acc::default(); 3]);
    for seed in 0..runs {
        let sum = |spread| {
            let f = trace::render(
                &w,
                &c,
                &Settings {
                    samples: 32,
                    seed,
                    spread,
                    weigh: false,
                    adaptive: false,
                    gather: false,
                    ..s.settings(0)
                },
            )
            .frame;
            [0, 1, 2].map(|k| f.xyz.iter().map(|p| p[k] as f64).sum::<f64>())
        };
        let (on, off) = (sum(true), sum(false));
        for k in 0..3 {
            d[k].push(on[k] - off[k]);
            all[k].push(off[k]);
        }
    }
    (0..3)
        .map(|k| {
            Check::p(
                subject,
                format!("lucky light is spread, not lost, {}", ["X", "Y", "Z"][k]),
                t_p(d[k].mean / d[k].sem(), d[k].n - 1.0),
                format!(
                    "{:+.4} \u{b1} {:.4}% of all light",
                    d[k].mean / all[k].mean * 100.0,
                    d[k].sem() / all[k].mean * 100.0
                ),
            )
        })
        .collect()
}

/// All light of a picture, with light spread or not: mean and error.
pub fn total(text: &str, samples: u32, first: u64, runs: u32, spread: bool) -> (Acc, f64) {
    let (mut all, mut each) = (Acc::default(), vec![]);
    for r in rendered(&stage(text), samples, first, runs, |s| usual(s, spread)) {
        all.push(r.iter().map(|b| b[1]).sum());
        each.push(r);
    }
    // How noisy a block is, in the middle.
    let mut n: Vec<f64> = (0..each[0].len())
        .map(|b| {
            let mut a = Acc::default();
            each.iter().for_each(|r| a.push(r[b][1]));
            a.var().sqrt() / a.mean
        })
        .collect();
    n.sort_by(f64::total_cmp);
    (all, n[n.len() * 9 / 10])
}
