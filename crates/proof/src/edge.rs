//! How wide a sharp edge of thrown light comes out, in pixels, at the size a
//! finished picture has. Small pictures cannot show this: work that is capped or
//! shared out by picture size looks fine at 96 pixels and blurs at 3840.
//!
//! A mirror throws a lamp's light on a matte floor, and the camera sees the floor
//! in a mirror or through glass. The answer has the lamp's mirror image behind a
//! hole instead: the same light, straight from a lamp, so nothing is blurred.
#![cfg(feature = "render")]
use crate::{report::Check, routes::stage, stats::Acc};
use trace::{Crop, Settings};

/// (name, thrown by a mirror, straight from the lamp's image, row and columns
/// between which the edge lies, as shares of the picture)
pub const VIEWS: [(&str, &str, &str, [f64; 3]); 2] = [
    (
        "in a mirror",
        include_str!("../scenes/edge/mirror-real.json"),
        include_str!("../scenes/edge/mirror-known.json"),
        [0.42, 0.52, 0.68],
    ),
    (
        "through glass",
        include_str!("../scenes/edge/glass-real.json"),
        include_str!("../scenes/edge/glass-known.json"),
        [0.46, 0.36, 0.44],
    ),
];
const HALF: usize = 20;
/// At 540 high; more in bigger pictures, to the same share of them.
const ROWS: usize = 32;
/// Pixels either side of the edge that say how wide it is.
const NEAR: usize = 10;

fn rows(text: &str, h: usize, crop: Crop, change: &dyn Fn(&mut Settings)) -> Vec<Vec<f64>> {
    let mut s = stage(text);
    (s.scene.film.width, s.scene.film.height) = (h as u32 * 16 / 9, h as u32);
    let mut set = Settings { filter: 0.5, crop: Some(crop), adaptive: false, ..s.settings(0) };
    crate::routes::changed(&mut set, change);
    let f = trace::render(&s.world(0), &s.camera(0), &set).frame;
    f.xyz.chunks(f.width).map(|r| r.iter().map(|p| p[1] as f64).collect()).collect()
}

/// Share of a disk of radius 1 that lies left of x.
fn left(x: f64) -> f64 {
    let x = x.clamp(-1.0, 1.0);
    0.5 + (x * (1.0 - x * x).sqrt() + x.asin()) / std::f64::consts::PI
}

/// `p` seen through a disk of radius r pixels.
fn blurred(p: &[f64], r: f64) -> Vec<f64> {
    if r < 0.05 {
        return p.to_vec();
    }
    let reach = r.ceil() as i64 + 1;
    let w: Vec<f64> =
        (-reach..=reach).map(|k| left((k as f64 + 0.5) / r) - left((k as f64 - 0.5) / r)).collect();
    (0..p.len() as i64)
        .map(|i| {
            (-reach..=reach)
                .zip(&w)
                .map(|(k, w)| w * p[(i + k).clamp(0, p.len() as i64 - 1) as usize])
                .sum()
        })
        .collect()
}

/// Radius in pixels of the disk that turns the answer into the picture, and how
/// much light the picture has for the answer's 1. One entry per run in each.
pub fn spread(
    view: usize,
    h: usize,
    samples: u32,
    runs: u64,
    change: &dyn Fn(&mut Settings),
) -> (Acc, Acc, Vec<f64>, Vec<f64>) {
    spread_by(view, h, runs, &mut |real, crop, run| {
        rows(real, h, crop, &|s| {
            s.samples = samples;
            s.seed = 500 + run * 977;
            change(s)
        })
    })
}

/// The same through our lens that is traced glass by glass, at f/16.
pub fn spread_real(
    view: usize,
    h: usize,
    runs: u64,
    shoot: &mut dyn FnMut(&str, Crop, u64) -> Vec<Vec<f64>>,
) -> (Acc, Acc, Vec<f64>, Vec<f64>) {
    let real = |text: &str| {
        let to = text.replacen("\"camera\": {", "\"camera\": { \"lens\": \"double gauss\",", 1);
        assert!(to != text && to.contains("\"f_number\": 2000"));
        to.replace("\"f_number\": 2000", "\"f_number\": 16")
    };
    spread_of(view, &real(VIEWS[view].2), h, runs, &mut |text, crop, run| {
        shoot(&real(text), crop, run)
    })
}
/// Part of a picture by our own engines, `film.gather` on.
pub fn part(text: &str, h: usize, crop: Crop, samples: u32, run: u64) -> Vec<Vec<f64>> {
    rows(text, h, crop, &|s| {
        s.samples = samples;
        s.seed = 500 + run * 977
    })
}

/// `shoot` renders that part of the scene in a picture `h` high, as rows of brightness.
pub fn spread_by(
    view: usize,
    h: usize,
    runs: u64,
    shoot: &mut dyn FnMut(&str, Crop, u64) -> Vec<Vec<f64>>,
) -> (Acc, Acc, Vec<f64>, Vec<f64>) {
    spread_of(view, VIEWS[view].2, h, runs, shoot)
}
fn spread_of(
    view: usize,
    known: &str,
    h: usize,
    runs: u64,
    shoot: &mut dyn FnMut(&str, Crop, u64) -> Vec<Vec<f64>>,
) -> (Acc, Acc, Vec<f64>, Vec<f64>) {
    let (_, real, _, [y, x0, x1]) = VIEWS[view];
    let w = h * 16 / 9;
    let answer = |crop: Crop, h: usize, samples: u32| {
        rows(known, h, crop, &|s| {
            s.samples = samples;
            s.light_paths = 0.0;
            s.gather = false;
            s.seed = 3
        })
    };
    // Steepest step in that row, first in a small picture and then at full size.
    let steepest = |r: &[f64]| {
        (2..r.len() - 2)
            .max_by(|&a, &b| (r[a + 2] - r[a - 2]).abs().total_cmp(&(r[b + 2] - r[b - 2]).abs()))
            .unwrap()
    };
    let mut x = (x0, x1);
    for size in [270, h] {
        let wide = size * 16 / 9;
        let from = (x.0 * wide as f64) as usize;
        let row = (y * size as f64) as usize;
        let r = answer(
            Crop { x0: from, y0: row, x1: (x.1 * wide as f64) as usize, y1: row + 1 },
            size,
            256,
        );
        let at = (from + steepest(&r[0])) as f64 / wide as f64;
        x = (at - 6.0 / wide as f64, at + 6.0 / wide as f64);
    }
    let mid = ((x.0 + x.1) / 2.0 * w as f64) as usize;
    let tall = ROWS * h / 540;
    let top = (y * h as f64) as usize - tall / 2;
    let crop = Crop { x0: mid - HALF - 4, y0: top, x1: mid + HALF + 4, y1: top + tall };
    let truth = answer(crop, h, 1024);
    // Rows are slid so that their edges line up.
    let middle: Vec<usize> =
        truth.iter().map(|r| steepest(r).clamp(HALF, r.len() - HALF)).collect();
    let line = |p: &[Vec<f64>]| -> Vec<f64> {
        (0..2 * HALF)
            .map(|i| {
                p.iter().zip(&middle).map(|(r, m)| r[m - HALF + i]).sum::<f64>() / p.len() as f64
            })
            .collect()
    };
    let truth = line(&truth);
    let (mut radius, mut light, mut mean) = (Acc::default(), Acc::default(), vec![0.0; 2 * HALF]);
    for run in 0..runs {
        let ours = line(&shoot(real, crop, run));
        ours.iter().zip(&mut mean).for_each(|(o, m)| *m += o / runs as f64);
        let fit = (0..=60)
            .map(|k| k as f64 * 0.2)
            .map(|r| {
                let b = blurred(&truth, r);
                let (ours, b) = (&ours[HALF - NEAR..HALF + NEAR], &b[HALF - NEAR..HALF + NEAR]);
                let gain = ours.iter().zip(b).map(|(o, b)| o * b).sum::<f64>()
                    / b.iter().map(|b| b * b).sum::<f64>();
                (ours.iter().zip(b).map(|(o, b)| (o - gain * b).powi(2)).sum::<f64>(), r, gain)
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap();
        radius.push(fit.1);
        light.push(fit.2);
    }
    (radius, light, truth, mean)
}

/// The engine promises a radius of at most one pixel from 64 samples on. Two
/// runs know it to about half a pixel.
pub const ALLOWED: f64 = 2.0;
pub fn check(subject: &str, views: &[usize], change: &dyn Fn(&mut Settings)) -> Vec<Check> {
    views.iter().map(|&v| {
        let (r, ..) = spread(v, 2160, 64, 2, change);
        Check::err(subject, format!("sharp edge of thrown light {}, at 4K", VIEWS[v].0), r.mean, ALLOWED, format!("blurred over a radius of {:.1} pixels; 1 is promised, {ALLOWED} allowed for noise", r.mean))
    }).collect()
}
