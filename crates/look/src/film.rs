//! What a sensor makes of light: a camera's own colour response, and the
//! grain that counting photons leaves behind.
use crate::color::{d65, integrate, inverse, luminance_unit, mul, reflectance, Mat3, Rgb};
use crate::optics::{rows, Table};
use crate::sensor::Exposure;
use spectra::{cie, Frame, Rng, Sensor, SpectralFn};
use std::sync::OnceLock;

/// Three measured response curves and the matrix that turns their raw values
/// into XYZ for daylight.
#[derive(Clone, Debug)]
pub struct Response {
    curves: [Table; 3],
    to_xyz: Mat3,
}

impl Response {
    /// Canon EOS 5D Mark IV, measured by Wētā FX, from the ASWF rawtoaces-data
    /// set (Apache-2.0).
    pub fn canon_5d_mark_iv() -> &'static Response {
        static R: OnceLock<Response> = OnceLock::new();
        R.get_or_init(|| {
            let r = rows::<4>(include_str!("../data/canon_5d_mark_iv.csv"));
            Response::new(std::array::from_fn(|k| Table::new(r.iter().map(|r| (r[0], r[k + 1])))))
        })
    }

    /// Curves are scaled so an evenly bright spectrum reads 1 in each channel.
    /// The matrix is least squares over 216 reflectances under D65, weighted
    /// so that white itself comes out right.
    pub fn new(curves: [Table; 3]) -> Self {
        let range = || (360..=830).map(f64::from);
        let curves = curves.map(|c| {
            // Zero outside what was measured, not the last value.
            let sum: f64 = range().map(|nm| c.at(nm)).sum();
            Table::new(range().map(|nm| (nm, c.at(nm) / sum)))
        });
        let light = |s: &dyn SpectralFn| {
            Table::new(
                (72..=166)
                    .map(|i| f64::from(i) * 5.0)
                    .map(|nm| (nm, s.at(nm) * d65().at(nm) / 100.0)),
            )
        };
        let raw = |t: &Table| -> Rgb {
            std::array::from_fn(|k| range().map(|nm| t.at(nm) * curves[k].at(nm)).sum())
        };
        let mut patches: Vec<(Table, f64)> = (0..216)
            .map(|i| [i % 6, i / 6 % 6, i / 36].map(|v| 0.05 + 0.17 * f64::from(v)))
            .map(|rgb| (light(&reflectance(rgb)), 1.0))
            .collect();
        patches.push((light(&1.0), 1e4));
        // Normal equations: M·(Σ r rᵀ) = Σ x rᵀ.
        let (mut rr, mut xr) = ([[0.0; 3]; 3], [[0.0; 3]; 3]);
        for (t, w) in &patches {
            let (r, x) = (raw(t), integrate(t).map(|v| v / luminance_unit()));
            for i in 0..3 {
                for j in 0..3 {
                    rr[i][j] += w * r[i] * r[j];
                    xr[i][j] += w * x[i] * r[j]
                }
            }
        }
        Self { curves, to_xyz: crate::color::matmul(&xr, &inverse(&rr)) }
    }

    /// Raw channels, as `trace` records them, to the XYZ of `Frame`.
    pub fn to_xyz(&self) -> &Mat3 {
        &self.to_xyz
    }
    /// A frame rendered through this sensor, as ordinary XYZ. The variance of
    /// green stands in for that of Y.
    pub fn develop(&self, raw: &Frame) -> Frame {
        let k = self.to_xyz[1].iter().sum::<f64>().powi(2) as f32;
        Frame {
            variance_y: raw.variance_y.iter().map(|v| v * k).collect(),
            ..recolour(raw, &self.to_xyz)
        }
    }
}

impl Sensor for Response {
    fn response(&self, nm: f64) -> [f64; 3] {
        std::array::from_fn(|k| self.curves[k].at(nm))
    }
}

fn recolour(f: &Frame, m: &Mat3) -> Frame {
    Frame {
        xyz: f.xyz.iter().map(|p| mul(m, p.map(f64::from)).map(|v| v as f32)).collect(),
        ..f.clone()
    }
}

/// Grain from first principles: electrons per photosite, their Poisson noise,
/// and the reading circuit's own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grain {
    /// Sensor area behind the whole picture, m².
    pub area: f64,
    /// Electrons per photon at the peak, colour filter included.
    pub efficiency: f64,
    /// Electrons RMS.
    pub read_noise: f64,
}

impl Grain {
    /// Typical of a modern full-frame CMOS.
    pub const FULL_FRAME: Grain = Grain { area: 0.036 * 0.024, efficiency: 0.5, read_noise: 3.0 };

    /// Electrons in one picture element for luminance `l` cd/m². Focal-plane
    /// exposure is q·L·t/N² (ISO 12232, q = 0.65); one lux-second of 555 nm
    /// light is 4.09e15 photons per m².
    pub fn electrons(&self, l: f64, e: &Exposure, pixels: usize) -> f64 {
        const PHOTONS: f64 = 555e-9 / (6.626_070_15e-34 * 299_792_458.0) / 683.002;
        0.65 * l * e.shutter / e.f_stop.powi(2) * PHOTONS * self.area / pixels as f64
            * self.efficiency
    }

    /// Add grain to an XYZ frame, in the camera's own raw channels. A Bayer
    /// mosaic gives red, green and blue ¼, ½ and ¼ of the photosites.
    pub fn expose(
        &self,
        f: &Frame,
        camera: &Response,
        e: &Exposure,
        seed: u64,
        frame: u32,
    ) -> Frame {
        const SHARE: Rgb = [0.25, 0.5, 0.25];
        let raw = recolour(f, &inverse(&camera.to_xyz));
        // Raw 1 is radiance 1 at every wavelength.
        let per_unit = self.electrons(luminance_unit(), e, f.width * f.height);
        let noisy = raw
            .xyz
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let mut rng = Rng::new(seed ^ 0x6772_6169_6e, frame, i as u64, 0);
                std::array::from_fn(|k| {
                    let gain = per_unit * SHARE[k];
                    let mean = f64::from(p[k]).max(0.0) * gain;
                    let n = poisson(mean, &mut rng) + normal(&mut rng) * self.read_noise;
                    (n / gain) as f32
                })
            })
            .collect();
        recolour(&Frame { xyz: noisy, ..raw }, &camera.to_xyz)
    }
}

fn normal(rng: &mut Rng) -> f64 {
    let [u, v] = rng.pair();
    (-2.0 * (1.0 - u).ln()).sqrt() * (2.0 * std::f64::consts::PI * v).cos()
}

/// Exact below 30, normal above, where the two are within grain of each other.
fn poisson(mean: f64, rng: &mut Rng) -> f64 {
    if mean > 30.0 {
        return (mean + mean.sqrt() * normal(rng)).round().max(0.0);
    }
    let floor = (-mean).exp();
    let (mut k, mut p) = (0.0, rng.f64());
    while p > floor {
        k += 1.0;
        p *= rng.f64()
    }
    k
}

/// XYZ of the CIE table the integrator uses, for checking the two agree.
pub fn observer_difference() -> f64 {
    (360..=830)
        .map(f64::from)
        .map(|nm| (cie::xyz(nm)[1] - crate::color::cmf(nm)[1]).abs())
        .fold(0.0, f64::max)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn camera_matrix_reproduces_daylight_colours() {
        let c = Response::canon_5d_mark_iv();
        let raw = |t: &Table| -> Rgb {
            std::array::from_fn(|k| {
                (360..=830).map(f64::from).map(|nm| t.at(nm) * c.response(nm)[k]).sum()
            })
        };
        let mut worst = 0.0f64;
        for rgb in [
            [1.0; 3],
            [0.6, 0.3, 0.2],
            [0.2, 0.3, 0.5],
            [0.3, 0.4, 0.15],
            [0.7, 0.5, 0.1],
            [0.4, 0.08, 0.06],
        ] {
            let s = reflectance(rgb);
            let t = Table::new(
                (360..=830)
                    .map(f64::from)
                    .map(|nm| (nm, if rgb == [1.0; 3] { 1.0 } else { s.at(nm) } * d65().at(nm))),
            );
            let (got, want) =
                (mul(c.to_xyz(), raw(&t)), integrate(&t).map(|v| v / luminance_unit()));
            let e = got.iter().zip(want).map(|(a, b)| (a - b).abs() / want[1]).fold(0.0, f64::max);
            if rgb == [1.0; 3] {
                assert!(e < 1e-3, "white {e}")
            }
            worst = worst.max(e);
        }
        // A camera is not an eye; a few percent off is what real ones do.
        assert!((0.001..0.12).contains(&worst), "{worst}");
    }
    #[test]
    fn grain_has_photon_statistics() {
        let (w, h) = (200, 100);
        let y = 100.0 / luminance_unit();
        let grey = mul(&[[0.95047, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.08883]], [y; 3])
            .map(|v| v as f32);
        let f = Frame {
            width: w,
            height: h,
            xyz: vec![grey; w * h],
            variance_y: vec![0.0; w * h],
            samples: 1,
        };
        let g = Grain { area: 0.036 * 0.024 * 1e-5, ..Grain::FULL_FRAME };
        let e = Exposure::new(800.0, 0.02, 2.8);
        let out = g.expose(&f, Response::canon_5d_mark_iv(), &e, 1, 0);
        let mean = out.xyz.iter().map(|p| f64::from(p[1])).sum::<f64>() / (w * h) as f64;
        assert!((mean / y - 1.0).abs() < 0.02, "{}", mean / y);
        // Four times the light, half the relative noise.
        let noise = |e: &Exposure| {
            let raw = recolour(
                &g.expose(&f, Response::canon_5d_mark_iv(), e, 1, 0),
                &inverse(Response::canon_5d_mark_iv().to_xyz()),
            );
            let m = raw.xyz.iter().map(|p| f64::from(p[1])).sum::<f64>() / (w * h) as f64;
            (raw.xyz.iter().map(|p| (f64::from(p[1]) - m).powi(2)).sum::<f64>() / (w * h) as f64)
                .sqrt()
                / m
        };
        let (a, b) =
            (noise(&Exposure::new(100.0, 0.5, 2.8)), noise(&Exposure::new(100.0, 2.0, 2.8)));
        assert!((a / b - 2.0).abs() < 0.1, "{a} {b}");
        assert!(observer_difference() < 0.01);
    }
}
