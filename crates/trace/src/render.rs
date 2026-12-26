//! Pixels: which samples to take, on which thread, and how they add up.
//! Threads only decide who computes a tile, never what it holds.

use crate::{
    caustics,
    exact::Histogram,
    near::{Near, Plan},
    path::{self, Bounce, Observer, Source, Vertex},
    split::Split,
    spread, through,
    watch::{self, Progress, Watch},
    weigh,
    work::{self, Clock},
    world::World,
};
use spectra::*;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// A part of the picture in pixels, top left inclusive, bottom right exclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crop {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
}

#[derive(Clone)]
pub struct Settings {
    pub width: usize,
    pub height: usize,
    pub samples: u32,
    /// Number of the first sample, so runs with different ranges can be merged.
    pub first_sample: u32,
    pub seed: u64,
    pub frame: u32,
    /// Bounces after the camera ray's first hit.
    pub max_depth: u32,
    /// The frame returned is this size; its pixels equal those of the full frame.
    pub crop: Option<Crop>,
    /// 0 uses every core. The image does not depend on it.
    pub threads: usize,
    pub stratified: bool,
    /// Half width in pixels of the triangle filter. 0.5 or less gives a box.
    pub filter: f64,
    pub sensor: Arc<dyn Sensor>,
    /// Paths per pixel started at lamps, for caustics. 0 leaves caustics to
    /// camera paths: the same picture on average, far noisier.
    pub light_paths: f64,
    /// Whether `light_paths` is only a first guess, and `weigh` finds a better one.
    pub weigh: bool,
    /// Spread what a lucky path finds of a lamp, by way of several polished
    /// surfaces, over the pixels of its like: `spread`.
    pub spread: bool,
    /// Who follows the paths: `path::trace`, one at a time, if none is named.
    pub tracer: Option<Arc<dyn Tracer>>,
    /// Spend `samples` on average, more where a quarter of them found noise.
    /// Choosing by what was seen leans results by far less than the noise;
    /// leave it off where a picture must be exact.
    pub adaptive: bool,
    /// Where metal or glass shows a matte surface that other metal or glass
    /// throws light on, add up what light paths brought there instead of hoping
    /// to find the lamp. Far less noise, for a blur of about a pixel; leave it
    /// off where a picture must be exact.
    pub gather: bool,
    /// Most light paths that one round of `gather` keeps what lands of, for the
    /// room it takes. A picture that needs more takes more rounds.
    pub round: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            width: 640,
            height: 360,
            samples: 64,
            first_sample: 0,
            seed: 0,
            frame: 0,
            max_depth: 16,
            crop: None,
            threads: 0,
            stratified: true,
            filter: 1.0,
            sensor: Arc::new(CieXyz),
            light_paths: 16.0,
            weigh: false,
            spread: false,
            adaptive: false,
            gather: false,
            round: 1 << 21,
            tracer: None,
        }
    }
}

/// A path about to leave the camera.
pub struct Start {
    pub ray: Ray,
    pub weight: f64,
    pub rng: Rng,
}

/// One of a pixel's samples.
#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub x: usize,
    pub y: usize,
    pub k: u32,
}

/// What one sample adds to its pixel: the film's three channels, and the
/// guides in XYZ, metres and as a direction. Zero depth means no guides.
#[derive(Clone, Copy, Debug, Default)]
pub struct Taken {
    pub film: [f64; 3],
    pub albedo: [f64; 3],
    pub normal: [f64; 3],
    pub depth: f64,
    pub rays: u64,
}

/// Takes many samples at once. Each must come out as it would alone.
pub trait Tracer: Send + Sync {
    fn prepare<'a>(&self, shot: Shot<'a>) -> Box<dyn Batch + 'a>;
}
pub trait Batch: Send + Sync {
    /// How many samples it likes to be given at a time.
    fn size(&self) -> usize;
    fn take(&self, samples: &[Sample]) -> Vec<Taken>;
    /// Whether it follows light paths too, with `arrivals`.
    fn sends(&self) -> bool {
        false
    }
    /// `caustics::arrivals`.
    fn arrivals(&self, _crop: Crop, _batch: u64, _out: &mut Vec<caustics::Arrival>) -> u64 {
        0
    }
}

/// Takes samples one at a time, as if there were no tracer: for one that meets
/// what it doesn't know.
pub struct Alone<'a>(pub Shot<'a>);
impl Batch for Alone<'_> {
    fn size(&self) -> usize {
        64
    }
    fn take(&self, samples: &[Sample]) -> Vec<Taken> {
        samples.iter().map(|a| self.0.one(a.x, a.y, a.k)).collect()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stats {
    pub rays: u64,
    pub paths: u64,
    pub seconds: f64,
    /** Samples dropped for not being finite. */
    pub broken: u64,
}

pub struct Image {
    pub frame: Frame,
    pub guides: Guides,
    pub stats: Stats,
}

const TILE: usize = 16;

/// A pixel part way through. `count` samples are in it, numbered from 0, so
/// anyone can take it further, and where it was stopped leaves no trace.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pixel {
    pub count: u32,
    pub sum: [f64; 3],
    pub squares: [f64; 3],
    pub albedo: [f64; 3],
    pub normal: [f64; 3],
    pub depth: f64,
    pub surfaces: u32,
    pub rays: u64,
    pub broken: u32,
}

impl Pixel {
    fn mean(&self) -> [f64; 3] {
        self.sum.map(|v| v / self.count.max(1) as f64)
    }
    /// Variance of the mean of a channel.
    fn variance(&self, j: usize) -> f64 {
        let n = self.count as f64;
        if n < 2.0 {
            return f64::INFINITY;
        }
        ((self.squares[j] / n - (self.sum[j] / n).powi(2)) / (n - 1.0)).max(0.0)
    }
    /// Once the scout's samples are in, the sums go down to f32, so that they
    /// can be put away in little room without a trace.
    fn add(&mut self, t: &Taken, scout: Option<u32>) {
        self.count += 1;
        self.rays += t.rays;
        if t.film.iter().all(|v| v.is_finite()) {
            self.sum_up(t);
        } else {
            self.broken += 1;
        }
        if scout == Some(self.count) {
            self.put_away();
        }
    }
    /// Leaves the sums as a picture keeps them between rounds.
    pub fn put_away(&mut self) {
        self.sums().for_each(|v| *v = *v as f32 as f64);
    }
    fn sum_up(&mut self, t: &Taken) {
        for j in 0..3 {
            self.sum[j] += t.film[j];
            self.squares[j] += t.film[j] * t.film[j];
            self.albedo[j] += t.albedo[j];
            self.normal[j] += t.normal[j];
        }
        if t.depth > 0.0 {
            self.depth += t.depth;
            self.surfaces += 1;
        }
    }
    /// What `Budget` goes by: the second channel, and the mean variance over the
    /// rays that a sample takes.
    pub fn scouted(&self) -> [f32; 2] {
        let cost = self.rays.max(1) as f64 / self.count.max(1) as f64;
        [self.mean()[1] as f32, ((0..3).map(|j| self.variance(j)).sum::<f64>() / 3.0 / cost) as f32]
    }
    fn sums(&mut self) -> impl Iterator<Item = &mut f64> {
        self.sum
            .iter_mut()
            .chain(&mut self.squares)
            .chain(&mut self.albedo)
            .chain(&mut self.normal)
            .chain([&mut self.depth])
    }
}

/// All that has to be known of a pixel between passes and after the last, in
/// less than half of the room: its sums, which the scout leaves in f32, or
/// what they came to.
#[derive(Clone, Copy, Default)]
struct Slot {
    v: [f32; 13],
    surfaces: u32,
    /** that the scout took */
    rays: u32,
}

impl Slot {
    fn rest(mut p: Pixel) -> Slot {
        let mut v = [0.0; 13];
        for (v, s) in v.iter_mut().zip(p.sums()) {
            *v = *s as f32;
        }
        Slot { v, surfaces: p.surfaces, rays: p.rays.min(u32::MAX as u64) as u32 }
    }
    fn back(&self, count: u32) -> Pixel {
        let mut p =
            Pixel { count, surfaces: self.surfaces, rays: self.rays as u64, ..Pixel::default() };
        for (s, v) in p.sums().zip(self.v) {
            *s = v as f64;
        }
        p
    }
}

pub fn render(world: &World, camera: &dyn Camera, s: &Settings) -> Image {
    render_with(world, camera, s, &|_| {})
}

/// `progress` gets the finished fraction, from any thread.
pub fn render_with(
    world: &World,
    camera: &dyn Camera,
    s: &Settings,
    progress: &(dyn Fn(f64) + Sync),
) -> Image {
    render_watched(world, camera, s, &Progress(progress))
}

/// `watch` hears of every pass and piece, from the thread that does it.
pub fn render_watched(
    world: &World,
    camera: &dyn Camera,
    s: &Settings,
    watch: &dyn Watch,
) -> Image {
    let clock = Clock::start();
    let weighed;
    let plain;
    let s = if world.has_media() {
        plain = Settings {
            light_paths: 0.0,
            weigh: false,
            gather: false,
            spread: false,
            tracer: None,
            ..s.clone()
        };
        &plain
    } else {
        s
    };
    let s = if s.weigh {
        weighed = Settings {
            light_paths: weigh::light_paths(world, camera, s),
            weigh: false,
            ..s.clone()
        };
        &weighed
    } else {
        s
    };
    let fewer;
    let world = if s.spread && world.has_glints() {
        fewer = weigh::mirrors(world, camera, s);
        fewer.as_ref().unwrap_or(world)
    } else {
        world
    };
    let shot = Shot::new(world, camera, s);
    let crop = clamp(s.crop, s);
    let (w, h) = (crop.x1 - crop.x0, crop.y1 - crop.y0);
    fn batch(shot: Shot) -> Option<Box<dyn Batch + '_>> {
        shot.s.tracer.as_ref().map(|t| t.prepare(shot))
    }
    // First, since its sums need more room than all that is left of them after.
    let light = match (shot.split, batch(shot).filter(|b| b.sends())) {
        (None, _) => caustics::Light::default(),
        (Some(split), None) => caustics::trace(world, split, s, crop, watch),
        (Some(_), Some(b)) => caustics::gather(s, crop, watch, &|k, out| b.arrivals(crop, k, out)),
    };
    let (light_rays, light) = (light.rays, light.finish(s));
    let mut slots = Slots::new(w, h);
    let (rounds, scout, mut near_rays) = (shot.rounds(), s.scout().unwrap_or(0), 0);
    let (mut goals, looks) = (Vec::new(), s.looks(rounds));
    let polished = s.spread
        && !world.lights().is_empty()
        && world.objects.iter().any(|o| o.material.focuses() || o.material.is_delta());
    let sparks = polished.then(|| {
        let [middle, rare] = weigh::usual(world, camera, s);
        spread::Sparks::new(rare.max(spread::CUT * middle))
    });
    let done = |f: f64, from: f64, to: f64| from + (to - from) * f;
    for round in 0..rounds {
        // Only one round's landed light is ever kept.
        let near = Near::new(&shot, round, watch);
        near_rays += near.as_ref().map_or(0, |n| n.rays);
        let shot = Shot { near: near.as_ref(), sparks: sparks.as_ref(), ..shot };
        let batch = batch(shot);
        let batch = batch.as_deref();
        let part = |r: u32| r as f64 / rounds as f64;
        if scout > 0 && (round < looks || rounds == 1) {
            let (had, to) = (
                |_: usize| s.after(scout, round - 1, rounds),
                if rounds == 1 { scout } else { s.after(scout, round, rounds) },
            );
            let (from, till) =
                if rounds == 1 { (0.0, 0.25) } else { (part(round), part(round + 1)) };
            shot.run(
                batch,
                crop,
                &mut slots,
                "scout",
                Pass { had: (round > 0).then_some(&had), last: false },
                &|_| to,
                watch,
                &|f| done(f, from, till),
            );
            if to == scout && goals.is_empty() {
                let scouted: Vec<[f32; 2]> =
                    slots.rows.iter().flatten().map(|p| p.back(scout).scouted()).collect();
                goals = share(&scouted, w, h, s.samples - scout);
                goals.iter_mut().for_each(|g| *g += scout);
            }
        }
        if round >= looks {
            let goal = |i: usize| goals.get(i).copied().unwrap_or(s.samples);
            let had =
                |i: usize| if round == 0 { scout } else { s.after(goal(i), round - 1, rounds) };
            let from = if rounds == 1 && scout > 0 { 0.25 } else { part(round) };
            shot.run(
                batch,
                crop,
                &mut slots,
                "camera paths",
                Pass { had: (round > 0 || scout > 0).then_some(&had), last: round + 1 == rounds },
                &|i| s.after(goal(i), round, rounds),
                watch,
                &|f| done(f, from, part(round + 1)),
            );
        }
    }
    let spread = sparks.map(|p| {
        p.spread(&shot, crop, &|x, y| {
            goals.get((y - crop.y0) * w + x - crop.x0).copied().unwrap_or(s.samples)
        })
    });
    let (rays, paths, broken) =
        (slots.rays + spread.as_ref().map_or(0, |l| l.0.rays), slots.paths, slots.broken);
    let mut image = slots.image(s.samples);
    let few = spread.is_some().then(|| spread::few(&light, &image.frame, s.filter));
    light.add_to(&mut image.frame);
    if let Some(l) = spread {
        image.guides.rare = spread::add(l, &mut image.frame);
        image.guides.rare.extend(few.into_iter().flatten());
    }
    image.stats =
        Stats { rays: rays + light_rays + near_rays, paths, seconds: clock.seconds(), broken };
    image
}

impl Settings {
    /// Samples every pixel gets before the rest are shared out, if they are.
    pub fn scout(&self) -> Option<u32> {
        (self.adaptive && self.samples >= 8).then_some(self.samples / 4)
    }

    /// How many of so many rounds are the scout's alone. It needs its share of
    /// them: one that went by the first round's light only would send samples
    /// where that happened to land, and those would water it down.
    pub fn looks(&self, rounds: u32) -> u32 {
        if self.scout().is_some() && rounds > 1 {
            (rounds / 4).max(1)
        } else {
            0
        }
    }

    /// How many samples a pixel with this goal has after a round of so many.
    pub fn after(&self, goal: u32, round: u32, rounds: u32) -> u32 {
        let (scout, looks) = (self.scout().unwrap_or(0).min(goal), self.looks(rounds));
        let part = |n: u32, k: u32, of: u32| (n as u64 * k as u64 / of as u64) as u32;
        if round < looks {
            return part(scout, round + 1, looks);
        }
        if looks == 0 {
            return part(goal, round + 1, rounds);
        }
        scout + part(goal - scout, round + 1 - looks, rounds - looks)
    }
}

/// One frame about to be taken: the work itself, for whoever wants to split it.
#[derive(Clone, Copy)]
pub struct Shot<'a> {
    pub world: &'a World,
    pub camera: &'a dyn Camera,
    pub s: &'a Settings,
    /// Set when light paths take a share of the work, through `caustics`.
    pub split: Option<Split<'a>>,
    /// `Near::new` of this very shot and of the round that is on, for whoever
    /// keeps it. Without it the picture is as with `gather` off.
    pub near: Option<&'a Near>,
    /// Cuts lamps that were found by luck off the samples, for whoever spreads
    /// them in the end. Without it samples keep what they found.
    pub sparks: Option<&'a spread::Sparks>,
}

impl<'a> Shot<'a> {
    pub fn new(world: &'a World, camera: &'a dyn Camera, s: &'a Settings) -> Self {
        let split = (s.light_paths > 0.0
            && !world.has_media()
            && camera.connects()
            && world.casts_caustics())
        .then_some(Split { camera, samples: s.samples as f64, light_paths: s.light_paths });
        Shot { world, camera, s, split, near: None, sparks: None }
    }

    /// In how many rounds samples are taken, each with a `Near` of its own.
    pub fn rounds(&self) -> u32 {
        if self.split.is_some() && self.s.gather {
            Plan::of(self.s).rounds
        } else {
            1
        }
    }

    /// Takes the pixel at (`x`, `y`) on to `goal` samples in all.
    pub fn advance(&self, p: &mut Pixel, x: usize, y: usize, goal: u32) {
        while p.count < goal {
            self.add(p, x, y, p.count);
        }
    }

    /// Takes pixels, number i at `at(i)`, on towards their goals, and stops once
    /// `rays` are spent. Returns how many were, at least one for each sample. With
    /// a `batch`, from the tracer in the settings, many samples go at a time.
    pub fn take(
        &self,
        batch: Option<&dyn Batch>,
        at: impl Fn(usize) -> (usize, usize),
        pixels: &mut [Pixel],
        goals: &[u32],
        rays: u64,
    ) -> u64 {
        let mut spent = 0;
        let scout = self.s.scout();
        let Some(batch) = batch else {
            for (i, (p, &goal)) in pixels.iter_mut().zip(goals).enumerate() {
                while p.count < goal && spent < rays {
                    let (before, had, (x, y)) = (p.rays, p.count, at(i));
                    self.advance(p, x, y, goal.min(p.count + 16));
                    // One that the lens blocks counts too, or a lens that blocks all would never be done.
                    spent += (p.rays - before).max((p.count - had) as u64);
                }
            }
            return spent;
        };
        let (mut who, mut samples) = (Vec::new(), Vec::new());
        let mut take = |who: &mut Vec<usize>, samples: &mut Vec<Sample>, pixels: &mut [Pixel]| {
            for ((&i, mut t), a) in who.iter().zip(batch.take(samples)).zip(samples.iter()) {
                if let Some(sparks) = self.sparks {
                    sparks.cut(self, (a.x, a.y, a.k), &mut t.film, &mut t.rays);
                }
                pixels[i].add(&t, scout);
                spent += t.rays.max(1);
            }
            who.clear();
            samples.clear();
            spent < rays
        };
        for i in 0..pixels.len() {
            let (x, y) = at(i);
            for k in pixels[i].count..goals[i] {
                who.push(i);
                samples.push(Sample { x, y, k });
                if who.len() == batch.size() && !take(&mut who, &mut samples, pixels) {
                    return spent;
                }
            }
        }
        take(&mut who, &mut samples, pixels);
        spent
    }

    /// Takes every pixel of `crop` on to `goal(pixel)` samples.
    #[allow(clippy::too_many_arguments)]
    fn run(
        &self,
        batch: Option<&dyn Batch>,
        crop: Crop,
        slots: &mut Slots,
        name: &'static str,
        pass: Pass,
        goal: &(dyn Fn(usize) -> u32 + Sync),
        watch: &dyn Watch,
        share: &(dyn Fn(f64) -> f64 + Sync),
    ) {
        let (w, h) = (crop.x1 - crop.x0, crop.y1 - crop.y0);
        let (tx, ty) = (w.div_ceil(TILE), h.div_ceil(TILE));
        watch.pass(name, tx * ty);
        let out = Mutex::new((slots, 0usize));
        let next = AtomicUsize::new(0);
        work::each(work::workers(self.s.threads), || loop {
            let tile = next.fetch_add(1, Ordering::Relaxed);
            if tile >= tx * ty {
                return;
            }
            watch.begin(tile);
            let (x0, y0) = (tile % tx * TILE, tile / tx * TILE);
            let spots: Vec<(usize, usize)> = (y0..(y0 + TILE).min(h))
                .flat_map(|y| (x0..(x0 + TILE).min(w)).map(move |x| (x, y)))
                .collect();
            let mut mine = vec![Pixel::default(); spots.len()];
            let mut before = (0, 0);
            if let Some(had) = pass.had {
                let out = out.lock().unwrap_or_else(|e| e.into_inner());
                for (p, &(x, y)) in mine.iter_mut().zip(&spots) {
                    *p = out.0.rows[y][x].back(had(y * w + x));
                }
                before =
                    (mine.iter().map(|p| p.rays).sum(), mine.iter().map(|p| p.count as u64).sum());
            }
            let goals: Vec<u32> = spots.iter().map(|&(x, y)| goal(y * w + x)).collect();
            let at = |i: usize| (crop.x0 + spots[i].0, crop.y0 + spots[i].1);
            self.take(batch, at, &mut mine, &goals, u64::MAX);
            let total = |f: fn(&Pixel) -> u64| mine.iter().map(f).sum::<u64>();
            let (rays, paths, broken) = (
                total(|p| p.rays) - before.0,
                total(|p| p.count as u64) - before.1,
                total(|p| p.broken as u64),
            );
            watch.end(watch::did(rays, paths));
            let kept: Vec<Slot> = mine
                .into_iter()
                .map(|p| if pass.last { Slot::done(&p) } else { Slot::rest(p) })
                .collect();
            let mut out = out.lock().unwrap_or_else(|e| e.into_inner());
            for (p, &(x, y)) in kept.iter().zip(&spots) {
                out.0.rows[y][x] = *p;
            }
            (out.0.rays, out.0.paths, out.0.broken) =
                (out.0.rays + rays, out.0.paths + paths, out.0.broken + broken);
            out.1 += 1;
            watch.progress(share(out.1 as f64 / (tx * ty) as f64));
        });
        watch.pass_done();
    }

    fn one(&self, x: usize, y: usize, k: u32) -> Taken {
        let (l, t) = sample(self, x, y, k, &mut ());
        Taken {
            film: self.s.sensor.expose(&l, t.radiance),
            albedo: l.to_xyz(t.guide.albedo),
            normal: t.guide.normal.to_array(),
            depth: t.guide.depth,
            rays: t.rays,
        }
    }
    fn add(&self, p: &mut Pixel, x: usize, y: usize, k: u32) {
        let mut t = self.one(x, y, k);
        if let Some(sparks) = self.sparks {
            sparks.cut(self, (x, y, k), &mut t.film, &mut t.rays);
        }
        p.add(&t, self.s.scout());
    }
}

/// Splits `mean` more samples per pixel by where the noise shows. Noise is
/// judged as an eye would, against the pixel's own brightness or, in the dark,
/// that of the picture, and against what a sample costs there. Each pixel gets
/// at least a quarter of an even share and at most sixteen. Going by the noise,
/// not its square, gives the least noise in the whole picture (Neyman 1934).
/// The square evens noise out, but spends too much on a few hopeless pixels.
///
/// Only two numbers depend on the whole picture, and both are read off
/// histograms, so parts of a picture can be judged apart and agree.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Budget {
    pub mean: u32,
    pub dark: f64,
    pub scale: f64,
}

/// How far around a pixel `Budget::need` looks.
pub const REACH: usize = 3;
/// Leaves out the pixel and what shares its luck: were a lucky pixel to get more
/// samples for it, and an unlucky one fewer, pictures would come out too dark.
const OWN: usize = 1;

impl Budget {
    /// From a histogram of every pixel's brightness.
    pub fn new(mean: u32, brightness: &Histogram) -> Budget {
        Budget { mean, dark: 0.25 * brightness.median() + 1e-300, scale: 0.0 }
    }

    fn noise(&self, [y, v]: [f32; 2]) -> f64 {
        // One wild sample should not buy its pixel everything.
        (v as f64 / (y as f64 + self.dark).powi(2)).min(1.0)
    }
    /// A few samples judge noise poorly, so ask the neighbours: those that `at`
    /// knows, out of `REACH` pixels each way, but for the nearest.
    pub fn need(&self, x: usize, y: usize, at: impl Fn(usize, usize) -> Option<[f32; 2]>) -> f32 {
        let (mut sum, mut count) = (0.0, 0);
        for b in y.saturating_sub(REACH)..=y + REACH {
            for a in x.saturating_sub(REACH)..=x + REACH {
                if a.abs_diff(x).max(b.abs_diff(y)) <= OWN {
                    continue;
                }
                if let Some(p) = at(a, b) {
                    sum += self.noise(p);
                    count += 1;
                }
            }
        }
        // Noise falls with the root of the samples, so the least noise for the
        // rays comes of the root of the variance over the cost.
        (sum / count.max(1) as f64).sqrt() as f32
    }
    fn limits(&self) -> (f64, f64) {
        (0.25 * self.mean as f64, 16.0 * self.mean as f64)
    }
    /// Finds the scale at which the clamped shares use up the budget, from a
    /// histogram of every pixel's need.
    pub fn fit(self, needs: &Histogram) -> Budget {
        let (least, most) = self.limits();
        let bands: Vec<(f64, u64)> = needs.bands().collect();
        let n = needs.count().max(1) as f64;
        let spent = |scale: f64| {
            bands.iter().map(|(e, k)| (e * scale).clamp(least, most) * *k as f64).sum::<f64>() / n
        };
        let (mut lo, mut hi) = (0.0, 1.0);
        while spent(hi) < self.mean as f64 && hi < 1e30 {
            hi *= 2.0;
        }
        for _ in 0..60 {
            let mid = 0.5 * (lo + hi);
            if spent(mid) < self.mean as f64 {
                lo = mid
            } else {
                hi = mid
            }
        }
        Budget { scale: hi, ..self }
    }
    pub fn extra(&self, need: f32) -> u32 {
        let (least, most) = self.limits();
        (need as f64 * self.scale).clamp(least, most).round() as u32
    }
}

fn share(scouted: &[[f32; 2]], w: usize, h: usize, mean: u32) -> Vec<u32> {
    let mut brightness = Histogram::default();
    scouted.iter().for_each(|p| brightness.add(p[0]));
    let budget = Budget::new(mean, &brightness);
    let at = |x: usize, y: usize| (x < w && y < h).then(|| scouted[y * w + x]);
    let needs = host::map(w * h, |i| budget.need(i % w, i / w, at));
    let mut spread = Histogram::default();
    needs.iter().for_each(|e| spread.add(*e));
    let budget = budget.fit(&spread);
    needs.iter().map(|e| budget.extra(*e)).collect()
}

/// Samples to picture, without caustics from light paths.
pub fn develop(pixels: &[Pixel], width: usize, height: usize, samples: u32) -> Image {
    let rows =
        pixels.chunks(width.max(1)).map(|row| row.iter().map(Slot::done).collect()).collect();
    Slots { rows, width, height, rays: 0, paths: 0, broken: 0 }.image(samples)
}

/// Where a pass finds the pixels: new, or with as many samples as `had` says.
#[derive(Clone, Copy)]
struct Pass<'a> {
    had: Option<&'a (dyn Fn(usize) -> u32 + Sync)>,
    /** no samples are to come after it */
    last: bool,
}

/// The pixels of a picture while it is made.
struct Slots {
    rows: Vec<Vec<Slot>>,
    width: usize,
    height: usize,
    rays: u64,
    paths: u64,
    broken: u64,
}

impl Slot {
    /// Film, its variance, and the guides, as the picture will have them.
    fn done(p: &Pixel) -> Slot {
        let per = 1.0 / p.count.max(1) as f64;
        let ([x, y, z], [a, b, c], [u, v, w]) =
            (p.sum.map(|c| c * per), p.albedo.map(|c| c * per), p.normal);
        let len = (u * u + v * v + w * w).sqrt();
        let n = if len > 0.0 { 1.0 / len } else { 0.0 };
        let all = [
            x,
            y,
            z,
            p.variance(1),
            a,
            b,
            c,
            u * n,
            v * n,
            w * n,
            p.depth / p.surfaces.max(1) as f64,
            0.0,
            0.0,
        ];
        Slot { v: all.map(|v| v as f32), surfaces: p.surfaces, rays: 0 }
    }
}

impl Slots {
    fn new(width: usize, height: usize) -> Slots {
        Slots {
            rows: vec![vec![Slot::default(); width]; height],
            width,
            height,
            rays: 0,
            paths: 0,
            broken: 0,
        }
    }
    /// The finished pixels as planes. Each row is let go once it is copied.
    fn image(self, samples: u32) -> Image {
        let (width, height, n) = (self.width, self.height, self.width * self.height);
        let mut frame = Frame {
            width,
            height,
            samples,
            xyz: Vec::with_capacity(n),
            variance_y: Vec::with_capacity(n),
        };
        let mut guides = Guides {
            rare: vec![],
            albedo: Vec::with_capacity(n),
            normal: Vec::with_capacity(n),
            depth: Vec::with_capacity(n),
        };
        for Slot { v, .. } in self.rows.into_iter().flatten() {
            frame.xyz.push([v[0], v[1], v[2]]);
            frame.variance_y.push(v[3]);
            guides.albedo.push([v[4], v[5], v[6]]);
            guides.normal.push([v[7], v[8], v[9]]);
            guides.depth.push(v[10]);
        }
        Image { frame, guides, stats: Stats::default() }
    }
}

fn clamp(crop: Option<Crop>, s: &Settings) -> Crop {
    let c = crop.unwrap_or(Crop { x0: 0, y0: 0, x1: s.width, y1: s.height });
    let (x1, y1) = (c.x1.min(s.width), c.y1.min(s.height));
    Crop { x0: c.x0.min(x1), y0: c.y0.min(y1), x1, y1 }
}

/// Triangle filter by inverting its distribution, so stratification survives.
pub fn offset(u: f64, half: f64) -> f64 {
    if half <= 0.5 {
        return u;
    }
    0.5 + half * if u < 0.5 { (2.0 * u).sqrt() - 1.0 } else { 1.0 - (2.0 - 2.0 * u).sqrt() }
}

/// The wavelengths and the ray of a pixel's sample `k`. `None` if the lens stops it.
pub fn start(
    camera: &dyn Camera,
    s: &Settings,
    x: usize,
    y: usize,
    k: u32,
) -> (Wavelengths, Option<Start>) {
    let index = (y * s.width + x) as u64;
    let make = if s.stratified { Rng::stratified } else { Rng::new };
    let mut rng = make(s.seed, s.frame, index, s.first_sample + k);
    let [u, v] = rng.pair();
    let l = Wavelengths::sample(rng.f64());
    let film = [
        (x as f64 + offset(u, s.filter)) / s.width as f64,
        (y as f64 + offset(v, s.filter)) / s.height as f64,
    ];
    (l, camera.ray(film, &l, &mut rng).map(|(ray, weight)| Start { ray, weight, rng }))
}

fn sample(
    &Shot { world, camera, s, split, near, .. }: &Shot,
    x: usize,
    y: usize,
    k: u32,
    watch: &mut impl Observer,
) -> (Wavelengths, path::Traced) {
    let (l, start) = start(camera, s, x, y, k);
    let limit =
        path::Limit { max_depth: s.max_depth, split, one_wavelength: camera.disperses(), near };
    (
        l,
        start.map_or(path::Traced::DARK, |mut s| {
            if world.has_media() {
                through::trace(world, s.ray, s.weight, &l, &mut s.rng, limit, watch)
            } else {
                path::trace(world, s.ray, s.weight, &l, &mut s.rng, limit, watch)
            }
        }),
    )
}

/// Everything known about one pixel. Object numbers index `World::objects`.
#[derive(Clone, Debug)]
pub struct Explanation {
    pub xyz: [f64; 3],
    /// Standard error of the mean of channel 1, as the plain sample estimate.
    pub error: f64,
    /// Objects seen first, most frequent first, with their share of samples.
    pub first_hits: Vec<FirstHit>,
    /// Channel 1 by route, brightest first. Routes add up to the pixel.
    pub routes: Vec<Route>,
}

#[derive(Clone, Copy, Debug)]
pub struct FirstHit {
    pub object: u32,
    pub share: f64,
    pub distance: f64,
    pub point: Vec3,
    pub normal: Vec3,
}

/// Camera, then `bounces`, then light. `value` is its part of the pixel.
#[derive(Clone, Debug)]
pub struct Route {
    pub bounces: Vec<Vertex>,
    pub source: Source,
    pub value: f64,
    pub error: f64,
}

#[derive(Default)]
struct Watcher {
    first: Option<(Hit, u32)>,
    path: Vec<Vertex>,
    found: Vec<(Vec<Vertex>, Source, Spectrum)>,
}
impl Observer for Watcher {
    fn first(&mut self, hit: &Hit, object: u32) {
        self.first = Some((*hit, object));
    }
    fn bounce(&mut self, v: Vertex) {
        self.path.push(v);
    }
    fn light(&mut self, source: Source, last: Option<u32>, value: Spectrum) {
        if value == Spectrum::ZERO {
            return;
        }
        let mut path = self.path.clone();
        path.extend(last.map(|object| Vertex { object, kind: Bounce::Reflect }));
        self.found.push((path, source, value));
    }
    fn glint(&mut self, source: Source, last: u32, mirror: u32, value: Spectrum) {
        let mut path = self.path.clone();
        path.extend([
            Vertex { object: last, kind: Bounce::Reflect },
            Vertex { object: mirror, kind: Bounce::Mirror },
        ]);
        self.found.push((path, source, value));
    }
}

/// Traces one pixel again and says what it met and what lit it. Caustics are
/// found from the camera here, so that every route has a name.
pub fn explain(
    world: &World,
    camera: &dyn Camera,
    s: &Settings,
    x: usize,
    y: usize,
) -> Explanation {
    // Camera paths alone, so that every route shows as it is.
    let shot = Shot { world, camera, s, split: None, near: None, sparks: None };
    let n = s.samples.max(1) as f64;
    let mut sum = [0.0; 3];
    let mut sum_y2 = 0.0;
    let mut seen: BTreeMap<u32, (u32, f64, Vec3, Vec3)> = BTreeMap::new();
    let mut routes: BTreeMap<(Vec<Vertex>, Source), (f64, f64)> = BTreeMap::new();
    for k in 0..s.samples {
        let mut w = Watcher::default();
        let (l, t) = sample(&shot, x, y, k, &mut w);
        let c = s.sensor.expose(&l, t.radiance);
        for j in 0..3 {
            sum[j] += c[j];
        }
        sum_y2 += c[1] * c[1];
        if let Some((h, o)) = w.first {
            let e = seen.entry(o).or_default();
            *e = (e.0 + 1, e.1 + h.t, e.2 + h.p, e.3 + h.ns);
        }
        // Add up within the sample first, so the spread is per sample.
        let mut mine: BTreeMap<(Vec<Vertex>, Source), f64> = BTreeMap::new();
        for (path, source, v) in w.found {
            *mine.entry((path, source)).or_default() += s.sensor.expose(&l, v)[1];
        }
        for (key, v) in mine {
            let e = routes.entry(key).or_default();
            *e = (e.0 + v, e.1 + v * v);
        }
    }
    let error = |s1: f64, s2: f64| {
        if n > 1.0 {
            ((s2 / n - (s1 / n).powi(2)).max(0.0) / (n - 1.0)).sqrt()
        } else {
            f64::INFINITY
        }
    };
    let mut first_hits: Vec<FirstHit> = seen
        .into_iter()
        .map(|(object, (c, t, p, ns))| {
            let k = 1.0 / c as f64;
            FirstHit {
                object,
                share: c as f64 / n,
                distance: t * k,
                point: p * k,
                normal: ns.normalized(),
            }
        })
        .collect();
    first_hits.sort_by(|a, b| b.share.total_cmp(&a.share));
    let mut routes: Vec<Route> = routes
        .into_iter()
        .map(|((bounces, source), (a, b))| Route {
            bounces,
            source,
            value: a / n,
            error: error(a, b),
        })
        .collect();
    routes.sort_by(|a, b| b.value.total_cmp(&a.value));
    Explanation { xyz: sum.map(|v| v / n), error: error(sum[1], sum_y2), first_hits, routes }
}
