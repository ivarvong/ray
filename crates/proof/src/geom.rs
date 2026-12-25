use spectra::*;
use std::f64::consts::PI;

pub struct Onb {
    t: Vec3,
    b: Vec3,
    n: Vec3,
}
impl Onb {
    pub fn new(n: Vec3) -> Self {
        let a = if n.x.abs() > 0.7 { vec3(0.0, 1.0, 0.0) } else { vec3(1.0, 0.0, 0.0) };
        let t = a.cross(n).normalized();
        Onb { t, b: n.cross(t), n }
    }
    pub fn world(&self, v: Vec3) -> Vec3 {
        self.t * v.x + self.b * v.y + self.n * v.z
    }
    pub fn local(&self, v: Vec3) -> Vec3 {
        vec3(v.dot(self.t), v.dot(self.b), v.dot(self.n))
    }
}
pub fn sphere_dir(u: [f64; 2]) -> Vec3 {
    polar(1.0 - 2.0 * u[0], u[1])
}
/// Uniform over the hemisphere about z.
pub fn hemisphere(u: [f64; 2]) -> Vec3 {
    polar(u[0], u[1])
}
pub fn cosine(u: [f64; 2]) -> Vec3 {
    polar((1.0 - u[0]).sqrt(), u[1])
}
fn polar(z: f64, u: f64) -> Vec3 {
    let r = (1.0 - z * z).max(0.0).sqrt();
    vec3(r * (2.0 * PI * u).cos(), r * (2.0 * PI * u).sin(), z)
}
