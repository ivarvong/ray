//! Lamp light kept where it lands, for camera paths that get there by way of
//! metal or glass, or off another matte surface.
//!
//! Light that focusing surfaces throw on a matte one is out of such a path's
//! reach: only luck leads it back to the lamp, and the lens does not see the
//! place directly, which is how `caustics` gets by. So the path adds up what
//! landed close by. That blurs this light over a disk at most a pixel in radius,
//! as the camera would see it from there (wider below 64 samples), and by `BAND`
//! in wavelength. Nothing else about it is approximate. With more samples more
//! lands, so its unevenness goes the way of all other noise, and the blur shrinks
//! too, though slowly. `Settings::gather` turns all of it off.
//!
//! Big pictures need more of this light than there is room for, so samples are
//! taken in rounds, each with its own.

use crate::{
    caustics::Walk,
    instance::Instance,
    render::{Crop, Settings, Shot},
    split::{share, Split},
    watch::{self, Watch},
    work,
    world::{LightPath, Object, World},
};
use spectra::*;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Mutex,
};

/// Half width in nanometres of the triangle within which wavelengths match.
const BAND: f64 = 20.0;
const BATCH: u64 = 4096;
/// With so many paths per pixel, look a pixel far.
const PATHS: f64 = 4.0;

/// How much light is to land, and how far to look for it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    pub rounds: u32,
    /** in each round */
    pub paths: u64,
    /** in pixels as wide as those of the picture */
    pub reach: f64,
}

impl Plan {
    pub fn of(s: &Settings) -> Plan {
        let pixels = (s.width * s.height) as f64;
        // In step with the samples: a small part of the work that light paths and
        // they take anyway.
        let each = (s.light_paths * 0.25).min(s.samples as f64 / 16.0);
        // A round needs samples to see it.
        let most = s.round.max(1) as f64;
        let rounds = (pixels * each / most).ceil().clamp(1.0, (s.samples / 4).max(1) as f64);
        let paths = (pixels * each / rounds).min(most).ceil();
        // With `PATHS` a pixel, look a pixel far; with fewer, further. More are
        // for less noise first, so the blur shrinks only by their eighth root.
        let wide = (PATHS * pixels / (paths * rounds)).sqrt();
        let reach = if wide > 1.0 { wide } else { wide.sqrt().sqrt() };
        Plan { rounds: rounds as u32, paths: paths as u64, reach }
    }
}

/// Power that landed somewhere.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Landed {
    /// From the eye. A moving object is taken back to where it was when the
    /// shutter opened.
    p: [f32; 3],
    /// Back to where it came from.
    from: [f32; 3],
    /// Per nanometre at each wavelength it carries, and those wavelengths.
    power: [f32; N_LAMBDA],
    nm: [f32; N_LAMBDA],
    object: u32,
    bounces: u32,
    /// `Split::sent` of the way it set out.
    sent: f32,
}

impl Landed {
    /// Four for each number in it, the lowest first.
    const BYTES: usize = 4 * (9 + 2 * N_LAMBDA);
    fn bytes(&self) -> impl Iterator<Item = u8> {
        let mut to = [[0; 4]; Landed::BYTES / 4];
        let floats = self
            .p
            .into_iter()
            .chain(self.from)
            .chain(self.power)
            .chain(self.nm)
            .chain([self.sent])
            .map(f32::to_le_bytes);
        for (to, v) in
            to.iter_mut().zip(floats.chain([self.object, self.bounces].map(u32::to_le_bytes)))
        {
            *to = v;
        }
        to.into_iter().flatten()
    }
    /// `None` if a number in it is none.
    fn of(bytes: &[u8]) -> Option<Landed> {
        let word = |i: usize| [0, 1, 2, 3].map(|j| bytes[4 * i + j]);
        let f = |i: usize| f32::from_le_bytes(word(i));
        const N: usize = 6 + 2 * N_LAMBDA;
        (0..=N).all(|i| f(i).is_finite()).then(|| Landed {
            p: [0, 1, 2].map(f),
            from: [3, 4, 5].map(f),
            power: std::array::from_fn(|i| f(6 + i)),
            nm: std::array::from_fn(|i| f(6 + N_LAMBDA + i)),
            sent: f(N),
            object: u32::from_le_bytes(word(N + 1)),
            bounces: u32::from_le_bytes(word(N + 2)),
        })
    }
}

/// All that landed, sorted into cubes.
#[derive(Debug, PartialEq)]
pub struct Near {
    /// Places and objects apart from the rest, as most are looked at in vain.
    places: Vec<([f32; 3], u32)>,
    landed: Vec<Landed>,
    /// One bit for each of eight times as many buckets: whether anything landed
    /// within reach of its cubes. Most questions end here.
    lit: Vec<u64>,
    /// Where each bucket of cubes starts in both.
    starts: Vec<u32>,
    side: f64,
    eye: Vec3,
    /// How far to look: so much at the eye, and more for every metre away.
    reach: [f64; 2],
    /// What `seen` multiplies by.
    camera: f64,
    /// The objects it knows about.
    takes: Vec<bool>,
    pub rays: u64,
}

/// What it takes to tell what is worth keeping where.
struct Field<'a> {
    world: &'a World,
    split: Split<'a>,
    s: &'a Settings,
    plan: Plan,
    eye: Vec3,
    reach: [f64; 2],
    takes: Vec<bool>,
    camera: f64,
}

impl<'a> Field<'a> {
    fn of(shot: &Shot<'a>) -> Option<Field<'a>> {
        let Shot { world, s, split: Some(split), .. } = *shot else { return None };
        if !s.gather {
            return None;
        }
        let (eye, pixel) = pixel(shot)?;
        let plan = Plan::of(s);
        let reach = pixel.map(|p| p * plan.reach);
        let takes: Vec<bool> = world
            .objects
            .iter()
            .map(|o| {
                !o.material.focuses() && !o.material.is_delta() && {
                    // Light stays put when a surface moves under it. A little of that
                    // is lost in the motion's own blur; more is left to camera paths.
                    let travel = instance(&*o.shape).map_or(0.0, Instance::travel);
                    let near = o
                        .shape
                        .bounds()
                        .map_or(0.0, |b| (eye.max(b.min).min(b.max) - eye).length());
                    travel <= 8.0 * (reach[0] + reach[1] * near)
                }
            })
            .collect();
        if !takes.contains(&true) {
            return None;
        }
        let camera = s.samples as f64 * s.light_paths
            / (plan.paths as f64 * plan.rounds as f64 * std::f64::consts::PI);
        Some(Field { world, split, s, plan, eye, reach, takes, camera })
    }

    /// Whether to keep what landed, coming from there with such a `Split::sent`:
    /// what camera paths find anyway needs no room.
    fn keeps(
        &self,
        material: &dyn Material,
        hit: &Hit,
        from: Vec3,
        l: &Wavelengths,
        sent: f64,
    ) -> bool {
        let pdf = from.dot(hit.ng).abs() * std::f64::consts::FRAC_1_PI;
        material.even(hit, l).is_none()
            || share(sent, against(self.camera, self.reach, self.eye, hit, from, pdf)) > 0.0
    }

    /// Follows one of `Near::batches`. Returns the rays it took.
    fn follow(&self, round: u32, batch: u64, out: &mut Vec<Landed>) -> u64 {
        let paths = self.plan.paths;
        (batch * BATCH..((batch + 1) * BATCH).min(paths))
            .map(|k| self.one(round as u64 * paths + k, out))
            .sum()
    }
}

/// What one batch of light paths left, as bytes to send elsewhere.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Piece {
    pub landed: Vec<u8>,
    pub rays: u64,
}

/// Batches of a round as they come in, one after another: one copy of what
/// landed, and no more.
#[derive(Debug, Default)]
pub struct Pile {
    landed: Vec<Landed>,
    batches: u64,
    rays: u64,
}
impl Pile {
    /// With room for so many records of `Piece::BYTES`.
    pub fn new(records: usize) -> Pile {
        Pile { landed: Vec::with_capacity(records), batches: 0, rays: 0 }
    }
    pub fn batches(&self) -> u64 {
        self.batches
    }
    pub fn records(&self) -> u64 {
        self.landed.len() as u64
    }
    /// Adds the next batch. `false` if it is not what `Near::follow` makes for this scene.
    pub fn add(&mut self, shot: &Shot, piece: &Piece) -> bool {
        let Some(field) = Field::of(shot) else { return false };
        let all = piece.landed.chunks_exact(Landed::BYTES);
        if !all.remainder().is_empty() || all.len() as u64 > BATCH {
            return false;
        }
        for a in all {
            let Some(a) =
                Landed::of(a).filter(|a| field.takes.get(a.object as usize) == Some(&true))
            else {
                return false;
            };
            self.landed.push(a);
        }
        self.batches += 1;
        self.rays = self.rays.saturating_add(piece.rays);
        true
    }
}
impl Piece {
    /** of each record in it */
    pub const BYTES: usize = Landed::BYTES;
}

impl Near {
    /// What lands in one of `Shot::rounds`. `None` if the scene or the settings
    /// have no use for it.
    pub fn new(shot: &Shot, round: u32, watch: &dyn Watch) -> Option<Near> {
        let field = Field::of(shot)?;
        let (landed, rays) = follow_all(&field, round, watch);
        Some(Near::sort(field, landed, rays))
    }

    /// Nothing landed: it only says which places would add up what does.
    pub(crate) fn empty(shot: &Shot) -> Option<Near> {
        Some(Near::sort(Field::of(shot)?, Vec::new(), 0))
    }

    /// How many batches of light paths a round takes. Fixed before the first
    /// lands: to stop by how much did would lean the picture. As a path lands
    /// once at most, this caps the room as well; `Settings::round` sets it.
    pub fn batches(s: &Settings) -> u64 {
        Plan::of(s).paths.div_ceil(BATCH)
    }

    /// Follows one of them, anywhere. Always the same bytes.
    pub fn follow(shot: &Shot, round: u32, batch: u64) -> Piece {
        let mut out = Vec::new();
        let rays = Field::of(shot).map_or(0, |f| f.follow(round, batch, &mut out));
        Piece { landed: out.iter().flat_map(Landed::bytes).collect(), rays }
    }

    /// The same as `new` to the last bit, from all batches of a round in their
    /// order. `None` also if some are not what `follow` makes for this scene.
    pub fn of(shot: &Shot, pieces: &[Piece]) -> Option<Near> {
        let mut pile = Pile::new(pieces.iter().map(|p| p.landed.len() / Landed::BYTES).sum());
        pieces.iter().all(|p| pile.add(shot, p)).then(|| Near::from(shot, pile))?
    }

    /// The same from a pile that all batches of the round were added to.
    pub fn from(shot: &Shot, pile: Pile) -> Option<Near> {
        let field = Field::of(shot)?;
        (pile.batches == Near::batches(shot.s)).then(|| Near::sort(field, pile.landed, pile.rays))
    }

    fn sort(
        Field { eye, reach, takes, camera, .. }: Field,
        mut landed: Vec<Landed>,
        rays: u64,
    ) -> Near {
        let mut far: Vec<f32> =
            landed.iter().map(|a| (reach[0] + reach[1] * length(a.p)) as f32).collect();
        let side = if far.is_empty() {
            1.0
        } else {
            let m = far.len() / 2;
            3.0 * *far.select_nth_unstable_by(m, f32::total_cmp).1 as f64
        };
        let n = landed.len().next_power_of_two();
        let mut starts = vec![0u32; n + 1];
        for a in &landed {
            starts[bucket(cell(a.p, side), n) + 1] += 1;
        }
        for i in 0..n {
            starts[i + 1] += starts[i];
        }
        let mut lit = vec![0u64; n.div_ceil(8)];
        for a in &landed {
            // A little further than from here, as those who ask may be further off.
            let r =
                (1.01 * (reach[0] + reach[1] * length(a.p)) + 1e-6 * length(a.p)).min(side) as f32;
            around(a.p, r, side, |c| {
                let b = bucket(c, 8 * n);
                lit[b / 64] |= 1 << (b % 64);
            });
        }
        let mut to = starts.clone();
        let mut order = vec![0u32; landed.len()];
        for (i, a) in landed.iter().enumerate() {
            let to = &mut to[bucket(cell(a.p, side), n)];
            order[*to as usize] = i as u32;
            *to += 1;
        }
        drop(to);
        // Moved where they are, ring by ring, as there may be no room for all twice.
        for i in 0..order.len() {
            let (first, mut at) = (landed[i], i);
            loop {
                let from = std::mem::replace(&mut order[at], at as u32) as usize;
                if from == i {
                    landed[at] = first;
                    break;
                }
                landed[at] = landed[from];
                at = from;
            }
        }
        drop(order);
        Near {
            camera,
            places: landed.iter().map(|a| (a.p, a.object)).collect(),
            landed,
            lit,
            starts,
            side,
            eye,
            reach,
            takes,
            rays,
        }
    }

    /// Whether paths that meet `object` after their first surface are to add up
    /// `light` there, and leave the search for its lamps be.
    pub fn takes(&self, object: u32) -> bool {
        self.takes[object as usize]
    }

    /// Density of camera paths that leave `hit` towards `dir`, to weigh against
    /// `Split::sent`: of the light that lands within reach, large lamps are found
    /// more surely by going on, small ones by what landed. What landed is the same
    /// for all samples of a pixel, so the more of those, the more going on counts.
    pub fn seen(&self, hit: &Hit, dir: Vec3, pdf: f64) -> f64 {
        against(self.camera, self.reach, self.eye, hit, dir, pdf)
    }

    /// Its share of the lamp light that reaches `hit` by way of focusing surfaces alone, at most
    /// `bounces` of them, and leaves it towards `wo`.
    #[allow(clippy::too_many_arguments)]
    pub fn light(
        &self,
        world: &World,
        (hit, object): (&Hit, u32),
        wo: Vec3,
        time: f64,
        l: &Wavelengths,
        bounces: u32,
    ) -> Spectrum {
        let o = &world.objects[object as usize];
        let p = at_rest(&*o.shape, hit.p, time) - self.eye;
        let r = (self.reach[0] + self.reach[1] * p.length()).min(self.side);
        let (r2, n) = ((r * r) as f32, self.starts.len() - 1);
        let p = p.to_array().map(|v| v as f32);
        let here = bucket(cell(p, self.side), 8 * n);
        if self.lit[here / 64] >> (here % 64) & 1 == 0 {
            return Spectrum::ZERO;
        }
        // The side and normal that `eval` goes by.
        let side = 1f64.copysign(wo.dot(hit.ng));
        let normal = if wo.dot(hit.ns) * side > 0.0 { hit.ns * side } else { hit.ng * side };
        let even = o.material.even(hit, l);
        let mut sum = Spectrum::ZERO;
        around(p, r as f32, self.side, |c| {
            let b = bucket(c, n);
            let some = self.starts[b] as usize..self.starts[b + 1] as usize;
            for (i, (q, on)) in some.clone().zip(&self.places[some]) {
                let d = [q[0] - p[0], q[1] - p[1], q[2] - p[2]];
                if d[0] * d[0] + d[1] * d[1] + d[2] * d[2] >= r2 || *on != object {
                    continue;
                }
                let a = &self.landed[i];
                if a.bounces > bounces {
                    continue;
                }
                let power = a.at(l);
                // Another cube may share the bucket.
                if power == Spectrum::ZERO || cell(a.p, self.side) != c {
                    continue;
                }
                let from = vec3(a.from[0] as f64, a.from[1] as f64, a.from[2] as f64);
                let steep = from.dot(hit.ng) * side;
                if even.is_some() {
                    let cos = from.dot(normal);
                    if steep > 0.0 && cos > 0.0 {
                        sum = sum
                            + power
                                * (cos / steep.max(1e-3)
                                    * share(
                                        a.sent as f64,
                                        self.seen(hit, from, cos * std::f64::consts::FRAC_1_PI),
                                    ));
                    }
                } else {
                    let (f, pdf) = o.material.eval(hit, wo, from, l);
                    sum = sum
                        + f * power
                            * (share(a.sent as f64, self.seen(hit, from, pdf))
                                / steep.abs().max(1e-3));
                }
            }
        });
        sum * even.unwrap_or(Spectrum::ONE) * (1.0 / (std::f64::consts::PI * r * r))
    }
}

impl Landed {
    fn at(&self, l: &Wavelengths) -> Spectrum {
        let mut out = [0.0; N_LAMBDA];
        for (&power, &nm) in self.power.iter().zip(&self.nm).filter(|p| *p.0 > 0.0) {
            for (out, want) in out.iter_mut().zip(l.0) {
                *out += power as f64 * (1.0 - (want - nm as f64).abs() / BAND).max(0.0) / BAND;
            }
        }
        Spectrum(out)
    }
}

/// Pairs of rays that `pixel` asks the lens for in the middle, and in all.
const MIDDLE: u64 = 256;
const TRIES: u64 = 1024;

/// The eye, and how wide a pixel in the middle of the picture is: there, and
/// more for every metre away. A lens blocks some rays, so it is asked until two
/// neighbours get through; one that shows nothing in the middle, elsewhere in the
/// picture. `None` if it blocks them all: then camera paths look for all of the
/// light themselves, as with `Settings::gather` off.
fn pixel(shot: &Shot) -> Option<(Vec3, [f64; 2])> {
    let (w, l) = (shot.s.width as f64, Wavelengths::sample(0.5));
    let (a, b) = (0..TRIES).find_map(|k| {
        // Beside the middle, not in it: there a real lens has no direction to lay
        // its opening out by, so two rays through "the same" point of it would not be.
        let [x, y] = if k < MIDDLE { [0.5, 0.5] } else { Rng::new(k, 1, 0, 0).pair() };
        let ray =
            |dx: f64| shot.camera.ray([x + dx / w, y], &l, &mut Rng::new(k, 0, 0, 0)).map(|r| r.0);
        Some((ray(1.0)?, ray(2.0)?))
    })?;
    let wide = [(b.origin - a.origin).length(), (b.dir - a.dir).length()];
    (wide[0] + wide[1] > 0.0).then_some((a.origin, wide))
}

/// See `Near::seen`.
fn against(camera: f64, reach: [f64; 2], eye: Vec3, hit: &Hit, dir: Vec3, pdf: f64) -> f64 {
    let r = reach[0] + reach[1] * (hit.p - eye).length();
    camera * pdf / (dir.dot(hit.ng).abs().max(1e-3) * r * r)
}

/// `p` on `shape` at `time`, taken back to when the shutter opened.
fn at_rest(shape: &dyn Shape, p: Vec3, time: f64) -> Vec3 {
    instance(shape).map_or(p, |i| i.at_rest(p, time))
}
fn instance(shape: &dyn Shape) -> Option<&Instance> {
    shape.as_any()?.downcast_ref()
}

fn length(p: [f32; 3]) -> f64 {
    p.iter().map(|v| (*v as f64).powi(2)).sum::<f64>().sqrt()
}
fn cell(p: [f32; 3], side: f64) -> [i64; 3] {
    p.map(|v| (v as f64 / side).floor() as i64)
}
/// Every cube that comes within `r` of `p` on each axis.
fn around(p: [f32; 3], r: f32, side: f64, mut f: impl FnMut([i64; 3])) {
    let (low, high) = (cell(p.map(|v| v - r), side), cell(p.map(|v| v + r), side));
    for z in low[2]..=high[2] {
        for y in low[1]..=high[1] {
            for x in low[0]..=high[0] {
                f([x, y, z]);
            }
        }
    }
}
fn bucket(c: [i64; 3], n: usize) -> usize {
    let h = c
        .iter()
        .fold(0u64, |h, &v| (h ^ v as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(29));
    ((h ^ h >> 32) & (n as u64 - 1)) as usize
}

fn follow_all(field: &Field, round: u32, watch: &dyn Watch) -> (Vec<Landed>, u64) {
    let (parts, next, batches) =
        (Mutex::new(Vec::new()), AtomicU64::new(0), Near::batches(field.s));
    watch.pass("landing light", batches as usize);
    work::each(work::workers(field.s.threads), || loop {
        let batch = next.fetch_add(1, Ordering::Relaxed);
        if batch >= batches {
            return;
        }
        watch.begin(batch as usize);
        let mut out = Vec::new();
        let rays = field.follow(round, batch, &mut out);
        watch.end(watch::did(rays, BATCH.min(field.plan.paths - batch * BATCH)));
        parts.lock().unwrap_or_else(|e| e.into_inner()).push((batch, out, rays));
    });
    watch.pass_done();
    let mut parts = parts.into_inner().unwrap_or_else(|e| e.into_inner());
    // In the order of their numbers, whoever followed them.
    parts.sort_unstable_by_key(|p| p.0);
    let rays = parts.iter().map(|p| p.2).sum();
    let mut all = Vec::with_capacity(parts.iter().map(|p| p.1.len()).sum());
    parts.into_iter().for_each(|p| all.extend(p.1));
    (all, rays)
}

impl Field<'_> {
    /// Follows light path `k` until it lands. Returns the rays it took.
    fn one(&self, k: u64, out: &mut Vec<Landed>) -> u64 {
        let Field { world, split, s, plan: Plan { paths, .. }, eye, ref takes, .. } = *self;
        let make = if s.stratified { Rng::stratified } else { Rng::new };
        // Away from the paths that `caustics` sends.
        let mut rng = make(s.seed ^ 0x4EA2_11E5, s.frame, u64::MAX - (k >> 32), k as u32);
        let l = Wavelengths::sample(rng.f64());
        let (open, shut) = split.camera.shutter();
        let time = open + (shut - open) * rng.f64();
        let Some(LightPath { ray, power, lamp, caster, distance }) =
            world.start_light(time, &l, &mut rng)
        else {
            return 0;
        };
        let mut w = Walk { ray, beta: power, l, collapsed: false, lamp, caster, start: None };
        let nowhere = Crop { x0: 0, y0: 0, x1: 0, y1: 0 };
        for depth in 0..s.max_depth {
            let rays = depth as u64 + 1;
            let Some((hit, object)) = world.hit(&w.ray) else { return rays };
            if depth == 0 && (object != caster || (hit.t - distance).abs() > 1e-6 * distance) {
                return rays;
            }
            let Object { material, shape } = &world.objects[object as usize];
            if material.focuses() {
                if w.bounce(
                    world,
                    split,
                    s,
                    nowhere,
                    (hit, object),
                    depth,
                    &mut rng,
                    &mut |_, _| {},
                ) {
                    continue;
                }
                return rays;
            }
            if !takes[object as usize] {
                return rays;
            }
            let (from, sent) = (-w.ray.dir, w.start.unwrap_or(0.0));
            if !self.keeps(&**material, &hit, from, &w.l, sent) {
                return rays;
            }
            let beta = if from.dot(hit.ng) < 0.0 {
                w.beta * material.interior(hit.t, &w.l)
            } else {
                w.beta
            };
            out.push(Landed {
                p: (at_rest(&**shape, hit.p, time) - eye).to_array().map(|v| v as f32),
                from: from.to_array().map(|v| v as f32),
                power: std::array::from_fn(|i| {
                    (beta.0[i] / (Wavelengths::pdf(w.l.0[i]) * N_LAMBDA as f64 * paths as f64))
                        as f32
                }),
                nm: w.l.0.map(|v| v as f32),
                object,
                bounces: depth,
                sent: sent as f32,
            });
            return rays;
        }
        s.max_depth as u64
    }
}
