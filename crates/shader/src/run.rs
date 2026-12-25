//! Works a stage out for one place at a time, as the 64-bit reference and the
//! check at load do, or for eight, as `stream` does. The same bits as the kernel interpreter, which is
//! the definition. `plan` makes the steps few; here each is made quick. Pure
//! Rust, nothing written at run time, so it runs wherever the renderer does.

use crate::door::{In, Stage};
use crate::plan::{plan, reads, writes, Act, Item, Part, Plan, NONE, PACES, SHORT, SHORT_EIGHT};
use kernel::ir::{Func, Id, Ty};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

/// `act` is an `Act`, more by `FOUR` for one that does four side by side, or
/// one of those below. `d` is where the result goes. A jump goes to `d`, and
/// 65,536 times `b`.
#[derive(Clone, Copy)]
struct Step<I> {
    act: u8,
    d: I,
    a: I,
    b: I,
    c: I,
    e: I,
}
const FOUR: u8 = 128;
/// `Copy` for the lanes where `b` is true; one and four. Only eight places at once need it.
const MERGE: u8 = 248;
const MERGE_FOUR: u8 = 249;
const GATHER: u8 = 250;
const SPREAD: u8 = 251;
const JUMP: u8 = 252;
/// Where `a` is false.
const UNLESS: u8 = 253;
/// Where `a` is true.
const WHEN: u8 = 254;

/// Room for every value whose number has 16 bits, and for three more behind
/// the last, so that no access needs a check. Longer stages use `VAST`.
const ROOM: usize = (1 << 16) + 3;
const VAST: usize = 1 << 21;
enum Steps {
    Short(Vec<Step<u16>>),
    Long(Vec<Step<u32>>),
}

/// Runs a stage somewhere else, from its arguments to its results, for four
/// places at once: in the Wasm that `encode` wrote, say. The bits are the same
/// either way.
pub type Far = Box<dyn Fn(&[[u32; 4]], &mut [[u32; 4]]) + Send + Sync>;
pub struct Runner {
    steps: Steps,
    /** in place before a run, behind the arguments */
    consts: Vec<u32>,
    params: usize,
    results: Vec<u32>,
    far: Option<Far>,
    /** operations of all but loops, and of a turn */
    pub rates: (u64, u64),
    pub turns: u32,
    /** runs with one row of numbers only */
    settled: bool,
    /** no other has it */
    pub id: u64,
    /** how often each argument changes, and the step to start at when the slowest that did is of a pace */
    paces: Vec<u32>,
    begin: [usize; PACES + 1],
}

/// What a runner works in. While the same one has it, it does again only what
/// follows from arguments that changed.
#[derive(Default)]
pub struct Scratch {
    whose: u64,
    words: Vec<u32>,
}

/// Wavelengths and the time stay as they are along a whole path; a place, and
/// the way back from it, for all that is asked there; the rest changes each time.
fn pace(i: In) -> u32 {
    match i {
        In::Base | In::Nm(_) | In::Time | In::Asked(_) => 0,
        In::Place(_) | In::Normal(_) | In::Uv(_) | In::Width | In::Kept(_) | In::Out(_) => 1,
        _ => 2,
    }
}

/// Gives every value a place, and frees it once all who read it have.
struct Make {
    steps: Vec<Step<u32>>,
    at: Vec<u32>,
    consts: HashMap<Id, u32>,
    fours: HashMap<[u32; 4], u32>,
    known: HashMap<Id, u32>,
    ones: Vec<u32>,
    quads: Vec<u32>,
    top: u32,
    /** items before each pace, where values that a faster one reads have to stay; and steps */
    starts: Option<[usize; PACES]>,
    begin: [usize; PACES + 1],
    /** for eight places at once, and where it is true which of them are here: all, if `None` */
    eight: bool,
    on: Option<u32>,
}
impl Make {
    /// The steps of a stage; its constants and where they go, behind the
    /// arguments; where its results are; and how often each argument changes.
    fn of(
        f: &Func,
        stage: Stage,
        row: Option<&[u32]>,
        eight: bool,
    ) -> (Make, Vec<u32>, Vec<u32>, Vec<u32>) {
        let paces: Vec<u32> = stage.takes().into_iter().map(pace).collect();
        let Plan { params, ids, consts, body, starts } =
            plan(f, row, &paces, if eight { SHORT_EIGHT } else { SHORT });
        let mut m = Make {
            steps: vec![],
            at: vec![u32::MAX; ids],
            consts: HashMap::new(),
            fours: HashMap::new(),
            known: consts.into_iter().collect(),
            ones: vec![],
            quads: vec![],
            top: params.len().next_multiple_of(4) as u32,
            starts: Some(starts),
            begin: [0; PACES + 1],
            eight,
            on: None,
        };
        m.lay(&params, 0);
        let mut ones = vec![];
        m.learn(&body, &mut ones);
        let mut start = vec![];
        // Fours first, so that single ones may lie among them.
        let mut fours: Vec<[u32; 4]> = m.fours.keys().copied().collect();
        fours.sort_unstable();
        let mut at: HashMap<u32, u32> = HashMap::new();
        for g in fours {
            for (k, v) in g.into_iter().enumerate() {
                at.entry(v).or_insert(m.top + k as u32);
                start.push(v);
            }
            m.fours.insert(g, m.top);
            m.top += 4;
        }
        for i in ones {
            if let Some(&v) = m.known.get(&i) {
                let d = *at.entry(v).or_insert_with(|| {
                    start.push(v);
                    m.top += 1;
                    m.top - 1
                });
                m.consts.insert(i, d);
            }
        }
        m.top = m.top.next_multiple_of(4);
        let mut results = vec![];
        m.part(&body, &mut |_, y| results = y);
        m.begin[PACES] = m.steps.len();
        (m, start, results, paces)
    }
    fn one(&mut self) -> u32 {
        if let Some(i) = self.ones.pop() {
            return i;
        }
        let q = self.four();
        self.ones.extend([q + 3, q + 2, q + 1]);
        q
    }
    fn four(&mut self) -> u32 {
        self.quads.pop().unwrap_or_else(|| {
            self.top += 4;
            self.top - 4
        })
    }
    fn push(&mut self, act: u8, d: u32, from: &[u32]) -> usize {
        let f = |k: usize| from.get(k).copied().unwrap_or(0);
        self.steps.push(Step { act, d, a: f(0), b: f(1), c: f(2), e: f(3) });
        self.steps.len() - 1
    }
    fn jump(&mut self, from: usize, to: usize) {
        (self.steps[from].d, self.steps[from].b) = (to as u32 & 0xFFFF, to as u32 >> 16);
    }
    fn place(&self, i: Id) -> u32 {
        self.consts.get(&i).copied().unwrap_or_else(|| self.at[i as usize])
    }
    /// Where the first of four that lie side by side is.
    fn row(&self, g: &[Id; 4]) -> u32 {
        if g.iter().all(|i| *i == NONE || self.known.contains_key(i)) {
            return self.fours[&self.words(g)];
        }
        let (k, i) = g.iter().enumerate().find(|x| *x.1 != NONE).expect("a lane is read");
        self.at[*i as usize] - k as u32
    }
    /// Four constants; one that nobody reads is like another.
    fn words(&self, g: &[Id; 4]) -> [u32; 4] {
        let any = g.iter().find_map(|i| self.known.get(i)).copied().unwrap_or(0);
        g.map(|i| self.known.get(&i).copied().unwrap_or(any))
    }
    /// All at once, as if every source were read before any target is written.
    fn moves(&mut self, from: &[u32], to: &[u32]) {
        let clash = (0..to.len()).any(|i| from[i + 1..].contains(&to[i]));
        if clash {
            // By way of places that nothing else has.
            let spare = self.top;
            self.top += to.len() as u32;
            let all: Vec<u32> = (spare..self.top).collect();
            self.moves(from, &all);
            return self.moves(&all, to);
        }
        let mut k = 0;
        while k < to.len() {
            let four = k + 4 <= to.len()
                && (1..4)
                    .all(|j| from[k + j] == from[k] + j as u32 && to[k + j] == to[k] + j as u32);
            if from[k] != to[k] || (four && (0..4).any(|j| from[k + j] != to[k + j])) {
                self.push(Act::Copy as u8 + if four { FOUR } else { 0 }, to[k], &[from[k]]);
            }
            k += if four { 4 } else { 1 };
        }
    }
    /// `moves` for the places where `on` is true. What is read is no target.
    fn merge(&mut self, on: u32, from: &[u32], to: &[u32]) {
        let mut k = 0;
        while k < to.len() {
            let four = k + 4 <= to.len()
                && (1..4)
                    .all(|j| from[k + j] == from[k] + j as u32 && to[k + j] == to[k] + j as u32);
            self.push(if four { MERGE_FOUR } else { MERGE }, to[k], &[from[k], on]);
            k += if four { 4 } else { 1 };
        }
    }
    /// A fork for eight places: each way is gone if any place goes it. What it
    /// works out for the others is read by nobody, and nothing it can do is unsound.
    fn both(&mut self, cond: Id, then: &Part, other: &Part, to: &[u32]) {
        let (c, around) = (self.place(cond), self.on);
        let (yes, no) = (self.one(), self.one());
        match around {
            Some(on) => {
                self.push(Act::IAnd as u8, yes, &[c, on]);
                self.push(Act::ILt as u8, no, &[c, on]);
            }
            None => {
                self.push(Act::Copy as u8, yes, &[c]);
                self.push(Act::Not as u8, no, &[c]);
            }
        }
        let skip = self.push(UNLESS, 0, &[yes]);
        self.on = Some(yes);
        self.part(then, &mut |m, y| m.moves(&y, to));
        self.jump(skip, self.steps.len());
        if !other.items.is_empty() || !to.is_empty() {
            let skip = self.push(UNLESS, 0, &[no]);
            self.on = Some(no);
            self.part(other, &mut |m, y| m.merge(no, &y, to));
            self.jump(skip, self.steps.len());
        }
        self.on = around;
        self.ones.extend([yes, no]);
    }
    /// A loop for eight places, until the last has left it. One that has keeps what it left with.
    fn turns(&mut self, body: &Part, to: &[u32]) {
        let (around, live) = (self.on, self.one());
        match around {
            Some(on) => self.push(Act::Copy as u8, live, &[on]),
            None => self.push(Act::IEq as u8, live, &[live, live]),
        };
        let top = self.steps.len();
        self.on = Some(live);
        self.part(body, &mut |m, y| {
            let go = m.one();
            m.push(Act::Copy as u8, go, &[y[0]]);
            let mut y = y[1..].to_vec();
            if y.iter().any(|a| to.contains(a)) {
                let spare: Vec<u32> = (m.top..m.top + y.len() as u32).collect();
                m.top += (y.len() as u32).next_multiple_of(4);
                m.moves(&y, &spare);
                y = spare;
            }
            m.merge(live, &y, to);
            m.push(Act::IAnd as u8, live, &[live, go]);
            let back = m.push(WHEN, 0, &[live]);
            m.jump(back, top);
            m.ones.push(go);
        });
        self.on = around;
        self.ones.push(live);
    }
    fn part(&mut self, p: &Part, end: &mut dyn FnMut(&mut Make, Vec<u32>)) {
        // The last step here that reads each value made here, and who shares a four.
        let mut last: HashMap<Id, usize> = HashMap::new();
        let starts = self.starts.take();
        let faster =
            |a: usize, b: usize| starts.is_some_and(|s| s.iter().any(|&s| a < s && s <= b));
        for (k, item) in p.items.iter().enumerate() {
            writes(item, &mut |i| {
                last.insert(i, k);
            });
            reads(item, &mut |i| {
                if let Some(l) = last.get_mut(&i) {
                    *l = if *l == usize::MAX || faster(*l, k) { usize::MAX } else { k };
                }
            });
        }
        for y in &p.yields {
            if let Some(l) = last.get_mut(y) {
                *l = usize::MAX;
            }
        }
        // What becomes free after each step: rows of places, by how many fours they take; 0 is a single one.
        let mut free: HashMap<usize, Vec<(u32, u32)>> = HashMap::new();
        let mut held: Vec<(u32, u32)> = vec![];
        for (k, item) in p.items.iter().enumerate() {
            if let Some(s) = starts {
                for (s, b) in s.iter().zip(&mut self.begin) {
                    if *s == k {
                        *b = self.steps.len();
                    }
                }
            }
            let until =
                |ids: &[Id]| ids.iter().filter(|i| **i != NONE).map(|i| last[i]).max().unwrap_or(k);
            let mut keep =
                |until: usize, what: (u32, u32), free: &mut HashMap<usize, Vec<(u32, u32)>>| {
                    if until == usize::MAX {
                        held.push(what)
                    } else {
                        free.entry(until).or_default().push(what)
                    }
                };
            match item {
                Item::One { act, from, to } => {
                    let from: Vec<u32> = from.iter().map(|&i| self.place(i)).collect();
                    self.release(free.remove(&k));
                    let d = self.one();
                    self.at[*to as usize] = d;
                    self.push(*act as u8, d, &from);
                    keep(until(&[*to]), (d, 0), &mut free);
                }
                Item::Four { act, from, to } => {
                    let from: Vec<u32> = from.iter().map(|g| self.row(g)).collect();
                    self.release(free.remove(&k));
                    let d = self.four();
                    self.lay(to, d);
                    self.push(*act as u8 + FOUR, d, &from);
                    keep(until(to), (d, 1), &mut free);
                }
                Item::Gather { from, to } => {
                    let any = from.iter().copied().find(|i| *i != NONE).expect("a lane is read");
                    let all = from.map(|i| self.place(if i == NONE { any } else { i }));
                    self.release(free.remove(&k));
                    let d = self.four();
                    self.lay(to, d);
                    self.push(
                        if all.iter().all(|a| *a == all[0]) { SPREAD } else { GATHER },
                        d,
                        &all,
                    );
                    keep(until(to), (d, 1), &mut free);
                }
                Item::If { cond, then, other, out } => {
                    let d = self.many(out.len());
                    let to: Vec<u32> = (0..out.len() as u32).map(|j| d + j).collect();
                    if self.eight {
                        self.both(*cond, then, other, &to);
                    } else {
                        let skip = {
                            let c = self.place(*cond);
                            self.push(UNLESS, 0, &[c])
                        };
                        self.part(then, &mut |m, y| m.moves(&y, &to));
                        let past = (!other.items.is_empty() || !out.is_empty())
                            .then(|| self.push(JUMP, 0, &[]));
                        self.jump(skip, self.steps.len());
                        self.part(other, &mut |m, y| m.moves(&y, &to));
                        if let Some(past) = past {
                            self.jump(past, self.steps.len());
                        }
                    }
                    self.lay(out, d);
                    self.release(free.remove(&k));
                    if !out.is_empty() {
                        keep(until(out), (d, out.len().div_ceil(4) as u32), &mut free);
                    }
                }
                Item::Loop { init, params, body, out } => {
                    let d = self.many(params.len());
                    let to: Vec<u32> = (0..params.len() as u32).map(|j| d + j).collect();
                    let from: Vec<u32> = init.iter().map(|&i| self.place(i)).collect();
                    self.moves(&from, &to);
                    self.lay(params, d);
                    if self.eight {
                        self.turns(body, &to);
                    } else {
                        let top = self.steps.len();
                        self.part(body, &mut |m, y| {
                            // Whether to go again must outlive what it was worked out from.
                            let go = m.one();
                            m.push(Act::Copy as u8, go, &[y[0]]);
                            m.moves(&y[1..], &to);
                            let back = m.push(WHEN, 0, &[go]);
                            m.jump(back, top);
                            m.ones.push(go);
                        });
                    }
                    // What it leaves is what it would have gone on with.
                    self.lay(out, d);
                    self.release(free.remove(&k));
                    if !out.is_empty() {
                        keep(until(out), (d, params.len().div_ceil(4) as u32), &mut free);
                    }
                }
            }
        }
        if let Some(s) = starts {
            for (s, b) in s.iter().zip(&mut self.begin) {
                if *s == p.items.len() {
                    *b = self.steps.len();
                }
            }
        }
        let y = p.yields.iter().map(|&i| self.place(i)).collect();
        end(self, y);
        self.release(Some(held));
        for (_, f) in free {
            self.release(Some(f));
        }
    }
    fn release(&mut self, all: Option<Vec<(u32, u32)>>) {
        for (d, n) in all.into_iter().flatten() {
            if n == 0 {
                self.ones.push(d);
            } else {
                self.quads.extend((0..n).map(|k| d + 4 * k));
            }
        }
    }
    fn lay(&mut self, ids: &[Id], d: u32) {
        for (k, &i) in ids.iter().enumerate().filter(|x| *x.1 != NONE) {
            self.at[i as usize] = d + k as u32;
        }
    }
    /// So many in a row.
    fn many(&mut self, n: usize) -> u32 {
        if (1..=4).contains(&n) {
            self.four()
        } else {
            self.top += n.next_multiple_of(4) as u32;
            self.top - n.next_multiple_of(4) as u32
        }
    }
    /// Constants that are read, one by one and by fours.
    fn learn(&mut self, p: &Part, ones: &mut Vec<Id>) {
        ones.extend(p.yields.iter().filter(|i| self.known.contains_key(i)));
        for item in &p.items {
            match item {
                Item::Four { from, .. } => {
                    for g in from {
                        if g.iter().all(|i| *i == NONE || self.known.contains_key(i)) {
                            self.fours.entry(self.words(g)).or_insert(0);
                        }
                    }
                }
                Item::If { cond, then, other, .. } => {
                    ones.push(*cond);
                    self.learn(then, ones);
                    self.learn(other, ones);
                }
                Item::Loop { init, body, .. } => {
                    ones.extend(init);
                    self.learn(body, ones);
                }
                _ => reads(item, &mut |i| ones.push(i)),
            }
        }
    }
}

impl Runner {
    /// For any row of numbers.
    pub fn new(f: &Func, stage: Stage, turns: u32, far: Option<Far>) -> Runner {
        Runner::of(f, stage, turns, far, None)
    }
    /// For one row, which starts at 0: quicker, as what follows from it is worked out here.
    pub fn of(f: &Func, stage: Stage, turns: u32, far: Option<Far>, row: Option<&[u32]>) -> Runner {
        let (rates, id) = (crate::lower::rates(f), next());
        if far.is_some() {
            return Runner {
                steps: Steps::Short(vec![]),
                consts: vec![],
                params: f.params.len(),
                results: vec![0; f.body.yields.len()],
                far,
                rates,
                turns,
                settled: row.is_some(),
                id,
                paces: vec![],
                begin: [0; PACES + 1],
            };
        }
        let (m, consts, results, paces) = Make::of(f, stage, row, false);
        assert!((m.top as usize) < VAST && m.steps.len() < 1 << 31);
        let steps = if m.top <= 1 << 16 {
            Steps::Short(
                m.steps
                    .iter()
                    .map(|s| {
                        let f = |v: u32| v as u16;
                        Step { act: s.act, d: f(s.d), a: f(s.a), b: f(s.b), c: f(s.c), e: f(s.e) }
                    })
                    .collect(),
            )
        } else {
            Steps::Long(m.steps)
        };
        Runner {
            steps,
            consts,
            params: f.params.len(),
            results,
            far,
            rates,
            turns,
            settled: row.is_some(),
            id,
            paces,
            begin: m.begin,
        }
    }
    /// Whether it runs somewhere else.
    pub fn is_far(&self) -> bool {
        self.far.is_some()
    }
    /// Runs four places there, if it runs somewhere else; else does nothing.
    pub fn run_far(&self, args: &[[u32; 4]], out: &mut [[u32; 4]]) {
        if let Some(far) = &self.far {
            far(args, out);
        }
    }
    /// Steps it has, a measure of size.
    pub fn size(&self) -> usize {
        match &self.steps {
            Steps::Short(s) => s.len(),
            Steps::Long(s) => s.len(),
        }
    }
    /// `scratch` may be reused between runs of any runner, but has to be kept for
    /// one row of numbers. Whether anything had to be done.
    pub fn run(&self, knobs: &[u32], args: &[u32], scratch: &mut Scratch, out: &mut [u32]) -> bool {
        assert_eq!((args.len(), out.len()), (self.params, self.results.len()));
        if self.far.is_some() {
            let (mut a, mut o) = ([[0; 4]; 32], [[0; 4]; 16]);
            for (a, v) in a.iter_mut().zip(args) {
                *a = [*v; 4];
            }
            self.run_far(&a[..args.len()], &mut o[..out.len()]);
            for (o, v) in out.iter_mut().zip(o) {
                *o = v[0];
            }
            return true;
        }
        debug_assert!(!self.settled || args[0] == 0);
        let room = if matches!(self.steps, Steps::Short(_)) { ROOM } else { VAST };
        let words = &mut scratch.words;
        if words.len() < room {
            words.resize(room, 0);
        }
        let mut from = PACES;
        for ((w, &a), &p) in words.iter_mut().zip(args).zip(&self.paces) {
            if *w != a {
                *w = a;
                from = from.min(p as usize);
            }
        }
        if scratch.whose != self.id {
            (scratch.whose, from) = (self.id, 0);
            let at = args.len().next_multiple_of(4);
            words[at..at + self.consts.len()].copy_from_slice(&self.consts);
        }
        let begin = self.begin[from];
        match &self.steps {
            Steps::Short(s) => {
                go::<u16, ROOM>(s, begin, knobs, (&mut words[..ROOM]).try_into().expect("room"))
            }
            Steps::Long(s) => {
                go::<u32, VAST>(s, begin, knobs, (&mut words[..VAST]).try_into().expect("room"))
            }
        }
        for (o, &i) in out.iter_mut().zip(&self.results) {
            *o = words[i as usize];
        }
        from < PACES
    }
}

/// Places worked out side by side.
pub const LANES: usize = 8;
/// One value for each.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(align(32))]
pub struct Row(pub [u32; LANES]);
/// Values for which `Eight` has room: 128 KB, for longer than any stage we have seen.
const ROWS: usize = 1 << 12;
/// A stage for eight places at once, each with the bits that `Runner` gives it.
/// A step costs hardly more than for one, so all cost little.
pub struct Eight {
    steps: Vec<Step<u16>>,
    consts: Vec<u32>,
    results: Vec<u16>,
    pub rates: (u64, u64),
    pub turns: u32,
    /** no other has it */
    pub id: u64,
    paces: Vec<u32>,
    begin: [usize; PACES + 1],
}
#[derive(Default)]
pub struct Desk {
    whose: u64,
    rows: Vec<Row>,
}
impl Eight {
    /// For one row of numbers, which starts at 0. `None` for a stage that needs more room than there is.
    pub fn of(f: &Func, stage: Stage, turns: u32, row: &[u32]) -> Option<Eight> {
        let (m, consts, results, paces) = Make::of(f, stage, Some(row), true);
        // Jumps have no part of their number elsewhere: `b` holds what `d` can't.
        if m.top as usize > ROWS {
            return None;
        }
        let steps = m
            .steps
            .iter()
            .map(|s| {
                let f = |v: u32| v as u16;
                Step { act: s.act, d: f(s.d), a: f(s.a), b: f(s.b), c: f(s.c), e: f(s.e) }
            })
            .collect();
        Some(Eight {
            steps,
            consts,
            results: results.into_iter().map(|r| r as u16).collect(),
            rates: crate::lower::rates(f),
            turns,
            id: next(),
            paces,
            begin: m.begin,
        })
    }
    pub fn size(&self) -> usize {
        self.steps.len()
    }
    /// As `Runner::run`. The first argument is left out: it is 0.
    pub fn run(&self, row: &[u32], args: &[Row], desk: &mut Desk, out: &mut [Row]) -> bool {
        assert_eq!((args.len() + 1, out.len()), (self.paces.len(), self.results.len()));
        let rows = &mut desk.rows;
        if rows.is_empty() {
            rows.resize(ROWS + 3, Row::default());
        }
        let mut from = PACES;
        if desk.whose != self.id {
            (desk.whose, from) = (self.id, 0);
            rows[0] = Row::default();
            for (r, &c) in rows[self.paces.len().next_multiple_of(4)..].iter_mut().zip(&self.consts)
            {
                *r = Row([c; LANES]);
            }
        }
        for ((r, a), &p) in rows[1..].iter_mut().zip(args).zip(&self.paces[1..]) {
            if r != a {
                *r = *a;
                from = from.min(p as usize);
            }
        }
        go_eight(&self.steps, self.begin[from], row, (&mut rows[..]).try_into().expect("room"));
        for (o, &i) in out.iter_mut().zip(&self.results) {
            *o = rows[i as usize];
        }
        from < PACES
    }
}
fn next() -> u64 {
    static MADE: AtomicU64 = AtomicU64::new(1);
    MADE.fetch_add(1, Ordering::Relaxed)
}

trait Place: Copy {
    fn at(self) -> usize;
}
impl Place for u16 {
    #[inline(always)]
    fn at(self) -> usize {
        self as usize
    }
}
impl Place for u32 {
    #[inline(always)]
    fn at(self) -> usize {
        self as usize
    }
}
#[inline(always)]
fn four<const N: usize>(r: &[u32; N], a: usize) -> [u32; 4] {
    [r[a], r[a + 1], r[a + 2], r[a + 3]]
}

/// The loop over steps: what each `Act` does, said once and done for one value
/// or for four.
macro_rules! engine {
    ($knobs:ident; $($act:ident($($x:ident),+) $does:expr;)*) => {
        #[allow(non_snake_case)]
        mod of { $(pub mod $act { pub const ONE: u8 = crate::plan::Act::$act as u8; pub const FOUR: u8 = ONE + super::super::FOUR; })* }
        fn go<I: Place, const N: usize>(steps: &[Step<I>], begin: usize, $knobs: &[u32], r: &mut [u32; N]) {
            let mut at = begin;
            while let Some(s) = steps.get(at) {
                at += 1;
                match s.act {
                    $(of::$act::ONE => { $(let $x = r[s.$x.at()];)+ r[s.d.at()] = $does; }
                    of::$act::FOUR => {
                        $(let $x = four(r, s.$x.at());)+
                        let mut v = [0; 4];
                        for k in 0..4 { $(let $x = $x[k];)+ v[k] = $does; }
                        let d = s.d.at();
                        (r[d], r[d + 1], r[d + 2], r[d + 3]) = (v[0], v[1], v[2], v[3]);
                    })*
                    SPREAD => { let (v, d) = (r[s.a.at()], s.d.at()); (r[d], r[d + 1], r[d + 2], r[d + 3]) = (v, v, v, v); }
                    GATHER => { let (v, d) = ([r[s.a.at()], r[s.b.at()], r[s.c.at()], r[s.e.at()]], s.d.at()); (r[d], r[d + 1], r[d + 2], r[d + 3]) = (v[0], v[1], v[2], v[3]); }
                    JUMP => at = s.d.at() | s.b.at() << 16,
                    UNLESS => if r[s.a.at()] == 0 { at = s.d.at() | s.b.at() << 16; },
                    WHEN => if r[s.a.at()] != 0 { at = s.d.at() | s.b.at() << 16; },
                    _ => unreachable!("no such step"),
                }
            }
        }
        /// The same for eight places. Numbers of values are below `ROWS`, so
        /// cutting them there changes none, and no access needs a check.
        fn go_eight(steps: &[Step<u16>], begin: usize, $knobs: &[u32], r: &mut [Row; ROWS + 3]) {
            let mut at = begin;
            let cut = |v: u16| v as usize & (ROWS - 1);
            while let Some(s) = steps.get(at) {
                at += 1;
                let far = || s.d as usize | (s.b as usize) << 16;
                match s.act {
                    $(of::$act::ONE => {
                        $(let $x = r[cut(s.$x)];)+
                        let mut v = Row::default();
                        for k in 0..LANES { $(let $x = $x.0[k];)+ v.0[k] = $does; }
                        r[cut(s.d)] = v;
                    }
                    of::$act::FOUR => {
                        $(let $x = side(r, cut(s.$x));)+
                        let mut v = [Row::default(); 4];
                        for j in 0..4 { for k in 0..LANES { $(let $x = $x[j].0[k];)+ v[j].0[k] = $does; } }
                        let d = cut(s.d);
                        (r[d], r[d + 1], r[d + 2], r[d + 3]) = (v[0], v[1], v[2], v[3]);
                    })*
                    SPREAD => { let (v, d) = (r[cut(s.a)], cut(s.d)); (r[d], r[d + 1], r[d + 2], r[d + 3]) = (v, v, v, v); }
                    GATHER => { let (v, d) = ([r[cut(s.a)], r[cut(s.b)], r[cut(s.c)], r[cut(s.e)]], cut(s.d)); (r[d], r[d + 1], r[d + 2], r[d + 3]) = (v[0], v[1], v[2], v[3]); }
                    MERGE | MERGE_FOUR => {
                        let (on, a, d) = (r[cut(s.b)], cut(s.a), cut(s.d));
                        for j in 0..if s.act == MERGE { 1 } else { 4 } { let v = r[a + j]; for k in 0..LANES { r[d + j].0[k] = pick(on.0[k] != 0, v.0[k], r[d + j].0[k]); } }
                    }
                    JUMP => at = far(),
                    UNLESS => if r[cut(s.a)] == Row::default() { at = far(); },
                    WHEN => if r[cut(s.a)] != Row::default() { at = far(); },
                    _ => unreachable!("no such step"),
                }
            }
        }
    };
}
#[inline(always)]
fn side(r: &[Row; ROWS + 3], a: usize) -> [Row; 4] {
    [r[a], r[a + 1], r[a + 2], r[a + 3]]
}
#[inline(always)]
fn f(v: u32) -> f32 {
    f32::from_bits(v)
}
#[inline(always)]
fn pick(c: bool, a: u32, b: u32) -> u32 {
    let m = (c as u32).wrapping_neg();
    (a & m) | (b & !m)
}
/// As `floor`, which is a call where the processor may be an old one. The way
/// round is for those alone: rustc 1.97 gets four of it wrong with AVX-512.
#[inline(always)]
fn floor(x: f32) -> u32 {
    if cfg!(not(target_arch = "x86_64")) || cfg!(target_feature = "sse4.1") {
        return x.floor().to_bits();
    }
    let whole = x as i32 as f32;
    let down = whole - ((whole > x) as u32 as f32);
    let small = x.abs() < 8_388_608.0;
    // Zero keeps its sign, and what is large, endless or no number stays.
    pick(small, down.to_bits() & 0x7FFF_FFFF | x.to_bits() & 0x8000_0000, x.to_bits())
}
/// Numbers of a row; asked for beyond its end only by lanes that nobody reads.
#[inline(always)]
fn load(knobs: &[u32], i: u32) -> u32 {
    knobs.get(i as usize).copied().unwrap_or(0)
}

engine! { knobs;
    Copy(a) a; Neg(a) a ^ 0x8000_0000; Abs(a) a & 0x7FFF_FFFF; Sqrt(a) f(a).sqrt().to_bits(); Floor(a) floor(f(a));
    Not(a) a ^ 1; Flip(a) !a; CountOnes(a) a.count_ones(); LeadingZeros(a) a.leading_zeros(); ReverseBits(a) a.reverse_bits();
    ToF32(a) (a as f32).to_bits(); ToU32(a) f(a) as u32;
    Add(a, b) (f(a) + f(b)).to_bits(); Sub(a, b) (f(a) - f(b)).to_bits(); Mul(a, b) (f(a) * f(b)).to_bits(); Div(a, b) (f(a) / f(b)).to_bits();
    IAdd(a, b) a.wrapping_add(b); ISub(a, b) a.wrapping_sub(b); IMul(a, b) a.wrapping_mul(b); IMulHigh(a, b) ((a as u64 * b as u64) >> 32) as u32;
    // Lowered code never divides by zero nor shifts by more than 31.
    IDiv(a, b) a.checked_div(b).unwrap_or(0); IRem(a, b) a.checked_rem(b).unwrap_or(0); Shl(a, b) a.wrapping_shl(b); Shr(a, b) a.wrapping_shr(b);
    IAnd(a, b) a & b; IOr(a, b) a | b; IXor(a, b) a ^ b;
    Lt(a, b) (f(a) < f(b)) as u32; Le(a, b) (f(a) <= f(b)) as u32; Eq(a, b) (f(a) == f(b)) as u32; ILt(a, b) (a < b) as u32; ILe(a, b) (a <= b) as u32; IEq(a, b) (a == b) as u32;
    Select(a, b, c) pick(a != 0, b, c); Load(a) load(knobs, a);
    MulAdd(a, b, c) (f(a) * f(b) + f(c)).to_bits(); MulSub(a, b, c) (f(a) * f(b) - f(c)).to_bits(); SubMul(a, b, c) (f(c) - f(a) * f(b)).to_bits();
    Mul3(a, b, c) (f(a) * f(b) * f(c)).to_bits(); AddMul(a, b, c) ((f(a) + f(b)) * f(c)).to_bits(); Add3(a, b, c) (f(a) + f(b) + f(c)).to_bits();
    IMulAdd(a, b, c) a.wrapping_mul(b).wrapping_add(c); IAdd3(a, b, c) a.wrapping_add(b).wrapping_add(c); MulMul(a, b, c, e) (f(a) * f(b) + f(c) * f(e)).to_bits();
    LoadAt(a, b) load(knobs, a.wrapping_add(b));
    Look(a, b, c) { let i = a.wrapping_add(b); let (x, y) = (f(load(knobs, i)), f(load(knobs, i.wrapping_add(1)))); (x + f(c) * (y - x)).to_bits() };
    Lerp(a, b, c) (f(a) + f(c) * (f(b) - f(a))).to_bits(); Diff(a, b, c) ((f(a) - f(b)) * f(c)).to_bits();
    Max(a, b) pick(f(a) < f(b), b, a); Min(a, b) pick(f(a) < f(b), a, b); IMin(a, b) a.min(b);
    Within(a, b, c, e) pick((f(b) <= f(a)) & (f(a) <= f(c)), a, e); PickLt(a, b, c, e) pick(f(a) < f(b), c, e);
}

/// Whether a function's results hold truth values, for callers that care.
pub fn kinds(f: &Func) -> Vec<Ty> {
    f.body.yields.iter().map(|&y| f.types[y as usize]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Whatever vectors a step for four is made of, it does what the one for one does.
    #[test]
    fn four_at_once_are_four_ones() {
        let odd = [
            0u32,
            1,
            2,
            31,
            0x8000_0000,
            0x7F80_0000,
            0xFF80_0000,
            0x7FC0_0000,
            0x3F80_0000,
            0xBF80_0000,
            0x3F00_0000,
            0xBF00_0000,
            0x4B00_0000,
            0x4AFF_FFFF,
            0xCB00_0001,
            0x4F00_0000,
            0x4F80_0000,
            0xCF00_0000,
            0x0000_0001 << 23,
            u32::MAX,
            0x4120_0000,
            0xC11C_0000,
        ];
        let mut seed = 7u64;
        let mut draw = || {
            seed = (seed ^ seed >> 30)
                .wrapping_mul(0xBF58_476D_1CE4_E5B9)
                .wrapping_add(0x9E37_79B9_7F4A_7C15);
            let v = (seed >> 32) as u32;
            match v >> 29 {
                0..=2 => odd[v as usize % odd.len()],
                3 | 4 => (((v & 0xFFFF) as f32 - 32768.0) * 0.01).to_bits(),
                5 => v & 63,
                _ => (seed >> 7) as u32,
            }
        };
        let knobs: Vec<u32> = (0..64).map(|_| draw()).collect();
        let mut words = Box::new([0u32; ROOM]);
        for act in 0..=Act::PickLt as u8 {
            for _ in 0..2000 {
                for w in &mut words[..16] {
                    *w = draw();
                }
                let one =
                    |k: u16| Step::<u16> { act, d: 32 + k, a: k, b: 4 + k, c: 8 + k, e: 12 + k };
                go(
                    &[
                        one(0),
                        one(1),
                        one(2),
                        one(3),
                        Step { act: act + FOUR, d: 36, a: 0, b: 4, c: 8, e: 12 },
                    ],
                    0,
                    &knobs,
                    &mut words,
                );
                let (a, b): (Vec<u32>, Vec<u32>) = (words[32..36].to_vec(), words[36..40].to_vec());
                let nan = |v: &u32| f32::from_bits(*v).is_nan();
                assert!(
                    a.iter().zip(&b).all(|(a, b)| a == b || nan(a) && nan(b)),
                    "act {act}: {:x?} gives {b:x?}, not {a:x?}",
                    &words[..16]
                );
            }
        }
    }
}
