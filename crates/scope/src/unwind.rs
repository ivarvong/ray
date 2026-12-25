//! Who called whom, read from the chain of frame pointers. The build must keep
//! them (`-C force-frame-pointers=yes`); on Apple chips they are always there.

use crate::sys::{Module, Registers};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

pub const DEEP: usize = 48;
/// The code of this program itself, as opposed to system libraries.
static OURS: [AtomicUsize; 2] = [AtomicUsize::new(0), AtomicUsize::new(0)];

pub fn ours(m: &Module) {
    OURS[0].store(m.start as usize, Relaxed);
    OURS[1].store(m.end as usize, Relaxed);
}
fn is_ours(pc: usize) -> bool {
    (OURS[0].load(Relaxed)..OURS[1].load(Relaxed)).contains(&pc)
}

/// Fills `out` with code addresses, innermost first, and returns how many.
/// Reads only between the stack pointer and `top`, so a broken chain ends the
/// walk instead of the program. Safe in a signal handler.
pub fn walk(r: Registers, top: usize, out: &mut [usize; DEEP]) -> usize {
    // WebAssembly keeps its calls where code cannot see them.
    if cfg!(target_arch = "wasm32") {
        return 0;
    }
    out[0] = r.pc;
    let mut n = 1;
    let word = |at: usize| unsafe { *(at as *const usize) };
    // System libraries such as libm keep no chain, so look for the call that
    // led there: the first word on the stack that follows a call in our code.
    if cfg!(target_arch = "x86_64") && !is_ours(r.pc) && r.sp % 8 == 0 {
        let end = top.min(r.sp + 256 * 8);
        let found = (r.sp..end.saturating_sub(8))
            .step_by(8)
            .find(|&at| is_ours(word(at)) && follows_call(word(at)));
        if let Some(at) = found {
            if at + 8 != r.fp + 16 {
                out[n] = word(at);
                n += 1;
            }
        }
    }
    let (mut fp, mut low) = (r.fp, r.sp);
    while n < DEEP && fp % 8 == 0 && fp >= low && fp + 16 <= top {
        let (next, back) = (word(fp), word(fp + 8));
        if back < 4096 {
            break;
        }
        out[n] = back;
        n += 1;
        (low, fp) = (fp + 16, next);
    }
    n
}

/// Whether the bytes before `at` are a call instruction.
fn follows_call(at: usize) -> bool {
    let b = |back: usize| unsafe { *((at - back) as *const u8) };
    b(5) == 0xe8 || [2, 3, 6, 7].iter().any(|&k| b(k) == 0xff && (b(k - 1) >> 3) & 7 == 2)
}
