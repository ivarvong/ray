//! A shader's material for `trace`, one ray at a time. Directions and places
//! are worked out in 64 bits; the shader itself is 32-bit by definition, so its
//! part of the picture is the same here as in the fast engines.

use crate::door::{Stage, KEPT, PLACE};
use crate::run::{Desk, Eight, Far, Row, Runner, Scratch, LANES};
use crate::Shader;
use spectra::{Hit, Material, Ray, Rng, Scatter, Spectrum, Vec3, Wavelengths};
use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

/// A shader with the numbers one material gives it.
#[derive(Clone)]
pub struct Ready {
    pub shader: Arc<Shader>,
    pub row: Vec<u32>,
    run: Arc<Runs>,
}
struct Runs {
    surface: Option<Runner>,
    eval: Option<Runner>,
    sample: Option<Runner>,
    glow: Option<Runner>,
    color: Option<Runner>,
    number: Option<Runner>,
    sky: Option<Runner>,
    ray: Option<Runner>,
    distance: Option<Runner>,
    tally: Tally,
    focuses: OnceLock<bool>,
    eights: OnceLock<Eights>,
    middle: OnceLock<f64>,
}

/// What a material's shader did, counted by each thread in a place of its own:
/// one that all write to would cost more than most shaders do.
#[derive(Default)]
struct Tally([Line; 16]);
#[derive(Default)]
#[repr(align(128))]
struct Line([AtomicU64; 3]);
/// Places where light was lost: a trap, or no turns left. Then places asked about, and operations that took.
const LOST: usize = 0;
const MET: usize = 1;
const SPENT: usize = 2;
impl Tally {
    fn add(&self, what: usize, n: u64) {
        self.0[MINE.with(|m| *m)].0[what].fetch_add(n, Ordering::Relaxed);
    }
    fn total(&self, what: usize) -> u64 {
        self.0.iter().map(|l| l.0[what].load(Ordering::Relaxed)).sum()
    }
}
static THREADS: AtomicUsize = AtomicUsize::new(0);
thread_local! { static MINE: usize = THREADS.fetch_add(1, Ordering::Relaxed) % 16; }

impl Ready {
    /// Refuses a pattern, which has no scattering of its own.
    pub fn new(shader: Arc<Shader>, row: Vec<u32>) -> Result<Ready, String> {
        Ready::with(shader, row, |_| None)
    }
    /// With stages that run elsewhere, where `far` has something for them.
    pub fn with(
        shader: Arc<Shader>,
        row: Vec<u32>,
        far: impl Fn(Stage) -> Option<Far>,
    ) -> Result<Ready, String> {
        let run = |s| shader.stage(s).map(|f| Runner::of(f, s, shader.turns, far(s), Some(&row)));
        let run = Arc::new(Runs {
            surface: run(Stage::Surface),
            eval: run(Stage::Eval),
            sample: run(Stage::Sample),
            glow: run(Stage::Glow),
            color: run(Stage::Color),
            number: run(Stage::Number),
            sky: run(Stage::Sky),
            ray: run(Stage::Ray),
            distance: run(Stage::Distance),
            tally: Tally::default(),
            focuses: OnceLock::new(),
            middle: OnceLock::new(),
            eights: OnceLock::new(),
        });
        Ok(Ready { shader, row, run })
    }
    /// The colour that a pattern gives to a place, in the shape's own space.
    pub fn color(&self, p: Vec3, n: Vec3, wide: f64, time: f64, l: &Wavelengths) -> Spectrum {
        let Some(r) = &self.run.color else { return Spectrum::ZERO };
        let mut args = [0f32; PLACE + 4];
        args[..PLACE].copy_from_slice(&told(p, n, wide, time));
        args[PLACE..].copy_from_slice(&l.0.map(|v| v as f32));
        self.run.tally.add(MET, 1);
        let (v, good) = call::<4>(&self.run, r, &self.row, &args);
        if !good {
            self.run.tally.add(LOST, 1);
        }
        Spectrum(v.map(|v| v as f64))
    }
    /// The number that a pattern gives to a place, in the shape's own space; 0
    /// where it fails to.
    pub fn number(&self, p: Vec3, n: Vec3, wide: f64, time: f64) -> f64 {
        let Some(r) = &self.run.number else { return 0.0 };
        self.run.tally.add(MET, 1);
        let ([v], good) = call::<1>(&self.run, r, &self.row, &told(p, n, wide, time));
        if !good {
            self.run.tally.add(LOST, 1);
        }
        v as f64
    }
    /// The middle one of the numbers it gives to 255 places, from a few
    /// millimetres to a metre from the shape's origin.
    pub fn middle(&self) -> f64 {
        *self.run.middle.get_or_init(|| {
            let mut all: Vec<f64> = (0..255)
                .map(|k| {
                    let s = crate::honest::spot(k);
                    self.number(s.p, s.n, s.wide, 0.0)
                })
                .collect();
            all.sort_by(f64::total_cmp);
            all[127]
        })
    }
    /// A lens at one point of the film; `asks` as in `door`. Where the ray
    /// leaves, which way, and how much it counts; and whether it came through.
    pub fn ray(&self, asks: &[f32; 13]) -> ([f32; 7], bool) {
        self.run.tally.add(MET, 1);
        call::<7>(&self.run, self.run.ray.as_ref().expect("a lens has one"), &self.row, asks)
    }
    /// The surface of a shape: `sculpt::sculpt`, with `distance` run where the
    /// rest of its stages do, and counted in `spent`.
    pub fn sculpt(
        &self,
        detail: Option<f64>,
        most: crate::sculpt::Most,
    ) -> Result<crate::sculpt::Solid, String> {
        let made = crate::sculpt::by(
            &self.shader,
            &self.row,
            self.run.distance.as_ref().ok_or(crate::sculpt::NONE_HERE)?,
            detail,
            most,
        )?;
        self.run.tally.add(SPENT, made.made.operations);
        Ok(made)
    }
    pub(crate) fn miss(&self) {
        self.run.tally.add(LOST, 1);
    }
    /// Light it gives off by itself: at a place, told as in `door`, towards `out`,
    /// seen in the frame of the normal.
    pub fn glow(&self, place: [f32; PLACE], out: [f32; 3], l: &Wavelengths) -> Spectrum {
        let Some(r) = &self.run.glow else { return Spectrum::ZERO };
        let mut args = [0f32; PLACE + 7];
        args[..PLACE].copy_from_slice(&place);
        args[PLACE..PLACE + 4].copy_from_slice(&l.0.map(|v| v as f32));
        args[PLACE + 4..].copy_from_slice(&out);
        let (v, good) = call::<4>(&self.run, r, &self.row, &args);
        if !good {
            self.run.tally.add(LOST, 1);
        }
        Spectrum(v.map(|v| v as f64))
    }
    /// Whether it bunches light tightly enough to be worth following from the
    /// lamps, as a mirror or satin metal does: true if half of the directions it
    /// draws are more than `BUNCHED` likely a steradian. Our own metals reach
    /// that at the roughness of 0.25 from which they count as sharp. Found by
    /// drawing, once for each material's numbers, and the same for every engine.
    /// Only noise depends on it, never the light.
    pub fn focuses(&self) -> bool {
        *self.run.focuses.get_or_init(|| self.bunches())
    }
    fn bunches(&self) -> bool {
        const DRAWS: u32 = 256;
        if self.run.sample.is_none() {
            return false;
        }
        let on = Custom {
            ready: Ready {
                shader: self.shader.clone(),
                row: self.row.clone(),
                run: self.run.clone(),
            },
            home: Home::WORLD,
        };
        let tight = (0..DRAWS)
            .filter(|&k| {
                let mut r = Rng::stratified(0xF0C, 0, 0, k);
                let ([a, b], [c, d], l) = (r.pair(), r.pair(), Wavelengths::sample(r.f64()));
                // Any place within a few centimetres, seen from above more than from the side.
                let round = |z: f64, t: f64| {
                    let s = (1.0 - z * z).max(0.0).sqrt();
                    Vec3::from([
                        s * (t * std::f64::consts::TAU).cos(),
                        s * (t * std::f64::consts::TAU).sin(),
                        z,
                    ])
                };
                let n = round(1.0 - 2.0 * a, b);
                let (s, t) = n.tangents();
                let o = round(1.0 - 0.3 * c, d);
                let hit = Hit {
                    t: 1.0,
                    p: round(1.0 - 2.0 * c, a) * (0.05 * b),
                    ng: n,
                    ns: n,
                    uv: [a, b],
                    time: 0.0,
                };
                on.sample(&hit, s * o.x + t * o.y + n * o.z, &l, &mut r)
                    .and_then(|s| s.pdf)
                    .is_some_and(|p| p > BUNCHED)
            })
            .count();
        tight * 2 > DRAWS as usize
    }
    /// One that only glows does not.
    pub fn scatters(&self) -> bool {
        self.run.eval.is_some()
    }
    pub fn glows(&self) -> bool {
        self.run.glow.is_some()
    }
    pub fn lost(&self) -> u64 {
        self.run.tally.total(LOST)
    }
    pub fn met(&self) -> u64 {
        self.run.tally.total(MET)
    }
    /// Operations so far, turns by what was used and not by what was allowed.
    pub fn spent(&self) -> u64 {
        self.run.tally.total(SPENT)
    }
}
impl std::fmt::Debug for Ready {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "shader {:016x}", self.shader.hash)
    }
}

/// See `Ready::focuses`. What the middle one of a metal's directions has at a roughness of 0.25.
const BUNCHED: f64 = 0.33;

/// What a stage is told of a place, as in `door`, all in the shape's own space.
pub fn told(p: Vec3, n: Vec3, wide: f64, time: f64) -> [f32; PLACE] {
    let (p, n) = (f3(p), f3(n));
    [p[0], p[1], p[2], n[0], n[1], n[2], 0.0, 0.0, wide as f32, time as f32]
}

/// Where a shape is: what turns places into its own space, and how wide a pixel
/// is there.
#[derive(Clone, Copy, Debug)]
pub struct Home {
    /** its axes in the world, each over the scale */
    pub axes: [Vec3; 3],
    pub origin: Vec3,
    pub scale: f64,
    pub eye: Vec3,
    /** width of a pixel at one metre */
    pub pixel: f64,
}
impl Home {
    pub const WORLD: Home = Home {
        axes: [
            Vec3 { x: 1.0, y: 0.0, z: 0.0 },
            Vec3 { x: 0.0, y: 1.0, z: 0.0 },
            Vec3 { x: 0.0, y: 0.0, z: 1.0 },
        ],
        origin: Vec3 { x: 0.0, y: 0.0, z: 0.0 },
        scale: 1.0,
        eye: Vec3 { x: 0.0, y: 0.0, z: 0.0 },
        pixel: 0.0,
    };
}

pub struct Custom {
    pub ready: Ready,
    pub home: Home,
}

thread_local! { static SCRATCH: RefCell<[Scratch; 16]> = RefCell::default(); }
/// Runs a stage. A runner finds what it worked on last, and does no more than
/// has to be done again: at one place a material is asked several times in a
/// row, for the light from each lamp and for the way on.
fn call<const N: usize>(all: &Runs, r: &Runner, row: &[u32], args: &[f32]) -> ([f32; N], bool) {
    let mut a = [0u32; 32];
    for (a, v) in a[1..].iter_mut().zip(args) {
        *a = v.to_bits();
    }
    let mut out = [0u32; 16];
    let ran = SCRATCH.with_borrow_mut(|s| {
        r.run(row, &a[..args.len() + 1], &mut s[r.id as usize % 16], &mut out[..N + 2])
    });
    if ran {
        all.tally.add(SPENT, r.rates.0 + r.rates.1 * r.turns.saturating_sub(out[N]) as u64);
    }
    (std::array::from_fn(|k| f32::from_bits(out[k])), out[N + 1] != 0)
}
fn f3(v: Vec3) -> [f32; 3] {
    v.to_array().map(|c| c as f32)
}

/// The stages that rays ask for, for eight places at a time; `None` for those it
/// has not, those that run elsewhere, and those longer than there is room for.
struct Eights([Option<Eight>; ASKED.len()]);
const ASKED: [Stage; 8] = [
    Stage::Surface,
    Stage::Eval,
    Stage::Sample,
    Stage::Glow,
    Stage::Color,
    Stage::Number,
    Stage::Sky,
    Stage::Ray,
];
/// A stage for eight places: at once if that can be, else by fours where it runs
/// elsewhere, or one after the other.
/// The bits are the same wherever they run.
struct Side<'a> {
    one: &'a Runner,
    eight: Option<&'a Eight>,
}
thread_local! { static DESKS: RefCell<[Desk; 8]> = RefCell::default(); }

/// Three numbers for each of eight places.
pub type Way = [Row; 3];
/// What eight places have of their own, as `Custom::places` found it: `good`
/// is false in the lanes of those whose light is lost.
pub struct Places {
    kept: [Row; KEPT as usize],
    pub good: u32,
    /** the way each faces, tilt and all */
    pub ns: [Vec3; LANES],
}
fn nm(l: &[Wavelengths; LANES]) -> [Row; 4] {
    turned(&l.each_ref().map(|l| l.0.map(|v| v as f32)))
}
fn spectra((v, _): &([Row; 4], u32), on: u32) -> [Spectrum; LANES] {
    std::array::from_fn(|k| {
        if on >> k & 1 == 1 {
            Spectrum(std::array::from_fn(|j| f32::from_bits(v[j].0[k]) as f64))
        } else {
            Spectrum::ZERO
        }
    })
}
fn turned<const N: usize>(of: &[[f32; N]; LANES]) -> [Row; N] {
    std::array::from_fn(|a| Row(std::array::from_fn(|k| of[k][a].to_bits())))
}

impl Ready {
    /// The same for two that share their stages and their numbers.
    pub fn key(&self) -> *const () {
        Arc::as_ptr(&self.run).cast()
    }
    fn runner(&self, s: Stage) -> Option<&Runner> {
        let r = &self.run;
        match s {
            Stage::Surface => &r.surface,
            Stage::Eval => &r.eval,
            Stage::Sample => &r.sample,
            Stage::Glow => &r.glow,
            Stage::Color => &r.color,
            Stage::Number => &r.number,
            Stage::Sky => &r.sky,
            Stage::Ray => &r.ray,
            _ => &None,
        }
        .as_ref()
    }
    fn stage(&self, s: Stage) -> Option<Side<'_>> {
        let one = self.runner(s)?;
        let eights = self.run.eights.get_or_init(|| {
            Eights(ASKED.map(|s| {
                if self.runner(s)?.is_far() {
                    return None;
                }
                Eight::of(self.shader.stage(s)?, s, self.shader.turns, &self.row)
            }))
        });
        Some(Side {
            one,
            eight: ASKED.iter().position(|a| *a == s).and_then(|k| eights.0[k].as_ref()),
        })
    }
    /// Runs a stage for the lanes in `on`: what it gave, zeros for the rest, and
    /// which of them came through.
    fn side<const N: usize, const M: usize>(
        &self,
        side: &Side,
        args: &[Row; N],
        on: u32,
    ) -> ([Row; M], u32) {
        let lane = |k: usize| on >> k & 1 == 1;
        let (mut out, mut good) = ([Row::default(); 16], 0);
        // What came through is kept, the rest are zeros.
        let sift = |out: &mut [Row; 16]| {
            let good = (0..LANES).fold(0, |m, k| m | u32::from(out[M + 1].0[k] != 0) << k) & on;
            let keep: [u32; LANES] = std::array::from_fn(|k| (good >> k & 1).wrapping_neg());
            for r in &mut out[..M] {
                for k in 0..LANES {
                    r.0[k] &= keep[k];
                }
            }
            good
        };
        let count = |out: &[Row; 16], (each, turn): (u64, u64), turns: u32| {
            self.run.tally.add(
                SPENT,
                (0..LANES)
                    .filter(|k| lane(*k))
                    .map(|k| each + turn * turns.saturating_sub(out[M].0[k]) as u64)
                    .sum(),
            )
        };
        if let Some(e) = side.eight {
            let ran = DESKS.with_borrow_mut(|d| {
                e.run(&self.row, args, &mut d[e.id as usize % 8], &mut out[..M + 2])
            });
            if ran {
                count(&out, e.rates, e.turns);
            }
            good = sift(&mut out);
        } else if side.one.is_far() {
            for half in [0, 4].into_iter().filter(|h| on >> h & 15 != 0) {
                // Lanes that nobody asked for do what one does that was: no more turns than that.
                let some = half + (on >> half & 15).trailing_zeros() as usize;
                let (mut a, mut o) = ([[0; 4]; 32], [[0; 4]; 16]);
                for (a, v) in a[1..].iter_mut().zip(args) {
                    *a = std::array::from_fn(|k| v.0[if lane(half + k) { half + k } else { some }]);
                }
                side.one.run_far(&a[..N + 1], &mut o[..M + 2]);
                for (r, o) in out.iter_mut().zip(o) {
                    r.0[half..half + 4].copy_from_slice(&o);
                }
            }
            count(&out, side.one.rates, side.one.turns);
            good = sift(&mut out);
        } else {
            for k in (0..LANES).filter(|k| lane(*k)) {
                let (v, fine) = call::<M>(
                    &self.run,
                    side.one,
                    &self.row,
                    &args.map(|a| f32::from_bits(a.0[k])),
                );
                if fine {
                    good |= 1 << k;
                    for (r, v) in out.iter_mut().zip(v) {
                        r.0[k] = v.to_bits();
                    }
                }
            }
        }
        if on & !good != 0 {
            self.run.tally.add(LOST, (on & !good).count_ones() as u64);
        }
        (std::array::from_fn(|k| out[k]), good)
    }
}
/// `Material`'s ways, for eight places at a time: what a ray meets may be of
/// different shapes, `of`, that share a shader and its numbers. Only the lanes
/// in `on` count. Each gets the bits it would get alone.
impl Ready {
    pub fn places(&self, of: &[&Home; LANES], hits: &[&Hit; LANES], on: u32) -> Places {
        self.run.tally.add(MET, on.count_ones() as u64);
        let mut there =
            Places { kept: [Row::default(); KEPT as usize], good: on, ns: hits.map(|h| h.ns) };
        let Some(e) = self.stage(Stage::Surface) else { return there };
        let place: [[f32; PLACE]; LANES] = std::array::from_fn(|k| of[k].place(hits[k]));
        let (out, good) = self.side::<PLACE, 11>(&e, &turned(&place), on);
        there.good = good;
        there.kept.copy_from_slice(&out[..KEPT as usize]);
        for k in 0..LANES {
            there.ns[k] =
                of[k].tilted(hits[k], &place[k], [8, 9, 10].map(|a| f32::from_bits(out[a].0[k])));
        }
        there
    }
    /// Light from `i` on its way to `o`, both in the frame of the surface with z above 0, and density.
    pub fn evals(&self, at: &Places, nm: &[Row; 4], o: &Way, i: &Way, on: u32) -> ([Row; 4], Row) {
        let Some(e) = self.stage(Stage::Eval) else { return Default::default() };
        let mut args = [Row::default(); 18];
        for (a, v) in args.iter_mut().zip(at.kept.iter().chain(nm).chain(o).chain(i)) {
            *a = *v;
        }
        let (v, _) = self.side::<18, 5>(&e, &args, on & at.good);
        // What went wrong gives zeros.
        let density = if self.run.sample.is_some() {
            v[4]
        } else {
            Row(i[2].0.map(|z| (f32::from_bits(z) * (1.0 / std::f32::consts::PI)).to_bits()))
        };
        ([v[0], v[1], v[2], v[3]], density)
    }
    /// Ways on, not yet of length 1, from four numbers below 1 for each. `None`
    /// if the shader leaves it to the usual cosine.
    pub fn draws(&self, at: &Places, o: &Way, luck: &[Row; 4], on: u32) -> Option<Way> {
        let e = self.stage(Stage::Sample)?;
        let mut args = [Row::default(); 15];
        for (a, v) in args.iter_mut().zip(at.kept.iter().chain(o).chain(luck)) {
            *a = *v;
        }
        Some(self.side::<15, 3>(&e, &args, on & at.good).0)
    }
    /// What a pattern says of eight places, each told as in `door`, or `None` if it says nothing of the kind.
    pub fn colors(
        &self,
        place: &[[f32; PLACE]; LANES],
        l: &[Wavelengths; LANES],
        on: u32,
    ) -> Option<[Spectrum; LANES]> {
        let e = self.stage(Stage::Color)?;
        let mut args = [Row::default(); PLACE + 4];
        args[..PLACE].copy_from_slice(&turned(place));
        args[PLACE..].copy_from_slice(&nm(l));
        self.run.tally.add(MET, on.count_ones() as u64);
        Some(spectra(&self.side::<{ PLACE + 4 }, 4>(&e, &args, on), on))
    }
    pub fn numbers(&self, place: &[[f32; PLACE]; LANES], on: u32) -> Option<[f64; LANES]> {
        let e = self.stage(Stage::Number)?;
        self.run.tally.add(MET, on.count_ones() as u64);
        let ([v], _) = self.side::<PLACE, 1>(&e, &turned(place), on);
        Some(std::array::from_fn(|k| {
            if on >> k & 1 == 1 {
                f32::from_bits(v.0[k]) as f64
            } else {
                0.0
            }
        }))
    }
    /// A sky in eight directions.
    pub(crate) fn shines(
        &self,
        rays: &[Ray; LANES],
        l: &[Wavelengths; LANES],
        on: u32,
    ) -> Option<[Spectrum; LANES]> {
        let e = self.stage(Stage::Sky)?;
        let mut args = [Row::default(); 8];
        args[..4].copy_from_slice(&turned(&rays.each_ref().map(|r| {
            let [x, y, z] = f3(r.dir);
            [x, y, z, r.time as f32]
        })));
        args[4..].copy_from_slice(&nm(l));
        self.run.tally.add(MET, on.count_ones() as u64);
        Some(spectra(&self.side::<8, 4>(&e, &args, on), on))
    }
    /// `ray` for the lanes in `on`; and those that came through.
    pub(crate) fn rays(
        &self,
        asks: &[[f32; 13]; LANES],
        on: u32,
    ) -> Option<([[f32; 7]; LANES], u32)> {
        let e = self.stage(Stage::Ray)?;
        self.run.tally.add(MET, on.count_ones() as u64);
        let (v, good) = self.side::<13, 7>(&e, &turned(asks), on);
        Some((std::array::from_fn(|k| std::array::from_fn(|a| f32::from_bits(v[a].0[k]))), good))
    }
    /// Light given off towards `outs`, from the outer side.
    pub fn glows_at(
        &self,
        of: &[&Home; LANES],
        hits: &[&Hit; LANES],
        outs: &[Vec3; LANES],
        nm: &[Row; 4],
        on: u32,
    ) -> [Row; 4] {
        let Some(e) = self.stage(Stage::Glow) else { return Default::default() };
        let on = (0..LANES)
            .filter(|&k| on >> k & 1 == 1 && outs[k].dot(hits[k].ng) > 0.0)
            .fold(0, |m, k| m | 1 << k);
        if on == 0 {
            return Default::default();
        }
        let told: [([f32; PLACE], [f32; 3]); LANES] =
            std::array::from_fn(|k| of[k].facing(hits[k], outs[k]));
        let mut args = [Row::default(); PLACE + 7];
        args[..PLACE].copy_from_slice(&turned(&told.map(|t| t.0)));
        args[PLACE..PLACE + 4].copy_from_slice(nm);
        args[PLACE + 4..].copy_from_slice(&turned(&told.map(|t| t.1)));
        let (v, good) = self.side::<{ PLACE + 7 }, 4>(&e, &args, on);
        v.map(|r| Row(std::array::from_fn(|k| if good >> k & 1 == 1 { r.0[k] } else { 0 })))
    }
}
impl Home {
    /// What a stage is told of a place: where it is, which way it faces, its
    /// own coordinates, and how wide the ray is there.
    fn place(&self, hit: &Hit) -> [f32; PLACE] {
        let h = self;
        let (d, wide) = (hit.p - h.origin, (hit.p - h.eye).length() * h.pixel / h.scale);
        let into = |v: Vec3| Vec3::from(h.axes.map(|a| a.dot(v)));
        told(into(d), into(hit.ns) * h.scale, wide, hit.time)
    }
    /// The way a surface faces that a shader tilted, unless that is too far.
    fn tilted(&self, hit: &Hit, place: &[f32; PLACE], tilt: [f32; 3]) -> Vec3 {
        if tilt == place[3..6] {
            return hit.ns;
        }
        let t = self
            .axes
            .iter()
            .zip(tilt)
            .fold(Vec3::default(), |s, (a, t)| s + *a * t as f64)
            .normalized();
        if t.dot(hit.ng) > 0.05 {
            t
        } else {
            hit.ns
        }
    }
    /// What a glowing stage is told. The normal is the true one, as light paths
    /// start at places that know no other.
    fn facing(&self, hit: &Hit, wo: Vec3) -> ([f32; PLACE], [f32; 3]) {
        let (n, (s, t)) = (hit.ng, hit.ng.tangents());
        (self.place(&Hit { ns: n, ..*hit }), f3(Vec3::from([wo.dot(s), wo.dot(t), wo.dot(n)])))
    }
}

/// The surface as it is at one hit: the shader's numbers, and the frame its
/// directions are in, on the side of `wo`.
struct There {
    kept: [f32; KEPT as usize],
    good: bool,
    s: Vec3,
    t: Vec3,
    n: Vec3,
    side: Vec3,
    o: Vec3,
}

impl Custom {
    fn at(&self, hit: &Hit, wo: Vec3) -> Option<There> {
        let g = wo.dot(hit.ng);
        if g == 0.0 {
            return None;
        }
        self.ready.run.tally.add(MET, 1);
        let (mut ns, mut kept, mut good) = (hit.ns, [0.0; KEPT as usize], true);
        if let Some(r) = &self.ready.run.surface {
            let place = self.home.place(hit);
            let (out, fine) = call::<11>(&self.ready.run, r, &self.ready.row, &place);
            good = fine;
            kept.copy_from_slice(&out[..KEPT as usize]);
            ns = self.home.tilted(hit, &place, [out[8], out[9], out[10]]);
        }
        let outside = g > 0.0;
        let facing = wo.dot(ns);
        let n = if facing != 0.0 && (facing > 0.0) == outside { ns } else { hit.ng };
        let n = if outside { n } else { -n };
        let (s, t) = n.tangents();
        Some(There {
            kept,
            good,
            s,
            t,
            n,
            side: if outside { hit.ng } else { -hit.ng },
            o: Vec3::from([wo.dot(s), wo.dot(t), wo.dot(n)]),
        })
    }
    fn eval_at(&self, a: &There, i: Vec3, l: &Wavelengths) -> (Spectrum, f64) {
        if !(i.z > 0.0 && a.o.z > 0.0 && a.good) {
            return (Spectrum::ZERO, 0.0);
        }
        let (o, d, nm) = (f3(a.o), f3(i), l.0.map(|v| v as f32));
        let mut args = [0f32; 18];
        args[..8].copy_from_slice(&a.kept);
        args[8..12].copy_from_slice(&nm);
        args[12..15].copy_from_slice(&o);
        args[15..].copy_from_slice(&d);
        let (v, good) = call::<5>(
            &self.ready.run,
            self.ready.run.eval.as_ref().expect("asked by those who have it"),
            &self.ready.row,
            &args,
        );
        if !good {
            self.ready.run.tally.add(LOST, 1);
        }
        let density =
            if self.ready.run.sample.is_some() { v[4] as f64 } else { i.z / std::f64::consts::PI };
        (Spectrum([v[0], v[1], v[2], v[3]].map(|v| v as f64)), density)
    }
}

/// A shader's sky, looked at along `d`.
pub(crate) fn shine(r: &Ready, d: Vec3, time: f64, l: &Wavelengths) -> Spectrum {
    let ([x, y, z], nm) = (f3(d), l.0.map(|v| v as f32));
    r.run.tally.add(MET, 1);
    let (v, good) = call::<4>(
        &r.run,
        r.run.sky.as_ref().expect("a sky has one"),
        &r.row,
        &[x, y, z, time as f32, nm[0], nm[1], nm[2], nm[3]],
    );
    if !good {
        r.run.tally.add(LOST, 1);
    }
    Spectrum(v.map(|v| v as f64))
}

impl Material for Custom {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    fn emits(&self) -> bool {
        self.ready.glows()
    }
    /// From the outer side only.
    fn emitted(&self, hit: &Hit, wo: Vec3, l: &Wavelengths) -> Spectrum {
        if wo.dot(hit.ng) <= 0.0 || !self.ready.glows() {
            return Spectrum::ZERO;
        }
        let (place, out) = self.home.facing(hit, wo);
        self.ready.glow(place, out, l)
    }
    /// One that only glows has nothing to aim from.
    fn is_delta(&self) -> bool {
        self.ready.run.eval.is_none()
    }
    fn focuses(&self) -> bool {
        self.ready.focuses()
    }
    fn sample(&self, hit: &Hit, wo: Vec3, l: &Wavelengths, rng: &mut Rng) -> Option<Scatter> {
        self.ready.run.eval.as_ref()?;
        let a = self.at(hit, wo)?;
        let ([x, y], [z, w]) = (rng.pair(), rng.pair());
        if !a.good {
            self.ready.run.tally.add(LOST, 1);
            return None;
        }
        let i = match &self.ready.run.sample {
            Some(r) => {
                let o = f3(a.o);
                let mut args = [0f32; 15];
                args[..8].copy_from_slice(&a.kept);
                args[8..11].copy_from_slice(&o);
                // Rounded down, so that it never becomes 1.
                args[11..].copy_from_slice(
                    &[x, y, z, w].map(|u| ((u * 16_777_216.0).floor() / 16_777_216.0) as f32),
                );
                let (d, good) = call::<3>(&self.ready.run, r, &self.ready.row, &args);
                if !good {
                    self.ready.run.tally.add(LOST, 1);
                }
                Vec3::from(d.map(|c| c as f64))
            }
            None => {
                let (r, phi) = (x.sqrt(), y * std::f64::consts::TAU);
                Vec3::from([r * phi.cos(), r * phi.sin(), (1.0 - x).max(0.0).sqrt()])
            }
        };
        if i.z <= 0.0 {
            return None;
        }
        let i = i.normalized();
        let (v, pdf) = self.eval_at(&a, i, l);
        let dir = (a.s * i.x + a.t * i.y + a.n * i.z).normalized();
        if pdf <= 0.0 || dir.dot(a.side) <= 0.0 {
            return None;
        }
        Some(Scatter { dir, weight: v * (1.0 / pdf), pdf: Some(pdf), dispersive: false })
    }
    fn eval(&self, hit: &Hit, wo: Vec3, wi: Vec3, l: &Wavelengths) -> (Spectrum, f64) {
        let Some(a) = self.at(hit, wo).filter(|_| self.ready.run.eval.is_some()) else {
            return (Spectrum::ZERO, 0.0);
        };
        if wi.dot(a.side) <= 0.0 {
            return (Spectrum::ZERO, 0.0);
        }
        self.eval_at(&a, Vec3::from([wi.dot(a.s), wi.dot(a.t), wi.dot(a.n)]), l)
    }
}
