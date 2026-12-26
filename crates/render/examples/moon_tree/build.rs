//! Shapes laid down as triangles: rounded boxes, bars along a curve, lathed rings, ribbons.
use crate::kit::*;
use crate::vector::{vec3, Vec3};
use std::f64::consts::TAU;
/// Axes of a piece: where its middle is, and its x, y, z.
#[derive(Clone, Copy)]
pub struct At {
    pub o: Vec3,
    pub x: Vec3,
    pub y: Vec3,
    pub z: Vec3,
}
impl At {
    pub fn new(x: f64, y: f64, z: f64) -> At {
        At {
            o: vec3(x, y, z),
            x: vec3(1.0, 0.0, 0.0),
            y: vec3(0.0, 1.0, 0.0),
            z: vec3(0.0, 0.0, 1.0),
        }
    }
    pub fn turned(self, axis: Vec3, degrees: f64) -> At {
        let a = degrees.to_radians();
        At {
            o: self.o,
            x: turned(self.x, axis, a),
            y: turned(self.y, axis, a),
            z: turned(self.z, axis, a),
        }
    }
    pub fn way(&self, v: Vec3) -> Vec3 {
        self.x * v.x + self.y * v.y + self.z * v.z
    }
    pub fn at(&self, v: Vec3) -> Vec3 {
        self.o + self.way(v)
    }
}
pub const X: Vec3 = vec3(1.0, 0.0, 0.0);
pub const Y: Vec3 = vec3(0.0, 1.0, 0.0);
pub const Z: Vec3 = vec3(0.0, 0.0, 1.0);
impl Mesh {
    pub fn add(&mut self, o: &Mesh) {
        let k = self.p.len() as u32;
        self.p.extend(&o.p);
        self.n.extend(&o.n);
        self.t.extend(o.t.iter().map(|t| t.map(|i| i + k)));
    }
    /// A box of these full sizes with round edges.
    pub fn block(&mut self, a: At, size: Vec3, r: f64) {
        let h = size * 0.5;
        let r = r.min(h.x).min(h.y).min(h.z);
        let g = [(-1.0, -1.0), (-0.52, -1.0), (0.0, -1.0), (0.0, 1.0), (0.52, 1.0), (1.0, 1.0)];
        for face in 0..6 {
            let s = if face % 2 == 0 { 1.0 } else { -1.0 };
            let first = self.p.len() as u32;
            for (v, sv) in g {
                for (u, su) in g {
                    let pick = |a: f64, b: f64, c: f64| match face / 2 {
                        0 => vec3(a, b, c),
                        1 => vec3(c, a, b),
                        _ => vec3(b, c, a),
                    };
                    let n = pick(s, u * s, v).normalized();
                    let c = pick(s, su * s, sv);
                    let q = vec3(c.x * (h.x - r), c.y * (h.y - r), c.z * (h.z - r)) + n * r;
                    self.point(a.at(q), a.way(n));
                }
            }
            for j in 0..5u32 {
                for i in 0..5u32 {
                    let k = first + j * 6 + i;
                    self.t.push([k, k + 1, k + 7]);
                    self.t.push([k, k + 7, k + 6]);
                }
            }
        }
    }
    /// A round bar along places, closed at its ends.
    pub fn bar(&mut self, at: &[Vec3], r: f64, around: usize) {
        let n = at.len();
        let mut side = {
            let w = (at[1] - at[0]).normalized();
            if w.z.abs() < 0.9 {
                w.cross(Z).normalized()
            } else {
                w.cross(X).normalized()
            }
        };
        let first = self.p.len() as u32;
        for i in 0..n {
            let w = (at[(i + 1).min(n - 1)] - at[i.saturating_sub(1)]).normalized();
            side = (side - w * side.dot(w)).normalized();
            let up = w.cross(side);
            for k in 0..around {
                let (s, c) = (TAU * k as f64 / around as f64).sin_cos();
                let v = side * c + up * s;
                self.point(at[i] + v * r, v);
            }
        }
        let m = around as u32;
        for i in 0..n as u32 - 1 {
            for k in 0..m {
                let (a, b) = (first + i * m + k, first + i * m + (k + 1) % m);
                self.t.push([a, b, b + m]);
                self.t.push([a, b + m, a + m]);
            }
        }
        for (i, s) in [(0usize, -1.0), (n - 1, 1.0)] {
            let w = (at[(i + 1).min(n - 1)] - at[i.saturating_sub(1)]).normalized() * s;
            let ring: Vec<Vec3> =
                (0..around).map(|k| self.p[first as usize + i * around + k]).collect();
            let c = self.point(at[i] + w * (r * 0.3), w);
            let f = self.p.len() as u32;
            for p in ring {
                self.point(p, w);
            }
            for k in 0..m {
                let (a, b) = (f + k, f + (k + 1) % m);
                self.t.push(if s > 0.0 { [c, a, b] } else { [c, b, a] });
            }
        }
    }
    pub fn rod(&mut self, a: Vec3, b: Vec3, r: f64) {
        self.bar(&[a, b], r, 14);
    }
    /// A bar bent round its corners.
    pub fn bent(&mut self, at: &[Vec3], corner: f64, r: f64) {
        self.bar(&rounded(at, corner), r, 14);
    }
    /// A profile of [radius, along] turned about y; every stretch of it has its own flat normals.
    pub fn lathe(&mut self, a: At, profile: &[[f64; 2]], around: usize) {
        for w in profile.windows(2) {
            let ([r0, y0], [r1, y1]) = (w[0], w[1]);
            let l = (r1 - r0).hypot(y1 - y0);
            if l < 1e-9 {
                continue;
            }
            let (nr, ny) = ((y1 - y0) / l, -(r1 - r0) / l);
            let f = self.p.len() as u32;
            for k in 0..=around {
                let (s, c) = (TAU * k as f64 / around as f64).sin_cos();
                for (r, y) in [(r0, y0), (r1, y1)] {
                    self.point(a.at(vec3(r * c, y, r * s)), a.way(vec3(nr * c, ny, nr * s)));
                }
            }
            for k in 0..around as u32 {
                let i = f + 2 * k;
                self.t.push([i, i + 1, i + 3]);
                self.t.push([i, i + 3, i + 2]);
            }
        }
    }
    /// A strap: a flat band along places, `flat` the way its face looks at each.
    pub fn ribbon(&mut self, at: &[Vec3], flat: impl Fn(usize) -> Vec3, wide: f64, thick: f64) {
        let n = at.len();
        let first = self.p.len() as u32;
        for i in 0..n {
            let w = (at[(i + 1).min(n - 1)] - at[i.saturating_sub(1)]).normalized();
            let f = flat(i);
            let f = (f - w * f.dot(w)).normalized();
            let s = f.cross(w);
            for (a, b) in [(-1.0, 1.0), (1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)] {
                self.point(
                    at[i] + s * (a * wide * 0.5) + f * (b * thick * 0.5),
                    (f * b + s * (a * 0.25)).normalized(),
                );
            }
        }
        for i in 0..n as u32 - 1 {
            for k in 0..4u32 {
                let (a, b) = (first + 4 * i + k, first + 4 * i + (k + 1) % 4);
                self.t.push([a, a + 4, b + 4]);
                self.t.push([a, b + 4, b]);
            }
        }
    }
}
pub fn rounded(at: &[Vec3], r: f64) -> Vec<Vec3> {
    let mut v = vec![at[0]];
    for w in at.windows(3) {
        let (a, b, c) = (w[0], w[1], w[2]);
        let (p, q) = ((a - b).normalized(), (c - b).normalized());
        let r = r.min((a - b).length() * 0.45).min((c - b).length() * 0.45);
        for k in 0..=7 {
            let t = k as f64 / 7.0;
            v.push(
                (b + p * r) * ((1.0 - t) * (1.0 - t))
                    + b * (2.0 * t * (1.0 - t))
                    + (b + q * r) * (t * t),
            );
        }
    }
    v.push(*at.last().unwrap());
    v
}
/// A smooth curve through places, `n` steps from each to the next.
pub fn flow(k: &[Vec3], n: usize) -> Vec<Vec3> {
    let g = |i: i64| k[i.clamp(0, k.len() as i64 - 1) as usize];
    let mut v = vec![];
    for i in 0..k.len() as i64 - 1 {
        for j in 0..n {
            let u = j as f64 / n as f64;
            let (a, b, c, d) = (g(i - 1), g(i), g(i + 1), g(i + 2));
            v.push(
                (b * 2.0
                    + (c - a) * u
                    + (a * 2.0 - b * 5.0 + c * 4.0 - d) * (u * u)
                    + (b * 3.0 - a - c * 3.0 + d) * (u * u * u))
                    * 0.5,
            );
        }
    }
    v.push(*k.last().unwrap());
    v
}
/// Where a mesh goes, as a scene file says it.
pub fn place(at: Vec3, f: Option<Frame>, scale: Option<Vec3>) -> String {
    let mut s = format!(r#""place":[{{"move_to":[{:.5},{:.5},{:.5}]"#, at.x, at.y, at.z);
    if let Some(k) = scale {
        s += &format!(r#","scale":[{:.4},{:.4},{:.4}]"#, k.x, k.y, k.z);
    }
    if let Some(f) = f {
        let (axis, degrees) = turn(&f);
        s += &format!(
            r#","turns":[{{"axis":[{:.5},{:.5},{:.5}],"degrees":{degrees:.3}}}]"#,
            axis.x, axis.y, axis.z
        );
    }
    s + "}]"
}
/// The one turn that takes x, y, z to a frame's side, up and along.
pub fn turn(f: &Frame) -> (Vec3, f64) {
    let (a, b, c) = (f.side, f.up, f.along);
    let cos = ((a.x + b.y + c.z - 1.0) / 2.0).clamp(-1.0, 1.0);
    let axis = vec3(b.z - c.y, c.x - a.z, a.y - b.x);
    if axis.length() > 1e-6 {
        return (axis.normalized(), cos.acos().to_degrees());
    }
    if cos > 0.0 {
        return (Z, 0.0);
    }
    let half = [a + X, b + Y, c + Z].into_iter().max_by(|a, b| a.length().total_cmp(&b.length()));
    (half.unwrap().normalized(), 180.0)
}
