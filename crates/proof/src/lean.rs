//! Does adaptive sampling lean? It spends samples by what the first ones saw. A
//! pixel that was lucky then looks noisy, gets more, and its luck is watered down;
//! an unlucky one keeps its dark start. The picture comes out too dark, most where
//! light is rare and strong, so that is the scene: a lamp that only luck finds.
#![cfg(feature = "render")]
use crate::{
    report::Check,
    routes::stage,
    stats::{t_p, Acc},
};
use trace::Settings;

pub const LUCK: &str = include_str!("../scenes/luck.json");

fn totals(
    samples: u32,
    runs: u64,
    first: u64,
    adaptive: bool,
    change: &impl Fn(&mut Settings),
) -> Acc {
    let s = stage(LUCK);
    let (world, camera) = (s.world(0), s.camera(0));
    let mut a = Acc::default();
    for seed in first..first + runs {
        let mut set = Settings { filter: 0.5, seed, samples, adaptive, ..s.settings(0) };
        change(&mut set);
        a.push(trace::render(&world, &camera, &set).frame.xyz.iter().map(|p| p[1] as f64).sum());
    }
    a
}

pub fn check(subject: &str, change: impl Fn(&mut Settings)) -> Vec<Check> {
    let plain = totals(1024, 80, 90_000, false, &|_| ());
    [64, 256]
        .map(|samples| {
            let a = totals(samples, 65_536 / samples as u64, 100, true, &change);
            let (va, vb) = (a.sem().powi(2), plain.sem().powi(2));
            let (d, e) = (a.mean - plain.mean, (va + vb).sqrt());
            let nu = (va + vb).powi(2) / (va * va / (a.n - 1.0) + vb * vb / (plain.n - 1.0));
            Check::p(
                subject,
                format!("adaptive sampling does not lean, {samples} samples"),
                t_p(d / e, nu),
                format!(
                    "{:+.2} \u{b1} {:.2}% of the light",
                    d / plain.mean * 100.0,
                    e / plain.mean * 100.0
                ),
            )
        })
        .to_vec()
}
