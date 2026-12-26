//! `trace::path`, many paths at a time.
//!
//! Paths walk in step. At every bounce all rays are traced, the paths are
//! sorted by what they hit, and each kind of surface shades its paths eight at
//! a time with vectors. Random numbers are the same ones, drawn in the same
//! order, so every path comes out as `trace::path` has it, to f32's last
//! digits. Shaders are asked eight places at a time (`shader::run::Eight`).
//! Lamps, skies and surfaces that have no vector version go through the same
//! scalar code as there, one path at a time.
//!
//! Directions, colours and densities are f32. Places stay f64, and so does
//! what a ray hits.

mod eye;
mod kernels;
mod lamps;
pub mod lanes;
mod sent;
mod single;

use eye::Eye;
use kernels::Kernel;
use lamps::Lamps;
use lanes::*;
use spectra::*;
use trace::caustics::Arrival;
use trace::render::{Batch, Crop, Sample, Shot, Taken, Tracer};
use trace::world::step;

/// Follows `size` paths at a time.
#[derive(Clone, Copy, Debug)]
pub struct Stream {
    pub size: usize,
}
impl Default for Stream {
    fn default() -> Self {
        Stream { size: 1024 }
    }
}

impl Tracer for Stream {
    fn prepare<'a>(&self, shot: Shot<'a>) -> Box<dyn Batch + 'a> {
        let world = shot.world;
        if world.has_media() {
            return Box::new(trace::render::Alone(shot));
        }
        let mut kernels = Vec::new();
        let mut known: Vec<(*const (), u32)> = Vec::new();
        let kinds = world
            .objects
            .iter()
            .map(|o| {
                // Objects that share a material share its kernel, and its batches;
                // so do those that share a shader and its numbers.
                let at = kernels::key(&o.material);
                if let Some(k) = known.iter().find(|k| k.0 == at) {
                    return k.1;
                }
                let k = Kernel::of(&*o.material).map_or(OTHER, |k| {
                    kernels.push((k, o.material.focuses()));
                    kernels.len() as u32 - 1
                });
                known.push((at, k));
                k
            })
            .collect();
        let sensor = &shot.s.sensor;
        let response = std::array::from_fn(|c| Curve::new(|nm| sensor.response(nm)[c]));
        let eye = std::array::from_fn(|c| Curve::new(|nm| CieXyz.response(nm)[c]));
        let eye_of = Eye::of(shot.camera);
        let senders = sent::Senders::of(&shot);
        Box::new(Follow {
            shot,
            senders,
            lens: eye_of,
            other: Eye::other(shot.camera),
            kinds,
            kernels,
            lamps: Lamps::of(world),
            response,
            eye,
            size: self.size.max(1),
        })
    }
}

/// A material without a kernel. Misses sort after it.
const OTHER: u32 = u32::MAX / 4;
const MISS: u32 = u32::MAX / 2;
const NOTHING: u32 = u32::MAX;
/// Lobes at least this sharp count as mirrors for the guides.
const SHARP: f32 = 60.0;

struct Follow<'a> {
    shot: Shot<'a>,
    lens: Option<Eye<'a>>,
    /// A lens from elsewhere, if that is what the camera has.
    other: Option<(&'a look::camera::Body, &'a dyn look::camera::Lens)>,
    senders: Option<sent::Senders<'a>>,
    /// Which kernel each object uses.
    kinds: Vec<u32>,
    /// With whether it focuses light.
    kernels: Vec<(Kernel<'a>, bool)>,
    lamps: Option<Lamps>,
    response: [Curve; 3],
    eye: [Curve; 3],
    size: usize,
}

type Column = Vec<f32>;
type Four = [Column; N_LAMBDA];

/// All paths of a batch, a column for every quantity.
struct Paths {
    beta: Four,
    l: Four,
    /** what the film goes by: the wavelengths it set out with */
    first: Four,
    radiance: Four,
    clear: Four,
    albedo: Four,
    normal: [Column; 3],
    /** below zero until the guides are set */
    depth: Column,
    length: Column,
    /// Density of the last bounce; below zero after a mirror's, or none.
    pdf: Column,
    /// As `seen` in `trace::path`, below zero for `None`.
    seen: Column,
    via: Vec<u32>,
    mirrored: Vec<bool>,
    via_hit: Vec<Option<(Hit, Vec3)>>,
    collapsed: Vec<bool>,
    /// As in `trace::path`.
    plain: Vec<bool>,
    left: Vec<Option<trace::glint::Left>>,
    throws: Vec<Throw>,
    rays: Vec<Ray>,
    from: Vec<Vec3>,
    hits: Vec<Hit>,
    objects: Vec<u32>,
    count: Vec<u32>,
}

impl Paths {
    fn new(n: usize) -> Paths {
        let zeros = || vec![0.0f32; n];
        let four = || std::array::from_fn(|_| zeros());
        let o = vec3(0.0, 0.0, 0.0);
        Paths {
            beta: four(),
            l: four(),
            first: four(),
            radiance: four(),
            clear: std::array::from_fn(|_| vec![1.0; n]),
            albedo: four(),
            normal: std::array::from_fn(|_| zeros()),
            depth: vec![-1.0; n],
            length: zeros(),
            pdf: vec![-1.0; n],
            seen: vec![-1.0; n],
            via: vec![NOTHING; n],
            mirrored: vec![false; n],
            via_hit: vec![None; n],
            collapsed: vec![false; n],
            plain: vec![true; n],
            left: vec![None; n],
            throws: vec![Throw::default(); n],
            rays: vec![Ray { origin: o, dir: o, t_max: 0.0, time: 0.0 }; n],
            from: vec![o; n],
            hits: vec![Hit { t: 0.0, p: o, ng: o, ns: o, uv: [0.0; 2], time: 0.0 }; n],
            objects: vec![NOTHING; n],
            count: vec![0; n],
        }
    }
}

/// Eight paths, some of which may be there only to fill up.
struct Eight {
    at: [usize; LANES],
    on: u32,
}
impl Eight {
    fn of(some: &[u32]) -> Eight {
        Eight {
            at: std::array::from_fn(|i| some[i.min(some.len() - 1)] as usize),
            on: (1u32 << some.len()) - 1,
        }
    }
    #[inline(always)]
    fn get(&self, c: &[f32]) -> F32 {
        F32::of(|i| c[self.at[i]])
    }
    #[inline(always)]
    fn put(&self, c: &mut [f32], v: F32, lanes: u32) {
        let v = v.store().0;
        for i in each(lanes) {
            c[self.at[i]] = v[i];
        }
    }
}
#[inline(always)]
fn each(mut bits: u32) -> impl Iterator<Item = usize> {
    std::iter::from_fn(move || {
        (bits != 0).then(|| {
            let i = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            i
        })
    })
}

/// Light on its way to a path, if nothing stands in between.
struct Shadow {
    path: u32,
    ray: Ray,
    value: [f32; N_LAMBDA],
}

impl Batch for Follow<'_> {
    fn size(&self) -> usize {
        self.size
    }
    fn take(&self, samples: &[Sample]) -> Vec<Taken> {
        let mut p = Paths::new(samples.len());
        let mut live = self.set_off(samples, &mut p);
        let (mut order, mut shadows) = (Vec::new(), Vec::new());
        let mut depth = 0;
        while !live.is_empty() {
            self.trace(&live, &mut p);
            self.sort(&live, &p, &mut order);
            live.clear();
            for group in order.chunk_by(|a, b| a.0 == b.0) {
                let (kind, alone) = (group[0].0 >> 1, group[0].0 & 1 == 1);
                let some: Vec<u32> = group.iter().map(|g| g.1).collect();
                if kind == MISS {
                    for e in some.chunks(LANES).map(Eight::of) {
                        self.miss(depth, &e, &mut p);
                    }
                    continue;
                }
                if kind >= OTHER {
                    some.iter().for_each(|&i| {
                        if self.single(depth, i, &mut p, &mut shadows) {
                            live.push(i)
                        }
                    });
                    continue;
                }
                for e in some.chunks(LANES).map(Eight::of) {
                    if alone {
                        self.shade::<1>(kind, depth, &e, &mut p, &mut shadows, &mut live)
                    } else {
                        self.shade::<4>(kind, depth, &e, &mut p, &mut shadows, &mut live)
                    }
                }
            }
            for s in shadows.drain(..) {
                if self.shot.world.occluded(&s.ray) {
                    continue;
                }
                for (r, v) in p.radiance.iter_mut().zip(s.value) {
                    r[s.path as usize] += v;
                }
            }
            depth += 1;
        }
        self.develop(&p)
    }
    fn sends(&self) -> bool {
        self.lens.is_some() && self.lamps.is_some() && self.senders.is_some()
    }
    fn arrivals(&self, crop: Crop, batch: u64, out: &mut Vec<Arrival>) -> u64 {
        let (Some(eye), Some(lamps), Some(to)) = (&self.lens, &self.lamps, &self.senders) else {
            return 0;
        };
        self.send(eye, lamps, to, crop, batch, out)
    }
}

impl Follow<'_> {
    fn trace(&self, live: &[u32], p: &mut Paths) {
        for &i in live {
            let i = i as usize;
            p.count[i] += 1;
            match self.shot.world.hit(&p.rays[i]) {
                Some((h, o)) => (p.hits[i], p.objects[i]) = (h, o),
                None => p.objects[i] = NOTHING,
            }
        }
    }

    /// What eight paths are on, each by itself: a kernel may serve several.
    fn matter(&self, e: &Eight, objects: &[u32]) -> kernels::Matter<'_> {
        e.at.map(|at| &*self.shot.world.objects[objects[at] as usize].material)
    }

    /// Paths by kernel, and within it those with one wavelength after the rest.
    fn sort(&self, live: &[u32], p: &Paths, order: &mut Vec<(u32, u32)>) {
        order.clear();
        order.extend(live.iter().map(|&i| {
            let o = p.objects[i as usize];
            let kind = if o == NOTHING { MISS } else { self.kinds[o as usize] };
            (kind << 1 | p.collapsed[i as usize] as u32, i)
        }));
        order.sort_unstable();
    }

    /// Film channels and guides from what the paths brought back.
    fn develop(&self, p: &Paths) -> Vec<Taken> {
        let n = p.count.len();
        let mut out = vec![Taken::default(); n];
        let all_of: Vec<u32> = (0..n as u32).collect();
        for e in all_of.chunks(LANES).map(Eight::of) {
            let (mut film, mut albedo) = ([all(0.0); 3], [all(0.0); 3]);
            for j in 0..N_LAMBDA {
                let nm = e.get(&p.first[j]);
                let w = Waves::of(nm);
                // One over the density of this wavelength, and over how many there are.
                let k = inverse_pdf(nm) * all(1.0 / N_LAMBDA as f32);
                let (r, a) = (e.get(&p.radiance[j]) * k, e.get(&p.albedo[j]) * k);
                for c in 0..3 {
                    film[c] = film[c] + r * self.response[c].at(&w);
                    albedo[c] = albedo[c] + a * self.eye[c].at(&w);
                }
            }
            let (film, albedo) = (film.map(|v| v.store().0), albedo.map(|v| v.store().0));
            for i in each(e.on) {
                let at = e.at[i];
                out[at] = Taken {
                    film: film.map(|v| v[i] as f64),
                    albedo: albedo.map(|v| v[i] as f64),
                    normal: std::array::from_fn(|c| p.normal[c][at] as f64),
                    depth: p.depth[at].max(0.0) as f64,
                    rays: p.count[at] as u64,
                };
            }
        }
        out
    }

    /// How bright the lamps are that eight paths aimed at; those that are dark there are let go.
    fn shine(
        &self,
        e: &Eight,
        p: &Paths,
        found: &mut [Option<(trace::world::LightSample, Ray)>; LANES],
    ) {
        let some = found.iter().enumerate().fold(0, |m, (i, f)| m | u32::from(f.is_some()) << i);
        let kinds = |i: usize| found[i].as_ref().map(|f| self.kinds[f.0.object as usize]);
        let Some(first) = each(some).next().and_then(kinds) else { return };
        // One shader's lamps at once; of several kinds each by itself.
        let together = match self.kernels.get(first as usize) {
            Some((Kernel::Shader(r), _)) if each(some).all(|i| kinds(i) == Some(first)) => Some(r),
            _ => None,
        };
        let light: [Spectrum; LANES] = if let Some(r) = together {
            let any = each(some).next().unwrap_or(0);
            let lamp = |i: usize| {
                &found[if some >> i & 1 == 1 { i } else { any }].as_ref().expect("a lamp").0
            };
            let v = kernels::glow(
                r,
                &std::array::from_fn(|i| {
                    &*self.shot.world.objects[lamp(i).object as usize].material
                }),
                std::array::from_fn(|i| &lamp(i).at),
                &std::array::from_fn(|i| -lamp(i).dir),
                &e.at.map(|at| p.waves(at)),
                some,
            );
            std::array::from_fn(|i| Spectrum(v.map(|v| v[i] as f64)))
        } else {
            std::array::from_fn(|i| {
                found[i].as_ref().map_or(Spectrum::ZERO, |(s, _)| {
                    self.shot.world.objects[s.object as usize].material.emitted(
                        &s.at,
                        -s.dir,
                        &p.waves(e.at[i]),
                    )
                })
            })
        };
        for (f, v) in found.iter_mut().zip(light) {
            if let Some((s, _)) = f {
                s.radiance = v * s.radiance;
            }
            if f.as_ref().is_some_and(|f| f.0.radiance == Spectrum::ZERO) {
                *f = None;
            }
        }
    }

    /// Everything that happens at one bounce to eight paths on one material.
    fn shade<const W: usize>(
        &self,
        kind: u32,
        depth: u32,
        e: &Eight,
        p: &mut Paths,
        shadows: &mut Vec<Shadow>,
        live: &mut Vec<u32>,
    ) {
        let (kernel, focuses) = &self.kernels[kind as usize];
        let (zero, one) = (all(0.0), all(1.0));
        let world = self.shot.world;
        for i in each(e.on) {
            p.length[e.at[i]] += p.hits[e.at[i]].t as f32;
        }
        let (of, hits) = (self.matter(e, &p.objects), e.at.map(|at| p.hits[at]));
        let hits = hits.each_ref();
        if let Kernel::Shader(r) = kernel {
            if r.glows() {
                let v = kernels::glow(
                    r,
                    &of,
                    hits,
                    &e.at.map(|at| -p.rays[at].dir),
                    &e.at.map(|at| p.waves(at)),
                    e.on,
                );
                for i in each(e.on) {
                    let at = e.at[i];
                    self.lit(
                        p,
                        at,
                        Spectrum(std::array::from_fn(|j| p.beta[j][at] as f64)),
                        Spectrum(v.map(|v| v[i] as f64)),
                    );
                }
            }
            if !r.scatters() {
                return;
            }
        }
        if depth >= self.shot.s.max_depth {
            return;
        }
        let wo = -V3::of(|i| p.rays[e.at[i]].dir);
        let there = kernel.there(&of, hits, || e.at.map(|at| p.waves(at)), e.on);
        let (ng, ns) = (V3::of(|i| hits[i].ng), there.facing(|i| hits[i].ns));
        let l: [Waves; W] = std::array::from_fn(|j| Waves::of(e.get(&p.l[j])));
        let mut beta: [F32; W] = std::array::from_fn(|j| e.get(&p.beta[j]));
        let mut dice = Dice::of(|i| p.throws[e.at[i]]);

        let stand = Stand::on(wo, ng, ns);
        let Stand { basis, outside, g, h, .. } = stand;
        let o = basis.local(wo);
        let mut on = M32::from_bits(e.on) & zero.lt(g.abs());
        let agree = |w: V3, i: V3| stand.agree(w, i);
        let near = self.shot.near.filter(|_| depth > 0 && !focuses);
        let gathers = |p: &Paths, at: usize| near.is_some_and(|n| n.takes(p.objects[at]));
        if near.is_some() {
            for i in each(on.bits()) {
                if !gathers(p, e.at[i]) {
                    continue;
                }
                let v = self.near(p, e.at[i], depth);
                for j in 0..N_LAMBDA {
                    p.radiance[j][e.at[i]] += (v.0[j] * p.beta[j][e.at[i]] as f64) as f32;
                }
            }
        }
        let route = depth > 0 && *focuses;

        if !kernel.is_delta() {
            let nowhere = (NOTHING, vec3(0.0, 0.0, 0.0), vec3(0.0, 0.0, 1.0));
            let mut light = |w: V3,
                             pdf: F32,
                             lamp: &dyn Fn(usize) -> (u32, Vec3, Vec3),
                             rgb: [F32; W],
                             way: &dyn Fn(usize, &Hit, Vec3, f64) -> Ray,
                             ok: M32,
                             p: &mut Paths| {
                let i = basis.local(w);
                let ok = ok & on & zero.lt(i.z) & agree(w, i);
                if !ok.any() {
                    return;
                }
                let (f, mine) = kernel.eval(&there, o, i, &l, ok);
                let k = power(pdf, mine) / pdf;
                let value: [[f32; LANES]; W] =
                    std::array::from_fn(|j| (beta[j] * f[j] * rgb[j] * k).store().0);
                let dir = w.store();
                for i in each(ok.bits()) {
                    let at = e.at[i];
                    let v: [f32; W] = std::array::from_fn(|j| value[j][i]);
                    if !v.iter().any(|v| *v > 0.0) {
                        continue;
                    }
                    let ours = if route { self.ours(p, at, lamp(i)) as f32 } else { 1.0 };
                    if !(ours > 0.0) {
                        continue;
                    }
                    p.count[at] += 1;
                    let ray = way(i, &p.hits[at], dir[i], p.rays[at].time);
                    shadows.push(Shadow {
                        path: at as u32,
                        ray,
                        value: std::array::from_fn(|j| if j < W { v[j] * ours } else { 0.0 }),
                    });
                }
            };
            match &self.lamps {
                Some(lamps) if lamps.is_empty() => {}
                Some(lamps) => {
                    let from: [Vec3; LANES] = std::array::from_fn(|i| p.hits[e.at[i]].p);
                    let aim = lamps.aim(&from, &mut dice);
                    let rgb = l.each_ref().map(|l| lamps.light(&aim, l));
                    let to = |i: usize, hit: &Hit, dir: Vec3, time: f64| {
                        // In full precision, so that it ends just short of the lamp.
                        let origin = leave(hit, dir, time).origin;
                        let way = lamps.point(&aim, i) - origin;
                        let length = way.length();
                        Ray {
                            origin,
                            dir: way / length,
                            t_max: length * (1.0 - 1e-9) - step(hit.p),
                            time,
                        }
                    };
                    light(
                        aim.dir,
                        aim.pdf,
                        &|i| (aim.lamp[i], lamps.point(&aim, i), lamps.normal(&aim, i)),
                        rgb,
                        &to,
                        aim.ok,
                        p,
                    );
                }
                None => {
                    let mut throws = dice.store();
                    let mut found: [_; LANES] = std::array::from_fn(|i| {
                        let mut rng = throws[i].rng();
                        let s = world.aim_light(&p.hits[e.at[i]], p.rays[e.at[i]].time, &mut rng);
                        throws[i] = Throw::of(&rng);
                        s
                    });
                    self.shine(e, p, &mut found);
                    dice = Dice::of(|i| throws[i]);
                    let some = found
                        .iter()
                        .enumerate()
                        .fold(0, |m, (i, f)| m | u32::from(f.is_some()) << i);
                    light(
                        V3::of(|i| found[i].as_ref().map_or(vec3(0.0, 0.0, 1.0), |f| f.0.dir)),
                        F32::of(|i| found[i].as_ref().map_or(1.0, |f| f.0.pdf as f32)),
                        &|i| {
                            found[i].as_ref().map_or(nowhere, |f| (f.0.object, f.0.at.p, f.0.at.ng))
                        },
                        std::array::from_fn(|j| {
                            F32::of(|i| found[i].as_ref().map_or(0.0, |f| f.0.radiance[j] as f32))
                        }),
                        &|i, hit, dir, time| {
                            found[i].as_ref().map_or(leave(hit, dir, time), |f| f.1)
                        },
                        M32::from_bits(some),
                        p,
                    );
                }
            }
            if world.environment.samples() {
                let mut throws = dice.store();
                let aims: [Option<(Vec3, f64)>; LANES] = std::array::from_fn(|i| {
                    let mut rng = throws[i].rng();
                    let s = world
                        .environment
                        .sample(p.hits[e.at[i]].p, p.rays[e.at[i]].time, &mut rng)
                        .filter(|s| s.1 > 0.0);
                    throws[i] = Throw::of(&rng);
                    s
                });
                let some =
                    aims.iter().enumerate().fold(0, |m, (i, s)| m | u32::from(s.is_some()) << i);
                let to = std::array::from_fn(|i| {
                    leave(
                        &p.hits[e.at[i]],
                        aims[i].map_or(vec3(0.0, 0.0, 1.0), |s| s.0),
                        p.rays[e.at[i]].time,
                    )
                });
                let sky = world.environment.radiances(&to, &e.at.map(|at| p.waves(at)), some);
                let found: [_; LANES] =
                    std::array::from_fn(|i| aims[i].map(|(dir, pdf)| (dir, pdf, sky[i])));
                dice = Dice::of(|i| throws[i]);
                let some =
                    found.iter().enumerate().fold(0, |m, (i, f)| m | u32::from(f.is_some()) << i);
                light(
                    V3::of(|i| found[i].map_or(vec3(0.0, 0.0, 1.0), |f| f.0)),
                    F32::of(|i| found[i].map_or(1.0, |f| f.1 as f32)),
                    &|_| nowhere,
                    std::array::from_fn(|j| F32::of(|i| found[i].map_or(0.0, |f| f.2[j] as f32))),
                    &|i, hit, dir, time| {
                        trace::world::leave(hit, found[i].map_or(dir, |f| f.0), time)
                    },
                    M32::from_bits(some),
                    p,
                );
            }
        }

        let mut glints = 0u32;
        if !kernel.is_delta() && world.has_glints() {
            for i in each(on.bits()) {
                glints |=
                    u32::from(self.glints(p, e.at[i], depth, *focuses, gathers(p, e.at[i]))) << i;
            }
            if glints != 0 {
                let mut throws = dice.store();
                let beta: [[f32; LANES]; W] = std::array::from_fn(|j| beta[j].store().0);
                for i in each(glints) {
                    let mut rng = throws[i].rng();
                    self.glint(
                        p,
                        e.at[i],
                        depth,
                        Spectrum(std::array::from_fn(
                            |j| if j < W { beta[j][i] as f64 } else { 0.0 },
                        )),
                        &mut rng,
                        shadows,
                    );
                    throws[i] = Throw::of(&rng);
                }
                dice = Dice::of(|i| throws[i]);
            }
        }

        let d = kernel.draw(&there, o, outside, &l, &mut dice, on);
        let w = basis.world(d.i);
        on = on & d.ok & agree(w, d.i);
        let mirror = d.pdf.lt(zero);
        let dir = w.store();
        let pdf = d.pdf.store().0;

        for i in each(on.bits()) {
            let at = e.at[i];
            if depth == 0 {
                p.seen[at] = if mirror.bits() >> i & 1 == 1 {
                    -1.0
                } else {
                    self.seen(p, at, *focuses, dir[i])
                };
            } else if !focuses {
                p.seen[at] = match near.filter(|_| gathers(p, at) && mirror.bits() >> i & 1 == 0) {
                    Some(n) => n.seen(&p.hits[at], dir[i], pdf[i] as f64) as f32,
                    None => -1.0,
                };
            }
            if world.has_glints() {
                self.left(
                    p,
                    at,
                    glints >> i & 1 == 1,
                    dir[i],
                    (mirror.bits() >> i & 1 == 0).then_some(pdf[i] as f64),
                );
            }
            p.via[at] = if route { p.objects[at] } else { NOTHING };
            p.mirrored[at] = mirror.bits() >> i & 1 == 1;
            if route && p.seen[at] > 0.0 {
                p.via_hit[at] = Some((p.hits[at], -p.rays[at].dir));
            }
        }

        let clear: [F32; N_LAMBDA] =
            std::array::from_fn(|j| e.get(&p.clear[j]) * d.weight[j.min(W - 1)]);
        for j in 0..N_LAMBDA {
            e.put(&mut p.clear[j], clear[j], on.bits());
        }
        let guide = on & !mirror & d.pdf.lt(all(SHARP)) & e.get(&p.depth).lt(zero);
        if guide.any() {
            for j in 0..N_LAMBDA {
                e.put(&mut p.albedo[j], clear[j], guide.bits());
            }
            let n = ns.flip(h);
            for (c, v) in p.normal.iter_mut().zip([n.x, n.y, n.z]) {
                e.put(c, v, guide.bits());
            }
            let length = e.get(&p.length);
            e.put(&mut p.depth, length, guide.bits());
        }

        for j in 0..W {
            beta[j] = beta[j] * d.weight[j];
        }
        let alone = if W > 1 { on & d.split } else { M32::from_bits(0) };
        if alone.any() {
            beta[0] = alone.pick(beta[0] * all(N_LAMBDA as f32), beta[0]);
            for b in &mut beta[1..] {
                *b = alone.pick(zero, *b);
            }
        }
        let most = beta.iter().fold(zero, |m, b| m.max(*b));
        on = on & zero.lt(most);
        if depth >= 3 {
            // Twice the throughput: light inside glass is carried at 1/n².
            let keep = (all(2.0) * most).min(all(0.98));
            on = on & dice.one().lt(keep);
            let k = one / keep;
            for b in &mut beta {
                *b = *b * k;
            }
        }
        for j in 0..W {
            e.put(&mut p.beta[j], beta[j], on.bits());
        }
        e.put(&mut p.pdf, d.pdf, on.bits());
        let throws = dice.store();
        for i in each(on.bits()) {
            let at = e.at[i];
            if alone.bits() >> i & 1 == 1 {
                p.collapsed[at] = true;
                for j in 1..N_LAMBDA {
                    p.l[j][at] = p.l[0][at];
                }
            }
            p.throws[at] = throws[i];
            p.from[at] = p.hits[at].p;
            p.rays[at] = leave(&p.hits[at], dir[i], p.rays[at].time);
            live.push(at as u32);
        }
    }
}

impl Paths {
    /// Leaves a path nothing but its hero wavelength.
    fn collapse(&mut self, i: usize) {
        self.beta[0][i] *= N_LAMBDA as f32;
        for j in 1..N_LAMBDA {
            self.beta[j][i] = 0.0;
            self.l[j][i] = self.l[0][i];
        }
        self.collapsed[i] = true;
    }
    fn waves(&self, i: usize) -> Wavelengths {
        Wavelengths(std::array::from_fn(|j| self.l[j][i] as f64))
    }
}

/// `trace::world::leave` for a direction from f32, given its missing digits of
/// length first: shapes count on it being 1.
fn leave(hit: &Hit, dir: Vec3, time: f64) -> Ray {
    let dir = dir * (1.5 - 0.5 * dir.dot(dir));
    Ray {
        origin: hit.p + hit.ng * step(hit.p).copysign(dir.dot(hit.ng)),
        dir,
        t_max: f64::INFINITY,
        time,
    }
}

/// The local frame of a surface, on the side that `wo` is on.
#[derive(Clone, Copy)]
struct Stand {
    basis: Basis,
    side: V3,
    outside: M32,
    /** wo·ng */
    g: F32,
    /** wo·ns */
    h: F32,
}
impl Stand {
    #[inline(always)]
    fn on(wo: V3, ng: V3, ns: V3) -> Stand {
        let (g, h) = (wo.dot(ng), wo.dot(ns));
        // Where the shading normal faces away, fall back to the true one.
        let n = V3::pick(all(0.0).lt(g * h), ns, ng).flip(g);
        Stand { basis: Basis::around(n), side: ng.flip(g), outside: all(0.0).lt(g), g, h }
    }
    /// Shading and true geometry must agree about the side of a direction.
    #[inline(always)]
    fn agree(&self, w: V3, i: V3) -> M32 {
        all(0.0).lt(w.dot(self.side) * i.z)
    }
}

/// Power heuristic.
#[inline(always)]
fn power(a: F32, b: F32) -> F32 {
    let r = b / a;
    all(1.0) / (all(1.0) + r * r)
}

/// `1 / Wavelengths::pdf`, whose cosh² is a power series here.
#[inline(always)]
fn inverse_pdf(nm: F32) -> F32 {
    let y = (nm - all(538.0)) * all(2.0 * 0.0072);
    let y2 = y * y;
    // cosh y, to y¹⁸.
    let cosh = [306.0, 240.0, 182.0, 132.0, 90.0, 56.0, 30.0, 12.0, 2.0]
        .into_iter()
        .fold(all(1.0), |s, d| all(1.0) + s * y2 * all(1.0 / d));
    (all(0.5) + all(0.5) * cosh) * all(1.0 / 0.0039398042)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn densities_of_wavelengths_agree() {
        for i in 0..470 {
            let nm = 360.0 + i as f64;
            let got = inverse_pdf(all(nm as f32)).store().0[0] as f64 * Wavelengths::pdf(nm);
            assert!((got - 1.0).abs() < 2e-6, "{nm} nm: {got}");
        }
    }
}
