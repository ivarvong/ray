//! A real lens, `look::lens` surface by surface. Lens space: z runs from the
//! film (0) towards the scene, x and y as in the camera, so film positions are
//! mirrored in both. None of this is built for the ideal lens.

use super::*;
use kernel::bundle;

/// One over the square, in µm⁻², of the wavelength a ray is bent as: its first,
/// where colours part, else the green line lenses are designed at.
fn colour(l: Lanes) -> F {
    if !needs().fringes {
        return f(glass::DESIGN);
    }
    let um = (l.past[0] + 360.0) * 1e-3;
    1.0 / (um * um)
}

bundle! { struct Passed { ok: B, o: V3, d: V3 } }
/// Through every surface, towards the scene (`out`) or towards the film.
fn pass(o: V3, d: V3, colour: F, out: B) -> Passed {
    call(
        "lens_pass",
        |(o, d, colour, out): (V3, V3, F, B)| {
            let n = LENS.at(glass::SURFACES).to_u();
            again((u(0), Passed { ok: b(true), o, d }), |(k, p)| {
                let at = glass::FIRST + select(out, k, n - 1 - k) * glass::STRIDE;
                let w = |i: u32| LENS.at(at + i);
                let (z, c) = (w(glass::Z), w(glass::BEND));
                // From the vertex: c·|p|² + 2·p.z = 0 is a sphere through it, and the
                // smaller root the cap by it, however flat.
                let o = v3(p.o.x, p.o.y, p.o.z - z);
                let half = c * o.dot(p.d) + p.d.z;
                let rest = c * o.dot(o) + 2.0 * o.z;
                let q = half * half - c * rest;
                let t = -rest / (half + q.max(0.0).sqrt().with_sign(half));
                let hit = o + p.d * t;
                let r2 = hit.x * hit.x + hit.y * hit.y;
                let next = pick(
                    c.eq(0.0),
                    || Passed { ok: iris_passes(hit.x, hit.y, r2), o: hit, d: p.d },
                    || {
                        let n = v3(c * hit.x, c * hit.y, 1.0 + c * hit.z);
                        let n = n * -(f(1.0).with_sign(n.dot(p.d)));
                        let index = |i: u32| w(i) + w(i + 1) * colour;
                        let (front, back) = (index(glass::FRONT), index(glass::BACK));
                        let e = select(out, back / front, front / back);
                        let cos = -n.dot(p.d);
                        let c2t = 1.0 - (1.0 - cos) * (1.0 + cos) * e * e;
                        let d = (p.d * e + n * (e * cos - c2t.max(0.0).sqrt())).normalized();
                        Passed { ok: q.ge(0.0) & c2t.gt(0.0) & r2.le(w(glass::HALF2)), o: hit, d }
                    },
                );
                (
                    next.ok & (k + 1).lt(n),
                    (k + 1, Passed { o: v3(next.o.x, next.o.y, next.o.z + z), ..next }),
                )
            })
            .1
        },
        (o, d, colour, out),
    )
}

/// Whether the stop lets a point through, `r2` from the axis squared.
fn iris_passes(x: F, y: F, r2: F) -> B {
    let r = (r2 * CAMERA.at(cam::MEAN)).sqrt() / LENS.at(glass::STOP);
    if !needs().blades {
        return r.le(1.0);
    }
    // Along the middle of the blade it is under, of all the largest.
    let along = count(CAMERA.at(cam::BLADES).to_u(), f(0.0), |k, m: F| {
        m.max(x * LENS.at(glass::AXES + k * 2) + y * LENS.at(glass::AXES + 1 + k * 2))
    });
    let straight = CAMERA.at(cam::EDGE) * r2.sqrt() / along.max(1e-12);
    r.le(straight + (1.0 - straight) * CAMERA.at(cam::ROUND))
}

bundle! { /** A ray in the camera's axes from the front of the lens. */ pub(super) struct Sent { ok: B, o: V3, d: V3, weight: F } }
/// From the film point imaged at `x` right and `y` up.
pub(super) fn from_film(x: F, y: F, (a, b): (F, F), l: Lanes) -> Sent {
    let film = v3(-x, -y, 0.0);
    let r = (x * x + y * y).sqrt();
    // Where light can pass the rear glass, kept for film points on +x.
    let at = glass::PUPILS
        + (r / LENS.at(glass::REACH) * glass::RINGS as f32).to_u().min(glass::RINGS - 1) * 4;
    let (x0, y0, w, h) = (LENS.at(at), LENS.at(at + 1), LENS.at(at + 2), LENS.at(at + 3));
    let (px, py) = (x0 + w * a, y0 + h * b);
    let (c, s) = (
        select(r.gt(0.0), film.x / r.max(1e-30), f(1.0)),
        select(r.gt(0.0), film.y / r.max(1e-30), f(0.0)),
    );
    let z = LENS.at(glass::FIRST + glass::Z);
    let d = v3(c * px - s * py, s * px + c * py, z) - film;
    let d = d.normalized();
    let p = pass(film, d, colour(l), kernel::b(true));
    let area = w * h;
    // Irradiance L·cos⁴·A/z² against π·L/(4N²).
    let weight = d.z * d.z * d.z * d.z * area / (z * z) * LENS.at(glass::NORM);
    Sent {
        ok: p.ok & area.gt(0.0),
        o: v3(p.o.x, p.o.y, p.o.z - LENS.at(glass::LENGTH)),
        d: p.d,
        weight,
    }
}

/// An even point of the opening in front, in the camera's axes.
pub(super) fn front((a, b): (F, F)) -> V3 {
    let ((sin, cos), r) = (sin_cos_turns(b), LENS.at(glass::OPEN) * a.sqrt());
    v3(r * cos, r * sin, 0.0)
}

/// `from_film` run backwards: what `q`, in the camera's axes, looks like
/// through the point `p` of `front`. Glass keeps the étendue of light,
/// so the weight needs no more than the opening.
pub(super) fn onto_film(q: V3, p: V3, l: Lanes) -> Imaged {
    let d = (p - q).normalized();
    let back = pass(v3(p.x, p.y, LENS.at(glass::LENGTH)), d, colour(l), kernel::b(false));
    let t = back.o.z / back.d.z;
    let (x, y) = (back.o.x - back.d.x * t, back.o.y - back.d.y * t);
    let (w, h, open) = (CAMERA.at(cam::WIDTH), CAMERA.at(cam::HEIGHT), LENS.at(glass::OPEN));
    let weight = PI * open * open * -d.z * LENS.at(glass::NORM) / (w * h);
    Imaged { x: 0.5 - x / w, y: 0.5 + y / h, weight: select(back.ok & d.z.lt(0.0), weight, f(0.0)) }
}
