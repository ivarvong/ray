//! Heights that know their own limits: maps, one inside another, and detail
//! below them that no file holds. Everything is a smooth function; asked about
//! a small box, it says how far from a plane it can be there. `relief` finds
//! rays' hits by that, without ever making a triangle.

use crate::wide::{A32, A64, F32, F64};
use std::cmp::Ordering::Greater;

/// A height over a box: within `err` of the plane through `h` at the middle
/// with slope `s`, and its own slope within `tilt` of `s`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Over {
    pub h: f64,
    pub s: [f64; 2],
    pub err: f64,
    pub tilt: [f64; 2],
}

/// A box: its middle and half its sides, metres.
#[derive(Clone, Copy, Debug)]
pub struct Spot {
    pub u: f64,
    pub v: f64,
    pub a: f64,
    pub b: f64,
}

pub trait Height: Send + Sync {
    /// Height, and how it grows along u and v.
    fn at(&self, u: f64, v: f64) -> [f64; 3];
    /// The same for all of a box, true everywhere in it. Something that adds
    /// detail bit by bit, the big things first, can ask `settled` with what it
    /// has and the most that the rest can do, to the height and to its slope.
    /// If that says yes, the rest need not be looked at, only allowed for.
    fn over(&self, at: Spot, settled: &dyn Fn(&Over, [f64; 2]) -> bool) -> Over;
    /// Heights in a box are between these.
    fn range(&self, at: Spot) -> (f64, f64) {
        let o = self.over(at, &|_, _| false);
        let r = o.reach(at);
        (o.h - r, o.h + r)
    }
    /// The middle of a square that holds all from `low` to `high`, and half its
    /// side, so that its halves, theirs and so on fall in with how this is made,
    /// and a slope that nothing is steeper than. `None` if it is asked too little
    /// to be worth keeping what it says.
    fn squares(&self, _low: [f64; 2], _high: [f64; 2]) -> Option<([f64; 2], f64, f64)> {
        None
    }
    /// Whether the quarters of a square are worth keeping, too.
    fn finer(&self, _at: Spot) -> bool {
        false
    }
    /// What there is in a small box, for a ray that will ask about many places in it.
    fn local(&self, _at: Spot) -> Option<Local<'_>> {
        None
    }
}

/// A slope that nothing is known of. Infinity times nothing would be no number.
const ANY: f64 = 1e30;

impl Over {
    const ZERO: Over = Over::even(0.0);
    const ONE: Over = Over::even(1.0);
    pub const fn even(h: f64) -> Over {
        Over { h, s: [0.0; 2], err: 0.0, tilt: [0.0; 2] }
    }
    fn between(low: f64, high: f64, tilt: f64) -> Over {
        Over { h: 0.5 * (low + high), s: [0.0; 2], err: 0.5 * (high - low), tilt: [tilt; 2] }
    }
    /// How far from `h` it can be.
    pub fn reach(&self, r: Spot) -> f64 {
        self.s[0].abs() * r.a + self.s[1].abs() * r.b + self.err
    }
    fn plus(self, o: Over) -> Over {
        Over {
            h: self.h + o.h,
            s: [self.s[0] + o.s[0], self.s[1] + o.s[1]],
            err: self.err + o.err,
            tilt: [self.tilt[0] + o.tilt[0], self.tilt[1] + o.tilt[1]],
        }
    }
    fn times(self, k: f64) -> Over {
        Over {
            h: self.h * k,
            s: self.s.map(|s| s * k),
            err: self.err * k.abs(),
            tilt: self.tilt.map(|t| t * k.abs()),
        }
    }
    fn rest(self) -> Over {
        let o = self.times(-1.0);
        Over { h: 1.0 + o.h, ..o }
    }
    fn by(self, o: Over, r: Spot) -> Over {
        if o.h == 1.0 && o == Over::ONE {
            return self;
        }
        if self.h == 1.0 && self == Over::ONE {
            return o;
        }
        let (x, y) = (self.reach(r), o.reach(r));
        Over {
            h: self.h * o.h,
            s: std::array::from_fn(|k| self.h * o.s[k] + o.h * self.s[k]),
            err: (x - self.err) * (y - o.err)
                + self.err * (o.h.abs() + y)
                + o.err * (self.h.abs() + x - self.err),
            tilt: std::array::from_fn(|k| {
                self.s[k].abs() * y
                    + self.tilt[k] * (o.h.abs() + y)
                    + o.s[k].abs() * x
                    + o.tilt[k] * (self.h.abs() + x)
            }),
        }
    }
}
fn product(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] * b[0], a[0] * b[1] + a[1] * b[0], a[0] * b[2] + a[2] * b[0]]
}
fn sum(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|k| a[k] + b[k])
}

/// 0 to 1 as y does, level at both ends. Bends by at most 6.
fn ease(y: f64) -> (f64, f64) {
    let y = y.clamp(0.0, 1.0);
    (y * y * (3.0 - 2.0 * y), 6.0 * y * (1.0 - y))
}
/// `ease` of something over a box.
fn eased(y: Over, r: Spot) -> Over {
    let reach = y.reach(r);
    if y.h - reach >= 1.0 {
        return Over::ONE;
    }
    if y.h + reach <= 0.0 {
        return Over::ZERO;
    }
    let (h, k) = ease(y.h);
    Over {
        h,
        s: y.s.map(|s| s * k),
        err: k * y.err + 3.0 * reach * reach,
        tilt: std::array::from_fn(|i| k * y.tilt[i] + 6.0 * reach * (y.s[i].abs() + y.tilt[i])),
    }
}

/// Weights of the cubic B-spline at `f` past a knot, and then how they grow.
#[inline]
fn weights(f: f64) -> F64 {
    const ABOUT: [A64; 4] = [
        A64([1.0 / 6.0, 2.0 / 3.0, 1.0 / 6.0, 0.0, -0.5, 0.0, 0.5, 0.0]),
        A64([-0.5, 0.0, 0.5, 0.0, 1.0, -2.0, 1.0, 0.0]),
        A64([0.5, -1.0, 0.5, 0.0, -0.5, 1.5, -1.5, 0.5]),
        A64([-1.0 / 6.0, 0.5, -0.5, 1.0 / 6.0, 0.0, 0.0, 0.0, 0.0]),
    ];
    let ([a, b, c, d], f) = (ABOUT.each_ref().map(F64::load), F64::splat(f));
    a + f * (b + f * (c + f * d))
}
/// A smooth surface through a net of numbers, at `x`, `y` past knot (1, 1) of 4 by 4.
#[inline]
fn smooth(c: &[[f32; 4]; 4], x: f64, y: f64) -> [f64; 3] {
    let (a, b) = (weights(x), weights(y).store().0);
    let row = |k: usize| {
        let [p, q, r, s] = c[k];
        F64::widen(F32::load(&A32([p, q, r, s, p, q, r, s])))
    };
    let c = [row(0), row(1), row(2), row(3)];
    let down = |k: usize| {
        ((c[0] * F64::splat(b[k]) + c[1] * F64::splat(b[k + 1]))
            + (c[2] * F64::splat(b[k + 2]) + c[3] * F64::splat(b[k + 3])))
            * a
    };
    let (v, s) = (down(0).store().0, down(4).store().0);
    [(v[0] + v[1]) + (v[2] + v[3]), (v[4] + v[5]) + (v[6] + v[7]), (s[0] + s[1]) + (s[2] + s[3])]
}

/// The same along a line: how high, how steep and how bent it is there. `wx` and `wy` are its way.
#[inline]
fn smooth_along(c: &[[f32; 4]; 4], [x, y]: [f64; 2], [wx, wy]: [f64; 2]) -> [f64; 3] {
    let both =
        |f: f64, w: f64| (weights(f) * F64::load(&A64([1.0, 1.0, 1.0, 1.0, w, w, w, w]))).store().0;
    // And how fast those grow.
    let bent = |f: f64, w: f64| {
        let w = w * w;
        [(1.0 - f) * w, (3.0 * f - 2.0) * w, (1.0 - 3.0 * f) * w, f * w]
    };
    let (a, b, a2, b2) = (both(x, wx), both(y, wy), bent(x, wx), bent(y, wy));
    let row = |k: usize| {
        let [p, q, r, s] = c[k];
        F64::widen(F32::load(&A32([p, q, r, s, p, q, r, s])))
    };
    let c = [row(0), row(1), row(2), row(3)];
    let by = |k: usize| {
        F64::load(&A64([b[k], b[k], b[k], b[k], b[k + 4], b[k + 4], b[k + 4], b[k + 4]]))
    };
    let d = (c[0] * by(0) + c[1] * by(1)) + (c[2] * by(2) + c[3] * by(3));
    let e = (c[0] * F64::splat(b2[0]) + c[1] * F64::splat(b2[1]))
        + (c[2] * F64::splat(b2[2]) + c[3] * F64::splat(b2[3]));
    let f = (d * F64::load(&A64([a[4], a[5], a[6], a[7], a[0], a[1], a[2], a[3]]))).store().0;
    let (d, e) = (d.store().0, e.store().0);
    let four = |f: &dyn Fn(usize) -> f64| (f(0) + f(1)) + (f(2) + f(3));
    [
        four(&|i| d[i] * a[i]),
        four(&|i| f[i] + f[i + 4]),
        four(&|i| d[i] * a2[i] + 2.0 * (d[i + 4] * a[i + 4]) + e[i] * a[i]),
    ]
}

/// A height map. The surface runs smoothly through all of its points.
pub struct Map {
    corner: [f64; 2],
    step: f64,
    nx: usize,
    ny: usize,
    /** what `smooth` needs to get there */
    net: Vec<f32>,
    /** for squares of 4 by 4 steps, of 8 by 8 and so on */
    tiles: Vec<Tiles>,
    /** how wide a rim it takes to take over from the map below */
    rim: f64,
    /** of a ring: how far it can be from the next coarser, and how much steeper */
    apart: [f64; 2],
}

struct Tiles {
    across: usize,
    all: Vec<Tile>,
}
/// A square of a map: the plane it is nearest to, by its middle and slope for
/// each step, how far off the surface is at most, its slope, and how it bends.
#[derive(Clone, Copy)]
struct Tile {
    h: f32,
    s: [f32; 2],
    err: f32,
    tilt: f32,
    bend: f32,
}
/// Steps along the side of the smallest squares.
const SQUARE: usize = 4;

impl Height for Map {
    fn at(&self, u: f64, v: f64) -> [f64; 3] {
        Map::at(self, u, v)
    }
    fn over(&self, r: Spot, _: &dyn Fn(&Over, [f64; 2]) -> bool) -> Over {
        Map::over(self, r)
    }
}

impl Map {
    /// `heights` by rows, first the one at `corner`, `step` metres apart both
    /// ways. `None` for fewer than 4 by 4, or if any is not a finite number.
    pub fn new(
        corner: [f64; 2],
        step: f64,
        nx: usize,
        ny: usize,
        mut heights: Vec<f32>,
    ) -> Option<Map> {
        if nx < 4
            || ny < 4
            || nx.checked_mul(ny) != Some(heights.len())
            || !(step > 0.0 && step.is_finite())
            || heights.iter().any(|h| !h.is_finite())
        {
            return None;
        }
        let mut line = vec![0.0; nx.max(ny)];
        for row in heights.chunks_mut(nx) {
            through(row, 1, &mut line[..nx]);
        }
        for x in 0..nx {
            through(&mut heights[x..], nx, &mut line[..ny]);
        }
        let mut map = Map {
            corner,
            step,
            nx,
            ny,
            net: heights,
            tiles: Vec::new(),
            rim: 0.0,
            apart: [0.0; 2],
        };
        let mut side = SQUARE;
        loop {
            let (w, h) = ((nx - 1).div_ceil(side), (ny - 1).div_ceil(side));
            let all = spectra::host::map(h, |j| {
                (0..w).map(|i| map.tile(i * side, j * side, side)).collect::<Vec<_>>()
            })
            .concat();
            map.tiles.push(Tiles { across: w, all });
            if w * h == 1 {
                break;
            }
            side *= 2;
        }
        let size = (nx.min(ny) - 1) as f64 * step;
        Some(Map { rim: 0.1 * size, ..map })
    }
    /// The square of `side` steps from knot (i, j). Splines keep planes as they
    /// are, so what the surface is off a plane is a spline through what its knots are off.
    fn tile(&self, i: usize, j: usize, side: usize) -> Tile {
        let (wide, tall) = (side.min(self.nx - 1 - i), side.min(self.ny - 1 - j));
        let (i0, j0) = (i as isize - 1, j as isize - 1);
        let (nx, ny) = (wide + 3, tall + 3);
        let at = |x: usize, y: usize| self.knot(i0 + x as isize, j0 + y as isize);
        // Least squares, x and y from the middle of these knots.
        let (mx, my) = (0.5 * (nx - 1) as f64, 0.5 * (ny - 1) as f64);
        let (mut sx, mut sy) = (0.0, 0.0);
        for y in 0..ny {
            for x in 0..nx {
                let c = at(x, y);
                sx += c * (x as f64 - mx);
                sy += c * (y as f64 - my);
            }
        }
        let spread = |n: usize, m: usize| m as f64 * n as f64 * (n * n - 1) as f64 / 12.0;
        let s = [(sx / spread(nx, ny)) as f32, (sy / spread(ny, nx)) as f32];
        // The middle of a square, also where the map ends sooner.
        let mid = 0.5 * side as f64 + 1.0;
        let off = |x: usize, y: usize| {
            at(x, y) - s[0] as f64 * (x as f64 - mid) - s[1] as f64 * (y as f64 - mid)
        };
        let (mut low, mut high, mut tilt, mut bend) =
            (f64::INFINITY, f64::NEG_INFINITY, 0.0f64, 0.0f64);
        for y in 0..ny {
            for x in 0..nx {
                let c = off(x, y);
                (low, high) = (low.min(c), high.max(c));
                let right = if x + 1 < nx { off(x + 1, y) - c } else { 0.0 };
                let down = if y + 1 < ny { off(x, y + 1) - c } else { 0.0 };
                tilt = tilt.max(right.abs()).max(down.abs());
                if side > SQUARE {
                    continue;
                }
                if x + 2 < nx {
                    bend = bend.max((off(x + 2, y) - off(x + 1, y) - right).abs());
                }
                if y + 2 < ny {
                    bend = bend.max((off(x, y + 2) - off(x, y + 1) - down).abs());
                }
                if x + 1 < nx && y + 1 < ny {
                    bend = bend.max((off(x + 1, y + 1) - off(x, y + 1) - right).abs());
                }
            }
        }
        let h = (0.5 * (low + high)) as f32;
        let up = |v: f64| (v * (1.0 + 1e-6)) as f32 + 1e-30;
        Tile {
            h,
            s,
            err: up((high - h as f64).max(h as f64 - low)),
            tilt: up(tilt),
            bend: up(bend),
        }
    }
    /// Its lowest and highest, and its steepest slope, or a little more.
    fn all(&self) -> [f64; 3] {
        let ([.., Tiles { all: t, .. }], half) =
            (&self.tiles[..], 0.5 * (SQUARE << (self.tiles.len() - 1)) as f64)
        else {
            return [0.0; 3];
        };
        let (t, s) = (t[0], t[0].s.iter().map(|s| s.abs() as f64).sum::<f64>());
        let reach = (s * half + t.err as f64) * (1.0 + 1e-6);
        [
            t.h as f64 - reach,
            t.h as f64 + reach,
            (s + 2.0 * t.tilt as f64) / self.step * (1.0 + 1e-6),
        ]
    }
    /// Metres over which it takes over from a map that it lies in, along its edges.
    pub fn rim(self, rim: f64) -> Map {
        Map {
            rim: rim.clamp(self.step, 0.5 * (self.nx.min(self.ny) - 1) as f64 * self.step),
            ..self
        }
    }
    /// Its corners, lowest first.
    pub fn area(&self) -> [[f64; 2]; 2] {
        [
            self.corner,
            [
                self.corner[0] + (self.nx - 1) as f64 * self.step,
                self.corner[1] + (self.ny - 1) as f64 * self.step,
            ],
        ]
    }
    /// Bytes it takes.
    pub fn bytes(&self) -> usize {
        4 * self.net.len()
            + self.tiles.iter().map(|t| std::mem::size_of::<Tile>() * t.all.len()).sum::<usize>()
    }

    /// Knot before a place, and how far past it, in steps.
    fn place(x: f64, n: usize) -> (usize, f64) {
        let x = x.clamp(0.0, (n - 1) as f64);
        let i = (x as i32 as usize).min(n - 2);
        (i, x - i as f64)
    }
    /// The net goes on past the edges as in a mirror.
    fn knot(&self, i: isize, j: isize) -> f64 {
        let fold = |i: isize, n: usize| {
            let i = i.unsigned_abs();
            if i >= n {
                2 * (n - 1) - i
            } else {
                i
            }
        };
        self.net[fold(j, self.ny) * self.nx + fold(i, self.nx)] as f64
    }
    /// The knots round a place, and where in the middle of them it is.
    #[inline]
    fn net(&self, u: f64, v: f64) -> ([[f32; 4]; 4], f64, f64) {
        let ((i, x), (j, y)) = (
            Map::place((u - self.corner[0]) / self.step, self.nx),
            Map::place((v - self.corner[1]) / self.step, self.ny),
        );
        let inside = i > 0 && j > 0 && i + 2 < self.nx && j + 2 < self.ny;
        (
            if inside {
                std::array::from_fn(|b| {
                    let k = (j + b - 1) * self.nx + i - 1;
                    let row = &self.net[k..k + 4];
                    std::array::from_fn(|a| row[a])
                })
            } else {
                std::array::from_fn(|b| {
                    std::array::from_fn(|a| {
                        self.knot((i + a) as isize - 1, (j + b) as isize - 1) as f32
                    })
                })
            },
            x,
            y,
        )
    }
    fn at(&self, u: f64, v: f64) -> [f64; 3] {
        let (net, x, y) = self.net(u, v);
        let [h, du, dv] = smooth(&net, x, y);
        [h, du / self.step, dv / self.step]
    }
    /// Along a line, as `smooth_along`.
    #[inline]
    fn along(&self, [u, v]: [f64; 2], way: [f64; 2]) -> [f64; 3] {
        let (net, x, y) = self.net(u, v);
        smooth_along(&net, [x, y], way.map(|w| w / self.step))
    }
    fn over(&self, r: Spot) -> Over {
        let (x, y, a, b) = (
            (r.u - self.corner[0]) / self.step,
            (r.v - self.corner[1]) / self.step,
            r.a / self.step,
            r.b / self.step,
        );
        let small = a + b < 0.7;
        // Squares at least as large as the box, so that it lies in 2 by 2 at most.
        let level = if small {
            0
        } else {
            let across = (2.0 * a.max(b)).ceil() as usize;
            ((usize::BITS - (across - 1).leading_zeros()) as usize)
                .saturating_sub(SQUARE.trailing_zeros() as usize)
                .min(self.tiles.len() - 1)
        };
        let (tiles, side) = (&self.tiles[level], SQUARE << level);
        let find = |x: f64, n: usize| Map::place(x, n).0 / side;
        let ((i0, i1), (j0, j1)) = (
            (find(x - a, self.nx), find(x + a, self.nx)),
            (find(y - b, self.ny), find(y + b, self.ny)),
        );
        let k = 1.0 / self.step;
        if small {
            let mut bend = 0.0f32;
            for j in j0..=j1 {
                for i in i0..=i1 {
                    bend = bend.max(tiles.all[j * tiles.across + i].bend);
                }
            }
            let [h, du, dv] = self.at(r.u, r.v);
            let tilt = bend as f64 * (a + b);
            return Over { h, s: [du, dv], err: 0.5 * tilt * (a + b), tilt: [tilt * k; 2] };
        }
        // The plane of the square that the middle is in, and how far off it the others can be.
        let (i, j) = (find(x, self.nx).clamp(i0, i1), find(y, self.ny).clamp(j0, j1));
        let plane = |i: usize, j: usize| {
            let t = &tiles.all[j * tiles.across + i];
            let (dx, dy) = (
                x - (i * side) as f64 - 0.5 * side as f64,
                y - (j * side) as f64 - 0.5 * side as f64,
            );
            let s = t.s.map(f64::from);
            (t.h as f64 + s[0] * dx + s[1] * dy, s, t.err as f64, t.tilt as f64)
        };
        let (h, s, mut err, mut tilt) = plane(i, j);
        for q in j0..=j1 {
            for p in i0..=i1 {
                if (p, q) == (i, j) {
                    continue;
                }
                let (h2, s2, err2, tilt2) = plane(p, q);
                let turn = [(s2[0] - s[0]).abs(), (s2[1] - s[1]).abs()];
                err = err.max((h2 - h).abs() + turn[0] * a + turn[1] * b + err2);
                tilt = tilt.max(turn[0].max(turn[1]) + tilt2);
            }
        }
        Over { h, s: s.map(|s| s * k), err, tilt: [tilt * k; 2] }
    }

    /// How much of the height is this map's, where it lies in another.
    fn part_at(&self, u: f64, v: f64) -> [f64; 3] {
        let [a, b] = self.area();
        let one = |x: f64, a: f64, b: f64| {
            let ((p, dp), (q, dq)) = (ease((x - a) / self.rim), ease((b - x) / self.rim));
            (p * q, (dp * q - p * dq) / self.rim)
        };
        let ((p, dp), (q, dq)) = (one(u, a[0], b[0]), one(v, a[1], b[1]));
        [p * q, dp * q, p * dq]
    }
    /// Most that the squares under a box bend, for each metre along u and v added up, squared.
    fn bend(&self, r: Spot) -> f64 {
        let find =
            |x: f64, k: usize, n: usize| Map::place((x - self.corner[k]) / self.step, n).0 / SQUARE;
        let (i, j) = (
            find(r.u - r.a, 0, self.nx)..=find(r.u + r.a, 0, self.nx),
            find(r.v - r.b, 1, self.ny)..=find(r.v + r.b, 1, self.ny),
        );
        let t = &self.tiles[0];
        j.flat_map(|j| i.clone().map(move |i| t.all[j * t.across + i].bend)).fold(0.0, f32::max)
            as f64
            / (self.step * self.step)
    }
    /// How far all of a box is from the map's edges, or outside where that is below nothing.
    fn deep(&self, r: Spot) -> f64 {
        let [a, b] = self.area();
        ((r.u - a[0]).min(b[0] - r.u) - r.a).min((r.v - a[1]).min(b[1] - r.v) - r.b)
    }
    fn part(&self, r: Spot) -> Over {
        let ([a, b], k) = (self.area(), 1.0 / self.rim);
        let edge = |h: f64, s: [f64; 2]| eased(Over { h, s, err: 0.0, tilt: [0.0; 2] }, r);
        [
            edge((r.u - a[0]) * k, [k, 0.0]),
            edge((b[0] - r.u) * k, [-k, 0.0]),
            edge((r.v - a[1]) * k, [0.0, k]),
            edge((b[1] - r.v) * k, [0.0, -k]),
        ]
        .into_iter()
        .fold(Over::ONE, |x, y| {
            if x == Over::ZERO || y == Over::ZERO {
                Over::ZERO
            } else {
                x.by(y, r)
            }
        })
    }
}

/// Turns heights, every `skip`th of `of`, into a net whose surface runs through
/// them: Unser, Aldroubi and Eden's filter, with mirrors at both ends.
fn through(of: &mut [f32], skip: usize, line: &mut [f64]) {
    let n = line.len();
    let z = 3f64.sqrt() - 2.0;
    for (i, l) in line.iter_mut().enumerate() {
        *l = 6.0 * of[i * skip] as f64;
    }
    let (mut first, mut k) = (line[0], 1.0);
    for i in 1..2 * n - 2 {
        k *= z;
        first += k * line[if i < n { i } else { 2 * n - 2 - i }];
        if k.abs() < 1e-20 {
            break;
        }
    }
    line[0] = if k.abs() < 1e-20 { first } else { first / (1.0 - k * z) };
    for i in 1..n {
        line[i] += z * line[i - 1];
    }
    line[n - 1] = z / (z * z - 1.0) * (line[n - 1] + z * line[n - 2]);
    for i in (0..n - 1).rev() {
        line[i] = z * (line[i + 1] - line[i]);
    }
    for (i, l) in line.iter().enumerate() {
        of[i * skip] = *l as f32;
    }
}

/// Bumps of every size, by the size of their net's squares. Each size is half the last.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rough {
    /** metres, the largest */
    pub size: f64,
    /** metres, how far the largest go from level, typically */
    pub height: f64,
    /** how much of that is left at half the size: 0.5 looks alike at every scale, less is smoother */
    pub keeps: f64,
}

/// Craters of every size, as many in each square of their own size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Craters {
    /** metres across, rim to rim, the largest */
    pub size: f64,
    /** 0 to 1: 1 is ground that can hold no more */
    pub crowded: f64,
}

/// How far a ring is from the next coarser, which has the same middle: that one
/// is a spline on the finer knots as well, so the two nets say it. And in slope.
fn apart(fine: &Map, coarse: Option<&Map>) -> [f64; 2] {
    let n = fine.nx;
    let row = |j: usize| -> Vec<f64> {
        (0..n)
            .map(|i| {
                let own = fine.net[j * n + i] as f64;
                let Some(c) = coarse else { return own };
                let part = |i: usize| -> (isize, [f64; 3]) {
                    // Where knot i of the finer lies among the coarser's, twice over.
                    let twice = (i + n / 2) as isize;
                    if twice % 2 == 0 {
                        (twice / 2 - 1, [0.125, 0.75, 0.125])
                    } else {
                        ((twice - 1) / 2, [0.5, 0.5, 0.0])
                    }
                };
                let ((x, a), (y, b)) = (part(i), part(j));
                let mut sum = 0.0;
                for q in 0..3 {
                    for p in 0..3 {
                        sum += a[p] * b[q] * c.knot(x + p as isize, y + q as isize);
                    }
                }
                own - sum
            })
            .collect()
    };
    let of = spectra::host::map(n, |j| {
        let (a, b) = (row(j), if j + 1 < n { row(j + 1) } else { row(j) });
        let most = a.iter().fold(0.0f64, |m, v| m.max(v.abs()));
        let steep = a
            .windows(2)
            .map(|w| w[1] - w[0])
            .chain(a.iter().zip(&b).map(|(a, b)| b - a))
            .fold(0.0f64, |m, v| m.max(v.abs()));
        [most, steep / fine.step]
    });
    of.into_iter()
        .fold([0.0f64; 2], |a, b| [a[0].max(b[0]), a[1].max(b[1])])
        .map(|v| v * (1.0 + 1e-6) + 1e-12)
}

/// How fine detail gets: everything is there up close, and what is smaller than
/// `fades` times the distance from `near` fades out. A place on the ground
/// settles it, not who looks, so that every ray meets the same ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Detail {
    /** metres, the smallest */
    pub least: f64,
    /** u, v and the height above ground, metres */
    pub near: [f64; 3],
    pub fades: f64,
}

#[derive(Clone, Copy)]
enum Kind {
    Bumps,
    Craters,
}

/// Detail of one size, on a net of its own that is turned against the others.
#[derive(Clone, Copy)]
struct Layer {
    size: f64,
    /** the most it can change the height, and its slope */
    most: f64,
    steep: f64,
    kind: Kind,
    turn: [f64; 2],
    shift: [f64; 2],
    seed: u64,
    /** the first map with finer detail of its own */
    until: usize,
    /** the first ring that holds it */
    ring: usize,
}

/// Root mean square of `smooth` on a net of sums of two numbers evenly spread
/// from -1/2 to 1/2: Σw² of the B-spline, 151/315 each way, by √(1/6).
const TYPICAL: f64 = 151.0 / 315.0 / 2.449489742783178;

fn mix(seed: u64, i: i64, j: i64) -> u64 {
    let x = seed
        ^ (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (j as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    let x = (x ^ x >> 32).wrapping_mul(0xD6E8_FEB8_6659_FD93);
    let x = (x ^ x >> 32).wrapping_mul(0xD6E8_FEB8_6659_FD93);
    x ^ x >> 32
}
/// The top 32 bits as 0 to 1.
fn part(x: u64) -> f64 {
    (x >> 32) as f64 / (1u64 << 32) as f64
}

/// Chance made beforehand, as looking it up is quicker. Bumps add up two nets
/// that repeat after 128 and 127 knots, so together after 16,256. Craters come in
/// blocks of 128 by 128 squares, and each block starts somewhere else in the table.
struct Chance {
    nets: [Vec<f32>; 2],
    /** middle, outer radius and depth, in squares; none where that is 0 */
    craters: Vec<[f32; 4]>,
}
const REPEAT: [usize; 2] = [128, 127];
/// Knots past the end of a row, so that four in a row need no wrapping.
const SPARE: usize = 3;
type Crater = (f64, f64, f64, f64);

impl Chance {
    fn new(seed: u64, crowded: f64) -> Chance {
        let nets = [0, 1].map(|k| {
            let (n, seed) = (REPEAT[k], mix(seed, k as i64, 0x6e));
            (0..(n + SPARE) * (n + SPARE))
                .map(|i| {
                    (part(mix(seed, (i % (n + SPARE) % n) as i64, (i / (n + SPARE) % n) as i64))
                        - 0.5) as f32
                })
                .collect()
        });
        let craters = if crowded > 0.0 {
            (0..128 * 128)
                .map(|i| {
                    let next = |k| part(mix(mix(seed, i, 0x63), k, 0));
                    if next(0) >= crowded {
                        return [0.0; 4];
                    }
                    let (r, age) = (0.25 + 0.2499 * next(1), next(2));
                    let off = |x: f64| r + (1.0 - 2.0 * r) * x;
                    // Old ones are shallow, and most are old.
                    [off(next(3)), off(next(4)), r, DEPTH * r * (0.12 + 0.88 * age * age)]
                        .map(|v| v as f32)
                })
                .collect()
        } else {
            Vec::new()
        };
        Chance { nets, craters }
    }
    /// 4 by 4 knots from (i, j), each from -1 to 1.
    #[inline]
    fn knots(&self, i: i64, j: i64) -> [[f32; 4]; 4] {
        let rows = |k: usize| {
            let n = REPEAT[k] as i64;
            (
                &self.nets[k],
                (j.rem_euclid(n) as usize * (REPEAT[k] + SPARE)) + i.rem_euclid(n) as usize,
                REPEAT[k] + SPARE,
            )
        };
        let ((a, i, m), (b, j, n)) = (rows(0), rows(1));
        std::array::from_fn(|q| {
            let (x, y) = (&a[i + q * m..][..4], &b[j + q * n..][..4]);
            std::array::from_fn(|p| x[p] + y[p])
        })
    }
}

/// A crater, `r2` the square of how far from its middle in outer radii: a bowl,
/// a rim at 0.55 and a skirt that ends at 1 without an edge. And how it grows with `r2`.
fn bowl(r2: f64) -> (f64, f64) {
    let q = 1.0 - r2;
    let q4 = q * q * q * q;
    (q4 * q * (6.25 * r2 - 1.0), q4 * (11.25 - 37.5 * r2))
}
/// Highest part of `bowl`, its steepest slope, the most it bends and how fast that can change.
const RIM: f64 = 0.1471;
const STEEP: f64 = 3.45;
const BEND: f64 = 22.5;
const JERK: f64 = 136.4;
/// Rim to rim in outer radii, and depth of a fresh one: a fifth of that.
const ACROSS: f64 = 1.0954451150103321;
const DEPTH: f64 = 0.2 * ACROSS / (1.0 + RIM);

impl Layer {
    fn own(&self, u: f64, v: f64) -> (f64, f64) {
        let ([c, s], k) = (self.turn, 1.0 / self.size);
        ((c * u - s * v) * k + self.shift[0], (s * u + c * v) * k + self.shift[1])
    }
    fn back(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        let ([c, s], k) = (self.turn, 1.0 / self.size);
        [(c * x + s * y) * k, (c * y - s * x) * k]
    }
    /// The one crater of a square, if it has one: middle, outer radius and depth, in squares.
    #[inline]
    fn crater(&self, by: &Chance, i: i64, j: i64) -> Option<Crater> {
        let from = mix(self.seed, i >> 7, j >> 7);
        let at = |i: i64, k: u32| (i as u64).wrapping_add(from >> k) as usize & 127;
        let [x, y, r, deep] = by.craters[at(j, 9) * 128 + at(i, 2)].map(f64::from);
        (deep > 0.0).then_some((i as f64 + x, j as f64 + y, r, deep))
    }
    fn dent(&self, [x, y]: [f64; 2], (cx, cy, r, deep): Crater) -> [f64; 3] {
        let (dx, dy) = ((x - cx) / r, (y - cy) / r);
        let r2 = dx * dx + dy * dy;
        if r2 >= 1.0 {
            return [0.0; 3];
        }
        let (g, d) = bowl(r2);
        let (deep, d) = (deep * self.size, 2.0 * d * deep * self.size / r);
        let [du, dv] = self.back([d * dx, d * dy]);
        [g * deep, du, dv]
    }
    fn at(&self, by: &Chance, u: f64, v: f64) -> [f64; 3] {
        let (x, y) = self.own(u, v);
        let (i, j) = (x.floor(), y.floor());
        let [h, dx, dy] = match self.kind {
            Kind::Bumps => {
                smooth(&by.knots(i as i64 - 1, j as i64 - 1), x - i, y - j).map(|v| v * self.most)
            }
            Kind::Craters => {
                return self
                    .crater(by, i as i64, j as i64)
                    .map_or([0.0; 3], |c| self.dent([x, y], c));
            }
        };
        let [du, dv] = self.back([dx, dy]);
        [h, du, dv]
    }
    fn over(&self, by: &Chance, r: Spot) -> Over {
        let [c, s] = self.turn.map(f64::abs);
        let (a, b) = ((c * r.a + s * r.b) / self.size, (s * r.a + c * r.b) / self.size);
        let bent = |[h, du, dv]: [f64; 3], err: f64, bend: f64| {
            let tilt = bend / (self.size * self.size) * (r.a + r.b) * (c + s) * (c + s);
            Over { h, s: [du, dv], err, tilt: [tilt; 2] }
        };
        match self.kind {
            // Neighbours on the net differ by 2 at most, so it bends by 4.
            Kind::Bumps if (a + b) * (a + b) < 0.35 => {
                bent(self.at(by, r.u, r.v), 2.0 * self.most * (a + b) * (a + b), 4.0 * self.most)
            }
            Kind::Craters if a.max(b) < 0.4 => {
                let (x, y) = self.own(r.u, r.v);
                let (mut bend, mut mid) = (0.0f64, [0.0; 3]);
                for j in (y - b).floor() as i64..=(y + b).floor() as i64 {
                    for i in (x - a).floor() as i64..=(x + a).floor() as i64 {
                        let Some((cx, cy, r, deep)) = self.crater(by, i, j) else { continue };
                        let (dx, dy) =
                            (((x - cx).abs() - a).max(0.0), ((y - cy).abs() - b).max(0.0));
                        if dx * dx + dy * dy >= r * r {
                            continue;
                        }
                        bend = bend.max(BEND * deep * self.size / (r * r));
                        if x >= i as f64
                            && x < (i + 1) as f64
                            && y >= j as f64
                            && y < (j + 1) as f64
                        {
                            mid = self.dent([x, y], (cx, cy, r, deep));
                        }
                    }
                }
                if bend == 0.0 {
                    return Over::ZERO;
                }
                let err = 0.5 * bend * (a * a + b * b);
                if err < 0.6 * self.most {
                    bent(mid, err, bend)
                } else {
                    self.whole()
                }
            }
            _ => self.whole(),
        }
    }
    /// What holds everywhere.
    fn whole(&self) -> Over {
        match self.kind {
            Kind::Bumps => Over::between(-self.most, self.most, self.steep),
            Kind::Craters => Over::between(-self.most, RIM * self.most, self.steep),
        }
    }
}

/// Maps, coarse ones first, each lying in those before it, and detail below them.
pub struct Ground {
    maps: Vec<Map>,
    /** detail worked out beforehand, coarse first */
    rings: Vec<Map>,
    layers: Vec<Layer>,
    chance: Chance,
    /** `most` and `steep` of all layers before each */
    sums: Vec<[f64; 2]>,
    /** bumps, and craters: which layers they are, and how far all before each can go up, and down */
    kinds: [Vec<(usize, [f64; 2])>; 2],
    /** how many layers before each are bumps */
    bumps: Vec<usize>,
    /** the first layer that each map, and each ring, leaves out */
    first: [Vec<usize>; 2],
    detail: Detail,
}

/// Heights of a ring to a side of the smallest squares that it holds bumps of.
const FINE: f64 = 1.0;
/// Most maps in one another.
pub const MAPS: usize = 8;
/// Most sizes of detail: from a kilometre down to a micrometre.
const SIZES: u32 = 30;

impl Ground {
    /// `None` for too many maps, or numbers that make no sense. Without maps the ground is level.
    pub fn new(
        maps: Vec<Map>,
        rough: Option<Rough>,
        craters: Option<Craters>,
        detail: Detail,
        seed: u64,
    ) -> Option<Ground> {
        let sound = |v: &[f64]| v.iter().all(|v| v.is_finite() && *v > 0.0);
        if maps.len() > MAPS
            || !(sound(&[detail.least])
                && detail.fades >= 0.0
                && detail.fades.is_finite()
                && detail.near.iter().all(|v| v.is_finite()))
        {
            return None;
        }
        if rough.is_some_and(|r| !(sound(&[r.size, r.height, r.keeps]) && r.keeps <= 1.0))
            || craters.is_some_and(|c| !(sound(&[c.size, c.crowded]) && c.crowded <= 1.0))
        {
            return None;
        }
        let sizes = |size: f64| {
            (0..SIZES)
                .map(move |n| (n, size * 0.5f64.powi(n as i32)))
                .take_while(|s| s.1 >= detail.least * (1.0 - 1e-9))
        };
        let mut layers = Vec::new();
        let mut layer = |n: u32, size: f64, most: f64, steep: f64, kind: Kind, salt: u64| {
            let seed = mix(seed ^ salt, n as i64, 0x51);
            // Each size turned by another angle, so that no two nets line up: t is the tangent of half of it.
            let t = 0.2 + 0.6 * part(seed);
            let turn = [(1.0 - t * t) / (1.0 + t * t), 2.0 * t / (1.0 + t * t)];
            let shift = [16_256.0 * part(mix(seed, 1, 0)), 16_256.0 * part(mix(seed, 2, 0))];
            let until =
                maps.iter().skip(1).position(|m| m.step < size).map_or(maps.len(), |k| k + 1);
            layers.push(Layer {
                size,
                most,
                steep: steep * (turn[0].abs() + turn[1].abs()),
                kind,
                turn,
                shift,
                seed,
                until,
                ring: 0,
            });
        };
        if let Some(r) = rough {
            for (n, size) in sizes(r.size) {
                let most = r.height * r.keeps.powi(n as i32) / TYPICAL;
                layer(n, size, most, 2.0 * most / size, Kind::Bumps, 0x726f);
            }
        }
        if let Some(c) = craters {
            // The largest have an outer radius of half a square.
            for (n, size) in sizes(c.size * 2.0 / ACROSS) {
                layer(n, size, 0.5 * DEPTH * size, STEEP * DEPTH, Kind::Craters, 0x6372);
            }
        }
        layers.sort_by(|a, b| b.size.partial_cmp(&a.size).unwrap_or(Greater));
        let chance = Chance::new(seed, craters.map_or(0.0, |c| c.crowded));
        Some(
            Ground {
                maps,
                rings: Vec::new(),
                layers,
                chance,
                sums: Vec::new(),
                kinds: [Vec::new(), Vec::new()],
                bumps: Vec::new(),
                first: [Vec::new(), Vec::new()],
                detail,
            }
            .summed(),
        )
    }
    fn summed(mut self) -> Ground {
        // Fading out makes slopes too: 4 in what fades, at most, and 1.5 over each rim.
        let rims: f64 = self.maps.iter().skip(1).chain(&self.rings).map(|m| 1.5 / m.rim).sum();
        self.sums = vec![[0.0; 2]];
        let mut to = [0.0; 2];
        for l in &mut self.layers {
            to = [
                to[0] + l.most,
                to[1] + l.steep + l.most * (4.0 * self.detail.fades / l.size + rims),
            ];
            self.sums.push(to);
            l.ring =
                self.rings.iter().position(|m| m.step * FINE <= l.size).unwrap_or(self.rings.len());
        }
        self.bumps = vec![0];
        self.kinds = [true, false].map(|bumps| {
            let (mut to, mut all) = ([0.0; 2], Vec::new());
            for (i, l) in self
                .layers
                .iter()
                .enumerate()
                .filter(|(_, l)| matches!(l.kind, Kind::Bumps) == bumps)
            {
                all.push((i, to));
                to = [to[0] + if bumps { 1.0 } else { RIM } * l.most, to[1] + l.most];
            }
            all.push((self.layers.len(), to));
            all
        });
        for l in &self.layers {
            self.bumps.push(
                self.bumps[self.bumps.len() - 1] + usize::from(matches!(l.kind, Kind::Bumps)),
            );
        }
        self.first = [
            (0..=self.maps.len()).map(|k| self.layers.partition_point(|l| l.until <= k)).collect(),
            (0..self.rings.len()).map(|k| self.layers.partition_point(|l| l.ring <= k)).collect(),
        ];
        self
    }

    /// Ground much quicker to meet: detail is worked out beforehand on rings of
    /// `n` by `n` heights round `near`, each twice as wide and as coarse as the
    /// last, out to `far` metres. A ring has bumps down to its own step, the
    /// finest of them no better than its heights can follow, so the ground is not
    /// quite the one without rings, though the same for every ray. What is finer
    /// than the ring it lies in is still worked out as rays come by. A ring takes
    /// about 6·n² bytes.
    pub fn with_rings(mut self, n: usize, far: f64) -> Ground {
        let (n, count) = self.rings(n, far);
        let Some(mut step) = self.finest(n) else { return self };
        self.rings.clear();
        let mut rings = Vec::new();
        let [u, v, _] = self.detail.near;
        for _ in 0..count {
            let half = 0.5 * (n - 1) as f64 * step;
            let corner = [u - half, v - half];
            let count = self.layers.partition_point(|l| l.size >= step * FINE);
            let rows = spectra::host::map(n, |j| {
                (0..n)
                    .map(|i| {
                        self.detail(
                            corner[0] + i as f64 * step,
                            corner[1] + j as f64 * step,
                            0..count,
                            None,
                        )[0] as f32
                    })
                    .collect::<Vec<f32>>()
            });
            rings.extend(Map::new(corner, step, n, n, rows.concat()));
            step *= 2.0;
        }
        rings.reverse();
        for k in 0..rings.len() {
            rings[k].apart = apart(&rings[k], k.checked_sub(1).map(|j| &rings[j]));
        }
        self.rings = rings;
        self.summed()
    }

    pub fn bytes(&self) -> usize {
        self.maps.iter().chain(&self.rings).map(Map::bytes).sum::<usize>()
            + self.layers.len() * std::mem::size_of::<Layer>()
            + self.chance.nets.iter().map(|n| 4 * n.len()).sum::<usize>()
            + 16 * self.chance.craters.len()
    }
    pub fn maps(&self) -> &[Map] {
        &self.maps
    }

    /// How much of a layer is left at a distance whose square is `d2`: all of it
    /// from twice the size that fades out there, by the square so that it needs no root.
    fn left(&self, l: &Layer) -> f64 {
        let k = self.detail.fades / l.size;
        k * k / 0.75
    }
    /// How many heights to a side `with_rings` makes of `n`, and how many rings.
    pub fn rings(&self, n: usize, far: f64) -> (usize, usize) {
        // Odd, so that every other knot of a ring is one of the next coarser.
        let n = n.max(16) | 1;
        let (Some(first), Some(mut step)) = (self.layers.first(), self.finest(n)) else {
            return (n, 0);
        };
        let mut count = 0;
        while step * FINE <= first.size {
            count += 1;
            if 0.4 * (n - 1) as f64 * step >= far {
                break;
            }
            step *= 2.0;
        }
        (n, count)
    }
    /// Step of the finest ring. Closer than it is high up nothing has to be finer.
    fn finest(&self, n: usize) -> Option<f64> {
        Some((self.layers.last()?.size / FINE).max(5.0 * self.detail.near[2].abs() / n as f64))
    }

    /// Which maps, rings and layers a box has, if they are few.
    #[inline]
    fn place(&self, r: Spot) -> Option<Local<'_>> {
        let (k, true) = finest(&self.maps, true, r).unwrap_or((0, true)) else { return None };
        let map = self.maps.get(k);
        let mut out = Local {
            of: self,
            map,
            ring: None,
            below: None,
            rim: false,
            layers: map.map_or(0, |_| self.first[0][k])..self.layers.len(),
            shared: 0,
            bend: [0.0; 3],
        };
        // Each ring is half as wide as the last, so a power of two says which are too small.
        let far = ((r.u - self.detail.near[0]).abs() - r.a)
            .max((r.v - self.detail.near[1]).abs() - r.b)
            .max(1e-300);
        let small = self
            .rings
            .first()
            .map_or(0, |m| {
                let wide = 0.5 * (m.nx - 1) as f64 * m.step * (1.0 + 1e-9) / far;
                (wide.to_bits() >> 52) as i64 - 1022
            })
            .clamp(0, self.rings.len() as i64);
        if let Some((k, whole)) = finest(&self.rings[..small as usize], false, r) {
            let taken = |k: Option<usize>| k.map_or(0, |k| self.first[1][k]);
            let below = k.checked_sub(1).filter(|_| !whole);
            (out.ring, out.rim, out.below) =
                (Some(&self.rings[k]), !whole, below.map(|j| &self.rings[j]));
            if out.below.is_some_and(|m| m.deep(r) <= m.rim) {
                return None;
            }
            out.layers.start = out.layers.start.max(taken(if whole { Some(k) } else { below }));
            if !whole {
                out.shared = taken(Some(k));
            }
        }
        Some(out)
    }

    /// What layers add, `rings` of which have been left out by where rings are.
    fn detail(
        &self,
        u: f64,
        v: f64,
        some: std::ops::Range<usize>,
        rings: Option<&Shares<[f64; 3]>>,
    ) -> [f64; 3] {
        let maps = share_at(&self.maps, true, u, v).1;
        self.free(u, v, some, |_, l| {
            let (free, also) =
                (maps.of(l.until)?, rings.map_or(Some([1.0, 0.0, 0.0]), |r| r.of(l.ring))?);
            Some(if also != [1.0, 0.0, 0.0] { product(free, also) } else { free })
        })
    }
    /// The same, `share` of each left by maps and rings.
    #[inline]
    fn free(
        &self,
        u: f64,
        v: f64,
        some: std::ops::Range<usize>,
        share: impl Fn(usize, &Layer) -> Option<[f64; 3]>,
    ) -> [f64; 3] {
        let (du, dv) = (u - self.detail.near[0], v - self.detail.near[1]);
        let d2 = du * du + dv * dv + self.detail.near[2] * self.detail.near[2];
        let gone = self.detail.fades * self.detail.fades * d2;
        let mut h = [0.0; 3];
        for i in some {
            let l = &self.layers[i];
            if l.size * l.size <= gone {
                break;
            }
            let Some(mut free) = share(i, l) else { continue };
            let k = self.left(l);
            let (f, d) = ease(k * d2 - 1.0 / 3.0);
            if f > 0.0 {
                free = product(free, [1.0 - f, -2.0 * d * k * du, -2.0 * d * k * dv]);
            }
            h = sum(h, product(free, l.at(&self.chance, u, v)));
        }
        h
    }
    /// Layers that are not gone for good at that distance.
    fn alive(&self, d2: f64) -> usize {
        let gone = self.detail.fades * self.detail.fades * d2;
        self.layers.partition_point(|l| l.size * l.size > gone)
    }
}

/// How much of a place maps leave to detail that map k and all finer ones have
/// of their own: nothing before `from` and all of it after, or else as `mixed` says.
struct Shares<T> {
    from: usize,
    mixed: Vec<T>,
}
impl<T: Copy + One> Shares<T> {
    #[inline]
    fn of(&self, k: usize) -> Option<T> {
        if !self.mixed.is_empty() {
            self.mixed.get(k).copied()
        } else if k < self.from {
            None
        } else {
            Some(T::ONE)
        }
    }
}
trait One {
    const ONE: Self;
}
impl One for [f64; 3] {
    const ONE: [f64; 3] = [1.0, 0.0, 0.0];
}
impl One for Over {
    const ONE: Over = Over::ONE;
}

/// The finest map that has a box in it, at least partly, and whether wholly. With `all` the first is everywhere.
fn finest(maps: &[Map], all: bool, r: Spot) -> Option<(usize, bool)> {
    maps.iter().enumerate().rev().find_map(|(k, m)| {
        if all && k == 0 {
            return Some((0, true));
        }
        let [a, b] = m.area();
        let inside = |rim: f64| (r.u - a[0] - rim).min(b[0] - r.u - rim) - r.a;
        let deep = |rim: f64| inside(rim).min((r.v - a[1] - rim).min(b[1] - r.v - rim) - r.b);
        if deep(m.rim) > 0.0 {
            return Some((k, true));
        }
        (deep(0.0) + 2.0 * r.a.max(r.b) > 0.0).then_some((k, false))
    })
}

/// The finest map that has all of a box to itself.
fn finest_whole(maps: &[Map], r: Spot) -> Option<usize> {
    (0..maps.len()).rev().find(|k| finest(&maps[*k..=*k], false, r).is_some_and(|f| f.1))
}

/// Maps in one another at a point: from the finest up, each leaves what it doesn't cover to the ones below.
fn share_at(maps: &[Map], all: bool, u: f64, v: f64) -> ([f64; 3], Shares<[f64; 3]>) {
    let Some((k, whole)) = finest(maps, all, Spot { u, v, a: 0.0, b: 0.0 }) else {
        return ([0.0; 3], Shares { from: 0, mixed: Vec::new() });
    };
    if whole {
        return (maps[k].at(u, v), Shares { from: k + 1, mixed: Vec::new() });
    }
    let (mut h, mut left) = ([0.0; 3], [1.0, 0.0, 0.0]);
    let mut mixed = vec![left; maps.len() + 1];
    for (k, m) in maps.iter().enumerate().rev() {
        let p = if k == 0 && all { [1.0, 0.0, 0.0] } else { m.part_at(u, v) };
        if p[0] > 0.0 && left[0] > 0.0 {
            h = sum(h, product(product(left, p), m.at(u, v)));
        }
        left = product(left, [1.0 - p[0], -p[1], -p[2]]);
        mixed[k] = left;
    }
    (h, Shares { from: 0, mixed })
}

/// The same over a box.
fn share_over(maps: &[Map], all: bool, r: Spot) -> (Over, Shares<Over>) {
    let Some((k, whole)) = finest(maps, all, r) else {
        return (Over::ZERO, Shares { from: 0, mixed: Vec::new() });
    };
    if whole {
        return (maps[k].over(r), Shares { from: k + 1, mixed: Vec::new() });
    }
    let (mut parts, mut left) = (Vec::with_capacity(4), Over::ONE);
    let mut mixed = vec![left; maps.len() + 1];
    for (k, m) in maps.iter().enumerate().rev() {
        let p = if left == Over::ZERO {
            Over::ZERO
        } else if k == 0 && all {
            Over::ONE
        } else {
            m.part(r)
        };
        if p != Over::ZERO {
            parts.push((left.by(p, r), m.over(r)));
        }
        left = if p == Over::ONE {
            Over::ZERO
        } else if p == Over::ZERO {
            left
        } else {
            left.by(p.rest(), r)
        };
        mixed[k] = left;
    }
    if left != Over::ZERO {
        parts.push((left, Over::ZERO));
    }
    // Shares add up to one, so only what the maps differ by counts. Or plainly:
    // between the lowest and the highest of them.
    let mid = parts[0].1.h;
    let blend = parts
        .iter()
        .fold(Over::even(mid), |a, (p, h)| a.plus(p.by(Over { h: h.h - mid, ..*h }, r)));
    let (lo, hi) = parts.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), (_, h)| {
        let e = h.reach(r);
        (lo.min(h.h - e), hi.max(h.h + e))
    });
    (
        if blend.err < 0.5 * (hi - lo) { blend } else { Over::between(lo, hi, ANY) },
        Shares { from: 0, mixed },
    )
}

/// The ground in a small box where one map is all there is, and of the rings
/// one, or one that takes over from another: what `Ground::at` adds up there.
pub struct Local<'a> {
    of: &'a Ground,
    map: Option<&'a Map>,
    ring: Option<&'a Map>,
    /** the ring below, where that one takes over */
    below: Option<&'a Map>,
    rim: bool,
    layers: std::ops::Range<usize>,
    /** layers before this one are in the ring that takes over */
    shared: usize,
    /** most that maps and rings bend, how fast that can change, and what of it is from one ring taking over */
    bend: [f64; 3],
}

/// What a ray asks at a place: how long it can go on, and about how long it
/// thinks; only which side of the ground it is on; or everything.
#[derive(Clone, Copy, PartialEq)]
pub enum Ask {
    Way(f64),
    Side,
    All,
}

/// What it learns.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    /** how far it is above the ground, or below if it was there: `all` of it, or without the finest detail */
    pub gap: Gap,
    pub all: bool,
    /** how long it will be before it can meet the ground */
    pub clear: f64,
    /** when it is sure to have met it, once */
    pub met: Option<f64>,
}

/// A ray at a place: how high it is, where over the ground, how fast both change;
/// most that all else than the ground bends its gap, and by how much its way can turn.
pub struct Passing {
    pub up: f64,
    pub climb: f64,
    pub at: [f64; 2],
    pub way: [f64; 2],
    pub bend: f64,
    pub turn: f64,
    pub round: f64,
    pub above: bool,
}

/// A ray's gap: how large it is, how fast it grows, how fast that does here and
/// how far off that can be, how fast that can change, and the most it can bend at all.
#[derive(Clone, Copy, Debug)]
pub struct Gap {
    pub size: f64,
    pub grows: f64,
    pub bent: f64,
    pub off: f64,
    pub jerk: f64,
    pub bend: f64,
}

impl Gap {
    /// Most that it bends down on its way to `s`, as good as evenly.
    #[inline]
    fn down(&self, s: f64) -> f64 {
        (self.off - self.bent + self.jerk * s / 3.0).clamp(0.0, self.bend)
    }
    /// How long until it is nothing, as far as is known here.
    pub fn root(&self) -> f64 {
        -2.0 * self.size
            / (self.grows
                + (self.grows * self.grows - 2.0 * self.size * self.bent)
                    .max(0.0)
                    .sqrt()
                    .copysign(self.grows))
    }
    /// How far off a guess at the gap can be, made from what is known here, `s` from here.
    pub fn doubt(&self, s: f64) -> f64 {
        let s = s.abs();
        s * s * (0.5 * self.off + self.jerk * s / 6.0)
    }
    /// How long it stays above nothing, if that is `about` as long.
    #[inline]
    fn lasts(&self, about: f64) -> f64 {
        const TRY: A64 = A64([0.0625, 0.125, 0.25, 0.5, 1.0, 2.0, 4.0, 8.0]);
        // Bent down it is lowest at an end, and bent up it is above a straight line.
        let (none, half) = (F64::splat(0.0), F64::splat(0.5));
        let by = F64::load(&TRY) * F64::splat(about);
        let down = F64::splat(self.off - self.bent) + F64::splat(self.jerk / 3.0) * by;
        let (straight, half) =
            (F64::splat(self.size) + by * F64::splat(self.grows), half * down * by * by);
        let ok = (none.lt(straight) & none.lt(straight - half)).bits();
        let k = ok.trailing_ones() as usize;
        let to = |s: f64, bend: f64| until(self.size, self.grows, bend).min(s);
        if k == 0 {
            return to(f64::INFINITY, self.bend);
        }
        let least = TRY.0[k - 1] * about;
        if k == 8 {
            return least;
        }
        to(2.0 * least, self.down(2.0 * least)).max(least)
    }
}

/// How long `gap` + `grows`·s − `bend`·s²/2 stays above nothing.
#[inline]
fn until(gap: f64, grows: f64, bend: f64) -> f64 {
    let root = (grows * grows + 2.0 * bend * gap).sqrt();
    if grows >= 0.0 {
        (grows + root) / (bend + 1e-300)
    } else {
        2.0 * gap / (root - grows)
    }
}

impl Local<'_> {
    /// Maps, and rings, and how much is left of layers that the ring which takes over has.
    #[inline]
    fn smooth(&self, u: f64, v: f64) -> ([f64; 3], [f64; 3], [f64; 3]) {
        let level = [0.0; 3];
        let (h, one) = (self.map.map_or(level, |m| m.at(u, v)), [1.0, 0.0, 0.0]);
        let Some(ring) = self.ring else { return (h, level, one) };
        if !self.rim {
            return (h, ring.at(u, v), one);
        }
        let p = ring.part_at(u, v);
        let left = [1.0 - p[0], -p[1], -p[2]];
        (
            h,
            sum(product(p, ring.at(u, v)), self.below.map_or(level, |m| product(left, m.at(u, v)))),
            left,
        )
    }
    fn at(&self, u: f64, v: f64) -> [f64; 3] {
        let (h, ring, left) = self.smooth(u, v);
        sum(
            sum(h, ring),
            self.of.free(u, v, self.layers.clone(), |i, _| {
                Some(if i < self.shared { left } else { [1.0, 0.0, 0.0] })
            }),
        )
    }
    /// Takes no more detail than the answer needs.
    pub fn look(&self, p: &Passing, ask: Ask) -> Look {
        let ([u, v], way, sign, g) = (p.at, p.way, if p.above { 1.0 } else { -1.0 }, self.of);
        let [wu, wv] = way;
        let wide = (wu.abs() + wv.abs()) * p.turn;
        let (wide2, long) = (wide * wide, (wu * wu + wv * wv).sqrt() * p.turn);
        // As `smooth` has it.
        let level = [0.0; 3];
        let (mut h, mut left) = (self.map.map_or(level, |m| m.along(p.at, way)), [1.0, 0.0]);
        if let Some(ring) = self.ring {
            let mut b = ring.along(p.at, way);
            if self.rim {
                let (q, a) = (ring.part_at(u, v), self.below.map_or(level, |m| m.along(p.at, way)));
                left = [1.0 - q[0], -(q[1] * wu + q[2] * wv)];
                b = [
                    q[0] * b[0] + left[0] * a[0],
                    q[0] * b[1] + left[0] * a[1] + left[1] * (a[0] - b[0]),
                    q[0] * b[2] + left[0] * a[2],
                ];
            }
            h = sum(h, b);
        }
        let bend = p.bend + self.bend[0] * wide2;
        let mut gap = Gap {
            size: sign * (p.up - h[0]),
            grows: sign * (p.climb - h[1]),
            bent: -sign * h[2],
            off: p.bend + self.bend[2] * wide2,
            jerk: self.bend[1] * wide2 * wide,
            bend,
        };
        // How long the craters that it is among are all there are.
        let mut held = f64::INFINITY;
        let about = if let Ask::Way(about) = ask { about } else { 0.0 };
        let least = |gap: &Gap, size: f64, held: f64| {
            Gap { size, off: gap.off + gap.bend * (p.turn * p.turn - 1.0), ..*gap }
                .lasts(about)
                .min(held)
                * (1.0 - 1e-9)
        };
        let (du, dv) = (u - g.detail.near[0], v - g.detail.near[1]);
        let (d2, dd) =
            (du * du + dv * dv + g.detail.near[2] * g.detail.near[2], 2.0 * (du * wu + dv * wv));
        let side = usize::from(!p.above);
        // The next of either kind, and the end of them.
        let (from, to) = (g.bumps[self.layers.start], g.bumps[self.layers.end]);
        let (mut next, end) = ([from, self.layers.start - from], [to, self.layers.end - to]);
        let rest = |next: [usize; 2], kind: usize, side: usize| {
            (g.kinds[kind][end[kind]].1[side] - g.kinds[kind][next[kind]].1[side]) * (1.0 + 1e-9)
        };
        while next != end {
            let open = [rest(next, 0, side), rest(next, 1, side)];
            let all = open[0] + open[1];
            let sure = gap.size - all - p.round;
            if sure > 0.0 {
                match ask {
                    Ask::Way(_) if all < 1.6 * sure => {
                        return Look { gap, all: false, clear: least(&gap, sure, held), met: None }
                    }
                    Ask::Side => return Look { gap, all: false, clear: 0.0, met: None },
                    _ => {}
                }
            } else if ask == Ask::Side
                && gap.size + rest(next, 0, 1 - side) + rest(next, 1, 1 - side) + p.round < 0.0
            {
                return Look { gap, all: false, clear: 0.0, met: None };
            }
            // First the kind that leaves more open.
            let kind = usize::from(next[0] == end[0] || next[1] < end[1] && open[1] > open[0]);
            let i = g.kinds[kind][next[kind]].0;
            next[kind] += 1;
            let l = &g.layers[i];
            let [c, s] = l.turn;
            let k = 1.0 / l.size;
            let ((x, y), (wx, wy)) = (l.own(u, v), ((c * wu - s * wv) * k, (s * wu + c * wv) * k));
            let (i0, j0) = (x.floor(), y.floor());
            // Height, slope and bend, the most that can be, and the most that that can change.
            let (h, most, jerk) = match l.kind {
                Kind::Bumps => {
                    let w = (wx.abs() + wy.abs()) * p.turn;
                    (
                        smooth_along(
                            &g.chance.knots(i0 as i64 - 1, j0 as i64 - 1),
                            [x - i0, y - j0],
                            [wx, wy],
                        )
                        .map(|h| h * l.most),
                        4.0 * l.most * w * w,
                        8.0 * l.most * w * w * w,
                    )
                }
                Kind::Craters => {
                    // A little way into the next square its crater is as good as nothing.
                    let left = |x: f64, i: f64, w: f64| {
                        if w > 0.0 {
                            (i + 1.0001 - x) / w
                        } else if w < 0.0 {
                            (i - 0.0001 - x) / w
                        } else {
                            f64::INFINITY
                        }
                    };
                    held = held.min(left(x, i0, wx).min(left(y, j0, wy)) * (2.0 - p.turn));
                    let Some((cx, cy, r, deep)) = l.crater(&g.chance, i0 as i64, j0 as i64) else {
                        continue;
                    };
                    let (dx, dy, k2) = (x - cx, y - cy, 1.0 / (r * r));
                    let (d, toward, by, w) =
                        (dx * dx + dy * dy, dx * wx + dy * wy, dx * wy - dy * wx, long * k);
                    // It passes this one by.
                    if d * k2 >= 1.0 && (toward >= 0.0 || by * by * k2 >= w * w) {
                        continue;
                    }
                    let (deep, x, dx, w) = (deep * l.size, d * k2, 2.0 * toward * k2, w / r);
                    let h = if x < 1.0 {
                        let q = 1.0 - x;
                        let q3 = q * q * q;
                        let (h, dh) = bowl(x);
                        [
                            h * deep,
                            dh * dx * deep,
                            (q3 * (187.5 * x - 82.5) * dx * dx
                                + dh * 2.0 * (wx * wx + wy * wy) * k2)
                                * deep,
                        ]
                    } else {
                        level
                    };
                    (h, BEND * deep * w * w, JERK * deep * w * w * w)
                }
            };
            // What is left of it here, as `Ground::free` has it.
            let [mut f, mut df] = if i < self.shared { left } else { [1.0, 0.0] };
            let fade = g.left(l);
            if fade * d2 > 1.0 / 3.0 {
                let (e, de) = ease(fade * d2 - 1.0 / 3.0);
                (f, df) = (f * (1.0 - e), df * (1.0 - e) - f * de * fade * dd);
            }
            let fades = g.detail.fades * k
                + if i < self.shared { 1.0 / self.ring.map_or(1.0, |r| r.rim) } else { 0.0 };
            let more = fades * (8.0 * l.steep + 47.0 * fades * l.most) * wide2;
            gap = Gap {
                size: gap.size - sign * f * h[0],
                grows: gap.grows - sign * (f * h[1] + df * h[0]),
                bent: gap.bent - sign * f * h[2],
                off: gap.off + more,
                jerk: gap.jerk + jerk + 4.0 * fades * wide * most,
                bend: gap.bend + most + more,
            };
        }
        gap.off += gap.bend * (p.turn * p.turn - 1.0);
        let Ask::Way(_) = ask else { return Look { gap, all: true, clear: 0.0, met: None } };
        let clear = least(&gap, (gap.size - p.round).max(0.0), held);
        // Growing less and less sure to, it is through before it could turn.
        let through = -2.0 * gap.size / gap.grows;
        let up = (gap.off + gap.bent + 0.5 * gap.jerk * through).clamp(0.0, gap.bend);
        let met = (gap.size > 0.0
            && gap.grows < 0.0
            && through < held
            && 2.0 * gap.size * up < 0.99 * gap.grows * gap.grows)
            .then_some(through);
        Look { gap, all: true, clear, met }
    }
}

impl Height for Ground {
    fn local(&self, r: Spot) -> Option<Local<'_>> {
        let mut out = self.place(r)?;
        let bend = |m: Option<&Map>| {
            m.map_or([0.0; 2], |m| {
                let b = m.bend(r) * (1.0 + 1e-9);
                [b, 2.0 * b / m.step]
            })
        };
        let (a, b, c) = (bend(out.map), bend(out.ring), bend(out.below));
        out.bend = [a[0] + b[0].max(c[0]), a[1] + b[1].max(c[1]), 0.0];
        if let (Some(m), true) = (out.ring, out.rim) {
            // It takes over by p, d from the other: 2·p'·d' + p"·d.
            let more = (3.0 * m.apart[1] + 6.0 * m.apart[0] / m.rim) / m.rim;
            out.bend = [out.bend[0] + more, out.bend[1] + 1.5 / m.rim * (b[0] + c[0]), more];
        }
        let near = |x: f64, k: usize, a: f64| ((x - self.detail.near[k]).abs() - a).max(0.0);
        let (u, v) = (near(r.u, 0, r.a), near(r.v, 1, r.b));
        out.layers.end = out
            .layers
            .start
            .max(self.alive(u * u + v * v + self.detail.near[2] * self.detail.near[2]));
        Some(out)
    }
    fn squares(&self, low: [f64; 2], high: [f64; 2]) -> Option<([f64; 2], f64, f64)> {
        // Rings lie round one place, and the first map holds all there is.
        let (mid, mut half) = match (self.rings.last(), self.maps.first()) {
            (Some(r), _) => ([self.detail.near[0], self.detail.near[1]], SQUARE as f64 * r.step),
            (None, Some(m)) => {
                let mut half = 0.5 * SQUARE as f64 * m.step;
                while 2.0 * half < (m.nx.max(m.ny) - 1) as f64 * m.step {
                    half *= 2.0;
                }
                (m.corner.map(|c| c + half), half)
            }
            (None, None) => return None,
        };
        while (0..2).any(|k| (low[k] - mid[k]).abs().max((high[k] - mid[k]).abs()) > half) {
            half *= 2.0;
        }
        // Slopes of all there is, and what taking over from one another adds to them.
        let all: Vec<_> = self.maps.iter().map(Map::all).collect();
        let span = all.iter().fold(f64::NEG_INFINITY, |h, a| h.max(a[1]))
            - all.iter().fold(f64::INFINITY, |l, a| l.min(a[0]));
        let maps = all.iter().fold(0.0, |s, a| a[2].max(s))
            + self.maps.iter().skip(1).map(|m| 3.0 * span / m.rim).sum::<f64>();
        let rings: f64 =
            self.rings.iter().map(|m| 2.0 * m.apart[1] + 3.0 * m.apart[0] / m.rim).sum();
        Some((mid, half, maps + rings + 2.0 * self.sums[self.layers.len()][1]))
    }
    fn finer(&self, r: Spot) -> bool {
        self.maps.iter().chain(&self.rings).any(|m| {
            let [a, b] = m.area();
            // Half as much again, for those that do not fall in.
            r.a > 0.75 * SQUARE as f64 * m.step
                && r.u + r.a > a[0]
                && r.u - r.a < b[0]
                && r.v + r.b > a[1]
                && r.v - r.b < b[1]
        })
    }
    fn at(&self, u: f64, v: f64) -> [f64; 3] {
        if let Some(l) = self.place(Spot { u, v, a: 0.0, b: 0.0 }) {
            return l.at(u, v);
        }
        let (h, _) = share_at(&self.maps, true, u, v);
        let (ring, rings) = share_at(&self.rings, false, u, v);
        sum(sum(h, ring), self.detail(u, v, 0..self.layers.len(), Some(&rings)))
    }

    fn over(&self, r: Spot, settled: &dyn Fn(&Over, [f64; 2]) -> bool) -> Over {
        let (mut out, maps) = share_over(&self.maps, true, r);
        if let Some((k, false)) = finest(&self.rings, false, r) {
            // Across an edge of rings: first what the coarser ring that holds
            // all of it says, and by how much finer ones can differ.
            let hold = finest_whole(&self.rings[..k], r);
            let from = hold.map_or(0, |j| j + 1);
            let start = self.layers.partition_point(|l| l.ring < from);
            let end = self.sums[self.layers.len()];
            let rest = self.rings[from..=k]
                .iter()
                .fold([end[0] - self.sums[start][0], end[1] - self.sums[start][1]], |a, m| {
                    [a[0] + m.apart[0], a[1] + m.apart[1] + 1.5 * m.apart[0] / m.rim]
                })
                .map(|v| v * (1.0 + 1e-9));
            let rough = hold.map_or(out, |j| out.plus(self.rings[j].over(r)));
            if settled(&rough, rest) || r.a.max(r.b) > self.rings[k].rim {
                return rough.plus(Over { h: 0.0, s: [0.0; 2], err: rest[0], tilt: [rest[1]; 2] });
            }
        }
        let (ring, rings) = share_over(&self.rings, false, r);
        out = out.plus(ring);
        let (du, dv, up) =
            (r.u - self.detail.near[0], r.v - self.detail.near[1], self.detail.near[2]);
        let (nu, nv) = ((du.abs() - r.a).max(0.0), (dv.abs() - r.b).max(0.0));
        let alive = self.alive(nu * nu + nv * nv + up * up);
        let end = self.sums[alive];
        let d2 = Over {
            h: du * du + dv * dv + up * up,
            s: [2.0 * du, 2.0 * dv],
            err: r.a * r.a + r.b * r.b,
            tilt: [2.0 * r.a, 2.0 * r.b],
        };
        // The farthest corner says which are too big to have begun to fade.
        let whole = 4.0
            * self.detail.fades
            * self.detail.fades
            * (d2.h + d2.s[0].abs() * r.a + d2.s[1].abs() * r.b + d2.err);
        for (l, sum) in self.layers[..alive].iter().zip(&self.sums) {
            let (Some(mut free), Some(also)) = (maps.of(l.until), rings.of(l.ring)) else {
                continue;
            };
            free = free.by(also, r);
            if free.h == 0.0 && free == Over::ZERO {
                continue;
            }
            // Sums of what comes later, by what came before, are right to a few last digits.
            let rest = [(end[0] - sum[0]) * (1.0 + 1e-9), (end[1] - sum[1]) * (1.0 + 1e-9)];
            // In a box larger than its bumps a layer can be anywhere in its limits, and so can all smaller ones.
            if r.a + r.b > l.size || settled(&out, rest) {
                return out.plus(Over { h: 0.0, s: [0.0; 2], err: rest[0], tilt: [rest[1]; 2] });
            }
            let o = l.over(&self.chance, r);
            if l.size * l.size < whole {
                let y = d2.times(self.left(l));
                free = free.by(eased(Over { h: y.h - 1.0 / 3.0, ..y }, r).rest(), r);
            }
            out = out.plus(if free.h == 1.0 { free.by(o, r) } else { o.by(free, r) });
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use spectra::Rng;

    fn map(n: usize, step: f64) -> Map {
        let bumps = Ground::new(
            vec![],
            Some(Rough { size: 8.0 * step, height: step, keeps: 0.6 }),
            Some(Craters { size: 12.0 * step, crowded: 0.7 }),
            Detail { least: step, near: [0.0; 3], fades: 0.0 },
            5,
        )
        .unwrap();
        let half = 0.5 * (n - 1) as f64 * step;
        Map::new(
            [-half, -half],
            step,
            n,
            n,
            (0..n * n)
                .map(|k| {
                    let (u, v) = ((k % n) as f64 * step, (k / n) as f64 * step);
                    (bumps.at(u, v)[0] + 0.3 * u - 100.0) as f32
                })
                .collect(),
        )
        .unwrap()
    }

    /// Of boxes that lie across squares, at every level, and up to the map's edge.
    #[test]
    fn squares_hold_the_surface() {
        let m = map(98, 0.5);
        let mut rng = Rng::new(1, 0, 0, 0);
        let mut tight = [0.0f64; 8];
        for _ in 0..40_000 {
            let level = (rng.f64() * 8.0) as usize;
            let size = 0.5 * 0.1 * 2f64.powi(level as i32 + 1);
            // Middles near where squares of 4, 8, ... steps meet.
            let near = |x: f64| {
                ((x * 97.0 / 16.0).round() * 16.0 * 0.5 - 24.25 + size * (x * 977.0).fract())
                    .clamp(-24.25, 24.25)
            };
            let (u, v) = (near(rng.f64()), near(rng.f64()));
            let r = Spot { u, v, a: size * rng.f64(), b: size * rng.f64() };
            let o = m.over(r);
            for _ in 0..6 {
                let (x, y) = (
                    ((2.0 * rng.f64() - 1.0) * r.a + u).clamp(-24.25, 24.25) - u,
                    ((2.0 * rng.f64() - 1.0) * r.b + v).clamp(-24.25, 24.25) - v,
                );
                let [h, du, dv] = m.at(u + x, v + y);
                let off = (h - o.h - o.s[0] * x - o.s[1] * y).abs();
                assert!(off <= o.err + 1e-10, "{off} of {} in {r:?}", o.err);
                assert!(
                    (du - o.s[0]).abs() <= o.tilt[0] + 1e-10
                        && (dv - o.s[1]).abs() <= o.tilt[1] + 1e-10,
                    "slope in {r:?}"
                );
                if o.err > 0.0 {
                    tight[level] = tight[level].max(off / o.err);
                }
            }
        }
        println!("up to {tight:.2?} of what is allowed");
        assert!(tight.iter().all(|t| *t > 0.4), "{tight:?}");
    }

    #[test]
    fn rings_are_no_farther_apart_than_they_say() {
        for n in [64, 66] {
            let detail = Detail { least: 0.02, near: [1.0, 2.0, 0.1], fades: 0.001 };
            let g = Ground::new(
                vec![],
                Some(Rough { size: 4.0, height: 0.2, keeps: 0.5 }),
                Some(Craters { size: 3.0, crowded: 0.7 }),
                detail,
                5,
            )
            .unwrap()
            .with_rings(n, 40.0);
            assert!(g.rings.len() > 4);
            let mut rng = Rng::new(2, 0, 0, 0);
            for k in 0..g.rings.len() {
                let m = &g.rings[k];
                let mut most = [0.0f64; 2];
                for _ in 0..20_000 {
                    let [a, b] = m.area();
                    let (u, v) =
                        (a[0] + (b[0] - a[0]) * rng.f64(), a[1] + (b[1] - a[1]) * rng.f64());
                    let (x, y) =
                        (m.at(u, v), if k > 0 { g.rings[k - 1].at(u, v) } else { [0.0; 3] });
                    most = [most[0].max((x[0] - y[0]).abs()), most[1].max((x[1] - y[1]).abs())];
                }
                assert!(
                    most[0] <= m.apart[0] && most[1] <= m.apart[1],
                    "ring {k}: {most:?} of {:?}",
                    m.apart
                );
                assert!(
                    most[0] > 0.2 * m.apart[0] && most[1] > 0.1 * m.apart[1],
                    "ring {k}: {most:?} of {:?}",
                    m.apart
                );
            }
        }
    }

    /// Of rays high and low, up and down, whole and across the edges of rings:
    /// what one look says of the way ahead, by many small steps along it.
    #[test]
    fn looks_ahead_are_true() {
        let near = Detail { least: 0.02, near: [1.0, 2.0, 0.1], fades: 0.05 };
        let make = |rough, craters, detail, rings| {
            let g = Ground::new(vec![map(98, 0.5)], rough, craters, detail, 5).unwrap();
            if rings > 0 {
                g.with_rings(rings, 20.0)
            } else {
                g
            }
        };
        let (rough, craters) = (
            Some(Rough { size: 4.0, height: 0.2, keeps: 0.5 }),
            Some(Craters { size: 3.0, crowded: 0.9 }),
        );
        let far = Detail { fades: 0.001, ..near };
        for (k, g) in [
            make(None, None, near, 0),
            make(rough, None, near, 0),
            make(None, craters, far, 0),
            make(rough, craters, far, 64),
            make(rough, craters, near, 66),
            Ground::new(vec![], rough, None, far, 5).unwrap(),
        ]
        .iter()
        .enumerate()
        {
            let mut rng = Rng::new(4, 0, 0, 0);
            let (mut looks, mut mets, mut rims, mut tight) = (0, 0, 0, [0.0f64; 2]);
            for i in 0..60_000 {
                let (u, v, a) =
                    (40.0 * rng.f64() - 20.0, 40.0 * rng.f64() - 20.0, 6.283185307 * rng.f64());
                let (way, len) = ([a.cos(), a.sin()], 2f64.powf(-9.0 * rng.f64()));
                let (climb, above, size) =
                    (rng.f64() - 0.5, i % 3 != 0, 10f64.powf(-6.0 * rng.f64()));
                let r = Spot {
                    u: u + 0.5 * len * way[0],
                    v: v + 0.5 * len * way[1],
                    a: 0.5 * len * way[0].abs(),
                    b: 0.5 * len * way[1].abs(),
                };
                let Some(l) = g.local(r) else { continue };
                rims += i32::from(l.rim);
                let sign = if above { 1.0 } else { -1.0 };
                let up = g.at(u, v)[0] + sign * size;
                // The gap, how fast it grows and how fast that does, after s.
                let gap = |s: f64| {
                    let [h, du, dv] = g.at(u + s * way[0], v + s * way[1]);
                    (sign * (up + climb * s - h), sign * (climb - du * way[0] - dv * way[1]))
                };
                let bent = |s: f64| (gap(s + 1e-5).1 - gap(s - 1e-5).1) / 2e-5;
                let p = Passing {
                    up,
                    climb,
                    at: [u, v],
                    way,
                    bend: 0.0,
                    turn: 1.0,
                    round: 1e-12,
                    above,
                };
                let all = l.look(&p, Ask::All).gap;
                let (x, y) = gap(0.0);
                assert!(
                    (all.size - x).abs() < 1e-10
                        && (all.grows - y).abs() < 1e-9
                        && (all.bent - bent(0.0)).abs() <= all.off + 1e-3 * (1.0 + all.bend),
                    "ground {k}: {all:?}, not {x} {y} {}",
                    bent(0.0)
                );
                assert!((l.look(&p, Ask::Side).gap.size > 0.0) == (x > 0.0));
                let look = l.look(&p, Ask::Way(len * rng.f64()));
                let clear = look.clear.min(len);
                looks += 1;
                for j in 1..=16 {
                    let s = clear * j as f64 / 16.0;
                    assert!(
                        gap(s).0 >= -1e-11,
                        "ground {k}: {} after {s} of {clear}, {look:?}",
                        gap(s).0
                    );
                    let (off, most) = (
                        all.size + s * (all.grows + 0.5 * all.bent * s) - gap(s).0,
                        1e-10 + all.doubt(s),
                    );
                    // Where there are craters, only as long as it is among the same ones.
                    if matches!(k, 0 | 1 | 5) || look.all {
                        assert!(
                            off.abs() <= most,
                            "ground {k}: guessed {off} off after {s}, {most} at most, {all:?}"
                        );
                        tight[0] = tight[0].max(off.abs() / most);
                        tight[1] =
                            tight[1].max((bent(s).abs() - 1e-3 * (1.0 + all.bend)) / all.bend);
                    }
                }
                if let Some(t) = look.met.filter(|t| *t < len) {
                    mets += 1;
                    assert!(gap(t).0 < 1e-12);
                    let sides: Vec<bool> =
                        (0..=32).map(|j| gap(t * j as f64 / 32.0).0 > 0.0).collect();
                    assert!(
                        sides.windows(2).filter(|w| w[0] != w[1]).count() == 1,
                        "ground {k}: more than once, {look:?}"
                    );
                }
            }
            println!("ground {k}: {looks} looks, {rims} across rims, {mets} saw where they would meet it; up to {tight:.2?} of how far off and how bent it may be");
            assert!(looks > 20_000 && mets > 500 && tight[0] > 0.25 && tight[1] <= 1.0);
        }
    }
}
