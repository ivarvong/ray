//! The smallest set of materials, cameras and skies the tracer needs to be
//! tested on its own. Richer ones live in `look`.

use crate::instance::Pose;
use spectra::*;
use std::f64::consts::PI;
use std::sync::Arc;

pub type Curve = Arc<dyn SpectralFn>;

/// Ideal diffuse reflector.
#[derive(Clone)]
pub struct Matte(pub Curve);
impl Material for Matte {
    fn sample(&self, hit: &Hit, wo: Vec3, l: &Wavelengths, rng: &mut Rng) -> Option<Scatter> {
        let n = facing(hit.ns, wo);
        let [u, v] = rng.pair();
        let (r, phi) = (u.sqrt(), 2.0 * PI * v);
        let (a, b) = n.tangents();
        let z = (1.0 - u).sqrt();
        let dir = (a * (r * phi.cos()) + b * (r * phi.sin()) + n * z).normalized();
        // Shading normals can point the way through the real surface.
        (z > 0.0 && dir.dot(hit.ng) * wo.dot(hit.ng) > 0.0).then(|| Scatter {
            dir,
            weight: self.0.eval(l),
            pdf: Some(z / PI),
            dispersive: false,
        })
    }
    fn eval(&self, hit: &Hit, wo: Vec3, wi: Vec3, l: &Wavelengths) -> (Spectrum, f64) {
        let cos = facing(hit.ns, wo).dot(wi);
        if cos <= 0.0 || wi.dot(hit.ng) * wo.dot(hit.ng) <= 0.0 {
            return (Spectrum::ZERO, 0.0);
        }
        (self.0.eval(l) * (cos / PI), cos / PI)
    }
}

fn facing(n: Vec3, w: Vec3) -> Vec3 {
    if n.dot(w) < 0.0 {
        -n
    } else {
        n
    }
}

/// Emits `radiance` from its outer side, black otherwise.
#[derive(Clone)]
pub struct Glow {
    pub radiance: Curve,
    pub two_sided: bool,
}
impl Material for Glow {
    fn sample(&self, _: &Hit, _: Vec3, _: &Wavelengths, _: &mut Rng) -> Option<Scatter> {
        None
    }
    fn eval(&self, _: &Hit, _: Vec3, _: Vec3, _: &Wavelengths) -> (Spectrum, f64) {
        (Spectrum::ZERO, 0.0)
    }
    fn emitted(&self, hit: &Hit, wo: Vec3, l: &Wavelengths) -> Spectrum {
        if self.two_sided || hit.ng.dot(wo) > 0.0 {
            self.radiance.eval(l)
        } else {
            Spectrum::ZERO
        }
    }
    fn emits(&self) -> bool {
        true
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}

/// The same, where rays are not aimed at it.
#[derive(Clone)]
pub struct Shine(pub Glow);
impl Material for Shine {
    fn sample(&self, _: &Hit, _: Vec3, _: &Wavelengths, _: &mut Rng) -> Option<Scatter> {
        None
    }
    fn eval(&self, _: &Hit, _: Vec3, _: Vec3, _: &Wavelengths) -> (Spectrum, f64) {
        (Spectrum::ZERO, 0.0)
    }
    fn emitted(&self, hit: &Hit, wo: Vec3, l: &Wavelengths) -> Spectrum {
        self.0.emitted(hit, wo, l)
    }
    fn emits(&self) -> bool {
        true
    }
    fn aimed(&self) -> bool {
        false
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}

/// Polished dielectric with an index of refraction per wavelength.
#[derive(Clone)]
pub struct ClearGlass {
    pub ior: Curve,
}
impl Material for ClearGlass {
    fn sample(&self, hit: &Hit, wo: Vec3, l: &Wavelengths, rng: &mut Rng) -> Option<Scatter> {
        let entering = hit.ng.dot(wo) > 0.0;
        let n = if entering { hit.ns } else { -hit.ns };
        let cos_i = n.dot(wo).clamp(0.0, 1.0);
        let eta = l.0.map(|nm| {
            let i = self.ior.at(nm);
            if entering {
                1.0 / i
            } else {
                i
            }
        });
        let reflect = eta.map(|e| fresnel(cos_i, e));
        let f0 = reflect[0];
        if rng.f64() < f0 {
            let dir = (n * (2.0 * cos_i) - wo).normalized();
            return Some(Scatter {
                dir,
                weight: Spectrum(reflect.map(|r| r / f0)),
                pdf: None,
                dispersive: false,
            });
        }
        let cos_t = (1.0 - eta[0] * eta[0] * (1.0 - cos_i * cos_i)).max(0.0).sqrt();
        let dir = (-wo * eta[0] + n * (eta[0] * cos_i - cos_t)).normalized();
        let dispersive = eta.iter().any(|e| (e - eta[0]).abs() > 1e-9);
        // Radiance crosses into a denser medium squeezed by η², out again undone.
        let weight =
            Spectrum(std::array::from_fn(|i| (1.0 - reflect[i]) / (1.0 - f0) * eta[i] * eta[i]));
        Some(Scatter { dir, weight, pdf: None, dispersive })
    }
    fn eval(&self, _: &Hit, _: Vec3, _: Vec3, _: &Wavelengths) -> (Spectrum, f64) {
        (Spectrum::ZERO, 0.0)
    }
    fn is_delta(&self) -> bool {
        true
    }
    fn squeeze(&self, l: &Wavelengths) -> Spectrum {
        Spectrum(l.0.map(|nm| self.ior.at(nm).powi(2)))
    }
}

/// Unpolarised reflectance; `eta` is incident over transmitted index.
pub fn fresnel(cos_i: f64, eta: f64) -> f64 {
    let s2 = eta * eta * (1.0 - cos_i * cos_i);
    if s2 >= 1.0 {
        return 1.0;
    }
    let cos_t = (1.0 - s2).sqrt();
    let s = (eta * cos_i - cos_t) / (eta * cos_i + cos_t);
    let p = (cos_i - eta * cos_t) / (cos_i + eta * cos_t);
    0.5 * (s * s + p * p)
}

/// The same radiance from every direction.
#[derive(Clone)]
pub struct EvenSky(pub Curve);
impl Environment for EvenSky {
    fn radiance(&self, _: &Ray, l: &Wavelengths) -> Spectrum {
        self.0.eval(l)
    }
    fn sample(&self, _: Vec3, _: f64, _: &mut Rng) -> Option<(Vec3, f64)> {
        None
    }
    fn pdf(&self, _: Vec3, _: Vec3, _: f64) -> f64 {
        0.0
    }
    fn samples(&self) -> bool {
        false
    }
}

/// A pinhole looking down its own -z with y up. `aspect` is width over height.
#[derive(Clone, Copy, Debug)]
pub struct Pinhole {
    pub pose: Pose,
    pub tan_half_height: f64,
    pub aspect: f64,
    pub shutter: (f64, f64),
}
impl Pinhole {
    pub fn look_at(
        eye: Vec3,
        target: Vec3,
        up: Vec3,
        vertical_degrees: f64,
        aspect: f64,
    ) -> Pinhole {
        let z = (eye - target).normalized();
        let x = up.cross(z).normalized();
        let pose = Pose {
            translate: eye,
            rotate: crate::instance::Quat::from_axes(x, z.cross(x), z),
            ..Pose::IDENTITY
        };
        Pinhole {
            pose,
            tan_half_height: (vertical_degrees.to_radians() * 0.5).tan(),
            aspect,
            shutter: (0.0, 0.0),
        }
    }
}
impl Camera for Pinhole {
    fn ray(&self, film: [f64; 2], _: &Wavelengths, rng: &mut Rng) -> Option<(Ray, f64)> {
        let h = self.tan_half_height;
        let d = vec3((2.0 * film[0] - 1.0) * h * self.aspect, (1.0 - 2.0 * film[1]) * h, -1.0);
        let time = self.shutter.0 + (self.shutter.1 - self.shutter.0) * rng.f64();
        Some((
            Ray {
                origin: self.pose.translate,
                dir: self.pose.rotate.rotate(d).normalized(),
                t_max: f64::INFINITY,
                time,
            },
            1.0,
        ))
    }
    fn connect(&self, p: Vec3, _time: f64, _: &Wavelengths, _: &mut Rng) -> Option<Connection> {
        let d = self.pose.rotate.inverse().rotate(p - self.pose.translate);
        if d.z >= 0.0 {
            return None;
        }
        let (b, a) = (self.tan_half_height, self.tan_half_height * self.aspect);
        let film = [0.5 - 0.5 * d.x / (d.z * a), 0.5 + 0.5 * d.y / (d.z * b)];
        let cos = -d.z / d.length();
        Some(Connection {
            film,
            lens: self.pose.translate,
            weight: 1.0 / (4.0 * a * b * cos.powi(3)),
        })
    }
    fn connects(&self) -> bool {
        true
    }
    fn shutter(&self) -> (f64, f64) {
        self.shutter
    }
}

/// A thin lens that may move while the shutter is open. Points at `focus`
/// metres are sharp. Every ray weighs 1, so the picture shows plain radiance.
#[derive(Clone, Debug)]
pub struct ThinLens {
    /// At increasing times, looking down -z with y up; straight lines between.
    pub poses: Vec<(f64, Pose)>,
    /// Focus distance for each pose.
    pub focus: Vec<f64>,
    pub tan_half: [f64; 2],
    pub radius: f64,
    pub shutter: (f64, f64),
}

impl ThinLens {
    fn at(&self, time: f64) -> (Pose, f64) {
        let i = self.poses.partition_point(|p| p.0 <= time).clamp(1, self.poses.len().max(2) - 1);
        let Some(&(t1, b)) = self.poses.get(i) else { return (self.poses[0].1, self.focus[0]) };
        let (t0, a) = self.poses[i - 1];
        let f = ((time - t0) / (t1 - t0)).clamp(0.0, 1.0);
        (a.blend(b, f), self.focus[i - 1] * (1.0 - f) + self.focus[i] * f)
    }
    fn point(&self, rng: &mut Rng) -> Vec3 {
        // Concentric map of the square onto the disk keeps strata compact.
        let [u, v] = rng.pair().map(|x| 2.0 * x - 1.0);
        if u == 0.0 && v == 0.0 {
            return vec3(0.0, 0.0, 0.0);
        }
        let (r, phi) = if u.abs() > v.abs() {
            (u, PI / 4.0 * v / u)
        } else {
            (v, PI / 2.0 - PI / 4.0 * u / v)
        };
        vec3(phi.cos(), phi.sin(), 0.0) * (r * self.radius)
    }
}

impl Camera for ThinLens {
    fn ray(&self, film: [f64; 2], _: &Wavelengths, rng: &mut Rng) -> Option<(Ray, f64)> {
        let time = self.shutter.0 + (self.shutter.1 - self.shutter.0) * rng.f64();
        let lens = self.point(rng);
        let (pose, focus) = self.at(time);
        let sharp = vec3(
            (2.0 * film[0] - 1.0) * self.tan_half[0],
            (1.0 - 2.0 * film[1]) * self.tan_half[1],
            -1.0,
        ) * focus;
        let dir = pose.rotate.rotate((sharp - lens).normalized());
        Some((
            Ray {
                origin: pose.translate + pose.rotate.rotate(lens),
                dir,
                t_max: f64::INFINITY,
                time,
            },
            1.0,
        ))
    }
    fn connect(&self, p: Vec3, time: f64, _: &Wavelengths, rng: &mut Rng) -> Option<Connection> {
        let lens = self.point(rng);
        let (pose, focus) = self.at(time);
        let d = pose.rotate.inverse().rotate(p - pose.translate) - lens;
        if d.z >= 0.0 {
            return None;
        }
        let sharp = lens + d * (focus / -d.z);
        let [a, b] = self.tan_half;
        let film = [0.5 + 0.5 * sharp.x / (focus * a), 0.5 - 0.5 * sharp.y / (focus * b)];
        let cos = -d.z / d.length();
        Some(Connection {
            film,
            lens: pose.translate + pose.rotate.rotate(lens),
            weight: 1.0 / (4.0 * a * b * cos.powi(3)),
        })
    }
    fn connects(&self) -> bool {
        true
    }
    fn shutter(&self) -> (f64, f64) {
        self.shutter
    }
}
