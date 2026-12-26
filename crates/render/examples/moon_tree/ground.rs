//! The snow within 90 m of the tree. Broad forms are worked out on a grid; craters,
//! prints, ruts and what is finer are added where the mesh asks. The mesh is a tree of squares, small where the camera looks.
use crate::build::place;
use crate::kit::*;
use crate::vector::{vec3, Vec3};
use std::collections::HashMap;
use std::f64::consts::TAU;

pub const RIM: f64 = 90.0;
const LOW: f64 = -0.5;
const STEP: f64 = 0.10;
const N: usize = 1921; // -96..96
/// Eye of the camera the mesh is made for.
const EYE: [f64; 2] = [0.0, -31.0];

fn over(a: f64, b: f64, soft: f64) -> f64 {
    let h = (0.5 + 0.5 * (b - a) / soft).clamp(0.0, 1.0);
    mix(a, b, h) + soft * h * (1.0 - h)
}
fn hump(x: f64, y: f64, c: [f64; 2], wide: [f64; 2], turn: f64) -> f64 {
    let (s, k) = turn.to_radians().sin_cos();
    let (dx, dy) = (x - c[0], y - c[1]);
    let (u, v) = ((dx * k + dy * s) / wide[0], (dy * k - dx * s) / wide[1]);
    (-(u * u + v * v)).exp()
}

/// The long shapes under everything: where the ground swells and dips.
/// Drifts: x, y of the middle of the lip, the way the lip runs in degrees, half its length,
/// how wide, how high.
const DRIFTS: [[f64; 6]; 9] = [
    [-7.0, -11.0, 66.0, 9.0, 7.5, 0.34],
    [7.0, -16.5, 74.0, 9.0, 7.0, 0.30],
    [-15.0, 5.0, 60.0, 13.0, 8.0, 0.50],
    [15.0, 15.0, 70.0, 14.0, 9.0, 0.55],
    [-9.0, 24.0, 64.0, 17.0, 10.0, 0.80],
    [26.0, 34.0, 72.0, 18.0, 11.0, 0.90],
    [-28.0, 40.0, 60.0, 20.0, 12.0, 1.0],
    [6.0, 50.0, 68.0, 24.0, 13.0, 1.1],
    [-2.0, -21.5, 68.0, 7.0, 6.0, 0.22],
];
fn swell(x: f64, y: f64) -> f64 {
    let mut z = 0.0;
    // Before the tree it dips, so that we look at the rise the tree stands on.
    // It falls towards us, so that we look on the snow and not along it.
    let f = -3.2 - y;
    z -= 0.10 * (0.5 * (f + (f * f + 1.5).sqrt())).min(14.0);
    // The rise to the right that the trail comes over.
    z += 0.8 * hump(x, y, [21.0, 35.0], [20.0, 13.0], 12.0);
    z += 0.3 * hump(x, y, [15.0, 14.0], [12.0, 9.0], 30.0);
    // The long rise behind, and one far left.
    z += 0.8 * hump(x, y, [-14.0, 46.0], [30.0, 13.0], -7.0);
    z += 0.9 * hump(x, y, [-44.0, 22.0], [18.0, 20.0], 20.0);
    z += 0.7 * hump(x, y, [52.0, -4.0], [18.0, 24.0], 0.0);
    // Wide and slow.
    // Long low drifts, each with a lip on the side away from the Sun.
    for [px, py, turn, long, wide, high] in DRIFTS {
        let (s, c) = f64::to_radians(turn).sin_cos();
        let (dx, dy) = (x - px, y - py);
        let (b, a) = (dx * c + dy * s, dx * s - dy * c);
        // Its crest is bent like a bow, and wavers.
        let a = a + 0.045 * b * b / long * 2.0 + 0.35 * noise(b * 0.55 + px, py, 2.0);
        let e = (-(b / long).powi(2)).exp();
        // Up gently for `wide` metres, then down in a fifth of that, rounded at the lip.
        let up = ease(-wide, 0.15 * wide, a) * ease(0.30 * wide, 0.0, a);
        z += high * e * up;
    }
    let calm = 1.0 - 0.8 * hump(x, y, [0.0, 0.0], [6.0, 6.0], 0.0);
    z + calm
        * (0.50 * noise(x / 17.0 + 3.3, y / 13.0, 1.0) + 0.14 * noise(x / 7.5, y / 6.0 + 9.0, 2.0))
}
fn blur(v: &mut [f32], sigma: f64) {
    let r = (3.0 * sigma / STEP).ceil() as i64;
    let k: Vec<f32> =
        (-r..=r).map(|i| (-(i as f64 * STEP / sigma).powi(2) / 2.0).exp() as f32).collect();
    let s: f32 = k.iter().sum();
    let k: Vec<f32> = k.iter().map(|a| a / s).collect();
    for _ in 0..2 {
        // Along x, then turned; twice makes both ways.
        let mut o = vec![0f32; v.len()];
        std::thread::scope(|t| {
            for (c, part) in o.chunks_mut(N * N.div_ceil(4)).enumerate() {
                let (v, k) = (&*v, &k);
                t.spawn(move || {
                    for (i, o) in part.iter_mut().enumerate() {
                        // o is turned: its row is v's column.
                        let i = i + c * N * N.div_ceil(4);
                        let (x, y) = ((i / N) as i64, i % N);
                        *o = k
                            .iter()
                            .enumerate()
                            .map(|(j, k)| {
                                k * v[y * N + (x + j as i64 - r).clamp(0, N as i64 - 1) as usize]
                            })
                            .sum();
                    }
                });
            }
        });
        v.copy_from_slice(&o);
    }
}

/// Old small craters, softened by snow: x, y, radius, how fresh, salt. Many small ones and
/// few large, as on the Moon: their number falls with the square of their size.
pub struct Craters {
    all: Vec<[f64; 5]>,
    cells: Vec<Vec<u32>>,
}
impl Craters {
    const CELL: f64 = 6.0;
    const SIDE: usize = 32;
    fn new() -> Craters {
        let mut d = Dice(1972);
        let mut all: Vec<[f64; 5]> = vec![];
        for _ in 0..5200 {
            let (x, y) = (d.within(-92.0, 92.0), d.within(-40.0, 92.0));
            let r = (0.30 * d.unit().max(1e-6).powf(-0.5)).min(6.5);
            let (fresh, salt) = (d.within(0.25, 1.0), d.within(0.0, 99.0));
            // None where people stand and work, and only small ones close to it.
            let clear = |c: [f64; 2], keep: f64| (x - c[0]).hypot(y - c[1]) > keep + 1.7 * r;
            if clear([0.0, 0.0], 4.6)
                && clear(FIGURE, 0.9)
                && clear([11.5, 1.5], 2.6)
                && (r < 1.1 || clear([3.0, -4.0], 9.0))
            {
                all.push([x, y, r, fresh, salt]);
            }
        }
        let mut cells = vec![vec![]; Self::SIDE * Self::SIDE];
        for (i, c) in all.iter().enumerate() {
            let of = |v: f64| {
                (((v + 96.0) / Self::CELL).floor() as i64).clamp(0, Self::SIDE as i64 - 1) as usize
            };
            for b in of(c[1] - 2.3 * c[2])..=of(c[1] + 2.3 * c[2]) {
                for a in of(c[0] - 2.3 * c[2])..=of(c[0] + 2.3 * c[2]) {
                    cells[b * Self::SIDE + a].push(i as u32);
                }
            }
        }
        Craters { all, cells }
    }
    fn high(&self, x: f64, y: f64) -> f64 {
        let of = |v: f64| {
            (((v + 96.0) / Self::CELL).floor() as i64).clamp(0, Self::SIDE as i64 - 1) as usize
        };
        let mut z = 0.0;
        for i in &self.cells[of(y) * Self::SIDE + of(x)] {
            let [cx, cy, r, fresh, salt] = self.all[*i as usize];
            let (dx, dy) = ((x - cx) / r, (y - cy) / r);
            let t = dx.hypot(dy);
            if t > 2.2 {
                continue;
            }
            let k = 1.0 / t.max(1e-3);
            let t = t
                / (1.0
                    + 0.13 * noise(1.2 * dx * k, 1.2 * dy * k, salt)
                    + 0.06 * noise(3.1 * dx * k, 3.1 * dy * k, salt));
            let bowl = -0.185 * (1.0 - t * t).max(0.0).powf(1.25);
            let rim = 0.065
                * (-((t - 1.06) / if t < 1.06 { 0.20 } else { 0.42 }).powi(2)).exp()
                * (1.0 + 0.5 * noise(2.3 * dx, 2.3 * dy, salt + 4.0));
            z += r * fresh * (bowl + rim) * ease(2.2, 1.5, t);
        }
        z
    }
}

pub struct Ground {
    v: Vec<f32>,
    prints: Prints,
    drive: Drive,
    craters: Craters,
    off: f64,
}
impl Ground {
    pub fn new() -> Ground {
        let mut v = vec![0f32; N * N];
        std::thread::scope(|t| {
            for (c, part) in v.chunks_mut(N * N.div_ceil(4)).enumerate() {
                t.spawn(move || {
                    for (i, o) in part.iter_mut().enumerate() {
                        let i = i + c * N * N.div_ceil(4);
                        let (x, y) = ((i % N) as f64 * STEP - 96.0, (i / N) as f64 * STEP - 96.0);
                        *o = swell(x, y) as f32;
                    }
                });
            }
        });
        // Falling snow rounds what is under it: edges by a hand, hollows by more.
        let sharp = v.clone();
        blur(&mut v, 0.16);
        let mut wide = sharp;
        blur(&mut wide, 0.55);
        for (a, b) in v.iter_mut().zip(&wide) {
            *a = over(*a as f64, *b as f64 - 0.02, 0.05) as f32;
        }
        blur(&mut v, 0.12);
        let mut g = Ground {
            v,
            prints: Prints { all: vec![] },
            drive: Drive::new(),
            craters: Craters::new(),
            off: 0.0,
        };
        g.off = g.broad(0.0, 0.0);
        g.prints = Prints::new();
        g
    }
    /// A smooth curve through the grid.
    fn broad(&self, x: f64, y: f64) -> f64 {
        let (gx, gy) = (
            ((x + 96.0) / STEP).clamp(2.0, N as f64 - 4.0),
            ((y + 96.0) / STEP).clamp(2.0, N as f64 - 4.0),
        );
        let (i, j) = (gx.floor(), gy.floor());
        let w = |t: f64| {
            let s = 1.0 - t;
            [
                s * s * s / 6.0,
                (3.0 * t * t * t - 6.0 * t * t + 4.0) / 6.0,
                (3.0 * s * s * s - 6.0 * s * s + 4.0) / 6.0,
                t * t * t / 6.0,
            ]
        };
        let (a, b) = (w(gx - i), w(gy - j));
        let (i, j) = (i as usize - 1, j as usize - 1);
        let mut s = 0.0;
        for q in 0..4 {
            for p in 0..4 {
                s += a[p] * b[q] * self.v[(j + q) * N + i + p] as f64;
            }
        }
        s
    }
    /// Snow as it fell, without marks.
    pub fn calm(&self, x: f64, y: f64) -> f64 {
        let r = x.hypot(y);
        let mut z = self.broad(x, y) - self.off;
        // Loose powder: soft heads side by side, from a stride down to a hand, thick in places.
        let puff = |k: f64, x: f64, y: f64| {
            let a = noise(x, y, k);
            0.42 - (a * a + 0.004).sqrt()
        };
        let loose =
            (0.40 + 0.8 * noise(x / 4.2, y / 3.4, 21.0) + 0.45 * noise(x / 1.6, y / 1.4, 23.0))
                .clamp(0.10, 1.15);
        let calm = 1.0 - 0.5 * hump(x, y, FIGURE, [1.6, 1.6], 0.0) * 1.8;
        z += calm
            * loose
            * (0.045 * puff(3.0, x / 1.25, y / 1.0)
                + 0.016 * puff(5.0, x / 0.52 + 4.0, y / 0.44)
                + 0.0050 * puff(7.0, x / 0.21, y / 0.19 + 8.0));
        // Uneven ground under the snow, from a few metres down to a hand: the low Sun picks it out.
        // Calmer where the tree's own light falls and where things stand.
        let wild = (0.42 + 0.58 * ease(5.0, 11.0, r))
            * (1.0 - 0.85 * hump(x, y, [11.5, 1.5], [2.6, 2.6], 0.0))
            * (1.0 - 0.9 * hump(x, y, FIGURE, [1.3, 1.3], 0.0));
        let patch =
            (0.62 + 0.75 * noise(x / 6.3, y / 5.7, 41.0) + 0.3 * noise(x / 2.7, y / 2.7, 43.0))
                .clamp(0.15, 1.3);
        let sharp = |k: f64, x: f64, y: f64| {
            let a = noise(x, y, k);
            0.30 - (a * a + 0.012).sqrt()
        };
        z += wild
            * (0.085 * noise(x / 2.9, y / 2.9, 31.0)
                + patch
                    * (0.055 * sharp(33.0, x / 1.15, y / 1.15)
                        + 0.026 * noise(x / 0.55, y / 0.55, 35.0)
                        + 0.014 * noise(x / 0.24, y / 0.24, 37.0)
                        + 0.006 * noise(x / 0.11, y / 0.11, 39.0)));
        z += self.craters.high(x, y);
        // Against the tree it lies a little higher.
        z += 0.40 * (-(r / 1.15).powi(2)).exp();
        let z = mix(LOW, z, ease(RIM - 1.0, 62.0, r));
        z - 0.8 * ease(RIM - 0.5, RIM + 3.0, r)
    }
    pub fn height(&self, x: f64, y: f64) -> f64 {
        self.calm(x, y)
            - self.prints.deep(x, y)
            - self.drive.deep(x, y)
            - 0.12 * ease(0.45, 0.30, (x - FIGURE[0]).hypot(y - FIGURE[1]))
    }
}

// ------------------------------------------------------------ the trail
pub const FIGURE: [f64; 2] = [6.3, 2.9];
/// How deep the boots sink.
pub const SUNK: f64 = 0.36;
/// Where someone walked, from far to near: from the rover round the tree while they set it up
/// and hung its lights, back, and to where they stand now.
const WALKS: [&[[f64; 2]]; 6] = [
    // To where the figure stands, through the snow in the Sun.
    &[[9.9, 0.7], [9.3, 2.0], [8.4, 3.0], [7.3, 3.2], [6.3, 2.9]],
    // Between the rover and the tree, there and back.
    &[[9.6, 1.5], [8.5, 3.6], [6.6, 4.9], [4.9, 4.4], [4.2, 2.8], [4.1, 1.0], [4.0, -0.6]],
    &[[4.5, 1.9], [5.4, 3.9], [7.1, 5.6], [9.1, 4.9], [10.3, 3.4]],
    // Out towards us, to look at it from afar, and back.
    &[
        [6.2, 2.0],
        [6.0, 0.4],
        [5.6, -1.8],
        [5.4, -4.2],
        [5.6, -6.4],
        [6.2, -8.8],
        [6.8, -11.6],
        [7.0, -15.0],
    ],
    &[[6.1, -15.0], [5.7, -11.4], [5.0, -8.4], [4.6, -6.0], [4.5, -3.9]],
    // A few steps before the tree.
    &[[4.0, -1.5], [3.2, -3.0], [2.0, -4.1], [1.1, -4.5]],
];
/// Which way the figure faces: the tree.
pub fn facing() -> [f64; 2] {
    let l = FIGURE[0].hypot(FIGURE[1]);
    let (x, y) = (-FIGURE[0] / l, -FIGURE[1] / l);
    let (s, c) = 0.28f64.sin_cos();
    [x * c - y * s, y * c + x * s]
}
fn curve(way: &[[f64; 2]], t: f64) -> [f64; 2] {
    let k = (t as usize).min(way.len() - 2);
    let u = t - k as f64;
    let of = |k: usize, c: usize| way[k.min(way.len() - 1)][c];
    let at = |c: usize| {
        let (a, b, e, f) = (of(k.saturating_sub(1), c), of(k, c), of(k + 1, c), of(k + 2, c));
        b + 0.5 * u * (e - a + u * (2.0 * a - 5.0 * b + 4.0 * e - f + u * (3.0 * (b - e) + f - a)))
    };
    [at(0), at(1)]
}
#[derive(Clone, Copy)]
pub struct Print {
    pub x: f64,
    pub y: f64,
    wx: f64,
    wy: f64,
    much: f64,
    salt: f64,
    still: bool,
    left: bool,
    kind: crate::prints::Kind,
}
/// The way the rover came, from far to near; it stands at the end.
const DRIVE: [[f64; 2]; 8] = [
    [62.0, 46.0],
    [49.0, 36.5],
    [38.0, 27.0],
    [29.0, 18.5],
    [22.0, 11.6],
    [18.6, 7.4],
    [14.8, 4.0],
    [10.52, 0.73],
];
/// Between the middles of its wheels, and how wide one is.
const GAUGE: f64 = 1.62;
const WHEEL: f64 = 0.36;
pub struct Drive {
    line: Vec<[f64; 3]>,
}
impl Drive {
    fn new() -> Drive {
        let mut line: Vec<[f64; 3]> = vec![];
        let n = DRIVE.len();
        let of = |k: i64, c: usize| DRIVE[k.clamp(0, n as i64 - 1) as usize][c];
        for i in 0..=600 {
            let t = i as f64 / 600.0 * (n - 1) as f64;
            let k = (t as i64).min(n as i64 - 2);
            let u = t - k as f64;
            let at = |c: usize| {
                let (a, b, e, f) = (of(k - 1, c), of(k, c), of(k + 1, c), of(k + 2, c));
                b + 0.5
                    * u
                    * (e - a + u * (2.0 * a - 5.0 * b + 4.0 * e - f + u * (3.0 * (b - e) + f - a)))
            };
            let (x, y) = (at(0), at(1));
            let l = line.last().map_or(0.0, |p| p[2] + (p[0] - x).hypot(p[1] - y));
            line.push([x, y, l]);
        }
        Drive { line }
    }
    /// How far to the side of its middle, and how far along; none where it is far.
    fn at(&self, x: f64, y: f64) -> Option<(f64, f64)> {
        if x < 4.0 || x > 64.0 || y < -3.0 || y > 49.0 {
            return None;
        }
        let mut best = (9e9, 0.0, 0.0);
        for w in self.line.windows(2) {
            let (dx, dy) = (w[1][0] - w[0][0], w[1][1] - w[0][1]);
            let l = dx.hypot(dy);
            let t = (((x - w[0][0]) * dx + (y - w[0][1]) * dy) / (l * l)).clamp(0.0, 1.0);
            let (ex, ey) = (x - w[0][0] - t * dx, y - w[0][1] - t * dy);
            let e = ex.hypot(ey);
            if e < best.0 {
                best = (e, e.copysign(ex * dy - ey * dx), w[0][2] + t * l);
            }
        }
        (best.0 < 3.5).then_some((best.1, best.2))
    }
    /// How much lower the snow is where wheels rolled, less than 0 where they pushed it up.
    fn deep(&self, x: f64, y: f64) -> f64 {
        let Some((v, u)) = self.at(x, y) else { return 0.0 };
        let mut all = 0.0;
        for s in [-1.0, 1.0] {
            let w = v - s * 0.5 * GAUGE + 0.012 * noise(u * 1.3, s, 4.0);
            let e = w.abs() - 0.5 * WHEEL + 0.010 * noise(u * 9.0, w * 9.0, s);
            // Bars of the tread in a chevron, pressed into the floor of the rut.
            let bar = ((u + 0.45 * w.abs()) / 0.1032 * TAU).sin();
            let floor = 0.062 + 0.008 * noise(u * 0.9, s, 1.0) + 0.016 * ease(-0.3, 0.5, bar);
            all += floor * ease(0.045, -0.03, e);
            let r = (e - 0.085) / 0.06;
            all -= (0.026
                + 0.022 * noise(u * 3.1, s * 7.0, 2.0)
                + 0.012 * noise(u * 11.0, w * 11.0, 6.0))
            .max(0.004)
                * (-r * r).exp();
        }
        all
    }
}
pub struct Prints {
    pub all: Vec<Print>,
}
impl Prints {
    fn new() -> Prints {
        let mut d = Dice(12);
        let mut all = vec![];
        let f = facing();
        for foot in [[-0.169, 0.127, 0.0], [0.169, -0.127, 0.0]] {
            all.push(Print {
                x: FIGURE[0] + f[0] * foot[1] + f[1] * foot[0],
                y: FIGURE[1] + f[1] * foot[1] - f[0] * foot[0],
                wx: f[0],
                wy: f[1],
                much: 1.0,
                salt: 3.0 * foot[0],
                still: true,
                left: foot[0] < 0.0,
                kind: crate::prints::Kind::Clean,
            });
        }
        for way in WALKS {
            // Along each walk by its length.
            let (mut far, mut side) = (0.0, 1.0);
            let mut last = curve(way, 0.0);
            let mut next = 0.3;
            let many = 8000;
            for i in 1..=many {
                let t = i as f64 / many as f64 * (way.len() - 1) as f64;
                let p = curve(way, t);
                let l = (p[0] - last[0]).hypot(p[1] - last[1]).max(1e-9);
                far += l;
                if far > next && (p[0] - FIGURE[0]).hypot(p[1] - FIGURE[1]) > 0.62 {
                    let w = [(p[0] - last[0]) / l, (p[1] - last[1]) / l];
                    let off = side * d.within(0.10, 0.18);
                    let (s, c) = (side * -0.14 + 0.09 * d.bell()).sin_cos();
                    all.push(Print {
                        x: p[0] + w[1] * off,
                        y: p[1] - w[0] * off,
                        wx: w[0] * c - w[1] * s,
                        wy: w[1] * c + w[0] * s,
                        much: d.within(0.85, 1.25),
                        salt: d.within(0.0, 99.0),
                        still: false,
                        left: side < 0.0,
                        kind: crate::prints::Kind::of(all.len()),
                    });
                    side = -side;
                    next = far + d.within(0.52, 0.72);
                }
                last = p;
            }
        }
        // Round the tree's foot, as after a day's work: here and there, over each other, any way round.
        for (w, r, many) in
            [(-0.35, 4.3, 11), (-1.05, 4.5, 9), (-1.75, 4.6, 12), (-2.45, 4.5, 8), (-2.95, 4.4, 6)]
        {
            for i in 0..many {
                let (a, q) = (w + 0.17 * d.bell(), r + 0.36 * d.bell());
                let (x, y) = (q * a.cos(), q * a.sin());
                // Mostly side on to the tree or towards it.
                let h = a
                    + std::f64::consts::PI
                    + if d.unit() < 0.45 { 0.35 * d.bell() } else { d.within(-1.9, 1.9) };
                all.push(Print {
                    x,
                    y,
                    wx: h.cos(),
                    wy: h.sin(),
                    much: d.within(0.6, 1.05),
                    salt: d.within(0.0, 99.0),
                    still: false,
                    left: i % 2 == 0,
                    kind: crate::prints::Kind::of(all.len()),
                });
            }
        }
        Prints { all }
    }
    pub fn near(&self, x: f64, y: f64) -> f64 {
        self.all.iter().map(|p| (p.x - x).hypot(p.y - y)).fold(1e9, f64::min)
    }
    /// How much lower the snow is for having been walked on, less than 0 where pushed up.
    fn deep(&self, x: f64, y: f64) -> f64 {
        let (mut deep, mut up, mut drag) = (0.0f64, 0.0f64, 0.0f64);
        for p in &self.all {
            let (dx, dy) = (x - p.x, y - p.y);
            if dx * dx + dy * dy > 1.0 {
                continue;
            }
            if !p.still {
                // Here v runs to the right, there to the left.
                let low = p.much
                    * crate::prints::low(
                        p.kind,
                        p.left,
                        p.salt,
                        dx * p.wx + dy * p.wy,
                        dy * p.wx - dx * p.wy,
                    );
                deep = deep.max(low);
                up = up.max(-low);
                continue;
            }
            let (u, v) = (dx * p.wx + dy * p.wy, dx * p.wy - dy * p.wx);
            let wave = 0.016 * noise(dx * 6.0 + p.salt, dy * 6.0, 1.0)
                + 0.004 * noise(dx * 21.0, dy * 21.0 + p.salt, 1.0);
            // The hole is a leg's as much as a boot's: longer than the sole, wide at its mouth.
            let half = 0.082 - 0.012 * ease(0.05, -0.12, u);
            let d = (u.abs() - 0.115).max(0.0).hypot(v) - half + wave;
            // Its sides stand steep where feet stand, and have caved in a little where they left.
            let (lo, hi) = if p.still { (0.05, 0.0) } else { (0.080, -0.045) };
            let hole = SUNK
                * p.much
                * (0.72 * ease(lo, hi, d) + 0.28 * ease(hi, hi - 0.06, d).min(1.0)).min(1.0);
            deep = deep.max(if p.still { 0.0 } else { hole });
            // Pushed up round it, most at the toe's end and the sides.
            let e = (d - 0.115) / 0.062;
            let lumps = 0.75
                + 0.7 * noise(dx * 5.0, dy * 5.0 + p.salt, 6.0)
                + 0.55 * noise(dx * 14.0, dy * 14.0 + p.salt, 9.0)
                + 0.3 * noise(dx * 33.0, dy * 33.0 + p.salt, 9.0);
            if p.still {
                continue;
            }
            up = up.max(
                (0.042 + 0.020 * (u / 0.2).clamp(-1.0, 1.0))
                    * p.much
                    * lumps.max(0.15)
                    * (-e * e).exp(),
            );
            // The furrow its toe drew on the way out and in.
            if !p.still {
                let along = ease(0.10, 0.22, u) * ease(0.62, 0.30, u)
                    + 0.8 * ease(-0.10, -0.2, u) * ease(-0.50, -0.26, u);
                drag = drag.max(0.035 * p.much * along * (-((v + wave) / 0.055).powi(2)).exp());
            }
        }
        let deep = over(deep, drag, 0.02) - 0.0;
        deep - up * (1.0 - ease(0.0, 0.07, deep))
    }
}

// ------------------------------------------------------------ the mesh
/// How wide a square may be at a place.
fn fine(g: &Ground, x: f64, y: f64, k: f64) -> f64 {
    let (dx, dy) = (x - EYE[0], y - EYE[1]);
    let r = dx.hypot(dy);
    // Within the camera's view and a margin, or beside it.
    let aside = (dx.abs() - 0.52 * dy.max(-3.0) - 2.0).max(0.0);
    let mut s = (0.0024 * r.max(3.0) + 0.02 * aside).min(1.0);
    let p = g.prints.near(x, y);
    s = s.min(0.007 + 0.16 * (p - 0.42).max(0.0) + 0.0003 * r);
    if let Some((v, _)) = g.drive.at(x, y) {
        s = s.min(0.016 + 0.0006 * r + 0.12 * ((v.abs() - 0.5 * GAUGE).abs() - 0.36).max(0.0));
    }
    // The tree's own snow, lit by lamps.
    s = s.min(0.045 + 0.01 * (x.hypot(y) - 5.0).max(0.0));
    s * k
}
/// Small lumps of snow along the trail.
pub fn lumps(g: &Ground, to: &std::path::Path) -> std::io::Result<Vec<String>> {
    let mut d = Dice(5150);
    for i in 0..5 {
        // A broken block: a box with its corners gone, its sides rough.
        let s = d.within(0.0, 99.0);
        let half = [0.62, 0.5, 0.40].map(|h| h * d.within(0.85, 1.15));
        let cuts: Vec<Vec3> = (0..5).map(|_| d.way()).collect();
        let f = move |p: Vec3| {
            let q = p + vec3(
                noise(p.x * 2.0 + s, p.y * 2.0, p.z * 2.0),
                noise(p.x * 2.0, p.y * 2.0 + s, p.z * 2.0),
                0.0,
            ) * 0.10;
            let (x, y, z) = (
                q.x.abs() - half[0] + 0.14,
                q.y.abs() - half[1] + 0.14,
                q.z.abs() - half[2] + 0.14,
            );
            let mut a =
                vec3(x.max(0.0), y.max(0.0), z.max(0.0)).length() + x.max(y).max(z).min(0.0) - 0.14;
            for c in &cuts {
                a = a.max(q.dot(*c) - 0.52);
            }
            a + 0.05 * rough(p.x * 4.0, p.y * 4.0, p.z * 4.0 + s, 3)
        };
        crate::nets::net(&f, vec3(-0.95, -0.95, -0.95), vec3(0.95, 0.95, 0.95), 0.05)
            .save(&to.join(format!("lump{i}.obj")))?;
    }
    let mut all = vec![];
    let put = |all: &mut Vec<String>, d: &mut Dice, x: f64, y: f64, r: f64, sink: f64| {
        let z = g.height(x, y) + r * (0.45 - sink);
        let n = all.len();
        all.push(format!(r#"{{"name":"near-lump {n}","shape":{{"obj":"@/lump{}.obj"}},"material":"near-snow",{}}}"#, d.below(5),
            place(vec3(x, y, z), Some(Frame::of(d.way(), d.way())), Some(vec3(r, r, r)))));
    };
    // Clods all over, half sunk, thicker in some places and round the craters' rims.
    let mut n = 0;
    while n < 5200 {
        let (x, y) = (d.within(-60.0, 60.0), d.within(-28.0, 62.0));
        let away = (x - 2.0).hypot(y + 29.0);
        if (x - 2.5).abs() > 0.5 * (y + 29.0) + 3.0
            || x.hypot(y) < 4.2
            || g.prints.near(x, y) < 0.3
            || (x - FIGURE[0]).hypot(y - FIGURE[1]) < 0.9
            || (x - 11.5).hypot(y - 1.5) < 2.2
        {
            continue;
        }
        if d.unit()
            > (14.0 / away).powi(2).min(1.0)
                * (0.35 + 1.1 * noise(x / 4.0, y / 4.0, 51.0)).clamp(0.05, 1.0)
                + 0.02
        {
            continue;
        }
        let size = (0.016 * d.unit().max(0.002).powf(-0.42)).min(0.16);
        put(&mut all, &mut d, x, y, size, 0.45);
        n += 1;
    }
    Ok(all)
}
/// Stones, more than half buried: x, y and size fall as they do on the Moon, few large.
pub fn stones(g: &Ground, to: &std::path::Path) -> std::io::Result<Vec<String>> {
    let mut d = Dice(1217);
    for i in 0..7 {
        let s = d.within(0.0, 99.0);
        let long = [d.within(0.85, 1.35), 1.0, d.within(0.6, 0.95)];
        let cuts: Vec<(Vec3, f64)> = (0..14).map(|_| (d.way(), d.within(0.58, 0.90))).collect();
        let rock = move |p: Vec3| {
            let q = vec3(p.x / long[0], p.y, p.z / long[2]);
            let mut a = q.length() - 1.0;
            for (n, h) in &cuts {
                let e = q.dot(*n) - h;
                let k = (0.06 - (a - e).abs()).max(0.0) / 0.06;
                a = a.max(e) + k * k * 0.06 * 0.25;
            }
            a + 0.05 * rough(p.x * 2.5 + s, p.y * 2.5, p.z * 2.5, 5)
                + 0.02 * noise(p.x * 9.0, p.y * 9.0 + s, p.z * 9.0).abs()
        };
        crate::nets::net(&rock, vec3(-1.6, -1.4, -1.3), vec3(1.6, 1.4, 1.3), 0.045)
            .save(&to.join(format!("stone{i}.obj")))?;
    }
    let mut all = vec![];
    while all.len() < 420 {
        let near = d.unit() < 0.55;
        let (x, y) = if near && !g.craters.all.is_empty() {
            // Thrown out with a crater, so round its rim.
            let c = g.craters.all[d.below(g.craters.all.len())];
            if c[2] < 0.7 {
                continue;
            }
            let (w, r) = (TAU * d.unit(), c[2] * d.within(0.8, 1.9));
            (c[0] + r * w.cos(), c[1] + r * w.sin())
        } else {
            (d.within(-60.0, 60.0), d.within(-26.0, 75.0))
        };
        if (x - 2.5).abs() > 0.5 * (y + 29.0) + 3.0
            || y < -24.0
            || x.hypot(y) < 5.6
            || g.prints.near(x, y) < 0.45
            || (x - FIGURE[0]).hypot(y - FIGURE[1]) < 1.6
            || (x - 11.5).hypot(y - 1.5) < 2.9
        {
            continue;
        }
        if g.drive.at(x, y).is_some_and(|(v, _)| v.abs() < 1.5) {
            continue;
        }
        let shade = -0.259 * x - 0.966 * y > -4.2;
        if shade && d.unit() < 0.6 {
            continue;
        }
        let size = (0.045 * d.unit().max(1e-4).powf(-0.52)).min(if shade { 0.13 } else { 0.70 });
        let n = all.len();
        let z = g.height(x, y) - size * d.within(0.12, 0.45);
        let lean = (vec3(0.25 * d.bell(), 0.25 * d.bell(), 1.0)).normalized();
        all.push(format!(r#"{{"name":"near-stone {n}","shape":{{"obj":"@/stone{}.obj"}},"material":"near-rock",{}}}"#, d.below(7),
            place(vec3(x, y, z), Some(Frame::of(d.way(), lean)), Some(vec3(size, size, size)))));
    }
    Ok(all)
}
/// The snow: a tree of squares, joined without cracks.
pub fn mesh(g: &Ground, k: f64) -> Mesh {
    // Squares are counted in units of the smallest.
    const TOP: i64 = 1 << 14;
    let unit = 192.0 / TOP as f64;
    let at = |i: i64| i as f64 * unit - 96.0;
    let mut leaves = vec![];
    let mut todo = vec![(0i64, 0i64, TOP)];
    while let Some((i, j, s)) = todo.pop() {
        let (w, x, y) =
            (s as f64 * unit, at(i) + s as f64 * unit / 2.0, at(j) + s as f64 * unit / 2.0);
        if x.hypot(y) - 0.71 * w > RIM + 2.5 {
            continue;
        }
        // No larger than any place in it allows.
        let mut need = fine(g, x, y, k);
        if w > 0.2 {
            for (a, b) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                need = need.min(fine(g, at(i) + a * w, at(j) + b * w, k));
            }
        }
        if s > 1 && (w > need || w > 2.1) {
            let h = s / 2;
            todo.extend([(i, j, h), (i + h, j, h), (i, j + h, h), (i + h, j + h, h)]);
        } else {
            leaves.push((i, j, s));
        }
    }
    let mut id: HashMap<(i64, i64), u32> = HashMap::with_capacity(leaves.len() * 5 / 4);
    let mut p: Vec<(i64, i64, i64)> = vec![];
    for &(i, j, s) in &leaves {
        for (a, b) in [(i, j), (i + s, j), (i, j + s), (i + s, j + s)] {
            let e = id.entry((a, b)).or_insert_with(|| {
                p.push((a, b, s));
                p.len() as u32 - 1
            });
            let q = &mut p[*e as usize];
            q.2 = q.2.min(s);
        }
    }
    let mut m = Mesh::default();
    fn edge(id: &HashMap<(i64, i64), u32>, a: (i64, i64), b: (i64, i64), out: &mut Vec<u32>) {
        let l = (a.0 - b.0).abs().max((a.1 - b.1).abs());
        if l < 2 {
            return;
        }
        let c = ((a.0 + b.0) / 2, (a.1 + b.1) / 2);
        if let Some(&k) = id.get(&c) {
            edge(id, a, c, out);
            out.push(k);
            edge(id, c, b, out);
        }
    }
    let base = p.len() as u32;
    let mut extra: Vec<(i64, i64, i64)> = vec![];
    for &(i, j, s) in &leaves {
        let c = [(i, j), (i + s, j), (i + s, j + s), (i, j + s)];
        let mut ring = vec![];
        for k in 0..4 {
            ring.push(id[&c[k]]);
            edge(&id, c[k], c[(k + 1) % 4], &mut ring);
        }
        if ring.len() == 4 {
            if (i / s + j / s) % 2 == 0 {
                m.t.push([ring[0], ring[1], ring[2]]);
                m.t.push([ring[0], ring[2], ring[3]]);
            } else {
                m.t.push([ring[0], ring[1], ring[3]]);
                m.t.push([ring[1], ring[2], ring[3]]);
            }
        } else {
            let mid = base + extra.len() as u32;
            extra.push((2 * i + s, 2 * j + s, s));
            for k in 0..ring.len() {
                m.t.push([ring[k], ring[(k + 1) % ring.len()], mid]);
            }
        }
    }
    let spots: Vec<(f64, f64, f64)> = p
        .iter()
        .map(|&(i, j, s)| (at(i), at(j), s as f64 * unit))
        .chain(extra.iter().map(|&(i, j, s)| {
            (i as f64 * unit / 2.0 - 96.0, j as f64 * unit / 2.0 - 96.0, s as f64 * unit)
        }))
        .collect();
    let mut o = vec![(Vec3::default(), Vec3::default()); spots.len()];
    let size = spots.len().div_ceil(4);
    std::thread::scope(|t| {
        for (s, o) in spots.chunks(size).zip(o.chunks_mut(size)) {
            t.spawn(move || {
                for (&(x, y, s), o) in s.iter().zip(o) {
                    let e = (0.5 * s).max(0.004);
                    let n = vec3(
                        g.height(x - e, y) - g.height(x + e, y),
                        g.height(x, y - e) - g.height(x, y + e),
                        2.0 * e,
                    )
                    .normalized();
                    *o = (vec3(x, y, g.height(x, y)), n);
                }
            });
        }
    });
    (m.p, m.n) = o.into_iter().unzip();
    m
}
/// All of the ground, and where the astronaut and the rover stand on it.
pub fn write(to: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    let g = Ground::new();
    mesh(&g, 1.0).save(&to.join("ground.obj"))?;
    let mut objects =
        vec![r#"{"name":"near-ground","shape":{"obj":"@/ground.obj"},"material":"near-snow"}"#
            .to_string()];
    objects.extend(lumps(&g, to)?);
    objects.extend(stones(&g, to)?);
    std::fs::write(to.join("objects.json"), format!("[{}]", objects.join(",\n")))?;
    let f = FIGURE;
    std::fs::write(
        to.join("figure.json"),
        format!(
            "[{},{},{},-12,{}]",
            f[0],
            f[1],
            g.calm(f[0], f[1]) - SUNK,
            g.calm(11.5, 1.5) - 0.055
        ),
    )?;
    // A small level piece of it for the cable to lie on.
    let (w, h) = (300, 240);
    let at = (0..w * h)
        .map(|i| {
            let (x, y) = (-1.0 + 0.05 * (i % w) as f64, -7.0 + 0.05 * (i / w) as f64);
            vec3(x, y, g.height(x, y))
        })
        .collect();
    Mesh::sheet(at, w).save(&to.join("patch.obj"))
}
