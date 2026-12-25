//! Readies a stage for `run`, which works through it step by step: every step
//! costs a few nanoseconds whatever it does, so here they are made few. What a
//! material's own numbers settle is worked out once, steps that often follow
//! each other become one, and work that is the same for four values, most of all
//! for four wavelengths, is done for the four at a time. Not a bit of any
//! result changes: every sum is still rounded where the kernel language says.

use crate::weave::{Scope, Weave};
use kernel::ir::{Bin, Block, Func, Id, Op, Stmt, Un};
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap};

/// What a step does with up to four values. `run` has the definitions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum Act {
    Copy,
    Neg,
    Abs,
    Sqrt,
    Floor,
    Not,
    Flip,
    CountOnes,
    LeadingZeros,
    ReverseBits,
    ToF32,
    ToU32,
    Add,
    Sub,
    Mul,
    Div,
    IAdd,
    ISub,
    IMul,
    IMulHigh,
    IDiv,
    IRem,
    IAnd,
    IOr,
    IXor,
    Shl,
    Shr,
    Lt,
    Le,
    Eq,
    ILt,
    ILe,
    IEq,
    Select,
    Load,
    /// Several of the above in one. Their first two values commute, but for the last nine.
    MulAdd,
    MulSub,
    SubMul,
    Mul3,
    AddMul,
    Add3,
    IMulAdd,
    IAdd3,
    MulMul,
    /// `load`, some way on; and between two that follow each other, by a share.
    LoadAt,
    Look,
    Lerp,
    Diff,
    Max,
    Min,
    IMin,
    Within,
    PickLt,
}
impl Act {
    fn un(o: Un) -> Act {
        match o {
            Un::Neg => Act::Neg,
            Un::Abs => Act::Abs,
            Un::Sqrt => Act::Sqrt,
            Un::Floor => Act::Floor,
            Un::Not => Act::Not,
            Un::Flip => Act::Flip,
            Un::CountOnes => Act::CountOnes,
            Un::LeadingZeros => Act::LeadingZeros,
            Un::ReverseBits => Act::ReverseBits,
            Un::ToF32 => Act::ToF32,
            Un::ToU32 => Act::ToU32,
            Un::AsF32 | Un::AsU32 => Act::Copy,
        }
    }
    fn bin(o: Bin) -> Act {
        match o {
            Bin::Add => Act::Add,
            Bin::Sub => Act::Sub,
            Bin::Mul => Act::Mul,
            Bin::Div => Act::Div,
            Bin::IAdd => Act::IAdd,
            Bin::ISub => Act::ISub,
            Bin::IMul => Act::IMul,
            Bin::IMulHigh => Act::IMulHigh,
            Bin::IDiv => Act::IDiv,
            Bin::IRem => Act::IRem,
            Bin::IAnd | Bin::And => Act::IAnd,
            Bin::IOr | Bin::Or => Act::IOr,
            Bin::IXor => Act::IXor,
            Bin::Shl => Act::Shl,
            Bin::Shr => Act::Shr,
            Bin::Lt => Act::Lt,
            Bin::Le => Act::Le,
            Bin::Eq => Act::Eq,
            Bin::ILt => Act::ILt,
            Bin::ILe => Act::ILe,
            Bin::IEq => Act::IEq,
        }
    }
    fn commutes(self) -> bool {
        use Act::*;
        matches!(
            self,
            Add | Mul
                | IAdd
                | IMul
                | IMulHigh
                | IAnd
                | IOr
                | IXor
                | Eq
                | IEq
                | MulAdd
                | MulSub
                | SubMul
                | Mul3
                | AddMul
                | Add3
                | IMulAdd
                | IAdd3
                | MulMul
        )
    }
}

/// No value: a lane that nobody reads.
pub const NONE: Id = Id::MAX;
/// One step, for one value or for four side by side. Sources of a wide one are
/// four values each that lie side by side as well.
#[derive(Clone, Debug)]
pub enum Item {
    One {
        act: Act,
        from: Vec<Id>,
        to: Id,
    },
    Four {
        act: Act,
        from: Vec<[Id; 4]>,
        to: [Id; 4],
    },
    /// Brings four together.
    Gather {
        from: [Id; 4],
        to: [Id; 4],
    },
    If {
        cond: Id,
        then: Part,
        other: Part,
        out: Vec<Id>,
    },
    Loop {
        init: Vec<Id>,
        params: Vec<Id>,
        body: Part,
        out: Vec<Id>,
    },
}
#[derive(Clone, Debug, Default)]
pub struct Part {
    pub items: Vec<Item>,
    pub yields: Vec<Id>,
}
pub struct Plan {
    pub params: Vec<Id>,
    pub ids: usize,
    pub consts: BTreeMap<Id, u32>,
    pub body: Part,
    /** items before each: what needs arguments of its pace or slower ones only */
    pub starts: [usize; PACES],
}
/// How often arguments change, from those that stay the same for a whole path
/// to those that are new each time.
pub const PACES: usize = 3;

/// Both ways of a fork are gone through where they are no longer than this
/// together: for one place, and for eight, which seldom all go the same way.
pub const SHORT: usize = 6;
pub const SHORT_EIGHT: usize = 40;

/// `row` is what the stage will always run with, where that is known; then its
/// numbers start at 0. `paces` says how often each argument changes.
pub fn plan(f: &Func, row: Option<&[u32]>, paces: &[u32], short: usize) -> Plan {
    let mut s = Settle { w: Weave::default(), to: vec![NONE; f.types.len()], row, f, short };
    s.w.open();
    let params: Vec<Id> = f
        .params
        .iter()
        .map(|&p| {
            let i = s.w.fresh(f.types[p as usize]);
            s.to[p as usize] = i;
            i
        })
        .collect();
    if row.is_some() {
        let zero = s.w.u(0);
        s.to[f.params[0] as usize] = zero;
    }
    let yields = s.block(&f.body);
    let body = Block { stmts: s.w.close().stmts, yields };
    let mut j = Join::new(body.clone(), s.w);
    let body = j.block(body);
    let mut p = Pack {
        ids: j.uses.len() as Id,
        consts: j.consts,
        runs: HashMap::new(),
        budget: 0,
        brought: vec![],
        pace: params.iter().copied().zip(paces.iter().copied()).collect(),
        starts: [0; PACES],
    };
    p.run(&params);
    let body = p.block(body, true);
    Plan { params, ids: p.ids as usize, consts: p.consts, body, starts: p.starts }
}

/// Writes a stage again with all that is known about its numbers.
struct Settle<'a> {
    w: Weave,
    to: Vec<Id>,
    row: Option<&'a [u32]>,
    f: &'a Func,
    short: usize,
}
impl Settle<'_> {
    fn new_of(&mut self, old: &[Id]) -> Vec<Id> {
        old.iter()
            .map(|&o| {
                let i = self.w.fresh(self.f.types[o as usize]);
                self.to[o as usize] = i;
                i
            })
            .collect()
    }
    fn at(&self, i: Id) -> Id {
        self.to[i as usize]
    }
    fn scope(&mut self, b: &Block) -> (Scope, Vec<Id>) {
        self.w.open();
        let y = self.block(b);
        (self.w.close(), y)
    }
    fn block(&mut self, b: &Block) -> Vec<Id> {
        for s in &b.stmts {
            match s {
                Stmt::Let(i, op) => {
                    let known = match *op {
                        Op::Load(_, a) => self
                            .w
                            .known(self.at(a))
                            .and_then(|a| self.row?.get(a as usize).copied()),
                        _ => None,
                    };
                    self.to[*i as usize] = match known {
                        Some(v) => self.w.u(v),
                        None => {
                            let to = &self.to;
                            let op = op.map(|a| to[a as usize]);
                            self.w.emit(op)
                        }
                    };
                }
                Stmt::If { cond, then, other, out } => {
                    let c = self.at(*cond);
                    if let Some(v) = self.w.known(c) {
                        let y = self.block(if v != 0 { then } else { other });
                        for (&o, y) in out.iter().zip(y) {
                            self.to[o as usize] = y;
                        }
                        continue;
                    }
                    let ((a, x), (b, y)) = (self.scope(then), self.scope(other));
                    // Every operation is sound on any bits, on its path or off it.
                    let plain = |s: &Scope| s.stmts.iter().all(|s| matches!(s, Stmt::Let(..)));
                    let long = |s: &Scope| {
                        s.stmts.iter().filter(|s| !matches!(s, Stmt::Let(_, Op::Const(..)))).count()
                    };
                    if plain(&a) && plain(&b) && long(&a) + long(&b) <= self.short {
                        self.w.splice(a);
                        self.w.splice(b);
                        for ((&o, x), y) in out.iter().zip(x).zip(y) {
                            self.to[o as usize] = self.w.select(c, x, y);
                        }
                    } else {
                        let out = self.new_of(out);
                        self.w.push(Stmt::If {
                            cond: c,
                            then: Block { stmts: a.stmts, yields: x },
                            other: Block { stmts: b.stmts, yields: y },
                            out,
                        });
                    }
                }
                Stmt::Loop { init, params, body, out } => {
                    let init = init.iter().map(|&i| self.at(i)).collect();
                    let params = self.new_of(params);
                    let (body, yields) = self.scope(body);
                    let out = self.new_of(out);
                    self.w.push(Stmt::Loop {
                        init,
                        params,
                        body: Block { stmts: body.stmts, yields },
                        out,
                    });
                }
                _ => unreachable!("shaders have nothing else"),
            }
        }
        b.yields.iter().map(|&y| self.at(y)).collect()
    }
}

/// Makes one step of several, and drops what nobody reads.
struct Join {
    consts: BTreeMap<Id, u32>,
    known: HashMap<u32, Id>,
    uses: Vec<u32>,
    made: Vec<Option<(Act, Vec<Id>)>>,
    /** the block each value is made in */
    home: Vec<u32>,
    homes: u32,
}
impl Join {
    fn new(body: Block, w: Weave) -> Join {
        let n = w.types.len();
        let mut j = Join {
            consts: BTreeMap::new(),
            known: HashMap::new(),
            uses: vec![0; n],
            made: vec![None; n],
            home: vec![0; n],
            homes: 0,
        };
        let mut same: Vec<Id> = (0..n as Id).collect();
        j.learn(&body, &mut same);
        j.count(&body, &same);
        j
    }
    fn learn(&mut self, b: &Block, same: &mut Vec<Id>) {
        self.homes += 1;
        let home = self.homes;
        for s in &b.stmts {
            match s {
                Stmt::Let(i, Op::Const(_, v)) => {
                    self.consts.insert(*i, *v);
                    self.known.entry(*v).or_insert(*i);
                }
                // One word is as good as another here.
                Stmt::Let(i, Op::Un(Un::AsF32 | Un::AsU32, a)) => {
                    same[*i as usize] = same[*a as usize]
                }
                Stmt::Let(i, op) => {
                    let act = match *op {
                        Op::Un(o, _) => Act::un(o),
                        Op::Bin(o, ..) => Act::bin(o),
                        Op::Select(..) => Act::Select,
                        Op::Load(..) => Act::Load,
                        _ => unreachable!("shaders have neither"),
                    };
                    self.made[*i as usize] =
                        Some((act, op.args().map(|a| same[a as usize]).collect()));
                    self.home[*i as usize] = home;
                }
                Stmt::If { then, other, .. } => {
                    self.learn(then, same);
                    self.learn(other, same);
                }
                Stmt::Loop { body, .. } => self.learn(body, same),
                _ => unreachable!("shaders have nothing else"),
            }
        }
    }
    /// Backwards, so that all who read a value are known before it is reached.
    fn count(&mut self, b: &Block, same: &[Id]) {
        for &y in &b.yields {
            self.uses[same[y as usize] as usize] += 1;
        }
        for s in b.stmts.iter().rev() {
            match s {
                Stmt::Let(i, _) => {
                    if self.uses[*i as usize] > 0 {
                        if let Some((_, from)) = &self.made[*i as usize] {
                            for &a in from {
                                self.uses[a as usize] += 1;
                            }
                        }
                    }
                }
                Stmt::If { cond, then, other, .. } => {
                    self.count(other, same);
                    self.count(then, same);
                    self.uses[same[*cond as usize] as usize] += 1;
                }
                Stmt::Loop { init, body, .. } => {
                    self.count(body, same);
                    for &i in init {
                        self.uses[same[i as usize] as usize] += 1;
                    }
                }
                _ => {}
            }
        }
        // Looked up again by `block`.
        for s in &b.stmts {
            if let Stmt::Let(i, Op::Un(Un::AsF32 | Un::AsU32, _)) = s {
                self.made[*i as usize] = Some((Act::Copy, vec![same[*i as usize]]));
            }
        }
    }
    fn same(&self, i: Id) -> Id {
        match &self.made[i as usize] {
            Some((Act::Copy, a)) => a[0],
            _ => i,
        }
    }
    fn constant(&mut self, v: u32) -> Id {
        if let Some(&i) = self.known.get(&v) {
            return i;
        }
        let i = self.uses.len() as Id;
        self.uses.push(0);
        self.made.push(None);
        self.home.push(0);
        self.consts.insert(i, v);
        self.known.insert(v, i);
        i
    }
    fn forget(&mut self, i: Id) {
        let mut all = vec![i];
        while let Some(i) = all.pop() {
            let n = &mut self.uses[i as usize];
            *n -= 1;
            if *n == 0 {
                if let Some((_, from)) = &self.made[i as usize] {
                    all.extend(from);
                }
            }
        }
    }
    /// How `i` was made, if it is `act`, in block `home`, and read `times` times.
    fn inner(&self, i: Id, act: Act, home: u32, times: u32) -> Option<&[Id]> {
        match &self.made[i as usize] {
            Some((a, from))
                if *a == act && self.home[i as usize] == home && self.uses[i as usize] == times =>
            {
                Some(from)
            }
            _ => None,
        }
    }
    /// A whole number as another one and a constant.
    fn offset(&self, i: Id) -> (Option<Id>, u32) {
        let (mut at, mut by) = (i, 0u32);
        loop {
            if let Some(&v) = self.consts.get(&at) {
                return (None, by.wrapping_add(v));
            }
            match &self.made[at as usize] {
                Some((Act::IAdd, f)) => match (self.consts.get(&f[0]), self.consts.get(&f[1])) {
                    (Some(&v), _) => {
                        by = by.wrapping_add(v);
                        at = f[1];
                    }
                    (_, Some(&v)) => {
                        by = by.wrapping_add(v);
                        at = f[0];
                    }
                    _ => return (Some(at), by),
                },
                _ => return (Some(at), by),
            }
        }
    }
    fn better(&mut self, act: Act, f: &[Id], h: u32) -> Option<(Act, Vec<Id>)> {
        let one = |i: Id, a: Act| self.inner(i, a, h, 1).map(|f| [f[0], f[1]]);
        Some(match act {
            Act::Select => {
                let (c, x, y) = (f[0], f[1], f[2]);
                if let Some([p, q]) = one(c, Act::IAnd) {
                    if let (Some([lo, v]), Some([w, hi])) = (one(p, Act::Le), one(q, Act::Le)) {
                        if v == w && v == x {
                            return Some((Act::Within, vec![v, lo, hi, y]));
                        }
                    }
                }
                if let Some([p, q]) = one(c, Act::Lt) {
                    return Some(if (x, y) == (q, p) {
                        (Act::Max, vec![p, q])
                    } else if (x, y) == (p, q) {
                        (Act::Min, vec![p, q])
                    } else {
                        (Act::PickLt, vec![p, q, x, y])
                    });
                }
                match one(c, Act::ILt) {
                    Some([p, q]) if (x, y) == (p, q) => (Act::IMin, vec![p, q]),
                    _ => return None,
                }
            }
            Act::Add => {
                for (x, m) in [(f[0], f[1]), (f[1], f[0])] {
                    let Some([p, q]) = one(m, Act::Mul) else { continue };
                    for (t, d) in [(p, q), (q, p)] {
                        let Some([y, w]) = one(d, Act::Sub) else { continue };
                        if w != x {
                            continue;
                        }
                        if let (Some(a), Some(b)) = (
                            self.inner(x, Act::Load, h, 2).map(|f| f[0]),
                            self.inner(y, Act::Load, h, 1).map(|f| f[0]),
                        ) {
                            if let ((Some(i), v), (Some(j), w)) = (self.offset(a), self.offset(b)) {
                                if i == j && w == v.wrapping_add(1) {
                                    let v = self.constant(v);
                                    return Some((Act::Look, vec![i, v, t]));
                                }
                            }
                        }
                        return Some((Act::Lerp, vec![x, y, t]));
                    }
                }
                let (p, q) = (one(f[0], Act::Mul), one(f[1], Act::Mul));
                match (p, q) {
                    (Some([a, b]), Some([c, d])) => (Act::MulMul, vec![a, b, c, d]),
                    (Some([a, b]), None) => (Act::MulAdd, vec![a, b, f[1]]),
                    (None, Some([a, b])) => (Act::MulAdd, vec![a, b, f[0]]),
                    _ => match (one(f[0], Act::Add), one(f[1], Act::Add)) {
                        (Some([a, b]), _) => (Act::Add3, vec![a, b, f[1]]),
                        (_, Some([a, b])) => (Act::Add3, vec![a, b, f[0]]),
                        _ => return None,
                    },
                }
            }
            Act::Sub => match (one(f[0], Act::Mul), one(f[1], Act::Mul)) {
                (Some([a, b]), _) => (Act::MulSub, vec![a, b, f[1]]),
                (_, Some([a, b])) => (Act::SubMul, vec![a, b, f[0]]),
                _ => return None,
            },
            Act::Mul => {
                for (m, x) in [(f[0], f[1]), (f[1], f[0])] {
                    for (inner, made) in
                        [(Act::Mul, Act::Mul3), (Act::Add, Act::AddMul), (Act::Sub, Act::Diff)]
                    {
                        if let Some([a, b]) = one(m, inner) {
                            return Some((made, vec![a, b, x]));
                        }
                    }
                }
                return None;
            }
            Act::IAdd => {
                for (m, x) in [(f[0], f[1]), (f[1], f[0])] {
                    for (inner, made) in [(Act::IMul, Act::IMulAdd), (Act::IAdd, Act::IAdd3)] {
                        if let Some([a, b]) = one(m, inner) {
                            return Some((made, vec![a, b, x]));
                        }
                    }
                }
                return None;
            }
            Act::Load => match self.offset(f[0]) {
                (Some(i), by) if by != 0 => {
                    let by = self.constant(by);
                    (Act::LoadAt, vec![i, by])
                }
                _ => return None,
            },
            _ => return None,
        })
    }
    fn block(&mut self, b: Block) -> Part {
        let yields = b.yields.iter().map(|&y| self.same(y)).collect();
        let mut items = vec![];
        for s in b.stmts.into_iter().rev() {
            match s {
                Stmt::Let(i, _) => {
                    if self.uses[i as usize] == 0 {
                        continue;
                    }
                    let Some((act, from)) = self.made[i as usize].clone() else { continue };
                    if act == Act::Copy {
                        continue;
                    }
                    let (act, from) = match self.better(act, &from, self.home[i as usize]) {
                        Some((act, new)) => {
                            for &a in &new {
                                self.uses[a as usize] += 1;
                            }
                            for a in from {
                                self.forget(a);
                            }
                            (act, new)
                        }
                        None => (act, from),
                    };
                    items.push(Item::One { act, from, to: i });
                }
                Stmt::If { cond, then, other, out } => {
                    let keep: Vec<bool> = out.iter().map(|&o| self.uses[o as usize] > 0).collect();
                    let cut = |v: Vec<Id>| -> Vec<Id> {
                        v.into_iter().zip(&keep).filter(|x| *x.1).map(|x| x.0).collect()
                    };
                    let part = |j: &mut Join, b: Block| {
                        let mut p = j.block(b);
                        p.yields = cut(p.yields);
                        p
                    };
                    let (other, then) = (part(self, other), part(self, then));
                    items.push(Item::If { cond: self.same(cond), then, other, out: cut(out) });
                }
                Stmt::Loop { init, params, body, out } => {
                    let body = self.block(body);
                    items.push(Item::Loop {
                        init: init.iter().map(|&i| self.same(i)).collect(),
                        params,
                        body,
                        out,
                    });
                }
                _ => unreachable!("shaders have nothing else"),
            }
        }
        items.reverse();
        Part { items, yields }
    }
}

/// Finds work that is the same for several values, and does it side by side.
struct Pack {
    ids: Id,
    consts: BTreeMap<Id, u32>,
    /** values that lie in a row: which row, and where in it */
    runs: HashMap<Id, (Id, u32)>,
    budget: usize,
    /** fours that were brought together, in each block around */
    brought: Vec<HashMap<[Id; 4], [Id; 4]>>,
    /** of values that are no part of a loop or a fork */
    pace: HashMap<Id, u32>,
    starts: [usize; PACES],
}

/// What `Pack` knows of the values of one block.
struct Local {
    /** item, by value */
    at: HashMap<Id, usize>,
    /** longest way from the block's start, more by `PACE` for each pace: two as deep never need each other */
    deep: Vec<u32>,
    kind: Vec<u64>,
    /** steps behind it, those shared counted again */
    size: Vec<u32>,
}
const PACE: u32 = 1 << 24;
const LEAF: u64 = 0x9E37_79B9;
fn mix(h: u64, v: u64) -> u64 {
    let h = (h ^ v).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    h ^ (h >> 29)
}

impl Pack {
    fn run(&mut self, all: &[Id]) {
        for (k, &i) in all.iter().enumerate().filter(|x| *x.1 != NONE) {
            self.runs.insert(i, (all[0], k as u32));
        }
    }
    /// Whether four lie side by side; lanes that nobody reads always do.
    fn aligned(&self, g: &[Id; 4]) -> bool {
        if g.iter().all(|i| *i == NONE || self.consts.contains_key(i)) {
            return true;
        }
        let mut start = None;
        g.iter().enumerate().filter(|x| *x.1 != NONE).all(|(k, i)| match self.runs.get(i) {
            Some(&(run, at)) if at >= k as u32 => {
                let s = (run, at - k as u32);
                *start.get_or_insert(s) == s
            }
            _ => false,
        })
    }
    fn look(&mut self, items: &mut [Item], outer: bool) -> Local {
        let mut l = Local { at: HashMap::new(), deep: vec![], kind: vec![], size: vec![] };
        for (k, item) in items.iter_mut().enumerate() {
            let kind = |l: &Local, i: Id| {
                if self.consts.contains_key(&i) {
                    1
                } else {
                    l.at.get(&i).map_or(LEAF, |&k| l.kind[k])
                }
            };
            if let Item::One { act, from, .. } = item {
                if act.commutes() && kind(&l, from[0]) > kind(&l, from[1]) {
                    from.swap(0, 1);
                }
                if *act == Act::MulMul {
                    if kind(&l, from[2]) > kind(&l, from[3]) {
                        from.swap(2, 3);
                    }
                    if (kind(&l, from[0]), kind(&l, from[1]))
                        > (kind(&l, from[2]), kind(&l, from[3]))
                    {
                        from.swap(0, 2);
                        from.swap(1, 3);
                    }
                }
            }
            let (mut deep, mut size, mut pace) = (0, 1u32, 0);
            reads(item, &mut |i| {
                if let Some(&k) = l.at.get(&i) {
                    deep = deep.max(l.deep[k] % PACE + 1);
                    size = size.saturating_add(l.size[k]);
                }
                if outer {
                    pace = pace.max(self.pace.get(&i).copied().unwrap_or(0));
                }
            });
            let kind = match item {
                Item::One { act, from, .. } => {
                    from.iter().fold(mix(7, *act as u64), |h, &i| mix(h, kind(&l, i)))
                }
                _ => mix(LEAF, k as u64),
            };
            writes(item, &mut |i| {
                l.at.insert(i, k);
                if outer {
                    self.pace.insert(i, pace);
                }
            });
            l.deep.push(pace * PACE + deep);
            l.size.push(size);
            l.kind.push(kind);
        }
        l
    }
    fn block(&mut self, mut p: Part, outer: bool) -> Part {
        let l = self.look(&mut p.items, outer);
        self.budget = 64 * p.items.len();
        // Most work first: what is found there settles how the rest pairs up.
        let mut alike: BTreeMap<(u64, u32), Vec<usize>> = BTreeMap::new();
        for (k, item) in p.items.iter().enumerate() {
            if let Item::One { .. } = item {
                alike.entry((l.kind[k], l.deep[k])).or_default().push(k);
            }
        }
        let mut alike: Vec<Vec<usize>> = alike.into_values().filter(|v| v.len() > 1).collect();
        alike.sort_by_key(|v| (std::cmp::Reverse(l.size[v[0]]), v[0]));
        let mut fours: Vec<[usize; 4]> = vec![];
        let mut taken = vec![false; p.items.len()];
        for all in alike {
            let free: Vec<usize> = all.into_iter().filter(|&k| !taken[k]).collect();
            for some in free.chunks(4) {
                if some.len() < 2 || self.budget == 0 || some.iter().any(|&k| taken[k]) {
                    continue;
                }
                let mut g = [usize::MAX; 4];
                g[..some.len()].copy_from_slice(some);
                if let Some(new) = self.grow(&p.items, &l, &taken, g) {
                    for g in new {
                        for &k in g.iter().filter(|k| **k != usize::MAX) {
                            taken[k] = true;
                        }
                        self.run(&g.map(|k| match p.items.get(k) {
                            Some(Item::One { to, .. }) => *to,
                            _ => NONE,
                        }));
                        fours.push(g);
                    }
                }
            }
        }
        self.order(p, l, fours, outer)
    }
    /// The four at `g` and all behind them that can be done side by side, if that saves steps.
    fn grow(
        &mut self,
        items: &[Item],
        l: &Local,
        taken: &[bool],
        g: [usize; 4],
    ) -> Option<Vec<[usize; 4]>> {
        let one = |k: usize| match &items[k] {
            Item::One { act, from, to } => Some((*act, from, *to)),
            _ => None,
        };
        let (mut new, mut done, mut saved) = (vec![g], 0, 0i64);
        let mut held: HashMap<usize, (usize, usize)> = g
            .iter()
            .enumerate()
            .filter(|x| *x.1 != usize::MAX)
            .map(|(k, &i)| (i, (0, k)))
            .collect();
        let mut brought: BTreeSet<[Id; 4]> = BTreeSet::new();
        while done < new.len() {
            let g = new[done];
            done += 1;
            saved += g.iter().filter(|k| **k != usize::MAX).count() as i64 - 1;
            let n = one(g[0])?.1.len();
            for a in 0..n {
                self.budget = self.budget.saturating_sub(1);
                if self.budget == 0 {
                    return None;
                }
                let ids: [Id; 4] =
                    g.map(|k| if k == usize::MAX { NONE } else { one(k).expect("one step").1[a] });
                if self.aligned(&ids) || self.brought.iter().any(|b| b.contains_key(&ids)) {
                    continue;
                }
                let behind =
                    ids.map(|i| if i == NONE { Some(usize::MAX) } else { l.at.get(&i).copied() });
                if behind.iter().all(|b| b.is_some()) {
                    let b = behind.map(|b| b.unwrap_or(usize::MAX));
                    let real: Vec<(usize, usize)> =
                        b.iter().copied().enumerate().filter(|x| x.1 != usize::MAX).collect();
                    // Already found on this way?
                    if let Some(&(four, _)) = held.get(&real[0].1) {
                        if real.iter().all(|&(k, i)| held.get(&i) == Some(&(four, k))) {
                            continue;
                        }
                    }
                    let fresh = real.iter().all(|&(_, i)| !taken[i] && !held.contains_key(&i))
                        && (1..real.len()).all(|x| real[..x].iter().all(|y| y.1 != real[x].1));
                    let first = one(real[0].1);
                    if fresh
                        && real.len() > 1
                        && first.is_some_and(|f| {
                            real.iter().all(|&(_, i)| {
                                l.deep[i] == l.deep[real[0].1] && one(i).is_some_and(|x| x.0 == f.0)
                            })
                        })
                    {
                        for &(k, i) in &real {
                            held.insert(i, (new.len(), k));
                        }
                        new.push(b);
                        continue;
                    }
                }
                if brought.insert(ids) {
                    saved -= 1;
                }
            }
        }
        (saved > 0).then_some(new)
    }
    /// Puts single steps and fours in an order in which all is there when it is
    /// needed, close to the one they were written in, and brings together what is not.
    fn order(&mut self, p: Part, l: Local, fours: Vec<[usize; 4]>, outer: bool) -> Part {
        let mut whole: Vec<usize> = (0..p.items.len()).collect();
        for g in &fours {
            let first = *g.iter().min().expect("four");
            for &k in g.iter().filter(|k| **k != usize::MAX) {
                whole[k] = first;
            }
        }
        let lanes: HashMap<usize, [usize; 4]> =
            fours.into_iter().map(|g| (*g.iter().min().expect("four"), g)).collect();
        let (mut left, mut next) =
            (vec![0u32; p.items.len()], vec![BTreeSet::new(); p.items.len()]);
        for (k, item) in p.items.iter().enumerate() {
            reads(item, &mut |i| {
                if let Some(&b) = l.at.get(&i) {
                    if next[whole[b]].insert(whole[k]) {
                        left[whole[k]] += 1;
                    }
                }
            });
        }
        // Slower paces first: what they need is as slow, so none waits for a faster one.
        let mut ready: BinaryHeap<std::cmp::Reverse<(u32, usize)>> = (0..p.items.len())
            .filter(|&k| whole[k] == k && left[k] == 0)
            .map(|k| std::cmp::Reverse((l.deep[k] / PACE, k)))
            .collect();
        let mut now = 0;
        let mut items: Vec<Option<Item>> = p.items.into_iter().map(Some).collect();
        let mut out = Vec::with_capacity(items.len());
        self.brought.push(HashMap::new());
        while let Some(std::cmp::Reverse((pace, k))) = ready.pop() {
            while outer && now < pace {
                now += 1;
                self.starts[now as usize] = out.len();
            }
            match (lanes.get(&k), items[k].take().expect("once")) {
                (Some(g), Item::One { act, from, to }) => {
                    let mut lane = |i: usize| {
                        if i == k {
                            Some((from.clone(), to))
                        } else {
                            match items.get_mut(i).and_then(|x| x.take()) {
                                Some(Item::One { from, to, .. }) => Some((from, to)),
                                _ => None,
                            }
                        }
                    };
                    let all = g.map(|i| lane(i));
                    let to: [Id; 4] =
                        std::array::from_fn(|k| all[k].as_ref().map_or(NONE, |x| x.1));
                    let from: Vec<[Id; 4]> = (0..from.len())
                        .map(|a| {
                            let g =
                                std::array::from_fn(|k| all[k].as_ref().map_or(NONE, |x| x.0[a]));
                            self.bring(g, &mut out)
                        })
                        .collect();
                    out.push(Item::Four { act, from, to });
                }
                (_, Item::If { cond, then, other, out: o }) => {
                    self.run(&o);
                    let (then, other) = (self.block(then, false), self.block(other, false));
                    out.push(Item::If { cond, then, other, out: o });
                }
                (_, Item::Loop { init, params, body, out: o }) => {
                    self.run(&params);
                    self.run(&o);
                    let body = self.block(body, false);
                    out.push(Item::Loop { init, params, body, out: o });
                }
                (_, item) => out.push(item),
            }
            for &n in &next[k] {
                left[n] -= 1;
                if left[n] == 0 {
                    ready.push(std::cmp::Reverse((l.deep[n] / PACE, n)));
                }
            }
        }
        if outer {
            for s in &mut self.starts[now as usize + 1..] {
                *s = out.len();
            }
        }
        self.brought.pop();
        Part { items: out, yields: p.yields }
    }
    fn bring(&mut self, g: [Id; 4], out: &mut Vec<Item>) -> [Id; 4] {
        if self.aligned(&g) {
            return g;
        }
        if let Some(to) = self.brought.iter().find_map(|b| b.get(&g)) {
            return *to;
        }
        let to = [0, 1, 2, 3].map(|k| self.ids + k);
        self.ids += 4;
        self.run(&to);
        out.push(Item::Gather { from: g, to });
        self.brought.last_mut().expect("in a block").insert(g, to);
        to
    }
}

/// Every value a step reads, those of blocks inside it too.
pub fn reads(item: &Item, f: &mut dyn FnMut(Id)) {
    let part = |p: &Part, f: &mut dyn FnMut(Id)| {
        for i in &p.items {
            reads(i, f);
        }
        p.yields.iter().for_each(|&i| f(i));
    };
    match item {
        Item::One { from, .. } => from.iter().for_each(|&i| f(i)),
        Item::Four { from, .. } => from.iter().flatten().for_each(|&i| f(i)),
        Item::Gather { from, .. } => from.iter().for_each(|&i| f(i)),
        Item::If { cond, then, other, .. } => {
            f(*cond);
            part(then, f);
            part(other, f);
        }
        Item::Loop { init, body, .. } => {
            init.iter().for_each(|&i| f(i));
            part(body, f);
        }
    }
}
pub fn writes(item: &Item, f: &mut dyn FnMut(Id)) {
    match item {
        Item::One { to, .. } => f(*to),
        Item::Four { to, .. } | Item::Gather { to, .. } => to.iter().for_each(|&i| f(i)),
        Item::If { out, .. } | Item::Loop { out, .. } => out.iter().for_each(|&i| f(i)),
    }
}
