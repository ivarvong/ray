//! Solids by their distance.
use crate::kit::*;
use crate::vector::{vec3, Vec3};
pub fn cup(a: f64, b: f64, k: f64) -> f64 {
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}
pub fn cap(a: f64, b: f64, k: f64) -> f64 {
    -cup(-a, -b, k)
}
pub fn limb(p: Vec3, a: Vec3, b: Vec3, ra: f64, rb: f64) -> (f64, f64) {
    let (d, q) = (b - a, p - a);
    let t = (q.dot(d) / d.dot(d)).clamp(0.0, 1.0);
    ((q - d * t).length() - mix(ra, rb, t), t)
}
pub fn slab(p: Vec3, at: Vec3, half: Vec3, r: f64) -> f64 {
    let q = p - at;
    let (x, y, z) = (q.x.abs() - half.x + r, q.y.abs() - half.y + r, q.z.abs() - half.z + r);
    vec3(x.max(0.0), y.max(0.0), z.max(0.0)).length() + x.max(y).max(z).min(0.0) - r
}
/// A ring about `way`: middle radius r, half high, half thick.
pub fn ring(p: Vec3, c: Vec3, way: Vec3, r: f64, high: f64, thick: f64, round: f64) -> f64 {
    let q = p - c;
    let h = q.dot(way);
    let out = (q - way * h).length() - r;
    let (a, b) = (out.abs() - thick + round, h.abs() - high + round);
    a.max(b).min(0.0) + a.max(0.0).hypot(b.max(0.0)) - round
}
/// A groove cut into d where |s| is small.
pub fn groove(d: f64, s: f64, wide: f64, deep: f64) -> f64 {
    cap(d, -((s.abs() - wide).max(-d - deep)), 0.003)
}
pub fn ellipsoid(e: Vec3, r: Vec3) -> f64 {
    let a = vec3(e.x / r.x, e.y / r.y, e.z / r.z).length();
    let b = vec3(e.x / (r.x * r.x), e.y / (r.y * r.y), e.z / (r.z * r.z)).length();
    if b < 1e-9 {
        -r.x.min(r.y).min(r.z)
    } else {
        a * (a - 1.0) / b
    }
}
