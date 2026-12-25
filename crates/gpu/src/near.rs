//! What `shade::near` looks up: light that landed, in every cube it is in reach of.

use crate::shade::{arg, landed, CUBE, OUTMOST};
use trace::near::Plan;

/// The buffers and words of `args` it goes by.
pub struct Near {
    pub near: Vec<u32>,
    pub close: Vec<u32>,
    pub starts: Vec<u32>,
    pub args: [(u32, u32); 5],
}

fn mix(x: u32) -> u32 {
    let x = (x ^ x >> 16).wrapping_mul(0x85EB_CA6B);
    let x = (x ^ x >> 13).wrapping_mul(0xC2B2_AE35);
    x ^ x >> 16
}
fn hash((c, size): ([f32; 3], u32)) -> u32 {
    let bits = |v: f32| if v == 0.0 { 0 } else { v.to_bits() };
    mix(mix(mix(bits(c[0]) ^ size) ^ bits(c[1])) ^ bits(c[2]))
}
/// One over the width of the cubes of a size.
fn per(size: u32) -> f32 {
    f32::from_bits((254 - size) << 23) * (1.0 / CUBE)
}
fn place(a: &[u32]) -> [f32; 3] {
    std::array::from_fn(|i| f32::from_bits(a[landed::PLACE as usize + i]))
}

impl Near {
    /// What `shade::near::seen` scales by: `rate` is how many other light paths there
    /// are for each camera path, and what is `sent` is counted against one of those.
    pub fn going(plan: &Plan, rate: f64, samples: u32) -> f32 {
        (rate * samples as f64 / (std::f64::consts::PI * plan.paths as f64 * plan.rounds as f64))
            as f32
    }
    /// Of records as the kernel leaves them, those of paths that landed.
    /// `reach` is how far to look for each metre from the eye.
    pub fn new(records: &[u32], paths: u64, reach: f32) -> Near {
        let mut all: Vec<(&[u32], [f32; 3], f32)> = records
            .chunks_exact(landed::STRIDE as usize)
            .map(|a| {
                let p = place(a);
                (a, p, p.iter().map(|v| v * v).sum::<f32>().sqrt() * reach)
            })
            .collect();
        let most = if all.is_empty() {
            1.0
        } else {
            let m = all.len() / 2;
            (3.0 * all.select_nth_unstable_by(m, |a, b| a.2.total_cmp(&b.2)).1 .2)
                .max(f32::MIN_POSITIVE)
        };
        let cube = |p: [f32; 3], r: f32| {
            let size = r.to_bits() >> 23;
            (p.map(|v| (v * per(size)).floor()), size)
        };
        all.retain(|a| cube(a.1, a.2.min(most)).0.iter().all(|c| c.abs() < OUTMOST));
        // Neighbours side by side, as whoever needs one needs those next.
        all.sort_by_cached_key(|a| hash(cube(a.1, a.2.min(most))));
        let n = (2 * all.len()).next_power_of_two();
        // Every bucket that a place in reach may fall into. The reach there differs a little.
        let mut put: Vec<(u32, u32)> = Vec::with_capacity(8 * all.len());
        for (i, &(_, p, r)) in all.iter().enumerate() {
            let slack = 1e-6 * p.iter().fold(0.0, |m: f32, v| m.max(v.abs()));
            let (low, high) = (
                ((1.0 - 1.01 * reach).max(0.25) * r).min(most),
                ((1.0 + 1.01 * reach) * r).min(most),
            );
            for size in low.to_bits() >> 23..=high.to_bits() >> 23 {
                let (r, k) = (high + slack, per(size));
                let wide = 1.0 / k;
                let (from, to) =
                    (p.map(|v| ((v - r) * k).floor()), p.map(|v| ((v + r) * k).floor()));
                let mut c = from;
                while c[2] <= to[2] {
                    let off: f32 = (0..3)
                        .map(|j| {
                            (c[j] * wide - p[j]).max(p[j] - (c[j] + 1.0) * wide).max(0.0).powi(2)
                        })
                        .sum();
                    if off <= r * r {
                        put.push((hash((c, size)) & (n as u32 - 1), i as u32));
                    }
                    c[0] += 1.0;
                    if c[0] > to[0] {
                        c = [from[0], c[1] + 1.0, c[2]];
                    }
                    if c[1] > to[1] {
                        c = [from[0], from[1], c[2] + 1.0];
                    }
                }
            }
        }
        let mut starts = vec![0u32; n + 1];
        for p in &put {
            starts[p.0 as usize + 1] += 1;
        }
        for i in 0..n {
            starts[i + 1] += starts[i];
        }
        // Whoever looks at many at once looks at some past the end.
        let apart = put.len() + 16;
        let (mut to, mut close) = (starts.clone(), vec![0; apart * 4]);
        for &(b, i) in &put {
            let at = to[b as usize] as usize;
            to[b as usize] += 1;
            // Two cubes in one bucket: once is enough.
            let twice = at > starts[b as usize] as usize && close[apart * 3 + at - 1] == i;
            let p = if twice { [f32::INFINITY; 3] } else { all[i as usize].1 };
            for j in 0..3 {
                close[apart * j + at] = p[j].to_bits();
            }
            close[apart * 3 + at] = i;
        }
        let mut near: Vec<u32> = all.iter().flat_map(|a| a.0).copied().collect();
        let share = 1.0 / (std::f64::consts::PI * paths as f64 * crate::shade::BAND as f64) as f32;
        let args = [
            (arg::REACH, reach.to_bits()),
            (arg::MOST, most.to_bits()),
            (arg::BUCKETS, n as u32 - 1),
            (arg::APART, apart as u32),
            (arg::SHARE, share.to_bits()),
        ];
        if near.is_empty() {
            near.push(0);
        }
        Near { near, close, starts, args }
    }
}
