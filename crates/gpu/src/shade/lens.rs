//! The camera: where a path starts, and the same run backwards.

use super::*;
use kernel::bundle;

pub(super) fn offset(x: F, half: F) -> F {
    // Triangle filter by inverting its distribution.
    let low = x.lt(0.5);
    let e = select(low, 2.0 * x, 2.0 - 2.0 * x).max(0.0).sqrt();
    select(half.le(0.5), x, 0.5 + half * select(low, e - 1.0, 1.0 - e))
}

/// Four wavelengths, denser where the eye is sensitive, as in `spectra`.
pub(super) fn lanes(x: F) -> Lanes {
    let at: S4 = std::array::from_fn(|i| {
        let v = x + i as f32 * 0.25;
        let v = v - v.floor();
        let z = 0.856_910_6 - 1.827_502 * v;
        let atanh = 0.5 * ln((1.0 + z) / (1.0 - z));
        ((538.0 - 360.0) - atanh * (1.0 / 0.0072)).clamp(0.0, 469.999_97)
    });
    Lanes { past: at }
}

/// A point of the iris, in the camera's own axes, and its weight: the opening
/// is as large as a circle, but not reached as evenly.
pub(super) fn iris((a, b): (F, F)) -> (V3, F) {
    let ((sin, cos), r) = (sin_cos_turns(a), b.sqrt() * CAMERA.at(cam::RADIUS));
    if !needs().blades {
        return (v3(r * cos, r * sin, 0.0), f(1.0));
    }
    let c = |k: u32| CAMERA.at(k);
    // From the middle of the blade, in turns.
    let x = (a - c(cam::TURN)) * c(cam::BLADES);
    let off = (x - x.floor() - 0.5).abs() / c(cam::BLADES);
    let straight = c(cam::EDGE) / sin_cos_turns(off).1;
    let rim = straight + (1.0 - straight) * c(cam::ROUND);
    let r = r * rim / c(cam::MEAN).sqrt();
    (v3(r * cos, r * sin, 0.0), rim * rim / c(cam::MEAN))
}
/// Where light paths look into the lens.
pub(super) fn opening(at: (F, F)) -> (V3, F) {
    if needs().glass_lens {
        (front(at), f(1.0))
    } else {
        iris(at)
    }
}
/// cos⁴ falloff behind the lens, and bellows loss.
pub(super) fn falloff(x: F, y: F, p: V3) -> F {
    let (back, focal) = (CAMERA.at(cam::BACK), CAMERA.at(cam::FOCAL));
    let fall = back / (v3(-x, -y, -back) - p).length();
    fall * fall * fall * fall * (focal / back) * (focal / back)
}
/// The same for a place, such as a point of the iris.
pub(super) fn place_of_camera(p: V3) -> V3 {
    out_of_camera(p) + vec_f(&CAMERA, cam::EYE)
}
pub(super) fn out_of_camera(v: V3) -> V3 {
    vec_f(&CAMERA, cam::RIGHT) * v.x
        + vec_f(&CAMERA, cam::UP) * v.y
        + vec_f(&CAMERA, cam::FORWARD) * v.z
}

bundle! {
    /// Where on film (0 to 1 across the frame) the lens images a point seen
    /// through one spot of the iris, and what a camera path there would weigh
    /// times the film area one steradian covers. 0 behind the camera.
    pub(super) struct Imaged { x: F, y: F, weight: F }
}
/// `start` run backwards, for the point `p` of the opening.
pub(super) fn film_point(q: V3, p: V3, l: Lanes, time: Time) -> Imaged {
    if !needs().glass_lens {
        return ideal(q, p, time);
    }
    let q = filmed(time, q, |at| at.back(q)) - vec_f(&CAMERA, cam::EYE);
    onto_film(
        v3(
            q.dot(vec_f(&CAMERA, cam::RIGHT)),
            q.dot(vec_f(&CAMERA, cam::UP)),
            q.dot(vec_f(&CAMERA, cam::FORWARD)),
        ),
        p,
        l,
    )
}
/// The same for an ideal lens.
pub(super) fn ideal(q: V3, p: V3, time: Time) -> Imaged {
    let q = filmed(time, q, |at| at.back(q));
    let c = |k: u32| CAMERA.at(k);
    let d = q - place_of_camera(p);
    let ahead = d.dot(vec_f(&CAMERA, cam::FORWARD));
    let (back, focus, width, height) = (c(cam::BACK), c(cam::FOCUS), c(cam::WIDTH), c(cam::HEIGHT));
    let x = back * (d.dot(vec_f(&CAMERA, cam::RIGHT)) / ahead + p.x / focus);
    let y = back * (d.dot(vec_f(&CAMERA, cam::UP)) / ahead + p.y / focus);
    let cos = ahead / d.length();
    let weight = falloff(x, y, p) * (back * back) / (width * height * cos * cos * cos);
    Imaged {
        x: x / width + 0.5,
        y: 0.5 - y / height,
        weight: select(ahead.gt(0.0), weight, f(0.0)),
    }
}
