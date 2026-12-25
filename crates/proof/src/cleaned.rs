//! Noise removal may blur light, not lose it: all light of a finished picture against the same
//! picture as it was rendered, which other checks hold to the truth. In December 2026 the gem
//! scene lost 1.4% at 64 samples. Not part of a full run until that is
//! fixed: `proof cleaned`.
#![cfg(feature = "render")]
use crate::{report::Check, stats::Acc};
use render::{
    output::{finish, Shot},
    stage::Stage,
};

/// How far off all light may be, as a share: noise removal is a judgement, so not zero, but
/// too little to see.
pub const MAY: f64 = 0.005;

pub fn check(subject: &str, samples: u32, runs: u64) -> Vec<Check> {
    let dir = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../scenes"));
    ["gimbal", "first"]
        .iter()
        .flat_map(|name| {
            let mut s = Stage::read(
                &std::fs::read_to_string(dir.join(format!("{name}.json"))).unwrap(),
                dir,
            )
            .unwrap_or_else(|p| panic!("{}", p[0]));
            (s.scene.film.width, s.scene.film.height, s.scene.film.denoise) = (480, 270, true);
            let (w, c) = (s.world(0), s.camera(0));
            let sum = |f: &[[f32; 3]], k: usize| f.iter().map(|p| p[k] as f64).sum::<f64>();
            let mut lost = [Acc::default(); 3];
            for seed in 0..runs {
                let shot = trace::render(
                    &w,
                    &c,
                    &trace::Settings { samples, seed: 40 + seed, ..s.settings(0) },
                );
                let raw = [0, 1, 2].map(|k| sum(&shot.frame.xyz, k));
                let clean = finish(&s, &[&Shot { frame: shot.frame, guides: shot.guides }], 0, 0);
                for k in 0..3 {
                    lost[k].push(sum(&clean.xyz, k) / raw[k] - 1.0);
                }
            }
            (0..3)
                .map(|k| {
                    Check::err(
                        subject,
                        format!("{name}.json keeps its light, {}", ["X", "Y", "Z"][k]),
                        lost[k].mean.abs(),
                        MAY,
                        format!(
                            "{:+.2} \u{b1} {:.2}% at {samples} samples, {runs} pictures",
                            lost[k].mean * 100.0,
                            lost[k].sem() * 100.0
                        ),
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect()
}
