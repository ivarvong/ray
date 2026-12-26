//! The skeleton: where each bone is when the suit is cut (arms out, legs straight) and how the
//! figure stands. Metres, x to its right, y ahead, z up, soles at z = 0.
use crate::vector::{vec3, Vec3};
#[derive(Clone, Copy)]
pub struct M3(pub [Vec3; 3]); // columns
impl M3 {
    pub const ONE: M3 = M3([vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0), vec3(0.0, 0.0, 1.0)]);
    pub fn mul(&self, v: Vec3) -> Vec3 {
        self.0[0] * v.x + self.0[1] * v.y + self.0[2] * v.z
    }
    pub fn tmul(&self, v: Vec3) -> Vec3 {
        vec3(self.0[0].dot(v), self.0[1].dot(v), self.0[2].dot(v))
    }
    pub fn after(&self, o: &M3) -> M3 {
        M3([self.mul(o.0[0]), self.mul(o.0[1]), self.mul(o.0[2])])
    }
    pub fn about(axis: Vec3, a: f64) -> M3 {
        let r = |v| crate::kit::turned(v, axis, a);
        M3([r(M3::ONE.0[0]), r(M3::ONE.0[1]), r(M3::ONE.0[2])])
    }
    /// The smallest turn that takes a to b.
    pub fn between(a: Vec3, b: Vec3) -> M3 {
        let (a, b) = (a.normalized(), b.normalized());
        let c = a.cross(b);
        let l = c.length();
        if l < 1e-9 {
            return M3::ONE;
        }
        M3::about(c * (1.0 / l), l.atan2(a.dot(b)))
    }
}
#[derive(Clone, Copy)]
pub struct Bone {
    pub at: Vec3,
    pub turn: M3,
}
impl Bone {
    pub fn local(&self, p: Vec3) -> Vec3 {
        self.turn.tmul(p - self.at)
    }
    pub fn world(&self, q: Vec3) -> Vec3 {
        self.at + self.turn.mul(q)
    }
}
pub const PELVIS: usize = 0;
pub const TORSO: usize = 1;
pub const HEAD: usize = 2;
/// Of a side (0 left, 1 right).
pub const fn thigh(s: usize) -> usize {
    3 + 6 * s
}
pub const fn shin(s: usize) -> usize {
    4 + 6 * s
}
pub const fn foot(s: usize) -> usize {
    5 + 6 * s
}
pub const fn upper(s: usize) -> usize {
    6 + 6 * s
}
pub const fn fore(s: usize) -> usize {
    7 + 6 * s
}
pub const fn hand(s: usize) -> usize {
    8 + 6 * s
}
pub const BONES: usize = 15;
pub const THIGH: f64 = 0.435;
pub const SHIN: f64 = 0.415;
pub const UPPER: f64 = 0.285;
pub const FORE: f64 = 0.265;
const HIP_Z: f64 = 0.965;
const HIP_X: f64 = 0.102;
const WAIST: Vec3 = vec3(0.0, 0.0, 1.08);
pub const SHOULDER: Vec3 = vec3(0.190, -0.005, 1.455);
const NECK: Vec3 = vec3(0.0, 0.0, 1.560);
/// From the neck to the middle of the helmet.
pub const CRANE: Vec3 = vec3(0.0, 0.012, 0.150);

/// The pose at t: 0 as cut, 1 as it stands. A bone's own axes are those of the cut pose, its
/// origin the joint it hangs from; limbs hang along `rest_way`.
pub fn pose(t: f64) -> [Bone; BONES] {
    let r = |d: f64| d.to_radians() * t;
    let (ex, ey, ez) = (vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0), vec3(0.0, 0.0, 1.0));
    let mut b = [Bone { at: vec3(0.0, 0.0, 0.0), turn: M3::ONE }; BONES];
    // Hips over the right foot and pushed ahead, the right hip high.
    let pt = M3::about(ez, r(6.0)).after(&M3::about(ey, r(-7.5))).after(&M3::about(ex, r(1.0)));
    b[PELVIS] = Bone {
        at: vec3(0.075, 0.105, HIP_Z - 0.018) * t + vec3(0.0, 0.0, HIP_Z) * (1.0 - t),
        turn: pt,
    };
    // The back leans and the shoulders tilt the other way.
    let tt = M3::about(ez, r(0.0)).after(&M3::about(ey, r(4.5))).after(&M3::about(ex, r(16.0)));
    b[TORSO] = Bone { at: b[PELVIS].world(WAIST - vec3(0.0, 0.0, HIP_Z)), turn: tt };
    b[HEAD] = Bone {
        at: b[TORSO].world(NECK - WAIST),
        turn: tt.after(&M3::about(ez, r(3.0))).after(&M3::about(ex, r(35.0))),
    };
    for s in 0..2 {
        let k = if s == 0 { -1.0 } else { 1.0 };
        let mix = |a: Vec3, c: Vec3| a * (1.0 - t) + c * t;
        let hip = b[PELVIS].world(vec3(k * HIP_X, 0.0, 0.0));
        // The right leg bears; the left is a step ahead and to the side, its knee loose.
        let ankle0 = vec3(k * (HIP_X + 0.045), 0.0, HIP_Z - THIGH - SHIN + 0.0015);
        let ankle1 = if s == 1 { vec3(0.110, -0.010, 0.118) } else { vec3(-0.215, 0.235, 0.122) };
        let ankle = mix(ankle0, ankle1);
        let pole = mix(
            vec3(0.0, 1.0, 0.0),
            if s == 1 { vec3(0.10, 1.0, 0.0) } else { vec3(-0.42, 1.0, 0.0) },
        );
        let knee = joint(hip, ankle, THIGH, SHIN, pole);
        let down = vec3(k * 0.045, 0.0, -0.848).normalized();
        let a = M3::between(b[PELVIS].turn.mul(down), knee - hip).after(&b[PELVIS].turn);
        b[thigh(s)] = Bone { at: hip, turn: a };
        let c = M3::between(a.mul(down), ankle - knee).after(&a);
        b[shin(s)] = Bone { at: knee, turn: c };
        b[foot(s)] = Bone {
            at: ankle,
            turn: M3::about(ez, if s == 1 { r(-14.0) } else { r(27.0) })
                .after(&M3::about(ex, if s == 1 { 0.0 } else { r(-2.0) })),
        };
        // Arms.
        let sh = b[TORSO].world(vec3(k * SHOULDER.x, SHOULDER.y, SHOULDER.z) - WAIST);
        let out = arm_way(s);
        let (u1, f1) = if s == 1 {
            (vec3(0.52, -0.22, -0.84), vec3(0.12, 0.26, -0.95))
        } else {
            (vec3(-0.40, -0.26, -0.88), vec3(-0.13, 0.30, -0.94))
        };
        let u = mix(out, u1.normalized()).normalized();
        let f = mix(out, f1.normalized()).normalized();
        let a = M3::between(b[TORSO].turn.mul(out), u).after(&b[TORSO].turn);
        b[upper(s)] = Bone { at: sh, turn: a };
        let el = sh + u * UPPER;
        let c = M3::between(a.mul(out), f).after(&a);
        b[fore(s)] = Bone { at: el, turn: c };
        // The wrist gives a little, and the palm turns in to the thigh.
        let h = M3::about(f, k * r(-18.0)).after(&M3::about(ex, r(4.0))).after(&c);
        b[hand(s)] = Bone { at: el + f * FORE, turn: h };
    }
    b
}
/// Which way an arm points as cut.
pub fn arm_way(s: usize) -> Vec3 {
    let (a, b) = 40f64.to_radians().sin_cos();
    vec3(if s == 0 { -a } else { a }, 0.0, -b)
}
pub fn leg_way(s: usize) -> Vec3 {
    vec3(if s == 0 { -0.045 } else { 0.045 }, 0.0, -0.848).normalized()
}
fn joint(a: Vec3, c: Vec3, l1: f64, l2: f64, pole: Vec3) -> Vec3 {
    let d = (c - a).length().min(l1 + l2 - 1e-4);
    let w = (c - a).normalized();
    let x = (d * d + l1 * l1 - l2 * l2) / (2.0 * d);
    let h = (l1 * l1 - x * x).max(0.0).sqrt();
    a + w * x + (pole - w * pole.dot(w)).normalized() * h
}
