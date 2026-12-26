//! The top of new snow, crystal by crystal: a tile that repeats.
//!
//! Made as snow makes it. Clumps of stars, plates and needles, most of them broken, fall
//! one after the other and stay where they first touch what lies there (ballistic
//! deposition), so there are loose clumps, ledges and holes between them, and flat faces
//! with every tilt. Those one can still see are kept as they lie. Below them is a bed: a
//! soft surface for snow that is only seen through gaps.
use crate::math::Basis;
use spectra::{vec3, Rng, Vec3};
use std::f64::consts::PI;

#[derive(Clone, Copy, Debug)]
pub struct Fall {
    /// Metres across, and heights along each side (a power of two).
    pub side: f64,
    pub cells: usize,
    /// Widest crystal, metres; there are more small ones, down to a sixth of it.
    pub crystal: f64,
    /// How far crystals of one clump lie from its middle, metres.
    pub clump: f64,
    /// Crystals in a clump, on average.
    pub together: f64,
    /// How many layers of crystals fall.
    pub layers: f64,
    /// Half the width over which `bed` evens out the crystals, metres.
    pub soft: f64,
    /// How much of its height is left once it has settled: 1 is as it fell.
    pub settled: f64,
    pub seed: u64,
}
impl Default for Fall {
    fn default() -> Self {
        Fall {
            side: 0.16,
            cells: 2048,
            crystal: 1.6e-3,
            clump: 1.6e-3,
            together: 25.0,
            layers: 5.0,
            soft: 0.3e-3,
            settled: 0.22,
            seed: 1,
        }
    }
}

/// The crystals on top, and heights in metres with mean 0, with the same at half the
/// detail, again and again.
pub struct Crust {
    pub side: f64,
    pub crystals: Vec<Crystal>,
    levels: Vec<(usize, Vec<f32>)>,
    bed: Vec<(usize, Vec<f32>)>,
    rough: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Form {
    Plate,
    /** six arms, or as many as have not broken off */
    Star {
        arms: u32,
    },
    Needle,
}

/// `at` is its middle; `half` its longest reach.
#[derive(Clone, Copy, Debug)]
pub struct Crystal {
    pub at: Vec3,
    pub normal: Vec3,
    pub half: f64,
    pub turn: f64,
    pub form: Form,
}

impl Crust {
    pub fn new(f: Fall) -> Crust {
        let n = f.cells.next_power_of_two();
        let cell = f.side / n as f64;
        let mut top = vec![0.0f32; n * n];
        // Mean area of a crystal seen from above, for as many layers as asked.
        let mean = |least: f64| {
            let r = 1.0 / least;
            2.0 * r.ln() / (r * r - 1.0)
        };
        let area = 0.6 * PI / 4.0 * f.crystal * f.crystal * mean(1.0 / 6.0);
        let clumps = (f.layers * f.side * f.side / area / f.together) as u32;
        let mut rng = Rng::new(f.seed, 0, 0, 0);
        let mut crystals: Vec<Crystal> = Vec::new();
        for _ in 0..clumps {
            let middle = [rng.f64() * f.side, rng.f64() * f.side];
            let spread = f.clump * (0.5 + rng.f64());
            let count = (f.together * 2.0 * rng.f64()) as u32 + 1;
            for _ in 0..count {
                let (r, phi) =
                    ((-2.0 * (1.0 - rng.f64()).ln()).sqrt() * spread * 0.7, 2.0 * PI * rng.f64());
                let (x, y) = (
                    (middle[0] + r * phi.cos()).rem_euclid(f.side),
                    (middle[1] + r * phi.sin()).rem_euclid(f.side),
                );
                // Every tilt, but lying down somewhat more often than standing.
                let (z, phi) = (1.0 - 0.9 * rng.f64().powf(1.3), 2.0 * PI * rng.f64());
                let s = (1.0 - z * z).sqrt();
                let half = 0.5 * f.crystal / (1.0 + rng.f64() * 35.0).sqrt();
                let form = match rng.f64() {
                    u if u < 0.35 => Form::Star {
                        arms: if rng.f64() < 0.3 { 6 } else { 1 + (rng.f64() * 5.0) as u32 },
                    },
                    u if u < 0.75 => Form::Plate,
                    _ => Form::Needle,
                };
                let mut c = Crystal {
                    at: vec3(x, y, 0.0),
                    normal: vec3(s * phi.cos(), s * phi.sin(), z),
                    half,
                    turn: PI * rng.f64(),
                    form,
                };
                c.at.z = land(&mut top, n, cell, &c);
                crystals.push(c);
            }
        }
        // Those that lie deep under others are never seen.
        crystals.retain(|c| under(n, cell, c, |k, z| c.at.z + z > top[k] as f64 - 1.5 * f.crystal));
        let mean = top.iter().map(|h| *h as f64).sum::<f64>() / top.len() as f64;
        for h in &mut top {
            *h = (*h - mean as f32) * f.settled as f32;
        }
        for c in &mut crystals {
            c.at.z = (c.at.z - mean) * f.settled;
        }
        let bed = soft(&top, n, (f.soft / cell).round() as usize);
        let rough =
            (bed.iter().map(|h| (*h as f64).powi(2)).sum::<f64>() / bed.len() as f64).sqrt();
        Crust { side: f.side, crystals, levels: halves(n, top), bed: halves(n, bed), rough }
    }
    /// How far the bed is from its mean height, root mean square.
    pub fn rough(&self) -> f64 {
        self.rough
    }

    /// Height at a place on the surface, metres, evened out over `width`.
    pub fn height(&self, x: f64, y: f64, width: f64) -> f64 {
        evened(&self.levels, self.side, x, y, width)
    }
    /// The same of the bed.
    pub fn soft_height(&self, x: f64, y: f64, width: f64) -> f64 {
        evened(&self.bed, self.side, x, y, width)
    }
    /// Height of the bed, metres: what to add to a drift along its normal, for snow seen
    /// from half a metre or more. Further away than 1,000 times `side / cells`, use
    /// `height` with a pixel's width.
    pub fn bed(&self, x: f64, y: f64) -> f64 {
        bilinear(self.bed[0].0, &self.bed[0].1, self.side, x, y)
    }
    /// The finest heights, row by row.
    pub fn finest(&self) -> (usize, &[f32]) {
        (self.levels[0].0, &self.levels[0].1)
    }
}

/// The same at half the detail, again and again, down to one number.
pub(crate) fn halves(n: usize, top: Vec<f32>) -> Vec<(usize, Vec<f32>)> {
    let mut levels = vec![(n, top)];
    while let Some((n, last)) = levels.last().filter(|l| l.0 > 1) {
        let (n, m) = (*n, n / 2);
        let next = (0..m * m)
            .map(|k| {
                let (i, j) = (2 * (k / m), 2 * (k % m));
                0.25 * (last[i * n + j]
                    + last[i * n + j + 1]
                    + last[(i + 1) * n + j]
                    + last[(i + 1) * n + j + 1])
            })
            .collect();
        levels.push((m, next));
    }
    levels
}

pub(crate) fn evened(levels: &[(usize, Vec<f32>)], side: f64, x: f64, y: f64, width: f64) -> f64 {
    let l = (width * levels[0].0 as f64 / side).max(1.0).log2().min((levels.len() - 1) as f64);
    let k = (l as usize).min(levels.len() - 2);
    let (t, at) = (l - k as f64, |k: usize| bilinear(levels[k].0, &levels[k].1, side, x, y));
    at(k) * (1.0 - t) + if t > 0.0 { at(k + 1) * t } else { 0.0 }
}

fn bilinear(n: usize, h: &[f32], side: f64, x: f64, y: f64) -> f64 {
    let place = |v: f64| {
        let v = (v / side).rem_euclid(1.0) * n as f64 - 0.5;
        let i = v.floor();
        (i.rem_euclid(n as f64) as usize, v - i)
    };
    let ((i, a), (j, b)) = (place(y), place(x));
    let v = |i: usize, j: usize| h[(i % n) * n + j % n] as f64;
    (v(i, j) * (1.0 - b) + v(i, j + 1) * b) * (1.0 - a)
        + (v(i + 1, j) * (1.0 - b) + v(i + 1, j + 1) * b) * a
}

/// Asks `f` about each cell below a crystal and how much higher than its middle it is
/// there, until one says yes.
fn under(n: usize, cell: f64, c: &Crystal, mut f: impl FnMut(usize, f64) -> bool) -> bool {
    let b = Basis::around(c.normal);
    let (sin, cos) = c.turn.sin_cos();
    let (u, v) = (b.s * cos + b.t * sin, b.t * cos - b.s * sin);
    let reach = (c.half / cell).ceil() as i64 + 1;
    let (ci, cj) = ((c.at.y / cell).floor() as i64, (c.at.x / cell).floor() as i64);
    for i in ci - reach..=ci + reach {
        for j in cj - reach..=cj + reach {
            let (x, y) = ((j as f64 + 0.5) * cell - c.at.x, (i as f64 + 0.5) * cell - c.at.y);
            // Straight up from there to the crystal's plane.
            let z = -(x * c.normal.x + y * c.normal.y) / c.normal.z;
            let p = vec3(x, y, z);
            let (a, d) = (p.dot(u), p.dot(v) * if c.form == Form::Needle { 7.0 } else { 1.0 });
            if a.hypot(d) > c.half {
                continue;
            }
            if f((i.rem_euclid(n as i64) as usize) * n + j.rem_euclid(n as i64) as usize, z) {
                return true;
            }
        }
    }
    false
}

/// Lowers a crystal until it touches, and adds it to the heights. Where its middle is then.
fn land(top: &mut [f32], n: usize, cell: f64, c: &Crystal) -> f64 {
    let mut rest = f64::NEG_INFINITY;
    under(n, cell, c, |k, z| {
        rest = rest.max(top[k] as f64 - z);
        false
    });
    if rest == f64::NEG_INFINITY {
        rest = top[(c.at.y / cell) as usize % n * n + (c.at.x / cell) as usize % n] as f64;
    }
    // What it lands on gives way a little.
    let rest = rest - 0.35 * c.half;
    under(n, cell, c, |k, z| {
        top[k] = top[k].max((rest + z) as f32);
        false
    });
    rest
}

/// Means over squares, twice, on a surface that repeats.
fn soft(h: &[f32], n: usize, r: usize) -> Vec<f32> {
    let line = |h: &[f32], at: &dyn Fn(usize, usize) -> usize| {
        let mut out = vec![0.0f32; n * n];
        for i in 0..n {
            let mut sum: f64 = (0..=2 * r).map(|k| h[at(i, (k + n - r) % n)] as f64).sum();
            for j in 0..n {
                out[at(i, j)] = (sum / (2 * r + 1) as f64) as f32;
                sum += h[at(i, (j + r + 1) % n)] as f64 - h[at(i, (j + n - r) % n)] as f64;
            }
        }
        out
    };
    let once = |h: &[f32]| line(&line(h, &|i, j| i * n + j), &|i, j| j * n + i);
    once(&once(h))
}

impl Crystal {
    /// Corners in order round it, for triangles from the first to each two others that
    /// follow, and how many. Flat, and as thin as it can be.
    pub fn outline(&self) -> Vec<Vec3> {
        let b = Basis::around(self.normal);
        let point = |r: f64, a: f64| {
            let (s, c) = (a + self.turn).sin_cos();
            self.at + (b.s * c + b.t * s) * (r * self.half)
        };
        let sixth = PI / 3.0;
        match self.form {
            Form::Plate => (0..6).map(|k| point(1.0, k as f64 * sixth)).collect(),
            Form::Needle => [
                (1.0, 0.0),
                (0.93, 0.13),
                (0.93, PI - 0.13),
                (1.0, PI),
                (0.93, PI + 0.13),
                (0.93, -0.13),
            ]
            .map(|(r, a)| point(r, a))
            .to_vec(),
            Form::Star { arms } => {
                let mut all = vec![self.at];
                for k in 0..arms {
                    let a = k as f64 * sixth;
                    all.extend([
                        point(0.22, a - 0.5 * sixth),
                        point(0.42, a - 0.24),
                        point(0.62, a - 0.26),
                        point(0.66, a - 0.09),
                        point(1.0, a),
                        point(0.66, a + 0.09),
                        point(0.62, a + 0.26),
                        point(0.42, a + 0.24),
                        point(0.22, a + 0.5 * sixth),
                    ]);
                }
                all
            }
        }
    }
}
