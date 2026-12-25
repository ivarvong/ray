//! What each thread writes down about itself. Only the thread writes, only the
//! collector reads, so nothing here waits and nothing is shared while tracing.

use crate::sys;
use std::cell::Cell;
use std::ffi::c_void;
use std::ptr::null_mut;
#[cfg(target_os = "linux")]
use std::sync::atomic::AtomicI32;
use std::sync::atomic::{
    AtomicBool, AtomicI64, AtomicPtr, AtomicU32, AtomicU64, AtomicUsize, Ordering::*,
};
use std::sync::OnceLock;

/// One writer, one reader, records of whole words, dropped when full.
pub struct Ring {
    size: usize,
    words: AtomicPtr<AtomicU64>,
    head: AtomicU64,
    tail: AtomicU64,
    pub lost: AtomicU64,
}

impl Ring {
    const fn new(size: usize) -> Ring {
        Ring {
            size,
            words: AtomicPtr::new(null_mut()),
            head: AtomicU64::new(0),
            tail: AtomicU64::new(0),
            lost: AtomicU64::new(0),
        }
    }
    fn open(&self) {
        if self.words.load(Relaxed).is_null() {
            if let Some(p) = sys::pages(self.size * 8) {
                self.words.store(p.cast(), Release);
            }
        }
    }
    fn slot(&self, words: *mut AtomicU64, i: u64) -> &AtomicU64 {
        unsafe { &*words.add(i as usize % self.size) }
    }

    /// Safe in a signal handler. A record is its length, `head`, then `rest`.
    pub fn push(&self, head: &[u64], rest: &[usize]) {
        let words = self.words.load(Relaxed);
        let at = self.head.load(Relaxed);
        let len = 1 + head.len() + rest.len();
        if words.is_null() || at + len as u64 > self.tail.load(Acquire) + self.size as u64 {
            self.lost.store(self.lost.load(Relaxed) + 1, Relaxed);
            return;
        }
        self.slot(words, at).store(len as u64, Relaxed);
        for (i, w) in head.iter().copied().chain(rest.iter().map(|w| *w as u64)).enumerate() {
            self.slot(words, at + 1 + i as u64).store(w, Relaxed);
        }
        self.head.store(at + len as u64, Release);
    }

    /// Hands every waiting record to `each`, without its length.
    pub fn drain(&self, scratch: &mut Vec<u64>, mut each: impl FnMut(&[u64])) {
        let words = self.words.load(Acquire);
        if words.is_null() {
            return;
        }
        let (mut at, end) = (self.tail.load(Relaxed), self.head.load(Acquire));
        while at < end {
            let len = self.slot(words, at).load(Relaxed);
            scratch.clear();
            scratch.extend((1..len).map(|i| self.slot(words, at + i).load(Relaxed)));
            each(scratch);
            at += len;
        }
        self.tail.store(at, Release);
    }
}

/// The desk a thread sits at while it runs. Counters keep growing when the desk
/// changes hands, so the sum over all desks is the sum over all threads.
#[repr(align(128))]
pub struct Desk {
    taken: AtomicBool,
    pub id: AtomicU64,
    #[cfg(target_os = "linux")]
    timer: AtomicI32,
    #[cfg(target_os = "macos")]
    pub port: AtomicU32,
    #[cfg(target_os = "macos")]
    pub seen: AtomicU64,
    pub stack_top: AtomicUsize,
    /// The span this thread itself opened last, 0 if none.
    pub span: AtomicU64,
    /// The tile or batch in hand, counted from 1, and when it was begun.
    pub piece: AtomicU64,
    pub begun: AtomicU64,
    pub allocated: AtomicU64,
    pub freed: AtomicU64,
    pub allocations: AtomicU64,
    /// Bytes not yet added to the shared total.
    pub owed: AtomicI64,
    /// Bytes to go until an allocation is looked at closely.
    pub until: AtomicI64,
    pub dice: AtomicU64,
    pub rays: AtomicU64,
    pub paths: AtomicU64,
    pub nodes: AtomicU64,
    pub leaves: AtomicU64,
    pub ticks: Ring,
    pub blocks: Ring,
    pub pieces: Ring,
}

const DESKS: usize = if cfg!(target_arch = "wasm32") { 1 } else { 256 };
/// Words in each ring. Without a collector thread to empty them, a Wasm host calls
/// `Scope::poll` now and then.
const SMALL: bool = cfg!(target_arch = "wasm32");
const TICKS: usize = if SMALL { 1 } else { 1 << 14 };
const BLOCKS: usize = if SMALL { 1 << 13 } else { 1 << 16 };
const PIECES: usize = if SMALL { 1 << 14 } else { 1 << 15 };
static ALL: [Desk; DESKS] = [const {
    Desk {
        taken: AtomicBool::new(false),
        id: AtomicU64::new(0),
        #[cfg(target_os = "linux")]
        timer: AtomicI32::new(-1),
        #[cfg(target_os = "macos")]
        port: AtomicU32::new(0),
        #[cfg(target_os = "macos")]
        seen: AtomicU64::new(0),
        stack_top: AtomicUsize::new(0),
        span: AtomicU64::new(0),
        piece: AtomicU64::new(0),
        begun: AtomicU64::new(0),
        allocated: AtomicU64::new(0),
        freed: AtomicU64::new(0),
        allocations: AtomicU64::new(0),
        owed: AtomicI64::new(0),
        until: AtomicI64::new(0),
        dice: AtomicU64::new(0),
        rays: AtomicU64::new(0),
        paths: AtomicU64::new(0),
        nodes: AtomicU64::new(0),
        leaves: AtomicU64::new(0),
        ticks: Ring::new(TICKS),
        blocks: Ring::new(BLOCKS),
        pieces: Ring::new(PIECES),
    }
}; DESKS];
/// Desks ever used, so readers need not look at the rest.
static USED: AtomicU32 = AtomicU32::new(0);
static KEY: OnceLock<sys::Key> = OnceLock::new();
/// Nanoseconds between ticks, 0 for none.
static PERIOD: AtomicU64 = AtomicU64::new(0);
/// Threads that found no free desk.
pub static STANDING: AtomicU64 = AtomicU64::new(0);

const OUTSIDE: *const Desk = 1 as *const Desk;
thread_local! { static MINE: Cell<*const Desk> = const { Cell::new(std::ptr::null()) } }

pub fn all() -> &'static [Desk] {
    &ALL[..(USED.load(Acquire) as usize).min(DESKS)]
}
pub fn sum(f: fn(&Desk) -> &AtomicU64) -> u64 {
    all().iter().map(|d| f(d).load(Relaxed)).sum()
}
/// How many threads are being watched now.
pub fn present() -> usize {
    all().iter().filter(|d| d.taken.load(Relaxed)).count()
}

/// Prepares desks. `period` is 0 to leave out the processor profile.
pub fn open(period: u64) {
    PERIOD.store(period, Relaxed);
    KEY.get_or_init(|| sys::on_exit(leave));
}
/// Later threads get no ticks. Those already ticking stop.
pub fn close() {
    PERIOD.store(0, Relaxed);
    #[cfg(target_os = "linux")]
    for d in all() {
        let t = d.timer.swap(-1, Relaxed);
        if t >= 0 {
            sys::stop_timer(t);
        }
    }
}

/// The calling thread's desk, if it already has one. Safe in a signal handler.
#[cfg(target_os = "linux")]
#[inline(always)]
pub fn mine() -> Option<&'static Desk> {
    let d = MINE.get();
    if d as usize > 1 {
        Some(unsafe { &*d })
    } else {
        None
    }
}
/// The calling thread's desk, taking one if needed.
#[inline(always)]
pub fn desk() -> Option<&'static Desk> {
    let d = MINE.get();
    if d as usize > 1 {
        return Some(unsafe { &*d });
    }
    if d == OUTSIDE {
        None
    } else {
        sit()
    }
}
/// The calling thread is part of the profiler and is not to be profiled.
///
/// It may have taken a desk already, since starting a thread allocates. That desk goes back: on a Mac the
/// thread that stops others for a look would come round to it, and stop itself for good.
pub fn stay_outside() {
    let d = MINE.replace(OUTSIDE);
    if let (true, Some(&key)) = (d as usize > 1, KEY.get()) {
        sys::keep(key, null_mut());
        unsafe { leave(d as *mut c_void) }
    }
}

#[cold]
fn sit() -> Option<&'static Desk> {
    let key = *KEY.get()?;
    // Whatever this allocates must not come back here.
    MINE.set(OUTSIDE);
    let Some((i, d)) = ALL
        .iter()
        .enumerate()
        .find(|(_, d)| d.taken.compare_exchange(false, true, AcqRel, Relaxed).is_ok())
    else {
        STANDING.fetch_add(1, Relaxed);
        return None;
    };
    for r in [&d.ticks, &d.blocks, &d.pieces] {
        r.open();
    }
    d.id.store(sys::thread_id(), Relaxed);
    d.stack_top.store(sys::stack_top(), Relaxed);
    d.span.store(0, Relaxed);
    d.piece.store(0, Relaxed);
    if d.dice.load(Relaxed) == 0 {
        d.dice.store(sys::steady() ^ (i as u64 + 1) << 48 | 1, Relaxed);
        crate::heap::prepare(d);
    }
    USED.fetch_max(i as u32 + 1, AcqRel);
    sys::keep(key, (d as *const Desk).cast());
    MINE.set(d);
    #[cfg(target_os = "macos")]
    {
        d.seen.store(0, Relaxed);
        d.port.store(sys::port(), Release);
    }
    #[cfg(target_os = "linux")]
    {
        let p = PERIOD.load(Relaxed);
        if p > 0 {
            d.timer.store(sys::start_timer(p).unwrap_or(-1), Relaxed);
        }
    }
    Some(d)
}

unsafe extern "C" fn leave(d: *mut c_void) {
    let d = &*d.cast::<Desk>();
    MINE.set(OUTSIDE);
    #[cfg(target_os = "macos")]
    d.port.store(0, Release);
    #[cfg(target_os = "linux")]
    {
        let t = d.timer.swap(-1, Relaxed);
        if t >= 0 {
            sys::stop_timer(t);
        }
    }
    crate::heap::settle(d);
    d.taken.store(false, Release);
}
