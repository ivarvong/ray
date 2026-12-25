//! Who finds light that comes off a glossy surface after bouncing off metal or
//! through glass: paths from the camera, or paths from the lamp. Both do, and
//! this weighs them. Only noise depends on the weights as long as both sides
//! work them out alike, so every function here sees the finished path and
//! nothing about how it was made.
//!
//! Densities are per étendue: focusing surfaces keep it, so what holds at the
//! lamp and what holds at the first surface can be compared.

use crate::world::World;
use spectra::*;

/// How many paths each side has per pixel.
#[derive(Clone, Copy)]
pub struct Split<'a> {
    pub camera: &'a dyn Camera,
    pub samples: f64,
    pub light_paths: f64,
}

impl Split<'_> {
    /// Density of camera paths that leave `first`, the surface the camera
    /// sees, towards `dir`. `None` where light paths have nothing to connect.
    pub fn seen(
        &self,
        first: &Hit,
        material: &dyn Material,
        to_camera: Vec3,
        dir: Vec3,
        time: f64,
        l: &Wavelengths,
    ) -> Option<f64> {
        if material.is_delta() {
            return None;
        }
        let l = l.hero_only();
        let (f, pdf) = material.eval(first, to_camera, dir, &l);
        if f == Spectrum::ZERO {
            return None;
        }
        // One fixed point on the lens stands for all of them.
        let per_area =
            self.camera.connect(first.p, time, &l, &mut Rng::new(0, 0, 0, 0)).map_or(0.0, |c| {
                let to = c.lens - first.p;
                c.weight * to_camera.dot(first.ng).abs() / to.dot(to)
            });
        Some(self.samples * per_area * pdf / dir.dot(first.ng).abs())
    }

    /// Density of light paths that go from `lamp` straight to `caster` and on
    /// towards `next`. `mirrored` when the caster left no choice of direction.
    #[allow(clippy::too_many_arguments)]
    pub fn sent(
        &self,
        world: &World,
        lamp: (u32, Vec3, Vec3),
        caster: (u32, &Hit),
        next: Vec3,
        mirrored: bool,
        time: f64,
        l: &Wavelengths,
    ) -> f64 {
        let (hit, dir) = (caster.1, (lamp.1 - caster.1.p).normalized());
        let start = self.light_paths * world.start_density(lamp, caster.0, hit.p, hit.ng);
        if mirrored {
            return start;
        }
        // A blurry caster spreads light paths; camera paths know the lamp.
        let pdf = world.objects[caster.0 as usize].material.eval(hit, next, dir, &l.hero_only()).1;
        let known = world.light_pdf(lamp.0, hit.p, dir, time);
        if pdf > 0.0 {
            start * pdf / (pdf + known)
        } else {
            0.0
        }
    }
}

/// The part light paths bring of a route both sides can find. A side that would
/// bring next to nothing is left out, which saves its work.
pub fn share(sent: f64, seen: f64) -> f64 {
    let w = if seen > 0.0 { power(sent, seen) } else { 1.0 };
    if w < 1e-3 {
        0.0
    } else if w > 0.999 {
        1.0
    } else {
        w
    }
}

/// Power heuristic: the share of the side with density `a`.
pub fn power(a: f64, b: f64) -> f64 {
    let (a, b) = (a * a, b * b);
    if a + b > 0.0 {
        a / (a + b)
    } else {
        0.0
    }
}
