//! One path at a time, for what has no vector version, and the parts of
//! `trace::split` that need whole hits.

use crate::lanes::Throw;
use crate::{Follow, Paths, Shadow, NOTHING};
use spectra::*;
use trace::glint::Left;
use trace::split::{power, share};
use trace::world::leave;

const SHARP: f64 = crate::SHARP as f64;

impl Follow<'_> {
    /// Density of camera paths that leave their first surface this way, as
    /// `split::Split::seen` has it; below zero if light paths can't get there.
    pub(crate) fn seen(&self, p: &Paths, at: usize, focuses: bool, dir: Vec3) -> f32 {
        let Some(split) = self.shot.split else { return -1.0 };
        if !focuses {
            return 0.0;
        }
        let material = &*self.shot.world.objects[p.objects[at] as usize].material;
        split
            .seen(&p.hits[at], material, -p.rays[at].dir, dir, p.rays[at].time, &p.waves(at))
            .map_or(-1.0, |v| v as f32)
    }

    /// This side's part of light from `lamp` that reaches a focusing surface
    /// the path is on now.
    pub(crate) fn ours(&self, p: &Paths, at: usize, lamp: (u32, Vec3, Vec3)) -> f64 {
        self.kept(p, at, lamp, (&p.hits[at], p.objects[at], -p.rays[at].dir, false))
    }
    fn kept(
        &self,
        p: &Paths,
        at: usize,
        lamp: (u32, Vec3, Vec3),
        (hit, object, back, mirrored): (&Hit, u32, Vec3, bool),
    ) -> f64 {
        let seen = p.seen[at] as f64;
        let Some(split) =
            self.shot.split.filter(|_| seen >= 0.0 && self.shot.world.is_traced(lamp.0, object))
        else {
            return 1.0;
        };
        if seen == 0.0 {
            return 0.0;
        }
        1.0 - share(
            split.sent(
                self.shot.world,
                lamp,
                (object, hit),
                back,
                mirrored,
                p.rays[at].time,
                &p.waves(at),
            ),
            seen,
        )
    }

    /// Lamp light that landed near the matte surface a path is on now.
    pub(crate) fn near(&self, p: &Paths, at: usize, depth: u32) -> Spectrum {
        let Some(near) = self.shot.near else { return Spectrum::ZERO };
        near.light(
            self.shot.world,
            (&p.hits[at], p.objects[at]),
            -p.rays[at].dir,
            p.rays[at].time,
            &p.waves(at),
            self.shot.s.max_depth - depth - 1,
        )
    }

    /// Whether a path looks for lamps in mirrors here, as `trace::path` has it.
    pub(crate) fn glints(
        &self,
        p: &Paths,
        at: usize,
        depth: u32,
        focuses: bool,
        gathers: bool,
    ) -> bool {
        p.plain[at]
            && !gathers
            && (focuses || depth > 0 || self.shot.split.is_none())
            && self.shot.world.has_glints()
    }
    /// Does so.
    pub(crate) fn glint(
        &self,
        p: &mut Paths,
        at: usize,
        depth: u32,
        beta: Spectrum,
        rng: &mut Rng,
        shadows: &mut Vec<Shadow>,
    ) {
        if depth + 2 > self.shot.s.max_depth {
            return;
        }
        let (world, hit, l, wo) = (self.shot.world, &p.hits[at], p.waves(at), -p.rays[at].dir);
        let Some(g) = world.glint(hit, p.objects[at], wo, p.rays[at].time, &l, rng) else { return };
        let (f, pdf) =
            world.objects[p.objects[at] as usize].material.eval(hit, wo, g.shadows[0].dir, &l);
        let value = beta * f * g.value * (power(g.pdf, pdf * g.chance) / g.pdf);
        if value == Spectrum::ZERO {
            return;
        }
        p.count[at] += 2;
        if !world.occluded(&g.shadows[1]) {
            shadows.push(Shadow {
                path: at as u32,
                ray: g.shadows[0],
                value: value.0.map(|v| v as f32),
            });
        }
    }
    /// The way on from here, for weighing what `glint` finds as well.
    pub(crate) fn left(&self, p: &mut Paths, at: usize, glints: bool, dir: Vec3, pdf: Option<f64>) {
        if !p.plain[at] && p.left[at].is_none() {
            return;
        }
        let (object, l) = (p.objects[at], p.waves(at));
        p.left[at] = Left::next(
            p.left[at],
            glints,
            (&p.hits[at], object),
            &*self.shot.world.objects[object as usize].material,
            -p.rays[at].dir,
            dir,
            pdf,
            &l,
        );
        p.plain[at] &= pdf.is_none();
    }

    /// Eight paths leave the scene.
    pub(crate) fn miss(&self, depth: u32, e: &crate::Eight, p: &mut Paths) {
        let sky = &self.shot.world.environment;
        let light = sky.radiances(&e.at.map(|at| p.rays[at]), &e.at.map(|at| p.waves(at)), e.on);
        for i in crate::each(e.on) {
            let at = e.at[i];
            let v = if depth == 0 { light[i] * sky.seen() } else { light[i] };
            let w = if p.pdf[at] >= 0.0 {
                power(p.pdf[at] as f64, sky.pdf(p.from[at], p.rays[at].dir, p.rays[at].time))
            } else {
                1.0
            };
            let beta = Spectrum(std::array::from_fn(|j| p.beta[j][at] as f64));
            for (c, v) in p.radiance.iter_mut().zip((beta * v * w).0) {
                c[at] += v as f32;
            }
        }
    }

    /// A path that carries `beta` meets light, `e` towards it from the surface it is on now.
    pub(crate) fn lit(&self, p: &mut Paths, at: usize, beta: Spectrum, e: Spectrum) {
        let (world, object, hit, ray) = (self.shot.world, p.objects[at], p.hits[at], p.rays[at]);
        let w = if p.pdf[at] >= 0.0 {
            power(p.pdf[at] as f64, world.light_pdf(object, p.from[at], ray.dir, ray.time))
        } else {
            1.0
        };
        let share = p.left[at].and_then(|g| g.share(world, (object, hit.p, hit.ng), ray.time));
        let ours = if let Some(share) = share {
            share
        } else {
            match (p.via[at], &p.via_hit[at]) {
                (NOTHING, _) => 1.0,
                (via, Some((h, back))) if p.seen[at] > 0.0 => {
                    self.kept(p, at, (object, hit.p, hit.ng), (h, via, *back, p.mirrored[at]))
                }
                (via, _) => self.kept(p, at, (object, hit.p, hit.ng), (&hit, via, -ray.dir, false)),
            }
        };
        for (c, v) in p.radiance.iter_mut().zip((beta * e * (w * ours)).0) {
            c[at] += v as f32;
        }
    }

    /// One bounce as `trace::path` does it. True if the path goes on.
    pub(crate) fn single(
        &self,
        depth: u32,
        i: u32,
        p: &mut Paths,
        shadows: &mut Vec<Shadow>,
    ) -> bool {
        let (world, at) = (self.shot.world, i as usize);
        let (ray, l) = (p.rays[at], p.waves(at));
        let time = ray.time;
        let mut beta = Spectrum(std::array::from_fn(|j| p.beta[j][at] as f64));
        let add = |p: &mut Paths, v: Spectrum| {
            for (c, v) in p.radiance.iter_mut().zip(v.0) {
                c[at] += v as f32;
            }
        };
        let object = p.objects[at];
        let hit = p.hits[at];
        p.length[at] += hit.t as f32;
        let material = &*world.objects[object as usize].material;
        let wo = -ray.dir;
        if wo.dot(hit.ng) < 0.0 {
            let k = material.interior(hit.t, &l);
            beta = beta * k;
            for (c, k) in p.clear.iter_mut().zip(k.0) {
                c[at] *= k as f32;
            }
        }
        if material.emits() {
            let e = material.emitted(&hit, wo, &l);
            self.lit(p, at, beta, e);
        }
        if depth >= self.shot.s.max_depth {
            return false;
        }
        let focuses = material.focuses();
        let route = depth > 0 && focuses;
        let mut rng = p.throws[at].rng();
        let gathers = depth > 0 && self.shot.near.is_some_and(|n| n.takes(object));
        if gathers {
            add(p, beta * self.near(p, at, depth));
        }
        let mut shadow = |p: &mut Paths, ray: Ray, v: Spectrum| {
            p.count[at] += 1;
            shadows.push(Shadow { path: i, ray, value: v.0.map(|v| v as f32) });
        };
        if !material.is_delta() {
            if let Some((s, to)) = world.sample_light(&hit, time, &l, &mut rng) {
                let (f, pdf) = material.eval(&hit, wo, s.dir, &l);
                let ours = if f == Spectrum::ZERO {
                    0.0
                } else if route {
                    self.ours(p, at, (s.object, s.at.p, s.at.ng))
                } else {
                    1.0
                };
                if ours > 0.0 {
                    shadow(p, to, beta * f * s.radiance * (ours * power(s.pdf, pdf) / s.pdf));
                }
            }
            if let Some((dir, sky)) =
                world.environment.sample(hit.p, time, &mut rng).filter(|s| s.1 > 0.0)
            {
                let (f, pdf) = material.eval(&hit, wo, dir, &l);
                let to = leave(&hit, dir, time);
                let e = if f == Spectrum::ZERO { f } else { world.environment.radiance(&to, &l) };
                if e != Spectrum::ZERO {
                    shadow(p, to, beta * f * e * (power(sky, pdf) / sky));
                }
            }
        }
        let glints = !material.is_delta() && self.glints(p, at, depth, focuses, gathers);
        if glints {
            self.glint(p, at, depth, beta, &mut rng, shadows);
        }
        let Some(s) = material.sample(&hit, wo, &l, &mut rng) else { return false };
        self.left(p, at, glints, s.dir, s.pdf);
        if depth == 0 {
            p.seen[at] = if s.pdf.is_none() { -1.0 } else { self.seen(p, at, focuses, s.dir) };
        } else if !focuses {
            p.seen[at] = match (self.shot.near.filter(|_| gathers), s.pdf) {
                (Some(n), Some(pdf)) => n.seen(&hit, s.dir, pdf) as f32,
                _ => -1.0,
            };
        }
        p.via[at] = if route { object } else { NOTHING };
        p.mirrored[at] = s.pdf.is_none();
        if route && p.seen[at] > 0.0 {
            p.via_hit[at] = Some((hit, wo));
        }
        for (c, k) in p.clear.iter_mut().zip(s.weight.0) {
            c[at] *= k as f32;
        }
        if p.depth[at] < 0.0 && s.pdf.is_some_and(|p| p < SHARP) {
            for j in 0..N_LAMBDA {
                p.albedo[j][at] = p.clear[j][at];
            }
            let n = if hit.ns.dot(wo) < 0.0 { -hit.ns } else { hit.ns };
            for (c, v) in p.normal.iter_mut().zip(n.to_array()) {
                c[at] = v as f32;
            }
            p.depth[at] = p.length[at];
        }
        beta = beta * s.weight;
        for (c, b) in p.beta.iter_mut().zip(beta.0) {
            c[at] = b as f32;
        }
        if s.dispersive && !p.collapsed[at] {
            p.collapse(at);
        }
        let most = p.beta.iter().fold(0.0, |m: f32, c| m.max(c[at])) as f64;
        if most <= 0.0 {
            return false;
        }
        if depth >= 3 {
            let keep = (2.0 * most).min(0.98);
            if rng.f64() >= keep {
                return false;
            }
            for c in &mut p.beta {
                c[at] /= keep as f32;
            }
        }
        (p.pdf[at], p.from[at]) = (s.pdf.map_or(-1.0, |v| v as f32), hit.p);
        (p.rays[at], p.throws[at]) = (leave(&hit, s.dir, time), Throw::of(&rng));
        true
    }
}
