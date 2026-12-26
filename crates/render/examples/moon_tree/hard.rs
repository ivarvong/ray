//! Helmet, pack, gloves, boots, rings: what is not loose cloth. Each is modelled in the axes of
//! its bone as cut and moved with it.
use crate::kit::*;
use crate::pose::*;
use crate::solids::*;
use crate::vector::{vec3, Vec3};
use std::f64::consts::PI;

// ------------------------------------------------------------------ helmet, from its middle
const BALL: Vec3 = vec3(0.152, 0.170, 0.166);
/// Above 0 where the visor's opening is: wide at eye level, to behind the ears.
fn open(e: Vec3) -> f64 {
    let z = e.z + 0.006;
    e.y + 0.030 - 7.0 * z * z - 220.0 * z * z * z * z
}
pub fn helmet(p: Vec3) -> f64 {
    let e = p - CRANE;
    let ball = ellipsoid(e, BALL);
    let edge = open(e) / (1.0 + (14.0 * e.z).powi(2)).sqrt();
    let mut d = cap(ball, edge, 0.006);
    // The rim of the visor's opening, a soft bead.
    d = cup(d, (ball - 0.001).hypot(edge) - 0.0075, 0.008);
    // A shade over the brow.
    // A flat spine from front to back, let into the shell.
    d = groove(d, e.x.abs() - 0.034, 0.0016, 0.004 * ease(0.02, -0.02, edge));
    // Pivots of the visor.
    let s = vec3(e.x.abs(), e.y, e.z);
    let hub = s - vec3(0.143, -0.050, -0.008);
    let flat = (hub.y.hypot(hub.z) - 0.030).max(hub.x.abs() - 0.013);
    d = cup(d, flat, 0.006);
    // The bottom goes into the ring.
    cap(d, -(e.z + 0.150), 0.01)
}
pub fn visor(p: Vec3) -> f64 {
    let e = p - CRANE;
    cap(ellipsoid(e, BALL - vec3(0.0035, 0.0035, 0.0035)), -open(e) - 0.012, 0.004)
}
/// Lamp pods at the temples and the joints' dark parts.
pub fn pods(p: Vec3) -> f64 {
    let e = p - CRANE;
    let s = vec3(e.x.abs(), e.y, e.z);
    let q = s - vec3(0.150, -0.030, 0.062);
    // Laid along the shell.
    let (a, b) = 0.42f64.sin_cos();
    let q = vec3(q.x * b + q.z * a, q.y, q.z * b - q.x * a);
    let pod = slab(q, vec3(0.0, 0.0, 0.0), vec3(0.013, 0.042, 0.017), 0.011);
    let hub = s - vec3(0.157, -0.050, -0.008);
    pod.min((hub.y.hypot(hub.z) - 0.019).max(hub.x.abs() - 0.004))
}
// ------------------------------------------------------------------ torso, from the waist joint
/// The neck ring, laid back a little with the head.
const NECK_WAY: Vec3 = vec3(0.0, -0.25, 0.96825);
const NECK_AT: Vec3 = vec3(0.0, 0.000, 0.487);
/// The soft joint from the ring to the helmet, in folds; `head` is the helmet's middle.
pub fn bellows(p: Vec3, head: Vec3) -> f64 {
    let (d, t) = limb(p, NECK_AT, head, 0.136, 0.136);
    let d = d - 0.004 * (t * 34.0).cos();
    cap(cap(d, t * 0.17 - 0.12, 0.004), 0.004 - t * 0.17, 0.004)
}
pub fn neck(p: Vec3) -> f64 {
    let way = NECK_WAY;
    let c = NECK_AT;
    ring(p, c, way, 0.143, 0.013, 0.013, 0.005).min(ring(
        p,
        c + way * 0.024,
        way,
        0.139,
        0.006,
        0.010,
        0.004,
    ))
}
const PACK: Vec3 = vec3(0.86, 1.0, 0.82);
/// The pack: slim, narrower to the bottom, its edges cut slant.
fn pack_body(p: Vec3) -> f64 {
    let c = vec3(0.0, -0.212, 0.235);
    let q = p - c;
    // Drawn a size larger than it is worn.
    let q = vec3(q.x / PACK.x, q.y, (q.z + 0.035) / PACK.z);
    let w = mix(0.158, 0.192, ease(-0.30, 0.10, q.z));
    let deep = mix(0.060, 0.078, ease(-0.30, 0.05, q.z));
    let d = slab(q, vec3(0.0, 0.0, 0.0), vec3(w, deep, 0.300), 0.026);
    // Slants along the back's edges, and at top and bottom.
    let back = -q.y;
    let d = cap(d, (q.x.abs() - w) * 0.62 + (back - deep) * 0.785 + 0.040, 0.020);
    let d = cap(d, (q.z - 0.300) * 0.55 + (back - deep) * 0.835 + 0.050, 0.030);
    cap(d, (-q.z - 0.300) * 0.50 + (back - deep) * 0.866 + 0.040, 0.030)
}
pub fn pack(p: Vec3) -> f64 {
    let q = p - vec3(0.0, -0.212, 0.235);
    let q = vec3(q.x / PACK.x, q.y, (q.z + 0.035) / PACK.z);
    let mut d = pack_body(p);
    // A soft cover: it swells between its seams.
    let back = ease(0.0, -0.05, q.y);
    let cell = |x: f64, half: f64| (1.0 - (x / half).powi(2)).max(0.0);
    d -= 0.006 * cell(q.x, 0.17) * cell(q.z - 0.02, 0.22) * back;
    // Lid, a hatch on the back, seams.
    d = groove(d, q.z - 0.165, 0.0025, 0.007);
    d = groove(d, q.z + 0.190, 0.0025, 0.007);
    let hatch = slab(vec3(q.x, 0.0, q.z), vec3(0.0, 0.0, -0.012), vec3(0.112, 1.0, 0.150), 0.022);
    d = groove(d, if q.y < -0.02 { hatch } else { 1.0 }, 0.0020, 0.005);
    // Slack in the cover.
    d + 0.0022 * rough(p.x * 16.0, p.y * 16.0, p.z * 11.0, 3)
        - 0.0018
            * (1.0 - 2.4 * noise(p.x * 8.0 + 4.0, p.y * 8.0, p.z * 17.0).abs()).max(0.0).powi(2)
}
/// Dark hard things on the pack: its frame and foot, a grille, a rail, the hose fittings.
pub fn frame(p: Vec3) -> f64 {
    let q = p - vec3(0.0, -0.212, 0.235);
    let q = vec3(q.x / PACK.x, q.y, (q.z + 0.035) / PACK.z);
    // The plate between pack and back.
    let mut d = slab(q, vec3(0.0, 0.082, -0.005), vec3(0.150, 0.026, 0.27), 0.012);
    // A cooling grille across the lid's back: slats.
    let grille = slab(q, vec3(0.0, -0.052, 0.222), vec3(0.090, 0.018, 0.026), 0.006);
    let grille = grille.max(
        -(((q.z * 1.0 - 0.222) / 0.0125 - ((q.z - 0.222) / 0.0125).round()).abs() * 0.0125
            - 0.0022)
            .max(-q.y - 0.10)
            .max(-(q.y + 0.066))
            * -1.0
            * -1.0,
    );
    d = d.min(grille);
    // The rail to lift it by.
    for s in [-1.0, 1.0] {
        d = d.min(
            limb(q, vec3(0.095 * s, -0.035, 0.280), vec3(0.080 * s, -0.045, 0.328), 0.0085, 0.0085)
                .0,
        );
    }
    d = d.min(limb(q, vec3(-0.080, -0.045, 0.328), vec3(0.080, -0.045, 0.328), 0.0085, 0.0085).0);
    // Bottles' ends under it.
    for s in [-1.0, 1.0] {
        let c = vec3(0.070 * s, -0.004, -0.292);
        let e = q - c;
        d = d.min(cap(vec3(e.x, e.y, 0.0).length() - 0.040, e.z.abs() - 0.026, 0.012));
    }
    d
}
/// Hoses from the pack's lower sides round to the chest, ribbed.
pub fn hoses(p: Vec3) -> f64 {
    let mut d = 1e9f64;
    for s in [-1.0, 1.0] {
        // From the pack's side, round under the arm, to the box on the chest.
        let keys = [
            vec3(0.140, -0.215, 0.110),
            vec3(0.205, -0.170, 0.098),
            vec3(0.236, -0.060, 0.085),
            vec3(0.226, 0.060, 0.092),
            vec3(0.165, 0.158, 0.125),
            vec3(0.070, 0.186, 0.170),
        ];
        let at = |t: f64| {
            let x = (t * 5.0).min(4.9999);
            let i = x as usize;
            let u = x - i as f64;
            let g = |k: i64| keys[k.clamp(0, 5) as usize];
            let (a, b, c, d) = (g(i as i64 - 1), g(i as i64), g(i as i64 + 1), g(i as i64 + 2));
            let q = (b * 2.0
                + (c - a) * u
                + (a * 2.0 - b * 5.0 + c * 4.0 - d) * (u * u)
                + (b * 3.0 - a - c * 3.0 + d) * (u * u * u))
                * 0.5;
            vec3(q.x * s, q.y, q.z)
        };
        let n = 26;
        for i in 0..n {
            let (e, t) =
                limb(p, at(i as f64 / n as f64), at((i + 1) as f64 / n as f64), 0.0145, 0.0145);
            let rib = ((i as f64 + t) * 2.0 * PI * 1.5).cos();
            d = d.min(e - 0.0014 * rib);
        }
    }
    d
}
/// The box on the chest that the hoses go to.
pub fn chest(p: Vec3) -> f64 {
    let q = p - vec3(0.0, 0.172, 0.195);
    let d = slab(q, vec3(0.0, 0.0, 0.0), vec3(0.085, 0.030, 0.052), 0.012);
    let d = groove(d, q.z - 0.018, 0.0015, 0.004);
    let knob = |x: f64| ((q.x - x).hypot(q.z + 0.018) - 0.011).max((q.y - 0.034).abs() - 0.008);
    d.min(knob(-0.045)).min(knob(0.0)).min(knob(0.045))
}
// ------------------------------------------------------------------ hands, from the wrist
/// The frame of a hand as cut: along the arm, across the palm (to the thumb), out of the palm's back.
fn hand_axes(s: usize) -> (Vec3, Vec3, Vec3) {
    let along = arm_way(s);
    let thumb = vec3(0.0, 1.0, 0.0);
    let back = if s == 0 { along.cross(thumb) } else { thumb.cross(along) } * -1.0;
    let out = vec3(if s == 0 { -1.0 } else { 1.0 }, 0.0, 0.0);
    (along, thumb, if back.dot(out) < 0.0 { -back } else { back })
}
pub fn glove(p: Vec3, s: usize) -> f64 {
    let (l, u, o) = hand_axes(s);
    let q = vec3(p.dot(u), p.dot(o), p.dot(l)); // to the thumb, out of the back, along
                                                // The palm: broad, padded on the back.
    let mut d = slab(q, vec3(0.002, 0.0, 0.055), vec3(0.046, 0.0225, 0.050), 0.0215);
    d = cup(d, slab(q, vec3(0.0, 0.010, 0.050), vec3(0.036, 0.018, 0.034), 0.014), 0.012);
    // Fingers, first to last, each a little more bent.
    let len = [0.082, 0.090, 0.084, 0.068];
    for (i, len) in len.iter().enumerate() {
        let k = i as f64;
        let mut a = vec3(0.0355 - 0.0235 * k, 0.002, 0.098 - 0.0035 * (k - 1.0).powi(2));
        let mut bend = 0.26 + 0.09 * k + if s == 0 { 0.0 } else { 0.10 };
        let fan = 0.07 - 0.05 * k;
        let mut r = if i == 3 { 0.0118 } else { 0.0132 };
        let mut f = 1e9f64;
        for (part, more) in [(0.45, 0.38), (0.31, 0.30), (0.24, 0.0)] {
            let way = vec3(fan, -bend.sin(), bend.cos());
            let b = a + way * (len * part);
            f = cup(f, limb(q, a, b, r, r - 0.0009).0, 0.004);
            a = b;
            r -= 0.0009;
            bend += more;
        }
        d = cup(d, f, 0.0055);
    }
    let base = vec3(0.036, -0.006, 0.030);
    let mid = base + vec3(0.026, -0.014, 0.034);
    let tip = mid + vec3(0.006, -0.012, 0.034);
    d = cup(
        d,
        cup(limb(q, base, mid, 0.0175, 0.0150).0, limb(q, mid, tip, 0.0145, 0.0120).0, 0.006),
        0.014,
    );
    // The wrist and its cuff, in folds.
    let r = vec3(q.x, q.y, 0.0).length();
    let wrist = cap(
        r - mix(0.047, 0.036, ease(-0.02, 0.035, q.z))
            - 0.0022 * (q.z * 480.0).sin() * ease(0.03, 0.01, q.z),
        (q.z - 0.012).abs() - 0.035,
        0.01,
    );
    d = cup(d, wrist, 0.018);
    d + 0.0008 * rough(q.x * 45.0, q.y * 45.0, q.z * 45.0, 2)
}
/// The gauntlet that goes over the sleeve, from the wrist back.
pub fn gauntlet(p: Vec3, s: usize) -> f64 {
    let l = arm_way(s);
    let h = p.dot(l);
    let q = p - l * h;
    let r = q.length();
    let wide = mix(0.052, 0.077, ease(0.0, -0.085, h))
        + 0.0016 * noise(p.x * 26.0, p.y * 26.0, p.z * 26.0);
    let tube = (r - wide).abs() - 0.0045;
    let d = cap(tube, (h + 0.045).abs() - 0.045, 0.006);
    let strap = cap((r - wide - 0.002).abs() - 0.0045, (h + 0.030).abs() - 0.010, 0.004);
    d.min(strap)
}
pub fn cuff(p: Vec3, s: usize) -> f64 {
    ring(p, arm_way(s) * -0.090, arm_way(s), 0.0770, 0.0085, 0.0065, 0.004)
}
// ------------------------------------------------------------------ boots, from the ankle; the sole is 0.118 below
pub fn boot(p: Vec3) -> f64 {
    let q = p + vec3(0.0, 0.0, 0.118);
    let w = mix(0.046, 0.057, ease(-0.06, 0.11, q.y));
    let foot = slab(q, vec3(0.0, 0.055, 0.060), vec3(w, 0.160, 0.056), 0.040);
    let shaft = limb(q, vec3(0.0, -0.012, 0.09), vec3(0.0, -0.004, 0.300), 0.070, 0.080).0;
    let shaft = cap(shaft, q.z - 0.300, 0.012);
    let d = cup(foot, shaft, 0.05);
    let bead = ring(q, vec3(0.0, -0.004, 0.288), vec3(0.0, 0.0, 1.0), 0.080, 0.011, 0.006, 0.005);
    d.min(bead) - 0.0030 * (q.z * 95.0).sin() * ease(0.10, 0.16, q.z) * ease(0.27, 0.24, q.z)
}
pub fn sole(p: Vec3) -> f64 {
    let q = p + vec3(0.0, 0.0, 0.118);
    let w = mix(0.052, 0.063, ease(-0.06, 0.11, q.y));
    let d = slab(q, vec3(0.0, 0.055, 0.0165), vec3(w, 0.168, 0.0165), 0.012);
    d.max(-((((q.y * 40.0).fract() + 1.0).fract() - 0.5).abs() * 0.025 - 0.004).max(q.z - 0.010))
}
