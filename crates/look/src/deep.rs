//! What a deep, even layer gives back when light walks around in it: the
//! radiative transfer equation for a half space, solved once by doubling.
//!
//! A layer too thin to scatter twice is known exactly. Two alike on top of each
//! other make one twice as thick (van de Hulst), so 26 steps reach a layer that
//! is as good as endless; what still gets through it then is added back, which
//! is exact but for terms that die off with depth (Sobolev). No light is lost on
//! the way: turning follows Henyey and Greenstein's law, absorption comes later.
use std::f64::consts::PI;

/// Angles the solver works with. Exact for turning laws of up to 2N terms.
const N: usize = 24;
/// Terms of the azimuth kept, for light turned more than once.
const M: usize = 20;
/// Cells of the finished table: up from the horizon in both directions, and round.
const UP: usize = 32;
const ROUND: usize = 24;

/// Per steradian, times 4π: how light turns by the angle with cosine `c`.
pub fn law(g: f64, c: f64) -> f64 {
    let d = 1.0 + g * g - 2.0 * g * c;
    (1.0 - g * g) / (d * d.sqrt())
}

type Square = Vec<[f64; N]>;
fn square(f: impl Fn(usize, usize) -> f64) -> Square {
    (0..N).map(|i| std::array::from_fn(|j| f(i, j))).collect()
}

/// Points and weights on 0 to 1.
fn gauss() -> [(f64, f64); N] {
    std::array::from_fn(|i| {
        let mut x = (PI * (i as f64 + 0.75) / (N as f64 + 0.5)).cos();
        let mut d = 1.0;
        for _ in 0..60 {
            let (mut a, mut b) = (1.0, x);
            for k in 2..=N {
                (a, b) = (b, ((2 * k - 1) as f64 * x * b - (k - 1) as f64 * a) / k as f64);
            }
            d = N as f64 * (x * b - a) / (x * x - 1.0);
            x -= b / d;
        }
        ((1.0 - x) / 2.0, 1.0 / ((1.0 - x * x) * d * d))
    })
}

/// A half space that keeps no light. All cosines are measured from the way out.
pub struct Deep {
    pub g: f64,
    /// Twice or more turned light, times 4(μ+μ₀), over [μ₀][μ][φ].
    rest: Vec<f32>,
    /// How well light gets out, over the table's angles; its mean over 2μ is 1.
    escape: [f64; UP],
    at: [(f64, f64); N],
    /// For drawing directions: how much goes into each cell, summed up, for each μ₀.
    upto: Vec<f32>,
}

/// Where a table's cell `i` of `UP` lies: closer together at the horizon.
fn up(i: usize) -> f64 {
    let t = i as f64 / (UP - 1) as f64;
    t * t
}

impl Deep {
    pub fn new(g: f64) -> Deep {
        let at = gauss();
        let mu: [f64; N] = std::array::from_fn(|i| at[i].0);
        let w: [f64; N] = std::array::from_fn(|i| 2.0 * at[i].0 * at[i].1);
        let (mut modes, mut escape) = (Vec::new(), [0.0; N]);
        for m in 0..M {
            // Legendre functions, scaled so that their products add up to the law's terms.
            let l = legendre(m, &mu);
            let turn = |i: usize, j: usize, back: bool| {
                (0..l.len())
                    .map(|k| {
                        (2 * (k + m) + 1) as f64
                            * g.powi((k + m) as i32)
                            * l[k][i]
                            * l[k][j]
                            * if back && k % 2 == 1 { -1.0 } else { 1.0 }
                    })
                    .sum::<f64>()
            };
            let thick: f64 = 1e-6;
            let (mut r, mut t) = (
                square(|i, j| thick * turn(i, j, true) / (4.0 * mu[i] * mu[j])),
                square(|i, j| thick * turn(i, j, false) / (4.0 * mu[i] * mu[j])),
            );
            let first =
                |t: f64, i: usize| if t < 1e-5 { 1.0 - t / mu[i] } else { (-t / mu[i]).exp() };
            let mut through: [f64; N] = std::array::from_fn(|i| first(thick, i));
            for _ in 0..28 {
                (r, t) = double(&r, &t, &through, &w);
                through = through.map(|e| e * e);
            }
            // What the endless layer would have sent back of what still came through.
            let mut sum = square(|i, j| r[i][j] + if m == 0 { t[i][j] } else { 0.0 });
            if m == 0 {
                let out: [f64; N] = std::array::from_fn(|i| (0..N).map(|j| t[i][j] * w[j]).sum());
                let all: f64 = (0..N).map(|i| out[i] * w[i]).sum();
                escape = out.map(|x| x / all);
            }
            // Light turned once is known in closed form, and is the sharp part.
            for i in 0..N {
                for j in 0..N {
                    sum[i][j] = sum[i][j] * 4.0 * (mu[i] + mu[j]) - turn(i, j, true);
                }
            }
            modes.push(sum);
        }
        let near: Vec<[f64; N]> = (0..UP).map(|i| between(&mu, up(i))).collect();
        let mut rest = vec![0.0; UP * UP * ROUND];
        for i in 0..UP {
            for j in 0..=i {
                let of: Vec<f64> = modes
                    .iter()
                    .map(|s| {
                        (0..N)
                            .map(|a| near[i][a] * (0..N).map(|b| near[j][b] * s[a][b]).sum::<f64>())
                            .sum()
                    })
                    .collect();
                for k in 0..ROUND {
                    let phi = PI * k as f64 / (ROUND - 1) as f64;
                    let v = of[0]
                        + 2.0 * (1..M).map(|m| of[m] * (m as f64 * (PI - phi)).cos()).sum::<f64>();
                    rest[(i * UP + j) * ROUND + k] = v.max(0.0) as f32;
                    rest[(j * UP + i) * ROUND + k] = v.max(0.0) as f32;
                }
            }
        }
        let escape = std::array::from_fn(|i| near[i].iter().zip(&escape).map(|(a, b)| a * b).sum());
        let mut deep = Deep { g, rest, escape, at, upto: Vec::new() };
        deep.upto = deep.sums();
        deep
    }

    /// How much more than a white matte sheet it sends from μ₀ to μ. `phi` is between
    /// the two as seen from above: 0 is straight back over the lamp.
    pub fn reflects(&self, mu0: f64, mu: f64, cos_phi: f64) -> f64 {
        let (mu0, mu) = (mu0.clamp(1e-6, 1.0), mu.clamp(1e-6, 1.0));
        let c = -(mu0 * mu + ((1.0 - mu0 * mu0) * (1.0 - mu * mu)).max(0.0).sqrt() * cos_phi);
        (law(self.g, c) + self.rest(mu0, mu, cos_phi)) / (4.0 * (mu0 + mu))
    }

    fn rest(&self, mu0: f64, mu: f64, cos_phi: f64) -> f64 {
        let cell = |x: f64, n: usize| {
            let x = x * (n - 1) as f64;
            let i = (x as usize).min(n - 2);
            (i, x - i as f64)
        };
        let ((i, a), (j, b), (k, c)) = (
            cell(mu0.sqrt(), UP),
            cell(mu.sqrt(), UP),
            cell(cos_phi.clamp(-1.0, 1.0).acos() / PI, ROUND),
        );
        let v = |i: usize, j: usize| {
            let at = (i * UP + j) * ROUND + k;
            self.rest[at] as f64 * (1.0 - c) + self.rest[at + 1] as f64 * c
        };
        (v(i, j) * (1.0 - b) + v(i, j + 1) * b) * (1.0 - a)
            + (v(i + 1, j) * (1.0 - b) + v(i + 1, j + 1) * b) * a
    }

    /// Kokhanovsky's u: how well light gets out at μ.
    pub fn escapes(&self, mu: f64) -> f64 {
        let (i, f) = self.row(mu.min(1.0));
        self.escape[i] * (1.0 - f) + self.escape[i + 1] * f
    }

    /// Fraction of light from μ₀ that comes back, by the table: 1 but for its cells.
    pub fn whole(&self, mu0: f64) -> f64 {
        let n = 128;
        (0..N)
            .map(|j| {
                2.0 * self.at[j].0
                    * self.at[j].1
                    * (0..n)
                        .map(|k| {
                            self.reflects(
                                mu0,
                                self.at[j].0,
                                (PI * (k as f64 + 0.5) / n as f64).cos(),
                            )
                        })
                        .sum::<f64>()
                    / n as f64
            })
            .sum()
    }

    /// Cells of even μ² and φ, which a matte sheet would fill evenly.
    fn sums(&self) -> Vec<f32> {
        let mut all = Vec::with_capacity(UP * CELLS);
        for i in 0..UP {
            let from = all.len();
            let mut sum = 0.0;
            for a in 0..ACROSS {
                for b in 0..ACROSS {
                    let mut v = 0.0;
                    for (x, y) in [(0.25, 0.25), (0.25, 0.75), (0.75, 0.25), (0.75, 0.75)] {
                        v += self.reflects(
                            up(i).max(1e-3),
                            ((a as f64 + x) / ACROSS as f64).sqrt(),
                            (PI * (b as f64 + y) / ACROSS as f64).cos(),
                        );
                    }
                    sum += v;
                    all.push(sum as f32);
                }
            }
            for v in &mut all[from..] {
                *v /= sum as f32;
            }
        }
        all
    }
    fn row(&self, mu0: f64) -> (usize, f64) {
        let x = mu0.max(0.0).sqrt() * (UP - 1) as f64;
        let i = (x as usize).min(UP - 2);
        (i, x - i as f64)
    }

    /// μ and φ, drawn as light goes, near enough.
    pub fn draw(&self, mu0: f64, row: f64, [u, v]: [f64; 2]) -> (f64, f64) {
        let (i, f) = self.row(mu0);
        let i = if row < f { i + 1 } else { i };
        let upto = &self.upto[i * CELLS..][..CELLS];
        // The sign of φ first, then the cell; what is left of the number places it within.
        let (side, u) = if u < 0.5 { (1.0, u * 2.0) } else { (-1.0, u * 2.0 - 1.0) };
        let c = upto.partition_point(|&s| s as f64 <= u).min(CELLS - 1);
        let below = if c == 0 { 0.0 } else { upto[c - 1] as f64 };
        let part = ((u - below) / (upto[c] as f64 - below)).clamp(0.0, 1.0);
        let mu = (((c / ACROSS) as f64 + v) / ACROSS as f64).clamp(1e-9, 1.0).sqrt();
        (mu, side * PI * ((c % ACROSS) as f64 + part) / ACROSS as f64)
    }
    pub fn density(&self, mu0: f64, mu: f64, cos_phi: f64) -> f64 {
        let (i, f) = self.row(mu0);
        let a = ((mu * mu * ACROSS as f64) as usize).min(ACROSS - 1);
        let b = ((cos_phi.clamp(-1.0, 1.0).acos() / PI * ACROSS as f64) as usize).min(ACROSS - 1);
        let c = a * ACROSS + b;
        let of = |i: usize| {
            let u = &self.upto[i * CELLS..][..CELLS];
            (u[c] - if c == 0 { 0.0 } else { u[c - 1] }) as f64
        };
        (of(i) * (1.0 - f) + of(i + 1) * f) * CELLS as f64 * mu / PI
    }
}
const ACROSS: usize = 16;
const CELLS: usize = ACROSS * ACROSS;

/// Weights that carry values at `x` over to `t`, as the polynomial through all would.
fn between(x: &[f64; N], t: f64) -> [f64; N] {
    if let Some(i) = x.iter().position(|v| (v - t).abs() < 1e-12) {
        return std::array::from_fn(|j| (i == j) as u8 as f64);
    }
    let w: [f64; N] = std::array::from_fn(|i| {
        (0..N).filter(|j| *j != i).map(|j| 0.25 / (x[i] - x[j])).product::<f64>() / (t - x[i])
    });
    let sum: f64 = w.iter().sum();
    w.map(|v| v / sum)
}

/// √((l-m)!/(l+m)!) P_l^m at each of `mu`, for l from m up.
fn legendre(m: usize, mu: &[f64; N]) -> Vec<[f64; N]> {
    let most = 2 * N - 1;
    let mut all: Vec<[f64; N]> = Vec::with_capacity(most + 1 - m);
    let start: f64 = (1..=m).map(|k| (2 * k - 1) as f64 / (2 * k) as f64).product::<f64>().sqrt();
    all.push(mu.map(|x| start * (1.0 - x * x).powf(m as f64 / 2.0)));
    for l in m + 1..=most {
        let (a, b) = (
            ((l * l - m * m) as f64).sqrt(),
            (((l - 1) * (l - 1)) as f64 - (m * m) as f64).max(0.0).sqrt(),
        );
        let k = l - m;
        let next = std::array::from_fn(|i| {
            ((2 * l - 1) as f64 * mu[i] * all[k - 1][i]
                - if k > 1 { b * all[k - 2][i] } else { 0.0 })
                / a
        });
        all.push(next);
    }
    all
}

/// Two alike layers as one. `e` is what passes each untouched.
fn double(r: &Square, t: &Square, e: &[f64; N], w: &[f64; N]) -> (Square, Square) {
    let times = |a: &Square, b: &Square| -> Square {
        (0..N)
            .map(|i| {
                let mut row = [0.0; N];
                for k in 0..N {
                    let x = a[i][k] * w[k];
                    for j in 0..N {
                        row[j] += x * b[k][j];
                    }
                }
                row
            })
            .collect()
    };
    let q = times(r, r);
    // S = Q + QS: light that goes back and forth between the two any number of times.
    let s = solve(&q, w);
    let st = times(&s, t);
    let d = square(|i, j| t[i][j] + s[i][j] * e[j] + st[i][j]);
    let rd = times(r, &d);
    let u = square(|i, j| r[i][j] * e[j] + rd[i][j]);
    let (tu, td) = (times(t, &u), times(t, &d));
    (
        square(|i, j| r[i][j] + e[i] * u[i][j] + tu[i][j]),
        square(|i, j| e[i] * d[i][j] + t[i][j] * e[j] + td[i][j]),
    )
}

/// S from S = Q + Q w S.
fn solve(q: &Square, w: &[f64; N]) -> Square {
    let mut a = square(|i, j| (i == j) as u8 as f64 - q[i][j] * w[j]);
    let mut b = q.clone();
    for c in 0..N {
        let p = (c..N).max_by(|x, y| a[*x][c].abs().total_cmp(&a[*y][c].abs())).unwrap_or(c);
        a.swap(c, p);
        b.swap(c, p);
        let (ac, bc, d) = (a[c], b[c], a[c][c]);
        for i in 0..N {
            if i != c {
                let f = a[i][c] / d;
                for j in c..N {
                    a[i][j] -= f * ac[j];
                }
                for j in 0..N {
                    b[i][j] -= f * bc[j];
                }
            }
        }
    }
    square(|i, j| b[i][j] / a[i][i])
}
