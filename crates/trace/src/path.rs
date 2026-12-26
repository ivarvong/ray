//! The integrator: one path from the camera, light sampling at every surface
//! that can use it, both strategies weighed by the power heuristic. Unbiased up
//! to `max_depth`.

use crate::{
    glint::Left,
    near::Near,
    split::{power, share, Split},
    world::{leave, World},
};
use spectra::*;

/// Where a contribution came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Source {
    Sky,
    Object(u32),
}

/// One surface on the way from the camera.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Vertex {
    pub object: u32,
    pub kind: Bounce,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Bounce {
    Mirror,
    Reflect,
    Refract,
    /** inside what fills it */
    Turn,
}

/// Watches a path. The renderer uses `()`, which compiles to nothing.
pub trait Observer {
    fn first(&mut self, _hit: &Hit, _object: u32) {}
    fn bounce(&mut self, _v: Vertex) {}
    /// `last` is the surface lit directly, when it was not a sampled bounce.
    fn light(&mut self, _source: Source, _last: Option<u32>, _value: Spectrum) {}
    /// A lamp that `World::glint` found by way of `mirror`.
    fn glint(&mut self, source: Source, last: u32, _mirror: u32, value: Spectrum) {
        self.light(source, Some(last), value)
    }
    /// Before that: all of the light, and how much more often luck would have to
    /// try for it than `World::glint`.
    fn found(&mut self, _mirror: u32, _value: Spectrum, _times: f64) {}
}
impl Observer for () {}

/// What the denoiser wants to know about the first surface that scatters.
#[derive(Clone, Copy, Debug)]
pub struct Guide {
    pub albedo: Spectrum,
    pub normal: Vec3,
    pub depth: f64,
}
impl Guide {
    pub const NONE: Guide =
        Guide { albedo: Spectrum::ZERO, normal: vec3(0.0, 0.0, 0.0), depth: 0.0 };
}

pub struct Traced {
    pub radiance: Spectrum,
    pub guide: Guide,
    pub rays: u64,
}
impl Traced {
    pub const DARK: Traced = Traced { radiance: Spectrum::ZERO, guide: Guide::NONE, rays: 0 };
}

/// Lobes at least this sharp count as mirrors for the guides.
pub(crate) const SHARP: f64 = 60.0;

/// How far a camera path goes and what it leaves to light paths.
#[derive(Clone, Copy)]
pub struct Limit<'a> {
    pub max_depth: u32,
    /// Light that reaches the first surface from a lamp by way of focusing
    /// surfaces only is left to `caustics`, all of it or, where the first
    /// surface is glossy, a share.
    pub split: Option<Split<'a>>,
    /// What light paths left on matte surfaces, for those that the path meets
    /// after its first. It then leaves that light to them.
    pub near: Option<&'a Near>,
    /// The camera already sent the hero wavelength its own way.
    pub one_wavelength: bool,
}

pub fn trace(
    world: &World,
    mut ray: Ray,
    weight: f64,
    carried: &Wavelengths,
    rng: &mut Rng,
    limit: Limit,
    watch: &mut impl Observer,
) -> Traced {
    let mut l = *carried;
    let mut radiance = Spectrum::ZERO;
    let mut beta = Spectrum::ONE * weight;
    let mut collapsed = limit.one_wavelength;
    if collapsed {
        beta = beta.hero_only();
        l = l.hero_only();
    }
    // Where the last bounce happened and its density; `None` after a delta bounce.
    let mut from: Option<(Vec3, f64)> = None;
    let mut guide: Option<Guide> = None;
    let (mut clear, mut length) = (Spectrum::ONE, 0.0);
    let mut rays = 0;
    // Set while light paths may find this route too: the first surface let them
    // connect and all since then focus light. Holds this side's density, zero
    // if it leaves the route to them. `via` is the last surface since then,
    // the way back to the camera, and whether the bounce was a mirror's.
    let mut seen: Option<f64> = None;
    let mut via: Option<(Hit, u32, Vec3, bool)> = None;
    // Whether all surfaces so far were perfect mirrors or clear glass, and, once
    // the first that was not has sent the path to a mirror, how.
    let mut plain = true;
    let mut left: Option<Left> = None;
    let kept = |seen: f64,
                lamp: (u32, &Hit),
                (at, object, back, mirrored): (&Hit, u32, Vec3, bool),
                time: f64,
                l: &Wavelengths| match limit.split {
        Some(split) if world.is_traced(lamp.0, object) => {
            if seen == 0.0 {
                return 0.0;
            }
            1.0 - share(
                split.sent(
                    world,
                    (lamp.0, lamp.1.p, lamp.1.ng),
                    (object, at),
                    back,
                    mirrored,
                    time,
                    l,
                ),
                seen,
            )
        }
        _ => 1.0,
    };
    for depth in 0u32.. {
        rays += 1;
        let Some((hit, object)) = world.hit(&ray) else {
            let mut e = world.environment.radiance(&ray, &l);
            if depth == 0 {
                e = e * world.environment.seen();
            }
            let w = from
                .map_or(1.0, |(p, pdf)| power(pdf, world.environment.pdf(p, ray.dir, ray.time)));
            let value = beta * e * w;
            watch.light(Source::Sky, None, value);
            radiance = radiance + value;
            break;
        };
        if depth == 0 {
            watch.first(&hit, object);
        }
        length += hit.t;
        let material = &*world.objects[object as usize].material;
        let wo = -ray.dir;
        if wo.dot(hit.ng) < 0.0 {
            let kept = material.interior(hit.t, &l);
            beta = beta * kept;
            clear = clear * kept;
        }
        let ours = |lamp: (u32, &Hit), at: Option<(&Hit, u32, Vec3, bool)>| match (seen, at) {
            (Some(seen), Some(at)) => kept(seen, lamp, at, ray.time, &l),
            _ => 1.0,
        };
        if material.emits() {
            let e = material.emitted(&hit, wo, &l);
            let w = from
                .map_or(1.0, |(p, pdf)| power(pdf, world.light_pdf(object, p, ray.dir, ray.time)));
            let share = match left.and_then(|g| g.share(world, (object, hit.p, hit.ng), ray.time)) {
                Some(share) => share,
                None => ours((object, &hit), via.as_ref().map(|v| (&v.0, v.1, v.2, v.3))),
            };
            let value = beta * e * (w * share);
            watch.light(Source::Object(object), None, value);
            radiance = radiance + value;
        }
        if depth >= limit.max_depth {
            break;
        }
        let focuses = material.focuses();
        let route = depth > 0 && focuses;

        let near = limit.near.filter(|n| depth > 0 && n.takes(object));
        if let Some(near) = near {
            radiance = radiance
                + beta
                    * near.light(
                        world,
                        (&hit, object),
                        wo,
                        ray.time,
                        &l,
                        limit.max_depth - depth - 1,
                    );
        }
        if !material.is_delta() {
            if let Some((s, shadow)) = world.sample_light(&hit, ray.time, &l, rng) {
                let (f, pdf) = material.eval(&hit, wo, s.dir, &l);
                let ours = if f == Spectrum::ZERO {
                    0.0
                } else {
                    ours((s.object, &s.at), route.then_some((&hit, object, wo, false)))
                };
                if ours > 0.0 {
                    rays += 1;
                    if !world.occluded(&shadow) {
                        let value = beta * f * s.radiance * (ours * power(s.pdf, pdf) / s.pdf);
                        watch.light(Source::Object(s.object), Some(object), value);
                        radiance = radiance + value;
                    }
                }
            }
            if let Some((dir, sky)) =
                world.environment.sample(hit.p, ray.time, rng).filter(|s| s.1 > 0.0)
            {
                let (f, pdf) = material.eval(&hit, wo, dir, &l);
                let shadow = leave(&hit, dir, ray.time);
                if f != Spectrum::ZERO {
                    let e = world.environment.radiance(&shadow, &l);
                    if e != Spectrum::ZERO {
                        rays += 1;
                        if !world.occluded(&shadow) {
                            let value = beta * f * e * (power(sky, pdf) / sky);
                            watch.light(Source::Sky, Some(object), value);
                            radiance = radiance + value;
                        }
                    }
                }
            }
        }

        // Light paths see to matte surfaces.
        let glints = plain
            && !material.is_delta()
            && near.is_none()
            && (focuses || depth > 0 || limit.split.is_none())
            && world.has_glints();
        if glints && depth + 2 <= limit.max_depth {
            if let Some(g) = world.glint(&hit, object, wo, ray.time, &l, rng) {
                let (f, pdf) = material.eval(&hit, wo, g.shadows[0].dir, &l);
                if f != Spectrum::ZERO {
                    rays += 2;
                    if !world.occluded(&g.shadows[0]) && !world.occluded(&g.shadows[1]) {
                        watch.found(
                            g.mirror,
                            beta * f * g.value * (1.0 / g.pdf),
                            g.pdf * g.keep / (pdf * g.chance),
                        );
                        let value = beta * f * g.value * (power(g.pdf, pdf * g.chance) / g.pdf);
                        watch.glint(Source::Object(g.lamp), object, g.mirror, value);
                        radiance = radiance + value;
                    }
                }
            }
        }

        let Some(s) = material.sample(&hit, wo, &l, rng) else { break };
        // A mirror lobe on the first surface has nothing for them to connect.
        if depth == 0 && s.pdf.is_some() {
            seen = limit.split.and_then(|split| {
                if focuses {
                    split.seen(&hit, material, wo, s.dir, ray.time, &l)
                } else {
                    Some(0.0)
                }
            });
        }
        if depth > 0 && !focuses {
            seen = near.zip(s.pdf).map(|(n, pdf)| n.seen(&hit, s.dir, pdf));
        }
        via = route.then_some((hit, object, wo, s.pdf.is_none()));
        let through = s.dir.dot(hit.ng) * wo.dot(hit.ng) < 0.0;
        watch.bounce(Vertex {
            object,
            kind: match (through, s.pdf) {
                (true, _) => Bounce::Refract,
                (false, None) => Bounce::Mirror,
                (false, Some(_)) => Bounce::Reflect,
            },
        });
        left = Left::next(left, glints, (&hit, object), material, wo, s.dir, s.pdf, &l);
        plain &= s.pdf.is_none();
        clear = clear * s.weight;
        if guide.is_none() && s.pdf.is_some_and(|p| p < SHARP) {
            guide = Some(Guide {
                albedo: clear,
                normal: if hit.ns.dot(wo) < 0.0 { -hit.ns } else { hit.ns },
                depth: length,
            });
        }
        beta = beta * s.weight;
        if s.dispersive && !collapsed {
            beta = beta.hero_only();
            l = l.hero_only();
            collapsed = true;
        }
        if beta.max() <= 0.0 {
            break;
        }
        from = s.pdf.map(|pdf| (hit.p, pdf));

        if depth >= 3 {
            // Twice the throughput: light inside glass is carried at 1/n².
            let live = (2.0 * beta.max()).min(0.98);
            if rng.f64() >= live {
                break;
            }
            beta = beta * (1.0 / live);
        }
        ray = leave(&hit, s.dir, ray.time);
    }
    Traced { radiance, guide: guide.unwrap_or(Guide::NONE), rays }
}
