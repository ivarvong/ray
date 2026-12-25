//! A clear coat over a base: lacquer on metal, varnish, plastic.
//!
//! Light bounces between coat and base until it leaves, simulated as a short
//! random walk (after Guo, Hašan & Zhao 2018). That is exact in the limit, so
//! energy and reciprocity follow from the parts. `eval` is therefore an
//! unbiased estimate, seeded by its own arguments: same call, same answer.
//! The reported density is a smooth stand-in, used alike by `sample` and
//! `eval`, which is all multiple importance sampling needs.
use crate::ggx::Ggx;
use crate::interface::{Boundary, Event, Losses};
use crate::material::{eval_above, sample_above, Conductor, Diffuse, FOCUSES, POLISHED};
use crate::math::refract;
use crate::optics::{fresnel, ComplexIndex, Metal};
use spectra::{vec3, Hit, Material, Rng, Scatter, SpectralFn, Spectrum, Vec3, Wavelengths};
use std::f64::consts::PI;
use std::sync::Arc;

pub enum Base {
    Metal(Conductor),
    Matte(Diffuse),
}

enum Face {
    Smooth,
    Rough { ggx: Ggx, losses: Losses },
}

pub struct Coated {
    index: f64,
    face: Face,
    base: Base,
    /** optical depth straight down */
    depth: Option<Arc<dyn SpectralFn>>,
}

/// Longest walk. Survival after this many round trips is far below noise.
const TRIPS: usize = 64;

impl Coated {
    fn new(index: f64, alpha: f64, base: Base) -> Self {
        let face = if alpha < POLISHED {
            Face::Smooth
        } else {
            let ggx = Ggx { alpha };
            Face::Rough { ggx, losses: Losses::new(ggx, index) }
        };
        Self { index, face, base, depth: None }
    }
    /// Lacquered metal. The metal's constants are taken relative to the coat.
    pub fn metal(index: f64, coat_alpha: f64, metal: Metal, metal_alpha: f64) -> Self {
        Self::over(index, coat_alpha, metal.constants(), metal_alpha)
    }
    /// Any metal by its constants in air.
    pub fn over(index: f64, coat_alpha: f64, metal: ComplexIndex, metal_alpha: f64) -> Self {
        Self::new(
            index,
            coat_alpha,
            Base::Metal(Conductor::from_index(metal.under(index), metal_alpha)),
        )
    }
    /// Plastic, glazed ceramic, varnish.
    pub fn matte(index: f64, coat_alpha: f64, reflectance: impl SpectralFn + 'static) -> Self {
        Self::new(index, coat_alpha, Base::Matte(Diffuse::new(reflectance)))
    }
    /// Colour the coat itself: `depth` is −ln of what survives one straight pass.
    pub fn tinted(self, depth: impl SpectralFn + 'static) -> Self {
        Self { depth: Some(Arc::new(depth)), ..self }
    }
    pub(crate) fn skin(&self) -> Skin<'_> {
        let face = match &self.face {
            Face::Smooth => Outer::Smooth,
            Face::Rough { ggx, losses } => Outer::Rough { ggx: *ggx, losses: ([losses; 2], 0.0) },
        };
        Skin { index: self.index, face, base: &self.base, depth: self.depth.as_ref() }
    }
}

/// The face of a coat at one place: its losses may lie between two that were
/// worked out.
#[derive(Clone, Copy)]
pub(crate) enum Outer<'a> {
    Smooth,
    Rough { ggx: Ggx, losses: ([&'a Losses; 2], f64) },
}

/// A coated surface at one place.
#[derive(Clone, Copy)]
pub(crate) struct Skin<'a> {
    pub index: f64,
    pub face: Outer<'a>,
    pub base: &'a Base,
    pub depth: Option<&'a Arc<dyn SpectralFn>>,
}

impl<'a> Skin<'a> {
    fn base_is_polished(&self) -> bool {
        matches!(self.base, Base::Metal(m) if m.is_delta())
    }

    /// What survives one slanted pass through the coat.
    fn pass(&self, depth: Spectrum, cos: f64) -> Spectrum {
        if self.depth.is_none() {
            Spectrum::ONE
        } else {
            depth.map(|d| (-d / cos.max(1e-6)).exp())
        }
    }

    fn boundary(
        &self,
        ggx: Ggx,
        (losses, blend): ([&'a Losses; 2], f64),
        outside: bool,
    ) -> Boundary<'a> {
        Boundary {
            ggx,
            eta: if outside { self.index } else { 1.0 / self.index },
            outside,
            losses,
            blend,
        }
    }

    /// Meet the coat's face from the side where `o.z` > 0. Returns where the
    /// light goes in that frame, and f·cos/pdf.
    fn cross(&self, o: Vec3, outside: bool, rng: &mut Rng) -> Option<(Vec3, f64)> {
        match self.face {
            Outer::Smooth => {
                let eta = if outside { self.index } else { 1.0 / self.index };
                if rng.f64() < fresnel(o.z, eta).reflectance {
                    return Some((vec3(-o.x, -o.y, o.z), 1.0));
                }
                refract(o, vec3(0.0, 0.0, 1.0), eta).map(|i| (i, 1.0 / (eta * eta)))
            }
            Outer::Rough { ggx, losses } => {
                let b = self.boundary(ggx, losses, outside);
                let i = match b.sample(o, rng)? {
                    Event::Reflected(i) | Event::Refracted(i) | Event::Diffused(i) => i,
                };
                let e = b.eval(o, i, true);
                (e.pdf > 0.0).then(|| (i, e.value / e.pdf))
            }
        }
    }

    fn base_eval(&self, o: Vec3, i: Vec3, l: &Wavelengths, color: Spectrum) -> (Spectrum, f64) {
        match self.base {
            Base::Metal(m) => m.eval_local(o, i, l),
            Base::Matte(_) => Diffuse::eval_color(color, i),
        }
    }
    /// The colour of a matte base; a metal one has its own.
    fn color(&self, l: &Wavelengths, color: Option<Spectrum>) -> Spectrum {
        color.unwrap_or_else(|| match self.base {
            Base::Matte(d) => d.reflectance.eval(l),
            Base::Metal(_) => Spectrum::ONE,
        })
    }
    fn base_sample(
        &self,
        o: Vec3,
        l: &Wavelengths,
        color: Spectrum,
        rng: &mut Rng,
    ) -> Option<(Vec3, Spectrum)> {
        let (i, w, _) = match self.base {
            Base::Metal(m) => m.sample_local(o, l, rng)?,
            Base::Matte(_) => Diffuse::sample_color(color, rng),
        };
        (i.z > 0.0).then_some((i, w))
    }

    /// The stand-in density. It leaves out lobes that `sample` reports as delta.
    fn density(&self, o: Vec3, i: Vec3) -> f64 {
        let up = vec3(0.0, 0.0, 1.0);
        let c = fresnel(o.z, self.index).reflectance;
        let coat = match self.face {
            Outer::Smooth => 0.0,
            Outer::Rough { ggx, losses } => self.boundary(ggx, losses, true).eval(o, i, true).pdf,
        };
        let base = match (self.base, refract(o, up, self.index), refract(i, up, self.index)) {
            _ if self.base_is_polished() => 0.0,
            (Base::Metal(m), Some(a), Some(b)) => {
                let (a, b) = (-a, -b);
                0.8 * m.density(a, b) * i.z / (self.index * self.index * b.z) + 0.2 * i.z / PI
            }
            _ => i.z / PI,
        };
        coat + (1.0 - c) * base
    }

    /// `color` takes the place of a matte base's own.
    pub(crate) fn sample_local(
        &self,
        o: Vec3,
        l: &Wavelengths,
        color: Option<Spectrum>,
        rng: &mut Rng,
    ) -> Option<(Vec3, Spectrum, Option<f64>)> {
        let depth = self.depth.as_ref().map_or(Spectrum::ZERO, |d| d.eval(l));
        let (i, w) = self.cross(o, true, rng)?;
        if i.z > 0.0 {
            let pdf = matches!(self.face, Outer::Rough { .. }).then(|| self.density(o, i));
            return Some((i, Spectrum::ONE * w, pdf));
        }
        let mut w = Spectrum::ONE * w;
        let color = self.color(l, color);
        let mut down = -i; // towards the light's last position, seen from the base
        for _ in 0..TRIPS {
            let (up, b) = self.base_sample(down, l, color, rng)?;
            w = w * b * self.pass(depth, down.z) * self.pass(depth, up.z);
            // The coat from below: flip z so its frame faces us.
            let (j, c) = self.cross(vec3(-up.x, -up.y, up.z), false, rng)?;
            w = w * c;
            if j.z < 0.0 {
                let out = vec3(j.x, j.y, -j.z);
                let pdf = (!self.base_is_polished()).then(|| self.density(o, out));
                return Some((out, w, pdf));
            }
            down = vec3(-j.x, -j.y, j.z);
            let keep = (w.max() * self.index * self.index).min(1.0);
            if rng.f64() >= keep {
                return None;
            }
            w = w * (1.0 / keep);
        }
        None
    }

    pub(crate) fn eval_local(
        &self,
        o: Vec3,
        i: Vec3,
        l: &Wavelengths,
        color: Option<Spectrum>,
    ) -> (Spectrum, f64) {
        let coat = match self.face {
            Outer::Smooth => 0.0,
            Outer::Rough { ggx, losses } => self.boundary(ggx, losses, true).eval(o, i, true).value,
        };
        let under = if self.base_is_polished() {
            Spectrum::ZERO
        } else {
            self.under(o, i, l, self.color(l, color), &mut seeded(o, i, l))
                .unwrap_or(Spectrum::ZERO)
        };
        (Spectrum::ONE * coat + under, self.density(o, i))
    }

    /// Light that reached the base, joined to `i` at every visit.
    fn under(
        &self,
        o: Vec3,
        i: Vec3,
        l: &Wavelengths,
        color: Spectrum,
        rng: &mut Rng,
    ) -> Option<Spectrum> {
        let depth = self.depth.as_ref().map_or(Spectrum::ZERO, |d| d.eval(l));
        let (a, wa) = self.enter(o, rng)?;
        // From the light's side; reversing it costs n² by reciprocity.
        let (b, wb) = self.enter(i, rng)?;
        let leave = self.pass(depth, b.z) * (wb * self.index * self.index * i.z / b.z);
        let (mut sum, mut w, mut down) = (Spectrum::ZERO, Spectrum::ONE * wa, a);
        for _ in 0..TRIPS {
            w = w * self.pass(depth, down.z);
            sum = sum + w * self.base_eval(down, b, l, color).0 * leave;
            let Some((up, k)) = self.base_sample(down, l, color, rng) else { break };
            w = w * k * self.pass(depth, up.z);
            let o = vec3(-up.x, -up.y, up.z);
            down = match self.face {
                Outer::Smooth => {
                    w = w * fresnel(o.z, 1.0 / self.index).reflectance;
                    up_to_down(vec3(-o.x, -o.y, o.z))
                }
                Outer::Rough { .. } => match self.cross(o, false, rng) {
                    Some((j, c)) if j.z > 0.0 => {
                        w = w * c;
                        up_to_down(j)
                    }
                    _ => break,
                },
            };
            let keep = (4.0 * w.max() * self.index * self.index).min(1.0);
            if rng.f64() >= keep {
                break;
            }
            w = w * (1.0 / keep);
        }
        Some(sum)
    }

    /// Step through the face, always when smooth. Returns the direction back
    /// out, as the base sees it, and f·cos/pdf.
    fn enter(&self, o: Vec3, rng: &mut Rng) -> Option<(Vec3, f64)> {
        let (i, w) = match self.face {
            Outer::Smooth => {
                let t = 1.0 - fresnel(o.z, self.index).reflectance;
                (refract(o, vec3(0.0, 0.0, 1.0), self.index)?, t / (self.index * self.index))
            }
            Outer::Rough { .. } => self.cross(o, true, rng)?,
        };
        (i.z < 0.0).then_some((-i, w))
    }
}

/// A direction leaving the coat's underside, turned round for the base.
fn up_to_down(j: Vec3) -> Vec3 {
    vec3(-j.x, -j.y, j.z)
}

fn seeded(o: Vec3, i: Vec3, l: &Wavelengths) -> Rng {
    let key = [o.x, o.y, o.z, i.x, i.y, i.z, l.0[0]].iter().fold(0x6c6f_6f6bu64, |h, v| {
        (h.rotate_left(23) ^ v.to_bits()).wrapping_mul(0x9E37_79B9_7F4A_7C15)
    });
    Rng::new(key, 0, 0, 0)
}

impl Material for Coated {
    fn sample(&self, hit: &Hit, wo: Vec3, l: &Wavelengths, rng: &mut Rng) -> Option<Scatter> {
        sample_above(hit, wo, |o| self.skin().sample_local(o, l, None, rng))
    }
    fn eval(&self, hit: &Hit, wo: Vec3, wi: Vec3, l: &Wavelengths) -> (Spectrum, f64) {
        eval_above(hit, wo, wi, |o, i| self.skin().eval_local(o, i, l, None))
    }
    fn focuses(&self) -> bool {
        // Over a matte base most light leaves in every direction.
        let sharp = |face: &Face| match face {
            Face::Smooth => true,
            Face::Rough { ggx, .. } => ggx.alpha <= FOCUSES,
        };
        matches!(&self.base, Base::Metal(m) if m.focuses()) && sharp(&self.face)
    }
    fn is_delta(&self) -> bool {
        matches!(self.face, Face::Smooth) && self.skin().base_is_polished()
    }
}
