//! Is a shader's light honest? Asked when it is loaded, with the numbers the
//! scene gives it, by trying it from all sides:
//!
//! 1. it gives back no more light than it gets;
//! 2. `density` says how often `sample` picks each direction;
//! 3. `sample` can reach every direction that light goes;
//! 4. light from A to B is light from B to A, as lights are followed both ways;
//! 5. each wavelength stands alone;
//! 6. every number is one, none is below zero, and loops end in time.
//!
//! Each look has its random numbers fixed, so the same file and numbers get the
//! same answer everywhere. A finding has to be five standard errors clear of
//! chance, and big enough to matter.
//!
//! It is sampling, so it can miss things: a spike narrower than about a degree
//! away from the mirror direction, a rare place (it sees `PLACES`), a wavelength
//! between those it asked for, an excess below about 2%. The renderer stays
//! sound then, as every result is made harmless each time; only the picture is
//! too bright or too noisy, and only on that shader's surface.

use crate::door::{Stage, BRIGHTEST, KEPT, PLACE};
use crate::run::{Runner, Scratch};
use crate::{Kind, Shader};
use spectra::{Rng, Vec3, Wavelengths};
use std::f64::consts::PI;

pub const PLACES: usize = 8;
/// Heights that light is seen from: cosines from the normal.
const FROM: [f64; 4] = [0.97, 0.7, 0.35, 0.1];
const ROUNDS: usize = 64;
/// Draws of each kind in one round of one place and height.
const DRAWS: usize = 48;
/// Operations after which no other round starts.
pub const BUDGET: u64 = 120_000_000;
/// How far from chance a finding is, in standard errors.
const SURE: f64 = 5.0;

/// What the check saw.
#[derive(Clone, Debug, Default)]
pub struct Found {
    /** reasons to refuse it, worst first */
    pub faults: Vec<String>,
    /** things to know that harm nobody */
    pub notes: Vec<String>,
    /** the largest share of light it gave back, where it was looked at */
    pub returns: f64,
    /** variance of what one sample brings, over its square; 0 is a perfect sampler */
    pub noise: f64,
    /** the same, if directions were only spread by the cosine */
    pub plain: f64,
    /** of what gives off light: how bright it is, and at most, in cd/m² */
    pub nits: Option<[f64; 2]>,
    /** of a sky: how small a thing can be, in degrees, and still be found without `aim` */
    pub finest: Option<f64>,
    /** of a lens: whether light can be followed from the lamps into it. `returns` is then how many of its rays get through */
    pub runs_back: Option<bool>,
    /** the most turns that one stage's loops took */
    pub turns: u32,
    pub evals: u64,
    pub operations: u64,
}

/// Tries a shader with one material's numbers.
pub fn check(s: &Shader, row: &[u32]) -> Found {
    check_with(s, row, BUDGET)
}
pub fn check_with(s: &Shader, row: &[u32], budget: u64) -> Found {
    match s.kind {
        // Seen to while it is made; see `sculpt`.
        Kind::Shape => Found::default(),
        Kind::Pattern => pattern(s, row),
        Kind::Lens => lens(s, row, budget),
        Kind::Sky => light(s, row, Stage::Sky, budget),
        Kind::Material => {
            let glow = s
                .stage(Stage::Glow)
                .map(|_| light(s, row, Stage::Glow, budget / 2))
                .unwrap_or_default();
            if s.stage(Stage::Eval).is_none() {
                return glow;
            }
            let mut f = material(s, row, budget);
            f.faults.extend(glow.faults);
            f.notes.extend(glow.notes);
            Found {
                nits: glow.nits,
                turns: f.turns.max(glow.turns),
                evals: f.evals + glow.evals,
                operations: f.operations + glow.operations,
                ..f
            }
        }
    }
}

/// Only what is wrong, from memory where the same question was asked before.
pub fn faults(s: &Shader, row: &[u32]) -> Vec<String> {
    type Asked = std::collections::BTreeMap<(u64, u32, Vec<u32>), Vec<String>>;
    static ASKED: std::sync::Mutex<Asked> = std::sync::Mutex::new(Asked::new());
    let key = (s.hash, s.turns, row.to_vec());
    if let Some(f) = ASKED.lock().unwrap().get(&key) {
        return f.clone();
    }
    let f = check(s, row).faults;
    let mut asked = ASKED.lock().unwrap();
    // A few scenes' worth, no more.
    if asked.len() >= 64 {
        asked.clear();
    }
    asked.insert(key, f.clone());
    f
}

struct Raw<'a> {
    run: Runner,
    row: &'a [u32],
}
/// What a stage gave, the turns left and whether it came through.
struct Gave<const N: usize> {
    v: [f64; N],
    turns: u32,
    /** taken */
    took: u32,
    good: bool,
    cost: u64,
}
impl<'a> Raw<'a> {
    fn new(s: &Shader, stage: Stage, row: &'a [u32]) -> Option<Raw<'a>> {
        s.raw(stage).map(|f| Raw { run: Runner::of(&f, stage, s.turns, None, Some(row)), row })
    }
    fn ask<const N: usize>(&self, args: &[f32], scratch: &mut Scratch) -> Gave<N> {
        let mut a = [0u32; 32];
        for (a, v) in a[1..].iter_mut().zip(args) {
            *a = v.to_bits();
        }
        let mut out = [0u32; 16];
        self.run.run(self.row, &a[..args.len() + 1], scratch, &mut out[..N + 2]);
        let turns = out[N];
        Gave {
            v: std::array::from_fn(|k| f32::from_bits(out[k]) as f64),
            turns,
            took: self.run.turns.saturating_sub(turns),
            good: out[N + 1] != 0,
            cost: self.run.rates.0 + self.run.rates.1 * self.run.turns.saturating_sub(turns) as u64,
        }
    }
}
fn f3(v: Vec3) -> [f32; 3] {
    v.to_array().map(|c| c as f32)
}
fn unit(v: [f64; 3]) -> Option<Vec3> {
    let v = Vec3::from(v);
    let l = v.length();
    (l > 1e-10 && l < 1e10).then(|| v * (1.0 / l))
}

/// A place a shader is asked about: small things and large, near and far.
#[derive(Clone, Copy)]
pub(crate) struct Spot {
    pub p: Vec3,
    pub n: Vec3,
    uv: [f64; 2],
    pub wide: f64,
    time: f64,
}
/// Seconds into a scene to try something at: the start, and up to 20 on.
fn moment(k: usize) -> f64 {
    if k % 2 == 0 {
        0.0
    } else {
        (k as f64 * 0.754_878).fract() * 20.0
    }
}
pub(crate) fn spot(k: usize) -> Spot {
    let mut r = Rng::new(0x5ade, 0, k as u64, 0);
    let ball = |r: &mut Rng| {
        let (z, a) = (1.0 - 2.0 * r.f64(), 2.0 * PI * r.f64());
        let s = (1.0 - z * z).max(0.0).sqrt();
        Vec3::from([s * a.cos(), s * a.sin(), z])
    };
    // From a few millimetres to a metre from the middle of the shape.
    let (n, way) = (ball(&mut r), ball(&mut r));
    Spot {
        p: way * 10f64.powf(-2.5 + 2.5 * r.f64()),
        n,
        uv: [r.f64(), r.f64()],
        wide: if k % 2 == 0 { 0.0 } else { 1e-4 },
        time: moment(k),
    }
}
impl Spot {
    fn args(&self) -> [f32; PLACE] {
        let (p, n) = (f3(self.p), f3(self.n));
        [
            p[0],
            p[1],
            p[2],
            n[0],
            n[1],
            n[2],
            self.uv[0] as f32,
            self.uv[1] as f32,
            self.wide as f32,
            self.time as f32,
        ]
    }
    fn say(&self) -> String {
        format!("at place ({:.3}, {:.3}, {:.3})", self.p.x, self.p.y, self.p.z)
    }
}
/// Four wavelengths spread over what eyes see.
fn waves(k: usize) -> [f64; 4] {
    let off = (k as f64 * 0.618_034).fract();
    std::array::from_fn(|i| 390.0 + (i as f64 + off) * 85.0)
}
fn height(z: f64) -> String {
    format!("{:.0}° above the surface", z.clamp(0.0, 1.0).asin().to_degrees())
}

/// Directions with a density we know, to hold the shader's own against: around
/// the mirror direction, sharp and dull, back where the light came from, and
/// everywhere.
struct Known {
    o: Vec3,
}
const SHARP: [f64; 3] = [0.02, 0.08, 0.3];
const BACK: f64 = 60.0;
impl Known {
    fn hidden(a: f64, w: Vec3) -> f64 {
        0.5 * ((1.0 + a * a * (w.x * w.x + w.y * w.y) / (w.z * w.z)).sqrt() - 1.0)
    }
    fn draw(&self, r: &mut Rng) -> Vec3 {
        let (which, x, y, o) = (r.f64(), r.f64(), r.f64(), self.o);
        let around = |z: f64, a: f64| {
            let s = ((1.0 - z) * (1.0 + z)).max(0.0).sqrt();
            Vec3::from([s * a.cos(), s * a.sin(), z])
        };
        let a = 2.0 * PI * y;
        if which < 0.25 {
            let v = around((1.0 - x).sqrt(), a);
            return v;
        }
        if which < 0.4 {
            let (s, t) = o.tangents();
            let v = around(1.0 + (x + (1.0 - x) * (-2.0 * BACK).exp()).max(1e-300).ln() / BACK, a);
            return (s * v.x + t * v.y + o * v.z).normalized();
        }
        let sharp = SHARP[(((which - 0.4) / 0.2) as usize).min(2)];
        let s = Vec3::from([sharp * o.x, sharp * o.y, o.z]).normalized();
        let c = around((1.0 - x) * (1.0 + s.z) - s.z, a) + s;
        let m = Vec3::from([sharp * c.x, sharp * c.y, c.z.max(1e-12)]).normalized();
        (m * (2.0 * o.dot(m)) - o).normalized()
    }
    fn density(&self, i: Vec3) -> f64 {
        if i.z <= 0.0 {
            return 0.0;
        }
        let o = self.o;
        let h = (o + i).normalized();
        let sharp: f64 = SHARP
            .iter()
            .map(|&a| {
                let a2 = a * a;
                let t = (h.x * h.x + h.y * h.y) / a2 + h.z * h.z;
                1.0 / (PI * a2 * t * t) / ((1.0 + Self::hidden(a, o)) * 4.0 * o.z)
            })
            .sum();
        0.25 * i.z / PI
            + 0.15 * BACK / (2.0 * PI * (1.0 - (-2.0 * BACK).exp()))
                * (BACK * (o.dot(i) - 1.0)).exp()
            + 0.2 * sharp
    }
}

/// Kinds of directions in which `sample` and `density` are held against each other.
const CELLS: usize = 1 + 6 + 12;
fn cells(o: Vec3, i: Vec3) -> [usize; 3] {
    let h = (o + i).normalized();
    let t = ((1.0 - h.z * h.z).max(0.0)).sqrt() / h.z.max(1e-9);
    let band = [0.01, 0.03, 0.1, 0.3, 1.0].iter().filter(|e| t >= **e).count();
    let low = [0.25, 0.6].iter().filter(|e| i.z >= **e).count();
    // Quarters: ahead of the ray, behind it, and to its two sides.
    let (a, b) = (-(i.x * o.x + i.y * o.y), i.y * o.x - i.x * o.y);
    let turn = if a.abs() >= b.abs() {
        if a >= 0.0 {
            0
        } else {
            1
        }
    } else if b >= 0.0 {
        2
    } else {
        3
    };
    [0, 1 + band, 7 + low * 4 + turn]
}
fn cell(k: usize) -> String {
    match k {
        0 => "of all directions".into(),
        1..=6 => format!(
            "of directions {}",
            [
                "within 1° of a mirror's",
                "1° to 3° from a mirror's",
                "3° to 11° from a mirror's",
                "11° to 33° from a mirror's",
                "33° to 90° from a mirror's",
                "far from a mirror's"
            ][k - 1]
        ),
        _ => format!(
            "of directions {} and {}",
            ["less than 14° up", "14° to 37° up", "more than 37° up"][(k - 7) / 4],
            ["ahead", "back towards the viewer", "to the left", "to the right"][(k - 7) % 4]
        ),
    }
}

/// A mean and how sure it is.
#[derive(Clone, Copy, Default)]
struct Mean {
    n: f64,
    sum: f64,
    square: f64,
}
impl Mean {
    fn add(&mut self, v: f64) {
        self.n += 1.0;
        self.sum += v;
        self.square += v * v;
    }
    fn and(self, o: Mean) -> Mean {
        Mean { n: self.n + o.n, sum: self.sum + o.sum, square: self.square + o.square }
    }
    fn mean(&self) -> f64 {
        self.sum / self.n.max(1.0)
    }
    /// Variance of the mean. Never quite nothing: something unseen may turn up once.
    fn doubt(&self) -> f64 {
        ((self.square / self.n.max(1.0) - self.mean().powi(2)).max(0.0)
            + 1.0 / self.n.max(1.0).powi(2))
            / self.n.max(1.0)
    }
}

/// An example of something wrong, and how bad it is.
#[derive(Clone, Default)]
struct Worst(f64, String);
impl Worst {
    fn see(&mut self, bad: f64, say: impl FnOnce() -> String) {
        if bad > self.0 {
            *self = Worst(bad, say());
        }
    }
    fn and(self, o: Worst) -> Worst {
        if o.0 > self.0 {
            o
        } else {
            self
        }
    }
}

/// What was seen from one height at one place.
#[derive(Clone, Default)]
struct Seen {
    /** what each side brings to the light it gives back, for four wavelengths */
    mine: [Mean; 4],
    known: [Mean; 4],
    picked: Vec<Mean>,
    said: Vec<Mean>,
    /** light out of reach of `sample`, and all of it */
    missed: f64,
    light: f64,
    /** in places where both ways disagree */
    uneven: f64,
    one: Mean,
    plain: Mean,
    evals: u64,
    cost: u64,
    lost: u64,
    dry: u64,
    took: u32,
    odd: Worst,
    below: Worst,
    way: Worst,
    mixed: Worst,
    hole: Worst,
}
impl Seen {
    fn new() -> Seen {
        Seen {
            picked: vec![Mean::default(); CELLS],
            said: vec![Mean::default(); CELLS],
            ..Seen::default()
        }
    }
    fn and(self, o: Seen) -> Seen {
        let four = |a: [Mean; 4], b: [Mean; 4]| std::array::from_fn(|k| a[k].and(b[k]));
        let all =
            |a: Vec<Mean>, b: Vec<Mean>| a.into_iter().zip(b).map(|(a, b)| a.and(b)).collect();
        Seen {
            mine: four(self.mine, o.mine),
            known: four(self.known, o.known),
            picked: all(self.picked, o.picked),
            said: all(self.said, o.said),
            missed: self.missed + o.missed,
            light: self.light + o.light,
            uneven: self.uneven + o.uneven,
            one: self.one.and(o.one),
            plain: self.plain.and(o.plain),
            evals: self.evals + o.evals,
            cost: self.cost + o.cost,
            lost: self.lost + o.lost,
            dry: self.dry + o.dry,
            took: self.took.max(o.took),
            odd: self.odd.and(o.odd),
            below: self.below.and(o.below),
            way: self.way.and(o.way),
            mixed: self.mixed.and(o.mixed),
            hole: self.hole.and(o.hole),
        }
    }
    /// Light given back, at each wavelength, and the variance of that.
    fn returns(&self) -> [(f64, f64); 4] {
        std::array::from_fn(|k| {
            (
                self.mine[k].mean() + self.known[k].mean(),
                self.mine[k].doubt() + self.known[k].doubt(),
            )
        })
    }
}

struct Stages<'a> {
    surface: Option<Raw<'a>>,
    eval: Raw<'a>,
    sample: Option<Raw<'a>>,
}

/// Stops early once it has cost `most`, or has lost light: more would say nothing new.
fn look(s: &Stages, place: usize, from: usize, round: usize, most: u64) -> Seen {
    let (mut seen, mut scratch) = (Seen::new(), Scratch::default());
    let at = spot(place);
    let nm = waves(place * FROM.len() + from + round * 7);
    let mut r = Rng::new(0x10e5, round as u32, (place * FROM.len() + from) as u64, 0);
    let kept: [f32; KEPT as usize] = match &s.surface {
        None => [0.0; KEPT as usize],
        Some(f) => {
            let g = f.ask::<11>(&at.args(), &mut scratch);
            (seen.cost, seen.took) = (seen.cost + g.cost, seen.took.max(g.took));
            if !g.good {
                seen.lost += 1;
                seen.dry += (g.turns == 0) as u64;
            }
            if let Some(k) = g.v.iter().position(|v| !v.is_finite()) {
                seen.odd.see(3.0, || {
                    format!(
                        "`surface` gives {} for {} {}",
                        g.v[k],
                        if k < 8 { format!("keep({k})") } else { "tilt".into() },
                        at.say()
                    )
                });
            }
            std::array::from_fn(|k| if g.v[k].is_finite() { g.v[k] as f32 } else { 0.0 })
        }
    };
    let (z, a) = (FROM[from], 2.0 * PI * r.f64());
    let side = (1.0 - z * z).sqrt();
    let o = Vec3::from([side * a.cos(), side * a.sin(), z]);
    let known = Known { o };
    let eval = |seen: &mut Seen,
                scratch: &mut Scratch,
                nm: [f64; 4],
                o: Vec3,
                i: Vec3|
     -> ([f64; 4], f64) {
        let (a, b) = (f3(o), f3(i));
        let mut args = [0f32; 18];
        args[..8].copy_from_slice(&kept);
        for k in 0..4 {
            args[8 + k] = nm[k] as f32;
        }
        args[12..15].copy_from_slice(&a);
        args[15..].copy_from_slice(&b);
        let g = s.eval.ask::<5>(&args, scratch);
        seen.evals += 1;
        (seen.cost, seen.took) = (seen.cost + g.cost, seen.took.max(g.took));
        if !g.good {
            seen.lost += 1;
            seen.dry += (g.turns == 0) as u64;
            return ([0.0; 4], 0.0);
        }
        let place = || format!("with `out` {} and `in` {}, {}", height(o.z), height(i.z), at.say());
        for (k, v) in g.v.iter().enumerate() {
            let what = if k < 4 { format!("value({k})") } else { "density".into() };
            if !v.is_finite() {
                seen.odd.see(2.0, || format!("`eval` gives {v} for {what} {}", place()));
            } else if *v < -1e-6 {
                seen.below.see(-v, || format!("`eval` gives {v:.3} for {what} {}; light and densities are never below zero", place()));
            }
        }
        let clean = |v: f64| if v.is_finite() && v > 0.0 { v } else { 0.0 };
        (std::array::from_fn(|k| clean(g.v[k])), clean(g.v[4]))
    };
    for n in 0..DRAWS {
        // One direction of the shader's own, then one of ours.
        for own in [true, false] {
            if seen.cost > most || seen.dry > 0 {
                return seen;
            }
            let i = if !own {
                Some(known.draw(&mut r))
            } else {
                let u: [f64; 4] =
                    std::array::from_fn(|_| (r.f64() * 16_777_216.0).floor() / 16_777_216.0);
                match &s.sample {
                    None => {
                        let (l, a) = (u[0].sqrt(), 2.0 * PI * u[1]);
                        Some(Vec3::from([l * a.cos(), l * a.sin(), (1.0 - u[0]).sqrt()]))
                    }
                    Some(f) => {
                        let mut args = [0f32; 15];
                        args[..8].copy_from_slice(&kept);
                        args[8..11].copy_from_slice(&f3(o));
                        for k in 0..4 {
                            args[11 + k] = u[k] as f32;
                        }
                        let g = f.ask::<3>(&args, &mut scratch);
                        (seen.cost, seen.took) = (seen.cost + g.cost, seen.took.max(g.took));
                        if !g.good {
                            seen.lost += 1;
                            seen.dry += (g.turns == 0) as u64;
                        }
                        if g.v.iter().any(|v| !v.is_finite()) {
                            seen.odd.see(1.0, || format!("`sample` gives ({}, {}, {}) with `out` {} and random numbers {:.4}, {:.4}, {:.4}, {:.4}", g.v[0], g.v[1], g.v[2], height(o.z), u[0], u[1], u[2], u[3]));
                        }
                        unit(g.v).filter(|_| g.good)
                    }
                }
            };
            let i = i.filter(|i| i.z > 0.0);
            let (mut v, mut p, mut q) = ([0.0; 4], 0.0, 1.0);
            if let Some(i) = i {
                (v, p) = eval(&mut seen, &mut scratch, nm, o, i);
                if s.sample.is_none() {
                    p = i.z / PI;
                }
                q = known.density(i);
            }
            // Drawn from both, each direction counts for its share of both.
            let light: [f64; 4] = v.map(|v| if p + q > 0.0 { v / (p + q) } else { 0.0 });
            for (m, v) in (if own { &mut seen.mine } else { &mut seen.known }).iter_mut().zip(light)
            {
                m.add(v);
            }
            let of = i.map(|i| cells(o, i));
            let share = if p + q > 0.0 { (if own { q } else { p }) / (p + q) } else { 0.0 };
            for (c, m) in if own { &mut seen.picked } else { &mut seen.said }.iter_mut().enumerate()
            {
                m.add(if of.is_some_and(|of| of.contains(&c)) { share } else { 0.0 });
            }
            let bright: f64 = light.iter().sum::<f64>() / 4.0;
            if own {
                seen.one.add(if p > 0.0 { v.iter().sum::<f64>() / 4.0 / p } else { 0.0 });
            }
            let Some(i) = i else {
                seen.plain.add(0.0);
                continue;
            };
            if !own && p <= 0.0 && bright > 0.0 {
                seen.missed += bright;
                seen.hole.see(bright, || {
                    format!(
                        "for one, with `out` {} and `in` {}, {}",
                        height(o.z),
                        height(i.z),
                        at.say()
                    )
                });
            }
            seen.light += bright;
            seen.plain.add(v.iter().sum::<f64>() / 4.0 * bright.min(1e12) / (i.z / PI).max(1e-9));
            if i.z > 0.05 && o.z > 0.05 && bright > 0.0 {
                let (w, _) = eval(&mut seen, &mut scratch, nm, i, o);
                let (a, b) = (v.map(|v| v / i.z), w.map(|v| v / o.z));
                let off = (0..4)
                    .map(|k| (a[k] - b[k]).abs() / (a[k] + b[k]).max(1e-12))
                    .fold(0.0, f64::max);
                if off > 0.01 {
                    seen.uneven += bright;
                    let k = (0..4)
                        .max_by(|&x, &y| (a[x] - b[x]).abs().total_cmp(&(a[y] - b[y]).abs()))
                        .unwrap_or(0);
                    seen.way.see(off * bright, || format!("{:.3} from {} to {}, {:.3} the other way (each over the cosine of `in`)", a[k], height(i.z), height(o.z), b[k]));
                }
            }
            if n % 8 == 0 {
                // The first wavelength, now second and in other company.
                let (w, d) =
                    eval(&mut seen, &mut scratch, [nm[2] + 11.0, nm[0], 420.0, nm[1] - 7.0], o, i);
                if (w[1] - v[0]).abs() > 1e-5 * v[0].max(1e-3) {
                    seen.mixed.see(1.0, || format!("value at {:.0} nm changes from {:.4} to {:.4} when the other three wavelengths change; work out each from its own `nm(k)`, `curve(i, k)` and nothing of the others", nm[0], v[0], w[1]));
                }
                if s.sample.is_some() && (d - p).abs() > 1e-5 * p {
                    seen.mixed.see(2.0, || format!("`density` changes from {p:.4} to {d:.4} with the wavelengths, but `sample` is never told them"));
                }
            }
        }
    }
    seen
}

fn material(s: &Shader, row: &[u32], budget: u64) -> Found {
    let run = |k| Raw::new(s, k, row);
    let stages = Stages {
        surface: run(Stage::Surface),
        eval: run(Stage::Eval).expect("a material has an eval"),
        sample: run(Stage::Sample),
    };
    let looks = PLACES * FROM.len();
    let mut seen: Vec<Seen> = vec![Seen::new(); looks];
    let mut rounds = 0;
    while rounds < ROUNDS && seen.iter().map(|s| s.cost).sum::<u64>() < budget {
        let more = spectra::host::map(looks, |k| {
            look(&stages, k / FROM.len(), k % FROM.len(), rounds, budget / looks as u64)
        });
        seen = seen.into_iter().zip(more).map(|(a, b)| a.and(b)).collect();
        rounds += 1;
    }
    let total = seen.iter().cloned().fold(Seen::new(), Seen::and);
    let mut f =
        Found { turns: total.took, evals: total.evals, operations: total.cost, ..Found::default() };
    if total.lost > 0 {
        f.faults.push(if total.dry > 0 { format!("its loops ran out of turns in {} of {} tries; all loops of a stage share {}. Allow more turns, or do less", total.dry, total.evals, s.turns) } else { format!("light is lost in {} of {} tries: it reads outside its data, divides whole numbers by zero, turns something too large into a whole number, or reaches `unreachable`, which is also where a panic ends", total.lost, total.evals) });
    }
    for w in [&total.odd, &total.below] {
        if w.0 > 0.0 {
            f.faults.push(w.1.clone());
        }
    }
    // Too few looks say nothing.
    if f.faults.is_empty() && (total.evals as usize) < looks * DRAWS {
        f.faults.push(format!("it costs up to {} operations for each ray, too many to try out whether its light is honest; shorten its loops", s.price()));
    }
    // What follows from those would only confuse.
    if !f.faults.is_empty() {
        return f;
    }

    // Light, from each height at each place, then over all places.
    let mut most: Option<(f64, String)> = None;
    let mut see = |s: &Seen, from: usize, place: Option<usize>| {
        for (v, doubt) in s.returns() {
            if v > f.returns && v - 2.0 * doubt.sqrt() > f.returns * 0.9 {
                f.returns = v;
            }
            let sure = v - SURE * doubt.sqrt();
            if sure > 1.003 && most.as_ref().is_none_or(|m| v > m.0) {
                most = Some((v, format!("gives back {v:.2} times the light it gets (at least {:.2}), seen from {}{}. No surface can: scale `value` down, and see that it holds the cosine of `in` once", v - 2.0 * doubt.sqrt(), height(FROM[from]), place.map_or(String::new(), |p| format!(", {}", spot(p).say())))));
            }
        }
    };
    for (k, s) in seen.iter().enumerate() {
        see(s, k % FROM.len(), Some(k / FROM.len()));
    }
    let heights: Vec<Seen> = (0..FROM.len())
        .map(|h| (0..PLACES).map(|p| seen[p * FROM.len() + h].clone()).fold(Seen::new(), Seen::and))
        .collect();
    for (h, s) in heights.iter().enumerate() {
        see(s, h, None);
    }
    if let Some((_, m)) = most {
        f.faults.push(m);
    }

    // What `sample` picks against what `density` says.
    if stages.sample.is_some() {
        let mut worst: Option<(f64, String)> = None;
        for (h, s) in heights.iter().enumerate() {
            for c in 0..CELLS {
                let (a, b) = (s.picked[c], s.said[c]);
                let (off, doubt) = ((a.mean() - b.mean()).abs(), (a.doubt() + b.doubt()).sqrt());
                if off > SURE * doubt
                    && off > 0.01 * a.mean().max(b.mean()).max(0.05)
                    && worst.as_ref().is_none_or(|w| off / doubt > w.0)
                {
                    let ratio = b.mean() / a.mean().max(1e-9);
                    let say = if a.mean() < 1e-6 {
                        "`density` says that some are picked, and none is".into()
                    } else if b.mean() < 1e-6 {
                        "`sample` picks some, and `density` says that it never does".into()
                    } else {
                        format!("`density` is about {ratio:.2} times what it should be")
                    };
                    worst = Some((off / doubt, format!("`sample` and `density` disagree: {}, {say}, with `out` {}. A picture made this way is too bright or too dark there", cell(c), height(FROM[h]))));
                }
            }
        }
        if let Some((_, m)) = worst {
            f.faults.push(m);
        }
        let share = total.missed / total.light.max(1e-300);
        if share > 0.002 {
            f.faults.push(format!("{:.1}% of its light goes where `density` is 0, so `sample` never finds it and it is missing from the picture; {}", share * 100.0, total.hole.1));
        }
    }
    let share = total.uneven / total.light.max(1e-300);
    if share > 0.01 {
        f.faults.push(format!("light one way is not light the other way, for {:.0}% of what it gives back: {}. Lights are followed from both ends, so the two must agree; swap `in` and `out` in your formula, all but the last cosine, and make it come out the same", share * 100.0, total.way.1));
    }
    if total.mixed.0 > 0.0 {
        f.faults.push(total.mixed.1.clone());
    }

    let spread = |m: &Mean| {
        if m.mean() > 0.0 {
            ((m.square / m.n) / m.mean().powi(2) - 1.0).max(0.0)
        } else {
            0.0
        }
    };
    f.noise = heights.iter().map(|s| spread(&s.one)).fold(0.0, f64::max);
    f.plain = heights
        .iter()
        .map(|s| {
            let light: f64 = s.returns().iter().map(|r| r.0).sum::<f64>() / 4.0;
            if light > 0.0 {
                (2.0 * s.plain.mean() / light.powi(2) - 1.0).max(0.0)
            } else {
                0.0
            }
        })
        .fold(0.0, f64::max);
    if total.light == 0.0 && f.faults.is_empty() {
        f.notes.push("it is black from every side".into());
    }
    if f.noise > 8.0 {
        f.notes.push(if stages.sample.is_none() { format!("it has no `sample`, so directions are spread by the cosine, and few of them matter: one sample is off by {:.1} times what it brings. A `sample` that picks where the light goes makes the picture clean much sooner", f.noise.sqrt()) } else { format!("`sample` picks badly from some heights: one sample is off by {:.1} times what it brings, where a good one stays below 1", f.noise.sqrt()) });
    }
    f
}

/// What gives off light may give any amount, as long as it is a number, not
/// below zero, and the same whatever other wavelengths are asked about.
fn light(s: &Shader, row: &[u32], stage: Stage, budget: u64) -> Found {
    const LOOKS: usize = 1 << 14;
    let (raw, name) = (Raw::new(s, stage, row).expect("asked for one that is there"), stage.name());
    #[derive(Clone, Default)]
    struct Saw {
        evals: u64,
        cost: u64,
        lost: u64,
        dry: u64,
        took: u32,
        nits: f64,
        most: f64,
        mean: f64,
        odd: Worst,
        below: Worst,
        over: Worst,
        mixed: Worst,
    }
    let sky = (stage == Stage::Sky).then(|| {
        crate::material::Ready::new(std::sync::Arc::new(s.clone()), row.to_vec()).expect("a sky")
    });
    let places: Vec<Vec3> =
        sky.iter().flat_map(|r| crate::sky::places(r, 0.0)).map(|p| p.0).collect();
    let one = |k: usize| {
        let (mut saw, mut scratch, mut r) =
            (Saw::default(), Scratch::default(), Rng::stratified(0x11E5, 0, 0, k as u32));
        let [a, b] = r.pair();
        let ball = |a: f64, b: f64| {
            let (z, t) = (1.0 - 2.0 * a, 2.0 * PI * b);
            let q = (1.0 - z * z).max(0.0).sqrt();
            Vec3::from([q * t.cos(), q * t.sin(), z])
        };
        let l = Wavelengths::sample((k as f64 * 0.618_034).fract());
        let (mut args, first, say, d): (Vec<f32>, usize, String, Vec3) = if stage == Stage::Sky {
            // Everywhere, and now and then at the bright places.
            let d = match places.get(k / 16 % 8) {
                Some(&p) if k % 16 == 0 => p,
                _ => ball(a, b),
            };
            (
                [&f3(d)[..], &[moment(k) as f32]].concat(),
                4,
                format!("towards ({:.3}, {:.3}, {:.3})", d.x, d.y, d.z),
                d,
            )
        } else {
            let (at, o) = (spot(k % 1024), ball(a, b));
            (at.args().to_vec(), PLACE, at.say(), Vec3::from([o.x, o.y, o.z.abs().max(1e-3)]))
        };
        args.extend(l.0.map(|v| v as f32));
        if stage == Stage::Glow {
            args.extend(f3(d));
        }
        let mut ask = |args: &[f32], saw: &mut Saw| {
            let g = raw.ask::<4>(args, &mut scratch);
            (saw.evals, saw.cost, saw.took) =
                (saw.evals + 1, saw.cost + g.cost, saw.took.max(g.took));
            if !g.good {
                saw.lost += 1;
                saw.dry += (g.turns == 0) as u64;
            }
            g
        };
        let g = ask(&args, &mut saw);
        if !g.good {
            return saw;
        }
        for (j, v) in g.v.iter().enumerate() {
            if !v.is_finite() {
                saw.odd.see(1.0, || format!("`{name}` gives {v} for shine({j}) {say}"));
            } else if *v < -1e-9 {
                saw.below.see(-v, || {
                    format!(
                        "`{name}` gives {v:.3e} for shine({j}) {say}; light is never below zero"
                    )
                });
            } else if *v > BRIGHTEST as f64 {
                saw.over.see(*v, || format!("`{name}` gives {v:.3e} W/(m² sr nm) for shine({j}) {say}; the most is {BRIGHTEST:e}, and the Sun has 2e4. A `light` parameter comes in the right units"));
            }
        }
        let v = g.v.map(|v| if v.is_finite() && v > 0.0 { v } else { 0.0 });
        let s = spectra::Spectrum(v);
        saw.nits = l.to_xyz(s)[1].max(0.0) / crate::params::NIT;
        saw.most = saw.nits;
        saw.mean = s.mean();
        if k % 8 == 0 {
            args[first..first + 4].copy_from_slice(
                &[(l.0[2] - 3.0).max(360.0), l.0[0], 420.0, (l.0[1] + 3.0).min(829.0)]
                    .map(|v| v as f32),
            );
            let w = ask(&args, &mut saw);
            if w.good && (w.v[1] - v[0]).abs() > 1e-5 * v[0] {
                saw.mixed.see(1.0, || format!("shine at {:.0} nm changes from {:.4e} to {:.4e} when the other three wavelengths change; work out each from its own `nm(k)`, `curve(i, k)` and nothing of the others", l.0[0], v[0], w.v[1]));
            }
        }
        saw
    };
    // In runs that grow, so that a slow one can stop early.
    const RUN: usize = 1024;
    let mut all: Vec<Saw> = vec![];
    while all.len() < LOOKS && all.iter().map(|s| s.cost).sum::<u64>() < budget {
        let from = all.len();
        all.extend(spectra::host::map(from.clamp(16, LOOKS - from), |k| one(from + k)));
        if all.iter().any(|s| s.lost > 0) {
            break;
        }
    }
    let mut f = Found {
        evals: all.iter().map(|s| s.evals).sum(),
        operations: all.iter().map(|s| s.cost).sum(),
        turns: all.iter().map(|s| s.took).max().unwrap_or(0),
        ..Found::default()
    };
    let n = all.len() as f64;
    let (lost, dry) =
        (all.iter().map(|s| s.lost).sum::<u64>(), all.iter().map(|s| s.dry).sum::<u64>());
    if lost > 0 {
        f.faults.push(if dry > 0 { format!("the loops of `{name}` ran out of turns in {dry} of {} tries; all loops of a stage share {}. Allow more turns, or do less", f.evals, s.turns) } else { format!("no light comes out of `{name}` in {lost} of {} tries: it reads outside its constants, divides by zero or stops itself", f.evals) });
    }
    for pick in [
        |s: &Saw| s.odd.clone(),
        |s: &Saw| s.below.clone(),
        |s: &Saw| s.over.clone(),
        |s: &Saw| s.mixed.clone(),
    ] {
        let w = all.iter().map(pick).fold(Worst::default(), Worst::and);
        if w.0 > 0.0 {
            f.faults.push(w.1);
        }
    }
    if let Some(aim) = Raw::new(s, Stage::Aim, row) {
        for k in 0..crate::door::PLACES {
            let g = aim.ask::<4>(&[k as f32, 0.0], &mut Scratch::default());
            f.operations += g.cost;
            if !g.good {
                f.faults.push(format!(
                    "`aim` comes to nothing for which() = {k}: it {}",
                    if g.turns == 0 {
                        "ran out of turns"
                    } else {
                        "reads outside its constants, divides by zero or stops itself"
                    }
                ));
                break;
            }
            if g.v.iter().any(|v| !v.is_finite()) {
                f.faults.push(format!("`aim` gives {:?} for which() = {k}", g.v));
                break;
            }
            if g.v[..3] == [0.0; 3] {
                break;
            }
            if !(g.v[3] > 0.0) {
                f.faults.push(format!("`aim` points out a place for which() = {k} with a radius of {}; say how far it reaches, in radians", g.v[3]));
                break;
            }
        }
    }
    if f.faults.is_empty() && all.len() < LOOKS / 64 {
        f.faults.push(format!("`{name}` costs up to {} operations for each ray, too many to try out; shorten its loops", s.price()));
    }
    if !f.faults.is_empty() {
        return f;
    }
    // One look sees four wavelengths, so a single one says little of brightness.
    let few = |k: usize| all.iter().skip(k).step_by(16).map(|s| s.nits).fold(0.0, f64::max);
    f.nits = Some([
        all.iter().map(|s| s.nits).sum::<f64>() / n,
        few(0).max(all.iter().map(|s| s.most).fold(0.0, f64::max)),
    ]);
    if f.nits.is_some_and(|n| n[1] == 0.0) {
        f.notes.push(format!("`{name}` is dark wherever it was looked at"));
    }
    if let Some(r) = &sky {
        let map = &crate::sky::Map::new(r, 0.0);
        // What one aimed ray brings, over what it should: from even looks, so
        // that a bright place the map passed over counts in full, and from
        // looks at each of those it knows.
        let each = f.operations / f.evals.max(1) + 1;
        let looks = ((budget / each) as usize).clamp(RUN, LOOKS);
        let whole = 4.0 * PI;
        let see = |d: Vec3, u: f64| {
            let l = Wavelengths::sample(u);
            let v = crate::material::shine(r, d, 0.0, &l);
            (l.to_xyz(v)[1].max(0.0) / crate::params::NIT, v.mean() / map.mean.max(1e-300))
        };
        // Brightness, then the square of light over the density of aimed rays and of even ones.
        let sum = |n: usize,
                   seed: u32,
                   area: f64,
                   take: &(dyn Fn(Vec3) -> bool + Sync),
                   draw: &(dyn Fn(f64, f64) -> Vec3 + Sync)| {
            spectra::host::map(n, |k| {
                let mut g = Rng::stratified(0x11E6, seed, 0, k as u32);
                let ([a, b], u) = (g.pair(), g.f64());
                let d = draw(a, b);
                if !take(d) {
                    return [0.0; 3];
                }
                let (nits, v) = see(d, u);
                // A surface sends off rays of its own as well; say evenly.
                [nits, v * v / (whole * map.density(d) + 1.0), v * v]
            })
            .into_iter()
            .fold([0.0; 3], |s: [f64; 3], v| {
                std::array::from_fn(|k| s[k] + v[k] * area / whole / n as f64)
            })
        };
        let first = |d: Vec3| map.places.iter().position(|p| p.holds(d));
        // Just around each, in case it is larger than it says.
        const RING: f64 = 4.0;
        let ring = |d: Vec3| {
            if first(d).is_some() {
                None
            } else {
                map.places.iter().position(|p| (d - p.dir).dot(d - p.dir) < 2.0 * p.height * RING)
            }
        };
        let mut all =
            sum(looks, 0, whole, &|d| first(d).is_none() && ring(d).is_none(), &|a, b| {
                crate::sky::cone(Vec3::from([0.0, 0.0, 1.0]), 2.0, a, b)
            });
        let around = all[0];
        f.finest = Some((whole / (map.side.max(32) as f64).powi(2)).sqrt().to_degrees());
        for (k, p) in map.places.iter().enumerate() {
            let more =
                sum(256, 1 + k as u32, 2.0 * PI * p.height, &|d| first(d) == Some(k), &|a, b| {
                    crate::sky::cone(p.dir, p.height, a, b)
                });
            let wide = (p.height * RING).min(2.0);
            let edge =
                sum(1024, 101 + k as u32, 2.0 * PI * wide, &|d| ring(d) == Some(k), &|a, b| {
                    crate::sky::cone(p.dir, wide, a, b)
                });
            if edge[1] > 1.0 {
                f.notes.push(format!("bright place {k} is larger than the `radius` it gives: light from just outside it makes noise"));
            }
            for i in 0..3 {
                all[i] += more[i] + edge[i];
            }
        }
        f.nits = f.nits.map(|n| [all[0], n[1]]);
        if !map.places.is_empty() {
            f.notes.push(format!("{:.0}% of its light comes from the {} it points out; the rest of it has {:.3e} cd/m² on average", 100.0 * (1.0 - around / all[0].max(1e-300)), if map.places.len() == 1 { "place".into() } else { format!("{} places", map.places.len()) }, around));
        }
        (f.noise, f.plain) = ((all[1] - 1.0).max(0.0), (all[2] - 1.0).max(0.0));
        if f.noise > 8.0 {
            f.notes.push(format!("some of its light comes from a place too small for the map that rays are aimed by: one ray is off by {:.1} times what it brings, which is noise. {}", f.noise.sqrt(), if map.places.is_empty() { "Export `aim` to point it out" } else { "See that `aim` points out all such places, and how far each reaches" }));
        }
    }
    f
}

/// Tried on a full frame at f/2.8: from points all over the film, many ways each.
fn lens(s: &Shader, row: &[u32], budget: u64) -> Found {
    use crate::door::{FARTHEST, HEAVIEST};
    use crate::lens::{Asked, Lens};
    const POINTS: usize = 256;
    const WAYS: usize = 64;
    let asked = Asked::USUAL;
    let raw = &Raw::new(s, Stage::Ray, row).expect("a lens has one");
    #[derive(Clone, Default)]
    struct Seen {
        asks: u64,
        cost: u64,
        took: u32,
        lost: u64,
        dry: u64,
        blocked: u64,
        sum: f64,
        squares: f64,
        odd: Worst,
        over: Worst,
        middle: bool,
    }
    let one = |k: usize| {
        let mut g = Seen { middle: k < 8, ..Seen::default() };
        let mut scratch = Scratch::default();
        let [x, y] = Rng::stratified(0x1E26, 0, 0, k as u32).pair();
        // The first few near the middle, to tell how bright that is.
        let near = if g.middle { 0.05 } else { 1.0 };
        let film = [(x - 0.5) * asked.width * near, (y - 0.5) * asked.height * near];
        let say = |uv: [f64; 2]| {
            format!("{:.1} mm right of the middle of the film and {:.1} above it, random numbers {:.3} and {:.3}", film[0] * 1e3, film[1] * 1e3, uv[0], uv[1])
        };
        for j in 0..WAYS {
            let mut r = Rng::stratified(0x1E27, k as u32, 0, j as u32);
            let (uv, l) = (r.pair(), Wavelengths::sample(r.f64()));
            let a = [
                film[0],
                film[1],
                asked.width,
                asked.height,
                asked.focal,
                asked.radius,
                asked.focus,
                l.0[0],
                l.0[1],
                l.0[2],
                l.0[3],
                uv[0],
                uv[1],
            ]
            .map(|v| v as f32);
            let v = raw.ask::<7>(&a, &mut scratch);
            (g.asks, g.cost, g.took) = (g.asks + 1, g.cost + v.cost, g.took.max(v.took));
            if !v.good {
                g.lost += 1;
                g.dry += (v.turns == 0) as u64;
                continue;
            }
            for (i, name) in
                ["from", "from", "from", "go", "go", "go", "weight"].into_iter().enumerate()
            {
                if !v.v[i].is_finite() {
                    g.odd.see(1.0, || format!("`ray` gives {} for `{name}`, {}", v.v[i], say(uv)));
                }
            }
            let far = v.v[..3].iter().fold(0f64, |m, c| m.max(c.abs()));
            if far > FARTHEST as f64 {
                g.over.see(far, || {
                    format!(
                        "`ray` leaves {far:.2e} m from the eye, {}; the most is {FARTHEST:e}",
                        say(uv)
                    )
                });
            }
            let w = v.v[6];
            if w > HEAVIEST as f64 {
                g.over.see(w, || format!("`ray` has a weight of {w:.3e}, {}; the most is {HEAVIEST:e}, and 1 is as bright as an ideal lens", say(uv)));
            }
            if w < -1e-9 {
                g.over.see(-w, || {
                    format!("`ray` has a weight of {w:.3e}, {}; light is never below zero", say(uv))
                });
            }
            let w = if w.is_finite() && w > 0.0 && unit([v.v[3], v.v[4], v.v[5]]).is_some() {
                w
            } else {
                0.0
            };
            g.blocked += (w == 0.0) as u64;
            g.sum += w;
            g.squares += w * w;
        }
        g
    };
    let mut all: Vec<Seen> = vec![];
    while all.len() < POINTS && all.iter().map(|g| g.cost).sum::<u64>() < budget {
        let from = all.len();
        all.extend(spectra::host::map(from.clamp(8, POINTS - from), |k| one(from + k)));
        if all.iter().any(|g| g.lost > 0) {
            break;
        }
    }
    let sum = |f: fn(&Seen) -> u64| all.iter().map(f).sum::<u64>();
    let mut f = Found {
        evals: sum(|g| g.asks),
        operations: sum(|g| g.cost),
        turns: all.iter().map(|g| g.took).max().unwrap_or(0),
        ..Found::default()
    };
    let (lost, dry) = (sum(|g| g.lost), sum(|g| g.dry));
    if lost > 0 {
        f.faults.push(if dry > 0 { format!("the loops of `ray` ran out of turns in {dry} of {} tries; all loops of a stage share {}. Allow more turns, or do less", f.evals, s.turns) } else { format!("nothing comes out of `ray` in {lost} of {} tries: it reads outside its constants, divides whole numbers by zero or stops itself", f.evals) });
    }
    for pick in [|g: &Seen| g.odd.clone(), |g: &Seen| g.over.clone()] {
        let w = all.iter().map(pick).fold(Worst::default(), Worst::and);
        if w.0 > 0.0 {
            f.faults.push(w.1);
        }
    }
    if !f.faults.is_empty() {
        return f;
    }
    if all.len() < POINTS / 8 {
        f.faults.push(format!(
            "`ray` costs up to {} operations, too many to try out; shorten its loops",
            s.price()
        ));
        return f;
    }
    let blocked = sum(|g| g.blocked) as f64 / f.evals as f64;
    if blocked == 1.0 {
        f.faults.push("no ray gets through: `go` or `weight` is zero wherever it was tried".into());
        return f;
    }
    let n = WAYS as f64;
    let bright = all.iter().filter(|g| g.middle).map(|g| g.sum / n).sum::<f64>() / 8.0;
    if !(0.5..=2.0).contains(&bright) {
        f.notes.push(format!("the middle of the picture comes out {bright:.2} times as bright as through an ideal lens of the same f-number; exposure goes by that"));
    }
    // The noise that the lens itself adds to an even view.
    let lit: Vec<&Seen> = all.iter().filter(|g| g.sum > 0.0).collect();
    f.noise = lit.iter().map(|g| (g.squares / n / (g.sum / n).powi(2) - 1.0).max(0.0)).sum::<f64>()
        / lit.len() as f64;
    f.returns = 1.0 - blocked;
    if f.noise > 1.0 {
        f.notes.push(format!("rays from one point of the film count so differently that one sample is off by {:.1} times what it brings, before anything is seen: spread them so that those that count more come more often", f.noise.sqrt()));
    }
    if s.parts_colours() {
        f.notes.push("it asks for the wavelength, so each path carries one colour instead of four; that takes up to 8 times the samples for the same noise".into());
    }
    let made = Lens::new(
        crate::material::Ready::new(std::sync::Arc::new(s.clone()), row.to_vec()).expect("a lens"),
        asked,
    );
    f.runs_back = Some(made.returns);
    if !made.returns {
        f.notes.push("it cannot be run backwards everywhere, so light that mirrors and glass throw on other things is only found from the camera, with more noise".into());
    }
    f
}

fn pattern(s: &Shader, row: &[u32]) -> Found {
    let mut f = Found::default();
    let mut scratch = Scratch::default();
    let (mut lost, mut dry, mut odd, mut over) = (0, 0, Worst::default(), Worst::default());
    let mut count = |f: &mut Found, cost: u64, good: bool, turns: u32| {
        f.evals += 1;
        f.operations += cost;
        f.turns = f.turns.max(s.turns - turns);
        if !good {
            lost += 1;
            dry += (turns == 0) as u32;
        }
    };
    let [color, number] = [Stage::Color, Stage::Number].map(|k| Raw::new(s, k, row));
    for k in 0..1024 {
        if f.operations > BUDGET {
            break;
        }
        let at = spot(k);
        if let Some(c) = &color {
            let nm = waves(k);
            let ask = |nm: [f64; 4], scratch: &mut Scratch| {
                let mut a = [0f32; PLACE + 4];
                a[..PLACE].copy_from_slice(&at.args());
                for i in 0..4 {
                    a[PLACE + i] = nm[i] as f32;
                }
                c.ask::<4>(&a, scratch)
            };
            let g = ask(nm, &mut scratch);
            count(&mut f, g.cost, g.good, g.turns);
            for v in g.v {
                if !v.is_finite() {
                    odd.see(1.0, || format!("`color` gives {v} {}", at.say()));
                }
                f.returns = f.returns.max(if v.is_finite() { v.min(1.0) } else { 0.0 });
                let out = (v - 1.0).max(-v);
                if out > 1e-3 {
                    over.see(out, || format!("`color` gives {v:.3} {}; colours are held between 0 and 1, so it is cut there", at.say()));
                }
            }
            let w = ask([nm[2] + 11.0, nm[0], 420.0, nm[1] - 7.0], &mut scratch);
            if g.good && (w.v[1] - g.v[0]).abs() > 1e-5 {
                odd.see(0.5, || format!("the colour at {:.0} nm changes from {:.4} to {:.4} when the other three wavelengths change; work out each from its own `nm(k)`", nm[0], g.v[0], w.v[1]));
            }
        }
        if let Some(c) = &number {
            let g = c.ask::<1>(&at.args(), &mut scratch);
            count(&mut f, g.cost, g.good, g.turns);
            if !g.v[0].is_finite() {
                odd.see(1.0, || format!("`number` gives {} {}", g.v[0], at.say()));
            }
        }
    }
    if lost > 0 {
        f.faults.push(if dry > 0 { format!("its loops ran out of turns in {dry} of {} tries; all loops of a stage share {}. Allow more turns, or do less", f.evals, s.turns) } else { format!("nothing comes out in {lost} of {} tries: it reads outside its data, divides whole numbers by zero, or reaches `unreachable`, which is also where a panic ends", f.evals) });
    }
    if odd.0 > 0.0 {
        f.faults.push(odd.1);
    }
    if over.0 > 0.0 {
        f.notes.push(over.1);
    }
    f
}
