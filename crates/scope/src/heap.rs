//! Memory: exact counts per thread, and a close look at one allocation in
//! every half megabyte, so that both the total and its cause are known.
//!
//! Put `#[global_allocator] static HEAP: scope::Heap = scope::Heap;` in the
//! program. Until the profiler starts it only checks one flag.

use crate::{
    sys,
    thread::{self, Desk},
    unwind,
};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering::*};

pub struct Heap;

static ON: AtomicBool = AtomicBool::new(false);
/// Mean bytes between samples, 0 for counting only.
static EVERY: AtomicU64 = AtomicU64::new(0);
/// Bytes in use, short of what threads still owe.
static LIVE: AtomicI64 = AtomicI64::new(0);
static PEAK: AtomicI64 = AtomicI64::new(0);
/// Orders samples and their frees across threads.
static ORDER: AtomicU64 = AtomicU64::new(1);
/// Threads add to `LIVE` in steps of this size, so `LIVE` is off by at most
/// this much per thread.
const STEP: i64 = 64 << 10;

unsafe impl GlobalAlloc for Heap {
    #[inline]
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let p = System.alloc(l);
        if ON.load(Relaxed) && !p.is_null() {
            taken(p, l.size());
        }
        p
    }
    #[inline]
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        let p = System.alloc_zeroed(l);
        if ON.load(Relaxed) && !p.is_null() {
            taken(p, l.size());
        }
        p
    }
    #[inline]
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        // First, since the address may be someone else's a moment later.
        if ON.load(Relaxed) {
            given(p, l.size());
        }
        System.dealloc(p, l);
    }
    #[inline]
    unsafe fn realloc(&self, p: *mut u8, l: Layout, size: usize) -> *mut u8 {
        if !ON.load(Relaxed) {
            return System.realloc(p, l, size);
        }
        given(p, l.size());
        let q = System.realloc(p, l, size);
        if q.is_null() {
            taken(p, l.size());
        } else {
            taken(q, size);
        }
        q
    }
}

#[inline(always)]
fn add(c: &AtomicU64, v: u64) {
    c.store(c.load(Relaxed).wrapping_add(v), Relaxed);
}

#[inline]
fn owe(d: &Desk, v: i64) {
    let owed = d.owed.load(Relaxed) + v;
    if owed.abs() < STEP {
        d.owed.store(owed, Relaxed);
        return;
    }
    d.owed.store(0, Relaxed);
    let live = LIVE.fetch_add(owed, Relaxed) + owed;
    if owed > 0 {
        PEAK.fetch_max(live, Relaxed);
    }
}
pub(crate) fn settle(d: &Desk) {
    LIVE.fetch_add(d.owed.swap(0, Relaxed), Relaxed);
}

#[inline]
fn taken(p: *mut u8, size: usize) {
    let Some(d) = thread::desk() else { return };
    add(&d.allocated, size as u64);
    add(&d.allocations, 1);
    owe(d, size as i64);
    let until = d.until.load(Relaxed) - size as i64;
    d.until.store(until, Relaxed);
    if until < 0 {
        look(d, p as usize, size);
    }
}

#[inline]
fn given(p: *mut u8, size: usize) {
    let Some(d) = thread::desk() else { return };
    add(&d.freed, size as u64);
    owe(d, -(size as i64));
    if let Some(place) = shelf(p as usize).iter().find(|s| s.load(Relaxed) == p as usize) {
        place.store(0, Relaxed);
        d.blocks.push(&[ORDER.fetch_add(1, Relaxed), 0, p as u64], &[]);
    }
}

/// Addresses of sampled blocks still in use. A free looks at one cache line.
#[repr(align(64))]
struct Shelf([AtomicUsize; 8]);
/// A power of two.
const SHELVES: usize = if cfg!(target_arch = "wasm32") { 64 } else { 4096 };
static SHELF: [Shelf; SHELVES] = [const { Shelf([const { AtomicUsize::new(0) }; 8]) }; SHELVES];
fn shelf(p: usize) -> &'static [AtomicUsize; 8] {
    &SHELF[((p as u64 >> 4).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 52) as usize % SHELVES].0
}

/// Draws how far off the next sample is.
fn toss(d: &Desk, every: u64) -> i64 {
    let mut x = d.dice.load(Relaxed);
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    d.dice.store(x, Relaxed);
    (-(((x >> 11) as f64 + 0.5) / (1u64 << 53) as f64).ln() * every as f64) as i64
}
/// A desk used for the first time.
pub(crate) fn prepare(d: &Desk) {
    d.until.store(toss(d, EVERY.load(Relaxed)), Relaxed);
}

/// Samples are spread like rain over the bytes, so a block of `size` is caught
/// with chance 1 - e^(-size/every), and stands for `size` over that chance.
#[cold]
#[inline(never)]
fn look(d: &'static Desk, p: usize, size: usize) {
    let every = EVERY.load(Relaxed);
    if every == 0 {
        d.until.store(i64::MAX, Relaxed);
        return;
    }
    d.until.store(toss(d, every), Relaxed);
    let chance = -(-(size as f64) / every as f64).exp_m1();
    let mut frames = [0; unwind::DEEP];
    let fp = sys::frame_pointer();
    let n = unwind::walk(
        sys::Registers { pc: look as *const () as usize, sp: fp, fp },
        d.stack_top.load(Relaxed),
        &mut frames,
    );
    // Put on the shelf only if there is room; else its end is never seen.
    let kept = shelf(p).iter().any(|s| s.compare_exchange(0, p, Relaxed, Relaxed).is_ok());
    let span = crate::span::current(d);
    d.blocks.push(
        &[
            ORDER.fetch_add(1, Relaxed),
            1 + kept as u64,
            p as u64,
            (size as f64 / chance) as u64,
            (1.0 / chance).to_bits(),
            span,
        ],
        &frames[..n],
    );
}

pub(crate) fn start(every: u64) {
    EVERY.store(every, Relaxed);
    if every > 0 {
        thread::all().iter().for_each(prepare);
    }
    ON.store(true, Release);
}
pub(crate) fn stop() {
    ON.store(false, Release);
}

/// Bytes in use since the profiler started. Exact when threads are idle and
/// have ended, else within 64 KB per thread.
pub fn live() -> i64 {
    LIVE.load(Relaxed) + thread::all().iter().map(|d| d.owed.load(Relaxed)).sum::<i64>()
}
/// The most bytes in use at once since the last `peak_from_here`.
pub fn peak() -> u64 {
    PEAK.load(Relaxed).max(live()).max(0) as u64
}
/// Starts a new peak and returns the old one, to be put back by `peak_at_least`.
pub(crate) fn peak_from_here() -> i64 {
    let old = peak() as i64;
    PEAK.store(live(), Relaxed);
    old
}
pub(crate) fn peak_at_least(old: i64) {
    PEAK.fetch_max(old, Relaxed);
}
/// Every byte ever asked for, and in how many pieces.
pub fn allocated() -> (u64, u64) {
    (thread::sum(|d| &d.allocated), thread::sum(|d| &d.allocations))
}
