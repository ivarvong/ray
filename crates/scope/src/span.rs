//! Spans for stages, pieces for tiles. A stage is opened on the main thread and
//! every thread working then belongs to it, so tracing code need not pass
//! anything around.

use crate::{
    heap, sys,
    thread::{self, Desk},
};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};
use std::sync::Mutex;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Text(String),
    Int(i64),
    Real(f64),
    Yes(bool),
}
impl From<&str> for Value {
    fn from(v: &str) -> Value {
        Value::Text(v.into())
    }
}
impl From<String> for Value {
    fn from(v: String) -> Value {
        Value::Text(v)
    }
}
impl From<u64> for Value {
    fn from(v: u64) -> Value {
        Value::Int(v as i64)
    }
}
impl From<u32> for Value {
    fn from(v: u32) -> Value {
        Value::Int(v as i64)
    }
}
impl From<usize> for Value {
    fn from(v: usize) -> Value {
        Value::Int(v as i64)
    }
}
impl From<f64> for Value {
    fn from(v: f64) -> Value {
        Value::Real(v)
    }
}
impl From<bool> for Value {
    fn from(v: bool) -> Value {
        Value::Yes(v)
    }
}

#[derive(Clone, Debug)]
pub struct Done {
    pub id: u64,
    pub parent: u64,
    pub name: &'static str,
    pub start: u64,
    pub end: u64,
    pub thread: u64,
    pub notes: Vec<(&'static str, Value)>,
    pub failed: Option<String>,
}

pub(crate) static ON: AtomicBool = AtomicBool::new(false);
static NEXT: AtomicU64 = AtomicU64::new(0);
/// The innermost stage open on the main thread.
static STAGE: AtomicU64 = AtomicU64::new(0);
pub(crate) static DONE: Mutex<Vec<Done>> = Mutex::new(Vec::new());

pub(crate) fn seed(v: u64) {
    NEXT.store(v, Relaxed);
}
/// Span ids that no other run is likely to use.
pub(crate) fn new_id() -> u64 {
    let mut x = NEXT.fetch_add(0x9E37_79B9_7F4A_7C15, Relaxed);
    x = (x ^ x >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ x >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
    (x ^ x >> 31).max(1)
}

/// The span that work on this desk belongs to.
pub(crate) fn current(d: &Desk) -> u64 {
    let own = d.span.load(Relaxed);
    if own != 0 {
        own
    } else {
        STAGE.load(Relaxed)
    }
}

/// Open until dropped.
#[must_use = "a span ends when it is dropped"]
pub struct Span {
    done: Option<Done>,
    before: u64,
    main: bool,
    peak: i64,
    allocated: u64,
}

fn open(name: &'static str, main: bool) -> Span {
    let none = Span { done: None, before: 0, main, peak: 0, allocated: 0 };
    if !ON.load(Relaxed) {
        return none;
    }
    let Some(d) = thread::desk() else { return none };
    let (id, parent) = (new_id(), current(d));
    let before = if main { STAGE.swap(id, Relaxed) } else { d.span.swap(id, Relaxed) };
    let peak = if main { heap::peak_from_here() } else { 0 };
    let allocated = if main { heap::allocated().0 } else { d.allocated.load(Relaxed) };
    Span {
        done: Some(Done {
            id,
            parent,
            name,
            start: sys::steady(),
            end: 0,
            thread: d.id.load(Relaxed),
            notes: vec![],
            failed: None,
        }),
        before,
        main,
        peak,
        allocated,
    }
}

/// A step of the whole program, such as building the world. Threads that work
/// meanwhile count towards it.
pub fn stage(name: &'static str) -> Span {
    open(name, true)
}
/// A step of the calling thread alone.
pub fn span(name: &'static str) -> Span {
    open(name, false)
}

impl Span {
    pub(crate) fn adopt(&mut self, parent: u64) {
        if let Some(d) = &mut self.done {
            d.parent = parent;
        }
    }
    pub fn note(&mut self, key: &'static str, value: impl Into<Value>) {
        if let Some(d) = &mut self.done {
            d.notes.push((key, value.into()));
        }
    }
    pub fn fail(&mut self, why: impl std::fmt::Display) {
        if let Some(d) = &mut self.done {
            d.failed = Some(why.to_string());
        }
    }
}

impl Drop for Span {
    fn drop(&mut self) {
        let Some(mut done) = self.done.take() else { return };
        done.end = sys::steady();
        let Some(d) = thread::desk() else { return };
        if self.main {
            STAGE.store(self.before, Relaxed);
            done.notes.push(("render.heap.peak", heap::peak().into()));
            done.notes
                .push(("render.heap.allocated", (heap::allocated().0 - self.allocated).into()));
            heap::peak_at_least(self.peak);
        } else {
            d.span.store(self.before, Relaxed);
            done.notes.push((
                "render.heap.allocated",
                (d.allocated.load(Relaxed) - self.allocated).into(),
            ));
        }
        DONE.lock().unwrap_or_else(|e| e.into_inner()).push(done);
    }
}

/// How much a piece of work came to, whatever the clock says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    pub rays: u64,
    pub paths: u64,
    /** tree nodes opened */
    pub nodes: u64,
    /** tree leaves tried */
    pub leaves: u64,
}
impl Work {
    pub(crate) fn add(&mut self, o: Work) {
        *self = Work {
            rays: self.rays + o.rays,
            paths: self.paths + o.paths,
            nodes: self.nodes + o.nodes,
            leaves: self.leaves + o.leaves,
        };
    }
    pub(crate) fn notes(self) -> [(&'static str, Value); 4] {
        [
            ("render.rays", self.rays.into()),
            ("render.paths", self.paths.into()),
            ("render.nodes", self.nodes.into()),
            ("render.leaves", self.leaves.into()),
        ]
    }
}

/// One tile or batch as it was done.
#[derive(Clone, Copy, Debug)]
pub struct Piece {
    pub span: u64,
    pub index: u64,
    pub thread: u64,
    pub start: u64,
    pub end: u64,
    pub work: Work,
}

/// The calling thread begins tile or batch `index`. Costs one clock reading.
#[inline]
pub fn begin(index: usize) {
    if !ON.load(Relaxed) {
        return;
    }
    if let Some(d) = thread::desk() {
        d.begun.store(sys::steady(), Relaxed);
        d.piece.store(index as u64 + 1, Relaxed);
    }
}
/// And ends it.
#[inline]
pub fn end(did: Work) {
    if !ON.load(Relaxed) {
        return;
    }
    let Some(d) = thread::desk() else { return };
    let index = d.piece.swap(0, Relaxed);
    if index == 0 {
        return;
    }
    for (total, more) in
        [(&d.rays, did.rays), (&d.paths, did.paths), (&d.nodes, did.nodes), (&d.leaves, did.leaves)]
    {
        total.store(total.load(Relaxed) + more, Relaxed);
    }
    d.pieces.push(
        &[
            current(d),
            index - 1,
            d.id.load(Relaxed),
            d.begun.load(Relaxed),
            sys::steady(),
            did.rays,
            did.paths,
            did.nodes,
            did.leaves,
        ],
        &[],
    );
}
