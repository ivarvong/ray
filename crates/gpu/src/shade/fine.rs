//! How fine 32 bits are: the same traversal and surfaces, one ray at a time,
//! with what goes wrong written out. `crate::fine` compares with 64 bits.

use super::*;

pub const RAYS: Input<F> = Input::new("rays");
pub const OUT: Output<F> = Output::new("out");
/// Steps off the surface that are tried, as powers of two of the numbers' size.
pub const STEPS: std::ops::RangeInclusive<i32> = 16..=25;

/// Input: origin, direction, a direction to leave by, and the middle of the one
/// convex thing there is, so that nothing may be met on the way out. Out:
/// primitive plus one (0 for none), point, step size of 2⁰, and one bit for each
/// of `STEPS` at which something was.
pub fn trial() -> Program {
    program("fine", |i| {
        let r = |k: u32| RAYS.at(i * 12 + k);
        let ray =
            Ray { o: v3(r(0), r(1), r(2)), d: v3(r(3), r(4), r(5)), time: Time::new(|| f(0.5)) };
        let stack = Stack::new();
        let walk = |ray: Ray, any: bool| {
            again(Walk::new(ray, f(f32::INFINITY), b(any)), |w| {
                let w = pick(
                    w.link.eq(DONE),
                    || w,
                    || pick((w.link & LEAF).ne(0), || w.leaf(&stack), || w.node(&stack)),
                );
                (w.link.ne(DONE), w)
            })
        };
        let w = walk(ray, false);
        pick(
            w.found(),
            || {
                let h = surface(w.best, ray);
                let ng = select(h.ng.dot(h.p - v3(r(9), r(10), r(11))).gt(0.0), h.ng, -h.ng);
                let out = v3(r(6), r(7), r(8));
                let out = select(out.dot(ng).gt(0.0), out, -out);
                let mut again = f(0.0);
                for (k, p) in STEPS.enumerate() {
                    let step = h.step * 2f32.powi(20 - p);
                    let o = h.p + ng * step;
                    again = again
                        + select(
                            walk(Ray { o, d: out, ..ray }, true).found(),
                            f((1u32 << k) as f32),
                            f(0.0),
                        );
                }
                for (k, v) in
                    [(w.best.prim + 1).to_f(), h.p.x, h.p.y, h.p.z, h.step * 1_048_576.0, again]
                        .into_iter()
                        .enumerate()
                {
                    OUT.set(i * 6 + k as u32, v);
                }
            },
            || OUT.set(i * 6, f(0.0)),
        );
    })
}
