//! Everything a ray can meet, and which of it glows.

use crate::{
    glow,
    pick::{Picks, FEW},
    reach::{End, Reach},
    through::Media,
    tree::Tree,
};
use spectra::*;
use std::sync::Arc;

#[derive(Clone)]
pub struct Object {
    pub shape: Arc<dyn Shape>,
    pub material: Arc<dyn Material>,
}

#[derive(Clone)]
pub struct World {
    pub objects: Vec<Object>,
    pub environment: Arc<dyn Environment>,
    tree: Arc<Tree>,
    lights: Vec<Light>,
    /// Polished things that throw light around, aimed at from the lamps.
    /// `brightness` is 1 for all.
    casters: Vec<Light>,
    /// Perfectly polished things that `glint` can search.
    pub(crate) mirrors: Vec<crate::glint::Mirror>,
    /// Trees over `lights` and `casters`, where there are many.
    many: [Option<Picks>; 2],
    /// Which of many lamps light a place.
    reach: Option<Reach>,
    /// Where each object is in `lights` and `casters`, plus one.
    places: Vec<[u32; 2]>,
    /// `share` of all lamps up to each that can start light paths.
    starts: Vec<f64>,
    bright: glow::Map,
    /// Where light doesn't go straight between surfaces.
    pub(crate) media: Option<Arc<Media>>,
}

/// Something worth aiming at, with a ball around it.
#[derive(Clone)]
pub struct Light {
    pub object: u32,
    pub center: Vec3,
    pub radius2: f64,
    pub brightness: f64,
    /** can start light paths */
    pub starts: bool,
    /** m², roughly; 1 where unknown */
    pub area: f64,
    /** where it is in the map of bright places, if it is not even */
    pub spot: Option<glow::Spot>,
}

/// A direction towards a light, and what arrives from it.
pub struct LightSample {
    pub dir: Vec3,
    pub pdf: f64,
    pub radiance: Spectrum,
    pub object: u32,
    /** the point on it */
    pub at: Hit,
}

/// How far to step off a surface: far above rounding at p, far below detail.
pub fn step(p: Vec3) -> f64 {
    1e-9 * (1.0 + p.abs().to_array().into_iter().fold(0.0, f64::max))
}

/// A ray that leaves the surface at `hit` on the side `dir` points to.
pub fn leave(hit: &Hit, dir: Vec3, time: f64) -> Ray {
    let origin = hit.p + hit.ng * step(hit.p).copysign(dir.dot(hit.ng));
    Ray { origin, dir, t_max: f64::INFINITY, time }
}

impl World {
    pub fn new(objects: Vec<Object>, environment: Arc<dyn Environment>) -> World {
        let bounds: Vec<Option<Aabb>> = objects.iter().map(|o| o.shape.bounds()).collect();
        let tree = Tree::without(objects.iter().map(|o| &o.shape), |i| objects[i].material.open());
        let points = |o: &Object| o.shape.sample_point(0.0, &mut Rng::new(0, 0, 0, 0)).is_some();
        let ball = |i: usize| {
            bounds[i].map(|b| {
                let half = (b.max - b.min) * 0.5;
                (b.center(), half.dot(half))
            })
        };
        let lights = objects
            .iter()
            .enumerate()
            .filter(|(_, o)| {
                !o.material.open()
                    && o.material.emits()
                    && o.material.aimed()
                    && o.shape.can_sample()
            })
            .filter_map(|(i, o)| {
                let (center, radius2) = ball(i)?;
                let brightness = brightness(o, center, radius2.sqrt())?;
                let starts = points(o);
                Some(Light {
                    object: i as u32,
                    center,
                    radius2,
                    brightness,
                    starts,
                    area: area(o),
                    spot: None,
                })
            })
            .collect();
        let casters = objects
            .iter()
            .enumerate()
            .filter(|(_, o)| !o.material.open() && o.material.focuses() && points(o))
            .filter_map(|(i, o)| {
                ball(i).map(|(center, radius2)| Light {
                    object: i as u32,
                    center,
                    radius2,
                    brightness: 1.0,
                    starts: false,
                    area: area(o),
                    spot: None,
                })
            })
            .collect();
        World::with(objects, environment, tree, lights, casters)
    }

    fn with(
        objects: Vec<Object>,
        environment: Arc<dyn Environment>,
        tree: Tree,
        lights: Vec<Light>,
        casters: Vec<Light>,
    ) -> World {
        let (mirrors, media) = (World::find_mirrors(&objects), Media::of(&objects).map(Arc::new));
        let mut places = vec![[0; 2]; objects.len()];
        for (which, of) in [&lights, &casters].into_iter().enumerate() {
            for (k, l) in of.iter().enumerate() {
                places[l.object as usize][which] = k as u32 + 1;
            }
        }
        let many = [&lights, &casters]
            .map(|of| Picks::of(of.iter().map(|l| (l.center, l.radius2, l.brightness))));
        let mut upto = 0.0;
        let starts = lights
            .iter()
            .map(|l| {
                if l.starts {
                    upto += share(l);
                }
                upto
            })
            .collect();
        let mut world = World {
            objects,
            environment,
            tree: Arc::new(tree),
            lights,
            casters,
            mirrors,
            many,
            reach: None,
            places,
            starts,
            bright: glow::Map::default(),
            media,
        };
        world.reach = world.many[0].is_some().then(|| world.find_reach()).flatten();
        world
    }

    /// Whether light is turned or lost between surfaces: `through` then follows
    /// it, instead of `path`.
    pub fn has_media(&self) -> bool {
        self.media.is_some()
    }

    /// The same, but many lamps are picked by brightness and distance alone: to compare with.
    #[doc(hidden)]
    pub fn without_reach(mut self) -> World {
        self.reach = None;
        self
    }

    /// Rays from every lamp, to see what they meet.
    fn find_reach(&self) -> Option<Reach> {
        let power: Vec<f64> = self.lights.iter().map(share).collect();
        let rays = Reach::rays(&power);
        let ends = host::map(self.lights.len(), |k| {
            let o = &self.objects[self.lights[k].object as usize];
            (0..rays[k] as u32)
                .filter_map(|i| {
                    let mut rng = Rng::stratified(0x62, k as u32, 1, i);
                    let (h, _) = o.shape.sample_point(0.0, &mut rng)?;
                    let [a, b] = rng.pair();
                    let ((s, t), r, turn) = (h.ng.tangents(), a.sqrt(), std::f64::consts::TAU * b);
                    let out = s * (r * turn.cos()) + t * (r * turn.sin()) + h.ng * (1.0 - a).sqrt();
                    let h = self.hit(&leave(&h, out, 0.0))?.0;
                    Some(End::new(h.p, if h.ng.dot(out) > 0.0 { -h.ng } else { h.ng }, k as u32))
                })
                .collect::<Vec<_>>()
        });
        Reach::of(
            ends.into_iter().flatten(),
            &power.iter().zip(&rays).map(|(p, n)| p / *n as f64).collect::<Vec<_>>(),
            &|k, p| weight(&self.lights[k], p),
            &|k| self.lights[k].center,
        )
    }

    fn light(&self, object: u32) -> Option<usize> {
        self.places.get(object as usize)?[0].checked_sub(1).map(|k| k as usize)
    }
    fn caster(&self, object: u32) -> Option<usize> {
        self.places.get(object as usize)?[1].checked_sub(1).map(|k| k as usize)
    }

    pub(crate) fn light_of(&self, object: u32) -> Option<&Light> {
        self.light(object).map(|k| &self.lights[k])
    }
    pub fn lights(&self) -> &[Light] {
        &self.lights
    }
    /// Looks once where lamps are bright, as they are at `time`: at each as often as
    /// `looks` says for its number, for lamps that may be far from even.
    pub fn map_lamps(&mut self, time: f64, looks: impl Fn(u32) -> u32) {
        let mut seen = glow::Looks::default();
        for light in &mut self.lights {
            let o = &self.objects[light.object as usize];
            let at: Vec<(Vec3, f64)> = (0..looks(light.object))
                .filter_map(|i| {
                    let mut rng = Rng::stratified(0x61, 0, 1, i);
                    let (h, _) = o.shape.sample_point(time, &mut rng)?;
                    let [a, b] = rng.pair();
                    let ((s, t), r, turn) = (h.ng.tangents(), a.sqrt(), std::f64::consts::TAU * b);
                    let out = s * (r * turn.cos()) + t * (r * turn.sin()) + h.ng * (1.0 - a).sqrt();
                    Some((h.p, o.material.emitted(&h, out, &Wavelengths::sample(rng.f64())).mean()))
                })
                .collect();
            light.spot = o
                .shape
                .bounds()
                .filter(|_| !at.is_empty())
                .and_then(|b| seen.add(b.min, light.area, &at));
        }
        self.bright = seen.map();
    }
    /// What `start_light` aims at.
    pub fn casters(&self) -> &[Light] {
        &self.casters
    }
    pub fn light_count(&self) -> usize {
        self.lights.len()
    }

    pub fn hit(&self, ray: &Ray) -> Option<(Hit, u32)> {
        self.tree.hit(ray)
    }

    pub fn occluded(&self, ray: &Ray) -> bool {
        self.tree.occluded(ray)
    }

    /// One light, picked by `weight`, and a direction towards it. Visibility is
    /// the caller's to check, up to `t_max` on the returned ray.
    pub fn sample_light(
        &self,
        at: &Hit,
        time: f64,
        l: &Wavelengths,
        rng: &mut Rng,
    ) -> Option<(LightSample, Ray)> {
        let (mut s, ray) = self.aim_light(at, time, rng)?;
        s.radiance =
            self.objects[s.object as usize].material.emitted(&s.at, -s.dir, l) * s.radiance;
        (s.radiance != Spectrum::ZERO).then_some((s, ray))
    }
    /// `sample_light` without asking the lamp how bright it is, for those who
    /// ask several at a time: `radiance` is what its light is to be multiplied by.
    pub fn aim_light(&self, at: &Hit, time: f64, rng: &mut Rng) -> Option<(LightSample, Ray)> {
        let (light, chance) = self.pick_light(at.p, rng.f64())?;
        let object = &self.objects[light.object as usize];
        let one = |rng: &mut Rng| {
            let (dir, pdf) = object.shape.sample(at.p, time, rng)?;
            let ray = leave(at, dir, time);
            let h = object.shape.hit(&ray)?;
            Some(((dir, pdf, ray, h), h.p))
        };
        let ((dir, pdf, ray, h), more) = match &light.spot {
            Some(s) => self.bright.choose(s, rng, one)?,
            None => (one(rng)?.0, 1.0),
        };
        let ray = Ray { t_max: h.t * (1.0 - 1e-9) - step(h.p), ..ray };
        let pdf = pdf * chance.0 / chance.1;
        (pdf > 0.0).then_some((
            LightSample { dir, pdf, radiance: Spectrum::ONE * more, object: light.object, at: h },
            ray,
        ))
    }

    /// One light as `sample_light` picks it, with how likely that was.
    pub(crate) fn choose_light(&self, from: Vec3, u: f64) -> Option<(u32, f64)> {
        self.pick_light(from, u).map(|(l, c)| (l.object, c.0 / c.1))
    }
    fn pick_light(&self, p: Vec3, u: f64) -> Option<(&Light, (f64, f64))> {
        if let (Some(r), Some(other)) = (&self.reach, &self.many[0]) {
            let (k, c) = r.pick(p, u, other, &|k, p| weight(&self.lights[k], p));
            return Some((&self.lights[k], (c, 1.0)));
        }
        pick(&self.lights, &self.many[0], p, u)
    }
    /// The chance that it gives the `k`th.
    fn chance_of(&self, k: usize, p: Vec3) -> (f64, f64) {
        if let (Some(r), Some(other)) = (&self.reach, &self.many[0]) {
            return (r.chance(k, p, other, &|k, p| weight(&self.lights[k], p)), 1.0);
        }
        chance(&self.lights, &self.many[0], k, p)
    }
    pub(crate) fn light_chance(&self, object: u32, from: Vec3) -> f64 {
        let Some(light) = self.light(object) else { return 0.0 };
        let c = self.chance_of(light, from);
        c.0 / c.1
    }

    /// Density with which `sample_light` at `from` picks `dir` for `object`.
    pub fn light_pdf(&self, object: u32, from: Vec3, dir: Vec3, time: f64) -> f64 {
        let Some(light) = self.light(object) else { return 0.0 };
        let c = self.chance_of(light, from);
        self.objects[object as usize].shape.pdf(from, dir, time) * c.0 / c.1
    }
}

/// Light on its way from a point on a lamp to a point on `caster`. It counts
/// only if that point, `distance` away, is the first thing it meets.
pub struct LightPath {
    pub ray: Ray,
    pub power: Spectrum,
    /** its number, the point, its normal */
    pub lamp: (u32, Vec3, Vec3),
    pub caster: u32,
    pub distance: f64,
}

/// Light paths for caustics: from a lamp, aimed at something polished.
impl World {
    pub fn casts_caustics(&self) -> bool {
        !self.casters.is_empty() && self.lights.iter().any(|l| l.starts)
    }

    /// Whether `start_light` finds light that goes from `lamp` straight to
    /// `caster`, so that camera paths can leave it out.
    pub fn is_traced(&self, lamp: u32, caster: u32) -> bool {
        self.light(lamp).is_some_and(|l| self.lights[l].starts) && self.caster(caster).is_some()
    }

    /// Rough density, per étendue, with which `start_light` picks this pair of
    /// points. A function of the points alone, for weighing it against others.
    pub fn start_density(&self, lamp: (u32, Vec3, Vec3), caster: u32, p: Vec3, n: Vec3) -> f64 {
        let (Some(a), Some(k)) = (self.light(lamp.0), self.caster(caster)) else { return 0.0 };
        let (a, b, total) =
            (&self.lights[a], &self.casters[k], self.starts.last().copied().unwrap_or(0.0));
        let aim = chance(&self.casters, &self.many[1], k, lamp.1);
        let way = p - lamp.1;
        let d2 = way.dot(way);
        // Each cosine is over the distance, so its square comes out twice.
        let between = (way.dot(lamp.2) * way.dot(n)).abs() / (d2 * d2);
        share(a) / total / a.area * aim.0 / aim.1 / b.area / between
    }

    pub fn start_light(&self, time: f64, l: &Wavelengths, rng: &mut Rng) -> Option<LightPath> {
        let total = self.starts.last().copied()?;
        let u = rng.f64() * total;
        let lamp = if self.lights.len() > FEW {
            self.lights.get(self.starts.partition_point(|s| *s <= u))?
        } else {
            let (mut u, lamps) = (u, || self.lights.iter().filter(|l| l.starts));
            lamps()
                .find(|x| {
                    u -= share(x);
                    u < 0.0
                })
                .or(lamps().last())?
        };
        let object = &self.objects[lamp.object as usize];
        let one = |rng: &mut Rng| object.shape.sample_point(time, rng).map(|s| (s, s.0.p));
        let ((at, area_pdf), more) = match &lamp.spot {
            Some(s) => self.bright.choose(s, rng, one)?,
            None => (one(rng)?.0, 1.0),
        };
        let (caster, aim) = pick(&self.casters, &self.many[1], at.p, rng.f64())?;
        let (to, target_pdf) =
            self.objects[caster.object as usize].shape.sample_point(time, rng)?;
        let way = to.p - at.p;
        let d2 = way.dot(way);
        let distance = d2.sqrt();
        let dir = way / distance;
        let e = object.material.emitted(&at, dir, l);
        let e = if lamp.spot.is_some() { e * more } else { e };
        let pdf = area_pdf * target_pdf * aim.0 / aim.1 * share(lamp) / total;
        let between = (dir.dot(at.ng) * dir.dot(to.ng)).abs() / d2;
        (e != Spectrum::ZERO && between > 0.0).then(|| LightPath {
            ray: leave(&at, dir, time),
            power: e * (between / pdf),
            lamp: (lamp.object, at.p, at.ng),
            caster: caster.object,
            distance,
        })
    }
}

/// Rough share of light from each lamp at `p`: brightness times the solid
/// angle of its bounding ball. Only noise depends on it, never the mean.
fn weight(light: &Light, p: Vec3) -> f64 {
    let d = light.center - p;
    light.brightness * light.radius2 / d.dot(d).max(light.radius2)
}
/// How much of the light paths a lamp gets.
fn share(l: &Light) -> f64 {
    l.brightness * l.radius2
}

/// One of them by `weight` at `p`, with its chance as so much out of so much.
fn pick<'a>(
    of: &'a [Light],
    many: &Option<Picks>,
    p: Vec3,
    u: f64,
) -> Option<(&'a Light, (f64, f64))> {
    if let Some(m) = many {
        let (k, c) = m.pick(p, u);
        return Some((&of[k], (c, 1.0)));
    }
    let total: f64 = of.iter().map(|x| weight(x, p)).sum();
    if !(total > 0.0) {
        return None;
    }
    let mut u = u * total;
    let one = of
        .iter()
        .find(|x| {
            u -= weight(x, p);
            u < 0.0
        })
        .or(of.last())?;
    Some((one, (weight(one, p), total)))
}
/// The chance that `pick` gives the `k`th.
fn chance(of: &[Light], many: &Option<Picks>, k: usize, p: Vec3) -> (f64, f64) {
    if let Some(m) = many {
        return (m.chance(k, p), 1.0);
    }
    (weight(&of[k], p), of.iter().map(|x| weight(x, p)).sum())
}

fn area(o: &Object) -> f64 {
    const N: u32 = 64;
    let sum: f64 = (0..N)
        .filter_map(|i| o.shape.sample_point(0.0, &mut Rng::stratified(0, 0, 1, i)))
        .map(|(_, pdf)| 1.0 / pdf)
        .sum();
    if sum > 0.0 {
        sum / N as f64
    } else {
        1.0
    }
}

/// Mean radiance seen from random points around a light. `None` if it is dark.
fn brightness(o: &Object, center: Vec3, radius: f64) -> Option<f64> {
    const N: u32 = 64;
    let mut sum = 0.0;
    for i in 0..N {
        let mut rng = Rng::stratified(0, 0, 0, i);
        let [u, v] = rng.pair();
        let (z, phi) = (1.0 - 2.0 * u, std::f64::consts::TAU * v);
        let r = (1.0 - z * z).max(0.0).sqrt();
        let from = center + vec3(r * phi.cos(), r * phi.sin(), z) * (radius * 3.0);
        let l = Wavelengths::sample(rng.f64());
        if let Some((dir, _)) = o.shape.sample(from, 0.0, &mut rng) {
            if let Some(h) =
                o.shape.hit(&Ray { origin: from, dir, t_max: f64::INFINITY, time: 0.0 })
            {
                sum += o.material.emitted(&h, -dir, &l).mean();
            }
        }
    }
    (sum > 0.0).then_some(sum / N as f64)
}
