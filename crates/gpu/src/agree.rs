//! Whether the kernel shows the same light as the 64-bit renderer and as
//! Mitsuba 3, by `proof`'s own test: mean brightness of every 4x4 block
//! over independent seeds, told apart by their noise.

use crate::device::Device;
use crate::picture::Renderer;
use crate::scene::{balls, flatten, Search};
use proof::{
    image::{blocks, compare},
    pipeline,
    report::Check,
};
use render::stage::Stage;
use std::path::Path;

/// Every shape and material the kernels know.
pub const KINDS: &str = include_str!("kinds.json");
/// Everything in motion while the shutter is open.
pub const MOVING: &str = include_str!("moving.json");

pub type Runs = Vec<Vec<[f64; 3]>>;

/// Reads a scene and gives its picture a new size.
pub fn stage(text: &str, base: &Path, size: Option<(u32, u32)>) -> Result<Stage, String> {
    let mut s = Stage::read(text, base)
        .map_err(|p| p.iter().map(|p| p.to_string()).collect::<Vec<_>>().join("\n"))?;
    if let Some((w, h)) = size {
        (s.scene.film.width, s.scene.film.height) = (w, h);
    }
    Ok(s)
}

/// Blocks from the kernel, one run per seed, with a box filter and `light`
/// paths from the lamps for each from the camera. No light is kept where it
/// lands, in either engine: blocks are small enough for that blur to show.
pub fn kernel(
    d: &dyn Device,
    s: &Stage,
    base: &Path,
    samples: u32,
    seeds: u32,
    light: f32,
) -> Result<Runs, String> {
    let mut flat = flatten(s, 0, base)?;
    flat.gathers = false;
    let mut r = Renderer::new(d, &flat)?;
    r.follow_light(d, &flat, light)?;
    r.filter(0.5)?;
    (0..seeds)
        .map(|k| {
            let shot = r.render(1000 + k, samples)?;
            if shot.broken > 0 {
                return Err(format!("{} samples were not numbers", shot.broken));
            }
            Ok(blocks(&shot.frame, [1.0; 3]))
        })
        .collect()
}

/// The world as `trace` sees it, searching for lamps in the same balls as the kernels
/// and in no other mirrors. What one side searches for and the other meets by luck, once
/// in a million paths, most runs of the other lack: their spread looks smaller than it
/// is, and a test of blocks takes that for a difference in light.
pub fn world(s: &Stage, search: Search) -> trace::World {
    let balls = balls(s, 0, search);
    s.world(0).with_mirrors(|o| balls.contains_key(&(o as usize)))
}
/// Blocks from the 64-bit renderer, whose light paths make caustics clean. Light stays in
/// the pixel where it was found: `spread` and `weigh` are for pictures, not for tests.
pub fn reference(s: &Stage, samples: u32, seeds: u32) -> Runs {
    let (world, camera) = (world(s, Search::Worth), s.camera(0));
    (0..seeds)
        .map(|k| {
            blocks(
                &trace::render(
                    &world,
                    &camera,
                    &trace::Settings {
                        filter: 0.5,
                        seed: 5000 + k as u64,
                        samples,
                        adaptive: false,
                        gather: false,
                        spread: false,
                        weigh: false,
                        tracer: None,
                        ..s.settings(0)
                    },
                )
                .frame,
                [1.0; 3],
            )
        })
        .collect()
}

/// What `proof` keeps of Mitsuba 3: one line of sizes, then blocks run by run.
pub fn mitsuba(text: &str) -> Runs {
    let numbers = |l: &str| {
        l.split(' ').map(|x| x.parse::<f64>().expect("a stored number")).collect::<Vec<_>>()
    };
    let mut lines = text.lines();
    let head = numbers(lines.next().unwrap_or("0 0"));
    let rows: Vec<[f64; 3]> = lines
        .map(|l| {
            let v = numbers(l);
            [v[0], v[1], v[2]]
        })
        .collect();
    rows.chunks((head[0] * head[1] / 16.0) as usize).map(|c| c.to_vec()).collect()
}

/// One check per CIE channel.
pub fn verdicts(what: &str, ours: &Runs, theirs: &Runs, width: u32) -> Vec<Check> {
    (0..3)
        .map(|c| {
            compare(
                "gpu",
                &format!("{what}, {}", ["X", "Y", "Z"][c]),
                ours,
                theirs,
                width as usize / 4,
                c,
            )
        })
        .collect()
}

/// `first` is the text of `scenes/first.json`. `effort` scales the samples.
/// The scenes ask `trace` for 64 light paths a pixel. With 4 a few rare, bright ones
/// carry the light on dim ground: 16 runs then mostly come out 0.5% too dark and
/// take their own noise for smaller than it is.
pub fn check(d: &dyn Device, first: &str, effort: f64) -> Result<Vec<Check>, String> {
    let n = |samples: f64| (samples * effort).max(16.0) as u32;
    let mut out = vec![];
    let s = stage(first, Path::new("."), Some((64, 36)))?;
    out.extend(verdicts(
        "first scene against the 64-bit renderer",
        &kernel(d, &s, Path::new("."), n(8192.0), 16, 0.0)?,
        &reference(&s, n(1024.0), 16),
        64,
    ));
    for (name, scene, refs) in [
        ("table", pipeline::TABLE, pipeline::TABLE_REF),
        ("gem", pipeline::GEM, pipeline::GEM_REF),
        ("kinds", KINDS, ""),
        ("moving", MOVING, ""),
    ] {
        let s = stage(scene, Path::new("."), None)?;
        let theirs = reference(&s, n(1024.0), 16);
        for (light, how) in [(0.0, ""), (0.5, " with light paths")] {
            let ours = kernel(d, &s, Path::new("."), n(8192.0), 16, light)?;
            out.extend(verdicts(
                &format!("{name} scene{how} against the 64-bit renderer"),
                &ours,
                &theirs,
                s.scene.film.width,
            ));
            if !refs.is_empty() {
                out.extend(verdicts(
                    &format!("{name} scene{how} against Mitsuba 3"),
                    &ours,
                    &mitsuba(refs),
                    s.scene.film.width,
                ));
            }
        }
    }
    Ok(out)
}

/// What one engine did in a race: one picture a turn.
#[derive(Default)]
pub struct Laps {
    pub seconds: Vec<f64>,
    pub rays: Vec<f64>,
    y: Vec<Vec<f32>>,
    pub blocks: Runs,
}
/// How noise is measured: the variance of brightness over its square, of the
/// middle pixel, or, as an eye or a screen would, the variance of y / (y + m),
/// where m is the picture's median, over all pixels, the wild ones included.
#[derive(Clone, Copy)]
pub enum Noise {
    Middle,
    Seen,
}

impl Laps {
    fn add(&mut self, f: &spectra::Frame, seconds: f64, rays: u64) {
        self.seconds.push(seconds);
        self.rays.push(rays as f64);
        self.y.push(f.xyz.iter().map(|c| c[1]).collect());
        self.blocks.push(blocks(f, [1.0; 3]));
    }
    pub fn light(&self) -> f64 {
        self.y.iter().flatten().map(|&y| y as f64).sum::<f64>() / self.y.len() as f64
    }
    /// Seconds a turn, and rays a second, over all turns but `skip`.
    fn time(&self, skip: usize) -> f64 {
        let (sum, n) = self
            .seconds
            .iter()
            .enumerate()
            .filter(|t| t.0 != skip)
            .fold((0.0, 0.0), |a, t| (a.0 + t.1, a.1 + 1.0));
        sum / n
    }
    fn speed(&self, skip: usize) -> f64 {
        let (r, s) = self
            .rays
            .iter()
            .zip(&self.seconds)
            .enumerate()
            .filter(|t| t.0 != skip)
            .fold((0.0, 0.0), |a, (_, t)| (a.0 + t.0, a.1 + t.1));
        r / s
    }
    fn noise(&self, how: Noise, skip: usize) -> f64 {
        let runs: Vec<&Vec<f32>> =
            self.y.iter().enumerate().filter(|t| t.0 != skip).map(|t| t.1).collect();
        let (n, size) = (runs.len() as f64, runs[0].len());
        let mean: Vec<f64> =
            (0..size).map(|i| runs.iter().map(|r| r[i] as f64).sum::<f64>() / n).collect();
        let floor = mean.iter().sum::<f64>() / size as f64 * 0.01;
        let mut v: Vec<f64> = (0..size)
            .map(|i| {
                runs.iter().map(|r| (r[i] as f64 - mean[i]).powi(2)).sum::<f64>()
                    / (n - 1.0)
                    / (mean[i] + floor).powi(2)
            })
            .collect();
        v.sort_by(f64::total_cmp);
        if let Noise::Middle = how {
            return v[size / 2];
        }
        let mut sorted = mean.clone();
        sorted.sort_by(f64::total_cmp);
        let m = sorted[size / 2].max(1e-30);
        (0..size)
            .map(|i| {
                let seen = |r: &&Vec<f32>| {
                    let y = r[i].max(0.0) as f64;
                    y / (y + m)
                };
                let a = runs.iter().map(seen).sum::<f64>() / n;
                runs.iter().map(|r| (seen(r) - a).powi(2)).sum::<f64>() / (n - 1.0)
            })
            .sum::<f64>()
            / size as f64
    }
}

/// A number with its 95% range, from leaving out one turn at a time (jackknife).
pub struct Range {
    pub value: f64,
    pub low: f64,
    pub high: f64,
}
fn range(turns: usize, f: impl Fn(usize) -> f64) -> Range {
    let logs: Vec<f64> = (0..turns).map(|k| f(k).ln()).collect();
    let n = turns as f64;
    let mean = logs.iter().sum::<f64>() / n;
    let error = ((n - 1.0) / n * logs.iter().map(|l| (l - mean).powi(2)).sum::<f64>()).sqrt();
    let value = f(usize::MAX);
    // Student's t for n - 1, close enough from n = 5 up (within 1%).
    let t = 1.96 + 2.6 / (n - 1.0) + 2.0 / (n - 1.0).powi(2);
    Range { value, low: value * (-t * error).exp(), high: value * (t * error).exp() }
}
impl std::fmt::Display for Range {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{:.2} ({:.2} to {:.2})", self.value, self.low, self.high)
    }
}

pub struct Race {
    pub ours: Laps,
    pub theirs: Laps,
}
impl Race {
    fn turns(&self) -> usize {
        self.ours.seconds.len()
    }
    pub fn speed(&self, ours: bool) -> Range {
        let l = if ours { &self.ours } else { &self.theirs };
        range(self.turns(), |k| l.speed(k) / 1e6)
    }
    pub fn seconds(&self, ours: bool) -> f64 {
        if ours {
            self.ours.time(usize::MAX)
        } else {
            self.theirs.time(usize::MAX)
        }
    }
    pub fn noise(&self, ours: bool, how: Noise) -> f64 {
        (if ours { &self.ours } else { &self.theirs }).noise(how, usize::MAX).sqrt()
    }
    /// How many times as fast ours comes to the same noise.
    pub fn gain(&self, how: Noise) -> Range {
        range(self.turns(), |k| {
            self.theirs.time(k) * self.theirs.noise(how, k)
                / (self.ours.time(k) * self.ours.noise(how, k))
        })
    }
}

/// The kernel and `trace` by turns, on the same scene with the same
/// samples and light paths a pixel, every turn with a seed of its own. Who goes
/// first changes from turn to turn. `one_by_one` keeps `trace` from working in
/// batches.
pub fn race(
    d: &dyn Device,
    s: &Stage,
    base: &Path,
    samples: u32,
    light: f32,
    turns: u32,
    one_by_one: bool,
    adaptive: bool,
) -> Result<Race, String> {
    let flat = flatten(s, 0, base)?;
    let mut r = Renderer::new(d, &flat)?;
    r.follow_light(d, &flat, light / samples as f32)?;
    r.render(1, samples)?;
    let (world, camera) = (s.world(0), s.camera(0));
    // Kept over all turns, as a film's frames would keep it.
    let tracer = if one_by_one { None } else { s.settings(0).tracer };
    let mut race = Race { ours: Laps::default(), theirs: Laps::default() };
    for k in 0..turns {
        for first in [k % 2 == 0, k % 2 != 0] {
            if first {
                let a =
                    if adaptive { r.adapt(100 + k, samples)? } else { r.render(100 + k, samples)? };
                race.ours.add(&a.frame, a.seconds, a.rays);
            } else {
                let b = trace::render(
                    &world,
                    &camera,
                    &trace::Settings {
                        seed: 900 + k as u64,
                        samples,
                        light_paths: light as f64,
                        adaptive,
                        tracer: tracer.clone(),
                        ..s.settings(0)
                    },
                );
                race.theirs.add(&b.frame, b.stats.seconds, b.stats.rays);
            }
        }
    }
    Ok(race)
}
