//! Small geometry helpers shared by materials and lenses.
use spectra::{vec3, Vec3};
use std::f64::consts::PI;

/// Orthonormal frame around `n` (Duff et al. 2017, "Building an Orthonormal
/// Basis, Revisited"). Local z is the normal.
#[derive(Clone, Copy, Debug)]
pub struct Basis {
    pub s: Vec3,
    pub t: Vec3,
    pub n: Vec3,
}

impl Basis {
    pub fn around(n: Vec3) -> Self {
        let sign = 1f64.copysign(n.z);
        let a = -1.0 / (sign + n.z);
        let b = n.x * n.y * a;
        Self {
            s: vec3(1.0 + sign * n.x * n.x * a, sign * b, -sign * n.x),
            t: vec3(b, sign + n.y * n.y * a, -n.y),
            n,
        }
    }
    pub fn to_local(&self, v: Vec3) -> Vec3 {
        vec3(v.dot(self.s), v.dot(self.t), v.dot(self.n))
    }
    pub fn to_world(&self, v: Vec3) -> Vec3 {
        self.s * v.x + self.t * v.y + self.n * v.z
    }
}

/// Mirror `w` about unit `m`; both point away from the surface.
pub fn reflect(w: Vec3, m: Vec3) -> Vec3 {
    m * (2.0 * w.dot(m)) - w
}

/// Refract `w` (pointing away, w·m > 0) through `m`; `eta` = n_far / n_near.
/// `None` is total internal reflection.
pub fn refract(w: Vec3, m: Vec3, eta: f64) -> Option<Vec3> {
    let c = w.dot(m);
    let c2t = 1.0 - (1.0 - c * c) / (eta * eta);
    (c2t > 0.0).then(|| (m * (c / eta - c2t.sqrt()) - w / eta).normalized())
}

pub fn cosine_hemisphere([u, v]: [f64; 2]) -> Vec3 {
    let (r, phi) = (u.sqrt(), 2.0 * PI * v);
    vec3(r * phi.cos(), r * phi.sin(), (1.0 - u).max(0.0).sqrt())
}

pub fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}
