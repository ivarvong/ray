//! From spectra to numbers a screen understands: the CIE 1931 observer,
//! white points, RGB primaries, and reflectances from RGB.
use crate::optics::{rows, Table};
use spectra::{SpectralFn, Spectrum, Wavelengths};
use std::sync::OnceLock;

pub type Rgb = [f64; 3];
pub type Xyz = [f64; 3];
pub type Mat3 = [[f64; 3]; 3];

/// Peak luminous efficacy, lm/W.
pub const K_M: f64 = 683.002;

pub fn mul(m: &Mat3, v: [f64; 3]) -> [f64; 3] {
    m.map(|r| r[0] * v[0] + r[1] * v[1] + r[2] * v[2])
}
pub fn matmul(a: &Mat3, b: &Mat3) -> Mat3 {
    std::array::from_fn(|i| std::array::from_fn(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum()))
}
pub fn inverse(m: &Mat3) -> Mat3 {
    let c = |i: usize, j: usize| {
        let (a, b, p, q) = ((i + 1) % 3, (i + 2) % 3, (j + 1) % 3, (j + 2) % 3);
        m[a][p] * m[b][q] - m[a][q] * m[b][p]
    };
    let det = (0..3).map(|j| m[0][j] * c(0, j)).sum::<f64>();
    std::array::from_fn(|i| std::array::from_fn(|j| c(j, i) / det))
}

/// x̄, ȳ, z̄ at any wavelength (1 nm table, linear between).
pub fn cmf(nm: f64) -> Xyz {
    static T: OnceLock<Vec<[f64; 4]>> = OnceLock::new();
    let t = T.get_or_init(|| rows::<4>(include_str!("../data/cie_1931_2deg.csv")));
    let x = nm - t[0][0];
    if !(0.0..=(t.len() - 1) as f64).contains(&x) {
        return [0.0; 3];
    }
    let i = (x as usize).min(t.len() - 2);
    std::array::from_fn(|k| crate::math::lerp(t[i][k + 1], t[i + 1][k + 1], x - i as f64))
}

/// Luminance (cd/m²) of `Frame` value Y = 1: the contract scales radiance
/// 1 W·m⁻²·sr⁻¹·nm⁻¹ at every wavelength to 1. Every function in this crate
/// that takes a `Frame` expects that scale.
pub fn luminance_unit() -> f64 {
    integrate(&1.0)[1]
}

/// XYZ of a whole spectrum in cd/m², 1 nm steps.
pub fn integrate(s: &dyn SpectralFn) -> Xyz {
    (360..=830).fold([0.0; 3], |sum, nm| {
        let (c, v) = (cmf(nm as f64), s.at(nm as f64) * K_M);
        std::array::from_fn(|j| sum[j] + c[j] * v)
    })
}

/// CIE D65, relative power, 100 at 560 nm.
pub fn d65() -> &'static Table {
    static T: OnceLock<Table> = OnceLock::new();
    T.get_or_init(|| {
        Table::new(rows::<2>(include_str!("../data/d65.csv")).into_iter().map(|[l, v]| (l, v)))
    })
}

/// Planck's law, W·m⁻²·sr⁻¹·nm⁻¹ (CODATA 2018 constants).
#[derive(Clone, Copy, Debug)]
pub struct Blackbody {
    pub kelvin: f64,
}
impl SpectralFn for Blackbody {
    fn at(&self, nm: f64) -> f64 {
        const H: f64 = 6.626_070_15e-34;
        const C: f64 = 299_792_458.0;
        const K: f64 = 1.380_649e-23;
        let l = nm * 1e-9;
        2.0 * H * C * C / (l.powi(5) * ((H * C / (l * K * self.kelvin)).exp() - 1.0)) * 1e-9
    }
}

/// White points as CIE xy.
pub const D65: [f64; 2] = [0.3127, 0.3290];
pub fn white(xy: [f64; 2]) -> Xyz {
    [xy[0] / xy[1], 1.0, (1.0 - xy[0] - xy[1]) / xy[1]]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Primaries {
    Rec709,
    P3,
    Rec2020,
    AcesCg,
}

impl Primaries {
    fn xy(self) -> ([[f64; 2]; 3], [f64; 2]) {
        match self {
            Primaries::Rec709 => ([[0.64, 0.33], [0.30, 0.60], [0.15, 0.06]], D65),
            Primaries::P3 => ([[0.68, 0.32], [0.265, 0.69], [0.15, 0.06]], D65),
            Primaries::Rec2020 => ([[0.708, 0.292], [0.170, 0.797], [0.131, 0.046]], D65),
            Primaries::AcesCg => {
                ([[0.713, 0.293], [0.165, 0.830], [0.128, 0.044]], [0.32168, 0.33767])
            }
        }
    }
    /// SMPTE RP 177: scale primaries so RGB (1,1,1) is the white point.
    pub fn to_xyz(self) -> Mat3 {
        let (p, w) = self.xy();
        let c = p.map(white);
        let m: Mat3 = std::array::from_fn(|i| std::array::from_fn(|j| c[j][i]));
        let s = mul(&inverse(&m), white(w));
        m.map(|r| std::array::from_fn(|j| r[j] * s[j]))
    }
    pub fn from_xyz(self) -> Mat3 {
        inverse(&self.to_xyz())
    }
    /// From XYZ as rendered (D65 is neutral) to these primaries' own white.
    pub fn from_xyz_adapted(self) -> Mat3 {
        matmul(&self.from_xyz(), &adapt(white(D65), white(self.xy().1)))
    }
    /// Red, green, blue, white as x, y pairs, the order EXR wants.
    pub fn chromaticities(self) -> [f64; 8] {
        let (p, w) = self.xy();
        [p[0][0], p[0][1], p[1][0], p[1][1], p[2][0], p[2][1], w[0], w[1]]
    }
}

/// Bradford adaptation: what was white under `from` looks white under `to`.
pub fn adapt(from: Xyz, to: Xyz) -> Mat3 {
    const B: Mat3 =
        [[0.8951, 0.2664, -0.1614], [-0.7502, 1.7135, 0.0367], [0.0389, -0.0685, 1.0296]];
    let (a, b) = (mul(&B, from), mul(&B, to));
    let scaled: Mat3 = std::array::from_fn(|i| B[i].map(|v| v * b[i] / a[i]));
    matmul(&inverse(&B), &scaled)
}

/// A smooth reflectance, always within (0, 1) (Jakob & Hanika 2019).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sigmoid(pub [f64; 3]);

impl SpectralFn for Sigmoid {
    fn at(&self, nm: f64) -> f64 {
        let t = (nm - 360.0) / 470.0;
        let x = (self.0[0] * t + self.0[1]) * t + self.0[2];
        0.5 + x / (2.0 * (1.0 + x * x).sqrt())
    }
}

/// The reflectance that shows linear Rec.709 `rgb` (each in 0..1) under D65,
/// by damped Gauss–Newton. Clamped just inside what a real surface can do.
pub fn reflectance(rgb: Rgb) -> Sigmoid {
    let goal = rgb.map(|c| c.clamp(0.002, 0.998));
    let lit = |c: [f64; 3]| {
        let s = Sigmoid(c);
        let product =
            Table::new((72..=166).map(|i| i as f64 * 5.0).map(|nm| (nm, s.at(nm) * d65().at(nm))));
        let xyz = integrate(&product);
        let y = white_d65()[1];
        mul(&Primaries::Rec709.from_xyz(), xyz.map(|v| v / y))
    };
    let error = |c| {
        let v = lit(c);
        std::array::from_fn::<f64, 3, _>(|i| v[i] - goal[i])
    };
    let norm = |e: [f64; 3]| e.iter().map(|v| v * v).sum::<f64>();
    let mut c = [0.0; 3];
    for _ in 0..60 {
        let e = error(c);
        if norm(e) < 1e-14 {
            break;
        }
        const H: f64 = 1e-4;
        let cols: [[f64; 3]; 3] = std::array::from_fn(|j| {
            let mut d = c;
            d[j] += H;
            let f = error(d);
            std::array::from_fn(|i| (f[i] - e[i]) / H)
        });
        let jac: Mat3 = std::array::from_fn(|i| std::array::from_fn(|j| cols[j][i]));
        let step = mul(&inverse(&jac), e);
        // Halve the step until it helps.
        let next = (0..20)
            .map(|k| 0.5f64.powi(k))
            .map(|s| std::array::from_fn(|i| c[i] - s * step[i]))
            .find(|&n| norm(error(n)) < norm(e));
        match next {
            Some(n) => c = n,
            None => break,
        }
    }
    Sigmoid(c)
}

/// `reflectance` for the colours of a picture, one lookup at a time. Between
/// the spectra of 17 steps of each primary it goes in straight lines, so it
/// stays within (0, 1), greys stay grey, and under D65 it shows the asked colour
/// as exactly as the steps do. Under other light it is off from `reflectance`
/// by 0.15 ΔE on average.
pub struct Uplift(Vec<Sigmoid>);

const STEPS: usize = 17;
/// Closer together in the dark, as colours to the eye are.
fn step(i: usize) -> f64 {
    (i as f64 / (STEPS - 1) as f64).powi(2)
}

impl Uplift {
    /// Worked out the first time a picture needs it: about half a second of one core.
    pub fn get() -> &'static Uplift {
        static U: OnceLock<Uplift> = OnceLock::new();
        U.get_or_init(|| {
            Uplift(crate::image::parallel(STEPS.pow(3), |i| {
                reflectance([step(i % STEPS), step(i / STEPS % STEPS), step(i / STEPS / STEPS)])
            }))
        })
    }
    /// The spectra around linear Rec.709 `rgb`, with weights that add up to 1.
    pub fn mix(&self, rgb: Rgb) -> [(f64, Sigmoid); 4] {
        let rgb = rgb.map(|c| c.clamp(0.0, 1.0));
        let low = rgb.map(|c| {
            let i = ((c.sqrt() * (STEPS - 1) as f64) as usize).min(STEPS - 2);
            if step(i) > c {
                i - 1
            } else if step(i + 1) < c {
                i + 1
            } else {
                i
            }
        });
        let part: Rgb = std::array::from_fn(|k| {
            ((rgb[k] - step(low[k])) / (step(low[k] + 1) - step(low[k]))).min(1.0)
        });
        // Along the edges of the tetrahedron that holds it, largest part first.
        let mut order = [0, 1, 2];
        order.sort_by(|&a, &b| part[b].total_cmp(&part[a]));
        let mut at = low[0] + STEPS * (low[1] + STEPS * low[2]);
        let mut left = 1.0;
        std::array::from_fn(|k| {
            let node = self.0[at];
            let next = if k < 3 {
                at += STEPS.pow(order[k] as u32);
                part[order[k]]
            } else {
                0.0
            };
            let weight = left - next;
            left = next;
            (weight, node)
        })
    }
    pub fn eval(&self, rgb: Rgb, l: &Wavelengths) -> Spectrum {
        self.mix(rgb)
            .into_iter()
            .filter(|m| m.0 > 0.0)
            .fold(Spectrum::ZERO, |s, (w, c)| s + c.eval(l) * w)
    }
}

/// What an sRGB code from 0 to 1 stands for, linear.
pub fn from_srgb(v: f64) -> f64 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn white_d65() -> Xyz {
    static W: OnceLock<Xyz> = OnceLock::new();
    *W.get_or_init(|| integrate(d65()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use spectra::Wavelengths;
    #[test]
    fn whites_and_matrices_match_the_standards() {
        let w = white_d65();
        let s = w[0] + w[1] + w[2];
        assert!((w[0] / s - 0.3127).abs() < 2e-4 && (w[1] / s - 0.3290).abs() < 2e-4, "{w:?}");
        // IEC 61966-2-1 matrix.
        let m = Primaries::Rec709.to_xyz();
        for (a, b) in m
            .iter()
            .flatten()
            .zip([0.4124, 0.3576, 0.1805, 0.2126, 0.7152, 0.0722, 0.0193, 0.1192, 0.9505])
        {
            assert!((a - b).abs() < 1e-4, "{m:?}")
        }
        let e = integrate(&1.0);
        assert!((e[0] / e[1] - 1.0).abs() < 1e-3 && (e[2] / e[1] - 1.0).abs() < 1e-3);
        // Illuminant A is 2856 K at (0.4476, 0.4074).
        let a = integrate(&Blackbody { kelvin: 2856.0 });
        let s = a.iter().sum::<f64>();
        assert!((a[0] / s - 0.4476).abs() < 3e-4 && (a[1] / s - 0.4074).abs() < 3e-4);
    }
    #[test]
    fn path_estimate_converges_to_the_integral() {
        let want = integrate(&Blackbody { kelvin: 5000.0 });
        let n = 4096;
        let got = (0..n).fold([0.0; 3], |s, i| {
            let l = Wavelengths::sample((i as f64 + 0.5) / n as f64);
            let v = l.to_xyz(Blackbody { kelvin: 5000.0 }.eval(&l)).map(|v| v * luminance_unit());
            std::array::from_fn(|k| s[k] + v[k] / n as f64)
        });
        for k in 0..3 {
            assert!((got[k] / want[k] - 1.0).abs() < 2e-3, "{got:?} {want:?}")
        }
    }
    #[test]
    fn looked_up_colours_are_the_asked_ones() {
        let u = Uplift::get();
        let shown = |f: &dyn Fn(f64) -> f64| {
            let lit = Table::new((360..=830).map(|n| (n as f64, f(n as f64) * d65().at(n as f64))));
            mul(&Primaries::Rec709.from_xyz(), integrate(&lit).map(|v| v / white_d65()[1]))
        };
        let mut r = spectra::Rng::new(1, 0, 0, 0);
        for k in 0..300 {
            let rgb: Rgb = match k {
                0 => [0.0; 3],
                1 => [1.0; 3],
                2 => [1.0, 0.0, 0.0],
                3..=20 => [step(k - 3).min(1.0); 3],
                _ => std::array::from_fn(|_| r.f64()),
            };
            let mix = u.mix(rgb);
            assert!(
                (mix.iter().map(|m| m.0).sum::<f64>() - 1.0).abs() < 1e-12
                    && mix.iter().all(|m| m.0 >= 0.0),
                "{rgb:?} {mix:?}"
            );
            let at = |nm: f64| mix.iter().map(|(w, s)| w * s.at(nm)).sum::<f64>();
            assert!((360..=830).all(|n| (0.0..=1.0).contains(&at(n as f64))));
            let v = shown(&at);
            for i in 0..3 {
                assert!((v[i] - rgb[i]).abs() < 4e-3, "{rgb:?} -> {v:?}")
            }
            if rgb[0] == rgb[1] && rgb[1] == rgb[2] {
                assert!((at(420.0) - at(680.0)).abs() < 2e-3, "{rgb:?} is not grey")
            }
        }
        // The curve that sRGB codes follow, IEC 61966-2-1.
        assert!(
            (from_srgb(0.5) - 0.214_041).abs() < 1e-6
                && from_srgb(1.0) == 1.0
                && (from_srgb(0.04) - 0.003_096).abs() < 1e-6
        );
    }
    #[test]
    fn reflectances_show_the_asked_colour() {
        for rgb in [
            [0.5; 3],
            [0.8, 0.1, 0.05],
            [0.05, 0.6, 0.1],
            [0.02, 0.05, 0.7],
            [0.9, 0.85, 0.1],
            [0.01, 0.01, 0.01],
            [0.95, 0.95, 0.95],
        ] {
            let s = reflectance(rgb);
            let lit =
                Table::new((360..=830).map(|n| (n as f64, s.at(n as f64) * d65().at(n as f64))));
            let v = mul(&Primaries::Rec709.from_xyz(), integrate(&lit).map(|v| v / white_d65()[1]));
            for i in 0..3 {
                assert!((v[i] - rgb[i]).abs() < 2e-3, "{rgb:?} -> {v:?}")
            }
        }
    }
}
