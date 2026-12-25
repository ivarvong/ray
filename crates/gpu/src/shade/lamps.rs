//! Aiming at lamps, and how paths from the camera and from the lamps share what
//! both can find.

use super::*;
use kernel::bundle;

/// Share of the light at `p` from the lamp at `at`: brightness times the solid
/// angle of the ball around it. Only noise depends on it.
pub(super) fn pull(at: U, p: V3) -> F {
    let d = vec_u(&LIGHTS, at + lamp::CENTER) - p;
    let r2 = LIGHTS.at(at + lamp::RADIUS2).float_bits();
    LIGHTS.at(at + lamp::BRIGHTNESS).float_bits() * r2 / d.dot(d).max(r2)
}
pub(super) fn pull_all(p: V3) -> F {
    call(
        "pull_all",
        |p: V3| count(ARGS.at(arg::LIGHTS), f(0.0), |i, sum| sum + pull(i * lamp::STRIDE, p)),
        p,
    )
}

/// 1 - cos of the cone a ball fills, seen from squared distance `d2` outside it.
pub(super) fn cap(radius: F, d2: F) -> F {
    let s2 = radius * radius / d2;
    s2 / (1.0 + (1.0 - s2).max(0.0).sqrt())
}

/// Density per steradian with which `aim` picks this lamp and direction, given
/// the distance and cosine at the lamp.
pub(super) fn lamp_pdf(index: U, from: V3, t: F, cos: F, time: Time) -> F {
    call(
        "lamp_pdf",
        |(index, from, t, cos, time): (U, V3, F, F, Time)| {
            let at = index * lamp::STRIDE;
            let p = LIGHTS.at(at + lamp::PRIM) * prim::STRIDE;
            let shape = pick(
                PRIMS.at(p + prim::KIND).eq(prim::SPHERE),
                || {
                    let to = vec_u(&PRIMS, p + prim::DATA)
                        - moved(LIGHTS.at(at + lamp::PRIM), time, from, |m| m.back(from));
                    let (r, d2) = (PRIMS.at(p + (prim::DATA + 3)).float_bits(), to.dot(to));
                    select(d2.gt(r * r), 1.0 / (TAU * cap(r, d2)), f(0.5 / TAU))
                },
                || t * t / (cos * LIGHTS.at(at + lamp::AREA).float_bits()),
            );
            let pdf = shape * pull(at, from) / pull_all(from);
            if aims() {
                pdf * (1.0 - sky_share())
            } else {
                pdf
            }
        },
        (index, from, t, cos, time),
    )
}

/// One of `count` facets from number `first` on, by area.
pub(super) fn facet(first: U, count: U, any: U, keep: F) -> U {
    let at = (first + any.mul_high(count)) * facet::STRIDE;
    select(
        keep.lt(FACETS.at(at + facet::KEEP).float_bits()),
        FACETS.at(at + facet::OWN),
        FACETS.at(at + facet::OTHER),
    )
}
/// The primitive to start light paths on: all of the lamp, or one of its triangles.
pub(super) fn part_of(lamp: U, any: U, keep: F) -> U {
    let at = |k: u32| LIGHTS.at(lamp * lamp::STRIDE + k);
    if !needs().mesh_lamps {
        return at(lamp::PRIM);
    }
    let count = at(lamp::COUNT);
    pick(count.eq(0), || at(lamp::PRIM), || facet(at(lamp::FIRST), count, any, keep))
}

/// What the map of bright places says of the point `p` on the lamp at `at`, in
/// the lamp's own place; 1 all over an even one. See `trace::glow::Spot::at`.
fn worth(at: U, p: V3) -> F {
    let fine = LIGHTS.at(at + lamp::FINE);
    pick(
        fine.eq(0),
        || f(1.0),
        || {
            let q = (p - vec_u(&LIGHTS, at + lamp::MIN)) * fine.float_bits();
            let half = glow::WORDS / 2;
            let word = |q: V3| {
                let i = |x: F, by: u32| x.max(0.0).to_u() * by;
                let h = LIGHTS.at(at + lamp::SALT)
                    ^ i(q.x, 0x9E37_79B1)
                    ^ i(q.y, 0x85EB_CA77)
                    ^ i(q.z, 0xC2B2_AE3D);
                (h ^ h >> 15) & (half - 1)
            };
            let from = ARGS.at(arg::WORTH);
            TABLES.at(from + word(q)) + TABLES.at(from + half + word(q * (1.0 / glow::WIDE) as f32))
        },
    )
}
/// The `k`th of a few pairs that spread evenly over the square, from the first.
pub(super) fn turned((x, y): (F, F), k: U) -> (F, F) {
    let turn = |x: F, by: f32| {
        let x = x + k.to_f() * by;
        x - x.floor()
    };
    (turn(x, 0.754_877_7), turn(y, 0.569_840_3))
}
bundle! { struct Better { k: U, sum: F, worth: F, rest: F } }
/// Which of a few points on a lamp to take, by how bright it likely is there,
/// and what light from it is worth for that. An even lamp takes the first.
pub(super) fn better(lamp: U, rest: F, point: impl Fn(U) -> V3) -> (U, F) {
    if !needs().spots {
        return (u(0), f(1.0));
    }
    let at = lamp * lamp::STRIDE;
    pick(
        LIGHTS.at(at + lamp::FINE).eq(0),
        || (u(0), f(1.0)),
        || {
            let b_ = count(
                u(glow::TRIES),
                Better { k: u(0), sum: f(0.0), worth: f(0.0), rest },
                |k, b_: Better| {
                    let worth = worth(at, point(k));
                    let sum = b_.sum + worth;
                    let share = worth / sum;
                    let take = b_.rest.lt(share);
                    Better {
                        k: select(take, k, b_.k),
                        sum,
                        worth: select(take, worth, b_.worth),
                        rest: select(take, b_.rest / share, (b_.rest - share) / (1.0 - share))
                            .min(1.0 - f32::EPSILON),
                    }
                },
            );
            (b_.k, b_.sum / (b_.worth * glow::TRIES as f32))
        },
    )
}

/// Points tried on a lamp of triangles before one is aimed at.
const TRIES: u32 = 16;
bundle! { struct Tried { d: V3, prim: U, sum: F, worth: F, rest: F } }
/// One of `TRIES` points on lamp `lamp`, all picked evenly by area, by how much
/// light each sends to `from` if nothing is between: points on its far side, or
/// that it shows at a slant, are left alone. `more` is what the light is worth
/// for that, over what an even pick would bring. `from` is in the lamp's place.
fn aim_at_facets(lamp: U, from: V3, rng: Rng) -> Aim {
    call(
        "aim_at_facets",
        |(lamp, from, rng): (U, V3, Rng)| {
            let at = |k: u32| LIGHTS.at(lamp * lamp::STRIDE + k);
            let (first, n) = (at(lamp::FIRST), at(lamp::COUNT));
            let both = MATERIALS
                .at((PRIMS.at(at(lamp::PRIM) * prim::STRIDE + prim::MATERIAL)
                    & ((1 << prim::WHAT) - 1))
                    * mat::STRIDE
                    + mat::BOTH_SIDES)
                .ne(0);
            let ((x, y), any, keep) = (rng.pair(1), rng.other_bits(0), rng.pair(4).1);
            let zero = v3(0.0, 0.0, 0.0);
            let best = count(
                u(TRIES),
                Tried { d: zero, prim: u(0), sum: f(0.0), worth: f(0.0), rest: rng.pair(3).1 },
                |i, b_: Tried| {
                    // Neighbours in the list are near each other, so tries far apart in it
                    // see all around the lamp.
                    let k = i.to_f();
                    let turn = |x: F, by: f32| {
                        let x = x + k * by;
                        x - x.floor()
                    };
                    let prim =
                        facet(first, n, any + i * (u32::MAX / TRIES + 1), turn(keep, 0.618_034));
                    let w = |o: u32| vec_u(&PRIMS, prim * prim::STRIDE + (prim::DATA + o));
                    let (b, c, r, y) =
                        (w(3), w(6), turn(x, 0.754_877_7).sqrt(), turn(y, 0.569_840_3));
                    let to = w(0) + b * (1.0 - r) + c * (y * r) - from;
                    let (n, d2) = (b.cross(c), to.dot(to));
                    let cos = -n.dot(to) / (n.dot(n) * d2).sqrt();
                    let worth = select(both, cos.abs(), cos.max(0.0)) / d2;
                    let worth = if needs().spots {
                        worth * self::worth(lamp * lamp::STRIDE, to + from)
                    } else {
                        worth
                    };
                    let sum = b_.sum + worth;
                    let share = worth / sum.max(1e-30);
                    let take = b_.rest.lt(share);
                    Tried {
                        d: select(take, to, b_.d),
                        prim: select(take, prim, b_.prim),
                        sum,
                        worth: select(take, worth, b_.worth),
                        rest: select(take, b_.rest / share, (b_.rest - share) / (1.0 - share))
                            .min(1.0 - f32::EPSILON),
                    }
                },
            );
            Aim {
                ok: best.sum.gt(0.0),
                d: best.d,
                prim: best.prim,
                more: best.sum / (best.worth * TRIES as f32),
            }
        },
        (lamp, from, rng),
    )
}

bundle! { pub(super) struct Aim { ok: B, d: V3, prim: U, /** what the light is worth, over what the density says */ more: F } }
/// A direction towards one lamp, picked by `pull`.
pub(super) fn aim(from: V3, rng: Rng, time: Time) -> Aim {
    call(
        "aim",
        |(from, rng, time): (V3, Rng, Time)| {
            let (n, total) = (ARGS.at(arg::LIGHTS), pull_all(from));
            pick(
                !total.gt(0.0),
                || Aim { ok: b(false), d: from, prim: u(0), more: f(1.0) },
                || {
                    // Walk along the lamps until their pulls use up a random share.
                    let (index, _) = again((u(0), rng.one(0) * total), |(i, left)| {
                        let left = left - pull(i * lamp::STRIDE, from);
                        let on = left.ge(0.0) & (i + 1).lt(n);
                        (on, (select(on, i + 1, i), left))
                    });
                    let prim = LIGHTS.at(index * lamp::STRIDE + lamp::PRIM);
                    let p = prim * prim::STRIDE;
                    let from = moved(prim, time, from, |m| m.back(from));
                    let (kind, a, b) = (
                        PRIMS.at(p + prim::KIND),
                        vec_u(&PRIMS, p + prim::DATA),
                        vec_u(&PRIMS, p + (prim::DATA + 3)),
                    );
                    let (x, y) = rng.pair(1);
                    let round = |r: F, z: F, axis: V3| {
                        let ((s, t), (sin, cos)) = (axis.tangents(), sin_cos_turns(y));
                        s * (r * cos) + t * (r * sin) + axis * z
                    };
                    let towards = |(x, y): (F, F)| {
                        pick(
                            kind.eq(prim::SPHERE),
                            || {
                                let to = a - from;
                                let d2 = to.dot(to);
                                let outside = d2.gt(b.x * b.x);
                                let z = x * select(outside, cap(b.x, d2), f(2.0));
                                round(
                                    (z * (2.0 - z)).max(0.0).sqrt(),
                                    1.0 - z,
                                    select(outside, to.normalized(), v3(0.0, 0.0, 1.0)),
                                )
                            },
                            || {
                                pick(
                                    kind.eq(prim::DISK),
                                    || {
                                        let radius = PRIMS.at(p + (prim::DATA + 6)).float_bits();
                                        (a + round(radius * x.sqrt(), f(0.0), b) - from)
                                            .normalized()
                                    },
                                    || {
                                        (a + b * x + vec_u(&PRIMS, p + (prim::DATA + 6)) * y - from)
                                            .normalized()
                                    },
                                )
                            },
                        )
                    };
                    let one = || {
                        let (k, more) = better(index, rng.pair(3).1, |k| {
                            let d = towards(turned((x, y), k));
                            // Where that meets it: a ball, or the plane it lies in.
                            let to = a - from;
                            let t = pick(
                                kind.eq(prim::SPHERE),
                                || {
                                    let (along, d2) = (to.dot(d), to.dot(to));
                                    along
                                        + (b.x * b.x - (d2 - along * along))
                                            .max(0.0)
                                            .sqrt()
                                            .with_sign(b.x * b.x - d2)
                                },
                                || {
                                    let n = select(
                                        kind.eq(prim::DISK),
                                        b,
                                        b.cross(vec_u(&PRIMS, p + (prim::DATA + 6))),
                                    );
                                    to.dot(n) / d.dot(n)
                                },
                            );
                            from + d * t
                        });
                        Aim {
                            ok: kernel::b(true),
                            d: towards(if needs().spots { turned((x, y), k) } else { (x, y) }),
                            prim,
                            more,
                        }
                    };
                    let a = if needs().mesh_lamps {
                        pick(kind.eq(prim::TRIANGLE), || aim_at_facets(index, from, rng), one)
                    } else {
                        one()
                    };
                    let d = moved(prim, time, a.d, |m| m.turn_out(a.d));
                    Aim { d: d.normalized(), ..a }
                },
            )
        },
        (from, rng, time),
    )
}

/// Power heuristic: the share of the side with density `a`. By way of the
/// ratio, as squares of densities can be past what 32 bits hold.
pub(super) fn power(a: F, b: F) -> F {
    let q = b / a;
    select(a.gt(0.0), 1.0 / (1.0 + q * q), f(0.0))
}

// Light that a lamp sends by way of polished things onto what the camera sees.
// Paths from the lamps find it well and paths from the camera badly. Where the
// first surface is not polished, camera paths leave it to them; where it is,
// both bring it, weighed by how likely each was, per étendue. See `trace::split`.

/// Density with which `beams` start at the point `from` on a lamp, whose normal
/// is `n`, towards the point `p` on a caster.
pub(super) fn start_density(lamp: U, from: V3, n: V3, caster: U, p: V3, ng: V3) -> F {
    let (l, c) = (lamp * lamp::STRIDE, caster * caster::STRIDE);
    let way = p - from;
    let d2 = way.dot(way);
    // Each cosine is over the distance.
    let between = (way.dot(n) / d2 * (way.dot(ng) / d2)).abs();
    let share = |at: u32| LIGHTS.at(l + at).float_bits();
    share(lamp::BRIGHTNESS) * share(lamp::RADIUS2)
        / (ARGS.at(arg::PULL).float_bits() * share(lamp::AREA))
        * draw(c, from)
        / (draw_all(from) * CASTERS.at(c + caster::AREA).float_bits())
        / between
}
/// The part light paths bring of a route both sides can find. A side that would
/// bring next to nothing is left out, which saves its work.
pub(super) fn share(sent: F, seen: F) -> F {
    let w = select(seen.gt(0.0), power(sent, seen), f(1.0));
    select(w.lt(1e-3), f(0.0), select(w.gt(0.999), f(1.0), w))
}
/// How much a lamp at `p` aims for the caster at `at`: the size it seems.
pub(super) fn draw(at: U, p: V3) -> F {
    let d = vec_u(&CASTERS, at + caster::CENTER) - p;
    let r2 = CASTERS.at(at + caster::RADIUS2).float_bits();
    r2 / d.dot(d).max(r2)
}
pub(super) fn draw_all(p: V3) -> F {
    call(
        "draw_all",
        |p: V3| count(ARGS.at(arg::CASTERS), f(0.0), |i, sum| sum + draw(i * caster::STRIDE, p)),
        p,
    )
}

bundle! {
    /// The surface a route from the lamp came to first: `back` is the density
    /// with which it sends lamp light on along the route, negative for a mirror.
    pub(super) struct Turned { caster: U, p: V3, ng: V3, back: F }
}
/// Density of light paths that take this route.
pub(super) fn sent(at: Turned, lamp: U, p: V3, n: V3, time: Time) -> F {
    call(
        "sent",
        |(at, lamp, p, n, time): (Turned, U, V3, V3, Time)| {
            let start =
                ARGS.at(arg::RATE).float_bits() * start_density(lamp, p, n, at.caster, at.p, at.ng);
            pick(
                at.back.lt(0.0),
                || start,
                || {
                    // A blurry caster spreads light paths; camera paths know the lamp.
                    let to = p - at.p;
                    let t = to.length();
                    let known = lamp_pdf(lamp, at.p, t, (to.dot(n) / t).abs(), time);
                    select(at.back.gt(0.0), start * at.back / (at.back + known), f(0.0))
                },
            )
        },
        (at, lamp, p, n, time),
    )
}
/// Density of camera paths that see the surface at `p` along `-wo` and go on
/// with density `pdf` along `d`. One fixed point on the lens stands for all.
pub(super) fn seen(p: V3, ng: V3, wo: V3, d: V3, pdf: F, time: Time) -> F {
    // For a real lens, an ideal one will do: both sides work it out alike.
    let c = ideal(p, v3(0.0, 0.0, 0.0), time);
    let to = filmed(time, p, |at| at.back(p));
    c.weight * wo.dot(ng).abs() / to.dot(to) * pdf / d.dot(ng).abs()
}
/// The part camera paths bring of a route; all of it where light paths have none.
pub(super) fn ours(p: Path, at: Turned, lamp: U, q: V3, n: V3, time: Time) -> F {
    pick(
        p.seen.lt(0.0) | at.caster.eq(NONE),
        || f(1.0),
        || pick(p.seen.eq(0.0), || f(0.0), || 1.0 - share(sent(at, lamp, q, n, time), p.seen)),
    )
}
