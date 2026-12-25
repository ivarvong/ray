//! Sums that come out the same whatever the order and grouping, so parts of a
//! picture made in different places join without a trace.

/// Fixed point in steps of 2⁻⁸⁰, up to about 10¹⁴ either way. Values above
/// 4·10⁻⁹ go in without loss; smaller ones lose less than 10⁻²⁴.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Exact(pub i128);

const STEPS: f64 = (1u128 << 80) as f64;

impl Exact {
    pub fn value(self) -> f64 {
        self.0 as f64 / STEPS
    }
}
impl From<f64> for Exact {
    fn from(v: f64) -> Exact {
        Exact((v * STEPS) as i128)
    }
}
impl std::ops::AddAssign for Exact {
    fn add_assign(&mut self, o: Exact) {
        self.0 = self.0.saturating_add(o.0);
    }
}

/// How many values fall in each narrow band. Bands are 0.8% wide, so what is
/// read off is right to 0.4%, and histograms of parts add up to that of the whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Histogram(pub Vec<u32>);

impl Default for Histogram {
    fn default() -> Self {
        Histogram(vec![0; Histogram::BANDS])
    }
}

impl Histogram {
    /// Bands are the upper half of a positive `f32`.
    pub const BANDS: usize = 1 << 15;
    /// Negative values and NaN count as 0.
    pub fn add(&mut self, v: f32) {
        self.0[(v.max(0.0).to_bits() >> 16) as usize & (Self::BANDS - 1)] += 1;
    }
    pub fn merge(&mut self, o: &Histogram) {
        for (a, b) in self.0.iter_mut().zip(&o.0) {
            *a += b;
        }
    }
    pub fn count(&self) -> u64 {
        self.0.iter().map(|&n| n as u64).sum()
    }
    /// The middle of each band in use, and how many are in it, rising.
    pub fn bands(&self) -> impl Iterator<Item = (f64, u64)> + '_ {
        self.0.iter().enumerate().filter(|b| *b.1 > 0).map(|(i, &n)| {
            let middle = if i == 0 { 0.0 } else { f32::from_bits((i as u32) << 16 | 0x8000) };
            (middle as f64, n as u64)
        })
    }
    pub fn median(&self) -> f64 {
        let half = self.count() / 2;
        let mut seen = 0;
        self.bands()
            .find(|(_, n)| {
                seen += n;
                seen > half
            })
            .map_or(0.0, |b| b.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn any_order_and_grouping_gives_the_same_bits() {
        let v: Vec<f64> = (0..10_000)
            .map(|i| ((i * 7919) % 10_007) as f64 * 1.234_567e-5 * 10f64.powi(i % 9 - 6))
            .collect();
        let sum = |it: &mut dyn Iterator<Item = &f64>| {
            it.fold(Exact::default(), |mut a, &x| {
                a += x.into();
                a
            })
        };
        let whole = sum(&mut v.iter());
        assert_eq!(whole, sum(&mut v.iter().rev()));
        let mut parts = Exact::default();
        for c in v.chunks(77) {
            parts += sum(&mut c.iter());
        }
        assert_eq!(whole, parts);
        assert!((whole.value() / v.iter().sum::<f64>() - 1.0).abs() < 1e-13);
    }
    #[test]
    fn median_is_close_and_parts_merge() {
        let v: Vec<f32> = (1..=1001).map(|i| i as f32 * 0.37).collect();
        let (mut a, mut b, mut all) =
            (Histogram::default(), Histogram::default(), Histogram::default());
        for (i, x) in v.iter().enumerate() {
            if i % 3 == 0 {
                a.add(*x)
            } else {
                b.add(*x)
            }
            all.add(*x);
        }
        a.merge(&b);
        assert_eq!(a, all);
        assert!((all.median() / (501.0 * 0.37) - 1.0).abs() < 0.005, "{}", all.median());
    }
}
