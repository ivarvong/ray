//! Lamps seen in polished things, solved for instead of hoped for: a surface
//! that is not quite a mirror itself shows a small lamp by way of a ball, a
//! mesh or a mirror. A camera path on that surface picks a point on a lamp and
//! searches the polished thing for the spot that mirrors one to the other, by
//! Newton steps on rays, so any shape will do.
//!
//! The search always starts at the same place, so whether it finds a spot
//! depends on the two points alone. What it finds is weighed against chance
//! bounces by its true density; what it does not find is left to them and to
//! light paths, as before. Nothing is lost, counted twice, or searched for long.

use crate::world::{leave, step, World};
use spectra::*;

/// Something polished to search. `worth` is how often that finds anything.
#[derive(Clone)]
pub(crate) struct Mirror {
    object: u32,
    around: Around,
    worth: f64,
}
/// A ball about a thing, and the half of its least width.
#[derive(Clone, Copy)]
struct Around {
    center: Vec3,
    radius: f64,
    inner: f64,
}

/// Most rays that one search may take, each at one shape only.
const RAYS: u32 = 48;
/// Shapes that searches find less in are not worth their time. Flat facets, mostly,
/// which show a lamp no smaller than it is.
const WORTH: f64 = 0.05;
/// Most things that are searched in one scene, the largest of them.
const MOST: usize = 64;
/// Searches are made this many times as often as a path would go to the mirror
/// by itself, always at most and at least so often. Less noise for more time.
const EAGER: f64 = 30.0;
const SHY: f64 = 0.05;
/// How far the mirrored ray may miss, in radians.
const CLOSE: f64 = 1e-8;

/// A lamp that a surface sees by way of a mirror.
pub struct Glint {
    pub value: Spectrum,
    pub pdf: f64,
    /** that a path which gets to the mirror is mirrored */
    pub chance: f64,
    /** to the mirror, and on to the lamp */
    pub shadows: [Ray; 2],
    pub lamp: u32,
    pub mirror: u32,
    /** that it was looked for at all */
    pub keep: f64,
}

/// Where a camera path stood when it left for a mirror, on what, the density of
/// its way over that mirror, and where it met it.
#[derive(Clone, Copy, Debug)]
pub struct Left {
    pub from: Vec3,
    pub own: u32,
    pub pdf: f64,
    pub mirror: (u32, Vec3),
}

const NONE: u32 = u32::MAX;

/// Two directions square to `d` and to each other.
fn beside(d: Vec3) -> [Vec3; 2] {
    let other = if d.x.abs() < 0.6 { vec3(1.0, 0.0, 0.0) } else { vec3(0.0, 1.0, 0.0) };
    let a = d.cross(other).normalized();
    [a, d.cross(a)]
}

struct Search<'a> {
    shape: &'a dyn Shape,
    from: Vec3,
    time: f64,
    left: u32,
}

impl Search<'_> {
    /// What lies that way, if it is the outside of the shape.
    fn look(&mut self, dir: Vec3) -> Option<Hit> {
        self.left = self.left.checked_sub(1)?;
        self.shape
            .hit(&Ray { origin: self.from, dir, t_max: f64::INFINITY, time: self.time })
            .filter(|h| dir.dot(h.ng) < 0.0 && dir.dot(h.ns) < 0.0)
    }
    /// How far the normal there is from the one that would mirror to `to`.
    fn off(&self, hit: &Hit, dir: Vec3, to: Vec3) -> Option<Vec3> {
        let on = (to - hit.p).normalized();
        let half = on - dir;
        (half.dot(half) > 1e-12).then(|| hit.ns - half.normalized())
    }
}

/// The way from `from` that `shape` mirrors to `to`. The same one or none each
/// time, where a shape has several.
fn search(m: &Around, shape: &dyn Shape, from: Vec3, to: Vec3, time: f64) -> Option<(Vec3, Hit)> {
    let mut s = Search { shape, from, time, left: RAYS };
    let away = m.center - from;
    // Its size as seen from here, for steps.
    let size = (m.radius / away.length()).min(1.0);
    // From afar, a round thing mirrors where its normal is half way between.
    let between = (from - m.center).normalized() + (to - m.center).normalized();
    let guess = (away + between.normalized() * m.inner).normalized();
    let mut dir = guess;
    let mut hit = match s.look(dir) {
        Some(h) => h,
        None => {
            dir = away.normalized();
            s.look(dir)?
        }
    };
    let mut off = s.off(&hit, dir, to)?;
    let (axes, across) = (beside(dir), beside(hit.ns));
    let flat = |o: Vec3| across.map(|a| o.dot(a));
    let e = size * 1e-6;
    // How the normal's error changes along each axis: measured once, then kept
    // up to date by what every step shows (Broyden's way).
    let mut slope = [[0.0; 2]; 2];
    for (i, axis) in axes.into_iter().enumerate() {
        let mut there = |e: f64| {
            let d = (dir + axis * e).normalized();
            let h = s.look(d)?;
            s.off(&h, d, to).map(|o| flat((o - off) / e))
        };
        let d = match there(e) {
            Some(d) => d,
            None => there(-e)?,
        };
        (slope[0][i], slope[1][i]) = (d[0], d[1]);
    }
    loop {
        let miss = off.length();
        if miss < CLOSE {
            let on = (to - hit.p).normalized();
            return (on.dot(hit.ng) > 0.0 && on.dot(hit.ns) > 0.0).then_some((dir, hit));
        }
        let [[a, b], [c, d]] = slope;
        let (det, [x, y]) = (a * d - b * c, flat(off));
        if det == 0.0 || !det.is_finite() {
            return None;
        }
        let (mut u, mut v) = ((b * y - d * x) / det, (c * x - a * y) / det);
        let far = (u * u + v * v).sqrt();
        if far > 0.5 * size {
            (u, v) = (u * 0.5 * size / far, v * 0.5 * size / far);
        }
        // Shorter until it is an improvement.
        loop {
            let next = (dir + axes[0] * u + axes[1] * v).normalized();
            if let Some(h) = s.look(next) {
                if let Some(o) = s.off(&h, next, to) {
                    let (now, d2) = (flat(o), u * u + v * v);
                    let wrong = [
                        now[0] - x - slope[0][0] * u - slope[0][1] * v,
                        now[1] - y - slope[1][0] * u - slope[1][1] * v,
                    ];
                    for (row, w) in slope.iter_mut().zip(wrong) {
                        row[0] += w * u / d2;
                        row[1] += w * v / d2;
                    }
                    if o.length() < miss {
                        (dir, hit, off) = (next, h, o);
                        break;
                    }
                }
            }
            if s.left == 0 {
                return None;
            }
            (u, v) = (u * 0.5, v * 0.5);
        }
    }
}

/// Square metres on the plane at `to` that one steradian at `from` covers.
fn spread(
    m: &Around,
    shape: &dyn Shape,
    from: Vec3,
    dir: Vec3,
    hit: &Hit,
    to: (Vec3, Vec3),
    time: f64,
) -> Option<f64> {
    let mut s = Search { shape, from, time, left: 4 };
    let e = 1e-5 * (m.radius / hit.t).min(1.0);
    let lands = |d: Vec3, h: &Hit| {
        let on = d - h.ns * (2.0 * d.dot(h.ns));
        let t = (to.0 - h.p).dot(to.1) / on.dot(to.1);
        (t > 0.0).then(|| h.p + on * t)
    };
    let here = lands(dir, hit)?;
    let mut side = |axis: Vec3| {
        let mut there = |e: f64| {
            let d = (dir + axis * e).normalized();
            s.look(d).and_then(|h| lands(d, &h)).map(|p| (p - here) / e)
        };
        there(e).or_else(|| there(-e))
    };
    let [a, b] = beside(dir);
    let area = side(a)?.cross(side(b)?).length();
    (area > 0.0 && area.is_finite()).then_some(area)
}

impl Left {
    /// What becomes of `left` where a path goes on from `hit` with density
    /// `pdf`; `glints` if it looked for some there.
    #[allow(clippy::too_many_arguments)]
    pub fn next(
        left: Option<Left>,
        glints: bool,
        (hit, object): (&Hit, u32),
        material: &dyn Material,
        wo: Vec3,
        dir: Vec3,
        pdf: Option<f64>,
        l: &Wavelengths,
    ) -> Option<Left> {
        match (left, pdf) {
            (_, Some(pdf)) => {
                glints.then(|| Left { from: hit.p, own: object, pdf, mirror: (NONE, hit.p) })
            }
            // Straight on to a mirror's outside, and off it.
            (Some(g), None)
                if g.mirror.0 == NONE && wo.dot(hit.ng) > 0.0 && dir.dot(hit.ng) > 0.0 =>
            {
                material.mirror(hit, wo, l).map(|m| Left {
                    pdf: g.pdf * m.1,
                    mirror: (object, hit.p),
                    ..g
                })
            }
            _ => None,
        }
    }
    /// The part of a lamp's light that is this path's to bring, if `glint`
    /// finds it too.
    pub fn share(&self, world: &World, lamp: (u32, Vec3, Vec3), time: f64) -> Option<f64> {
        if self.mirror.0 == NONE {
            return None;
        }
        let theirs = world.glint_pdf(self.from, self.own, self.mirror, lamp, time);
        (theirs > 0.0).then(|| crate::split::power(self.pdf, theirs))
    }
}

impl World {
    pub(crate) fn find_mirrors(objects: &[crate::Object]) -> Vec<Mirror> {
        let mut some: Vec<_> = objects
            .iter()
            .enumerate()
            .filter(|(_, o)| o.material.is_delta())
            .filter_map(|(i, o)| {
                let b = o.shape.bounds()?;
                let half = (b.max - b.min) * 0.5;
                Some((
                    i,
                    o,
                    Around {
                        center: b.center(),
                        radius: half.length(),
                        inner: half.to_array().into_iter().fold(f64::INFINITY, f64::min),
                    },
                ))
            })
            .filter(|m| m.2.radius > 0.0)
            .collect();
        some.sort_by(|a, b| b.2.radius.total_cmp(&a.2.radius));
        some.into_iter()
            .take(MOST)
            .filter_map(|(i, o, around)| {
                // Of light that arrives and leaves in random directions, how much is found?
                const N: u32 = 64;
                let found = (0..N)
                    .filter(|&k| {
                        let mut rng = Rng::stratified(0, 0, 2, k);
                        let mut anywhere = || {
                            let [u, v] = rng.pair();
                            let (z, phi) = (1.0 - 2.0 * u, std::f64::consts::TAU * v);
                            let r = (1.0 - z * z).max(0.0).sqrt();
                            around.center
                                + vec3(r * phi.cos(), r * phi.sin(), z) * (around.radius * 4.0)
                        };
                        let (from, to) = (anywhere(), anywhere());
                        search(&around, &*o.shape, from, to, 0.0).is_some_and(|(dir, h)| {
                            o.material.mirror(&h, -dir, &Wavelengths::sample(0.5)).is_some()
                        })
                    })
                    .count();
                let worth = found as f64 / N as f64;
                (worth >= WORTH).then_some(Mirror { object: i as u32, around, worth })
            })
            .collect()
    }

    /// Leaves glints to chance, as a check on `glint`.
    pub fn forget_mirrors(&mut self) {
        self.mirrors.clear();
    }
    /// The same world, where only some of these objects are searched.
    pub fn with_mirrors(&self, keep: impl Fn(u32) -> bool) -> World {
        let mut w = self.clone();
        w.mirrors.retain(|m| keep(m.object));
        w
    }
    /// How often a search finds a way over each of these objects.
    pub fn mirrors(&self) -> impl Iterator<Item = (u32, f64)> + '_ {
        self.mirrors.iter().map(|m| (m.object, m.worth))
    }

    /// Whether `glint` may find anything in this world.
    pub fn has_glints(&self) -> bool {
        !self.mirrors.is_empty() && self.light_count() > 0
    }

    fn pull(m: &Mirror, p: Vec3) -> f64 {
        let (d, r2) = (m.around.center - p, m.around.radius.powi(2));
        m.worth * r2 / d.dot(d).max(r2)
    }

    /// How likely a path that leaves `at` is to meet the mirror, or more: as if
    /// all of it lay where the surface looks hardest.
    fn worth(&self, at: &Hit, own: u32, wo: Vec3, m: &Around, l: &Wavelengths) -> f64 {
        let away = m.center - at.p;
        let d2 = away.dot(away);
        let (sin2, axis) = ((m.radius * m.radius / d2).min(1.0), away / d2.sqrt());
        if sin2 >= 1.0 {
            return 1.0;
        }
        let cos = (1.0 - sin2).sqrt();
        // Straight through, or mirrored, or as near to that as the ball gets.
        let ahead = if axis.dot(at.ng) * wo.dot(at.ng) < 0.0 {
            -wo
        } else {
            at.ns * (2.0 * wo.dot(at.ns)) - wo
        };
        let side = ahead - axis * ahead.dot(axis);
        let to = if ahead.dot(axis) >= cos {
            ahead
        } else {
            axis * cos + side.normalized() * sin2.sqrt()
        };
        self.objects[own as usize].material.eval(at, wo, to, &l.hero_only()).1
            * std::f64::consts::TAU
            * (1.0 - cos)
    }

    /// A lamp in a mirror as `at` sees it, on the side of `wo` or through. The value lacks what the surface
    /// there does with it; whether the way is clear is the caller's to check.
    pub fn glint(
        &self,
        at: &Hit,
        own: u32,
        wo: Vec3,
        time: f64,
        l: &Wavelengths,
        rng: &mut Rng,
    ) -> Option<Glint> {
        let (u, luck) = ([rng.f64(), rng.f64()], rng.f64());
        let others = || self.mirrors.iter().filter(|m| m.object != own);
        let total: f64 = others().map(|m| Self::pull(m, at.p)).sum();
        let mut left = u[0] * total;
        let mirror = others().find(|m| {
            left -= Self::pull(m, at.p);
            left < 0.0
        })?;
        let keep = (self.worth(at, own, wo, &mirror.around, l) * EAGER).clamp(SHY, 1.0);
        if luck >= keep {
            return None;
        }
        let (lamp, chance) = self.choose_light(mirror.around.center, u[1])?;
        let object = &self.objects[lamp as usize];
        let (dir, pdf) = object.shape.sample(mirror.around.center, time, rng)?;
        let to = object.shape.hit(&Ray {
            origin: mirror.around.center,
            dir,
            t_max: f64::INFINITY,
            time,
        })?;
        let polished = &self.objects[mirror.object as usize];
        let (way, spot) = search(&mirror.around, &*polished.shape, at.p, to.p, time)?;
        let area = spread(&mirror.around, &*polished.shape, at.p, way, &spot, (to.p, to.ng), time)?;
        let (shine, mirrored) = polished.material.mirror(&spot, -way, l)?;
        let gap = to.p - spot.p;
        let on = gap.normalized();
        let light = object.material.emitted(&to, -on, l);
        // Aimed anew from where they start, a step off the surface: near its rim a
        // ball would otherwise stand in its own way.
        let between = |a: &Hit, b: Vec3| {
            let r = leave(a, b - a.p, time);
            let gap = b - r.origin;
            let d = gap.length();
            Ray { dir: gap / d, t_max: d * (1.0 - 1e-9) - step(b), ..r }
        };
        let pdf = Self::pull(mirror, at.p) / total * chance * pdf * dir.dot(to.ng).abs()
            / (to.t * to.t)
            * area;
        (light != Spectrum::ZERO && pdf > 0.0 && pdf.is_finite()).then(|| Glint {
            value: shine * light * (1.0 / keep),
            pdf,
            chance: mirrored,
            lamp,
            mirror: mirror.object,
            keep,
            shadows: [between(at, spot.p), between(&spot, to.p)],
        })
    }

    /// Density per steradian with which `glint` finds the way from `from` by
    /// `mirror`, there, to this point on a lamp. Zero if it never does.
    pub fn glint_pdf(
        &self,
        from: Vec3,
        own: u32,
        mirror: (u32, Vec3),
        lamp: (u32, Vec3, Vec3),
        time: f64,
    ) -> f64 {
        let Some(m) = self.mirrors.iter().find(|m| m.object == mirror.0 && m.object != own) else {
            return 0.0;
        };
        let way = lamp.1 - m.around.center;
        let d2 = way.dot(way);
        let dir = way / d2.sqrt();
        let shape = &*self.objects[lamp.0 as usize].shape;
        let pdf = shape.pdf(m.around.center, dir, time);
        let chance = self.light_chance(lamp.0, m.around.center);
        if !(pdf * chance > 0.0) {
            return 0.0;
        }
        // The far side of a lamp is never picked.
        let near = shape
            .hit(&Ray { origin: m.around.center, dir, t_max: f64::INFINITY, time })
            .is_some_and(|h| (h.t - d2.sqrt()).abs() < 1e-5 * d2.sqrt());
        if !near {
            return 0.0;
        }
        let shape = &*self.objects[m.object as usize].shape;
        let Some((way, spot)) = search(&m.around, shape, from, lamp.1, time) else { return 0.0 };
        if (spot.p - mirror.1).length() > 1e-3 * m.around.radius {
            return 0.0;
        }
        let Some(area) = spread(&m.around, shape, from, way, &spot, (lamp.1, lamp.2), time) else {
            return 0.0;
        };
        let total: f64 =
            self.mirrors.iter().filter(|m| m.object != own).map(|m| Self::pull(m, from)).sum();
        Self::pull(m, from) / total * chance * pdf * dir.dot(lamp.2).abs() / d2 * area
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A shape that counts who looks at it.
    struct Counted(crate::Sphere, AtomicU32);
    impl Shape for Counted {
        fn bounds(&self) -> Option<Aabb> {
            self.0.bounds()
        }
        fn hit(&self, ray: &Ray) -> Option<Hit> {
            self.1.fetch_add(1, Ordering::Relaxed);
            self.0.hit(ray)
        }
    }

    /// On a ball the way there is known to lie in one plane, with equal angles,
    /// and how light spreads after it from the ball's curvature.
    #[test]
    fn a_ball_by_the_book() {
        let r = 0.3;
        let ball =
            Counted(crate::Sphere { center: vec3(0.0, 0.0, 0.0), radius: r }, AtomicU32::new(0));
        let around = Around { center: vec3(0.0, 0.0, 0.0), radius: r * 3f64.sqrt(), inner: r };
        const N: u32 = 4000;
        let (mut hidden, mut missed, mut rays) = (0, 0, 0);
        for k in 0..N {
            let mut rng = Rng::stratified(1, 0, 0, k);
            let mut anywhere = || {
                let [u, v] = rng.pair();
                let (z, a) = (2.0 * u - 1.0, std::f64::consts::TAU * v);
                let s = (1.0 - z * z).sqrt();
                vec3(s * a.cos(), s * a.sin(), z) * (r * (1.05 + 10.0 * rng.f64()))
            };
            let (from, to) = (anywhere(), anywhere());
            let way = to - from;
            let near = from - way * (from.dot(way) / way.dot(way)).clamp(-1.0, 0.0);
            // No light gets to the far side off the ball, and little past the rim.
            let clear = near.length() / r;
            if clear < 1.0 {
                assert!(search(&around, &ball, from, to, 0.0).is_none());
                hidden += 1;
                continue;
            }
            let before = ball.1.load(Ordering::Relaxed);
            let Some((dir, hit)) = search(&around, &ball, from, to, 0.0) else {
                missed += 1;
                assert!(clear < 1.1, "nothing between {from:?} and {to:?}");
                continue;
            };
            rays += ball.1.load(Ordering::Relaxed) - before;
            let on = (to - hit.p).normalized();
            assert!((on - (dir - hit.ng * (2.0 * dir.dot(hit.ng)))).length() < 1e-6);
            // Across the plane of both and in it (Coddington's equations).
            let (cos, a, b) = (-dir.dot(hit.ng), hit.t, (to - hit.p).length());
            let book = (a + b + 2.0 * a * b * cos / r) * (a + b + 2.0 * a * b / (r * cos));
            let area = spread(&around, &ball, from, dir, &hit, (to, on), 0.0).unwrap();
            // Close to the rim nothing is straight over the width of a step.
            assert!(
                (area / book - 1.0).abs() < 1e-3 / (cos * cos),
                "{area} against {book} at a cosine of {cos}"
            );
        }
        let found = N - hidden - missed;
        let each = rays as f64 / found as f64;
        println!("{found} found, {missed} missed, {each:.1} rays for each");
        assert!(each < 12.0 && missed * 50 < found);
    }
}
