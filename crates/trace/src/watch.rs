//! Lets an outsider follow the work without the tracer knowing who it is.

use std::cell::Cell;

/// Told what the tracer does, by the thread that does it. Every call has a
/// default that does nothing, and none can change the picture.
pub trait Watch: Sync {
    /// A pass over so many pieces (tiles, or batches of light paths) starts.
    fn pass(&self, _name: &'static str, _pieces: usize) {}
    fn pass_done(&self) {}
    /// The calling thread starts this piece, and later ends it.
    fn begin(&self, _piece: usize) {}
    fn end(&self, _did: Work) {}
    /// The share of the picture that is finished.
    fn progress(&self, _done: f64) {}
}
impl Watch for () {}

/// Follows only the finished share.
pub struct Progress<F>(pub F);
impl<F: Fn(f64) + Sync> Watch for Progress<F> {
    fn progress(&self, done: f64) {
        self.0(done)
    }
}

/// How much was done, whatever the clock says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    pub rays: u64,
    pub paths: u64,
    /// Tree nodes opened, each a test of eight boxes, and leaves tried.
    pub nodes: u64,
    pub leaves: u64,
}

thread_local! { static STEPS: Cell<(u64, u64)> = const { Cell::new((0, 0)) } }

/// One walk through a tree is over.
#[inline(always)]
pub(crate) fn walked(nodes: u32, leaves: u32) {
    let (n, l) = STEPS.get();
    STEPS.set((n + nodes as u64, l + leaves as u64));
}

/// What this thread did since the last call, besides `rays` and `paths`. Only a
/// count: no picture depends on who asks, or when.
pub fn did(rays: u64, paths: u64) -> Work {
    let (nodes, leaves) = STEPS.take();
    Work { rays, paths, nodes, leaves }
}
