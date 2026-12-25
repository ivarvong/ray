//! How many paths to start at the lamps.
//!
//! It differs tenfold from scene to scene. Glass in glass is lit by light paths
//! almost alone; wires in the open hardly need them, and every one takes time
//! from the camera's. So a few of both are tried first, and what they say of
//! noise and rays decides. The tries are thrown away, so that they can't lean
//! the picture, and count rays and not time, so that the choice is the same on
//! any machine.

use crate::{
    caustics,
    near::Near,
    path::{self, Observer, Source},
    render::{start, Batch, Crop, Pixel, Settings, Shot},
    world::World,
};
use spectra::*;

/// Squares that the picture is looked at in, at most, and the least pixels to a side.
const SQUARES: usize = 1024;
const SIDE: usize = 8;
/// Camera paths in each of the two tries of a square.
const FEW: u32 = 8;
/// Of the light paths of a first guess, one in so many is tried.
const PART: u64 = 32;
/// What a ray from a lamp costs in rays from the camera: what it brings has to
/// be kept, sorted and looked up too.
const DEAR: f64 = 2.0;
/// Noise that nobody sees: 1% of a pixel's brightness, squared.
const CLEAN: f64 = 1e-4;
/// Light paths are spread well over all of the lamps and what they aim at, so
/// their noise is about half of what single ones would have.
const SPREAD: f64 = 0.5;
/// Where light paths bring more than this share, the light is thrown by glass
/// or metal; and what such places, or the others, may lose, in doublings.
const THROWN: f64 = 0.25;
const LOSS: f64 = 0.12;
/// Doublings that a choice has to promise before the first guess is left for it.
const GAIN: f64 = 0.08;
/// Neighbours count like so many arrivals.
const NEIGHBOURS: f64 = 4.0;

/// Variance of one path, against a pixel's brightness squared, that luck would
/// have to bring for a mirror to be searched: noise of 10% at 32 paths.
const SEARCHED: f64 = 0.3;

#[derive(Clone, Copy, Default)]
struct Square {
    /** light by the camera's paths, and by light paths */
    seen: f64,
    sent: f64,
    /** variance of a pixel with `FEW` camera paths, and with one light path a pixel */
    by_eye: f64,
    by_lamp: f64,
    /** light paths that came */
    came: f64,
}

/// The most that a look takes of samples and light paths, for a first guess of `s.light_paths`.
pub fn most(s: &Settings) -> (u64, u64) {
    let side = side(s);
    (
        2 * (FEW as usize * s.width.div_ceil(side) * s.height.div_ceil(side)) as u64,
        runs(s) * caustics::BATCH,
    )
}
/// Of a square, in pixels.
fn side(s: &Settings) -> usize {
    SIDE.max(((s.width * s.height) as f64 / SQUARES as f64).sqrt().ceil() as usize)
}
/// Batches of light paths that are tried.
fn runs(s: &Settings) -> u64 {
    ((((s.width * s.height) as f64 * s.light_paths) as u64) / PART)
        .div_ceil(caustics::BATCH)
        .clamp(1, 64)
}

/// Light paths a pixel that give the least noise for the time. `s.light_paths`
/// is a first guess.
pub fn light_paths(world: &World, camera: &dyn Camera, s: &Settings) -> f64 {
    weigh(world, camera, s).0
}
/// The same, and the rays that finding out took.
pub fn weigh(world: &World, camera: &dyn Camera, s: &Settings) -> (f64, u64) {
    let (w, h, all) = (s.width, s.height, s.samples as f64);
    let trial = |seed: u64| Settings {
        samples: FEW,
        light_paths: s.light_paths / all * FEW as f64,
        seed: s.seed ^ seed,
        adaptive: false,
        gather: false,
        crop: None,
        ..s.clone()
    };
    let tries = [trial(0x5EED_0001), trial(0x5EED_0002)];
    let shots = tries.each_ref().map(|t| Shot::new(world, camera, t));
    let Some(split) = shots[0].split else { return (s.light_paths, 0) };
    let batches = shots.map(|shot| s.tracer.as_ref().map(|t| t.prepare(shot)));

    let side = side(s);
    let (tx, ty) = (w.div_ceil(side), h.div_ceil(side));
    let mut dice = Rng::new(s.seed ^ 0x5EED_0003, s.frame, 0, 0);
    let mut within =
        |from: usize, end: usize| from + (dice.f64() * side.min(end - from) as f64) as usize;
    let spots: Vec<(usize, usize)> =
        (0..tx * ty).map(|t| (within(t % tx * side, w), within(t / tx * side, h))).collect();
    let goals = vec![FEW; spots.len()];
    let mut rays = 0;
    let [one, two] = [0, 1].map(|k| {
        let mut pixels = vec![Pixel::default(); spots.len()];
        rays += shots[k].take(batches[k].as_deref(), |i| spots[i], &mut pixels, &goals, u64::MAX);
        pixels
    });
    let mut squares: Vec<Square> = one
        .iter()
        .zip(&two)
        .map(|(a, b)| {
            let [a, b] = [a, b].map(|p| p.sum.map(|v| v / FEW as f64));
            Square {
                seen: 0.5 * (a[1] + b[1]),
                by_eye: (0..3).map(|c| (a[c] - b[c]).powi(2)).sum::<f64>() / 6.0,
                ..Square::default()
            }
        })
        .collect();

    let (full, first) = (Crop { x0: 0, y0: 0, x1: w, y1: h }, &tries[0]);
    let tried = caustics::batches(first).max(1).min(runs(s));
    let (mut out, mut lamp_rays, mut sent) = (Vec::new(), 0, 0);
    let follow: Option<&dyn Batch> = batches[0].as_deref().filter(|b| b.sends());
    for k in 0..tried {
        lamp_rays += match follow {
            Some(b) => b.arrivals(full, k, &mut out),
            None => caustics::arrivals(world, split, first, full, k, &mut out),
        };
        sent += caustics::members(first, k).count();
    }
    // What one path a pixel would bring to a pixel of the square.
    let each = (w * h) as f64 / sent.max(1) as f64 / (side * side) as f64;
    // An arrival is shared among pixels by the filter.
    let shared = if s.filter > 0.5 { (2.0 / 3.0 / s.filter).powi(2) } else { 1.0 };
    for a in &out {
        let (x, y) = (a.at[0].max(0.0) as usize / side, a.at[1].max(0.0) as usize / side);
        if x >= tx || y >= ty {
            continue;
        }
        let k = &mut squares[y * tx + x];
        k.came += 1.0;
        k.sent += a.value[1] as f64 * each;
        k.by_lamp += a.value.iter().map(|v| (*v as f64).powi(2)).sum::<f64>() / 3.0 * each * shared;
    }

    let mut light: Vec<f64> = squares.iter().map(|k| k.seen + k.sent).collect();
    light.sort_by(f64::total_cmp);
    let dark = 0.25 * light[light.len() / 2] + 1e-300;
    // For one path of each kind a pixel, against brightness.
    let noise: Vec<[f64; 2]> = squares
        .iter()
        .enumerate()
        .map(|(t, k)| {
            // Light paths land here and there. A square where none of so few did is
            // not free of their noise, so what its neighbours saw counts too.
            let (x, y) = (t % tx, t / tx);
            let (mut sum, mut n) = (0.0, 0.0);
            for b in y.saturating_sub(1)..(y + 2).min(ty) {
                for a in x.saturating_sub(1)..(x + 2).min(tx) {
                    sum += squares[b * tx + a].by_lamp;
                    n += 1.0;
                }
            }
            let by_lamp = (k.by_lamp * k.came + sum / n * NEIGHBOURS) / (k.came + NEIGHBOURS);
            let over = (k.seen + k.sent + dark).powi(-2);
            [k.by_eye * over * FEW as f64 / all, by_lamp * SPREAD * over]
        })
        .collect();
    let (eye, lamp) = (
        rays as f64 / (2 * FEW as usize * squares.len()) as f64,
        DEAR * lamp_rays as f64 / sent.max(1) as f64,
    );
    // Doublings of error, as an eye has it, and of time.
    let time = |n: f64| (all * eye + n * lamp).log2();
    let wrong = |n: f64| noise.iter().map(move |[e, l]| (e + l / n + CLEAN).log2());
    let cost = |n: f64| wrong(n).sum::<f64>() / noise.len() as f64 + time(n);
    // Gains elsewhere may not be paid for by the light that glass throws, nor
    // the other way round: neither part may lose much by the choice.
    let thrown: Vec<bool> = squares.iter().map(|k| k.sent > THROWN * (k.seen + k.sent)).collect();
    let lost = |n: f64| {
        [true, false]
            .map(|which| {
                let part: Vec<f64> = wrong(n)
                    .zip(wrong(s.light_paths))
                    .zip(&thrown)
                    .filter(|(_, t)| **t == which)
                    .map(|((a, b), _)| a - b)
                    .collect();
                if part.is_empty() {
                    0.0
                } else {
                    part.iter().sum::<f64>() / part.len() as f64 + time(n) - time(s.light_paths)
                }
            })
            .into_iter()
            .fold(0.0, f64::max)
    };
    // Kept to 24 bits: the last ones of a power are not the same on every machine.
    let best = (0..=24)
        .map(|k| (all * 2f64.powf(-6.0 + 0.3125 * k as f64)) as f32 as f64)
        .filter(|n| lost(*n) < LOSS)
        .min_by(|a, b| cost(*a).total_cmp(&cost(*b)))
        .filter(|n| cost(*n) < cost(s.light_paths) - GAIN)
        .unwrap_or(s.light_paths);
    (best, rays + lamp_rays)
}

/// The picture's middle brightness, and what one sample in 200 is over, by one
/// path in each of some thousand places.
pub fn usual(world: &World, camera: &dyn Camera, s: &Settings) -> [f64; 2] {
    let few = Settings {
        samples: 1,
        seed: s.seed ^ 0x5EED_0004,
        adaptive: false,
        gather: false,
        crop: None,
        light_paths: 0.0,
        ..s.clone()
    };
    let shot = Shot::new(world, camera, &few);
    let batch = few.tracer.as_ref().map(|t| t.prepare(shot));
    let mut dice = Rng::new(few.seed, s.frame, 0, 0);
    let spots: Vec<(usize, usize)> = (0..(s.width * s.height * s.samples as usize / 512)
        .clamp(512, 8192))
        .map(|_| ((dice.f64() * s.width as f64) as usize, (dice.f64() * s.height as f64) as usize))
        .collect();
    let mut pixels = vec![Pixel::default(); spots.len()];
    shot.take(batch.as_deref(), |i| spots[i], &mut pixels, &vec![1; spots.len()], u64::MAX);
    let mut light: Vec<f64> = pixels.iter().map(|p| p.sum[1]).collect();
    light.sort_by(f64::total_cmp);
    [light[light.len() / 2], light[light.len() * 199 / 200]]
}

/// What searches found in mirrors: which one, all of its light, and how much
/// more often luck would have to try for it.
#[derive(Default)]
struct Finds(Vec<(u32, Spectrum, f64)>);
impl Observer for Finds {
    fn light(&mut self, _: Source, _: Option<u32>, _: Spectrum) {}
    fn found(&mut self, mirror: u32, value: Spectrum, times: f64) {
        self.0.push((mirror, value, times));
    }
}

/// The world without the mirrors that `World::glint` searches for little: what
/// it finds there, luck finds nearly as well, and every search takes time. A
/// few paths tell, as each find says how rarely luck would have made it. `None`
/// if all are worth it.
pub fn mirrors(world: &World, camera: &dyn Camera, s: &Settings) -> Option<World> {
    let few = Settings { samples: 1, seed: s.seed ^ 0x5EED_0005, crop: None, ..s.clone() };
    let shot = Shot::new(world, camera, s);
    let near = Near::empty(&shot);
    let limit = path::Limit {
        max_depth: s.max_depth,
        split: shot.split,
        one_wavelength: camera.disperses(),
        near: near.as_ref(),
    };
    let mut dice = Rng::new(few.seed, s.frame, 0, 0);
    let spots = (s.width * s.height * s.samples as usize / 256).clamp(1024, 8192);
    let side = SIDE.max(((s.width * s.height) as f64 / SQUARES as f64).sqrt().ceil() as usize);
    let (tx, ty) = (s.width.div_ceil(side), s.height.div_ceil(side));
    let (mut seen, mut finds) = (vec![[0.0; 2]; tx * ty], Vec::new());
    for k in 0..spots {
        let (x, y) =
            ((dice.f64() * s.width as f64) as usize, (dice.f64() * s.height as f64) as usize);
        let at = y / side * tx + x / side;
        let (l, Some(mut go)) = start(camera, &few, x, y, k as u32) else { continue };
        let mut found = Finds::default();
        let light = s.sensor.expose(
            &l,
            path::trace(world, go.ray, go.weight, &l, &mut go.rng, limit, &mut found).radiance,
        )[1];
        if light.is_finite() {
            seen[at][0] += 1.0;
            seen[at][1] += light;
        }
        finds.extend(
            found
                .0
                .into_iter()
                .map(|(mirror, v, times)| (mirror, at, s.sensor.expose(&l, v)[1].powi(2) * times)),
        );
    }
    let mut light: Vec<f64> = seen.iter().filter(|s| s[0] > 0.0).map(|s| s[1] / s[0]).collect();
    light.sort_by(f64::total_cmp);
    let dark = 0.25 * light.get(light.len() / 2).copied().unwrap_or(0.0) + 1e-300;
    let mut luck = std::collections::BTreeMap::new();
    for (mirror, at, v) in finds {
        let over = (seen[at][1] / seen[at][0] + dark).powi(-2);
        if v.is_finite() {
            *luck.entry(mirror).or_insert(0.0) += v * over / spots as f64;
        }
    }
    let worth = |o: u32| luck.get(&o).is_some_and(|v| *v > SEARCHED);
    world.mirrors().any(|(o, _)| !worth(o)).then(|| world.with_mirrors(worth))
}
