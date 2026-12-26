//! Small lamps by way of several polished surfaces, found by luck.
//!
//! One camera path in a hundred meets the lamp there, and its pixel shines for
//! all of them. Such a path stays lucky when its random numbers are nudged a
//! little. So what it brings above a cut is taken off its sample and spread
//! over where chains of nudged paths lead (Cline, Talbot and Egbert 2005). A
//! chain steps by the rule of Metropolis, which leaves light as it is spread
//! over all paths unchanged: every pixel gets on average exactly what it lost.
//!
//! Finished pictures want one thing more. Light that a single stroke of luck
//! brought is a smudge now where it was a speck, and noise removal knows specks.
//! `rare` says how much of it to leave out before noise is removed.

use crate::{
    caustics::{Finished, Light, SIDE},
    path::{self, Observer, Source, Vertex},
    render::{offset, Crop, Settings, Shot},
    work,
    world::World,
};
use spectra::*;
use std::collections::BTreeMap;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Mutex,
};

/// Of the picture's middle brightness, what a sample has to bring to be cut.
pub const CUT: f64 = 30.0;
/// Steps of a chain, and what a chain stands for, in cuts.
const STEPS: usize = 32;
const UNIT: f64 = 4.0;
/// Most that all chains may be of all camera paths. Chains stand for more then.
const MOST: f64 = 0.008;
/// Nudges of the place on the film, in pixels, and of all other numbers.
const FILM: [f64; 2] = [0.01, 5.0];
const NUMBERS: [f64; 2] = [1e-4, 0.02];
/// How many of a path's numbers are nudged. Few of these paths need more.
const NUDGED: usize = 24;
/// How often a step takes a new color: most of these paths shine in any.
const HUE: f64 = 0.4;
/// How many pixels away what light paths brought counts as company.
const REACH: usize = 2;

/// A sample that was cut: its pixel, its number there, by how much, and what
/// is left.
#[derive(Clone, Copy, Debug)]
struct Spark {
    x: usize,
    y: usize,
    k: u32,
    over: f64,
    left: [f64; 3],
}

/// Cuts samples while a picture is taken, and spreads what it cut in the end.
pub struct Sparks {
    cut: f64,
    found: Mutex<Vec<Spark>>,
}

/// Adds up what comes from lamps by way of two or more polished surfaces.
struct Lamps<'a> {
    world: &'a World,
    polished: bool,
    met: usize,
    value: Spectrum,
}
impl Lamps<'_> {
    fn polished(&self, object: u32) -> bool {
        let m = &self.world.objects[object as usize].material;
        m.focuses() || m.is_delta()
    }
}
impl Observer for Lamps<'_> {
    fn bounce(&mut self, v: Vertex) {
        self.met += 1;
        self.polished &= self.polished(v.object);
    }
    fn light(&mut self, source: Source, last: Option<u32>, value: Spectrum) {
        let Source::Object(_) = source else { return };
        if self.polished
            && self.met + last.is_some() as usize >= 2
            && last.is_none_or(|o| self.polished(o))
        {
            self.value = self.value + value;
        }
    }
}

/// That light, on the sensor, of the path that leaves the film at `at` (in
/// pixels) and draws from `rng`.
fn lamps(shot: &Shot, at: [f64; 2], rng: &mut Rng, rays: &mut u64) -> [f64; 3] {
    let s = shot.s;
    let l = Wavelengths::sample(rng.f64());
    let Some((ray, weight)) =
        shot.camera.ray([at[0] / s.width as f64, at[1] / s.height as f64], &l, rng)
    else {
        return [0.0; 3];
    };
    // `near` lights matte surfaces only, so these paths are the same without.
    let limit = path::Limit {
        max_depth: s.max_depth,
        split: shot.split,
        one_wavelength: shot.camera.disperses(),
        near: None,
    };
    let mut o = Lamps { world: shot.world, polished: true, met: 0, value: Spectrum::ZERO };
    *rays += path::trace(shot.world, ray, weight, &l, rng, limit, &mut o).rays;
    let v = s.sensor.expose(&l, o.value);
    if v.iter().all(|v| v.is_finite()) {
        v
    } else {
        [0.0; 3]
    }
}

/// Where a sample's path leaves the film, and the numbers it has left.
fn start(s: &Settings, x: usize, y: usize, k: u32) -> ([f64; 2], Rng) {
    let make = if s.stratified { Rng::stratified } else { Rng::new };
    let mut rng = make(s.seed, s.frame, (y * s.width + x) as u64, s.first_sample + k);
    let [u, v] = rng.pair();
    ([x as f64 + offset(u, s.filter), y as f64 + offset(v, s.filter)], rng)
}

/// The pixels `from..to` whose filter covers `at`, with their weights.
fn covered(at: f64, filter: f64, from: usize, to: usize) -> impl Iterator<Item = (usize, f64)> {
    let side = filter.ceil().max(1.0);
    let first = (at - 0.5).floor() + 1.0 - side;
    (0..2 * side as usize)
        .map(move |i| first + i as f64)
        .filter(move |i| *i >= from as f64 && *i < to as f64)
        .filter_map(move |i| {
            let away = (at - 0.5 - i).abs();
            let w = if filter <= 0.5 {
                (at.floor() == i) as u8 as f64
            } else {
                (1.0 - away / filter).max(0.0) / filter
            };
            (w > 0.0).then_some((i as usize, w))
        })
}

impl Sparks {
    pub fn new(cut: f64) -> Sparks {
        Sparks { cut, found: Mutex::default() }
    }

    /// Cuts a sample if this light is what makes it bright.
    pub(crate) fn cut(
        &self,
        shot: &Shot,
        (x, y, k): (usize, usize, u32),
        film: &mut [f64; 3],
        rays: &mut u64,
    ) {
        if film[1].is_nan() || film[1] <= self.cut {
            return;
        }
        let (at, mut rng) = start(shot.s, x, y, k);
        let v = lamps(shot, at, &mut rng, rays);
        // Never more than the sample has, should the tracer see it otherwise.
        if v[1] <= self.cut || v[1] > 1.001 * film[1] {
            return;
        }
        let part = 1.0 - self.cut / v[1];
        for (f, v) in film.iter_mut().zip(v) {
            *f -= v * part;
        }
        self.found.lock().unwrap_or_else(|e| e.into_inner()).push(Spark {
            x,
            y,
            k,
            over: v[1] - self.cut,
            left: v.map(|v| v * (1.0 - part)),
        });
    }

    /// All that was cut, spread over `crop`, and what is left of it in its
    /// pixels, which is luck as well. `count` is how many samples each pixel of
    /// the picture got.
    pub(crate) fn spread(
        self,
        shot: &Shot,
        crop: Crop,
        count: &(dyn Fn(usize, usize) -> u32 + Sync),
    ) -> (Light, Vec<(u32, [f32; 4])>) {
        let mut found = self.found.into_inner().unwrap_or_else(|e| e.into_inner());
        found.sort_by_key(|p| (p.y, p.x, p.k));
        let paths = (crop.x1 - crop.x0) as f64 * (crop.y1 - crop.y0) as f64 * shot.s.samples as f64;
        let unit = (UNIT * self.cut)
            .max(found.iter().map(|p| p.over).sum::<f64>() * STEPS as f64 / (MOST * paths));
        let (out, next) = (Mutex::new(Light::default()), AtomicUsize::new(0));
        work::each(work::workers(shot.s.threads), || loop {
            let Some(p) = found.get(next.fetch_add(1, Ordering::Relaxed)) else { return };
            let light =
                self::spread(shot, crop, p, self.cut, unit, 1.0 / count(p.x, p.y).max(1) as f64);
            out.lock().unwrap_or_else(|e| e.into_inner()).merge(&light);
        });
        let left = found
            .iter()
            .map(|p| {
                let share = 1.0 / count(p.x, p.y).max(1) as f64;
                let [x, y, z] = p.left.map(|v| v * share);
                (
                    ((p.y - crop.y0) * (crop.x1 - crop.x0) + p.x - crop.x0) as u32,
                    [x, y, z, y * y].map(|v| v as f32),
                )
            })
            .collect();
        (out.into_inner().unwrap_or_else(|e| e.into_inner()), left)
    }
}

/// Spreads one spark. `share` is what a sample counts in its pixel.
fn spread(shot: &Shot, crop: Crop, p: &Spark, cut: f64, unit: f64, share: f64) -> Light {
    let s = shot.s;
    let (at, mut rng) = start(s, p.x, p.y, p.k);
    let tape = rng.record();
    let mut light = Light::default();
    let rays = &mut light.rays;
    // Pixels at the edge of the crop have no neighbours to share paths with, so
    // fewer start there. Chains have to go by the light times how many do.
    let starts = |at: [f64; 2]| -> f64 {
        covered(at[0], s.filter, crop.x0, crop.x1).map(|p| p.1).sum::<f64>()
            * covered(at[1], s.filter, crop.y0, crop.y1).map(|p| p.1).sum::<f64>()
    };
    let go = |at: [f64; 2], tape: &Tape, rays: &mut u64| -> Step {
        let starts = starts(at);
        let value =
            if starts > 0.0 { lamps(shot, at, &mut Rng::play(tape), rays) } else { [0.0; 3] };
        Step { at, value, starts, worth: (value[1] - cut).max(0.0) * starts }
    };
    let first = go(at, &tape, rays);
    if first.worth <= 0.0 {
        return light;
    }
    let mut dice = Rng::new(s.seed ^ 0x5BA2_4B5D, s.frame, (p.y * s.width + p.x) as u64, p.k);
    let chains = (p.over / unit + dice.f64()) as usize;
    // Added up by pixel before it is squared: all of it is one stroke of luck.
    let mut landed: BTreeMap<(usize, usize), [f64; 3]> = BTreeMap::new();
    let mut land = |p: &Step, part: f64| {
        if part <= 0.0 || p.worth <= 0.0 {
            return;
        }
        let part = part * unit * share / (STEPS as f64 * p.value[1] * p.starts);
        for (y, ky) in covered(p.at[1], s.filter, crop.y0, crop.y1) {
            for (x, kx) in covered(p.at[0], s.filter, crop.x0, crop.x1) {
                let sum = landed.entry((x - crop.x0, y - crop.y0)).or_default();
                for (sum, v) in sum.iter_mut().zip(p.value) {
                    *sum += v * part * kx * ky;
                }
            }
        }
    };
    let far = |[small, large]: [f64; 2], u: f64| large * (small / large).powf(u);
    for _ in 0..chains {
        let (mut now, mut numbers) = (first, tape);
        for _ in 0..STEPS {
            // A third of the steps move on the film alone, a third in all else, a third in both.
            let kind = dice.f64();
            let (mut at, mut new) = (now.at, numbers);
            if kind < 2.0 / 3.0 {
                let (r, a) = (far(FILM, dice.f64()), dice.f64() * std::f64::consts::TAU);
                at = [at[0] + r * a.cos(), at[1] + r * a.sin()];
            }
            if kind > 1.0 / 3.0 {
                for v in new.numbers.iter_mut().take(NUDGED).flatten() {
                    let by = far(NUMBERS, dice.f64());
                    *v = (*v + if dice.f64() < 0.5 { by } else { -by }).rem_euclid(1.0);
                    if *v >= 1.0 {
                        *v = 0.0;
                    }
                }
            }
            if dice.f64() < HUE {
                new.numbers[0][0] = dice.f64();
            }
            let next = go(at, &new, rays);
            let taken = (next.worth / now.worth).min(1.0);
            land(&now, 1.0 - taken);
            land(&next, taken);
            if dice.f64() < taken {
                (now, numbers) = (next, new);
            }
        }
    }
    for ((x, y), [r, g, b]) in landed {
        let page = light
            .pages
            .entry(((x / SIDE) as u32, (y / SIDE) as u32))
            .or_insert_with(|| Box::new([[Default::default(); 4]; SIDE * SIDE]));
        for (sum, v) in page[y % SIDE * SIDE + x % SIDE].iter_mut().zip([r, g, b, g * g]) {
            *sum += v.into();
        }
    }
    light
}

/// Where a chain is: the light there, how many paths start there against the
/// middle of the picture, and what the chain goes by.
#[derive(Clone, Copy)]
struct Step {
    at: [f64; 2],
    value: [f64; 3],
    starts: f64,
    worth: f64,
}

/// Adds what was spread to the picture, and says what of it is better left out
/// before noise is removed, with what is `left` of the samples it came from.
/// Where one stroke of luck brought it all, that is everything; where many
/// agree, next to nothing.
pub(crate) fn add(
    (light, left): (Light, Vec<(u32, [f32; 4])>),
    frame: &mut Frame,
) -> Vec<(u32, [f32; 4])> {
    let (w, h) = (frame.width, frame.height);
    let empty = || Frame {
        width: w,
        height: h,
        samples: frame.samples,
        xyz: vec![[0.0; 3]; w * h],
        variance_y: vec![0.0; w * h],
    };
    let (mut rare, mut stay) = (empty(), empty());
    light.each().add_to(&mut rare);
    for (i, v) in left {
        let i = i as usize;
        for j in 0..3 {
            stay.xyz[i][j] += v[j];
        }
        stay.variance_y[i] += v[3];
    }
    let mut out = Vec::new();
    for i in 0..w * h {
        for (f, v) in frame.xyz[i].iter_mut().zip(rare.xyz[i]) {
            *f += v;
        }
        frame.variance_y[i] += rare.variance_y[i];
        let (v, y) =
            ([0, 1, 2].map(|j| rare.xyz[i][j] + stay.xyz[i][j]), rare.xyz[i][1] + stay.xyz[i][1]);
        if v == [0.0; 3] {
            continue;
        }
        // Of its square, what is left without the part that chance alone makes.
        // Neighbours can't tell: the same stroke of luck brought theirs.
        let var = (rare.variance_y[i].sqrt() + stay.variance_y[i].sqrt()).powi(2);
        let sure = (1.0 - var / (y * y).max(1e-30)).max(0.0);
        out.push((
            i as u32,
            [
                v[0] * (1.0 - sure),
                v[1] * (1.0 - sure),
                v[2] * (1.0 - sure),
                (rare.variance_y[i] + stay.variance_y[i]) * (1.0 - sure * sure),
            ],
        ));
    }
    out
}

/// The squares of what one arrival leaves on the pixels it covers, over the
/// square of all of it: the least there is, wherever it lands. In the middle of
/// a pixel nearly all stays there; near a corner four share it. By the mean of
/// all places one near a corner passed for a third sure, and a single stroke
/// stood as a bright square on the silver ring of the 4K gem.
fn least_share(filter: f64) -> f32 {
    if filter <= 0.5 {
        return 1.0;
    }
    let across = |at: f64| {
        let reach = filter.ceil() as i32 + 1;
        let (sum, squares) = (-reach..=reach)
            .map(|i| (1.0 - (at - i as f64).abs() / filter).max(0.0))
            .fold((0.0, 0.0), |(s, q), w| (s + w, q + w * w));
        squares / (sum * sum)
    };
    // By symmetry from the middle of a pixel to its edge; the least is at one or the other or between.
    let least = (0..=16).map(|k| across(k as f64 / 32.0)).fold(f64::MAX, f64::min);
    (least * least) as f32
}

/// What light paths brought where next to none arrive, brighter than what
/// camera paths saw there: better left out before noise is removed too.
pub(crate) fn few(light: &Finished, frame: &Frame, filter: f64) -> Vec<(u32, [f32; 4])> {
    let (w, h) = (frame.width, frame.height);
    let mut all = Frame {
        width: w,
        height: h,
        samples: frame.samples,
        xyz: vec![[0.0; 3]; w * h],
        variance_y: vec![0.0; w * h],
    };
    light.add_to(&mut all);
    // One arrival covers several pixels, which then hold the same luck.
    let one = least_share(filter);
    let around = |i: usize, r: usize| {
        let (x, y) = (i % w, i / w);
        (y.saturating_sub(r)..(y + r + 1).min(h))
            .flat_map(move |y| (x.saturating_sub(r)..(x + r + 1).min(w)).map(move |x| y * w + x))
    };
    (0..w * h)
        .filter_map(|i| {
            let v = all.xyz[i];
            if v == [0.0; 3] {
                return None;
            }
            // Without what light paths brought beside it: the edge of an arrival is
            // dimmer than its middle, and as lucky.
            let (n, beside) = around(i, 1).fold((0.0, 0.0), |(n, s), j| {
                (n + 1.0, s + (0..3).map(|c| frame.xyz[j][c] - all.xyz[j][c]).sum::<f32>())
            });
            if v.iter().sum::<f32>() * n < beside {
                return None;
            }
            let (sum, var) = around(i, REACH)
                .fold((0.0, 0.0), |(s, v), j| (s + all.xyz[j][1], v + all.variance_y[j]));
            let left = (var / (one * sum * sum).max(1e-30)).min(1.0);
            (left > 0.05).then(|| {
                (i as u32, [v[0] * left, v[1] * left, v[2] * left, all.variance_y[i] * left])
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::caustics::Arrival;

    /// How much of the light of a few arrivals on a dark picture is set aside.
    fn aside(at: &[[f32; 2]], filter: f64) -> f64 {
        let s = Settings { filter, ..Settings::default() };
        let (w, h) = (32, 32);
        let mut light = Light::default();
        for &at in at {
            light.add(
                &Arrival { at, value: [1.0, 1.0, 1.0] },
                &s,
                Crop { x0: 0, y0: 0, x1: w, y1: h },
            );
        }
        let empty = || Frame {
            width: w,
            height: h,
            samples: 1,
            xyz: vec![[1e-6; 3]; w * h],
            variance_y: vec![0.0; w * h],
        };
        let (light, mut frame) = (light.each(), empty());
        light.add_to(&mut frame);
        let all: f64 =
            frame.xyz.iter().map(|p| f64::from(p[1])).sum::<f64>() - 1e-6 * (w * h) as f64;
        few(&light, &frame, filter).iter().map(|(_, v)| f64::from(v[1])).sum::<f64>() / all
    }

    #[test]
    fn one_arrival_is_set_aside_whole_wherever_it_lands() {
        for filter in [0.5, 1.0, 1.5] {
            for k in 0..25 {
                let at = [16.0 + (k % 5) as f32 * 0.24, 16.0 + (k / 5) as f32 * 0.24];
                let part = aside(&[at], filter);
                assert!(part > 0.999, "filter {filter}, at {at:?}: {part}");
            }
        }
    }

    #[test]
    fn what_many_arrivals_agree_on_stays() {
        // Even over five pixels by five, by a rule that leaves no pattern.
        let at: Vec<[f32; 2]> = (0..400)
            .map(|k| {
                [
                    13.5 + 5.0 * (k as f32 * 0.7548777).fract(),
                    13.5 + 5.0 * (k as f32 * 0.5698403).fract(),
                ]
            })
            .collect();
        let part = aside(&at, 1.0);
        assert!(part < 0.1, "{part}");
    }
}
