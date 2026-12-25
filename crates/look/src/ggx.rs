//! Isotropic GGX microfacets: distribution, Smith shadowing, visible-normal
//! sampling, and the energy a single bounce loses.
use crate::math::{lerp, reflect, refract};
use crate::optics::fresnel;
use spectra::{vec3, Vec3};
use std::f64::consts::PI;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ggx {
    pub alpha: f64,
}

impl Ggx {
    pub fn d(&self, m: Vec3) -> f64 {
        let a2 = self.alpha * self.alpha;
        // x² + y² instead of 1 − z² keeps precision for tiny alpha.
        let t = (m.x * m.x + m.y * m.y) / a2 + m.z * m.z;
        1.0 / (PI * a2 * t * t)
    }
    fn lambda(&self, w: Vec3) -> f64 {
        let tan2 = (w.x * w.x + w.y * w.y) / (w.z * w.z);
        0.5 * ((1.0 + self.alpha * self.alpha * tan2).sqrt() - 1.0)
    }
    pub fn g1(&self, w: Vec3) -> f64 {
        1.0 / (1.0 + self.lambda(w))
    }
    /// Height-correlated masking and shadowing.
    pub fn g2(&self, o: Vec3, i: Vec3) -> f64 {
        1.0 / (1.0 + self.lambda(o) + self.lambda(i))
    }
    /// Density of `sample` over microfacet normals.
    pub fn visible(&self, o: Vec3, m: Vec3) -> f64 {
        if m.z <= 0.0 {
            0.0
        } else {
            self.g1(o) * self.d(m) * o.dot(m).max(0.0) / o.z
        }
    }
    /// Visible normals by spherical caps (Dupuy & Benyoub 2023). `o.z` > 0.
    pub fn sample(&self, o: Vec3, [u, v]: [f64; 2]) -> Vec3 {
        self.facet(self.stretched(o), around(u), v)
    }
    /// `o` as a hemisphere sees it once stretched to fit the surface.
    fn stretched(&self, o: Vec3) -> Vec3 {
        vec3(self.alpha * o.x, self.alpha * o.y, o.z).normalized()
    }
    /// `sample`, with what depends on `o` and on `u` alone worked out before.
    #[inline(always)]
    fn facet(&self, s: Vec3, (cos, sin): (f64, f64), v: f64) -> Vec3 {
        let z = (1.0 - v) * (1.0 + s.z) - s.z;
        let r = (1.0 - z * z).max(0.0).sqrt();
        let h = vec3(r * cos, r * sin, z) + s;
        vec3(self.alpha * h.x, self.alpha * h.y, h.z.max(1e-12)).normalized()
    }
}

/// Cosine and sine of `u` of a full turn.
fn around(u: f64) -> (f64, f64) {
    let phi = 2.0 * PI * u;
    (phi.cos(), phi.sin())
}

/// Energy one side of a rough surface loses to bounces the single-scatter
/// model drops, against cosine. Used to put that energy back (Kulla & Conty
/// 2017) in a form that is exactly reciprocal and energy conserving.
#[derive(Clone, Debug)]
pub struct Loss {
    knots: Vec<f64>,
    /** 2∫l(μ)μdμ of the interpolant */
    pub mean: f64,
}

const KNOTS: usize = 64;

impl Loss {
    /// `albedo(o, m)` is the single-scatter weight of light from `o` that meets
    /// the facet `m`, drawn from those of `g` that `o` sees.
    pub fn tabulate(g: Ggx, albedo: impl Fn(Vec3, Vec3) -> f64 + Sync) -> Self {
        // What gets lost comes from the few steepest facets, all near (½, 1) in
        // the sampling square, so points crowd there: t³ in both directions.
        const S: usize = 64;
        let cube = |k: f64| (k / S as f64).powi(3);
        let toward = |k: usize| (cube(k as f64 + 0.5), cube(k as f64 + 1.0) - cube(k as f64));
        let up: [(f64, f64); S] = std::array::from_fn(toward);
        let sides = up.map(|(a, _)| [around(0.5 - 0.5 * a), around(0.5 + 0.5 * a)]);
        let knots = spectra::host::map(KNOTS, |k| {
            // Knots crowd towards grazing, where the loss bends hardest.
            let mu = (k as f64 / (KNOTS - 1) as f64).powi(2).max(1e-4);
            let o = vec3((1.0 - mu * mu).sqrt(), 0.0, mu);
            let s = g.stretched(o);
            let mut sum = 0.0;
            for (b, wb) in up {
                let v = 1.0 - b;
                for ((_, wa), [left, right]) in up.iter().zip(sides) {
                    sum += 0.5
                        * wa
                        * wb
                        * (albedo(o, g.facet(s, left, v)) + albedo(o, g.facet(s, right, v)));
                }
            }
            (1.0 - sum).clamp(0.0, 1.0)
        });
        let mut loss = Self { knots, mean: 0.0 };
        loss.mean = crate::optics::cosine_mean(|mu| loss.at(mu));
        loss
    }
    /// Values at mu = (i / last)².
    pub fn knots(&self) -> &[f64] {
        &self.knots
    }
    pub fn at(&self, mu: f64) -> f64 {
        let x = mu.clamp(0.0, 1.0).sqrt() * (KNOTS - 1) as f64;
        let i = (x as usize).min(KNOTS - 2);
        lerp(self.knots[i], self.knots[i + 1], x - i as f64)
    }
}

/// Loss of a perfect mirror microsurface.
pub fn mirror_loss(g: Ggx) -> Loss {
    Loss::tabulate(g, |o, m| {
        let i = reflect(o, m);
        if i.z > 0.0 {
            g.g2(o, i) / g.g1(o)
        } else {
            0.0
        }
    })
}

/// Loss of a clear rough interface, reflection and transmission together.
pub fn interface_loss(g: Ggx, eta: f64) -> Loss {
    Loss::tabulate(g, |o, m| {
        let f = fresnel(o.dot(m), eta).reflectance;
        let r = reflect(o, m);
        let back = if r.z > 0.0 { f * g.g2(o, r) } else { 0.0 };
        let through =
            refract(o, m, eta).filter(|t| t.z < 0.0).map_or(0.0, |t| (1.0 - f) * g.g2(o, t));
        (back + through) / g.g1(o)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Against a plain fine grid. A table too coarse for small roughness once
    /// lost 0.4 % of the light here.
    #[test]
    fn losses_are_resolved_at_every_roughness() {
        for alpha in [0.03, 0.1, 0.3, 0.8] {
            let g = Ggx { alpha };
            let table = mirror_loss(g);
            for mu in [0.95f64, 0.5, 0.12] {
                let o = vec3((1.0 - mu * mu).sqrt(), 0.0, mu);
                const N: usize = 1200;
                let kept = (0..N * N)
                    .map(|j| {
                        let i = reflect(
                            o,
                            g.sample(
                                o,
                                [
                                    ((j % N) as f64 + 0.5) / N as f64,
                                    ((j / N) as f64 + 0.5) / N as f64,
                                ],
                            ),
                        );
                        if i.z > 0.0 {
                            g.g2(o, i) / g.g1(o)
                        } else {
                            0.0
                        }
                    })
                    .sum::<f64>()
                    / (N * N) as f64;
                assert!(
                    (1.0 - kept - table.at(mu)).abs() < 3e-4,
                    "{alpha} {mu}: {} vs {}",
                    1.0 - kept,
                    table.at(mu)
                );
            }
        }
    }
}
