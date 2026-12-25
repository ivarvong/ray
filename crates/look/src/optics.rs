//! Measured optical constants and the functions of wavelength built on them.
//! Every table in `data/` names its source on its first line.
use spectra::{SpectralFn, N_LAMBDA};
use std::sync::Arc;

/// Rows of numbers from an embedded CSV; `#` lines are comments.
pub(crate) fn rows<const N: usize>(csv: &str) -> Vec<[f64; N]> {
    csv.lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|l| {
            let mut cells = l.split(',').map(|c| c.trim().parse::<f64>().expect("numeric cell"));
            std::array::from_fn(|_| cells.next().expect("enough columns"))
        })
        .collect()
}

/// Piecewise-linear function of wavelength, held constant past its ends.
#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    nm: Vec<f64>,
    value: Vec<f64>,
}

impl Table {
    /// Panics unless wavelengths strictly increase: a bad table is a bug in the scene.
    pub fn new(points: impl IntoIterator<Item = (f64, f64)>) -> Self {
        let (nm, value): (Vec<_>, Vec<_>) = points.into_iter().unzip();
        assert!(!nm.is_empty() && nm.windows(2).all(|w| w[0] < w[1]), "wavelengths must increase");
        Self { nm, value }
    }
}

impl SpectralFn for Table {
    fn at(&self, nm: f64) -> f64 {
        let hi = self.nm.partition_point(|&x| x <= nm);
        match hi {
            0 => self.value[0],
            h if h == self.nm.len() => self.value[h - 1],
            h => {
                let t = (nm - self.nm[h - 1]) / (self.nm[h] - self.nm[h - 1]);
                self.value[h - 1] + (self.value[h] - self.value[h - 1]) * t
            }
        }
    }
}

/// Refractive index of a clear medium. Wavelengths in µm inside the formulas.
#[derive(Clone, Debug, PartialEq)]
pub enum Index {
    Constant(f64),
    /// As measured, by wavelength.
    Table(Arc<Table>),
    /// n² = 1 + Σ Bλ²/(λ² − C), C in µm².
    Sellmeier {
        b: [f64; 3],
        c: [f64; 3],
    },
    /// Two-term Cauchy through a catalogue's n_d and Abbe number.
    Abbe {
        nd: f64,
        vd: f64,
    },
}

const LINE_D: f64 = 0.587_561_8;
const LINE_F: f64 = 0.486_132_7;
const LINE_C: f64 = 0.656_272_5;

impl Index {
    pub const VACUUM: Index = Index::Constant(1.0);
    /// Schott catalogue 2017-01-20, via refractiveindex.info.
    pub const N_BK7: Index = Index::Sellmeier {
        b: [1.03961212, 0.231792344, 1.01046945],
        c: [0.00600069867, 0.0200179144, 103.560653],
    };
    /// Dense flint: strong dispersion. Schott catalogue 2017-01-20.
    pub const N_SF11: Index = Index::Sellmeier {
        b: [1.73759695, 0.313747346, 1.89878101],
        c: [0.013188707, 0.0623068142, 155.23629],
    };
    /// Lead flint, close to cut crystal. Schott catalogue 2017-01-20.
    pub const F2: Index = Index::Sellmeier {
        b: [1.34533359, 0.209073176, 0.937357162],
        c: [0.00997743871, 0.0470450767, 111.886764],
    };
    /// Malitson 1965, doi:10.1364/JOSA.55.001205.
    pub const FUSED_SILICA: Index = Index::Sellmeier {
        b: [0.6961663, 0.4079426, 0.8974794],
        c: [0.0684043 * 0.0684043, 0.1162414 * 0.1162414, 9.896161 * 9.896161],
    };
    /// Peter 1923, doi:10.1007/BF01330484 (226 to 760 nm).
    pub const DIAMOND: Index =
        Index::Sellmeier { b: [0.3306, 4.3356, 0.0], c: [0.1750 * 0.1750, 0.1060 * 0.1060, 0.0] };

    /// V_d = (n_d − 1)/(n_F − n_C).
    pub fn abbe_number(&self) -> f64 {
        (self.at(LINE_D * 1e3) - 1.0) / (self.at(LINE_F * 1e3) - self.at(LINE_C * 1e3))
    }
}

impl Index {
    /// `at` for all wavelengths of a path at once: the same numbers, and the
    /// divisions go side by side.
    #[inline(never)]
    pub fn each(&self, nm: [f64; N_LAMBDA]) -> [f64; N_LAMBDA] {
        let Index::Sellmeier { b, c } = self else { return nm.map(|nm| self.at(nm)) };
        let um2 = nm.map(|nm| (nm * 1e-3).powi(2));
        let mut sum = [0.0; N_LAMBDA];
        for (b, c) in b.iter().zip(c) {
            for (sum, um2) in sum.iter_mut().zip(&um2) {
                *sum += b * um2 / (um2 - c);
            }
        }
        sum.map(|sum| (1.0 + sum).sqrt())
    }
}

impl SpectralFn for Index {
    fn at(&self, nm: f64) -> f64 {
        let um2 = (nm * 1e-3).powi(2);
        match self {
            Index::Constant(n) => *n,
            Index::Table(t) => t.at(nm),
            Index::Sellmeier { b, c } => {
                (1.0 + (0..3).map(|i| b[i] * um2 / (um2 - c[i])).sum::<f64>()).sqrt()
            }
            Index::Abbe { nd, vd } => {
                let b = (nd - 1.0) / (vd * (LINE_F.powi(-2) - LINE_C.powi(-2)));
                nd + b * (1.0 / um2 - LINE_D.powi(-2))
            }
        }
    }
}

/// Metals with measured complex index n + ik.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Metal {
    Gold,
    Silver,
    Copper,
    Aluminium,
    Chromium,
    Titanium,
    Iron,
    Nickel,
}

impl Metal {
    pub const ALL: [Metal; 8] = [
        Metal::Gold,
        Metal::Silver,
        Metal::Copper,
        Metal::Aluminium,
        Metal::Chromium,
        Metal::Titanium,
        Metal::Iron,
        Metal::Nickel,
    ];

    /// Johnson & Christy 1972 (Au, Ag, Cu) and 1974 (Cr, Ti, Fe, Ni); Rakić 1995 (Al).
    pub fn constants(self) -> ComplexIndex {
        let csv = match self {
            Metal::Gold => include_str!("../data/au.csv"),
            Metal::Silver => include_str!("../data/ag.csv"),
            Metal::Copper => include_str!("../data/cu.csv"),
            Metal::Aluminium => include_str!("../data/al.csv"),
            Metal::Chromium => include_str!("../data/cr.csv"),
            Metal::Titanium => include_str!("../data/ti.csv"),
            Metal::Iron => include_str!("../data/fe.csv"),
            Metal::Nickel => include_str!("../data/ni.csv"),
        };
        let r = rows::<3>(csv);
        ComplexIndex {
            n: Arc::new(Table::new(r.iter().map(|&[nm, n, _]| (nm, n)))),
            k: Arc::new(Table::new(r.iter().map(|&[nm, _, k]| (nm, k)))),
        }
    }
}

#[derive(Clone)]
pub struct ComplexIndex {
    pub n: Arc<dyn SpectralFn>,
    pub k: Arc<dyn SpectralFn>,
}

struct Scaled(Arc<dyn SpectralFn>, f64);
impl SpectralFn for Scaled {
    fn at(&self, nm: f64) -> f64 {
        self.0.at(nm) * self.1
    }
}

impl ComplexIndex {
    /// The same metal seen from inside a medium of index `n`.
    pub fn under(self, n: f64) -> Self {
        Self { n: Arc::new(Scaled(self.n, 1.0 / n)), k: Arc::new(Scaled(self.k, 1.0 / n)) }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Interface {
    pub reflectance: f64,
    /** cos of the transmitted angle, ≥ 0 */
    pub cos_t: f64,
}

/// Unpolarised Fresnel for two clear media. `eta` = n_far / n_near. Total
/// internal reflection gives reflectance 1.
pub fn fresnel(cos_i: f64, eta: f64) -> Interface {
    let c = cos_i.clamp(0.0, 1.0);
    let c2t = 1.0 - (1.0 - c * c) / (eta * eta);
    if c2t <= 0.0 {
        return Interface { reflectance: 1.0, cos_t: 0.0 };
    }
    let ct = c2t.sqrt();
    let s = (c - eta * ct) / (c + eta * ct);
    let p = (eta * c - ct) / (eta * c + ct);
    Interface { reflectance: 0.5 * (s * s + p * p), cos_t: ct }
}

/// Unpolarised Fresnel for a metal, exact (Born & Wolf §14.2). `n`, `k`
/// relative to the medium the light comes from.
pub fn fresnel_metal(cos_i: f64, n: f64, k: f64) -> f64 {
    let c = cos_i.clamp(0.0, 1.0);
    let (c2, s2) = (c * c, 1.0 - c * c);
    let t = n * n - k * k - s2;
    let a2b2 = (t * t + 4.0 * n * n * k * k).sqrt();
    let a = (0.5 * (a2b2 + t)).max(0.0).sqrt();
    let rs = (a2b2 + c2 - 2.0 * a * c) / (a2b2 + c2 + 2.0 * a * c);
    let q = c2 * a2b2 + s2 * s2;
    let r = 2.0 * a * c * s2;
    0.5 * rs * (1.0 + (q - r) / (q + r))
}

/// Cosine-weighted mean 2∫F(μ)μdμ by the midpoint rule.
pub(crate) fn cosine_mean(f: impl Fn(f64) -> f64) -> f64 {
    const N: usize = 256;
    (0..N).map(|i| (i as f64 + 0.5) / N as f64).map(|mu| f(mu) * mu).sum::<f64>() * 2.0 / N as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glasses_match_their_catalogue_entries() {
        // Schott data sheets: n_d and V_d.
        for (g, nd, vd) in [
            (Index::N_BK7, 1.51680, 64.17),
            (Index::N_SF11, 1.78472, 25.68),
            (Index::F2, 1.62004, 36.37),
            (Index::FUSED_SILICA, 1.45846, 67.82),
        ] {
            assert!((g.at(587.5618) - nd).abs() < 2e-5, "{g:?} {}", g.at(587.5618));
            assert!((g.abbe_number() - vd).abs() < 0.05, "{g:?} {}", g.abbe_number());
        }
        assert!((Index::DIAMOND.at(589.0) - 2.417).abs() < 1e-3);
        let a = Index::Abbe { nd: 1.7, vd: 30.0 };
        assert!((a.at(587.5618) - 1.7).abs() < 1e-12 && (a.abbe_number() - 30.0).abs() < 1e-9);
    }

    #[test]
    fn metal_fresnel_reduces_to_dielectric_and_known_values() {
        for i in 1..=20 {
            let c = i as f64 / 20.0;
            assert!((fresnel_metal(c, 1.5, 0.0) - fresnel(c, 1.5).reflectance).abs() < 1e-12);
        }
        // Normal incidence closed form ((n−1)²+k²)/((n+1)²+k²).
        for m in Metal::ALL {
            let c = m.constants();
            for nm in [400.0, 550.0, 700.0] {
                let (n, k) = (c.n.at(nm), c.k.at(nm));
                let want = ((n - 1.0).powi(2) + k * k) / ((n + 1.0).powi(2) + k * k);
                assert!((fresnel_metal(1.0, n, k) - want).abs() < 1e-12);
            }
        }
        let au = Metal::Gold.constants();
        let r = |nm| fresnel_metal(1.0, au.n.at(nm), au.k.at(nm));
        assert!(r(450.0) < 0.42 && r(700.0) > 0.95, "gold is yellow: {} {}", r(450.0), r(700.0));
    }
}
