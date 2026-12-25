//! Shapes, and the way a ray takes through the scene to the nearest of them.

use super::*;
use kernel::bundle;

pub(super) const DONE: u32 = u32::MAX;
/// Most a triangle is widened by, as a share of its size.
const LOOSEST: f32 = 1.0 / 16.0;

/// The ray against one primitive, wherever that is.
pub(super) fn meet(prim: U, r: Ray, far: F) -> Near {
    test(prim, moved(prim, r.time, r, |at| at.ray(r)), far)
}

/// The ray against one primitive as laid out.
fn test(prim: U, r: Ray, far: F) -> Near {
    call(
        "meet",
        |(prim, r, far): (U, Ray, F)| {
            let at = prim * prim::STRIDE;
            let kind = PRIMS.at(at + prim::KIND);
            let a = vec_u(&PRIMS, at + prim::DATA);
            let b = vec_u(&PRIMS, at + (prim::DATA + 3));
            let what = PRIMS.at(at + prim::MATERIAL) >> prim::WHAT;
            let miss = || Near { t: f(f32::INFINITY), prim, u: f(0.0), v: f(0.0), what };
            let only = |ok: B, t: F, x: F, y: F| Near {
                t: select(ok, t, f(f32::INFINITY)),
                prim,
                u: x,
                v: y,
                what,
            };
            pick(
                kind.le(prim::QUAD),
                || {
                    // Möller-Trumbore; a quad is the same without the diagonal.
                    let c = vec_u(&PRIMS, at + (prim::DATA + 6));
                    let s = r.o - a;
                    let (p, q) = (r.d.cross(c), s.cross(b));
                    let inv = 1.0 / b.dot(p);
                    let (x, y, t) = (s.dot(p) * inv, r.d.dot(q) * inv, c.dot(q) * inv);
                    let slack = PRIMS.at(at + prim::SLACK).float_bits()
                        * (t.abs() + r.o.largest())
                        * inv.abs();
                    // Along its plane anything would do, so no wider than this.
                    let slack = slack.min(LOOSEST);
                    let most = 1.0 + slack;
                    let inside =
                        select(kind.eq(prim::TRIANGLE), (x + y).le(most), x.le(most) & y.le(most));
                    only(x.ge(-slack) & y.ge(-slack) & inside & t.gt(0.0) & t.lt(far), t, x, y)
                },
                || {
                    pick(
                        kind.eq(prim::SPHERE),
                        || {
                            // From the point of closest approach, as in `trace::shapes`.
                            let radius = b.x;
                            let g = r.o - a;
                            let along = -g.dot(r.d);
                            let nearest = g + r.d * along;
                            let disc = radius * radius - nearest.dot(nearest);
                            pick(disc.lt(0.0), miss, || {
                                let c = g.dot(g) - radius * radius;
                                let q = along + disc.sqrt().with_sign(along);
                                let (x, y) = (q, c / q);
                                let (t0, t1) = (x.min(y), x.max(y));
                                let t = select(t0.gt(0.0), t0, t1);
                                only(q.ne(0.0) & t.gt(0.0) & t.lt(far), t, f(0.0), f(0.0))
                            })
                        },
                        || {
                            let t = (a - r.o).dot(b) / r.d.dot(b);
                            let q = r.o + r.d * t - a;
                            let radius = PRIMS.at(at + (prim::DATA + 6)).float_bits();
                            only(
                                t.gt(0.0)
                                    & t.lt(far)
                                    & (kind.eq(prim::PLANE) | q.dot(q).le(radius * radius)),
                                t,
                                f(0.0),
                                f(0.0),
                            )
                        },
                    )
                },
            )
        },
        (prim, r, far),
    )
}

/// `meet` for what has no box: planes.
pub(super) fn plane(prim: U, r: Ray, far: F) -> Near {
    let r = moved(prim, r.time, r, |at| at.ray(r));
    let at = prim * prim::STRIDE;
    let (a, n) = (vec_u(&PRIMS, at + prim::DATA), vec_u(&PRIMS, at + (prim::DATA + 3)));
    let t = (a - r.o).dot(n) / r.d.dot(n);
    Near {
        t: select(t.gt(0.0) & t.lt(far), t, f(f32::INFINITY)),
        prim,
        u: f(0.0),
        v: f(0.0),
        what: PRIMS.at(at + prim::MATERIAL) >> prim::WHAT,
    }
}

bundle! {
    /// A ray on its way through our own four-wide hierarchy, near child first.
    /// The links and entry distances that wait are in `Stack`.
    pub(super) struct Walk { ray: Ray, inv: V3, /** where to go next, or DONE */ link: U, depth: U, best: Near, /** any hit will do */ any: B, away: Only<Away> }
}
pub(super) struct Stack {
    links: Array<U>,
    enters: Array<F>,
}

pub(super) fn closer(best: Near, h: Near) -> Near {
    select(h.t.lt(best.t), h, best)
}

impl Stack {
    /// Room for a tree, and where things move, for one inside it.
    pub(super) fn new() -> Stack {
        let n = if needs().motion { 2 * STACK } else { STACK };
        Stack { links: Array::new(n), enters: Array::new(n) }
    }
}
impl Walk {
    pub(super) fn new(ray: Ray, far: F, any: B) -> Walk {
        let none = Near { t: far, prim: u(NONE), u: f(0.0), v: f(0.0), what: u(what::SKY) };
        let best =
            count(ARGS.at(arg::ENDLESS), none, |i, best| closer(best, plane(i, ray, best.t)));
        Walk {
            inv: over(ray.d),
            link: select(any & best.prim.ne(NONE), u(DONE), ARGS.at(arg::ROOT)),
            best,
            ..Walk::over(ray, any)
        }
    }
    /// A walk that has ended and found nothing.
    pub(super) fn over(ray: Ray, any: B) -> Walk {
        let none = Near { t: f(0.0), prim: u(NONE), u: f(0.0), v: f(0.0), what: u(what::SKY) };
        Walk {
            ray,
            inv: ray.d,
            link: u(DONE),
            depth: u(0),
            best: none,
            any,
            away: Only::new(|| Away { ray, depth: u(0), inside: b(false) }),
        }
    }
    pub(super) fn found(self) -> B {
        self.best.prim.ne(NONE)
    }

    /// Says in the case for boxes how to go the whole way with 4 lanes. Things
    /// that move have trees of their own, which `walk.h` knows nothing of.
    pub(super) fn by_hand(self) -> Walk {
        if needs().motion {
            return self;
        }
        let (r, inv, n) = (self.ray, self.inv, self.best);
        by_hand(
            4,
            &[BOXES, LEAVES],
            "walk",
            include_str!("walk.h"),
            &[&NODES, &PRIMS],
            &[
                field("ox", r.o.x, false),
                field("oy", r.o.y, false),
                field("oz", r.o.z, false),
                field("dx", r.d.x, false),
                field("dy", r.d.y, false),
                field("dz", r.d.z, false),
                field("ix", inv.x, false),
                field("iy", inv.y, false),
                field("iz", inv.z, false),
                field("link", self.link, false),
                field("any", self.any, false),
                field("t", n.t, true),
                field("prim", n.prim, true),
                field("u", n.u, true),
                field("v", n.v, true),
                field("what", n.what, true),
            ],
        );
        self
    }
    /// Tests the children of a node, goes to the nearest and keeps the others.
    pub(super) fn node(self, stack: &Stack) -> Walk {
        let (r, inv, best) = (self.ray, self.inv, self.best);
        let at = self.link * NODE;
        // Enter and leave distances of child `c`. The factor covers rounding
        // (Ize 2013); NaN from 0·∞ leaves the interval alone.
        let slab = |c: u32| {
            let axis = |k: u32, o: F, inv: F| {
                let (a, b) = (
                    (NODES.at(at + (k * 4 + c)).float_bits() - o) * inv,
                    (NODES.at(at + (k * 4 + 12 + c)).float_bits() - o) * inv,
                );
                (a.min(b), a.max(b))
            };
            let (x, y, z) = (axis(0, r.o.x, inv.x), axis(1, r.o.y, inv.y), axis(2, r.o.z, inv.z));
            let enter = x.0.max(y.0.max(z.0.max(0.0)));
            let leave = x.1.min(y.1.min(z.1.min(f32::INFINITY))) * 1.000_000_4;
            let link = NODES.at(at + 24 + c);
            let hit = enter.le(leave.min(best.t)) & link.ne(NONE);
            (select(hit, enter, f(f32::INFINITY)), select(hit, link, u(DONE)))
        };
        let mut c = [slab(0), slab(1), slab(2), slab(3)];
        // Nearest first; those not hit go last.
        for (i, j) in [(0, 1), (2, 3), (0, 2), (1, 3), (1, 2)] {
            let swap = c[j].0.lt(c[i].0);
            (c[i], c[j]) = (select(swap, c[j], c[i]), select(swap, c[i], c[j]));
        }
        // Farthest first. Where fewer are hit, what is written past the top is
        // written over, which is cheaper than asking.
        let one = |k: usize| select(c[k].1.ne(DONE), u(1), u(0));
        let put = |at: U, k: usize| {
            stack.links.set(at, c[k].1);
            stack.enters.set(at, c[k].0);
        };
        let (a, b) = (self.depth, self.depth + one(3));
        put(a, 3);
        put(b, 2);
        let c_ = b + one(2);
        put(c_, 1);
        let depth = c_ + one(1);
        Walk { link: c[0].1, depth, ..self }.back(stack)
    }
    /// Tests a run of primitives.
    pub(super) fn leaf(self, stack: &Stack) -> Walk {
        if needs().motion {
            return pick(self.link.ge(BRANCH), || self.enter(), || self.run(stack));
        }
        self.run(stack)
    }
    fn run(self, stack: &Stack) -> Walk {
        let (n, from) = (((self.link >> 28) & 7) + 1, self.link & 0x0FFF_FFFF);
        let best = again((u(0), self.best), |(i, best)| {
            let best = closer(best, test(from + i, self.ray, best.t));
            (((i + 1).lt(n)), (i + 1, best))
        })
        .1;
        Walk {
            best,
            link: u(DONE),
            depth: select(self.any & best.prim.ne(NONE), u(0), self.depth),
            ..self
        }
        .back(stack)
    }
    /// With nowhere to go, takes the next link that may still matter.
    pub(super) fn back(self, stack: &Stack) -> Walk {
        let (link, depth) = pick(
            self.link.ne(DONE) | self.depth.eq(0),
            || (self.link, self.depth),
            || {
                again((self.link, self.depth), |(_, depth)| {
                    let top = depth - 1;
                    let link = select(
                        stack.enters.get(top).lt(self.best.t),
                        stack.links.get(top),
                        u(DONE),
                    );
                    (link.eq(DONE) & top.gt(0), (link, top))
                })
            },
        );
        Walk { link, depth, ..self }.leave()
    }
    /// Whose turn it is.
    pub(super) fn state(self) -> U {
        select(
            self.link.eq(DONE),
            select(self.any, u(TURN), self.best.what + SKY),
            select((self.link & LEAF).ne(0), u(LEAVES), u(BOXES)),
        )
    }
}

/// How far to step off the surface at `p`: above rounding, below detail.
pub(super) fn step(prim: U, p: V3) -> F {
    let at = prim * prim::STRIDE;
    let of = |k: u32| vec_u(&PRIMS, at + (prim::DATA + k)).largest();
    // The second vector of a disk or plane is a direction.
    let edge = select(PRIMS.at(at + prim::KIND).le(prim::SPHERE), of(3), f(0.0));
    (p.largest() + of(0) + edge + of(6)) * (1.0 / 1_048_576.0)
}

/// The surface at a hit, rebuilt from the shape so that it lies on it.
pub(super) fn surface(n: Near, r: Ray) -> Hit {
    call(
        "surface",
        |(n, r): (Near, Ray)| {
            let world = r;
            let r = moved(n.prim, r.time, r, |at| at.ray(r));
            let at = n.prim * prim::STRIDE;
            let kind = PRIMS.at(at + prim::KIND);
            let a = vec_u(&PRIMS, at + prim::DATA);
            let b = vec_u(&PRIMS, at + (prim::DATA + 3));
            let (p, ng, ns) = pick(
                kind.le(prim::QUAD),
                || {
                    let c = vec_u(&PRIMS, at + (prim::DATA + 6));
                    let ng = b.cross(c).normalized();
                    let smooth = PRIMS.at(at + prim::SMOOTH);
                    let ns = pick(
                        smooth.eq(NONE),
                        || ng,
                        || {
                            let m = vec_f(&NORMALS, smooth) * (1.0 - n.u - n.v)
                                + vec_f(&NORMALS, smooth + 3) * n.u
                                + vec_f(&NORMALS, smooth + 6) * n.v;
                            select(m.dot(m).gt(0.0), m.normalized(), ng)
                        },
                    );
                    (a + b * n.u + c * n.v, ng, ns)
                },
                || {
                    pick(
                        kind.eq(prim::SPHERE),
                        || {
                            let m = (r.o + r.d * n.t - a).normalized();
                            (a + m * b.x, m, m)
                        },
                        || {
                            let p = r.o + r.d * n.t;
                            (p - b * (p - a).dot(b), b, b)
                        },
                    )
                },
            );
            let material = (PRIMS.at(at + prim::MATERIAL) & ((1 << prim::WHAT) - 1)) * mat::STRIDE;
            let (p, ng, ns) = moved(n.prim, world.time, (p, ng, ns), |at| {
                (at.out(p), at.turn_out(ng), at.turn_out(ns))
            });
            let step = step(n.prim, p);
            Hit {
                t: n.t,
                p,
                ng,
                ns,
                material,
                lamp: PRIMS.at(at + prim::LAMP),
                caster: PRIMS.at(at + prim::CASTER),
                step,
            }
        },
        (n, r),
    )
}

/// A ray that leaves the surface on the side `d` points to.
pub(super) fn leave(h: Hit, d: V3, time: Time) -> Ray {
    Ray { o: h.p + h.ng * h.step.with_sign(d.dot(h.ng)), d, time }
}
