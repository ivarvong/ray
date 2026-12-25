//! One clear boundary at one wavelength, in a local frame where z points to
//! the side `o` is on. Shared by glass and by coats.
//!
//! Radiance convention: transmission carries (n_near/n_far)², so a camera path
//! through closed glass gains nothing overall.
use crate::ggx::{interface_loss, Ggx, Loss};
use crate::math::{cosine_hemisphere, reflect, refract};
use crate::optics::{cosine_mean, fresnel};
use spectra::{vec3, Rng, Vec3};
use std::f64::consts::PI;

/// Losses seen from both sides, for one relative index (inside / outside).
#[derive(Clone, Debug)]
pub struct Losses {
    pub outside: Loss,
    pub inside: Loss,
    /** 1 − F averaged over the hemisphere, from outside */
    pub pass: f64,
}

impl Losses {
    pub fn new(g: Ggx, eta: f64) -> Self {
        Self {
            outside: interface_loss(g, eta),
            inside: interface_loss(g, 1.0 / eta),
            pass: 1.0 - cosine_mean(|mu| fresnel(mu, eta).reflectance),
        }
    }
}

/// A rough boundary as `o` meets it. Two `Losses` blend when an index falls
/// between tabulated wavelengths.
#[derive(Clone, Copy)]
pub struct Boundary<'a> {
    pub ggx: Ggx,
    /// n_far / n_near.
    pub eta: f64,
    pub outside: bool,
    pub losses: [&'a Losses; 2],
    pub blend: f64,
}

/// What each kind of event contributes for a pair of directions.
#[derive(Clone, Copy, Debug, Default)]
pub struct Lobes {
    pub value: f64,
    pub pdf: f64,
}

#[derive(Clone, Copy, Debug)]
pub enum Event {
    Reflected(Vec3),
    Refracted(Vec3),
    Diffused(Vec3),
}

impl Boundary<'_> {
    fn mix(&self, f: impl Fn(&Losses) -> f64) -> f64 {
        crate::math::lerp(f(self.losses[0]), f(self.losses[1]), self.blend)
    }
    fn near(&self, mu: f64) -> f64 {
        self.mix(|l| if self.outside { l.outside.at(mu) } else { l.inside.at(mu) })
    }
    fn far(&self, mu: f64) -> f64 {
        self.mix(|l| if self.outside { l.inside.at(mu) } else { l.outside.at(mu) })
    }
    fn means(&self) -> (f64, f64) {
        let (o, i) = (self.mix(|l| l.outside.mean), self.mix(|l| l.inside.mean));
        if self.outside {
            (o, i)
        } else {
            (i, o)
        }
    }
    /// Chance that restored energy crosses. From either side this satisfies
    /// n_a²·L_a·k_ab = n_b²·L_b·k_ba, which is what reciprocity asks for.
    fn crossing(&self) -> f64 {
        let (near, far) = self.means();
        let pass = self.mix(|l| l.pass);
        // (1−F̄_in)·n_in² = (1−F̄_out)·n_out²
        let pass = if self.outside { pass } else { pass * self.eta * self.eta };
        if near <= 0.0 {
            0.0
        } else {
            pass * near.min(far) / near
        }
    }
    /// Chance of choosing the energy-restoring lobe.
    pub fn restore(&self, o: Vec3) -> f64 {
        self.near(o.z)
    }

    /// f·|cosθ| and density. `singles` = false leaves out single-scatter
    /// refraction, for callers that treat it as a wavelength-split ray.
    pub fn eval(&self, o: Vec3, i: Vec3, singles: bool) -> Lobes {
        let g = self.ggx;
        let q = self.near(o.z);
        let (l_near, l_far) = self.means();
        let k = self.crossing();
        if i.z > 0.0 {
            let m = (o + i).normalized();
            let f = fresnel(o.dot(m), self.eta).reflectance;
            let multi = if l_near > 1e-12 {
                (1.0 - k) * q * self.near(i.z) / (PI * l_near) * i.z
            } else {
                0.0
            };
            Lobes {
                value: f * g.d(m) * g.g2(o, i) / (4.0 * o.z) + multi,
                pdf: (1.0 - q) * f * g.visible(o, m) / (4.0 * o.dot(m)) + q * (1.0 - k) * i.z / PI,
            }
        } else if i.z < 0.0 {
            let eta2 = self.eta * self.eta;
            let multi = if l_far > 1e-12 {
                k * q * self.far(-i.z) / (PI * l_far * eta2) * -i.z
            } else {
                0.0
            };
            let rest = Lobes { value: multi, pdf: q * k * -i.z / PI };
            if !singles {
                return rest;
            }
            let h = (o + i * self.eta).normalized();
            let m = if h.z < 0.0 { -h } else { h };
            let (om, im) = (o.dot(m), i.dot(m));
            if om <= 0.0 || im >= 0.0 {
                return rest;
            }
            let f = fresnel(om, self.eta).reflectance;
            let denom = (om + self.eta * im).powi(2);
            Lobes {
                value: rest.value + om * -im * (1.0 - f) * g.d(m) * g.g2(o, i) / (o.z * denom),
                pdf: rest.pdf + (1.0 - q) * (1.0 - f) * g.visible(o, m) * eta2 * -im / denom,
            }
        } else {
            Lobes::default()
        }
    }

    pub fn sample_restored(&self, rng: &mut Rng) -> Vec3 {
        let d = cosine_hemisphere(rng.pair());
        if rng.f64() < self.crossing() {
            vec3(d.x, d.y, -d.z)
        } else {
            d
        }
    }

    /// Draw a direction with the density `eval` reports. `None` when the
    /// microfacet sends it through the surface; that energy is what `Losses` holds.
    pub fn sample(&self, o: Vec3, rng: &mut Rng) -> Option<Event> {
        if rng.f64() < self.restore(o) {
            return Some(Event::Diffused(self.sample_restored(rng)));
        }
        let m = self.ggx.sample(o, rng.pair());
        if rng.f64() < fresnel(o.dot(m), self.eta).reflectance {
            Some(reflect(o, m)).filter(|i| i.z > 0.0).map(Event::Reflected)
        } else {
            refract(o, m, self.eta).filter(|i| i.z < 0.0).map(Event::Refracted)
        }
    }
}
