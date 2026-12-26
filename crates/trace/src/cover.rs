//! A lid and a floor for ground, square in square: each square has a plane that
//! the ground in it keeps to within so much. A ray goes down only into squares
//! where it comes that close, in the order it meets them, so it learns from a
//! handful of numbers what `Height::over` would take many questions to say.
//! Planes are over x and y, also on a ball, and so along a ray all is linear.

use crate::ground::{Height, Over, Spot};
use spectra::Vec3;

pub(crate) struct Cover {
    quads: Vec<Quad>,
    mid: [f64; 2],
    half: f64,
    radius: Option<f64>,
    /** no slope is steeper */
    pub(crate) steep: f64,
}

/// Four quarters of a square, by 1 for the upper u and 2 for the upper v.
type Quad = [Quarter; 4];
/// How far a quarter's plane is, at its middle, from the plane of the whole, its slope,
/// how far the ground can be from it, and the `Quad` of its own quarters, 0 for none.
#[derive(Clone, Copy)]
struct Quarter {
    up: f32,
    s: [f32; 2],
    err: f32,
    kid: u32,
}

/// A square: its middle, half its side, and a plane by its height there.
#[derive(Clone, Copy)]
struct Square {
    mid: [f64; 2],
    half: f64,
    h: f64,
    s: [f64; 2],
}

/// The ground of a square: that plane, how far off it is, and which x and y it takes up.
#[derive(Clone, Copy)]
struct Patch {
    h: f64,
    s: [f64; 2],
    err: f64,
    at: [f64; 2],
    wide: [f64; 2],
}

/// What is known of a ray for all squares: 1/w is what turns x and y into u and v, w as `w[0]` + `w[1]`·t.
struct Line {
    o: Vec3,
    d: Vec3,
    w: [f64; 2],
    slack: f64,
    side: Option<bool>,
}

/// Parts of a ray in squares, first to last: from, to, whether it is above the ground there if that is sure.
pub(crate) type Part = (f64, f64, Option<bool>);

impl Quarter {
    const BLANK: Quarter = Quarter { up: 0.0, s: [0.0; 2], err: f32::INFINITY, kid: 0 };
    /// The same arithmetic for those who make it and those who read it.
    #[inline(always)]
    fn square(&self, of: &Square, k: usize) -> Square {
        let q = 0.5 * of.half;
        let (x, y) = (if k & 1 == 0 { -q } else { q }, if k & 2 == 0 { -q } else { q });
        Square {
            mid: [of.mid[0] + x, of.mid[1] + y],
            half: q,
            h: of.h + of.s[0] * x + of.s[1] * y + self.up as f64,
            s: self.s.map(f64::from),
        }
    }
}

impl Patch {
    const UNKNOWN: Patch =
        Patch { h: 0.0, s: [0.0; 2], err: f64::INFINITY, at: [0.0; 2], wide: [f64::INFINITY; 2] };
    fn new(o: &Over, r: Spot, radius: Option<f64>) -> Patch {
        let Some(ball) = radius else {
            return Patch { h: o.h, s: o.s, err: o.err, at: [r.u, r.v], wide: [r.a, r.b] };
        };
        let (reach, across) = (o.reach(r), (r.a * r.a + r.b * r.b).sqrt());
        let len = (r.u * r.u + r.v * r.v + ball * ball).sqrt();
        let (n, out) = ([r.u / len, r.v / len, ball / len], ball + o.h);
        // How the point moves as u and v grow.
        let along = |k: usize| {
            let d = o.s[k] - out * n[k] / len;
            let mut g = n.map(|n| n * d);
            g[k] += out / len;
            g
        };
        let (a, b) = (along(0), along(1));
        let det = a[0] * b[1] - a[1] * b[0];
        if !(det > 0.0 && o.h.abs() + reach < 0.5 * ball) {
            return Patch::UNKNOWN;
        }
        let s = [(a[2] * b[1] - b[2] * a[1]) / det, (b[2] * a[0] - a[2] * b[0]) / det];
        let at = [out * n[0], out * n[1]];
        let z = (o.h * ball - ball * (r.u * r.u + r.v * r.v) / (len + ball)) / len;
        // The way out from the middle turns by at most 1/ball for each metre and that by 1.2/ball²,
        // so this is how far a plane over u and v bends away from one over x and y.
        let tall = (1.0 + s[0] * s[0] + s[1] * s[1]).sqrt();
        let bend = tall
            * (1.2 * (ball + o.h.abs() + reach) / (ball * ball)
                + 2.0 * (o.s[0].abs() + o.s[1].abs()) / ball);
        let err = 0.5 * across * across * bend
            + o.err * ((n[2] - s[0] * n[0] - s[1] * n[1]).abs() + tall * across / ball);
        let (u, v, far) =
            ((r.u.abs() + r.a) / ball, (r.v.abs() + r.b) / ball, 1.0 + (o.h.abs() + reach) / ball);
        let wide = [far * (r.a + r.b * u * v) + reach * u, far * (r.b + r.a * u * v) + reach * v];
        Patch {
            h: z - s[0] * (at[0] - r.u) - s[1] * (at[1] - r.v),
            s,
            err: err * (1.0 + 1e-9) + 1e-15 * len,
            at,
            wide,
        }
    }
    /// One plane for four.
    fn merge(of: &[(Patch, Square); 4], mid: [f64; 2], half: f64) -> Patch {
        if !of.iter().all(|p| p.0.err.is_finite()) {
            return Patch::UNKNOWN;
        }
        let slope = |a: usize, b: usize, k: usize| {
            let (over, mean) = (
                (of[a].0.h - of[0].0.h + of[3].0.h - of[b].0.h) / (2.0 * half),
                0.25 * of.iter().map(|p| p.0.s[k]).sum::<f64>(),
            );
            [over, 0.5 * (over + mean), mean]
        };
        let (su, sv) = (slope(1, 2, 0), slope(2, 1, 1));
        let ends = |k: usize| {
            of.iter().fold([f64::INFINITY, f64::NEG_INFINITY], |[l, h], (p, _)| {
                [l.min(p.at[k] - p.wide[k]), h.max(p.at[k] + p.wide[k])]
            })
        };
        let (x, y) = (ends(0), ends(1));
        let (at, wide) = (
            [0.5 * (x[0] + x[1]), 0.5 * (y[0] + y[1])],
            [0.5 * (x[1] - x[0]), 0.5 * (y[1] - y[0])],
        );
        (0..3)
            .map(|i| {
                let s = [su[i], sv[i]];
                let (low, high) =
                    of.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), (p, q)| {
                        let off = p.h
                            + (0..2)
                                .map(|k| p.s[k] * (p.at[k] - q.mid[k]) - s[k] * (p.at[k] - mid[k]))
                                .sum::<f64>();
                        let r = p.err
                            + (p.s[0] - s[0]).abs() * p.wide[0]
                            + (p.s[1] - s[1]).abs() * p.wide[1];
                        (low.min(off - r), high.max(off + r))
                    });
                Patch { h: 0.5 * (low + high), s, err: 0.5 * (high - low) * (1.0 + 1e-9), at, wide }
            })
            .min_by(|a, b| a.err.total_cmp(&b.err))
            .unwrap_or(Patch::UNKNOWN)
    }
}

impl Cover {
    /// `None` where the ground does not say which squares suit it.
    pub(crate) fn new(
        ground: &dyn Height,
        low: [f64; 2],
        high: [f64; 2],
        radius: Option<f64>,
    ) -> Option<Cover> {
        let (mid, half, steep) = ground.squares(low, high)?;
        // On a ball straight up is not up.
        let steep = 2.0 * (steep + radius.map_or(0.0, |r| 2.0 * half / r));
        if !(steep < 1e9) {
            return None;
        }
        let mut quads: Vec<Quad> = vec![[Quarter::BLANK; 4]];
        let mut squares = vec![Square { mid, half, h: 0.0, s: [0.0; 2] }];
        let mut next = 0;
        while next < quads.len() {
            for k in 0..4 {
                let q = Quarter::BLANK.square(&squares[next], k);
                let out =
                    (0..2).any(|i| q.mid[i] - q.half >= high[i] || q.mid[i] + q.half <= low[i]);
                if out
                    || quads.len() >= u32::MAX as usize
                    || !ground.finer(Spot { u: q.mid[0], v: q.mid[1], a: q.half, b: q.half })
                {
                    continue;
                }
                quads[next][k].kid = quads.len() as u32;
                quads.push([Quarter::BLANK; 4]);
                squares.push(q);
            }
            next += 1;
        }
        // From the smallest up, what the ground keeps to.
        let of = |i: usize, k: usize| Quarter::BLANK.square(&squares[i], k);
        let mut patches = spectra::host::map(quads.len(), |i| {
            std::array::from_fn::<Patch, 4, _>(|k| {
                if quads[i][k].kid != 0 {
                    return Patch::UNKNOWN;
                }
                let q = of(i, k);
                // Not over the edge into the next one, for that would count as well. `slack` makes up for it.
                let a = q.half * (1.0 - 1e-9);
                let r = Spot { u: q.mid[0], v: q.mid[1], a, b: a };
                Patch::new(
                    &ground.over(r, &|_, _| false),
                    Spot { a: q.half, b: q.half, ..r },
                    radius,
                )
            })
        });
        for i in (0..quads.len()).rev() {
            for k in 0..4 {
                let kid = quads[i][k].kid as usize;
                if kid == 0 {
                    continue;
                }
                let q = of(i, k);
                patches[i][k] = Patch::merge(
                    &std::array::from_fn(|j| (patches[kid][j], of(kid, j))),
                    q.mid,
                    q.half,
                );
            }
        }
        // And from the largest down, each by how it differs from the one it is in.
        for i in 0..quads.len() {
            for k in 0..4 {
                let (p, of, q) = (patches[i][k], squares[i], &mut quads[i][k]);
                if p.err.is_finite() {
                    q.s = p.s.map(|s| s as f32);
                    q.up = (p.h - q.square(&of, k).h) as f32;
                    let to = q.square(&of, k);
                    let turned = (0..2)
                        .map(|j| {
                            (to.s[j] - p.s[j]).abs() * ((p.at[j] - to.mid[j]).abs() + p.wide[j])
                        })
                        .sum::<f64>();
                    q.err = ((p.err + (to.h - p.h).abs() + turned + 2e-9 * steep * to.half)
                        * (1.0 + 1e-6)) as f32
                        + 1e-30;
                }
                let (kid, q) = (q.kid as usize, q.square(&of, k));
                if kid != 0 {
                    squares[kid] = q;
                }
            }
        }
        Some(Cover { quads, mid, half, radius, steep })
    }
    pub(crate) fn bytes(&self) -> usize {
        self.quads.len() * std::mem::size_of::<Quad>()
    }

    /// Hands on the parts of a ray from `a` to `b` that come near the ground, and
    /// what is known of those between, until `each` has an answer. `far` is as far
    /// out as it gets. If it is told which `side` the ray starts on, a place where
    /// that is sure to be on the other comes before what leads there.
    #[inline]
    pub(crate) fn follow<T>(
        &self,
        o: Vec3,
        d: Vec3,
        [a, b]: [f64; 2],
        far: f64,
        side: Option<bool>,
        each: &mut impl FnMut(Part) -> Option<T>,
    ) -> Option<T> {
        let w = self.radius.map_or([1.0, 0.0], |r| [1.0 + o.z / r, d.z / r]);
        let far = far
            + o.x.abs().max(o.y.abs()).max(o.z.abs())
            + self.mid[0].abs().max(self.mid[1].abs())
            + self.half;
        let line = Line { o, d, w, slack: 1e-14 * far * (1.0 + self.steep), side };
        self.down(
            &line,
            0,
            &Square { mid: self.mid, half: self.half, h: 0.0, s: [0.0; 2] },
            a,
            b,
            each,
        )
    }

    fn down<T>(
        &self,
        l: &Line,
        quad: usize,
        of: &Square,
        a: f64,
        b: f64,
        each: &mut impl FnMut(Part) -> Option<T>,
    ) -> Option<T> {
        let quad = &self.quads[quad];
        // When the ray goes over the middle, and to the upper side or not.
        let turn = |o: f64, d: f64, mid: f64| {
            let (n, k) = (mid * l.w[0] - o, d - mid * l.w[1]);
            if k == 0.0 {
                (if n > 0.0 { f64::INFINITY } else { f64::NEG_INFINITY }, true)
            } else {
                (n / k, k > 0.0)
            }
        };
        let ((u, right), (v, back)) =
            (turn(l.o.x, l.d.x, of.mid[0]), turn(l.o.y, l.d.y, of.mid[1]));
        let mut from = a;
        while from < b {
            let k = usize::from((u <= from) == right) | usize::from((v <= from) == back) << 1;
            let to = b.min(if u > from { u } else { b }).min(if v > from { v } else { b });
            let is = &quad[k];
            let q = is.square(of, k);
            let e = is.err as f64 + l.slack;
            let (gap, grows) = (
                l.o.z - q.h - q.s[0] * (l.o.x - q.mid[0]) - q.s[1] * (l.o.y - q.mid[1]),
                l.d.z - q.s[0] * l.d.x - q.s[1] * l.d.y,
            );
            let (x, y) = (gap + grows * from, gap + grows * to);
            let sure = |g: f64| {
                if g > e {
                    Some(true)
                } else if g < -e {
                    Some(false)
                } else {
                    None
                }
            };
            if l.side.is_some() && sure(y).is_some_and(|s| Some(s) != l.side) {
                return each((from, to, sure(y)));
            }
            if x.min(y) > e || x.max(y) < -e {
                if let Some(t) = each((from, to, Some(x > 0.0))) {
                    return Some(t);
                }
            } else {
                // Only while it is that near.
                let near = |g: f64| (g.signum() * e - gap) / grows;
                let (p, q2) = (
                    if x.abs() > e { near(x).clamp(from, to) } else { from },
                    if y.abs() > e { near(y).clamp(from, to) } else { to },
                );
                if p > from {
                    if let Some(t) = each((from, p, Some(x > 0.0))) {
                        return Some(t);
                    }
                }
                let kid = is.kid as usize;
                if p < q2 {
                    if let Some(t) = if kid == 0 {
                        each((p, q2, None))
                    } else {
                        self.down(l, kid, &q, p, q2, each)
                    } {
                        return Some(t);
                    }
                }
                if q2 < to {
                    if let Some(t) = each((q2, to, Some(y > 0.0))) {
                        return Some(t);
                    }
                }
            }
            from = to;
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ground::*;
    use crate::relief::over;
    use spectra::{vec3, Rng};

    /// Every square, large or small, on a plane and on balls: no point of the ground is farther from its plane than it says.
    #[test]
    fn squares_keep_the_ground() {
        for (radius, rings, tall) in [
            (None, 65, 3.0),
            (Some(300.0), 65, 3.0),
            (Some(300.0), 0, 0.01),
            (Some(1e6), 0, 3.0),
            (None, 101, 3.0),
        ] {
            let wave = |i: usize, w: f64| {
                (tall * ((i % 65) as f64 * w).sin() * ((i / 65) as f64 * 0.7 * w).cos()) as f32
            };
            let maps = vec![
                Map::new([-64.0, -64.0], 2.0, 65, 65, (0..65 * 65).map(|i| wave(i, 0.2)).collect())
                    .unwrap(),
                Map::new([-16.0, -8.0], 0.25, 65, 65, (0..65 * 65).map(|i| wave(i, 0.1)).collect())
                    .unwrap(),
            ];
            let g = Ground::new(
                maps,
                (rings > 0).then_some(Rough { size: 2.0, height: 0.05, keeps: 0.5 }),
                (rings > 0).then_some(Craters { size: 3.0, crowded: 0.7 }),
                Detail { least: 0.03, near: [3.0, -5.0, 1.0], fades: 0.002 },
                3,
            )
            .unwrap();
            let g = if rings > 0 { g.with_rings(rings, 90.0) } else { g };
            let half = 60.0;
            let c = Cover::new(&g, [-half; 2], [half; 2], radius).unwrap();
            let ground =
                crate::Relief::new(std::sync::Arc::new(g), [-half; 2], [half; 2], radius).unwrap();
            let mut rng = Rng::new(3, 0, 0, 0);
            let mut tight = [0.0f64; 12];
            for _ in 0..20_000 {
                let (mut at, mut quad, mut depth) =
                    (Square { mid: c.mid, half: c.half, h: 0.0, s: [0.0; 2] }, 0, 0);
                loop {
                    let k = (rng.f64() * 4.0) as usize;
                    let is = c.quads[quad][k];
                    at = is.square(&at, k);
                    if (0..2).any(|i| (at.mid[i]).abs() + at.half > half) && is.kid == 0 {
                        break;
                    }
                    let mut worst = 0.0f64;
                    for i in 0..12 {
                        let r = |rng: &mut Rng, k: usize| {
                            at.mid[k]
                                + at.half
                                    * if i < 4 {
                                        [-1.0, 1.0][i >> k & 1]
                                    } else {
                                        2.0 * rng.f64() - 1.0
                                    }
                        };
                        let (u, v) = (r(&mut rng, 0), r(&mut rng, 1));
                        if u.abs().max(v.abs()) > half {
                            continue;
                        }
                        let p = ground.point(u, v);
                        assert!((over(p, radius).1[0] - u).abs() < 1e-9);
                        let off = (p - vec3(at.mid[0], at.mid[1], at.h))
                            .dot(vec3(-at.s[0], -at.s[1], 1.0))
                            .abs();
                        worst = worst.max(off / is.err as f64);
                    }
                    assert!(
                        worst <= 1.0 + 1e-9,
                        "{worst} of what is allowed at depth {depth}, radius {radius:?}"
                    );
                    tight[depth] = tight[depth].max(worst);
                    if is.kid == 0 {
                        break;
                    }
                    (quad, depth) = (is.kid as usize, depth + 1);
                }
            }
            println!(
                "radius {radius:?}: {} squares, up to {tight:.2?} of what is allowed",
                4 * c.quads.len()
            );
            assert!(tight[..6].iter().all(|t| *t > 0.3), "{tight:?}");
        }
    }
}
