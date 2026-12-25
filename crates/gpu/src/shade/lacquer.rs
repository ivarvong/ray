//! Metal under a clear coat, `look::coat` for four wavelengths. Light goes to
//! and fro between the coat and the metal until it leaves, followed as a short
//! random walk (after Guo, Hašan & Zhao 2018). So `eval` is a guess that is right
//! on average. The density is a smooth stand-in, the same wherever it is asked,
//! which is all that weighing by it needs.

use super::*;
use kernel::bundle;

/// Longest walk. What survives this many trips is far below noise.
const TRIPS: u32 = 64;

bundle! { /** The numbers one surface may ask for. */ struct Dice { a: F, x: F, y: F, b: F } }
/// Of trip `k`, from a seed. Not spread as evenly as `Rng`, but far cheaper.
fn dice(seed: U, k: U) -> Dice {
    let n = |i: u32| unit(mix(seed + (k * 4 + i) * 0x9E37_79B9));
    Dice { a: n(0), x: n(1), y: n(2), b: n(3) }
}

/// The coat's roughness, 0 if polished.
fn width(m: Matter) -> F {
    m.inside
}
/// The coat's loss by cosine, from outside or from under it.
fn loss(m: Matter, outside: B, mu: F) -> F {
    by_cosine(m.again + CURVE + mat::COAT + select(outside, u(0), u(KNOTS)), mu)
}

bundle! {
    /// The coat's rough face as a direction meets it; see `matter::Face`.
    struct Skin { eta: F, lost: F, near: F, far: F, crosses: F }
}
impl Skin {
    fn new(m: Matter, mu: F, outside: B) -> Skin {
        let at = |k: u32| TABLES.at(m.again + CURVE + k);
        let (out, inn, pass) = (at(0), at(1), at(2));
        let eta = select(outside, m.index, 1.0 / m.index);
        let (near, far) = (select(outside, out, inn), select(outside, inn, out));
        let crosses = select(
            near.gt(1e-12),
            select(outside, pass, pass * eta * eta) * near.min(far) / near.max(1e-12),
            f(0.0),
        );
        Skin { eta, lost: loss(m, outside, mu), near, far, crosses }
    }
}

/// `Boundary::eval` for a rough coat; `o` is on the side the normal points to.
fn face(m: Matter, o: V3, i: V3, outside: B) -> (F, F) {
    call(
        "coat_face",
        |(m, o, i, outside): (Matter, V3, V3, B)| {
            let (t, a) = (Skin::new(m, o.z, outside), width(m));
            let (lo, li) = (ggx_lambda(a, o), ggx_lambda(a, i));
            let cos = i.z.abs() * (1.0 / PI);
            pick(
                i.z.gt(0.0),
                || {
                    let h = (o + i).normalized();
                    let j = fresnel(o.dot(h), t.eta) * ggx_d(a, h) / (4.0 * o.z);
                    (
                        j / (1.0 + lo + li)
                            + (1.0 - t.crosses) * t.lost * loss(m, outside, i.z)
                                / t.near.max(1e-12)
                                * cos,
                        (1.0 - t.lost) * j / (1.0 + lo) + t.lost * (1.0 - t.crosses) * cos,
                    )
                },
                || {
                    pick(
                        i.z.eq(0.0),
                        || (f(0.0), f(0.0)),
                        || {
                            let h = (o + i * t.eta).normalized();
                            let h = h * f(1.0).with_sign(h.z);
                            let (om, im, e2) = (o.dot(h), -i.dot(h), t.eta * t.eta);
                            let j = (1.0 - fresnel(om, t.eta)) * ggx_d(a, h) * om * im
                                / (o.z * (om - t.eta * im) * (om - t.eta * im));
                            let j = select(om.gt(0.0) & im.gt(0.0), j, f(0.0));
                            let put = t.crosses * t.lost * cos;
                            (
                                j / (1.0 + lo + li)
                                    + put * loss(m, !outside, -i.z) / (t.far.max(1e-12) * e2),
                                (1.0 - t.lost) * j * e2 / (1.0 + lo) + put,
                            )
                        },
                    )
                },
            )
        },
        (m, o, i, outside),
    )
}

bundle! { /** Where light goes, and f·cos over density. */ struct Step { ok: B, i: V3, weight: F } }
/// Meets the coat from the side where `o.z` > 0.
fn cross(m: Matter, o: V3, outside: B, n: Dice) -> Step {
    call(
        "coat_cross",
        |(m, o, outside, n): (Matter, V3, B, Dice)| {
            let eta = select(outside, m.index, 1.0 / m.index);
            let bend = |h: V3, c: F| {
                let c2t = 1.0 - (1.0 - c) * (1.0 + c) / (eta * eta);
                (c2t.gt(0.0), (h * (c / eta - c2t.max(0.0).sqrt()) - o * (1.0 / eta)).normalized())
            };
            pick(
                width(m).eq(0.0),
                || {
                    let up = v3(0.0, 0.0, 1.0);
                    let (some, i) = bend(up, o.z);
                    let back = n.a.lt(fresnel(o.z, eta)) | !some;
                    Step {
                        ok: b(true),
                        i: select(back, v3(-o.x, -o.y, o.z), i),
                        weight: select(back, f(1.0), 1.0 / (eta * eta)),
                    }
                },
                || {
                    let t = Skin::new(m, o.z, outside);
                    let i = pick(
                        n.a.lt(t.lost),
                        || {
                            let d = cosine((n.x, n.y));
                            select(n.b.lt(t.crosses), v3(d.x, d.y, -d.z), d)
                        },
                        || {
                            let h = ggx_sample(width(m), o, (n.x, n.y));
                            let c = o.dot(h);
                            let (some, through) = bend(h, c);
                            let (bent, back) = (n.b.ge(fresnel(c, eta)), mirror(o, h));
                            // On the wrong side: the loss puts that light back.
                            let good = select(bent, some & through.z.lt(0.0), back.z.gt(0.0));
                            select(good, select(bent, through, back), v3(0.0, 0.0, 0.0))
                        },
                    );
                    let (v, pdf) = face(m, o, i, outside);
                    Step { ok: i.z.ne(0.0) & pdf.gt(0.0), i, weight: v / pdf.max(1e-30) }
                },
            )
        },
        (m, o, outside, n),
    )
}

bundle! { /** The same off the metal. */ struct Shine { ok: B, i: V3, weight: S4 } }
fn metal(m: Matter, o: V3, l: Lanes, n: Dice) -> Shine {
    call(
        "coat_metal",
        |(m, o, l, n): (Matter, V3, Lanes, Dice)| {
            pick(
                m.alpha.eq(0.0),
                || {
                    let (n, k) = (l.curve(m.first), l.curve(m.second));
                    Shine {
                        ok: b(true),
                        i: v3(-o.x, -o.y, o.z),
                        weight: zip(n, k, |n, k| fresnel_metal(o.z, n, k)),
                    }
                },
                || {
                    let i = pick(
                        n.a.lt(m.lost(o.z)),
                        || cosine((n.x, n.y)),
                        || mirror(o, ggx_sample(m.alpha, o, (n.x, n.y))),
                    );
                    let (v, pdf) = scatter(what::METAL, m, o, i, b(true), l, u(0));
                    Shine {
                        ok: i.z.gt(0.0) & pdf.gt(0.0),
                        i,
                        weight: map(v, |v| v / pdf.max(1e-30)),
                    }
                },
            )
        },
        (m, o, l, n),
    )
}
/// Its density alone, as in `scatter`.
fn metal_density(m: Matter, o: V3, i: V3) -> F {
    let (h, q) = ((o + i).normalized(), m.lost(o.z));
    (1.0 - q) * ggx_d(m.alpha, h) / ((1.0 + ggx_lambda(m.alpha, o)) * 4.0 * o.z)
        + q * i.z * (1.0 / PI)
}

/// The way to `o` as the metal sees it, straight through a polished coat.
fn beneath(m: Matter, o: V3) -> V3 {
    let e = 1.0 / m.index;
    v3(o.x * e, o.y * e, (1.0 - (1.0 - o.z) * (1.0 + o.z) * e * e).max(0.0).sqrt())
}
/// The stand-in. It leaves out what `lacquer_bounce` gives as a mirror.
pub(super) fn lacquer_density(m: Matter, o: V3, i: V3) -> F {
    call(
        "coat_density",
        |(m, o, i): (Matter, V3, V3)| {
            pick(
                i.z.le(0.0) | o.z.le(0.0),
                || f(0.0),
                || {
                    let coat = pick(width(m).eq(0.0), || f(0.0), || face(m, o, i, b(true)).1);
                    let base = pick(
                        m.alpha.eq(0.0),
                        || f(0.0),
                        || {
                            let down = beneath(m, i);
                            0.8 * metal_density(m, beneath(m, o), down) * i.z
                                / (m.index * m.index * down.z)
                                + 0.2 * i.z * (1.0 / PI)
                        },
                    );
                    coat + (1.0 - fresnel(o.z, m.index)) * base
                },
            )
        },
        (m, o, i),
    )
}

/// f·cos and density.
pub(super) fn lacquer(m: Matter, o: V3, i: V3, l: Lanes, seed: U) -> (S4, F) {
    call(
        "lacquer",
        |(m, o, i, l, seed): (Matter, V3, V3, Lanes, U)| {
            pick(
                i.z.le(0.0) | o.z.le(0.0),
                || (all(0.0), f(0.0)),
                || {
                    let smooth = width(m).eq(0.0);
                    let coat = pick(smooth, || f(0.0), || face(m, o, i, b(true)).0);
                    let n2 = m.index * m.index;
                    // Through the face, always where that is polished; the way back out, as the metal sees it.
                    let enter = |o: V3, k: u32| {
                        pick(
                            smooth,
                            || Step {
                                ok: b(true),
                                i: beneath(m, o),
                                weight: (1.0 - fresnel(o.z, m.index)) / n2,
                            },
                            || {
                                let s = cross(m, o, b(true), dice(seed, u(k)));
                                Step { ok: s.ok & s.i.z.lt(0.0), i: -s.i, ..s }
                            },
                        )
                    };
                    let a = enter(o, 0);
                    // From the light's side; turning that round costs the index squared.
                    let z = enter(i, 1);
                    let under = pick(
                        m.alpha.eq(0.0) | !a.ok | !z.ok,
                        || all(0.0),
                        || {
                            let leave = z.weight * n2 * i.z / z.i.z;
                            again((all(0.0), all(a.weight), a.i, u(1)), |(sum, w, down, k)| {
                                let v = scatter(what::METAL, m, down, z.i, b(true), l, u(0)).0;
                                let sum = std::array::from_fn(|j| sum[j] + w[j] * v[j] * leave);
                                let up = metal(m, down, l, dice(seed, k * 2));
                                let w = zip(w, up.weight, |a, b| a * b);
                                let from = v3(-up.i.x, -up.i.y, up.i.z);
                                // A polished face needs no luck here either.
                                let back = pick(
                                    smooth,
                                    || Step {
                                        ok: b(true),
                                        i: v3(-from.x, -from.y, from.z),
                                        weight: fresnel(from.z, 1.0 / m.index),
                                    },
                                    || cross(m, from, b(false), dice(seed, k * 2 + 1)),
                                );
                                let w = map(w, |w| w * back.weight);
                                let keep = (4.0 * n2 * largest(w)).min(1.0);
                                let on = up.ok
                                    & back.ok
                                    & back.i.z.gt(0.0)
                                    & k.lt(TRIPS)
                                    & dice(seed ^ 0x5bd1_e995, k).a.lt(keep);
                                (
                                    on,
                                    (
                                        sum,
                                        map(w, |w| w / keep.max(1e-30)),
                                        v3(-back.i.x, -back.i.y, back.i.z),
                                        k + 1,
                                    ),
                                )
                            })
                            .0
                        },
                    );
                    (map(under, |u| coat + u), lacquer_density(m, o, i))
                },
            )
        },
        (m, o, i, l, seed),
    )
}

pub(super) fn lacquer_bounce(m: Matter, o: V3, l: Lanes, rng: Rng) -> Bounce {
    let (rough, seed) = (width(m).gt(0.0), rng.bits(7));
    let even = |slot: u32| {
        let (x, y) = rng.pair(slot);
        (x, y)
    };
    // The first numbers come from the even pattern, where that does most.
    let ((a, c), (x, y)) = (even(3), even(2));
    let s = cross(m, o, b(true), Dice { a, x, y, b: c });
    let done = |ok: B, i: V3, weight: S4, known: B| Bounce {
        ok,
        i,
        weight,
        pdf: pick(ok & known, || lacquer_density(m, o, i), || f(0.0)),
        splits: b(false),
    };
    pick(
        !s.ok | s.i.z.gt(0.0),
        || done(s.ok, s.i, all(s.weight), rough),
        || {
            let (x, y) = even(6);
            let one = {
                let d = dice(seed, u(0));
                Dice { x, y, ..d }
            };
            // Still inside, still alive.
            let (ok, i, w, _) = {
                let (_, _, end) = again(
                    (u(1), one, (b(true), -s.i, all(s.weight), b(false))),
                    |(k, n, (_, down, w, _))| {
                        let up = metal(m, down, l, n);
                        let w = zip(w, up.weight, |a, b| a * b);
                        let j = cross(m, v3(-up.i.x, -up.i.y, up.i.z), b(false), dice(seed, k * 2));
                        let w = map(w, |w| w * j.weight);
                        let (ok, out) = (up.ok & j.ok, j.i.z.lt(0.0));
                        let next = dice(seed, k * 2 + 1);
                        let keep = select(out, f(1.0), (largest(w) * m.index * m.index).min(1.0));
                        let lives = ok & k.lt(TRIPS) & dice(seed ^ 0x5bd1_e995, k).a.lt(keep);
                        let i = select(out, v3(j.i.x, j.i.y, -j.i.z), v3(-j.i.x, -j.i.y, j.i.z));
                        (
                            lives & !out,
                            (k + 1, next, (ok & out, i, map(w, |w| w / keep.max(1e-30)), b(true))),
                        )
                    },
                );
                end
            };
            done(ok, i, w, m.alpha.gt(0.0))
        },
    )
}
