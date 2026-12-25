//! Placing and moving shapes. The shared shape is intersected in its own space.

use spectra::{vec3, Aabb, Hit, Ray, Rng, Shape, Vec3};
use std::sync::Arc;

/// Unit quaternions with a dot product above this are within a degree or so.
const NEARLY: f64 = 1.0 - 5e-5;

/// A unit quaternion, scalar part `w`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quat {
    pub w: f64,
    pub v: Vec3,
}

impl Quat {
    pub const IDENTITY: Quat = Quat { w: 1.0, v: vec3(0.0, 0.0, 0.0) };
    /// Right-handed turn about `axis`.
    pub fn turn(axis: Vec3, degrees: f64) -> Quat {
        let (s, c) = (degrees.to_radians() * 0.5).sin_cos();
        Quat { w: c, v: axis.normalized() * s }
    }
    /// The rotation that takes x, y, z to these three orthonormal axes.
    pub fn from_axes(x: Vec3, y: Vec3, z: Vec3) -> Quat {
        let t = x.x + y.y + z.z;
        let (w, v) = if t > 0.0 {
            let s = (t + 1.0).sqrt() * 2.0;
            (0.25 * s, vec3(y.z - z.y, z.x - x.z, x.y - y.x) / s)
        } else if x.x > y.y && x.x > z.z {
            let s = (1.0 + x.x - y.y - z.z).sqrt() * 2.0;
            ((y.z - z.y) / s, vec3(0.25 * s, (y.x + x.y) / s, (z.x + x.z) / s))
        } else if y.y > z.z {
            let s = (1.0 + y.y - x.x - z.z).sqrt() * 2.0;
            ((z.x - x.z) / s, vec3((y.x + x.y) / s, 0.25 * s, (z.y + y.z) / s))
        } else {
            let s = (1.0 + z.z - x.x - y.y).sqrt() * 2.0;
            ((x.y - y.x) / s, vec3((z.x + x.z) / s, (z.y + y.z) / s, 0.25 * s))
        };
        Quat { w, v }
    }
    pub fn then(self, next: Quat) -> Quat {
        let (a, b) = (next, self);
        Quat { w: a.w * b.w - a.v.dot(b.v), v: b.v * a.w + a.v * b.w + a.v.cross(b.v) }
    }
    pub fn inverse(self) -> Quat {
        Quat { w: self.w, v: -self.v }
    }
    pub fn rotate(self, p: Vec3) -> Vec3 {
        let t = self.v.cross(p) * 2.0;
        p + t * self.w + self.v.cross(t)
    }
    /// Constant-speed interpolation along the shorter arc.
    pub fn slerp(self, o: Quat, f: f64) -> Quat {
        let dot = self.w * o.w + self.v.dot(o.v);
        let sign = 1f64.copysign(dot);
        // Within a degree or so the straight line, brought back to unit length,
        // is off by under a millionth of the turn, and needs no trigonometry.
        let (a, b) = if dot.abs() > NEARLY {
            (1.0 - f, f * sign)
        } else {
            let angle = dot.abs().acos();
            (((1.0 - f) * angle).sin() / angle.sin(), (f * angle).sin() / angle.sin() * sign)
        };
        let q = Quat { w: self.w * a + o.w * b, v: self.v * a + o.v * b };
        let n = 1.0 / (q.w * q.w + q.v.dot(q.v)).sqrt();
        Quat { w: q.w * n, v: q.v * n }
    }
}

/// Scale, then rotate, then translate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub translate: Vec3,
    pub rotate: Quat,
    pub scale: Vec3,
}

impl Pose {
    pub const IDENTITY: Pose =
        Pose { translate: vec3(0.0, 0.0, 0.0), rotate: Quat::IDENTITY, scale: vec3(1.0, 1.0, 1.0) };
    pub fn blend(self, o: Pose, f: f64) -> Pose {
        let mix = |a: Vec3, b: Vec3| a * (1.0 - f) + b * f;
        Pose {
            translate: mix(self.translate, o.translate),
            rotate: self.rotate.slerp(o.rotate, f),
            scale: mix(self.scale, o.scale),
        }
    }
    fn matrix(self) -> Affine {
        let (w, v, s) = (self.rotate.w, self.rotate.v, self.scale);
        let (x, y, z) = (v.x + v.x, v.y + v.y, v.z + v.z);
        let axes = [
            vec3(1.0 - y * v.y - z * v.z, x * v.y + z * w, x * v.z - y * w),
            vec3(x * v.y - z * w, 1.0 - x * v.x - z * v.z, y * v.z + x * w),
            vec3(x * v.z + y * w, y * v.z - x * w, 1.0 - x * v.x - y * v.y),
        ];
        Affine {
            cols: [axes[0] * s.x, axes[1] * s.y, axes[2] * s.z],
            inv_rows: [axes[0] / s.x, axes[1] / s.y, axes[2] / s.z],
            origin: self.translate,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Affine {
    cols: [Vec3; 3],
    inv_rows: [Vec3; 3],
    origin: Vec3,
}

impl Affine {
    pub const IDENTITY: Affine = {
        let axes = [vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0), vec3(0.0, 0.0, 1.0)];
        Affine { cols: axes, inv_rows: axes, origin: vec3(0.0, 0.0, 0.0) }
    };
    fn vector(&self, v: Vec3) -> Vec3 {
        self.cols[0] * v.x + self.cols[1] * v.y + self.cols[2] * v.z
    }
    pub fn point(&self, p: Vec3) -> Vec3 {
        self.vector(p) + self.origin
    }
    fn inv_vector(&self, v: Vec3) -> Vec3 {
        vec3(self.inv_rows[0].dot(v), self.inv_rows[1].dot(v), self.inv_rows[2].dot(v))
    }
    fn inv_point(&self, p: Vec3) -> Vec3 {
        self.inv_vector(p - self.origin)
    }
    /// Normals go by the inverse transpose.
    fn normal(&self, n: Vec3) -> Vec3 {
        (self.inv_rows[0] * n.x + self.inv_rows[1] * n.y + self.inv_rows[2] * n.z).normalized()
    }
    fn inv_det(&self) -> f64 {
        self.inv_rows[0].cross(self.inv_rows[1]).dot(self.inv_rows[2]).abs()
    }
}

/// Poses at increasing times; still outside the first and last key.
#[derive(Clone, Debug)]
pub(crate) enum Motion {
    Still(Affine),
    Keys {
        keys: Arc<[(f64, Pose)]>,
        /** one between each pair, where it is exact */
        arcs: Arc<[Option<Arc3>]>,
    },
}

/// The way from one pose to the next when it turns by a degree or less and
/// keeps its scale. `slerp` is then a straight line brought back to unit
/// length, so the rotation is one quadratic in time over another, and nine
/// polynomials replace the quaternions. Same matrix, a fifth of the work.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Arc3 {
    turn: [[Vec3; 3]; 3],
    size: [f64; 3],
    translate: [Vec3; 2],
    scale: Vec3,
}

impl Arc3 {
    fn between(a: Pose, b: Pose) -> Option<Arc3> {
        let dot = a.rotate.w * b.rotate.w + a.rotate.v.dot(b.rotate.v);
        if a.scale != b.scale || !(dot.abs() > NEARLY) {
            return None;
        }
        let sign = 1f64.copysign(dot);
        let p = [a.rotate.w, a.rotate.v.x, a.rotate.v.y, a.rotate.v.z];
        let q = [b.rotate.w * sign, b.rotate.v.x * sign, b.rotate.v.y * sign, b.rotate.v.z * sign];
        let d: [f64; 4] = std::array::from_fn(|i| q[i] - p[i]);
        // Any product of two components of p + f d, by powers of f.
        let mul = |i: usize, j: usize| [p[i] * p[j], p[i] * d[j] + d[i] * p[j], d[i] * d[j]];
        let sum = |terms: &[(f64, usize, usize)]| {
            terms.iter().fold([0.0; 3], |s, &(k, i, j)| {
                let m = mul(i, j);
                std::array::from_fn(|e| s[e] + k * m[e])
            })
        };
        const W: usize = 0;
        const X: usize = 1;
        const Y: usize = 2;
        const Z: usize = 3;
        let size = sum(&[(1.0, W, W), (1.0, X, X), (1.0, Y, Y), (1.0, Z, Z)]);
        let rows = [
            [
                sum(&[(1.0, W, W), (1.0, X, X), (-1.0, Y, Y), (-1.0, Z, Z)]),
                sum(&[(2.0, X, Y), (2.0, Z, W)]),
                sum(&[(2.0, X, Z), (-2.0, Y, W)]),
            ],
            [
                sum(&[(2.0, X, Y), (-2.0, Z, W)]),
                sum(&[(1.0, W, W), (-1.0, X, X), (1.0, Y, Y), (-1.0, Z, Z)]),
                sum(&[(2.0, Y, Z), (2.0, X, W)]),
            ],
            [
                sum(&[(2.0, X, Z), (2.0, Y, W)]),
                sum(&[(2.0, Y, Z), (-2.0, X, W)]),
                sum(&[(1.0, W, W), (-1.0, X, X), (-1.0, Y, Y), (1.0, Z, Z)]),
            ],
        ];
        let turn = std::array::from_fn(|power| {
            std::array::from_fn(|axis| {
                vec3(rows[axis][0][power], rows[axis][1][power], rows[axis][2][power])
            })
        });
        Some(Arc3 { turn, size, translate: [a.translate, b.translate], scale: a.scale })
    }
    #[inline]
    fn at(&self, f: f64) -> Affine {
        let k = 1.0 / (self.size[0] + f * (self.size[1] + f * self.size[2]));
        let axes: [Vec3; 3] = std::array::from_fn(|i| {
            (self.turn[0][i] + (self.turn[1][i] + self.turn[2][i] * f) * f) * k
        });
        let s = self.scale;
        let one = vec3(1.0, 1.0, 1.0);
        Affine {
            cols: if s == one { axes } else { [axes[0] * s.x, axes[1] * s.y, axes[2] * s.z] },
            inv_rows: if s == one { axes } else { [axes[0] / s.x, axes[1] / s.y, axes[2] / s.z] },
            origin: self.translate[0] * (1.0 - f) + self.translate[1] * f,
        }
    }
}

/// One shape placed in the world, perhaps moving while the shutter is open.
#[derive(Clone)]
pub struct Instance {
    pub(crate) shape: Arc<dyn Shape>,
    pub(crate) motion: Motion,
    bounds: Option<Aabb>,
    shutter: (f64, f64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MotionError {
    NoKeys,
    TimesNotIncreasing { key: usize },
    ZeroScale { key: usize },
}

impl std::fmt::Display for MotionError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            MotionError::NoKeys => write!(f, "motion needs at least one key"),
            MotionError::TimesNotIncreasing { key } => {
                write!(f, "key {key} is not later than the key before it")
            }
            MotionError::ZeroScale { key } => {
                write!(f, "key {key} has a scale of zero on some axis; use a positive number")
            }
        }
    }
}

impl Instance {
    pub fn still(shape: Arc<dyn Shape>, pose: Pose) -> Result<Instance, MotionError> {
        Self::moving(shape, vec![(0.0, pose)], (0.0, 0.0))
    }

    /// `shutter` is the interval that `bounds` must cover, in seconds.
    pub fn moving(
        shape: Arc<dyn Shape>,
        keys: Vec<(f64, Pose)>,
        shutter: (f64, f64),
    ) -> Result<Instance, MotionError> {
        if keys.is_empty() {
            return Err(MotionError::NoKeys);
        }
        if let Some(i) = keys.windows(2).position(|w| w[1].0 <= w[0].0) {
            return Err(MotionError::TimesNotIncreasing { key: i + 1 });
        }
        if let Some(key) =
            keys.iter().position(|(_, p)| p.scale.to_array().iter().any(|s| !(s.abs() > 0.0)))
        {
            return Err(MotionError::ZeroScale { key });
        }
        let first = pose_at(&keys, shutter.0);
        let still =
            keys.windows(2).all(|w| w[1].0 <= shutter.0 || w[0].0 >= shutter.1 || w[0].1 == w[1].1);
        let motion = if still { Motion::Still(first.matrix()) } else { Motion::keys(keys) };
        let bounds = shape.bounds().map(|b| swept_bounds(&motion, b, shutter));
        Ok(Instance { shape, motion, bounds, shutter })
    }

    /// The box around `part` of the shape while the shutter is open.
    pub(crate) fn sweep(&self, part: Aabb) -> Aabb {
        swept_bounds(&self.motion, part, self.shutter)
    }
    fn at(&self, time: f64) -> Affine {
        self.motion.at(time)
    }
    /// How far any part of the shape gets from where it was when the shutter opened.
    pub(crate) fn travel(&self) -> f64 {
        if matches!(self.motion, Motion::Still(_)) {
            return 0.0;
        }
        let Some(b) = self.shape.bounds() else { return f64::INFINITY };
        let (a, z) = self.shutter;
        let corners = |m: Affine| {
            [0, 1, 2, 3, 4, 5, 6, 7].map(|i| {
                m.point(vec3(
                    if i & 1 == 0 { b.min.x } else { b.max.x },
                    if i & 2 == 0 { b.min.y } else { b.max.y },
                    if i & 4 == 0 { b.min.z } else { b.max.z },
                ))
            })
        };
        let first = corners(self.motion.at(a));
        (1..=16)
            .flat_map(|k| {
                let now = corners(self.motion.at(a + (z - a) * k as f64 / 16.0));
                [0, 1, 2, 3, 4, 5, 6, 7].map(|i| (now[i] - first[i]).length())
            })
            .fold(0.0, f64::max)
    }
    /// A point of the world at `time` in the shape's own space, and the way each
    /// of the shape's own axes points in the world, as long as one unit is there.
    pub fn own(&self, p: Vec3, time: f64) -> (Vec3, [Vec3; 3]) {
        let m = self.motion.at(time);
        (m.inv_point(p), m.cols)
    }
    /// Where a point that is on the shape at `time` was when the shutter opened.
    pub(crate) fn at_rest(&self, p: Vec3, time: f64) -> Vec3 {
        match &self.motion {
            Motion::Still(_) => p,
            m => m.at(self.shutter.0).point(m.at(time).inv_point(p)),
        }
    }
}

impl Motion {
    fn keys(keys: Vec<(f64, Pose)>) -> Motion {
        Motion::Keys {
            arcs: keys.windows(2).map(|w| Arc3::between(w[0].1, w[1].1)).collect(),
            keys: keys.into(),
        }
    }
    pub fn at(&self, time: f64) -> Affine {
        let (keys, arcs) = match self {
            Motion::Still(m) => return *m,
            Motion::Keys { keys, arcs } => (keys, arcs),
        };
        let i = keys.partition_point(|k| k.0 <= time);
        if i > 0 && i < keys.len() {
            if let Some(arc) = &arcs[i - 1] {
                let (a, b) = (keys[i - 1].0, keys[i].0);
                return arc.at((time - a) / (b - a));
            }
        }
        pose_at(keys, time).matrix()
    }
}

impl Affine {
    /// The ray in the shape's space, and how much longer it is there.
    pub fn local(&self, ray: &Ray) -> (Ray, f64) {
        let d = self.inv_vector(ray.dir);
        let len = d.length();
        (
            Ray {
                origin: self.inv_point(ray.origin),
                dir: d / len,
                t_max: ray.t_max * len,
                time: ray.time,
            },
            len,
        )
    }
    /// A hit in the shape's space as the world sees it, `t` along the world's ray.
    pub fn world(&self, h: Hit, t: f64) -> Hit {
        Hit { t, p: self.point(h.p), ng: self.normal(h.ng), ns: self.normal(h.ns), ..h }
    }
}

fn pose_at(keys: &[(f64, Pose)], time: f64) -> Pose {
    let i = keys.partition_point(|k| k.0 <= time);
    if i == 0 {
        return keys[0].1;
    }
    if i == keys.len() {
        return keys[i - 1].1;
    }
    let ((t0, a), (t1, b)) = (keys[i - 1], keys[i]);
    a.blend(b, (time - t0) / (t1 - t0))
}

/// Union of boxes at many instants, padded by the largest step a corner takes
/// between them, which covers the arc that a turning corner bulges out by.
fn swept_bounds(motion: &Motion, b: Aabb, shutter: (f64, f64)) -> Aabb {
    let corners: Vec<Vec3> = (0..8)
        .map(|i| {
            vec3(
                if i & 1 == 0 { b.min.x } else { b.max.x },
                if i & 2 == 0 { b.min.y } else { b.max.y },
                if i & 4 == 0 { b.min.z } else { b.max.z },
            )
        })
        .collect();
    let place = |m: &Affine| corners.iter().map(|&c| m.point(c)).collect::<Vec<_>>();
    let keys = match motion {
        Motion::Still(m) => return place(m).into_iter().fold(Aabb::EMPTY, Aabb::with),
        Motion::Keys { keys, .. } => keys,
    };
    const STEPS: usize = 64;
    let inside = keys.iter().map(|k| k.0).filter(|t| *t > shutter.0 && *t < shutter.1);
    let mut times: Vec<f64> = (0..=STEPS)
        .map(|i| shutter.0 + (shutter.1 - shutter.0) * i as f64 / STEPS as f64)
        .chain(inside)
        .collect();
    times.sort_by(f64::total_cmp);
    let placed: Vec<Vec<Vec3>> = times.iter().map(|&t| place(&pose_at(keys, t).matrix())).collect();
    let step = placed
        .windows(2)
        .flat_map(|w| w[0].iter().zip(&w[1]).map(|(a, b)| (*b - *a).length()))
        .fold(0.0, f64::max);
    let all = placed.into_iter().flatten().fold(Aabb::EMPTY, Aabb::with);
    let pad = vec3(step, step, step) * 0.5;
    Aabb { min: all.min - pad, max: all.max + pad }
}

impl Shape for Instance {
    fn bounds(&self) -> Option<Aabb> {
        self.bounds
    }
    fn hit(&self, ray: &Ray) -> Option<Hit> {
        let m = self.at(ray.time);
        let (local, len) = m.local(ray);
        let h = self.shape.hit(&local)?;
        Some(m.world(h, h.t / len))
    }
    fn occludes(&self, ray: &Ray) -> bool {
        self.shape.occludes(&self.at(ray.time).local(ray).0)
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    fn can_sample(&self) -> bool {
        self.shape.can_sample()
    }
    fn sample(&self, from: Vec3, time: f64, rng: &mut Rng) -> Option<(Vec3, f64)> {
        let m = self.at(time);
        let (d, pdf) = self.shape.sample(m.inv_point(from), time, rng)?;
        let dir = m.vector(d).normalized();
        Some((dir, pdf * stretch(&m, dir)))
    }
    fn sample_point(&self, time: f64, rng: &mut Rng) -> Option<(Hit, f64)> {
        let (h, pdf) = self.shape.sample_point(time, rng)?;
        let m = self.at(time);
        // Area grows by the determinant times the length of the moved normal.
        let n = m.inv_rows[0] * h.ng.x + m.inv_rows[1] * h.ng.y + m.inv_rows[2] * h.ng.z;
        Some((
            Hit { p: m.point(h.p), ng: m.normal(h.ng), ns: m.normal(h.ns), ..h },
            pdf * m.inv_det() / n.length(),
        ))
    }
    fn pdf(&self, from: Vec3, dir: Vec3, time: f64) -> f64 {
        let m = self.at(time);
        self.shape.pdf(m.inv_point(from), m.inv_vector(dir).normalized(), time) * stretch(&m, dir)
    }
}

/// Local solid angle per world solid angle around the world direction `dir`.
fn stretch(m: &Affine, dir: Vec3) -> f64 {
    m.inv_det() / m.inv_vector(dir).length().powi(3)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matrix_and_inverse_agree_with_the_quaternion() {
        let pose = Pose {
            translate: vec3(1.0, 2.0, 3.0),
            rotate: Quat::turn(vec3(1.0, 2.0, -0.5), 77.0),
            scale: vec3(0.5, 2.0, 3.0),
        };
        let m = pose.matrix();
        for p in [vec3(1.0, 0.0, 0.0), vec3(0.3, -0.7, 0.2)] {
            let scaled = vec3(p.x * 0.5, p.y * 2.0, p.z * 3.0);
            assert!((m.point(p) - (pose.rotate.rotate(scaled) + pose.translate)).length() < 1e-14);
            assert!((m.inv_point(m.point(p)) - p).length() < 1e-14);
        }
    }
    #[test]
    fn a_short_arc_is_what_its_poses_say() {
        let pose = |deg: f64, x: f64| Pose {
            translate: vec3(x, 2.0, -x),
            rotate: Quat::turn(vec3(1.0, 2.0, -0.5), deg),
            scale: vec3(0.5, 2.0, 3.0),
        };
        let keys = vec![(0.0, pose(77.0, 0.0)), (0.5, pose(77.9, 0.3)), (1.0, pose(77.1, 1.0))];
        let m = Motion::keys(keys.clone());
        let Motion::Keys { arcs, .. } = &m else { panic!() };
        assert!(arcs.iter().all(Option::is_some));
        for t in [0.0, 0.1, 0.49, 0.5, 0.77, 0.999] {
            let (a, b) = (m.at(t), pose_at(&keys, t).matrix());
            for p in [vec3(1.0, -2.0, 0.5), vec3(0.0, 0.3, 4.0)] {
                assert!((a.point(p) - b.point(p)).length() < 1e-14 * 10.0);
                assert!((a.inv_point(p) - b.inv_point(p)).length() < 1e-14 * 10.0);
            }
        }
    }
    #[test]
    fn short_and_long_way_of_turning_agree() {
        let (a, b) = (Quat::turn(vec3(0.0, 0.0, 1.0), 10.0), Quat::turn(vec3(0.0, 0.0, 1.0), 11.1));
        for f in [0.1, 0.25, 0.5, 0.9] {
            let want = Quat::turn(vec3(0.0, 0.0, 1.0), 10.0 + 1.1 * f);
            assert!(
                (a.slerp(b, f).rotate(vec3(1.0, 0.0, 0.0)) - want.rotate(vec3(1.0, 0.0, 0.0)))
                    .length()
                    < 1e-6
            );
        }
    }
}
