//! Small lamps mirrored in polished balls, worked out instead of hoped for: what
//! `trace::glint` does, for balls alone, where the spot that mirrors one point to
//! another lies in a plane and takes no rays to find. A camera path on a surface
//! that is no mirror picks a point on a lamp and a ball, and two shadow rays say
//! whether the way over that spot is clear. Weighed against chance bounces by true
//! densities, which both sides work out with `density` here.

use super::*;
use kernel::bundle;

/// As in `trace::glint`: how much more often a ball is searched than a path would
/// go there by itself, and how often at least.
const EAGER: f32 = 30.0;
const SHY: f32 = 0.05;

/// Words that exist only in kernels for scenes with balls worth searching.
#[derive(Clone, Copy)]
pub(super) struct Sought<T>(pub(super) Option<T>);
impl<T: Value> Value for Sought<T> {
    fn types(out: &mut Vec<ir::Ty>) {
        if needs().glints {
            T::types(out);
        }
    }
    fn put(&self, out: &mut Vec<ir::Id>) {
        if let Some(v) = &self.0 {
            v.put(out);
        }
    }
    fn take(from: &mut dyn Iterator<Item = ir::Id>) -> Self {
        Sought::new(|| T::take(from))
    }
}
impl<T> Sought<T> {
    pub(super) fn new(v: impl FnOnce() -> T) -> Self {
        Sought(needs().glints.then(v))
    }
    pub(super) fn get(self) -> T {
        self.0.expect("only asked for where balls are searched")
    }
}

bundle! {
    /// What a path remembers for its next surfaces.
    pub(super) struct Left {
        /** all surfaces so far were mirrors or clear glass */ plain: B,
        /** density of the way from `from` over the ball `by`, 0 if it isn't on one that is searched too */ pdf: F, from: V3, /** a caster, or NONE before it */ by: U,
    }
}
bundle! {
    /// The two rays that a find waits for, one after the other: 1 before the first, 2 before the second.
    pub(super) struct Due { turn: U, from: V3, spot: V3, lamp: V3, far: F, gain: S4 }
}
impl Left {
    pub(super) fn new() -> Left {
        Left { plain: b(true), pdf: f(0.0), from: v3(0.0, 0.0, 0.0), by: u(NONE) }
    }
}
impl Due {
    pub(super) fn none() -> Due {
        let z = v3(0.0, 0.0, 0.0);
        Due { turn: u(0), from: z, spot: z, lamp: z, far: f(0.0), gain: all(0.0) }
    }
}

/// A ray along the way from `a` to `b`, and how long that is.
pub(super) fn between(a: V3, b: V3, time: Time) -> (Ray, F) {
    let way = b - a;
    let t = way.length();
    (Ray { o: a, d: way * (1.0 / t), time }, t)
}

bundle! { struct Ball { c: V3, r: F, prim: U } }
fn ball(caster: U, time: Time) -> Ball {
    let prim =
        FACETS.at(CASTERS.at(caster * caster::STRIDE + caster::FIRST) * facet::STRIDE + facet::OWN);
    let at = prim * prim::STRIDE;
    let c = vec_u(&PRIMS, at + prim::DATA);
    Ball {
        c: moved(prim, time, c, |m| m.out(c)),
        r: PRIMS.at(at + (prim::DATA + 3)).float_bits(),
        prim,
    }
}
/// How much a ball draws searches from `p`; 0 for what is not searched.
fn draws(caster: U, p: V3) -> F {
    let at = caster * caster::STRIDE;
    CASTERS.at(at + caster::WORTH).float_bits() * draw(at, p)
}
fn draws_all(p: V3) -> F {
    call("draws_all", |p: V3| count(ARGS.at(arg::CASTERS), f(0.0), |i, sum| sum + draws(i, p)), p)
}

bundle! {
    /// Where the ball mirrors `from` to `to`: the normal there, the cosine of the way
    /// to it, and the square metres across the way at `to` that a steradian at `from` covers.
    struct Spot { ok: B, n: V3, cos: F, spread: F }
}
bundle! { struct Turn { lo: (F, F), hi: (F, F), at: (F, F), left: U } }
/// Two unit vectors in the plane: positive if the second is further round.
fn cross((a, b): (F, F), (c, d): (F, F)) -> F {
    a * d - b * c
}
fn unit2((a, b): (F, F)) -> (F, F) {
    let k = 1.0 / (a * a + b * b).sqrt();
    (a * k, b * k)
}
fn spot(c: V3, r: F, from: V3, to: V3) -> Spot {
    call(
        "spot",
        |(c, r, from, to): (V3, F, V3, V3)| {
            // In radii from the middle, in the plane of both, `from` straight ahead.
            let (a, b_) = ((from - c) * (1.0 / r), (to - c) * (1.0 / r));
            let (la, lb) = (a.length(), b_.length());
            let x = a * (1.0 / la);
            let bx = b_.dot(x);
            let side = b_ - x * bx;
            let by = side.length();
            let y = select(by.gt(lb * 1e-6), side * (1.0 / by), x.tangents().0);
            // The spot lies between both and faces both: not past the rim that either sees.
            let rim = |l: F| {
                let k = 1.0 / l;
                (k, (1.0 - k * k).max(0.0).sqrt())
            };
            let ((ca, sa), (cb, sb), hat) = (rim(la), rim(lb), (bx / lb, by / lb));
            let near = (hat.0 * cb + hat.1 * sb, hat.1 * cb - hat.0 * sb);
            let lo = select(near.1.gt(0.0), near, (f(1.0), f(0.0)));
            let hi = select(cross((ca, sa), hat).gt(0.0), (ca, sa), hat);
            let ok = la.gt(1.0)
                & lb.gt(1.0)
                & cross(lo, hi).ge(0.0)
                & (lo.0 * hi.0 + lo.1 * hi.1).gt(0.0 - 0.999_999);
            let half = |lo: (F, F), hi: (F, F)| unit2((lo.0 + hi.0, lo.1 + hi.1));
            // Newton steps, by halves where one would leave what is still open. The function falls all the way.
            let end = pick(
                ok,
                || {
                    again(Turn { lo, hi, at: half(lo, hi), left: u(STEPS) }, |t| {
                        let (s, c) = (t.at.1, t.at.0);
                        let (an, at, bn, bt) = (la * c, -la * s, bx * c + by * s, by * c - bx * s);
                        let g = at * (bn - 1.0) + bt * (an - 1.0);
                        let slope = 2.0 * at * bt - an * (bn - 1.0) - bn * (an - 1.0);
                        let on = g.gt(0.0);
                        let (lo, hi) = (select(on, t.at, t.lo), select(on, t.hi, t.at));
                        let by = (-g / slope).clamp(-1.0, 1.0);
                        let next = unit2((c - s * by, s + c * by));
                        let good = cross(lo, next).ge(0.0) & cross(next, hi).ge(0.0);
                        let next = select(good, next, half(lo, hi));
                        let left = t.left - 1;
                        (left.gt(0) & (by.abs().gt(1e-6) | !good), Turn { lo, hi, at: next, left })
                    })
                    .at
                },
                || (f(1.0), f(0.0)),
            );
            let n = x * end.0 + y * end.1;
            let (i, o) = (a - n, b_ - n);
            let (li, lo) = (i.length(), o.length());
            let cos = i.dot(n) / li;
            let (p, q) = (li + lo, 2.0 * li * lo);
            Spot {
                ok: ok & cos.gt(1e-3) & o.dot(n).gt(0.0),
                n,
                cos,
                spread: (p + q * cos) * (p + q / cos) * (r * r),
            }
        },
        (c, r, from, to),
    )
}
/// Most steps to a spot.
const STEPS: u32 = 16;

bundle! { struct Way { pdf: F, n: V3, cos: F, p: V3 } }
/// Density per steradian at `from` with which a search finds the way over ball
/// `by` to the point `q` of a lamp, whose normal is `nq`; 0 if it never does.
fn way(by: U, from: V3, lamp: U, q: V3, nq: V3, time: Time) -> Way {
    call(
        "way",
        |(by, from, lamp, q, nq, time): (U, V3, U, V3, V3, Time)| {
            let b_ = ball(by, time);
            let s = spot(b_.c, b_.r, from, q);
            let p = b_.c + s.n * b_.r;
            let to = q - b_.c;
            let t = to.length();
            let cos = -to.dot(nq) / t;
            // Points on a lamp are picked as seen from the middle of the ball, so the far side never is.
            let l = LIGHTS.at(lamp * lamp::STRIDE + lamp::PRIM) * prim::STRIDE;
            let both = MATERIALS
                .at((PRIMS.at(l + prim::MATERIAL) & ((1 << prim::WHAT) - 1)) * mat::STRIDE
                    + mat::BOTH_SIDES)
                .ne(0)
                & PRIMS.at(l + prim::KIND).ne(prim::SPHERE);
            let seen = both | cos.gt(0.0);
            let cos = cos.abs();
            let on = q - p;
            let across = (on.dot(nq)).abs() / on.length();
            let pdf = draws(by, from) / draws_all(from) * lamp_pdf(lamp, b_.c, t, cos, time) * cos
                / (t * t)
                * s.spread
                / across;
            Way {
                pdf: select(s.ok & seen & pdf.gt(0.0) & pdf.lt(f32::INFINITY), pdf, f(0.0)),
                n: s.n,
                cos: s.cos,
                p,
            }
        },
        (by, from, lamp, q, nq, time),
    )
}
/// Whether a search on a surface at `from` finds the way over what `by` is, if that is a ball.
pub(super) fn finds(by: U, from: V3, lamp: U, q: V3, nq: V3, time: Time) -> B {
    pick(
        CASTERS.at(by * caster::STRIDE + caster::WORTH).ne(0),
        || way(by, from, lamp, q, nq, time).pdf.gt(0.0),
        || b(false),
    )
}
/// What clear glass or a mirror sends back at a cosine, and how often a path goes that way.
pub(super) fn shine(m: Matter, cos: F, l: Lanes) -> (S4, F) {
    pick(
        m.kind.eq(mat::MIRROR),
        || (zip(l.curve(m.first), l.curve(m.second), |n, k| fresnel_metal(cos, n, k)), f(1.0)),
        || {
            let r = map(l.curve(m.first), |n| fresnel(cos, n));
            (r, mean(r))
        },
    )
}

/// The part of a lamp's light that is left to a path that came to it over a ball, if it is one that searches find too.
pub(super) fn left_to(left: Left, lamp: U, q: V3, nq: V3, time: Time, other: impl Fn() -> F) -> F {
    let theirs = pick(
        left.pdf.gt(0.0) & left.by.ne(NONE),
        || way(left.by, left.from, lamp, q, nq, time).pdf,
        || f(0.0),
    );
    pick(theirs.gt(0.0), || power(left.pdf, theirs), other)
}
impl Left {
    /// After a mirror's outside sent the path on, as often as `chance`.
    pub(super) fn mirrored(self, by: U, chance: F, reflected: B) -> Left {
        let on = pick(
            reflected & self.pdf.gt(0.0) & self.by.eq(NONE) & by.ne(NONE),
            || CASTERS.at(by * caster::STRIDE + caster::WORTH).ne(0),
            || b(false),
        );
        Left { pdf: select(on, self.pdf * chance, f(0.0)), by, ..self }
    }
    /// After any other surface; `looked` if it searched.
    pub(super) fn scattered(self, from: V3, pdf: F, looked: B) -> Left {
        Left {
            plain: self.plain & pdf.eq(0.0),
            pdf: select(looked, pdf, f(0.0)),
            from,
            by: u(NONE),
        }
    }
}

/// Looks for a lamp in a ball from a surface: `scatter` says what that sends back
/// along the path of light from a direction, with the density of going there, and is
/// 0 for one it can't come from.
#[allow(clippy::too_many_arguments)]
pub(super) fn search(
    hit: Hit,
    wo: V3,
    normal: V3,
    beta: S4,
    l: Lanes,
    rng: Rng,
    time: Time,
    scatter: &dyn Fn(V3) -> (S4, F),
) -> Due {
    let rng = Rng { key: rng.key ^ 0x611A_7E55, ..rng };
    let total = draws_all(hit.p);
    pick(!total.gt(0.0), Due::none, || {
        let (any, luck) = rng.pair(6);
        let (by, _) = again((u(0), any * total), |(i, left)| {
            let left = left - draws(i, hit.p);
            let on = left.ge(0.0) & (i + 1).lt(ARGS.at(arg::CASTERS));
            (on, (select(on, i + 1, i), left))
        });
        let b_ = ball(by, time);
        // How likely a path is to go there by itself, or more: as if all of it lay where the surface looks hardest.
        let away = b_.c - hit.p;
        let d2 = away.dot(away);
        let axis = away * (1.0 / d2.sqrt());
        // The ball around the box around it, as in `trace`.
        let sin2 = (3.0 * b_.r * b_.r / d2).min(1.0);
        let cos = (1.0 - sin2).sqrt();
        let ahead = select(
            (axis.dot(hit.ng) * wo.dot(hit.ng)).lt(0.0),
            -wo,
            normal * (2.0 * wo.dot(normal)) - wo,
        );
        let side = ahead - axis * ahead.dot(axis);
        let to = select(
            ahead.dot(axis).ge(cos),
            ahead,
            axis * cos + side * (sin2 / side.dot(side).max(1e-20)).sqrt(),
        );
        let keep = select(
            sin2.ge(1.0),
            f(1.0),
            (scatter(to).1 * TAU * (sin2 / (1.0 + cos)) * EAGER).clamp(SHY, 1.0),
        );
        pick(luck.ge(keep), Due::none, || {
            let a = aim(b_.c, rng, time);
            let out = Ray { o: b_.c, d: a.d, time };
            let seen = meet(a.prim, out, f(f32::INFINITY));
            pick(!a.ok | !seen.t.finite(), Due::none, || {
                let there = surface(seen, out);
                let w = way(by, hit.p, there.lamp, there.p, there.ng, time);
                pick(w.pdf.eq(0.0), Due::none, || {
                    let (v, pdf) = scatter((w.p - hit.p).normalized());
                    let (glow, on) = (Matter::read(there.material), (there.p - w.p).normalized());
                    let (shine, chance) = shine(
                        Matter::read(
                            (PRIMS.at(b_.prim * prim::STRIDE + prim::MATERIAL)
                                & ((1 << prim::WHAT) - 1))
                                * mat::STRIDE,
                        ),
                        w.cos,
                        l,
                    );
                    let (e, _) = lamp_light(glow, there.p, there.ng, a.prim, time, -on, l);
                    let k = power(w.pdf, pdf * chance) / (w.pdf * keep);
                    let k = if needs().mesh_lamps || needs().spots { k * a.more } else { k };
                    let gain: S4 = std::array::from_fn(|j| beta[j] * v[j] * shine[j] * e[j] * k);
                    let from = leave(hit, w.p - hit.p, time).o;
                    let spot = w.p + w.n * step(b_.prim, w.p);
                    let far = (there.p - spot).length() * (1.0 - 1.0 / 65_536.0) - there.step;
                    let ok = (glow.both_sides | on.dot(there.ng).lt(0.0)) & largest(gain).gt(0.0);
                    Due { turn: select(ok, u(1), u(0)), from, spot, lamp: there.p, far, gain }
                })
            })
        })
    })
}
