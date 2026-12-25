//! Where lamps are bright. One that glows from a few cracks is found badly by
//! looking anywhere on it, so such lamps are looked at once, before the first ray.
//! Who aims at one tries a few points and takes one that is likely bright. What
//! the map says only moves noise about: `choose` pays back what it favours.

use spectra::*;

/// Points tried on such a lamp before one is taken.
pub const TRIES: u32 = 8;
/// Places to look at, all lamps of a scene together, and the least for one.
pub const LOOKS: u32 = 1 << 16;
pub const FEWEST: u32 = 1 << 8;
/// Words of a map: half for small boxes, half for boxes `WIDE` times as wide.
pub const WORDS: u32 = 1 << 17;
pub const WIDE: f64 = 3.0;
/// What counts for a dark place, over the mean: it may hold a crack nobody saw.
const LEAST: f64 = 0.1;

/// How bright lamps are, roughly, in small boxes of space, each over its lamp's
/// mean. Boxes find their word by a hash, and nobody asks who else is there:
/// surfaces go through few boxes, and a wrong answer costs noise alone.
#[derive(Clone, Debug, Default)]
pub struct Map {
    pub worth: Vec<f32>,
}

/// Where one lamp is in the map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    pub min: Vec3,
    /** small boxes a metre */
    pub fine: f64,
    /** keeps lamps apart */
    pub salt: u32,
}

impl Spot {
    /// The words that count for `p`, which add up.
    pub fn at(&self, p: Vec3) -> [usize; 2] {
        let q = (p - self.min) * self.fine;
        let i = |x: f64| x.max(0.0) as u32;
        let word = |q: Vec3| {
            let h = self.salt
                ^ i(q.x).wrapping_mul(0x9E37_79B1)
                ^ i(q.y).wrapping_mul(0x85EB_CA77)
                ^ i(q.z).wrapping_mul(0xC2B2_AE3D);
            ((h ^ h >> 15) & (WORDS / 2 - 1)) as usize
        };
        [word(q), WORDS as usize / 2 + word(q * (1.0 / WIDE))]
    }
}

/// Looks gathered so far: in each box their sum and how many.
#[derive(Default)]
pub struct Looks {
    seen: Vec<(f32, f32)>,
    lamps: u32,
}

impl Looks {
    /// Looks spread evenly over a lamp of `area` m² that starts at `min`. `None`
    /// for one that is about as bright all over, which gains nothing.
    pub fn add(&mut self, min: Vec3, area: f64, looks: &[(Vec3, f64)]) -> Option<Spot> {
        let n = looks.len() as f64;
        let mean = looks.iter().map(|l| l.1).sum::<f64>() / n;
        let odd = looks.iter().map(|l| l.1 * l.1).sum::<f64>() / n / (mean * mean);
        if !(mean > 0.0 && odd > 3.0 && odd < f64::INFINITY) {
            return None;
        }
        self.lamps += 1;
        self.seen.resize(WORDS as usize, (0.0, 0.0));
        // Three looks to a box. A surface goes through about 1.5 boxes for each that it could fill.
        let s = Spot {
            min,
            fine: (n / 3.0 / 1.5 / area).sqrt(),
            salt: self.lamps.wrapping_mul(0xD6E8_FEB9),
        };
        for l in looks {
            for i in s.at(l.0) {
                let (sum, count) = &mut self.seen[i];
                *sum += (l.1 / mean) as f32;
                *count += 1.0;
            }
        }
        Some(s)
    }
    /// Few looks fall in a small box: it adds what it has seen to what the wide one says.
    pub fn map(self) -> Map {
        let half = WORDS as usize / 2;
        Map {
            worth: self
                .seen
                .into_iter()
                .enumerate()
                .map(
                    |(i, (sum, n))| {
                        if i < half {
                            sum / (n + 1.0)
                        } else {
                            LEAST as f32 + 0.5 * sum / n.max(1.0)
                        }
                    },
                )
                .collect(),
        }
    }
}

impl Map {
    /// One of `TRIES` things that `one` makes, by the worth of the point that it
    /// comes with, and what light from there is worth for that.
    pub fn choose<T>(
        &self,
        spot: &Spot,
        rng: &mut Rng,
        mut one: impl FnMut(&mut Rng) -> Option<(T, Vec3)>,
    ) -> Option<(T, f64)> {
        let (mut sum, mut best) = (0.0, None);
        for _ in 0..TRIES {
            let Some((t, p)) = one(rng) else { continue };
            let [a, b] = spot.at(p);
            let worth = (self.worth[a] + self.worth[b]) as f64;
            sum += worth;
            if rng.f64() * sum < worth {
                best = Some((t, worth));
            }
        }
        best.map(|(t, worth)| (t, sum / (worth * TRIES as f64)))
    }
}
