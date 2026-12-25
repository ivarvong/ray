//! Analytic shapes. Each is a value; intersection and sampling are functions of it.

use spectra::{vec3, Aabb, Hit, Ray, Rng, Shape, Vec3};
use std::f64::consts::{PI, TAU};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sphere {
    pub center: Vec3,
    pub radius: f64,
}

impl Shape for Sphere {
    fn bounds(&self) -> Option<Aabb> {
        let r = vec3(self.radius, self.radius, self.radius);
        Some(Aabb { min: self.center - r, max: self.center + r })
    }
    fn hit(&self, ray: &Ray) -> Option<Hit> {
        self.distance(ray, ray.t_max).map(|t| self.surface(ray, t))
    }
    fn occludes(&self, ray: &Ray) -> bool {
        self.distance(ray, ray.t_max).is_some()
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    fn can_sample(&self) -> bool {
        true
    }
    fn sample(&self, from: Vec3, _time: f64, rng: &mut Rng) -> Option<(Vec3, f64)> {
        let [u, v] = rng.pair();
        let to = self.center - from;
        let d2 = to.dot(to);
        let (axis, one_minus_cos) = match self.cap(d2) {
            Some(cap) => (to / d2.sqrt(), cap),
            None => (vec3(0.0, 0.0, 1.0), 2.0),
        };
        let z = u * one_minus_cos;
        let r = (z * (2.0 - z)).max(0.0).sqrt();
        let (a, b) = axis.tangents();
        let phi = TAU * v;
        let dir = a * (r * phi.cos()) + b * (r * phi.sin()) + axis * (1.0 - z);
        Some((dir.normalized(), 1.0 / (TAU * one_minus_cos)))
    }
    fn pdf(&self, from: Vec3, dir: Vec3, _time: f64) -> f64 {
        let to = self.center - from;
        let d2 = to.dot(to);
        match self.cap(d2) {
            // sin² of the angle to the axis against sin² of the cone.
            Some(cap) => {
                let off = to.cross(dir);
                if to.dot(dir) > 0.0 && off.dot(off) <= self.radius * self.radius {
                    1.0 / (TAU * cap)
                } else {
                    0.0
                }
            }
            None => 1.0 / (2.0 * TAU),
        }
    }
    fn sample_point(&self, time: f64, rng: &mut Rng) -> Option<(Hit, f64)> {
        let [u, v] = rng.pair();
        let z = 1.0 - 2.0 * u;
        let r = (1.0 - z * z).max(0.0).sqrt();
        let n = vec3(r * (TAU * v).cos(), r * (TAU * v).sin(), z);
        Some((
            point(self.center + n * self.radius, n, time),
            1.0 / (2.0 * TAU * self.radius * self.radius),
        ))
    }
}

pub(crate) fn point(p: Vec3, n: Vec3, time: f64) -> Hit {
    Hit { t: 0.0, p, ng: n, ns: n, uv: [0.0; 2], time }
}

/// Shapes with a formula say how far away they are first, and what is there
/// only once nothing nearer has turned up.
impl Sphere {
    #[inline]
    pub fn distance(&self, ray: &Ray, t_max: f64) -> Option<f64> {
        // Work from the point of closest approach: exact even for tiny far spheres.
        let f = ray.origin - self.center;
        let b = -f.dot(ray.dir);
        let nearest = f + ray.dir * b;
        let disc = self.radius * self.radius - nearest.dot(nearest);
        if disc < 0.0 {
            return None;
        }
        let h = disc.sqrt();
        let c = f.dot(f) - self.radius * self.radius;
        // The root further from zero is stable; the other follows from c.
        let q = b + h.copysign(b);
        let (t0, t1) = if q == 0.0 { (0.0, 0.0) } else { (q.min(c / q), q.max(c / q)) };
        [t0, t1].into_iter().find(|&t| t > 0.0 && t < t_max)
    }
    pub fn surface(&self, ray: &Ray, t: f64) -> Hit {
        let n = (ray.origin - self.center + ray.dir * t).normalized();
        let uv = [n.y.atan2(n.x) / TAU + 0.5, n.z.clamp(-1.0, 1.0).acos() / PI];
        Hit { t, p: self.center + n * self.radius, ng: n, ns: n, uv, time: ray.time }
    }
    /// 1 - cos of the half angle seen from squared distance `d2`; `None` inside.
    fn cap(&self, d2: f64) -> Option<f64> {
        let s2 = self.radius * self.radius / d2;
        (s2 < 1.0).then(|| s2 / (1.0 + (1.0 - s2).sqrt()))
    }
}

/// Infinite, one normal. `uv` is metres along the plane's two tangents.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plane {
    pub point: Vec3,
    pub normal: Vec3,
}

impl Shape for Plane {
    fn bounds(&self) -> Option<Aabb> {
        None
    }
    fn hit(&self, ray: &Ray) -> Option<Hit> {
        self.distance(ray, ray.t_max).map(|t| self.surface(ray, t))
    }
    fn occludes(&self, ray: &Ray) -> bool {
        self.distance(ray, ray.t_max).is_some()
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}

impl Plane {
    #[inline]
    pub fn distance(&self, ray: &Ray, t_max: f64) -> Option<f64> {
        plane_distance(ray, t_max, self.point, self.normal)
    }
    pub fn surface(&self, ray: &Ray, t: f64) -> Hit {
        let p = onto(ray.at(t), self.point, self.normal);
        let (a, b) = self.normal.tangents();
        let q = p - self.point;
        Hit { t, p, ng: self.normal, ns: self.normal, uv: [q.dot(a), q.dot(b)], time: ray.time }
    }
}

#[inline]
fn plane_distance(ray: &Ray, t_max: f64, point: Vec3, n: Vec3) -> Option<f64> {
    let t = (point - ray.origin).dot(n) / ray.dir.dot(n);
    (t > 0.0 && t < t_max).then_some(t)
}
/// `p` moved the last few bits onto the plane.
#[inline]
fn onto(p: Vec3, point: Vec3, n: Vec3) -> Vec3 {
    p - n * (p - point).dot(n)
}

/// A parallelogram from `corner` along `u` and `v`, facing u × v.
#[derive(Clone, Copy, Debug)]
pub struct Quad {
    corner: Vec3,
    u: Vec3,
    v: Vec3,
    n: Vec3,
    area: f64,
    du: Vec3,
    dv: Vec3,
}

impl Quad {
    /// `None` when the edges are parallel or zero.
    pub fn new(corner: Vec3, u: Vec3, v: Vec3) -> Option<Quad> {
        let c = u.cross(v);
        let area = c.length();
        if !(area > 0.0 && area.is_finite()) {
            return None;
        }
        let n = c / area;
        // Dual vectors: p·du is the coordinate along u.
        Some(Quad { corner, u, v, n, area, du: v.cross(n) / area, dv: n.cross(u) / area })
    }
    /// Corner, two edges, normal and area.
    pub fn frame(&self) -> (Vec3, Vec3, Vec3, Vec3, f64) {
        (self.corner, self.u, self.v, self.n, self.area)
    }
    #[inline]
    fn uv(&self, p: Vec3) -> [f64; 2] {
        let q = p - self.corner;
        [q.dot(self.du), q.dot(self.dv)]
    }
    #[inline]
    pub fn distance(&self, ray: &Ray, t_max: f64) -> Option<f64> {
        let t = plane_distance(ray, t_max, self.corner, self.n)?;
        let [a, b] = self.uv(onto(ray.at(t), self.corner, self.n));
        ((0.0..=1.0).contains(&a) && (0.0..=1.0).contains(&b)).then_some(t)
    }
    pub fn surface(&self, ray: &Ray, t: f64) -> Hit {
        let p = onto(ray.at(t), self.corner, self.n);
        Hit { t, p, ng: self.n, ns: self.n, uv: self.uv(p), time: ray.time }
    }
}

impl Shape for Quad {
    fn bounds(&self) -> Option<Aabb> {
        let c = self.corner;
        Some(
            [c, c + self.u, c + self.v, c + self.u + self.v]
                .into_iter()
                .fold(Aabb::EMPTY, Aabb::with),
        )
    }
    fn hit(&self, ray: &Ray) -> Option<Hit> {
        self.distance(ray, ray.t_max).map(|t| self.surface(ray, t))
    }
    fn occludes(&self, ray: &Ray) -> bool {
        self.distance(ray, ray.t_max).is_some()
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    fn can_sample(&self) -> bool {
        true
    }
    fn sample(&self, from: Vec3, _time: f64, rng: &mut Rng) -> Option<(Vec3, f64)> {
        let [a, b] = rng.pair();
        area_to_angle(from, self.corner + self.u * a + self.v * b, self.n, self.area)
    }
    fn pdf(&self, from: Vec3, dir: Vec3, time: f64) -> f64 {
        flat_pdf(
            self.distance(&Ray { origin: from, dir, t_max: f64::INFINITY, time }, f64::INFINITY),
            dir,
            self.n,
            self.area,
        )
    }
    fn sample_point(&self, time: f64, rng: &mut Rng) -> Option<(Hit, f64)> {
        let [a, b] = rng.pair();
        Some((
            Hit { uv: [a, b], ..point(self.corner + self.u * a + self.v * b, self.n, time) },
            1.0 / self.area,
        ))
    }
}

/// A flat round disk facing `normal`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Disk {
    pub center: Vec3,
    pub normal: Vec3,
    pub radius: f64,
}

impl Shape for Disk {
    fn bounds(&self) -> Option<Aabb> {
        let e = self.normal.to_array().map(|n| self.radius * (1.0 - n * n).max(0.0).sqrt());
        Some(Aabb { min: self.center - e.into(), max: self.center + e.into() })
    }
    fn hit(&self, ray: &Ray) -> Option<Hit> {
        self.distance(ray, ray.t_max).map(|t| self.surface(ray, t))
    }
    fn occludes(&self, ray: &Ray) -> bool {
        self.distance(ray, ray.t_max).is_some()
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    fn can_sample(&self) -> bool {
        true
    }
    fn sample(&self, from: Vec3, _time: f64, rng: &mut Rng) -> Option<(Vec3, f64)> {
        area_to_angle(from, self.spot(rng), self.normal, PI * self.radius * self.radius)
    }
    fn sample_point(&self, time: f64, rng: &mut Rng) -> Option<(Hit, f64)> {
        Some((point(self.spot(rng), self.normal, time), 1.0 / (PI * self.radius * self.radius)))
    }
    fn pdf(&self, from: Vec3, dir: Vec3, time: f64) -> f64 {
        flat_pdf(
            self.distance(&Ray { origin: from, dir, t_max: f64::INFINITY, time }, f64::INFINITY),
            dir,
            self.normal,
            PI * self.radius * self.radius,
        )
    }
}

impl Disk {
    #[inline]
    pub fn distance(&self, ray: &Ray, t_max: f64) -> Option<f64> {
        let t = plane_distance(ray, t_max, self.center, self.normal)?;
        ((onto(ray.at(t), self.center, self.normal) - self.center).length() <= self.radius)
            .then_some(t)
    }
    pub fn surface(&self, ray: &Ray, t: f64) -> Hit {
        let p = onto(ray.at(t), self.center, self.normal);
        let q = p - self.center;
        let (a, b) = self.normal.tangents();
        let uv = [q.length() / self.radius, q.dot(b).atan2(q.dot(a)) / TAU + 0.5];
        Hit { t, p, ng: self.normal, ns: self.normal, uv, time: ray.time }
    }
    fn spot(&self, rng: &mut Rng) -> Vec3 {
        let [u, v] = rng.pair();
        let (a, b) = self.normal.tangents();
        let (r, phi) = (self.radius * u.sqrt(), TAU * v);
        self.center + a * (r * phi.cos()) + b * (r * phi.sin())
    }
}

/// Direction and solid-angle density of a point picked uniformly over `area`.
pub(crate) fn area_to_angle(from: Vec3, p: Vec3, n: Vec3, area: f64) -> Option<(Vec3, f64)> {
    let to = p - from;
    let d2 = to.dot(to);
    let dir = to / d2.sqrt();
    let cos = dir.dot(n).abs();
    (cos > 1e-9 && d2 > 0.0).then(|| (dir, d2 / (cos * area)))
}

/// Density of a flat shape's points, met `t` away, as seen from there.
fn flat_pdf(t: Option<f64>, dir: Vec3, n: Vec3, area: f64) -> f64 {
    t.map_or(0.0, |t| t * t / (dir.dot(n).abs() * area))
}
