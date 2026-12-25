//! Things that move while the shutter is open. Everything is laid out as it
//! stands in the middle of the exposure. What moves has a turn and a shift for
//! moments in between, and rays are carried into its frame instead: still
//! things cost nothing, and a moving one keeps a search tree of its own.
//!
//! None of this is built for a scene where nothing moves.

use super::*;
use kernel::{bundle, ir, Value};

/// Words that exist only in kernels for scenes with motion.
#[derive(Clone, Copy)]
pub(super) struct Only<T>(Option<T>);
impl<T: Value> Value for Only<T> {
    fn types(out: &mut Vec<ir::Ty>) {
        if needs().motion {
            T::types(out);
        }
    }
    fn put(&self, out: &mut Vec<ir::Id>) {
        if let Some(v) = &self.0 {
            v.put(out);
        }
    }
    fn take(from: &mut dyn Iterator<Item = ir::Id>) -> Self {
        Only::new(|| T::take(from))
    }
}
impl<T> Only<T> {
    pub(super) fn new(v: impl FnOnce() -> T) -> Self {
        Only(needs().motion.then(v))
    }
    pub(super) fn get(self) -> T {
        self.0.expect("only asked for where things move")
    }
}
/// When a ray is on its way: 0 as the shutter opens, 1 as it shuts. Exists only
/// in kernels for scenes where that matters: something moves, or a shader asks.
#[derive(Clone, Copy)]
pub(super) struct Time(Option<F>);
fn timed() -> bool {
    needs().motion || needs().clock
}
impl Value for Time {
    fn types(out: &mut Vec<ir::Ty>) {
        if timed() {
            F::types(out);
        }
    }
    fn put(&self, out: &mut Vec<ir::Id>) {
        if let Some(v) = &self.0 {
            v.put(out);
        }
    }
    fn take(from: &mut dyn Iterator<Item = ir::Id>) -> Self {
        Time::new(|| F::take(from))
    }
}
impl Time {
    pub(super) fn new(v: impl FnOnce() -> F) -> Self {
        Time(timed().then(v))
    }
    pub(super) fn get(self) -> F {
        self.0.expect("only asked for where things move")
    }
    /// Seconds from the start of the scene, for shaders; 0 where none asks.
    pub(super) fn seconds(self) -> F {
        if needs().clock {
            ARGS.at(arg::OPEN).float_bits() + ARGS.at(arg::SPAN).float_bits() * self.get()
        } else {
            f(0.0)
        }
    }
}

bundle! {
    /// Where something is at one moment: `pivot`, which it turns about, is at `at`.
    pub(super) struct Pose { v: V3, w: F, pivot: V3, at: V3 }
}

fn pose(who: U, time: F) -> Pose {
    call(
        "pose",
        |(who, time): (U, F)| {
            let first = who * mover::STRIDE;
            let x = time * (mover::KEYS - 1) as f32;
            let k = x.to_u().min(mover::KEYS - 2);
            let f = x - k.to_f();
            let at = first + mover::KEY + k * mover::POSE;
            let mix = |i: u32| {
                let a = MOVERS.at(at + i);
                a + (MOVERS.at(at + (i + mover::POSE)) - a) * f
            };
            // Between turns this close, a straight line is as good as an arc.
            let (v, w) = (v3(mix(0), mix(1), mix(2)), mix(3));
            let k = 1.0 / (v.dot(v) + w * w).sqrt();
            Pose {
                v: v * k,
                w: w * k,
                pivot: vec_f(&MOVERS, first),
                at: v3(mix(4), mix(5), mix(6)),
            }
        },
        (who, time),
    )
}

impl Pose {
    fn turn(self, d: V3, v: V3) -> V3 {
        let t = v.cross(d) * 2.0;
        d + t * self.w + v.cross(t)
    }
    /// From where things are laid out to where they are.
    pub(super) fn out(self, p: V3) -> V3 {
        self.at + self.turn_out(p - self.pivot)
    }
    pub(super) fn turn_out(self, d: V3) -> V3 {
        self.turn(d, self.v)
    }
    pub(super) fn back(self, p: V3) -> V3 {
        self.pivot + self.turn_back(p - self.at)
    }
    pub(super) fn turn_back(self, d: V3) -> V3 {
        self.turn(d, -self.v)
    }
    pub(super) fn ray(self, r: Ray) -> Ray {
        Ray { o: self.back(r.o), d: self.turn_back(r.d), ..r }
    }
}

/// Runs `f` with the pose of primitive `prim`, if that is part of something
/// that moves; otherwise `still` stands.
pub(super) fn moved<T: Value>(prim: U, time: Time, still: T, f: impl FnOnce(Pose) -> T) -> T {
    if !needs().motion {
        return still;
    }
    let who = PRIMS.at(prim * prim::STRIDE + prim::MOVER);
    pick(who.eq(NONE), || still.clone(), || f(pose(who, time.get())))
}
/// The same for the camera, whose numbers are those of the first mover.
pub(super) fn filmed<T>(time: Time, still: T, f: impl FnOnce(Pose) -> T) -> T {
    if needs().motion {
        f(pose(u(0), time.get()))
    } else {
        still
    }
}

bundle! {
    /// While a ray is inside something that moves: the ray outside, and how
    /// many links wait there. `inside` is false in the open.
    pub(super) struct Away { ray: Ray, depth: U, inside: B }
}

impl Walk {
    /// Into the branch that a leaf stands for. Call only where things move.
    pub(super) fn enter(self) -> Walk {
        let at = (self.link & 0x0FFF_FFFF) * branch::STRIDE;
        let away = self.away.get();
        let ray = pose(BRANCHES.at(at + branch::MOVER), away.ray.time.get()).ray(away.ray);
        Walk {
            ray,
            inv: over(ray.d),
            link: BRANCHES.at(at + branch::ROOT),
            away: Only::new(|| Away { depth: self.depth, inside: b(true), ..away }),
            ..self
        }
    }
    /// Back in the open, if the last link that was taken had waited there.
    pub(super) fn leave(self) -> Walk {
        if !needs().motion {
            return self;
        }
        let away = self.away.get();
        pick(
            away.inside & (self.link.eq(DONE) | self.depth.lt(away.depth)),
            || Walk {
                ray: away.ray,
                inv: over(away.ray.d),
                away: Only::new(|| Away { inside: b(false), ..away }),
                ..self
            },
            || self,
        )
    }
}

pub(super) fn over(d: V3) -> V3 {
    v3(1.0 / d.x, 1.0 / d.y, 1.0 / d.z)
}
