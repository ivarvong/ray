//! Ground of any size and fineness: a height over a piece of a plane or of a
//! ball. No triangles are made, ever. A ray asks for stretches of the ground
//! under it, long ones while it is far above and short ones as it gets near,
//! and each answer holds for all of the stretch (`Height::over`). Where that
//! rules a hit out the ray moves on, and where the ray can only cross once its
//! two ends say whether it does.
//!
//! So nothing can crack: there are no pieces that would have to fit, only one
//! smooth function, the same for every ray. A ray that starts above and ends
//! below has a hit, whatever its steps were.
//!
//! Ground that says which squares suit it gets a `Cover`, which leaves only the
//! few places where a ray comes near. There one look (`Local::look`) tells how
//! far it can go from where it is, and so how long the next step may be.

use crate::cover::Cover;
use crate::ground::{Ask, Gap, Height, Look, Over as Ground, Passing, Spot};
use spectra::{vec3, Aabb, Hit, Ray, Shape, Vec3};
use std::sync::Arc;

/// Facing +z, its (u, v) = (0, 0) at the origin. On a ball of `radius`, whose
/// middle is as far below, (u, v) is where a line from the middle meets the
/// plane that touches it at the origin, and heights go out from the middle.
/// Its edges are open, as a `Quad`'s are.
#[derive(Clone)]
pub struct Relief {
    ground: Arc<dyn Height>,
    low: [f64; 2],
    high: [f64; 2],
    radius: Option<f64>,
    /** lowest and highest */
    heights: [f64; 2],
    bounds: Aabb,
    /** which ground is worth a look */
    cover: Option<Arc<Cover>>,
}

/// A ray over the ground at one time: how high, how fast that grows, and where over it.
struct Here {
    up: f64,
    climb: f64,
    at: [f64; 2],
    way: [f64; 2],
    /** how fast `climb` and, for each of itself, `way` can change at most */
    bend: [f64; 2],
}

/// How high a point is, not above the ground but as the ground's own heights go, and its (u, v).
#[inline]
pub fn over(p: Vec3, radius: Option<f64>) -> (f64, [f64; 2]) {
    let Some(r) = radius else { return (p.z, [p.x, p.y]) };
    let z = p.z + r;
    let len = (p.x * p.x + p.y * p.y + z * z).sqrt();
    // The difference of two long lengths, without the loss.
    ((p.x * p.x + p.y * p.y + p.z * (p.z + 2.0 * r)) / (len + r), [r * p.x / z, r * p.y / z])
}

impl Relief {
    /// The ground from `low` to `high`, each (u, v). `None` if that is empty or not finite.
    pub fn new(
        ground: Arc<dyn Height>,
        low: [f64; 2],
        high: [f64; 2],
        radius: Option<f64>,
    ) -> Option<Relief> {
        let size = [high[0] - low[0], high[1] - low[1]];
        if !size.iter().all(|s| *s > 0.0 && s.is_finite())
            || radius.is_some_and(|r| !(r > 0.0 && r.is_finite()))
        {
            return None;
        }
        // Asked for in pieces, limits come out closer.
        const N: usize = 16;
        let half = size.map(|s| 0.5 * s / N as f64);
        let mut heights = [f64::INFINITY, f64::NEG_INFINITY];
        for k in 0..N * N {
            let (i, j) = ((k % N) as f64, (k / N) as f64);
            let (l, h) = ground.range(Spot {
                u: low[0] + (2.0 * i + 1.0) * half[0],
                v: low[1] + (2.0 * j + 1.0) * half[1],
                a: half[0] * (1.0 + 1e-9),
                b: half[1] * (1.0 + 1e-9),
            });
            heights = [heights[0].min(l), heights[1].max(h)];
        }
        let most = heights[0].abs().max(heights[1].abs());
        let pad = 1e-9 * (1.0 + most);
        let heights = [heights[0] - pad, heights[1] + pad];
        if !most.is_finite() || radius.is_some_and(|r| r + heights[0] <= 0.0) {
            return None;
        }
        let bounds = match radius {
            None => Aabb {
                min: vec3(low[0], low[1], heights[0]),
                max: vec3(high[0], high[1], heights[1]),
            },
            Some(r) => {
                let far = |k: usize| low[k].abs().max(high[k].abs());
                let near = |k: usize| {
                    if low[k] <= 0.0 && high[k] >= 0.0 {
                        0.0
                    } else {
                        low[k].abs().min(high[k].abs())
                    }
                };
                // Out along x the farther the bigger u and the smaller v; the other way round for the nearest.
                let side = |x: f64, k: usize, out: bool| {
                    let v = if out { near(1 - k) } else { far(1 - k) };
                    (r + heights[usize::from(out)]) * x / (x * x + v * v + r * r).sqrt()
                };
                let up = |u: f64, v: f64, h: f64| (r + h) * r / (u * u + v * v + r * r).sqrt() - r;
                let (a, b) = (
                    [0, 1].map(|k| side(low[k], k, low[k] < 0.0)),
                    [0, 1].map(|k| side(high[k], k, high[k] > 0.0)),
                );
                Aabb {
                    min: vec3(a[0], a[1], up(far(0), far(1), heights[0])),
                    max: vec3(b[0], b[1], up(near(0), near(1), heights[1])),
                }
            }
        };
        let far = bounds
            .min
            .abs()
            .max(bounds.max.abs())
            .to_array()
            .into_iter()
            .fold(radius.unwrap_or(0.0), f64::max);
        let pad = vec3(1.0, 1.0, 1.0) * (1e-12 * (1.0 + far));
        let cover = Cover::new(&*ground, low, high, radius).map(Arc::new);
        Some(Relief {
            ground,
            low,
            high,
            radius,
            heights,
            cover,
            bounds: Aabb { min: bounds.min - pad, max: bounds.max + pad },
        })
    }

    #[inline]
    fn place(&self, p: Vec3) -> (f64, [f64; 2]) {
        over(p, self.radius)
    }
    /// The point of the ground at (u, v).
    pub fn point(&self, u: f64, v: f64) -> Vec3 {
        let h = self.ground.at(u, v)[0];
        let Some(r) = self.radius else { return vec3(u, v, h) };
        let s = u * u + v * v;
        let len = (s + r * r).sqrt();
        let k = (r + h) / len;
        // z = (r + h)·r / len − r, the same way.
        vec3(u * k, v * k, (h * r - r * s / (len + r)) / len)
    }

    /// Height of a point above the ground, and how fast that grows in each direction.
    fn above(&self, p: Vec3) -> (f64, Vec3) {
        let (up, [u, v]) = self.place(p);
        let [h, du, dv] = self.ground.at(u, v);
        let Some(r) = self.radius else { return (up - h, vec3(-du, -dv, 1.0)) };
        let q = vec3(p.x, p.y, p.z + r);
        let k = r / q.z;
        (up - h, q / q.length() - vec3(du * k, dv * k, -(du * u + dv * v) / q.z))
    }

    #[inline]
    fn ray(&self, ray: &Ray, t: f64, half: f64) -> Here {
        let p = ray.at(t);
        let d = ray.dir;
        let (up, at) = self.place(p);
        let Some(r) = self.radius else {
            return Here { up, climb: d.z, at, way: [d.x, d.y], bend: [0.0; 2] };
        };
        let q = vec3(p.x, p.y, p.z + r);
        let len = q.length();
        let speed = d.length();
        let (nearest, lowest) = (len - half * speed, q.z - half * d.z.abs());
        let k = r / q.z;
        let bend = if nearest > 0.0 && lowest > 0.0 {
            let most = q.z / lowest;
            [speed * speed / nearest, 2.0 * d.z.abs() / lowest * most * most]
        } else {
            [1e30; 2]
        };
        Here {
            up,
            climb: q.dot(d) / len,
            at,
            way: [k * (d.x - d.z * p.x / q.z), k * (d.y - d.z * p.y / q.z)],
            bend,
        }
    }

    /// The part of a ray that is over the ground and no higher than it gets.
    fn clip(&self, ray: &Ray) -> Option<(f64, f64)> {
        let (o, d) = (ray.origin, ray.dir);
        let (mut a, mut b) = (0.0f64, ray.t_max);
        // Keeps where c + k·t is not below zero.
        let mut keep = |c: f64, k: f64| {
            if k > 0.0 {
                a = a.max(-c / k);
            } else if k < 0.0 {
                b = b.min(-c / k);
            } else if c < 0.0 {
                b = -1.0;
            }
        };
        match self.radius {
            None => {
                keep(o.z - self.heights[0], d.z);
                keep(self.heights[1] - o.z, -d.z);
                for (x, k, i) in [(o.x, d.x, 0), (o.y, d.y, 1)] {
                    keep(x - self.low[i], k);
                    keep(self.high[i] - x, -k);
                }
            }
            Some(r) => {
                for (x, k, i) in [(o.x, d.x, 0), (o.y, d.y, 1)] {
                    let (l, h) = (self.low[i] / r, self.high[i] / r);
                    keep(x - l * (o.z + r), k - l * d.z);
                    keep(h * (o.z + r) - x, h * d.z - k);
                }
                let top = self.heights[1];
                let dd = d.dot(d);
                let half = -(o.x * d.x + o.y * d.y + (o.z + r) * d.z) / dd;
                // From the nearest point to the middle, as `Sphere` does it.
                let c =
                    (o.x * o.x + o.y * o.y + o.z * (o.z + 2.0 * r) - top * (top + 2.0 * r)) / dd;
                let disc = half * half - c;
                if disc < 0.0 {
                    return None;
                }
                let far = half + disc.sqrt().copysign(half);
                let (t0, t1) =
                    if far == 0.0 { (0.0, 0.0) } else { (far.min(c / far), far.max(c / far)) };
                a = a.max(t0);
                b = b.min(t1);
            }
        }
        (a < b && b.is_finite()).then_some((a, b))
    }

    /// Bytes that it takes to know where the ground is worth a look.
    pub fn bytes(&self) -> usize {
        self.cover.as_ref().map_or(0, |c| c.bytes())
    }

    /// Where the ray first meets the ground. With `any`, some time after which it has.
    fn meet(&self, ray: &Ray, any: bool) -> Option<f64> {
        let (start, end) = self.clip(ray)?;
        let far =
            ray.at(start).abs().max(ray.at(end).abs()).to_array().into_iter().fold(0.0, f64::max);
        // A dip into the ground less deep than this is let go: a hundredth of the step off a surface.
        let small = 1e-11 * (1.0 + far);
        let Some(cover) = &self.cover else {
            return self.walk(ray, [start, end], far, small, &mut None, any);
        };
        // Which side the ray is on. To know if it changes, any place on the other will do.
        let mut side = any.then(|| self.above(ray.at(start)).0 >= 0.0);
        cover.follow(ray.origin, ray.dir, [start, end], far, side, &mut |(a, b, sure)| {
            if sure.is_some() {
                if any && side != sure {
                    return Some(b);
                }
                side = sure;
                return None;
            }
            let half = 0.5 * (b - a);
            let (from, mid, to) =
                (self.ray(ray, a, 0.0).at, self.ray(ray, a + half, half), self.ray(ray, b, 0.0).at);
            let wide = |k: usize| 0.5 * (from[k] - to[k]).abs() + 1e-14 * far;
            // Over a ball, where the ray is does not grow evenly with time.
            let turn = 1.0 + 2.0 * mid.bend[1] * half * (1.0 + 2.0 * mid.bend[1] * half);
            match self.ground.local(Spot {
                u: 0.5 * (from[0] + to[0]),
                v: 0.5 * (from[1] + to[1]),
                a: wide(0),
                b: wide(1),
            }) {
                Some(l) if turn < 1.5 => {
                    let look = |t: f64, above: bool, ask: Ask| {
                        let Here { up, climb, at, way, .. } = self.ray(ray, t, 0.0);
                        let bend = mid.bend[0]
                            + cover.steep * (way[0].abs() + way[1].abs()) * mid.bend[1] * turn;
                        l.look(
                            &Passing {
                                up,
                                climb,
                                at,
                                way,
                                bend,
                                turn,
                                round: 1e-14 * (far + up.abs()),
                                above,
                            },
                            ask,
                        )
                    };
                    near(look, [a, b], small, &mut side, any)
                }
                _ => self.walk(ray, [a, b], far, small, &mut side, any),
            }
        })
    }

    /// The same from `t` to `end`, step by step, from the `side` that it is on.
    /// Each stretch is as long as `Height::over` can rule out all of it.
    fn walk(
        &self,
        ray: &Ray,
        [mut t, end]: [f64; 2],
        far: f64,
        small: f64,
        side: &mut Option<bool>,
        any: bool,
    ) -> Option<f64> {
        let above = |t: f64| self.above(ray.at(t)).0 >= 0.0;
        let (mut len, mut clear) = (end - t, 0.0);
        while t < end {
            let next = if t + len < end { t + len } else { end };
            let half = 0.5 * (next - t);
            let r = self.ray(ray, t + half, half);
            // Over a ball, where the ray is does not grow evenly with time.
            let turn = r.way.map(|w| w.abs() * r.bend[1] * half);
            let spot = Spot {
                u: r.at[0],
                v: r.at[1],
                a: (r.way[0].abs() + 0.5 * turn[0]) * half,
                b: (r.way[1].abs() + 0.5 * turn[1]) * half,
            };
            let round = 1e-14 * (far + r.up.abs());
            let way = [r.way[0].abs() + turn[0], r.way[1].abs() + turn[1]];
            // How far above the middle of the stretch is, how far off that can be
            // at either end, how fast it grows and how far off that can be.
            let judge = |g: &Ground, rest: [f64; 2]| {
                let rate = r.climb - g.s[0] * r.way[0] - g.s[1] * r.way[1];
                let err = g.err
                    + rest[0]
                    + 0.5
                        * half
                        * (r.bend[0] * half + g.s[0].abs() * turn[0] + g.s[1].abs() * turn[1])
                    + round;
                let wobble = (0..2)
                    .map(|k| (g.tilt[k] + rest[1]) * way[k] + g.s[k].abs() * turn[k])
                    .sum::<f64>()
                    + r.bend[0] * half;
                (r.up - g.h, err, rate, wobble)
            };
            let g = self.ground.over(spot, &|g, rest| {
                let (gap, err, rate, wobble) = judge(g, rest);
                let (gap, rate) = (gap.abs(), rate.abs());
                // Clear of it, sure to cross once, or lost, whatever the rest does.
                gap > rate * half + err
                    || rate > wobble
                    || (gap + 2.0 * rest[0] < err
                        && rate + (way[0] + way[1]) * rest[1] * 2.0 < wobble)
            });
            let (gap, err, rate, wobble) = judge(&g, [0.0; 2]);
            let left = gap.abs() - rate.abs() * half - err;
            if left > 0.0 {
                let above = gap > 0.0;
                *side = Some(above);
                clear = gap.abs() + if above { rate } else { -rate } * half;
                // What the ground can do grows with the square of the stretch.
                len *= (0.7 * (clear / err).sqrt()).clamp(1.4, 8.0);
                t = next;
                continue;
            }
            if rate.abs() > wobble || err < small || half < 1e-15 * (1.0 + t) {
                let (from, to) = (side.unwrap_or_else(|| above(t)), above(next));
                if from != to {
                    return Some(if any {
                        next
                    } else {
                        cross([t, next], t + half, from, |t| {
                            let (size, grows) = self.above(ray.at(t));
                            Gap {
                                size,
                                grows: grows.dot(ray.dir),
                                bent: 0.0,
                                off: f64::INFINITY,
                                jerk: 0.0,
                                bend: 0.0,
                            }
                        })
                    });
                }
                (*side, clear) = (Some(to), 0.0);
                len *= 2.0;
                t = next;
                continue;
            }
            len = 2.0 * half * (0.7 * (clear / err).sqrt()).clamp(0.2, 0.5);
        }
        None
    }

    pub fn surface(&self, ray: &Ray, t: f64) -> Hit {
        let p = ray.at(t);
        let (gap, grows) = self.above(p);
        let up = self.radius.map_or(vec3(0.0, 0.0, 1.0), |r| vec3(p.x, p.y, p.z + r).normalized());
        let (_, [u, v]) = self.place(p);
        let n = grows.normalized();
        // The last few bits onto the ground, as other shapes do it.
        Hit {
            t,
            p: p - up * gap,
            ng: n,
            ns: n,
            uv: [
                (u - self.low[0]) / (self.high[0] - self.low[0]),
                (v - self.low[1]) / (self.high[1] - self.low[1]),
            ],
            time: ray.time,
        }
    }
}

/// From `t` to `end`, each step as long as a look from where it starts says that there can be no hit.
fn near(
    look: impl Fn(f64, bool, Ask) -> Look,
    [mut t, end]: [f64; 2],
    small: f64,
    side: &mut Option<bool>,
    any: bool,
) -> Option<f64> {
    let gap = |t: f64| look(t, true, Ask::All).gap;
    let mut above = side.unwrap_or(true);
    let (mut last, mut about) = (t, 0.125 * (end - t));
    if any && side.is_some() && look(end, above, Ask::Side).gap.size < 0.0 {
        return Some(end);
    }
    loop {
        let mut l = look(t, above, Ask::Way(about));
        if l.all && l.gap.size < 0.0 {
            if side.is_some() {
                return Some(if any { t } else { cross([last, t], t + l.gap.root(), above, gap) });
            }
            above = !above;
            l = look(t, above, Ask::Way(about));
        }
        *side = Some(above);
        if t + l.clear >= end {
            return None;
        }
        if let Some(s) = l.met.filter(|s| t + s <= end) {
            return Some(if any { t } else { cross([t, t + s], t + l.gap.root(), above, gap) });
        }
        // A dip into the ground of less than `small` is let go.
        let least = (2.0 * small / l.gap.bend).sqrt().max(1e-15 * (1.0 + t));
        (last, about) = (t, l.clear.max(least));
        t = (t + about).min(end);
    }
}

/// Where a gap that is above nothing at `a`, or below it unless `from`, and on the other side at `b`, is nothing.
fn cross([mut a, mut b]: [f64; 2], guess: f64, from: bool, gap: impl Fn(f64) -> Gap) -> f64 {
    let mut t = if guess > a && guess < b { guess } else { 0.5 * (a + b) };
    for _ in 0..100 {
        let g = gap(t);
        if (g.size >= 0.0) == from {
            a = t
        } else {
            b = t
        }
        // Newton's step, bent as the gap is, while it stays inside, half way when it does not.
        let step = g.root();
        let next = t + step;
        let inside = next > a && next < b;
        let next = if inside { next } else { 0.5 * (a + b) };
        let done = (next - t).abs() <= 4e-16 * next
            || !(next > a && next < b)
            || inside && g.doubt(step) <= 1e-16 * (1.0 + t);
        t = next;
        if done {
            break;
        }
    }
    t
}

impl Shape for Relief {
    fn bounds(&self) -> Option<Aabb> {
        Some(self.bounds)
    }
    fn hit(&self, ray: &Ray) -> Option<Hit> {
        self.meet(ray, false).filter(|t| *t > 0.0).map(|t| self.surface(ray, t))
    }
    fn occludes(&self, ray: &Ray) -> bool {
        self.meet(ray, true).is_some()
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}
