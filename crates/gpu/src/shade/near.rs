//! Lamp light kept where it lands, for camera paths that get there by way of
//! metal or glass, or off another matte surface: what `trace::near` does. The
//! kernel `land` follows light paths until they land, `crate::near` sorts what
//! they bring into cubes, and paths from the camera add up what is close by.

use super::*;
use kernel::bundle;

/// How far around `p`, a place seen from the eye, light still counts as landed there.
fn reach(p: V3) -> F {
    (p.length() * ARGS.at(arg::REACH).float_bits()).min(ARGS.at(arg::MOST).float_bits())
}
bundle! { struct Cube { at: V3, /** one more for each doubling of the width */ size: U } }
/// The cube that `p` is in; whole numbers. The further to look there, the wider they are.
fn cube(p: V3) -> Cube {
    let size = reach(p).bits() >> 23;
    let k = ((254 - size) << 23).float_bits() * (1.0 / CUBE);
    Cube { at: v3((p.x * k).floor(), (p.y * k).floor(), (p.z * k).floor()), size }
}
/// Where a cube is looked up, before that is cut to size. `crate::near` does the same.
fn hash(c: Cube) -> U {
    // There is a -0 too.
    let bits = |v: F| select(v.eq(0.0), u(0), v.bits());
    mix(mix(mix(bits(c.at.x) ^ c.size) ^ bits(c.at.y)) ^ bits(c.at.z))
}
/// Where the hit on `prim` is seen from the eye, were nothing to move.
pub(super) fn at_rest(prim: U, p: V3, time: Time) -> V3 {
    moved(prim, time, p, |at| at.back(p)) - vec_f(&CAMERA, cam::EYE)
}
/// Whether what lands at `p`, as `at_rest` gives it, can be looked up.
pub(super) fn known(p: V3) -> B {
    let c = cube(p).at;
    c.x.abs().max(c.y.abs()).max(c.z.abs()).lt(OUTMOST)
}
/// Whether light that lands on `hit` is kept, if it isn't polished.
pub(super) fn keeps(hit: Hit) -> B {
    ARGS.at(arg::REACH).ne(0) & hit.caster.ne(NONE)
}

/// Density of camera paths that leave a surface at `p`, as `at_rest` gives it,
/// towards `d` with density `pdf`, to weigh against `sent`: of the light that lands
/// within reach, large lamps are found more surely by going on, small ones by what
/// landed. That is the same for all samples of a pixel, so the more of those, the
/// more going on counts.
pub(super) fn seen(ng: V3, p: V3, d: V3, pdf: F) -> F {
    let r = p.length() * ARGS.at(arg::REACH).float_bits();
    ARGS.at(arg::GOING).float_bits() * pdf / (d.dot(ng).abs().max(1e-3) * r * r)
}

/// What a light path leaves where it lands, unless camera paths find it anyway.
/// Its power is for all it stands for, over the number of paths there are.
pub(super) fn land(
    item: U,
    what: u32,
    prim: U,
    hit: Hit,
    r: Ray,
    (lanes, power, sent): (Lanes, S4, F),
) {
    let p = at_rest(prim, hit.p, r.time);
    let part = if what == what::MATTE {
        share(sent, seen(hit.ng, p, -r.d, r.d.dot(hit.ng).abs() * (1.0 / PI)))
    } else {
        f(1.0)
    };
    when(part.gt(0.0), || {
        let at = item * landed::STRIDE;
        let (nm, each) = (lanes.past, lanes.per_nm(power));
        LANDED.set(at + landed::OBJECT, hit.caster + 1);
        LANDED.set(at + landed::SENT, sent.bits());
        for (i, v) in [p.x, p.y, p.z, -r.d.x, -r.d.y, -r.d.z].into_iter().enumerate() {
            LANDED.set(at + (landed::PLACE + i as u32), v.bits());
        }
        for i in 0..4 {
            LANDED.set(at + (landed::POWER + i as u32), each[i].bits());
            LANDED.set(at + (landed::NM + i as u32), nm[i].bits());
        }
    });
}
/// Every item says at last what rays it took.
pub(super) fn spent(item: U, rays: U) {
    LANDED.set(item * landed::STRIDE + landed::RAYS, rays);
}

/// Which of the `n` from `i` on in `CLOSE` are less than `r2` squared from `p`, a bit for each.
fn marks(p: V3, r2: F, i: U, n: U, apart: U) -> U {
    kernel::call_by_hand(
        "marks",
        include_str!("near.h"),
        |(p, r2, i, n, apart): (V3, F, U, U, U)| {
            count(n, u(0), |k, marks| {
                let at = |j: u32| CLOSE.at(apart * j + i + k).float_bits();
                let d = v3(at(0), at(1), at(2)) - p;
                select(d.dot(d).lt(r2), marks | (u(1) << k), marks)
            })
        },
        (p, r2, i, n, apart),
    )
}

/// Lamp light that comes to `hit` by way of at most `bounces` polished surfaces
/// alone and leaves it towards the path: the share of it that isn't found by going
/// on. `scatter` says what the surface sends on of light from a direction, with the
/// density of going there, and is 0 for one it can't come from.
pub(super) fn gather(
    prim: U,
    hit: Hit,
    time: Time,
    bounces: U,
    lanes: Lanes,
    scatter: &dyn Fn(V3) -> (S4, F),
) -> S4 {
    let p = at_rest(prim, hit.p, time);
    let at = hash(cube(p)) & ARGS.at(arg::BUCKETS);
    let (from, to) = (STARTS.at(at), STARTS.at(at + 1));
    pick(
        from.eq(to),
        || all(0.0),
        || {
            let (r, nm, apart) = (reach(p), lanes.past, ARGS.at(arg::APART));
            // Most are further off than that: mark those that aren't, 32 at a time,
            // and only then look at them.
            let (_, sum) = again((from, all(0.0)), |(i, sum): (U, S4)| {
                let marks = marks(p, r * r, i, (to - i).min(32), apart);
                let sum = pick(
                    marks.eq(0),
                    || sum,
                    || {
                        again((marks, sum), |(marks, sum): (U, S4)| {
                            let at = CLOSE
                                .at(apart * 3 + i + (31 - (marks & (0 - marks)).leading_zeros()))
                                * landed::STRIDE;
                            let sum = pick(
                                NEAR.at(at + landed::OBJECT).eq(hit.caster + 1)
                                    & NEAR.at(at + landed::RAYS).le(bounces + 1),
                                || {
                                    let from = vec_u(&NEAR, at + landed::FROM);
                                    let word = |k: u32| NEAR.at(at + k).float_bits();
                                    let (v, pdf) = scatter(from);
                                    let k = share(word(landed::SENT), seen(hit.ng, p, from, pdf))
                                        / from.dot(hit.ng).abs().max(1e-3);
                                    std::array::from_fn(|w| {
                                        let mut power = f(0.0);
                                        for j in 0..4 {
                                            power = power
                                                + word(landed::POWER + j)
                                                    * (1.0
                                                        - (nm[w] - word(landed::NM + j)).abs()
                                                            * (1.0 / BAND))
                                                        .max(0.0);
                                        }
                                        sum[w] + v[w] * power * k
                                    })
                                },
                                || sum,
                            );
                            let left = marks & (marks - 1);
                            (left.ne(0), (left, sum))
                        })
                        .1
                    },
                );
                ((i + 32).lt(to), (i + 32, sum))
            });
            let k = ARGS.at(arg::SHARE).float_bits() / (r * r);
            map(sum, |s| s * k)
        },
    )
}
