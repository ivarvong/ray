//! Light from outside the scene.

use super::*;

/// What comes along `d`, and whether a shader lost it.
pub(super) fn sky(d: V3, time: Time, l: Lanes) -> (S4, Lost) {
    if needs().shader_sky {
        sky_light(d, time, l)
    } else {
        (ours(d, l), Lost::none())
    }
}
fn ours(d: V3, l: Lanes) -> S4 {
    let at = |k: u32| l.curve(ARGS.at(arg::SKY + k));
    let (h, z) = (at(0), at(1));
    let above = zip(h, z, |h, z| h * (1.0 - d.z) + z * d.z);
    select(d.z.lt(0.0), at(2), above)
}

fn start(k: u32) -> U {
    HEAVEN.at(k).bits()
}

/// How often a surface aims for the sky and not for a lamp. A sky may have nothing that stands out.
pub(super) fn sky_share() -> F {
    select(
        start(shader::sky::map::SIDE).eq(0),
        f(0.0),
        select(ARGS.at(arg::LIGHTS).eq(0), f(1.0), f(0.5)),
    )
}
pub(super) fn aim_at_sky(rng: Rng) -> V3 {
    by_map(rng)
}
/// Density with which that finds `d`.
pub(super) fn sky_pdf(d: V3) -> F {
    let share = sky_share();
    pick(share.gt(0.0), || share * map_density(d), || f(0.0))
}

// A shader's sky is aimed at by its map: `shader::sky` makes it and says how it
// is laid out.

use shader::sky::map;

/// Where a point of the map, -1 to 1 each way, is in the sky, and back.
fn unfold(x: F, y: F) -> V3 {
    let z = 1.0 - x.abs() - y.abs();
    let under = z.lt(0.0);
    v3(
        select(under, (1.0 - y.abs()).with_sign(x), x),
        select(under, (1.0 - x.abs()).with_sign(y), y),
        z,
    )
    .normalized()
}
fn fold(d: V3) -> (F, F, F) {
    let k = 1.0 / (d.x.abs() + d.y.abs() + d.z.abs());
    let (x, y, under) = (d.x * k, d.y * k, d.z.lt(0.0));
    (
        select(under, (1.0 - y.abs()).with_sign(x), x),
        select(under, (1.0 - x.abs()).with_sign(y), y),
        k * k * k,
    )
}
fn by_map(rng: Rng) -> V3 {
    call(
        "by_map",
        |rng: Rng| {
            let (side, places, (x, y)) = (start(map::SIDE), start(map::PLACES), rng.pair(1));
            let first = map::FIRST + side * side * map::CELL;
            // Walk along the bright places until their shares use up a random number.
            let (k, left) = again((u(0), rng.one(7)), |(k, left)| {
                // Past the last one it reads the first word of all, which is always there.
                let share = select(
                    k.lt(places),
                    HEAVEN.at(select(k.lt(places), first + k * map::PLACE + 5, u(0))),
                    f(0.0),
                );
                let on = k.lt(places) & left.ge(share);
                (on, (select(on, k + 1, k), select(on, left - share, left)))
            });
            let _ = left;
            pick(
                k.lt(places),
                || {
                    let place = first + k * map::PLACE;
                    let (axis, less) = (vec_f(&HEAVEN, place), x * HEAVEN.at(place + 3));
                    let r = (less * (2.0 - less)).max(0.0).sqrt();
                    let ((s, t), (sin, cos)) = (axis.tangents(), sin_cos_turns(y));
                    (s * (r * cos) + t * (r * sin) + axis * (1.0 - less)).normalized()
                },
                || {
                    let own = rng.other_bits(0).mul_high(side * side);
                    let at = map::FIRST + own * map::CELL;
                    let k = select(rng.one(0).lt(HEAVEN.at(at)), own, HEAVEN.at(at + 1).bits());
                    let step = 2.0 / side.to_f();
                    unfold(
                        ((k % side).to_f() + x) * step - 1.0,
                        ((k / side).to_f() + y) * step - 1.0,
                    )
                },
            )
        },
        rng,
    )
}
fn map_density(d: V3) -> F {
    call(
        "map_density",
        |d: V3| {
            let (side, places) = (start(map::SIDE), start(map::PLACES));
            let (x, y, k) = fold(d);
            let cell = |x: F| ((x + 1.0) * 0.5 * side.to_f()).to_u().min(side - 1);
            let even = HEAVEN.at(map::FIRST + (cell(y) * side + cell(x)) * map::CELL + 2) * k;
            let first = map::FIRST + side * side * map::CELL;
            count(places, even, |i, sum| {
                let p = first + i * map::PLACE;
                let off = d - vec_f(&HEAVEN, p);
                sum + select(off.dot(off).lt(2.0 * HEAVEN.at(p + 3)), HEAVEN.at(p + 4), f(0.0))
            })
        },
        d,
    )
}
