//! Small, slow, obviously right pieces: the scenes with exact answers, and a
//! brute-force path tracer (no light sampling, no shortcuts) as an oracle.
use crate::{geom::*, material::fresnel, par};
use spectra::*;
use std::f64::consts::PI;

pub struct Lambert(pub f64);
impl Material for Lambert {
    fn sample(&self, h: &Hit, wo: Vec3, _: &Wavelengths, rng: &mut Rng) -> Option<Scatter> {
        if wo.dot(h.ns) <= 0.0 {
            return None;
        }
        let l = cosine(rng.pair());
        (l.z > 0.0).then(|| Scatter {
            dir: Onb::new(h.ns).world(l),
            weight: Spectrum::ONE * self.0,
            pdf: Some(l.z / PI),
            dispersive: false,
        })
    }
    fn eval(&self, h: &Hit, wo: Vec3, wi: Vec3, _: &Wavelengths) -> (Spectrum, f64) {
        let c = wi.dot(h.ns);
        if c <= 0.0 || wo.dot(h.ns) <= 0.0 {
            return (Spectrum::ZERO, 0.0);
        }
        (Spectrum::ONE * (self.0 * c / PI), c / PI)
    }
}

/// Emits `e` from its outer side; also reflects like `Lambert(rho)`.
pub struct Glow {
    pub e: f64,
    pub rho: f64,
    pub inward: bool,
}
impl Glow {
    fn face(&self, h: &Hit) -> Hit {
        if self.inward {
            Hit { ns: -h.ns, ng: -h.ng, ..*h }
        } else {
            *h
        }
    }
}
impl Material for Glow {
    fn sample(&self, h: &Hit, wo: Vec3, l: &Wavelengths, r: &mut Rng) -> Option<Scatter> {
        Lambert(self.rho).sample(&self.face(h), wo, l, r)
    }
    fn eval(&self, h: &Hit, wo: Vec3, wi: Vec3, l: &Wavelengths) -> (Spectrum, f64) {
        Lambert(self.rho).eval(&self.face(h), wo, wi, l)
    }
    fn emits(&self) -> bool {
        self.e > 0.0
    }
    fn emitted(&self, h: &Hit, wo: Vec3, _: &Wavelengths) -> Spectrum {
        if wo.dot(self.face(h).ng) > 0.0 {
            Spectrum::ONE * self.e
        } else {
            Spectrum::ZERO
        }
    }
}

/// n(λ) = a + b/λ² with λ in µm.
#[derive(Clone, Copy, Debug)]
pub struct Cauchy(pub f64, pub f64);
impl SpectralFn for Cauchy {
    fn at(&self, nm: f64) -> f64 {
        self.0 + self.1 / (nm * nm * 1e-6)
    }
}

pub struct Glass(pub Cauchy);
impl Material for Glass {
    fn sample(&self, h: &Hit, wo: Vec3, l: &Wavelengths, rng: &mut Rng) -> Option<Scatter> {
        let c = wo.dot(h.ns);
        let n = self.0.at(l.0[0]);
        let eta = if c > 0.0 { 1.0 / n } else { n };
        let f = fresnel(c.abs(), 1.0 / eta);
        // The choice uses the hero's Fresnel term, so both branches depend on it.
        // Refracted radiance is squeezed by η² going in and gets it back coming out.
        let (dir, w) = if rng.f64() < f {
            (h.ns * (2.0 * c) - wo, 1.0)
        } else {
            let ct = (1.0 - eta * eta * (1.0 - c * c)).sqrt();
            ((h.ns * c - wo) * eta - h.ns * (c.signum() * ct), eta * eta)
        };
        Some(Scatter {
            dir: dir.normalized(),
            weight: Spectrum::ONE * w,
            pdf: None,
            dispersive: true,
        })
    }
    fn eval(&self, _: &Hit, _: Vec3, _: Vec3, _: &Wavelengths) -> (Spectrum, f64) {
        (Spectrum::ZERO, 0.0)
    }
}

pub struct Ball {
    pub c: Vec3,
    pub r: f64,
    /** m/s */
    pub v: Vec3,
}
impl Shape for Ball {
    fn bounds(&self) -> Option<Aabb> {
        let e = self.c + self.v;
        let f = |a: f64, b: f64| (a.min(b) - self.r, a.max(b) + self.r);
        let (x, y, z) = (f(self.c.x, e.x), f(self.c.y, e.y), f(self.c.z, e.z));
        Some(Aabb { min: vec3(x.0, y.0, z.0), max: vec3(x.1, y.1, z.1) })
    }
    fn hit(&self, ray: &Ray) -> Option<Hit> {
        let c = self.c + self.v * ray.time;
        let o = ray.origin - c;
        let b = o.dot(ray.dir);
        // Distance of closest approach, not b²-c: keeps digits far away.
        let q = o - ray.dir * b;
        let disc = self.r * self.r - q.dot(q);
        if disc < 0.0 {
            return None;
        }
        let s = disc.sqrt();
        let t = [-b - s, -b + s]
            .into_iter()
            .find(|&t| t > 1e-9 * (1.0 + o.length()) && t < ray.t_max)?;
        let p = ray.at(t);
        let n = (p - c).normalized();
        Some(Hit { t, p, ng: n, ns: n, uv: [0.0; 2], time: ray.time })
    }
}

/// A square in the plane y = height, normal +y.
pub struct Floor {
    pub y: f64,
    pub half: f64,
}
impl Shape for Floor {
    fn bounds(&self) -> Option<Aabb> {
        Some(Aabb {
            min: vec3(-self.half, self.y, -self.half),
            max: vec3(self.half, self.y, self.half),
        })
    }
    fn hit(&self, ray: &Ray) -> Option<Hit> {
        let t = (self.y - ray.origin.y) / ray.dir.y;
        if !(t > 1e-9 && t < ray.t_max) {
            return None;
        }
        let p = ray.at(t);
        let n = vec3(0.0, 1.0, 0.0);
        (p.x.abs() <= self.half && p.z.abs() <= self.half).then_some(Hit {
            t,
            p,
            ng: n,
            ns: n,
            uv: [0.0; 2],
            time: ray.time,
        })
    }
}

pub struct Sky(pub f64);
impl Environment for Sky {
    fn radiance(&self, _: &Ray, _: &Wavelengths) -> Spectrum {
        Spectrum::ONE * self.0
    }
    fn sample(&self, _: Vec3, _: f64, rng: &mut Rng) -> Option<(Vec3, f64)> {
        Some((sphere_dir(rng.pair()), 0.25 / PI))
    }
    fn pdf(&self, _: Vec3, _: Vec3, _: f64) -> f64 {
        0.25 / PI
    }
}

/// Pinhole, square film, shutter open for time in [0, 1).
pub struct Pinhole {
    pub eye: Vec3,
    pub at: Vec3,
    pub tan_half: f64,
}
impl Camera for Pinhole {
    fn ray(&self, film: [f64; 2], _: &Wavelengths, rng: &mut Rng) -> Option<(Ray, f64)> {
        let f = (self.at - self.eye).normalized();
        let up = if f.y.abs() > 0.99 { vec3(0.0, 0.0, 1.0) } else { vec3(0.0, 1.0, 0.0) };
        let r = f.cross(up).normalized();
        let u = r.cross(f);
        let d = f + r * ((2.0 * film[0] - 1.0) * self.tan_half)
            - u * ((2.0 * film[1] - 1.0) * self.tan_half);
        Some((
            Ray { origin: self.eye, dir: d.normalized(), t_max: f64::INFINITY, time: rng.f64() },
            1.0,
        ))
    }
}

/// Scenes as data, so each renderer under test can build them its own way.
#[derive(Clone, Copy, Debug)]
pub enum Mat {
    Lambert(f64),
    Glow { e: f64, rho: f64, inward: bool },
    Glass(Cauchy),
}
impl Mat {
    pub fn build(self) -> Box<dyn Material> {
        match self {
            Mat::Lambert(a) => Box::new(Lambert(a)),
            Mat::Glow { e, rho, inward } => Box::new(Glow { e, rho, inward }),
            Mat::Glass(n) => Box::new(Glass(n)),
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub enum Prim {
    Ball { c: Vec3, r: f64, v: Vec3 },
    Floor { y: f64, half: f64 },
}
impl Prim {
    pub fn build(self) -> Box<dyn Shape> {
        match self {
            Prim::Ball { c, r, v } => Box::new(Ball { c, r, v }),
            Prim::Floor { y, half } => Box::new(Floor { y, half }),
        }
    }
}
#[derive(Clone, Debug)]
pub struct Scene {
    pub things: Vec<(Prim, Mat)>,
    pub sky: f64,
    pub eye: Vec3,
    pub at: Vec3,
    pub tan_half: f64,
}

impl Scene {
    /// For `mitsuba/reference.py`.
    pub fn json(&self, size: usize) -> String {
        let v = |v: Vec3| format!("[{},{},{}]", v.x, v.y, v.z);
        let things: Vec<String> = self
            .things
            .iter()
            .map(|(p, m)| {
                let p = match p {
                    Prim::Ball { c, r, v: vel } => {
                        format!("\"shape\":\"ball\",\"c\":{},\"r\":{r},\"v\":{}", v(*c), v(*vel))
                    }
                    Prim::Floor { y, half } => {
                        format!("\"shape\":\"floor\",\"y\":{y},\"half\":{half}")
                    }
                };
                let m = match m {
                    Mat::Lambert(a) => format!("{{\"kind\":\"lambert\",\"rho\":{a}}}"),
                    Mat::Glow { e, rho, .. } => {
                        format!("{{\"kind\":\"glow\",\"e\":{e},\"rho\":{rho}}}")
                    }
                    Mat::Glass(n) => format!("{{\"kind\":\"glass\",\"a\":{},\"b\":{}}}", n.0, n.1),
                };
                format!("{{{p},\"mat\":{m}}}")
            })
            .collect();
        format!(
            "{{\"size\":{size},\"sky\":{},\"eye\":{},\"at\":{},\"tan_half\":{},\"things\":[{}]}}\n",
            self.sky,
            v(self.eye),
            v(self.at),
            self.tan_half,
            things.join(",")
        )
    }
}

pub trait Renderer: Sync {
    fn name(&self) -> &str;
    /// With stratified samples the reported variance may overstate the error;
    /// with independent ones it must be right.
    fn stratified(&self) -> bool {
        false
    }
    fn render(&self, s: &Scene, size: usize, spp: u32, seed: u64) -> Frame;
}

/// Ways to be wrong, used to show that the checks notice.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bug {
    None,
    Loses(f64),
    StopsAt(usize),
    FrozenTime,
    RouletteUnpaid,
    KeepsAllWavelengths,
    VarianceOff(f64),
    RepeatsSamples,
}

pub struct Oracle(pub Bug);
impl Renderer for Oracle {
    fn name(&self) -> &str {
        "oracle"
    }
    fn render(&self, s: &Scene, size: usize, spp: u32, seed: u64) -> Frame {
        let things: Vec<_> = s.things.iter().map(|&(p, m)| (p.build(), m.build())).collect();
        let cam = Pinhole { eye: s.eye, at: s.at, tan_half: s.tan_half };
        let px = par::map(size * size, |i| {
            let mut y = crate::stats::Acc::default();
            let mut xyz = [0.0; 3];
            for k in 0..spp {
                let k = if self.0 == Bug::RepeatsSamples { k % 16 } else { k };
                let mut rng = Rng::new(seed, 0, i as u64, k);
                let l = Wavelengths::sample(rng.f64());
                let film = [
                    ((i % size) as f64 + rng.f64()) / size as f64,
                    ((i / size) as f64 + rng.f64()) / size as f64,
                ];
                let (ray, w) = cam.ray(film, &l, &mut rng).unwrap();
                let c = l.to_xyz(self.path(&things, s.sky, ray, &l, &mut rng) * w);
                (0..3).for_each(|a| xyz[a] += c[a]);
                y.push(c[1]);
            }
            let v = y.sem().powi(2) * if let Bug::VarianceOff(f) = self.0 { f } else { 1.0 };
            (xyz.map(|c| (c / spp as f64) as f32), v as f32)
        });
        Frame {
            width: size,
            height: size,
            xyz: px.iter().map(|p| p.0).collect(),
            variance_y: px.iter().map(|p| p.1).collect(),
            samples: spp,
        }
    }
}
impl Oracle {
    fn path(
        &self,
        things: &[(Box<dyn Shape>, Box<dyn Material>)],
        sky: f64,
        mut ray: Ray,
        l: &Wavelengths,
        rng: &mut Rng,
    ) -> Spectrum {
        let (mut sum, mut beta, mut alone) = (Spectrum::ZERO, Spectrum::ONE, false);
        if self.0 == Bug::FrozenTime {
            ray.time = 0.0;
        }
        for depth in 0.. {
            if matches!(self.0, Bug::StopsAt(d) if depth >= d) {
                break;
            }
            let near = things
                .iter()
                .filter_map(|(s, m)| s.hit(&ray).map(|h| (h, m)))
                .min_by(|a, b| a.0.t.total_cmp(&b.0.t));
            let Some((h, m)) = near else { return sum + beta * sky };
            sum = sum + beta * m.emitted(&h, -ray.dir, l);
            let Some(s) = m.sample(&h, -ray.dir, l, rng) else { break };
            beta = beta * s.weight;
            if let Bug::Loses(f) = self.0 {
                beta = beta * (1.0 - f);
            }
            if s.dispersive && !alone && self.0 != Bug::KeepsAllWavelengths {
                beta = beta.hero_only();
                alone = true;
            }
            if depth > 4 {
                let q = (2.0 * beta.max()).min(0.95);
                if rng.f64() >= q {
                    break;
                }
                if self.0 != Bug::RouletteUnpaid {
                    beta = beta * (1.0 / q);
                }
            }
            ray = Ray { origin: h.p, dir: s.dir, t_max: f64::INFINITY, time: ray.time };
        }
        sum
    }
}
