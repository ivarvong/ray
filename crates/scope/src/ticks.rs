//! The processor profile: where each thread is, asked again after every few
//! milliseconds of its own processor time. Idle threads cost and count nothing.

#![cfg_attr(target_arch = "wasm32", allow(dead_code, unused_imports))]

use crate::{
    span,
    sys::{self, Registers},
    thread::{self, Desk},
    unwind,
};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

static PERIOD: AtomicU64 = AtomicU64::new(0);

/// Notes where `d` is, on behalf of `weight` nanoseconds. Allocates nothing.
fn note(d: &Desk, r: Registers, weight: u64) {
    let mut frames = [0; unwind::DEEP];
    let n = unwind::walk(r, d.stack_top.load(Relaxed), &mut frames);
    d.ticks.push(
        &[sys::steady(), weight, span::current(d), d.piece.load(Relaxed), d.id.load(Relaxed)],
        &frames[..n],
    );
}

#[cfg(target_os = "linux")]
pub fn start(period: u64) {
    PERIOD.store(period, Relaxed);
    sys::on_tick(|r, missed| {
        if let Some(d) = thread::mine() {
            note(d, r, PERIOD.load(Relaxed) * (1 + missed as u64))
        }
    });
}

/// Apple's own signal timers favour some threads over others, so here a thread
/// goes round, and stops for a moment each one that has worked since last time.
#[cfg(target_os = "macos")]
pub fn start(period: u64) {
    let running = PERIOD.swap(period, Relaxed) > 0;
    if running || period == 0 {
        return;
    }
    let round = || {
        thread::stay_outside();
        loop {
            let period = PERIOD.load(Relaxed);
            if period == 0 {
                return;
            }
            std::thread::sleep(std::time::Duration::from_nanos(period));
            sys::say(0, 1);
            for d in thread::all() {
                let port = d.port.load(std::sync::atomic::Ordering::Acquire);
                if port == 0 {
                    continue;
                }
                let Some(now) = sys::time_of(port) else { sys::say(1, 1); continue };
                let worked = now.saturating_sub(d.seen.swap(now, Relaxed));
                sys::say(2, (worked == 0) as u64);
                if worked > 0 {
                    sys::while_stopped(port, |r| note(d, r, worked));
                }
            }
        }
    };
    let _ = std::thread::Builder::new().name("scope ticks".into()).spawn(round);
}

pub fn stop() {
    PERIOD.store(0, Relaxed);
}

/// Nothing can look at a WebAssembly thread from outside.
#[cfg(target_arch = "wasm32")]
pub fn start(_: u64) {}
