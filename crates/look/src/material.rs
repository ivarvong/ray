//! Glass, metal and diffuse surfaces as `spectra::Material`.
//!
//! Each conserves energy exactly (up to its tables) and is reciprocal: rough
//! surfaces get back the light that single scattering drops.
use crate::ggx::{mirror_loss, Ggx, Loss};
use crate::interface::{Boundary, Event, Losses};
use crate::math::{cosine_hemisphere, reflect, refract, Basis};
use crate::optics::{cosine_mean, fresnel, fresnel_metal, ComplexIndex, Index, Metal, Table};
use spectra::{
    Hit, Material, Rng, Scatter, SpectralFn, Spectrum, Vec3, Wavelengths, LAMBDA_MAX, LAMBDA_MIN,
    N_LAMBDA,
};
use std::f64::consts::PI;
use std::sync::Arc;

/// Below this a surface is a perfect mirror to double precision work.
pub(crate) const POLISHED: f64 = 1e-3;

/// Roughest surface that still throws a caustic worth tracing from the lamp.
pub const FOCUSES: f64 = 0.25;

/// Local view of a hit: `basis.n` is on the side of `wo`.
pub(crate) struct View {
    pub basis: Basis,
    pub o: Vec3,
    pub outside: bool,
    ng: Vec3,
}

impl View {
    pub fn new(hit: &Hit, wo: Vec3) -> Option<Self> {
        let g = wo.dot(hit.ng);
        if g == 0.0 {
            return None;
        }
        let outside = g > 0.0;
        // Where the shading normal faces away from the eye, fall back to the true one.
        let n = if (wo.dot(hit.ns) > 0.0) == outside && wo.dot(hit.ns) != 0.0 {
            hit.ns
        } else {
            hit.ng
        };
        let basis = Basis::around(if outside { n } else { -n });
        Some(Self {
            o: basis.to_local(wo),
            basis,
            outside,
            ng: if outside { hit.ng } else { -hit.ng },
        })
    }
    /// World direction, if shading and true geometry agree about its side.
    pub fn world(&self, i: Vec3) -> Option<Vec3> {
        let w = self.basis.to_world(i);
        ((w.dot(self.ng) > 0.0) == (i.z > 0.0)).then_some(w)
    }
    pub fn local(&self, w: Vec3) -> Option<Vec3> {
        let i = self.basis.to_local(w);
        ((w.dot(self.ng) > 0.0) == (i.z > 0.0)).then_some(i)
    }
}

/// Clear glass, polished or rough, dispersive as measured. Shapes that carry
/// it must be closed.
pub struct Dielectric {
    index: Index,
    finish: GlassFinish,
    /** per metre */
    absorption: Option<Arc<dyn SpectralFn>>,
}

enum GlassFinish {
    Polished,
    /// `split`: colours separate by more than the roughness blurs, so each
    /// refracted path carries one wavelength.
    Rough {
        ggx: Ggx,
        losses: Vec<Losses>,
        split: bool,
    },
}

const LOSS_STEPS: usize = 8;

impl Dielectric {
    pub fn polished(index: Index) -> Self {
        Self::rough(index, 0.0)
    }

    /// `alpha` is GGX width; 0.05 is satin, 0.3 is frosted.
    pub fn rough(index: Index, alpha: f64) -> Self {
        let finish = if alpha < POLISHED {
            GlassFinish::Polished
        } else {
            let ggx = Ggx { alpha };
            let steps = if matches!(index, Index::Constant(_)) { 0 } else { LOSS_STEPS };
            let losses = (0..=steps)
                .map(|i| LAMBDA_MIN + (LAMBDA_MAX - LAMBDA_MIN) * i as f64 / LOSS_STEPS as f64)
                .map(|nm| Losses::new(ggx, index.at(nm)))
                .collect();
            let spread = (index.at(400.0) - index.at(700.0)).abs();
            GlassFinish::Rough {
                ggx,
                losses,
                split: alpha * (index.at(550.0) - 1.0).abs() < 2.0 * spread,
            }
        };
        Self { index, finish, absorption: None }
    }

    /// Beer–Lambert absorption inside, per metre.
    pub fn absorbing(self, per_metre: impl SpectralFn + 'static) -> Self {
        Self { absorption: Some(Arc::new(per_metre)), ..self }
    }

    fn eta(&self, l: &Wavelengths, outside: bool) -> [f64; N_LAMBDA] {
        let n = self.index.each(l.0);
        if outside {
            n
        } else {
            n.map(|n| 1.0 / n)
        }
    }

    fn boundaries<'a>(
        &self,
        ggx: Ggx,
        losses: &'a [Losses],
        l: &Wavelengths,
        outside: bool,
    ) -> [Boundary<'a>; N_LAMBDA] {
        let eta = self.eta(l, outside);
        std::array::from_fn(|j| self.boundary(ggx, losses, l.0[j], eta[j], outside))
    }

    fn boundary<'a>(
        &self,
        ggx: Ggx,
        losses: &'a [Losses],
        nm: f64,
        eta: f64,
        outside: bool,
    ) -> Boundary<'a> {
        let x = (nm - LAMBDA_MIN) / (LAMBDA_MAX - LAMBDA_MIN) * (losses.len() - 1) as f64;
        let i = (x as usize).min(losses.len().saturating_sub(2));
        let j = (i + 1).min(losses.len() - 1);
        Boundary { ggx, eta, outside, losses: [&losses[i], &losses[j]], blend: x - i as f64 }
    }
}

fn mean(f: impl Fn(usize) -> f64) -> f64 {
    (0..N_LAMBDA).map(f).sum::<f64>() / N_LAMBDA as f64
}

/// Every lane could have chosen this direction, so all share the mean density.
/// One lane is drawn afresh at each surface, which keeps this unbiased.
fn combine(b: &[Boundary; N_LAMBDA], o: Vec3, i: Vec3, singles: bool) -> (Spectrum, f64) {
    let e = b.map(|b| b.eval(o, i, singles));
    (Spectrum(e.map(|e| e.value)), mean(|j| e[j].pdf))
}

/// What a rough metal is made of, for vector versions of the same formulas.
pub struct RoughMetal<'a> {
    pub ggx: Ggx,
    pub loss: &'a Loss,
    pub multi: &'a Table,
}

impl Conductor {
    pub fn index(&self) -> &ComplexIndex {
        &self.index
    }
    /// `None` when polished.
    pub fn rough(&self) -> Option<RoughMetal<'_>> {
        match &self.finish {
            MetalFinish::Polished => None,
            MetalFinish::Rough { ggx, loss, multi } => Some(RoughMetal { ggx: *ggx, loss, multi }),
        }
    }
}

impl Dielectric {
    pub fn index(&self) -> &Index {
        &self.index
    }
    pub fn absorbs(&self) -> bool {
        self.absorption.is_some()
    }
}

impl Material for Dielectric {
    fn sample(&self, hit: &Hit, wo: Vec3, l: &Wavelengths, rng: &mut Rng) -> Option<Scatter> {
        let v = View::new(hit, wo)?;
        let n = spectra::vec3(0.0, 0.0, 1.0);
        match &self.finish {
            GlassFinish::Polished => {
                let eta = self.eta(l, v.outside);
                let r = eta.map(|e| fresnel(v.o.z, e).reflectance);
                let r_mean = mean(|j| r[j]);
                if rng.f64() < r_mean {
                    let weight = Spectrum(r) * (1.0 / r_mean);
                    Some(Scatter {
                        dir: v.world(reflect(v.o, n))?,
                        weight,
                        pdf: None,
                        dispersive: false,
                    })
                } else {
                    let i = refract(v.o, n, eta[0])?;
                    let w = (1.0 - r[0]) / ((1.0 - r_mean) * eta[0] * eta[0]);
                    let dispersive = !matches!(self.index, Index::Constant(_));
                    Some(Scatter {
                        dir: v.world(i)?,
                        weight: Spectrum::ONE * w,
                        pdf: None,
                        dispersive,
                    })
                }
            }
            GlassFinish::Rough { ggx, losses, split } => {
                let b = self.boundaries(*ggx, losses, l, v.outside);
                let j = ((rng.f64() * N_LAMBDA as f64) as usize).min(N_LAMBDA - 1);
                if !split {
                    let i = match b[j].sample(v.o, rng)? {
                        Event::Reflected(i) | Event::Refracted(i) | Event::Diffused(i) => i,
                    };
                    let (f, pdf) = combine(&b, v.o, i, true);
                    return Some(Scatter {
                        dir: v.world(i)?,
                        weight: f * (1.0 / pdf),
                        pdf: Some(pdf),
                        dispersive: false,
                    });
                }
                if rng.f64() >= b[j].restore(v.o) {
                    let m = ggx.sample(v.o, rng.pair());
                    let r = b.map(|b| fresnel(v.o.dot(m), b.eta).reflectance);
                    if rng.f64() >= r[j] {
                        // Refraction follows the hero wavelength alone.
                        let i = refract(v.o, m, b[0].eta).filter(|i| i.z < 0.0)?;
                        let chance = mean(|j| (1.0 - b[j].restore(v.o)) * (1.0 - r[j]));
                        let w = (1.0 - r[0]) * ggx.g2(v.o, i)
                            / (ggx.g1(v.o) * chance * b[0].eta * b[0].eta);
                        return Some(Scatter {
                            dir: v.world(i)?,
                            weight: Spectrum::ONE * w,
                            pdf: None,
                            dispersive: true,
                        });
                    }
                    let i = Some(reflect(v.o, m)).filter(|i| i.z > 0.0)?;
                    let (f, pdf) = combine(&b, v.o, i, false);
                    return Some(Scatter {
                        dir: v.world(i)?,
                        weight: f * (1.0 / pdf),
                        pdf: Some(pdf),
                        dispersive: false,
                    });
                }
                let i = b[j].sample_restored(rng);
                let (f, pdf) = combine(&b, v.o, i, false);
                Some(Scatter {
                    dir: v.world(i)?,
                    weight: f * (1.0 / pdf),
                    pdf: Some(pdf),
                    dispersive: false,
                })
            }
        }
    }

    fn eval(&self, hit: &Hit, wo: Vec3, wi: Vec3, l: &Wavelengths) -> (Spectrum, f64) {
        let none = (Spectrum::ZERO, 0.0);
        let GlassFinish::Rough { ggx, losses, split } = &self.finish else { return none };
        let Some(v) = View::new(hit, wo) else { return none };
        let Some(i) = v.local(wi) else { return none };
        let b = self.boundaries(*ggx, losses, l, v.outside);
        combine(&b, v.o, i, !split)
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    fn is_delta(&self) -> bool {
        matches!(self.finish, GlassFinish::Polished)
    }
    fn mirror(&self, hit: &Hit, wo: Vec3, l: &Wavelengths) -> Option<(Spectrum, f64)> {
        let v = View::new(hit, wo).filter(|_| self.is_delta())?;
        let r = self.eta(l, v.outside).map(|eta| fresnel(v.o.z, eta).reflectance);
        Some((Spectrum(r), mean(|j| r[j])))
    }
    fn focuses(&self) -> bool {
        match self.finish {
            GlassFinish::Polished => true,
            GlassFinish::Rough { ggx, .. } => ggx.alpha <= FOCUSES,
        }
    }

    fn interior(&self, dist: f64, l: &Wavelengths) -> Spectrum {
        self.absorption.as_ref().map_or(Spectrum::ONE, |a| a.eval(l).map(|s| (-s * dist).exp()))
    }
    fn squeeze(&self, l: &Wavelengths) -> Spectrum {
        Spectrum(self.index.each(l.0).map(|n| n.powi(2)))
    }
}

/// Bare metal from measured optical constants.
pub struct Conductor {
    index: ComplexIndex,
    finish: MetalFinish,
}

enum MetalFinish {
    Polished,
    Rough {
        ggx: Ggx,
        loss: Loss,
        /** tint of light that bounced more than once */
        multi: Table,
    },
}

impl Conductor {
    pub fn new(metal: Metal, alpha: f64) -> Self {
        Self::from_index(metal.constants(), alpha)
    }

    /// `index` relative to the medium above the metal.
    pub fn from_index(index: ComplexIndex, alpha: f64) -> Self {
        let finish = if alpha < POLISHED {
            MetalFinish::Polished
        } else {
            let ggx = Ggx { alpha };
            let loss = mirror_loss(ggx);
            let multi = tint(&index, loss.mean);
            MetalFinish::Rough { ggx, loss, multi }
        };
        Self { index, finish }
    }

    fn worn(&self) -> Option<Brushed<'_, (&Loss, &Table)>> {
        match &self.finish {
            MetalFinish::Polished => None,
            MetalFinish::Rough { ggx, loss, multi } => {
                Some(Brushed { index: &self.index, ggx: *ggx, dull: (loss, multi) })
            }
        }
    }
    pub(crate) fn eval_local(&self, o: Vec3, i: Vec3, l: &Wavelengths) -> (Spectrum, f64) {
        self.worn().map_or((Spectrum::ZERO, 0.0), |m| m.eval(o, i, l))
    }
    pub(crate) fn density(&self, o: Vec3, i: Vec3) -> f64 {
        self.worn().map_or(0.0, |m| m.density(o, i))
    }
    /// Direction, f·cos/pdf and density.
    pub(crate) fn sample_local(
        &self,
        o: Vec3,
        l: &Wavelengths,
        rng: &mut Rng,
    ) -> Option<(Vec3, Spectrum, Option<f64>)> {
        match self.worn() {
            None => Some((spectra::vec3(-o.x, -o.y, o.z), reflects(&self.index, o.z, l), None)),
            Some(m) => m.sample(o, l, rng),
        }
    }
}

/// How dull a metal is: the light a bounce loses, and the tint of what is put back.
pub(crate) trait Dull {
    fn loss(&self, mu: f64) -> f64;
    fn mean(&self) -> f64;
    fn again(&self, l: &Wavelengths) -> Spectrum;
}
impl Dull for (&Loss, &Table) {
    fn loss(&self, mu: f64) -> f64 {
        self.0.at(mu)
    }
    fn mean(&self) -> f64 {
        self.0.mean
    }
    fn again(&self, l: &Wavelengths) -> Spectrum {
        self.1.eval(l)
    }
}

fn reflects(index: &ComplexIndex, cos: f64, l: &Wavelengths) -> Spectrum {
    Spectrum(l.0.map(|nm| fresnel_metal(cos, index.n.at(nm), index.k.at(nm))))
}

/// Rough metal at one place.
pub(crate) struct Brushed<'a, D> {
    pub index: &'a ComplexIndex,
    pub ggx: Ggx,
    pub dull: D,
}
impl<D: Dull> Brushed<'_, D> {
    pub fn eval(&self, o: Vec3, i: Vec3, l: &Wavelengths) -> (Spectrum, f64) {
        if !(o.z > 0.0 && i.z > 0.0) {
            return (Spectrum::ZERO, 0.0);
        }
        let m = (o + i).normalized();
        let (q, mean) = (self.dull.loss(o.z), self.dull.mean());
        let single =
            reflects(self.index, o.dot(m), l) * (self.ggx.d(m) * self.ggx.g2(o, i) / (4.0 * o.z));
        let again = if mean > 1e-12 { q * self.dull.loss(i.z) / (PI * mean) * i.z } else { 0.0 };
        (single + self.dull.again(l) * again, self.density(o, i))
    }
    pub fn density(&self, o: Vec3, i: Vec3) -> f64 {
        let (m, q) = ((o + i).normalized(), self.dull.loss(o.z));
        (1.0 - q) * self.ggx.visible(o, m) / (4.0 * o.dot(m)) + q * i.z / PI
    }
    pub fn sample(
        &self,
        o: Vec3,
        l: &Wavelengths,
        rng: &mut Rng,
    ) -> Option<(Vec3, Spectrum, Option<f64>)> {
        let i = if rng.f64() < self.dull.loss(o.z) {
            cosine_hemisphere(rng.pair())
        } else {
            reflect(o, self.ggx.sample(o, rng.pair()))
        };
        let (f, pdf) = self.eval(o, i, l);
        (pdf > 0.0).then(|| (i, f * (1.0 / pdf), Some(pdf)))
    }
}

/// The tint of light that bounces more than once on metal so rough that a
/// bounce loses `lost` of even light.
pub(crate) fn tint(index: &ComplexIndex, lost: f64) -> Table {
    let steps = (LAMBDA_MAX - LAMBDA_MIN) as usize / 5;
    let single = 1.0 - lost;
    Table::new((0..=steps).map(|i| {
        let nm = LAMBDA_MIN + 5.0 * i as f64;
        let (n, k) = (index.n.at(nm), index.k.at(nm));
        let f = cosine_mean(|mu| fresnel_metal(mu, n, k));
        (nm, f * f * single / (1.0 - f * (1.0 - single)))
    }))
}

/// Ideal matte surface, lit from either side.
pub struct Diffuse {
    pub reflectance: Arc<dyn SpectralFn>,
}

impl Diffuse {
    pub fn new(reflectance: impl SpectralFn + 'static) -> Self {
        Self { reflectance: Arc::new(reflectance) }
    }
    pub(crate) fn eval_color(color: Spectrum, i: Vec3) -> (Spectrum, f64) {
        let c = i.z.max(0.0) / PI;
        (color * c, c)
    }
    pub(crate) fn sample_color(color: Spectrum, rng: &mut Rng) -> (Vec3, Spectrum, Option<f64>) {
        let i = cosine_hemisphere(rng.pair());
        (i, color, Some(i.z / PI))
    }
}

/// Lift a local sampler to world space. The closure returns direction,
/// f·cos/pdf and density.
pub(crate) fn sample_above(
    hit: &Hit,
    wo: Vec3,
    f: impl FnOnce(Vec3) -> Option<(Vec3, Spectrum, Option<f64>)>,
) -> Option<Scatter> {
    let v = View::new(hit, wo)?;
    let (i, weight, pdf) = f(v.o)?;
    (i.z > 0.0).then_some(())?;
    Some(Scatter { dir: v.world(i)?, weight, pdf, dispersive: false })
}

/// Lift a local (o, i) evaluator to world space; zero below the surface.
pub(crate) fn eval_above(
    hit: &Hit,
    wo: Vec3,
    wi: Vec3,
    f: impl FnOnce(Vec3, Vec3) -> (Spectrum, f64),
) -> (Spectrum, f64) {
    View::new(hit, wo)
        .and_then(|v| v.local(wi).filter(|i| i.z > 0.0).map(|i| f(v.o, i)))
        .unwrap_or((Spectrum::ZERO, 0.0))
}

impl Material for Conductor {
    fn sample(&self, hit: &Hit, wo: Vec3, l: &Wavelengths, rng: &mut Rng) -> Option<Scatter> {
        sample_above(hit, wo, |o| self.sample_local(o, l, rng))
    }
    fn eval(&self, hit: &Hit, wo: Vec3, wi: Vec3, l: &Wavelengths) -> (Spectrum, f64) {
        eval_above(hit, wo, wi, |o, i| self.eval_local(o, i, l))
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    fn is_delta(&self) -> bool {
        matches!(self.finish, MetalFinish::Polished)
    }
    fn mirror(&self, hit: &Hit, wo: Vec3, l: &Wavelengths) -> Option<(Spectrum, f64)> {
        let v = View::new(hit, wo).filter(|v| self.is_delta() && v.o.z > 0.0)?;
        Some((reflects(&self.index, v.o.z, l), 1.0))
    }
    fn focuses(&self) -> bool {
        match self.finish {
            MetalFinish::Polished => true,
            MetalFinish::Rough { ggx, .. } => ggx.alpha <= FOCUSES,
        }
    }
}

impl Material for Diffuse {
    fn sample(&self, hit: &Hit, wo: Vec3, l: &Wavelengths, rng: &mut Rng) -> Option<Scatter> {
        sample_above(hit, wo, |_| Some(Self::sample_color(self.reflectance.eval(l), rng)))
    }
    fn eval(&self, hit: &Hit, wo: Vec3, wi: Vec3, l: &Wavelengths) -> (Spectrum, f64) {
        eval_above(hit, wo, wi, |_, i| Self::eval_color(self.reflectance.eval(l), i))
    }
    fn even(&self, _: &Hit, l: &Wavelengths) -> Option<Spectrum> {
        Some(self.reflectance.eval(l) * (1.0 / PI))
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}
