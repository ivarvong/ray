//! `path::trace` where light is turned or lost between surfaces as well: fog,
//! snow, drifting dust, the glow round a lamp. Only worlds that hold a `Medium`
//! come here; all others keep `path` as it is.
//!
//! A ray stops where the thickest that a medium could be would stop it, and
//! then goes on as if nothing were there as often as the medium is thinner
//! than that (null collisions). One wavelength decides, and all four share the
//! mean of their densities over the whole path, not step by step: a walk
//! through snow takes hundreds of steps, and a weight that is right only on
//! average at each would run away (Miller, Georgiev and Jarosz 2019).
//!
//! In thin haze a ray hardly ever stops, though all of it is lit. So along the
//! first ones, light is also asked for at a place that is drawn by where the
//! lamps are (Kulla and Fajardo 2012) or by where the haze is, and the three ways
//! to find the same light are weighed against each other: that one, a turn that
//! happened and a lamp aimed at, and a turn that met the lamp by luck.
//!
//! What a ray is in is asked for anew each time, by the side on which it leaves
//! each thing. So no path can lose count, and light finds the same going either
//! way. Where open things overlap, what fills them adds up. Light inside a
//! solid, such as glass, meets only what fills that.

use crate::{
    medium::{lean, leaning},
    path::{Bounce, Guide, Limit, Observer, Source, Traced, Vertex, SHARP},
    world::{leave, step, Light, Object, World},
};
use spectra::*;

/// The things in a world that something fills.
pub(crate) struct Media {
    /** a ray goes straight in */
    open: Vec<(u32, Option<Aabb>)>,
    /** behind a surface that does something of its own */
    closed: Vec<(u32, Option<Aabb>)>,
}

impl Media {
    pub fn of(objects: &[Object]) -> Option<Media> {
        let those = |open: bool| {
            objects
                .iter()
                .enumerate()
                .filter(|(_, o)| {
                    o.material.open() == open && (open || o.material.fills().is_some())
                })
                .map(|(i, o)| (i as u32, o.shape.bounds()))
                .collect::<Vec<_>>()
        };
        let m = Media { open: those(true), closed: those(false) };
        (!m.open.is_empty() || !m.closed.is_empty()).then_some(m)
    }
}

/// Whether the ray is inside a box before `t_end`.
fn meets(b: &Aabb, ray: &Ray, t_end: f64) -> bool {
    let (mut near, mut far) = (0.0f64, t_end);
    for ((lo, hi), (o, d)) in b
        .min
        .to_array()
        .into_iter()
        .zip(b.max.to_array())
        .zip(ray.origin.to_array().into_iter().zip(ray.dir.to_array()))
    {
        if d == 0.0 {
            if o < lo || o > hi {
                return false;
            }
            continue;
        }
        let (a, b) = ((lo - o) / d, (hi - o) / d);
        (near, far) = (near.max(a.min(b)), far.min(a.max(b)));
    }
    near <= far
}

/// Whether the start of a ray lies in a closed or an endless shape.
fn within(shape: &dyn Shape, bounds: &Option<Aabb>, ray: &Ray) -> bool {
    let ray = Ray { t_max: f64::INFINITY, ..*ray };
    match shape.hit(&ray) {
        Some(h) => h.ng.dot(ray.dir) > 0.0,
        None if bounds.is_none() => {
            shape.hit(&Ray { dir: -ray.dir, ..ray }).is_some_and(|h| h.ng.dot(ray.dir) < 0.0)
        }
        None => false,
    }
}

/// What lies along a ray: whose stuff it is in at first, and where it enters or
/// leaves more.
#[derive(Default)]
struct Way {
    inside: Vec<u32>,
    marks: Vec<(f64, u32, bool)>,
}

impl Way {
    /// `solid`: the last solid that the ray went into and not out of.
    fn look(&mut self, world: &World, ray: &Ray, t_end: f64, solid: Option<u32>) {
        self.inside.clear();
        self.marks.clear();
        if let Some(o) = solid {
            if world.objects[o as usize].material.fills().is_some() {
                self.inside.push(o);
            }
            return;
        }
        let Some(media) = &world.media else { return };
        // A surface that lies on the end of the ray isn't crossed.
        let end = if t_end.is_finite() { t_end - 8.0 * step(ray.at(t_end)) } else { t_end };
        for (object, bounds) in &media.open {
            if bounds.is_some_and(|b| !meets(&b, ray, t_end)) {
                continue;
            }
            let shape = &*world.objects[*object as usize].shape;
            let (mut gone, mut first) = (0.0, true);
            let mut r = Ray { t_max: f64::INFINITY, ..*ray };
            loop {
                let Some(h) = shape.hit(&r) else {
                    if first && bounds.is_none() && within(shape, bounds, &r) {
                        self.inside.push(*object);
                    }
                    break;
                };
                let out = h.ng.dot(r.dir) > 0.0;
                if first && out {
                    self.inside.push(*object);
                }
                first = false;
                gone += h.t;
                if gone >= end {
                    break;
                }
                self.marks.push((gone, *object, !out));
                let by = step(h.p);
                (r.origin, gone) = (r.at(h.t + by), gone + by);
            }
        }
        self.marks.sort_by(|a, b| a.0.total_cmp(&b.0));
    }

    /// Goes through the stretches between marks, each with what it is filled by.
    /// Stops when `each` gives something.
    fn along<T>(
        &self,
        t_end: f64,
        mut each: impl FnMut(f64, f64, &[u32]) -> Option<T>,
    ) -> Option<T> {
        let (mut from, mut inside) = (0.0, self.inside.clone());
        for i in 0..=self.marks.len() {
            let to = self.marks.get(i).map_or(t_end, |m| m.0.min(t_end));
            if to > from && !inside.is_empty() {
                if let Some(t) = each(from, to, &inside) {
                    return Some(t);
                }
            }
            let Some(&(t, object, enters)) = self.marks.get(i).filter(|m| m.0 < t_end) else {
                break;
            };
            from = t;
            if enters {
                inside.push(object);
            } else if let Some(k) = inside.iter().rposition(|o| *o == object) {
                inside.swap_remove(k);
            }
        }
        None
    }
}

/// What several media are at once.
struct Mix<'a> {
    of: Vec<(u32, &'a dyn Medium)>,
    /** of those that are the same everywhere */
    even: Stuff,
    /** how many are not; they come first */
    varied: usize,
}

impl<'a> Mix<'a> {
    fn new(world: &'a World, inside: &[u32], l: &Wavelengths) -> Mix<'a> {
        let (mut of, mut even, mut varied) = (Vec::with_capacity(inside.len()), Stuff::NOTHING, 0);
        for &o in inside {
            let Some(m) = world.objects[o as usize].material.fills() else { continue };
            of.push((o, m));
            match m.even(l) {
                Some(s) => even = even + s,
                None => {
                    let last = of.len() - 1;
                    of.swap(varied, last);
                    varied += 1;
                }
            }
        }
        Mix { of, even, varied }
    }
    /// What a stretch adds up to, where that is known: all else is then as if it
    /// were the same everywhere.
    fn known(
        &self,
        ray: &Ray,
        from: f64,
        to: f64,
        l: &Wavelengths,
    ) -> Option<(&'a dyn Medium, Ray, Spectrum)> {
        if self.varied != 1 {
            return None;
        }
        let ray = Ray { origin: ray.at(from), t_max: to - from, ..*ray };
        self.of[0].1.along(&ray, to - from, l).map(|s| (self.of[0].1, ray, s))
    }
    /// The most that the varied ones may be from here, and how far that holds.
    fn most(&self, ray: &Ray, t: f64, l: &Wavelengths) -> (Spectrum, f64) {
        let from = Ray { origin: ray.at(t), t_max: ray.t_max - t, ..*ray };
        self.of[..self.varied].iter().fold((Spectrum::ZERO, f64::INFINITY), |(sum, far), m| {
            let (v, d) = m.1.most(&from, l);
            (sum + v, far.min(d.max(1e-9 * (1.0 + t))))
        })
    }
    fn varied(&self, p: Vec3, time: f64, l: &Wavelengths) -> Stuff {
        self.of[..self.varied].iter().fold(Stuff::NOTHING, |s, m| s + m.1.at(p, time, l))
    }
}

/// What is left after `d` metres of so much per metre. Nothing per metre leaves
/// all, however far.
fn left(per: Spectrum, d: f64) -> Spectrum {
    per.map(|s| if s > 0.0 { (-s * d).exp() } else { 1.0 })
}
/// How far light of the first wavelength gets.
fn far(per: Spectrum, rng: &mut Rng) -> f64 {
    let u = rng.f64();
    if per[0] > 0.0 {
        -(-u).ln_1p() / per[0]
    } else {
        f64::INFINITY
    }
}

/// A path's weight and the densities of its wavelengths, kept so that these are
/// 1 on average: `beta` is then what the path carries.
#[derive(Clone, Copy)]
struct Load {
    beta: Spectrum,
    /// Density of this very path had each wavelength decided.
    mine: Spectrum,
    /// The same, had the last bounce been aimed at a lamp instead: such light only
    /// picks places where varied media let it pass. At a turn, it is what `Aim`
    /// would have come there by.
    aimed: Spectrum,
    /// And had the place of the last turn been drawn by `Aim`, and a lamp from there.
    drawn: Spectrum,
}
impl Load {
    fn times(&mut self, beta: Spectrum, mine: Spectrum, aimed: Spectrum) {
        let m = self.mine * mine;
        let k = 1.0 / m.mean();
        // Where nothing at all is left, `beta` says so.
        if !k.is_finite() {
            self.beta = Spectrum::ZERO;
            return;
        }
        (self.beta, self.mine, self.aimed, self.drawn) =
            (self.beta * beta * k, m * k, self.aimed * aimed * k, self.drawn * aimed * k);
    }
}

/// A place in a medium where light turns.
struct Turn {
    t: f64,
    inside: Vec<u32>,
}

/// Follows a ray until something turns it. `glow` is what it meets on the way.
fn go(
    world: &World,
    ray: &Ray,
    t_end: f64,
    way: &Way,
    load: &mut Load,
    l: &Wavelengths,
    rng: &mut Rng,
    glow: &mut Spectrum,
) -> Option<Turn> {
    way.along(t_end, |from, to, inside| {
        let mix = Mix::new(world, inside, l);
        let even = mix.even.taken();
        if mix.varied == 0 {
            if mix.even.glow != Spectrum::ZERO {
                let long = Spectrum(std::array::from_fn(|i| {
                    if even[i] > 0.0 {
                        -(-even[i] * (to - from)).exp_m1() / even[i]
                    } else {
                        (to - from).min(1e15)
                    }
                }));
                *glow = *glow + load.beta * mix.even.glow * long;
            }
            if even == Spectrum::ZERO {
                return None;
            }
            let d = far(even, rng);
            if d >= to - from {
                let k = left(even, to - from);
                load.times(k, k, Spectrum::ONE);
                return None;
            }
            let k = left(even, d);
            load.times(k * mix.even.scatter, k * even, Spectrum::ONE);
            return Some(Turn { t: from + d, inside: inside.to_vec() });
        }
        if let Some((m, part, sum)) =
            mix.known(ray, from, to, l).filter(|_| mix.even.glow == Spectrum::ZERO)
        {
            let Some(d) = m.reach(
                &part,
                to - from,
                Spectrum([1.0, 0.0, 0.0, 0.0]),
                even[0],
                -(-rng.f64()).ln_1p(),
                l,
            ) else {
                let k = left(even, to - from) * left(sum, 1.0);
                load.times(k, k, Spectrum::ONE);
                return None;
            };
            let Some(sum) = m.along(&part, d, l) else { return None };
            let (k, stuff) = (
                left(even, d) * left(sum, 1.0),
                mix.even + mix.varied(ray.at(from + d), ray.time, l),
            );
            load.times(k * stuff.scatter, k * stuff.taken(), Spectrum::ONE);
            return Some(Turn { t: from + d, inside: inside.to_vec() });
        }
        let mut t = from;
        while t < to {
            let (most, holds) = mix.most(ray, t, l);
            let (all, end) = (even + most, to.min(t + holds));
            let d = far(all, rng);
            if t + d >= end {
                let k = left(all, end - t);
                load.times(k, k, left(most, end - t));
                t = end;
                continue;
            }
            t += d;
            let there = mix.varied(ray.at(t), ray.time, l);
            let (stuff, k) = (mix.even + there, left(all, d));
            if stuff.glow != Spectrum::ZERO {
                let mut met = *load;
                met.times(k * stuff.glow, k * all, Spectrum::ONE);
                *glow = *glow + met.beta;
            }
            let taken = stuff.taken();
            if rng.f64() * all[0] < taken[0] {
                load.times(k * stuff.scatter, k * taken, left(most, d));
                return Some(Turn { t, inside: inside.to_vec() });
            }
            let thinner = Spectrum(std::array::from_fn(|i| (most[i] - there.taken()[i]).max(0.0)));
            load.times(k * thinner, k * thinner, left(most, d) * most);
            if load.beta == Spectrum::ZERO {
                return Some(Turn { t, inside: Vec::new() });
            }
        }
        None
    })
}

/// How much light comes along a ray that no surface stops, and how likely the
/// places were at which this looked, by wavelength; both times what makes the
/// second 1 on average for a path with the densities `for_`.
fn comes(
    world: &World,
    ray: &Ray,
    way: &Way,
    for_: Spectrum,
    l: &Wavelengths,
    rng: &mut Rng,
) -> Option<(Spectrum, Spectrum, f64)> {
    let (mut light, mut looked, mut stands_for) = (Spectrum::ONE, Spectrum::ONE, 1.0);
    let lost = way.along(ray.t_max, |from, to, inside| {
        let mix = Mix::new(world, inside, l);
        light = light * left(mix.even.taken(), to - from);
        if let Some((_, _, sum)) =
            mix.known(ray, from, to, l).filter(|_| mix.even.glow == Spectrum::ZERO)
        {
            light = light * left(sum, 1.0);
            return None;
        }
        let mut t = from;
        while mix.varied > 0 && t < to {
            let (most, holds) = mix.most(ray, t, l);
            let end = to.min(t + holds);
            let d = far(most, rng);
            if t + d >= end {
                let k = left(most, end - t);
                (light, looked, t) = (light * k, looked * k, end);
                continue;
            }
            t += d;
            let there = mix.varied(ray.at(t), ray.time, l).taken();
            let k = left(most, d);
            light = light * k * Spectrum(std::array::from_fn(|i| (most[i] - there[i]).max(0.0)));
            looked = looked * k * most;
            let k = 1.0 / (looked * for_).mean();
            (light, looked) = (light * k, looked * k);
            // Little of it is left: go on for few, and let those stand for all.
            let live = 20.0 * light.max() * stands_for;
            if live < 1.0 {
                if !(rng.f64() < live) {
                    return Some(());
                }
                stands_for /= live;
            }
        }
        (light == Spectrum::ZERO).then_some(())
    });
    let k = 1.0 / (looked * for_).mean();
    (lost.is_none() && k.is_finite()).then(|| (light * k, looked * k, stands_for))
}

/// Where along a ray to ask for light, whether or not the ray stops there. It
/// depends on nothing but the ray and what lies along it, so that a path that
/// came to the same place another way can tell how likely this was.
struct Aim<'a> {
    /** where there is anything */
    span: (f64, f64),
    lamps: Vec<Toward>,
    haze: Vec<Bit<'a>>,
    /** of `haze` */
    total: f64,
    /** of all places for lamps, how many go by the haze */
    even: f64,
}
/// Draws places evenly by the angle that a lamp sees them at.
struct Toward {
    share: f64,
    /** where the ray is nearest to it */
    nearest: f64,
    off: f64,
    angles: (f64, f64),
}
/// A piece of the way, as light fades along it.
struct Bit<'a> {
    from: f64,
    to: f64,
    share: f64,
    fades: f64,
    /** where what varies adds up exactly: it, the ray from here, and all that light meets on this piece */
    known: Option<(&'a dyn Medium, Ray, f64)>,
}

/// Lamps that `Aim` goes by at most.
const LAMPS: usize = 8;
/// Of its places, how many go by the haze and not by the lamps, at least.
const HAZE: f64 = 0.15;

impl<'a> Aim<'a> {
    fn new(world: &'a World, ray: &Ray, t_end: f64, way: &Way, l: &Wavelengths) -> Option<Aim<'a>> {
        let (mut haze, mut depth, mut span) = (Vec::new(), 0.0f64, (f64::INFINITY, 0.0));
        way.along(t_end, |from, to, inside| -> Option<()> {
            let mix = Mix::new(world, inside, l);
            span = (from.min(span.0), to);
            if let Some((m, part, sum)) = mix.known(ray, from, to, l) {
                let fades = mix.even.taken().mean();
                let gone = fades * (to - from) + sum.mean();
                if !(gone > 0.0) {
                    return None;
                }
                // How much of what is met turns, as in the middle.
                let middle = m.reach(&part, to - from, EACH, fades, 0.5 * gone, l).unwrap_or(0.0);
                let s = mix.even + mix.varied(part.at(middle), ray.time, l);
                let share =
                    (-depth).exp() * -(-gone).exp_m1() * s.scatter.mean() / s.taken().mean();
                if share > 0.0 && share.is_finite() {
                    haze.push(Bit { from, to, share, fades, known: Some((m, part, gone)) });
                }
                depth += gone;
                return None;
            }
            let mut add = |from: f64, to: f64, s: Stuff| {
                let (turns, fades) = (s.scatter.mean(), s.taken().mean());
                let gone = fades * (to - from);
                let share = turns
                    * (-depth).exp()
                    * if gone > 1e-6 { -(-gone).exp_m1() / fades } else { to - from };
                if share > 0.0 && share.is_finite() {
                    haze.push(Bit { from, to, share, fades, known: None });
                }
                depth += gone.max(0.0);
            };
            if mix.varied == 0 {
                add(from, to, mix.even);
                return None;
            }
            const BITS: usize = 24;
            let (mut a, long) = (from, (to - from) / BITS as f64);
            for i in 0..BITS {
                // Without an end, each piece is twice as long as the last.
                let b = if to.is_finite() {
                    from + long * (i + 1) as f64
                } else {
                    from + ((1u64 << (i + 1)) - 1) as f64
                };
                add(a, b, mix.even + mix.varied(ray.at(0.5 * (a + b)), ray.time, l));
                a = b;
            }
            None
        });
        let total = haze.iter().map(|b| b.share).sum::<f64>();
        if !(total > 0.0) {
            return None;
        }
        let mut aim = Aim { span, lamps: Vec::new(), haze, total, even: 1.0 };
        aim.lamps = aim.toward(world, ray, l);
        // A lamp far off lights all of the way alike, as the sun does.
        aim.even =
            aim.lamps.iter().map(|l| l.share * (1.0 - (l.angles.1 - l.angles.0)).max(HAZE)).sum();
        Some(aim)
    }

    fn toward(&self, world: &World, ray: &Ray, l: &Wavelengths) -> Vec<Toward> {
        let lights = world.lights();
        let one = |light: &Light| {
            let to = light.center - ray.origin;
            let nearest = to.dot(ray.dir);
            // Never nearer than its size, where the angle would say nothing.
            let off = (to.dot(to) - nearest * nearest + light.radius2).max(1e-300).sqrt();
            let angles =
                (((self.span.0 - nearest) / off).atan(), ((self.span.1 - nearest) / off).atan());
            Toward {
                share: light.brightness * light.radius2 * (angles.1 - angles.0) / off,
                nearest,
                off,
                angles,
            }
        };
        let mut lamps: Vec<Toward> = if lights.len() <= LAMPS {
            lights.iter().map(one).collect()
        } else {
            // Those that would be picked at places spread over the haze.
            let mut some: Vec<u32> = (0..LAMPS)
                .filter_map(|i| {
                    world
                        .choose_light(ray.at(self.in_haze((i as f64 + 0.5) / LAMPS as f64, l)), 0.5)
                })
                .map(|c| c.0)
                .collect();
            some.sort_unstable();
            some.dedup();
            some.iter().filter_map(|o| world.light_of(*o)).map(one).collect()
        };
        lamps.retain(|l| l.share > 0.0 && l.share.is_finite());
        let total: f64 = lamps.iter().map(|l| l.share).sum();
        lamps.iter_mut().for_each(|l| l.share /= total);
        lamps
    }

    fn in_haze(&self, u: f64, l: &Wavelengths) -> f64 {
        let mut u = u * self.total;
        let bit = self.haze.iter().find(|b| {
            if u < b.share {
                return true;
            }
            u -= b.share;
            false
        });
        let Some((b, u)) = bit.map(|b| (b, u / b.share)).or(self.haze.last().map(|b| (b, 0.5)))
        else {
            return self.span.0;
        };
        let gone = b.known.map_or(b.fades * (b.to - b.from), |k| k.2);
        // How much is met until there; as good as nothing in all is spread evenly.
        let met = if gone > 1e-6 { -(u * (-gone).exp_m1()).ln_1p() } else { u * gone };
        let far = match &b.known {
            Some((m, part, _)) => {
                m.reach(part, b.to - b.from, EACH, b.fades, met, l).unwrap_or(b.to - b.from)
            }
            None => {
                if gone > 1e-6 {
                    met / b.fades
                } else {
                    u * (b.to - b.from)
                }
            }
        };
        (b.from + far).min(b.to)
    }
    fn haze_pdf(&self, t: f64, l: &Wavelengths) -> f64 {
        self.haze.iter().find(|b| t >= b.from && t <= b.to).map_or(0.0, |b| {
            let gone = b.known.map_or(b.fades * (b.to - b.from), |k| k.2);
            let (per, met) = match &b.known {
                Some((m, part, _)) => (
                    b.fades + m.at(part.at(t - b.from), part.time, l).taken().mean(),
                    b.fades * (t - b.from) + m.along(part, t - b.from, l).map_or(0.0, |s| s.mean()),
                ),
                None => (b.fades, b.fades * (t - b.from)),
            };
            b.share / self.total
                * if gone > 1e-6 {
                    per * (-met).exp() / -(-gone).exp_m1()
                } else if b.known.is_some() {
                    per / gone
                } else {
                    1.0 / (b.to - b.from)
                }
        })
    }

    /// For light from the sky, or else from lamps.
    fn place(&self, sky: bool, l: &Wavelengths, rng: &mut Rng) -> f64 {
        let u = rng.f64();
        if sky || self.lamps.is_empty() {
            return self.in_haze(u, l);
        }
        if u < self.even {
            return self.in_haze(u / self.even, l);
        }
        let mut u = (u - self.even) / (1.0 - self.even);
        let last = self.lamps.len() - 1;
        for (i, l) in self.lamps.iter().enumerate() {
            if u < l.share || i == last {
                let (a, b) = l.angles;
                return (l.nearest + l.off * (a + (b - a) * (u / l.share).min(1.0)).tan())
                    .clamp(self.span.0, self.span.1);
            }
            u -= l.share;
        }
        self.span.0
    }
    /// How likely it draws `t`, for lamps and for the sky.
    fn pdf(&self, t: f64, l: &Wavelengths) -> [f64; 2] {
        let haze = self.haze_pdf(t, l);
        if self.lamps.is_empty() {
            return [haze; 2];
        }
        if t < self.span.0 || t > self.span.1 {
            return [0.0; 2];
        }
        [
            self.even * haze
                + (1.0 - self.even)
                    * self
                        .lamps
                        .iter()
                        .map(|l| {
                            let d = t - l.nearest;
                            l.share * l.off / ((d * d + l.off * l.off) * (l.angles.1 - l.angles.0))
                        })
                        .sum::<f64>(),
            haze,
        ]
    }
}

/// Every wavelength alike.
const EACH: Spectrum = Spectrum([1.0 / N_LAMBDA as f64; N_LAMBDA]);

/// How much of what one way found counts, when others might have found it too.
fn weigh(this: f64, others: [f64; 2]) -> f64 {
    1.0 / (1.0 + (others[0] / this).powi(2) + (others[1] / this).powi(2))
}

/// Turns there: each medium as often as it turns light. One chance for all
/// wavelengths, so that they share the density.
struct Turner<'a> {
    of: Vec<(&'a dyn Medium, Spectrum, f64)>,
}
impl<'a> Turner<'a> {
    fn new(world: &'a World, inside: &[u32], p: Vec3, time: f64, l: &Wavelengths) -> Turner<'a> {
        let mut of: Vec<(&dyn Medium, Spectrum, f64)> = inside
            .iter()
            .filter_map(|o| world.objects[*o as usize].material.fills())
            .map(|m| {
                let s = m.even(l).unwrap_or_else(|| m.at(p, time, l)).scatter;
                (m, s, s.mean())
            })
            .filter(|m| m.2 > 0.0)
            .collect();
        let all = of.iter().fold(Spectrum::ZERO, |s, m| s + m.1);
        let total: f64 = of.iter().map(|m| m.2).sum();
        for m in &mut of {
            m.1 =
                Spectrum(std::array::from_fn(|i| if all[i] > 0.0 { m.1[i] / all[i] } else { 0.0 }));
            m.2 /= total;
        }
        Turner { of }
    }
    fn turned(&self, p: Vec3, wo: Vec3, wi: Vec3, l: &Wavelengths) -> (Spectrum, f64) {
        self.of.iter().fold((Spectrum::ZERO, 0.0), |(f, pdf), (m, share, chance)| {
            let (g, q) = m.turned(p, wo, wi, l);
            (f + g * *share, pdf + q * chance)
        })
    }
    fn turn(&self, p: Vec3, wo: Vec3, l: &Wavelengths, rng: &mut Rng) -> Option<Scatter> {
        if let [(m, ..)] = self.of[..] {
            return Some(m.turn(p, wo, l, rng));
        }
        let mut u = rng.f64();
        let m = self
            .of
            .iter()
            .find(|m| {
                u -= m.2;
                u < 0.0
            })
            .or(self.of.last())?;
        let s = m.0.turn(p, wo, l, rng);
        let (f, pdf) = self.turned(p, wo, s.dir, l);
        (pdf > 0.0).then(|| Scatter { weight: f * (1.0 / pdf), pdf: Some(pdf), ..s })
    }
    /// The same, but some go one of `ways`.
    fn turn_first(
        &self,
        ways: [Option<Vec3>; 2],
        p: Vec3,
        wo: Vec3,
        l: &Wavelengths,
        rng: &mut Rng,
    ) -> Option<Scatter> {
        let mut u = rng.f64();
        let there = |u: &mut f64| {
            ways.iter()
                .flatten()
                .find(|_| {
                    *u -= ALONG;
                    *u < 0.0
                })
                .copied()
        };
        let dir = match there(&mut u) {
            Some(way) => leaning(CLOSE, way, rng).0,
            None => self.turn(p, wo, l, rng)?.dir,
        };
        let (f, own) = self.turned(p, wo, dir, l);
        let ways = ways.iter().flatten();
        let pdf = own * (1.0 - ALONG * ways.clone().count() as f64)
            + ways.map(|w| ALONG * lean(CLOSE, w.dot(dir))).sum::<f64>();
        (pdf > 0.0).then(|| Scatter {
            dir,
            weight: f * (1.0 / pdf),
            pdf: Some(pdf),
            dispersive: false,
        })
    }
}

/// Fog that leans light on is brightest against a lamp. So of the first turns, some
/// go towards one and towards the bright part of the sky, for the next turn to be
/// where light has to turn little: this often each, and about as close.
const ALONG: f64 = 0.2;
const CLOSE: f64 = 0.7;

/// Those directions, at a place: a function of nothing else, as densities have to be.
fn to_light(world: &World, p: Vec3, time: f64) -> [Option<Vec3>; 2] {
    let lamp = world
        .choose_light(p, 0.5)
        .and_then(|c| world.light_of(c.0))
        .map(|l| (l.center - p).normalized());
    let sky = world
        .environment
        .sample(p, time, &mut Rng::new(0, 0, 0, 0))
        .filter(|s| s.1 > 0.0)
        .map(|s| s.0);
    [lamp, sky]
}

/// Where a path is: on a surface or in the midst of something.
enum Place<'a> {
    On(Hit, u32, &'a dyn Material),
    In(Hit, u32, Turner<'a>),
}

impl Place<'_> {
    fn eval(&self, wo: Vec3, wi: Vec3, l: &Wavelengths) -> (Spectrum, f64) {
        match self {
            Place::On(hit, _, m) => m.eval(hit, wo, wi, l),
            Place::In(hit, _, m) => m.turned(hit.p, wo, wi, l),
        }
    }
}

/// The last bounce: where, how likely, and how likely `Aim` was to draw that place
/// for lamps and for the sky.
#[derive(Clone, Copy)]
struct Last {
    p: Vec3,
    pdf: f64,
    drawn: [f64; 2],
}

/// Turns that `Aim` helps before: later ones are deep in something.
const FIRST: u32 = 2;

/// Turns inside media count for nothing in `max_depth`: snow gives light back
/// after hundreds. Chance ends such walks once little is left.
pub fn trace(
    world: &World,
    mut ray: Ray,
    weight: f64,
    carried: &Wavelengths,
    rng: &mut Rng,
    limit: Limit,
    watch: &mut impl Observer,
) -> Traced {
    let mut l = *carried;
    let mut radiance = Spectrum::ZERO;
    let mut load = Load {
        beta: Spectrum::ONE * weight,
        mine: Spectrum::ONE,
        aimed: Spectrum::ONE,
        drawn: Spectrum::ZERO,
    };
    let mut collapsed = limit.one_wavelength;
    if collapsed {
        load.beta = load.beta.hero_only();
        l = l.hero_only();
    }
    let mut from: Option<Last> = None;
    let mut guide: Option<Guide> = None;
    let (mut clear, mut length, mut rays) = (Spectrum::ONE, 0.0, 0);
    let (mut way, mut shade) = (Way::default(), Way::default());
    let mut solids: Vec<u32> = world
        .media
        .iter()
        .flat_map(|m| &m.closed)
        .filter(|(o, b)| {
            b.is_none_or(|b| meets(&b, &ray, 0.0))
                && within(&*world.objects[*o as usize].shape, b, &ray)
        })
        .map(|m| m.0)
        .collect();
    let (mut depth, mut turns, mut start) = (0u32, 0u32, true);
    loop {
        rays += 1;
        let met = world.hit(&ray);
        let t_end = met.as_ref().map_or(f64::INFINITY, |h| h.0.t);
        let solid = solids.last().copied();
        way.look(world, &ray, t_end, solid);
        let wo = -ray.dir;
        let aim = if turns < FIRST && solid.is_none() {
            Aim::new(world, &ray, t_end, &way, &l)
        } else {
            None
        };
        if let Some(aim) = &aim {
            for sky in [false, true] {
                if if sky { !world.environment.samples() } else { world.lights().is_empty() } {
                    continue;
                }
                let t = aim.place(sky, &l, rng);
                let likely = aim.pdf(t, &l)[sky as usize];
                if !(likely > 0.0 && t > 0.0 && t < t_end) {
                    continue;
                }
                let p = ray.at(t);
                let hit = Hit { t, p, ng: wo, ns: wo, uv: [0.0; 2], time: ray.time };
                let (shadow, pdf, e, source) = if sky {
                    let Some((dir, pdf)) =
                        world.environment.sample(p, ray.time, rng).filter(|s| s.1 > 0.0)
                    else {
                        continue;
                    };
                    let shadow = Ray { origin: p, dir, t_max: f64::INFINITY, time: ray.time };
                    (shadow, pdf, world.environment.radiance(&shadow, &l), Source::Sky)
                } else {
                    let Some((s, shadow)) = world.sample_light(&hit, ray.time, &l, rng) else {
                        continue;
                    };
                    (shadow, s.pdf, s.radiance, Source::Object(s.object))
                };
                if e == Spectrum::ZERO {
                    continue;
                }
                let Some((stuff, turner, object)) = way.along(t_end, |a, b, inside| {
                    (t >= a && t < b).then(|| {
                        let mix = Mix::new(world, inside, &l);
                        (
                            mix.even + mix.varied(p, ray.time, &l),
                            Turner::new(world, inside, p, ray.time, &l),
                            inside[0],
                        )
                    })
                }) else {
                    continue;
                };
                if stuff.scatter == Spectrum::ZERO {
                    continue;
                }
                let (f, turned) = turner.turned(p, wo, shadow.dir, &l);
                if f == Spectrum::ZERO {
                    continue;
                }
                rays += 1;
                if world.occluded(&shadow) {
                    continue;
                }
                let Some((here, looked, some)) =
                    comes(world, &Ray { t_max: t, ..ray }, &way, load.mine, &l, rng)
                else {
                    continue;
                };
                shade.look(world, &shadow, shadow.t_max, solid);
                let Some((there, looks, more)) =
                    comes(world, &shadow, &shade, load.mine * looked, &l, rng)
                else {
                    continue;
                };
                // All three ways to this light, but for what they share.
                let stops = load.mine * here * stuff.taken();
                let w = weigh(
                    likely * pdf,
                    [(stops * looks).mean() * pdf, (stops * there).mean() * turned],
                );
                let value = load.beta
                    * here
                    * stuff.scatter
                    * f
                    * e
                    * there
                    * (some * more * w / (likely * pdf));
                watch.light(source, Some(object), value);
                radiance = radiance + value;
            }
        }
        let mut glow = Spectrum::ZERO;
        let turn = go(world, &ray, t_end, &way, &mut load, &l, rng, &mut glow);
        if glow != Spectrum::ZERO {
            watch.light(Source::Sky, None, glow);
            radiance = radiance + glow;
        }
        if load.beta.max() <= 0.0 {
            break;
        }
        // How much of a lamp met by luck counts, after a turn that others might have found.
        let (aimed, drawn) = (load.aimed.mean(), load.drawn.mean());
        let luck = |sky: bool, pdf: &dyn Fn(Vec3) -> f64| {
            from.map_or(1.0, |last| {
                let pdf = pdf(last.p);
                weigh(last.pdf, [aimed * pdf, drawn * last.drawn[sky as usize] * pdf])
            })
        };
        let place = if let Some(turn) = turn {
            let p = ray.at(turn.t);
            length += turn.t;
            let Some(&object) = turn.inside.first() else { break };
            let hit = Hit { t: turn.t, p, ng: wo, ns: wo, uv: [0.0; 2], time: ray.time };
            if start {
                watch.first(&hit, object);
            }
            Place::In(hit, object, Turner::new(world, &turn.inside, p, ray.time, &l))
        } else if let Some((hit, object)) = met {
            if start {
                watch.first(&hit, object);
            }
            length += hit.t;
            let material = &*world.objects[object as usize].material;
            if wo.dot(hit.ng) < 0.0 {
                let kept = material.interior(hit.t, &l);
                load.beta = load.beta * kept;
                clear = clear * kept;
            }
            if material.emits() {
                let w = luck(false, &|p| world.light_pdf(object, p, ray.dir, ray.time));
                let value = load.beta * material.emitted(&hit, wo, &l) * w;
                watch.light(Source::Object(object), None, value);
                radiance = radiance + value;
            }
            if depth >= limit.max_depth {
                break;
            }
            Place::On(hit, object, material)
        } else {
            let mut e = world.environment.radiance(&ray, &l);
            if start {
                e = e * world.environment.seen();
            }
            let value =
                load.beta * e * luck(true, &|p| world.environment.pdf(p, ray.dir, ray.time));
            watch.light(Source::Sky, None, value);
            radiance = radiance + value;
            break;
        };
        start = false;

        let (hit, object) = match &place {
            Place::On(h, o, _) | Place::In(h, o, _) => (h, *o),
        };
        // How likely `aim` was to draw this place. `load.aimed` is still that of places it would have passed.
        let drawn = match (&place, &aim) {
            (Place::In(h, ..), Some(aim)) => aim.pdf(h.t, &l),
            _ => [0.0; 2],
        };
        let passed = if drawn == [0.0; 2] { Spectrum::ZERO } else { load.aimed };
        if !matches!(place, Place::On(_, _, m) if m.is_delta()) {
            // What a lamp or the sky gives here, once it is clear that no surface stops it.
            let mut ask =
                |sky: bool, ray: &Ray, pdf: f64, e: &dyn Fn() -> Spectrum, rng: &mut Rng| {
                    let (f, mine) = place.eval(wo, ray.dir, &l);
                    if f == Spectrum::ZERO {
                        return None;
                    }
                    let e = e();
                    if e == Spectrum::ZERO {
                        return None;
                    }
                    rays += 1;
                    if world.occluded(ray) {
                        return None;
                    }
                    // Light that goes in or out of a solid here is in another place.
                    let solid = match &place {
                        Place::On(h, o, m)
                            if ray.dir.dot(h.ng) * wo.dot(h.ng) < 0.0 && holds(*m, &l) =>
                        {
                            if ray.dir.dot(h.ng) < 0.0 {
                                Some(*o)
                            } else {
                                solids.iter().rev().find(|s| *s != o).copied()
                            }
                        }
                        _ => solid,
                    };
                    shade.look(world, ray, ray.t_max, solid);
                    let (light, looked, some) = comes(world, ray, &shade, load.mine, &l, rng)?;
                    let w = weigh(
                        pdf,
                        [
                            mine * (load.mine * light).mean(),
                            drawn[sky as usize] * pdf * (passed * looked).mean(),
                        ],
                    );
                    Some(load.beta * f * e * light * (some * w / pdf))
                };
            if let Some((s, shadow)) = world.sample_light(hit, ray.time, &l, rng) {
                if let Some(value) = ask(false, &shadow, s.pdf, &|| s.radiance, rng) {
                    watch.light(Source::Object(s.object), Some(object), value);
                    radiance = radiance + value;
                }
            }
            if let Some((dir, sky)) =
                world.environment.sample(hit.p, ray.time, rng).filter(|s| s.1 > 0.0)
            {
                let shadow = leave(hit, dir, ray.time);
                if let Some(value) =
                    ask(true, &shadow, sky, &|| world.environment.radiance(&shadow, &l), rng)
                {
                    watch.light(Source::Sky, Some(object), value);
                    radiance = radiance + value;
                }
            }
        }

        let s = match &place {
            Place::On(hit, _, m) => m.sample(hit, wo, &l, rng),
            Place::In(hit, _, m) if turns < FIRST && solid.is_none() => {
                m.turn_first(to_light(world, hit.p, ray.time), hit.p, wo, &l, rng)
            }
            Place::In(hit, _, m) => m.turn(hit.p, wo, &l, rng),
        };
        let Some(s) = s else { break };
        let kind = if let Place::On(hit, object, material) = &place {
            let through = s.dir.dot(hit.ng) * wo.dot(hit.ng) < 0.0;
            if through && holds(*material, &l) {
                if s.dir.dot(hit.ng) < 0.0 {
                    solids.push(*object);
                } else if let Some(k) = solids.iter().rposition(|o| o == object) {
                    solids.remove(k);
                }
            }
            match (through, s.pdf) {
                (true, _) => Bounce::Refract,
                (false, None) => Bounce::Mirror,
                (false, Some(_)) => Bounce::Reflect,
            }
        } else {
            Bounce::Turn
        };
        watch.bounce(Vertex { object, kind });
        clear = clear * s.weight;
        if guide.is_none() && s.pdf.is_some_and(|p| p < SHARP) {
            guide = Some(Guide {
                albedo: clear,
                normal: if hit.ns.dot(wo) < 0.0 { -hit.ns } else { hit.ns },
                depth: length,
            });
        }
        load.beta = load.beta * s.weight;
        if s.dispersive && !collapsed {
            // From here on only the first wavelength could have come this way,
            // so its own density counts and no longer the mean.
            load.beta = (load.beta * (1.0 / load.mine[0])).hero_only();
            load.mine = Spectrum::ONE;
            (l, collapsed) = (l.hero_only(), true);
        }
        (load.aimed, load.drawn) = (load.mine, passed);
        if load.beta.max() <= 0.0 {
            break;
        }
        from = s.pdf.map(|pdf| Last { p: hit.p, pdf, drawn });

        let most = if kind == Bounce::Turn {
            turns += 1;
            if turns > 10_000 {
                0.999
            } else {
                1.0
            }
        } else {
            depth += 1;
            0.98
        };
        if depth > 3 || turns > 3 {
            let live = (2.0 * load.beta.max()).min(most);
            if live < 1.0 {
                if rng.f64() >= live {
                    break;
                }
                load.beta = load.beta * (1.0 / live);
            }
        }
        ray = if kind == Bounce::Turn {
            Ray { origin: hit.p, dir: s.dir, t_max: f64::INFINITY, time: ray.time }
        } else {
            leave(hit, s.dir, ray.time)
        };
    }
    Traced { radiance, guide: guide.unwrap_or(Guide::NONE), rays }
}

/// Whether there is an inside to this, which light gets to through the surface:
/// not in a pane or a leaf without thickness.
fn holds(m: &dyn Material, l: &Wavelengths) -> bool {
    m.fills().is_some() || m.squeeze(l) != Spectrum::ONE
}
