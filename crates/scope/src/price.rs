//! What watching costs, one action at a time, so that the cost of a whole
//! render can be worked out instead of hunted for in the noise.

use crate::{span, sys, Work};
use std::hint::black_box;

/// Nanoseconds for one action, the best of several hundred goes of 200.
fn each(mut f: impl FnMut()) -> f64 {
    (0..300)
        .map(|_| {
            let t = sys::steady();
            for _ in 0..200 {
                f();
            }
            (sys::steady() - t) as f64 / 200.0
        })
        .fold(f64::INFINITY, f64::min)
}

/// Prices of a tile, of an allocation with its free, and of one look at a
/// running thread, signal and all. Call it with profiling on, then off; the
/// difference is what profiling adds. The look is 0 where it can't be tried.
pub struct Prices {
    pub piece: f64,
    pub allocation: f64,
    pub look: f64,
}

pub fn now() -> Prices {
    Prices {
        piece: each(|| {
            span::begin(1);
            span::end(Work::default());
        }),
        allocation: each(|| {
            black_box(Vec::<u8>::with_capacity(black_box(64)));
        }),
        look: if span::ON.load(std::sync::atomic::Ordering::Relaxed) { deep(20) } else { 0.0 },
    }
}

/// A stack of ordinary depth, since each frame costs a little.
#[inline(never)]
fn deep(n: u32) -> f64 {
    if n > 0 {
        return black_box(deep(n - 1));
    }
    each(sys::poke)
}
