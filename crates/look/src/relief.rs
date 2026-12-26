//! The fine relief of a snow surface, as slopes for its shading: grains of all sizes that
//! lie as they fell, deeper here and almost smooth there, and a few lumps.
//!
//! Slopes only. Shadows between grains a millimetre wide are left out on purpose: light
//! walks further than that inside snow and fills them.
use crate::crust::{evened, halves, Crust, Fall};
use crate::sparkle::{bits, pair};
use spectra::{vec3, Vec3};
use std::sync::{Arc, OnceLock};

/// What lies on the grains, each 1 for as much as day-old snow has and 0 for none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lies {
    /** heaps of broken crumbs */
    pub crumbs: f64,
    /** patches that have clumped or crusted over */
    pub clumps: f64,
    /** round pellets */
    pub lumps: f64,
}
impl Default for Lies {
    fn default() -> Self {
        Lies { crumbs: 1.0, clumps: 1.0, lumps: 0.0 }
    }
}

#[derive(Clone)]
pub struct Relief {
    /// Metres from the middle height, root mean square.
    pub depth: f64,
    /// How much depth and flashes differ from place to place: 0 not at all, 1 a lot.
    pub uneven: f64,
    pub lies: Lies,
    crust: Arc<Crust>,
    fine: Arc<Fine>,
}

/// Grains and lumps of every size up to a centimetre, 16 cm wide.
fn crust() -> Arc<Crust> {
    static ONE: OnceLock<Arc<Crust>> = OnceLock::new();
    ONE.get_or_init(|| {
        Arc::new(Crust::new(Fall {
            side: 0.16,
            cells: 1024,
            crystal: 1.1e-3,
            clump: 1.4e-3,
            together: 14.0,
            layers: 4.0,
            soft: 0.16e-3,
            settled: 1.0,
            seed: 4,
        }))
    })
    .clone()
}

/// The finest grains, a third of a millimetre wide: slopes that know nothing of each
/// other, on a tile that repeats. Seen from further away they even out by themselves.
struct Fine {
    side: f64,
    slopes: [Vec<(usize, Vec<f32>)>; 2],
}

fn fine() -> Arc<Fine> {
    static ONE: OnceLock<Arc<Fine>> = OnceLock::new();
    ONE.get_or_init(|| {
        const N: usize = 1024;
        let slopes = [1u64, 2].map(|which| {
            let raw = |i: usize, j: usize| {
                let [u, v] = pair(bits(bits(which) ^ ((i % N) * N + j % N) as u64));
                (-2.0 * u.ln()).sqrt() * (2.0 * std::f64::consts::PI * v).cos()
            };
            // Evened out over the neighbours, and back to a spread of 1.
            let top = (0..N * N)
                .map(|k| {
                    let (i, j) = (k / N, k % N);
                    let sum: f64 = [(0, 1.0), (1, 2.0), (2, 1.0)]
                        .iter()
                        .flat_map(|(a, p)| {
                            [(0, 1.0), (1, 2.0), (2, 1.0)].map(|(b, q)| p * q * raw(i + a, j + b))
                        })
                        .sum();
                    (sum / 6.0) as f32
                })
                .collect();
            halves(N, top)
        });
        Arc::new(Fine { side: 0.17, slopes })
    })
    .clone()
}

/// Slope of the finest grains, root mean square, for each metre of depth.
const STEEP: f64 = 7.5e3;
/// Coarser unevenness, for what is seen from metres to hundreds of metres away, where a
/// mesh has no more detail: (how much larger than the finest grains, slope for `uneven` 1).
/// No two sizes divide each other, so that the tiles never line up. Judged by eye.
const COARSER: [(f64, f64); 3] = [(7.3, 0.03), (53.9, 0.03), (397.0, 0.03)];

/// How deep clumps are, in metres, root mean square, for `uneven` and `clumps` 1. Judged by eye.
const CLUMPS: f64 = 0.26e-3;

impl Relief {
    pub fn new(depth: f64, uneven: f64) -> Self {
        Relief { depth, uneven, lies: Lies::default(), crust: crust(), fine: fine() }
    }

    /// The normal of the grains at `p`, on a surface with normal `n`, for a pixel that
    /// covers `width` metres.
    pub fn normal(&self, p: Vec3, n: Vec3, width: f64) -> Vec3 {
        if self.depth <= 0.0 {
            return n;
        }
        let (axis, a, b) = axes(n);
        let q = p.to_array();
        let (x, y) = (q[a], q[b]);
        let rms = self.crust.rough();
        let here = self.here(p, 1);
        let depth = self.depth * here / rms;
        // The tile twice, turned and at another size, so that it is not seen to repeat.
        let height = |x: f64, y: f64| {
            self.crust.soft_height(x * 0.921 + y * 0.390, y * 0.921 - x * 0.390, width)
                + 0.6
                    * 2.3
                    * self.crust.soft_height(
                        (x * 0.454 - y * 0.891) / 2.3,
                        (y * 0.454 + x * 0.891) / 2.3,
                        width / 2.3,
                    )
        };
        // Here and there the snow has clumped or crusted over: coarser, with edges.
        let clumped = if self.lies.clumps <= 0.0 {
            0.0
        } else {
            self.uneven
                * self.lies.clumps
                * smooth_step(
                    0.1,
                    0.75,
                    0.8 * noise(p * (1.0 / 0.11), 51) + 0.7 * noise(p * (1.0 / 0.037), 52) + 0.25,
                )
        };
        let clumps = |x: f64, y: f64| {
            if clumped <= 0.0 {
                0.0
            } else {
                let h = self.crust.soft_height(
                    (x * 0.731 + y * 0.682) / 6.3,
                    (y * 0.731 - x * 0.682) / 6.3,
                    width / 6.3,
                ) / rms;
                // Flat on top, as crust is.
                CLUMPS * clumped * if h > 0.3 { 0.3 + 0.35 * (h - 0.3) } else { h }
            }
        };
        let step = width.max(0.2e-3);
        let (h, lump) = (height(x, y), |x: f64, y: f64| if self.lies.lumps > 0.0 { self.lumps(x, y, axis, width) } else { 0.0 } + if self.lies.crumbs > 0.0 { self.crumbs(x, y, axis, width) } else { 0.0 });
        let l = lump(x, y);
        let c = clumps(x, y);
        let slope = |dx: f64, dy: f64| {
            ((height(x + dx, y + dy) - h) * depth
                + (lump(x + dx, y + dy) - l)
                + (clumps(x + dx, y + dy) - c))
                / step
        };
        let mut g = [0.0; 3];
        // These differ less from place to place: every snow has grains.
        let steep = STEEP * self.depth * here.cbrt();
        let fine = |k: usize| steep * evened(&self.fine.slopes[k], self.fine.side, x, y, width);
        (g[a], g[b]) = (slope(step, 0.0) + fine(0), slope(0.0, step) + fine(1));
        for (k, (size, steep)) in COARSER.into_iter().enumerate() {
            // Turned against each other, so that no grid shows.
            let (s, c) = (0.7 + 1.1 * k as f64).sin_cos();
            let (x, y) = ((c * x + s * y) / size, (c * y - s * x) / size);
            let side = |k: usize| {
                self.uneven
                    * steep
                    * evened(&self.fine.slopes[k], self.fine.side, x, y, width / size)
            };
            (g[a], g[b]) = (g[a] + side(0), g[b] + side(1));
        }
        let g = vec3(g[0], g[1], g[2]);
        let m = n - (g - n * g.dot(n));
        m.normalized()
    }

    /// Single round lumps, a millimetre or few across, as pellets of soft hail are.
    fn lumps(&self, x: f64, y: f64, axis: usize, width: f64) -> f64 {
        const APART: f64 = 0.02;
        // From further away they are lost.
        if width > APART / 5.0 {
            return 0.0;
        }
        let mut sum = 0.0;
        let (i, j) = ((x / APART - 0.5).floor() as i64, (y / APART - 0.5).floor() as i64);
        for k in 0..4 {
            let (i, j) = (i + (k & 1), j + (k >> 1));
            let key = bits(axis as u64 ^ (i as u64) << 34 ^ (j as u32 as u64) << 2);
            let ([one, two], [x0, y0]) = (pair(key), pair(bits(key)));
            if one > 0.35 * self.uneven * self.lies.lumps {
                continue;
            }
            let r = 0.8e-3 / (1.0 - 0.93 * two).sqrt();
            let at = [(i as f64 + 0.3 + 0.4 * x0) * APART, (j as f64 + 0.3 + 0.4 * y0) * APART];
            // As much snow in it, wider and lower.
            let (r, low) = ((r * r + width * width).sqrt(), r.powi(3) / (r * r + width * width));
            let d = ((x - at[0]).powi(2) + (y - at[1]).powi(2)) / (r * r);
            if d < 1.0 {
                sum += 0.3 * low * (1.0 - d) * (1.0 - d);
            }
        }
        sum
    }

    /// Crumbs: what broke off a crust or fell from a twig, in small heaps here and there.
    /// Many tiny ones to each large one, no two of one outline, flat where they broke.
    fn crumbs(&self, x: f64, y: f64, axis: usize, width: f64) -> f64 {
        const APART: f64 = 0.03;
        // From further away they are lost.
        if width > APART / 6.0 {
            return 0.0;
        }
        let mut sum = 0.0f64;
        let (i, j) = ((x / APART - 0.5).floor() as i64, (y / APART - 0.5).floor() as i64);
        for k in 0..4 {
            let (i, j) = (i + (k & 1), j + (k >> 1));
            let key = bits(axis as u64 ^ (i as u64) << 34 ^ (j as u32 as u64) << 2);
            let ([some, heap], [x0, y0]) = (pair(key), pair(bits(key)));
            if some > 0.13 * self.uneven * self.lies.crumbs {
                continue;
            }
            for n in 0..1 + (7.0 * heap * heap) as u64 {
                let more = |i: u64| pair(bits(key.wrapping_add(16 * n + i + 1)));
                let ([size, turn], [dx, dy], [a, b], [tilt, flat]) =
                    (more(0), more(1), more(2), more(3));
                // As many of twice the size as a sixth.
                let r = 0.35e-3 / (1.0 - 0.997 * size).powf(0.4);
                let near = if n == 0 { 0.0 } else { 0.25 };
                let at = [
                    (i as f64 + 0.35 + 0.3 * x0 + near * (dx - 0.5)) * APART,
                    (j as f64 + 0.35 + 0.3 * y0 + near * (dy - 0.5)) * APART,
                ];
                let (x, y) = (x - at[0], y - at[1]);
                let far = x.hypot(y);
                if far > 2.0 * (r + width) {
                    continue;
                }
                let phi = y.atan2(x) + 6.3 * turn;
                let edge = r
                    * (1.0
                        + 0.32 * (2.0 * phi).cos()
                        + 0.22 * (3.0 * phi + 6.3 * a).cos()
                        + 0.13 * (5.0 * phi + 6.3 * b).cos());
                // As much snow in it, wider and lower.
                let (wide, low) =
                    ((edge * edge + width * width).sqrt(), r.powi(3) / (r * r + width * width));
                let d = far / wide;
                if d < 1.0 {
                    sum = sum.max(
                        low * (0.9 * (1.0 - d * d))
                            .min(0.25 + 0.3 * flat + 0.45 * (tilt - 0.5) * (phi.cos() * d + 1.0)),
                    );
                }
            }
        }
        sum
    }

    /// How rough, or how rich in crystals, a place is against the average of 1: patches
    /// from 2 to 30 centimetres wide. `what` tells the two apart.
    pub fn here(&self, p: Vec3, what: u32) -> f64 {
        if self.uneven <= 0.0 {
            return 1.0;
        }
        let v = 0.55 * noise(p * (1.0 / 0.17), what)
            + 0.5 * noise(p * (1.0 / 0.06), what + 10)
            + 0.4 * noise(p * (1.0 / 0.021), what + 20);
        // As e^x has a mean of e^(s²/2) for a spread of s.
        let s = self.uneven;
        (s * v * 2.6 - 0.5 * s * s * 0.72).exp().min(6.0)
    }
    /// The same for crystals, which also lie in clusters of a few millimetres, as arms of
    /// one flake and flakes that fell together do.
    pub fn crystals(&self, p: Vec3) -> f64 {
        if self.uneven <= 0.0 {
            return 1.0;
        }
        let v = 0.6 * noise(p * (1.0 / 0.009), 41) + 0.6 * noise(p * (1.0 / 0.0037), 42);
        let s = 1.6 * self.uneven;
        self.here(p, 2) * (s * v * 2.6 - 0.5 * s * s * 0.73).exp().min(6.0)
    }
}

pub(crate) fn axes(n: Vec3) -> (usize, usize, usize) {
    let m = n.to_array().map(f64::abs);
    let axis = if m[2] >= m[0] && m[2] >= m[1] {
        2
    } else if m[1] >= m[0] {
        1
    } else {
        0
    };
    (axis, (axis + 1) % 3, (axis + 2) % 3)
}

fn smooth_step(a: f64, b: f64, x: f64) -> f64 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Smooth, between -1 and 1, spread about 0.33, with features a unit wide.
fn noise(p: Vec3, seed: u32) -> f64 {
    let c = p.to_array().map(f64::floor);
    let f: [f64; 3] = std::array::from_fn(|i| {
        let t = p.to_array()[i] - c[i];
        t * t * (3.0 - 2.0 * t)
    });
    let c = c.map(|v| v as i64);
    (0..8)
        .map(|k| {
            let o = [k & 1, k >> 1 & 1, k >> 2 & 1];
            let w: f64 = (0..3).map(|i| if o[i] == 1 { f[i] } else { 1.0 - f[i] }).product();
            let key = (0..3).fold(seed as u64 + 77, |h, i| {
                (h ^ (c[i] + o[i]) as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(27)
            });
            w * (pair(bits(key))[0] * 2.0 - 1.0)
        })
        .sum()
}
