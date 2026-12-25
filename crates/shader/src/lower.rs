//! From a shader file to kernel functions, one for each stage it has. Calls are
//! written out in place, jumps become ifs, and what Wasm keeps in locals becomes
//! plain values. The result reads one buffer, by places that are always inside
//! it, and its loops end after so many turns together, whatever they do.
//!
//! Where Wasm would trap, a shader's light is lost at that place: all it gives
//! is zero there.

use crate::door::{Does, Give, Host, In, Stage, HOSTS};
use crate::params::{Kind, Layout, Param, CURVE, KNOTS};
use crate::wasm::{refuse, Code, Module, Num, Op as W, Read, Refusal, Step, Type, Width};
use crate::weave::{numeric, Weave};
use kernel::ir::{Bin, Block, Func, Id, Op, Stmt, Ty, Un};
use std::collections::{BTreeMap, BTreeSet};

/// Turns that all loops of one stage may take together, unless told otherwise.
/// Loops that were written out take none. When they run out the light is lost,
/// and that is counted; see `Shader::read_with`.
pub const TURNS: u32 = 4096;
/// Steps in one stage, once calls are written out.
pub const STEPS: usize = 12_000;
/// Ifs and loops inside one another, once jumps are gone.
const DEEP: usize = 80;
/// Runs of steps inside one another, however they come about: our own stack
/// holds a frame for each.
const INSIDE: usize = 240;
/// A loop whose turns can be counted now is written out, up to this many.
const UNROLL: usize = 64;
const UNROLLED: usize = 2_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Var {
    Local(u32, u32),
    Global(usize, u32),
    Slot(u32, u32),
    Give(Give),
    /** the label that a jump under way is for, plus one; 0 for none */
    Exit,
    /** a trap was met */
    Bad,
    /** turns left */
    Turns,
}

/// A value on Wasm's stack. Comparisons stay truth values until somebody wants a number.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Val {
    I(Id),
    F(Id),
    B(Id),
}
impl Val {
    fn num(self) -> Num {
        if let Val::F(_) = self {
            Num::F32
        } else {
            Num::I32
        }
    }
    fn id(self) -> Id {
        match self {
            Val::I(i) | Val::F(i) | Val::B(i) => i,
        }
    }
}

struct Label {
    id: u32,
    /** what a jump to it carries */
    takes: Vec<Num>,
    /** what falling out of its end leaves */
    leaves: Vec<Num>,
    height: usize,
    /** a function's own */
    bottom: bool,
}
/// How control leaves a run of steps: past its end, or for some labels.
#[derive(Clone, Default, Debug)]
struct Ends {
    falls: bool,
    to: BTreeSet<u32>,
}
impl Ends {
    fn past() -> Ends {
        Ends { falls: true, to: BTreeSet::new() }
    }
    fn and(mut self, o: Ends) -> Ends {
        self.falls |= o.falls;
        self.to.extend(o.to);
        self
    }
}

struct Lower<'a> {
    /** the shader's file, then our own maths */
    files: [&'a Module; 2],
    params: &'a [Param],
    layout: &'a Layout,
    stage: Stage,
    w: Weave,
    state: BTreeMap<Var, Val>,
    stack: Vec<Val>,
    labels: Vec<Label>,
    inputs: BTreeMap<In, Id>,
    /** file, function, and a number for its locals */
    frames: Vec<(usize, u32, u32)>,
    frame: u32,
    label: u32,
    turns: u32,
    /** give what the shader gave, not made harmless */
    raw: bool,
    /** runs of steps inside one another */
    inside: usize,
    at: (Option<u32>, String),
}

/// The function for a stage, if the file has it. `raw` leaves out what makes
/// results harmless, for a check that wants to see what a shader really gives.
pub fn stage(
    file: &Module,
    maths: &Module,
    params: &[Param],
    layout: &Layout,
    stage: Stage,
    turns: u32,
    raw: bool,
) -> Read<Option<Func>> {
    let Some((_, index)) = file.exports.iter().find(|e| e.0 == stage.name()) else {
        return Ok(None);
    };
    let mut l = Lower {
        files: [file, maths],
        params,
        layout,
        stage,
        w: Weave::default(),
        state: BTreeMap::new(),
        stack: vec![],
        labels: vec![],
        inputs: BTreeMap::new(),
        frames: vec![],
        frame: 0,
        label: 0,
        turns,
        raw,
        inside: 0,
        at: (None, stage.name().into()),
    };
    l.whole(*index).map(Some).map_err(|e| Refusal {
        at: e.at.or(l.at.0.map(|a| a as usize)),
        function: e.function.or(Some(l.at.1.clone())),
        ..e
    })
}

fn ty(n: Num) -> Ty {
    match n {
        Num::I32 => Ty::U32,
        Num::F32 => Ty::F32,
    }
}

impl<'a> Lower<'a> {
    fn whole(&mut self, index: u32) -> Read<Func> {
        let t = self.type_of(0, index);
        if !t.params.is_empty() || !t.results.is_empty() {
            return refuse(format!("{:?} takes and returns something; a stage takes nothing, returns nothing, and talks through the functions of `render`", self.stage.name()));
        }
        let mut params = vec![];
        for i in self.stage.takes() {
            let id = self.w.fresh(if i == In::Base { Ty::U32 } else { Ty::F32 });
            self.inputs.insert(i, id);
            params.push(id);
        }
        self.w.open();
        for (f, m) in self.files.iter().enumerate() {
            for (i, g) in m.globals.iter().enumerate() {
                let id = self.w.emit(Op::Const(ty(g.num), g.start));
                self.state.insert(
                    Var::Global(f, i as u32),
                    if g.num == Num::F32 { Val::F(id) } else { Val::I(id) },
                );
            }
        }
        let (zero, no, turns, none) =
            (self.w.f(0.0), self.w.b(false), self.w.u(self.turns), self.w.u(0));
        for g in self.stage.gives() {
            self.state.insert(Var::Give(g), Val::F(zero));
        }
        // A normal that nobody tilts is the one that came in.
        for k in 0..3 {
            if let (Some(&n), Some(v)) =
                (self.inputs.get(&In::Normal(k)), self.state.get_mut(&Var::Give(Give::Tilt(k))))
            {
                *v = Val::F(n);
            }
        }
        if self.stage == Stage::Ray {
            let one = self.w.f(1.0);
            self.state.insert(Var::Give(Give::Weight), Val::F(one));
        }
        self.state.insert(Var::Bad, Val::B(no));
        self.state.insert(Var::Turns, Val::I(turns));
        self.state.insert(Var::Exit, Val::I(none));
        self.call(0, index)?;
        let yields = self.safe();
        let mut body = Block { stmts: self.w.close().stmts, yields };
        trim(&mut body, &mut vec![false; self.w.types.len()]);
        let mut n = 0;
        body.each(&mut |_| n += 1);
        if n > STEPS {
            return refuse(format!("comes to {n} steps once its calls and counted loops are written out; the most is {STEPS}"));
        }
        Ok(Func {
            name: format!("shader_{}", self.stage.name()),
            params,
            types: std::mem::take(&mut self.w.types),
            arrays: vec![],
            body,
        })
    }

    /// What the stage gave, made harmless: numbers only, none below zero, black
    /// after a trap. So a shader can spoil its own surface and no more.
    fn safe(&mut self) -> Vec<Id> {
        let bad = self.state[&Var::Bad].id();
        let good = self.w.not(bad);
        let give = |l: &Self, g: Give| l.state[&Var::Give(g)].id();
        if self.raw {
            return self
                .stage
                .gives()
                .into_iter()
                .map(|g| give(self, g))
                .chain([self.state[&Var::Turns].id(), good])
                .collect();
        }
        let zero = self.w.f(0.0);
        let between = |w: &mut Weave, v: Id, lo: Id, hi: f32| {
            let hi = w.f(hi);
            let (a, b) = (w.bin(Bin::Le, lo, v), w.bin(Bin::Le, v, hi));
            let ok = w.and(a, b);
            w.and(ok, good)
        };
        let mut out = match self.stage {
            Stage::Surface => {
                let mut out: Vec<Id> = (0..crate::door::KEPT)
                    .map(|k| {
                        let v = give(self, Give::Keep(k));
                        let low = self.w.f(-1e30);
                        let ok = between(&mut self.w, v, low, 1e30);
                        self.w.select(ok, v, zero)
                    })
                    .collect();
                let t = [0, 1, 2].map(|k| give(self, Give::Tilt(k)));
                let n = [0, 1, 2].map(|k| self.inputs[&In::Normal(k)]);
                out.extend(self.unit(t, good, n));
                out
            }
            Stage::Eval => {
                let d = give(self, Give::Density);
                let tiny = self.w.f(1e-20);
                let ok = between(&mut self.w, d, tiny, 1e20);
                let density = self.w.select(ok, d, zero);
                let mut out: Vec<Id> = (0..4)
                    .map(|k| {
                        let v = give(self, Give::Value(k));
                        let ok = between(&mut self.w, v, zero, 1e20);
                        self.w.select(ok, v, zero)
                    })
                    .collect();
                out.push(density);
                out
            }
            Stage::Sample => {
                let g = [0, 1, 2].map(|k| give(self, Give::Go(k)));
                self.unit(g, good, [zero; 3]).to_vec()
            }
            Stage::Color => (0..4)
                .map(|k| {
                    let v = give(self, Give::Color(k));
                    let ok = between(&mut self.w, v, zero, f32::MAX);
                    let one = self.w.f(1.0);
                    let (v, over) = (self.w.select(ok, v, zero), self.w.bin(Bin::Lt, one, v));
                    self.w.select(over, one, v)
                })
                .collect(),
            Stage::Glow | Stage::Sky => (0..4)
                .map(|k| {
                    let v = give(self, Give::Shine(k));
                    let ok = between(&mut self.w, v, zero, crate::door::BRIGHTEST);
                    self.w.select(ok, v, zero)
                })
                .collect(),
            Stage::Aim => {
                let g = [0, 1, 2].map(|k| give(self, Give::Go(k)));
                let mut out = self.unit(g, good, [zero; 3]).to_vec();
                let r = give(self, Give::Radius);
                let ok = between(&mut self.w, r, zero, 4.0);
                out.push(self.w.select(ok, r, zero));
                out
            }
            Stage::Distance => {
                // Where nothing came out there is nothing: far outside.
                let v = give(self, Give::Away);
                let (low, far) = (self.w.f(-1e15), self.w.f(1e15));
                let ok = between(&mut self.w, v, low, 1e15);
                vec![self.w.select(ok, v, far)]
            }
            Stage::Reach => {
                let v = give(self, Give::Radius);
                let ok = between(&mut self.w, v, zero, 1e15);
                vec![self.w.select(ok, v, zero)]
            }
            Stage::Ray => {
                let far = crate::door::FARTHEST;
                let low = self.w.f(-far);
                let mut out: Vec<Id> = (0..3)
                    .map(|k| {
                        let v = give(self, Give::From(k));
                        let ok = between(&mut self.w, v, low, far);
                        self.w.select(ok, v, zero)
                    })
                    .collect();
                let g = [0, 1, 2].map(|k| give(self, Give::Go(k)));
                out.extend(self.unit(g, good, [zero; 3]));
                let v = give(self, Give::Weight);
                let ok = between(&mut self.w, v, zero, crate::door::HEAVIEST);
                out.push(self.w.select(ok, v, zero));
                out
            }
            Stage::Number => {
                let v = give(self, Give::Number);
                let low = self.w.f(-1e30);
                let ok = between(&mut self.w, v, low, 1e30);
                vec![self.w.select(ok, v, zero)]
            }
        };
        // Last, the turns it has left and whether it came through, so that work
        // and lost light can be counted.
        out.extend([self.state[&Var::Turns].id(), good]);
        out
    }
    /// `v` at length one, or `other` where it has none.
    fn unit(&mut self, v: [Id; 3], good: Id, other: [Id; 3]) -> [Id; 3] {
        let w = &mut self.w;
        let [x, y, z] = v.map(|c| w.bin(Bin::Mul, c, c));
        let s = w.bin(Bin::Add, x, y);
        let s = w.bin(Bin::Add, s, z);
        let (lo, hi, one) = (w.f(1e-20), w.f(1e20), w.f(1.0));
        let (a, b) = (w.bin(Bin::Lt, lo, s), w.bin(Bin::Lt, s, hi));
        let ok = w.and(a, b);
        let ok = w.and(ok, good);
        let root = w.un(Un::Sqrt, s);
        let k = w.bin(Bin::Div, one, root);
        [0, 1, 2].map(|i| {
            let c = w.bin(Bin::Mul, v[i], k);
            w.select(ok, c, other[i])
        })
    }

    fn type_of(&self, file: usize, index: u32) -> &'a Type {
        let m = self.files[file];
        let n = m.imports.len();
        if (index as usize) < n {
            &m.imports[index as usize].ty
        } else {
            &m.functions[index as usize - n].ty
        }
    }

    // Values.
    fn i(&mut self, v: Val) -> Read<Id> {
        match v {
            Val::I(i) => Ok(i),
            Val::B(b) => {
                let (one, zero) = (self.w.u(1), self.w.u(0));
                Ok(self.w.select(b, one, zero))
            }
            Val::F(_) => refuse("an f32 stands where an i32 belongs"),
        }
    }
    fn f(&mut self, v: Val) -> Read<Id> {
        if let Val::F(i) = v {
            Ok(i)
        } else {
            refuse("an i32 stands where an f32 belongs")
        }
    }
    fn truth(&mut self, v: Val) -> Read<Id> {
        if let Val::B(b) = v {
            return Ok(b);
        }
        let i = self.i(v)?;
        let z = self.w.equals(i, 0);
        Ok(self.w.not(z))
    }
    fn pop(&mut self) -> Read<Val> {
        let floor = self.labels.last().map_or(0, |l| l.height);
        if self.stack.len() <= floor {
            return refuse("takes a value that is not there");
        }
        Ok(self.stack.pop().expect("checked"))
    }
    fn pop_as(&mut self, n: Num) -> Read<Val> {
        let v = self.pop()?;
        if v.num() != n {
            return refuse(format!("a value is {}, not {n}", v.num()));
        }
        Ok(v)
    }
    fn zero(&mut self, n: Num) -> Val {
        match n {
            Num::I32 => Val::I(self.w.u(0)),
            Num::F32 => Val::F(self.w.f(0.0)),
        }
    }
    fn set(&mut self, v: Var, x: Val) {
        self.state.insert(v, x);
    }
    /// Counts work that goes by how much is in hand: copies of all of it.
    fn copies(&mut self) {
        self.w.work += (self.state.len() + self.stack.len() / 4) / 16;
    }
    fn trap(&mut self, when: Id) {
        let bad = self.state[&Var::Bad].id();
        let b = self.w.or(bad, when);
        self.set(Var::Bad, Val::B(b));
    }

    /// Our maths by name, else a function of `render`.
    fn call(&mut self, file: usize, index: u32) -> Read<()> {
        let m = self.files[file];
        if let Some(import) = m.imports.get(index as usize) {
            if let Some(h) = HOSTS.iter().find(|h| h.name == import.name) {
                if h.params != import.ty.params || h.result.as_slice() != import.ty.results {
                    return refuse(format!(
                        "{:?} is declared with other types than it has: {}",
                        h.name,
                        crate::spell(h.params, h.result)
                    ));
                }
                return self.host(h);
            }
            let maths = self.files[1];
            let Some(&(_, target)) = maths.exports.iter().find(|e| e.0 == import.name) else {
                return refuse(format!("wants {:?}, which `render` does not offer; `shader functions` lists all it does", import.name));
            };
            let t = self.type_of(1, target);
            if *t != import.ty {
                return refuse(format!(
                    "{:?} is declared with other types than it has: {}",
                    import.name,
                    crate::spell(&t.params, t.results.first().copied())
                ));
            }
            return self.enter(1, target);
        }
        self.enter(file, index)
    }

    fn enter(&mut self, file: usize, index: u32) -> Read<()> {
        if self.frames.iter().any(|f| (f.0, f.1) == (file, index)) {
            return refuse("calls itself; a shader has no recursion");
        }
        let m = self.files[file];
        let f = &m.functions[index as usize - m.imports.len()];
        let mut args = vec![];
        for &p in f.ty.params.iter().rev() {
            args.push(self.pop_as(p)?);
        }
        args.reverse();
        self.w.work += 1 + f.locals.len();
        self.copies();
        self.frame += 1;
        let frame = self.frame;
        for (k, &n) in f.locals.iter().enumerate() {
            let v = match args.get(k) {
                Some(&a) => a,
                None => self.zero(n),
            };
            self.set(Var::Local(frame, k as u32), v);
        }
        let (outer, name) = (self.at.clone(), f.name.clone());
        self.at.1 = name;
        self.frames.push((file, index, frame));
        let l = self.label(f.ty.results.clone(), f.ty.results.clone(), true);
        let ends = self.steps(&f.body)?;
        self.frames.pop();
        self.at = outer;
        // Every way out of a function leads here.
        debug_assert!(ends.to.iter().all(|&t| t == l));
        self.arrive(l, &f.ty.results);
        self.state.retain(|v, _| !matches!(v, Var::Local(f, _) if *f == frame));
        Ok(())
    }
    /// Closes the innermost label where every way leads to it.
    fn arrive(&mut self, l: u32, leaves: &[Num]) {
        let label = self.labels.pop().expect("a label is open");
        self.stack.truncate(label.height);
        let none = self.w.u(0);
        self.set(Var::Exit, Val::I(none));
        for (k, &n) in leaves.iter().enumerate() {
            let v = match self.state.remove(&Var::Slot(l, k as u32)) {
                Some(v) => v,
                None => self.zero(n),
            };
            self.stack.push(v);
        }
    }

    fn label(&mut self, takes: Vec<Num>, leaves: Vec<Num>, bottom: bool) -> u32 {
        self.label += 1;
        self.labels.push(Label { id: self.label, takes, leaves, height: self.stack.len(), bottom });
        self.label
    }
    /// The label a jump by `d` blocks names, inside the current function.
    fn target(&self, d: u32) -> Read<(u32, Vec<Num>)> {
        let mut left = d;
        for l in self.labels.iter().rev() {
            if left == 0 {
                return Ok((l.id, l.takes.clone()));
            }
            if l.bottom {
                break;
            }
            left -= 1;
        }
        refuse("jumps further out than there are blocks")
    }

    /// Follows steps to their end, leaving what the innermost label leaves in its slots.
    fn steps(&mut self, all: &'a [Step]) -> Read<Ends> {
        if self.inside >= INSIDE {
            return refuse(format!(
                "has more than {INSIDE} blocks, calls and early ways out inside one another"
            ));
        }
        self.inside += 1;
        let ends = self.each_step(all);
        self.inside -= 1;
        ends
    }
    fn each_step(&mut self, all: &'a [Step]) -> Read<Ends> {
        for (n, s) in all.iter().enumerate() {
            self.at.0 = Some(s.at);
            // Every step counts, also one that writes nothing: calls of empty
            // functions double at each level.
            self.w.work += 1;
            if self.w.types.len() > STEPS * 4 || self.w.spent() {
                return refuse(format!("grows to more than {STEPS} steps once its calls and counted loops are written out"));
            }
            match &s.code {
                Code::Const(Num::I32, v) => {
                    let v = self.w.u(*v);
                    self.stack.push(Val::I(v));
                }
                Code::Const(Num::F32, v) => {
                    let v = self.w.emit(Op::Const(Ty::F32, *v));
                    self.stack.push(Val::F(v));
                }
                Code::Num(o) => self.numeric(*o)?,
                Code::Get(i) => {
                    let v = self.state[&self.local(*i)];
                    self.stack.push(v);
                }
                Code::Set(i) | Code::Tee(i) => {
                    let var = self.local(*i);
                    let v = self.pop_as(self.state[&var].num())?;
                    self.set(var, v);
                    if let Code::Tee(_) = s.code {
                        self.stack.push(v);
                    }
                }
                Code::GlobalGet(i) => {
                    let v = self.state[&Var::Global(self.file(), *i)];
                    self.stack.push(v);
                }
                Code::GlobalSet(i) => {
                    let g = self.files[self.file()].globals[*i as usize];
                    if !g.mutable {
                        return refuse("sets a global that is constant");
                    }
                    let v = self.pop_as(g.num)?;
                    self.set(Var::Global(self.file(), *i), v);
                }
                Code::Load { width, offset } => self.load(*width, *offset)?,
                Code::Drop => {
                    self.pop()?;
                }
                Code::Select => {
                    let c = self.pop()?;
                    let c = self.truth(c)?;
                    let (b, a) = (self.pop()?, self.pop()?);
                    if a.num() != b.num() {
                        return refuse("selects between an i32 and an f32");
                    }
                    let v = self.choose(c, a, b)?;
                    self.stack.push(v);
                }
                Code::Unreachable => {
                    let yes = self.w.b(true);
                    self.trap(yes);
                    // Goes on as if the function had returned, since something has to follow.
                    return Ok(self.jump_out());
                }
                Code::Return => {
                    let l = self.labels.iter().rev().find(|l| l.bottom).expect("inside a function");
                    let (id, takes) = (l.id, l.takes.clone());
                    return self.jump(id, &takes);
                }
                Code::Br(d) => {
                    let (id, takes) = self.target(*d)?;
                    return self.jump(id, &takes);
                }
                Code::BrIf(d) => {
                    let c = self.pop()?;
                    let c = self.truth(c)?;
                    let (id, takes) = self.target(*d)?;
                    // One way only: no need to go deeper for the rest.
                    match self.w.known(c) {
                        Some(0) => continue,
                        Some(_) => return self.jump(id, &takes),
                        None => {}
                    }
                    let rest = &all[n + 1..];
                    return self.branch(
                        c,
                        |l| {
                            let kept = l.stack.clone();
                            let e = l.jump(id, &takes);
                            l.stack = kept;
                            e
                        },
                        |l| l.steps(rest),
                    );
                }
                Code::BrTable(ways, usual) => {
                    let i = self.pop()?;
                    let i = self.i(i)?;
                    self.w.work += ways.len();
                    let (id, takes) = self.target(*usual)?;
                    let mut ends = self.jump_to(id, &takes)?;
                    let mut exit = self.w.u(id + 1);
                    for (k, d) in ways.iter().enumerate().rev() {
                        let (id, takes) = self.target(*d)?;
                        ends = ends.and(self.jump_to(id, &takes)?);
                        let (is, to) = (self.w.equals(i, k as u32), self.w.u(id + 1));
                        exit = self.w.select(is, to, exit);
                    }
                    self.set(Var::Exit, Val::I(exit));
                    return Ok(ends);
                }
                Code::Call(i) => self.call(self.file(), *i)?,
                Code::Block(r, body) => {
                    let l = self.label(r.clone(), r.clone(), false);
                    let ends = self.steps(body)?;
                    if let Some(e) = self.after(l, r, ends, &all[n + 1..])? {
                        return Ok(e);
                    }
                }
                Code::If(r, then, other) => {
                    let c = self.pop()?;
                    let c = self.truth(c)?;
                    if other.is_empty() && !r.is_empty() {
                        return refuse("an if that leaves a value has no else");
                    }
                    let l = self.label(r.clone(), r.clone(), false);
                    let ends = self.branch(c, |s| s.steps(then), |s| s.steps(other))?;
                    if let Some(e) = self.after(l, r, ends, &all[n + 1..])? {
                        return Ok(e);
                    }
                }
                Code::Loop(r, body) => {
                    let (l, ends) = self.repeat(r, body)?;
                    if let Some(e) = self.after(l, r, ends, &all[n + 1..])? {
                        return Ok(e);
                    }
                }
            }
        }
        // Fell out of the end: hand over what the label leaves.
        let l = self.labels.last().expect("a label is open");
        let (id, leaves, height) = (l.id, l.leaves.clone(), l.height);
        if self.stack.len() != height + leaves.len() {
            return refuse("a block leaves another number of values than it says");
        }
        for (k, &n) in leaves.iter().enumerate().rev() {
            let v = self.pop_as(n)?;
            self.set(Var::Slot(id, k as u32), v);
        }
        Ok(Ends::past())
    }

    /// What follows a block whose ways out are `ends`. Gives back the ends of
    /// everything after it, if that is all done here.
    fn after(
        &mut self,
        l: u32,
        leaves: &[Num],
        mut ends: Ends,
        rest: &'a [Step],
    ) -> Read<Option<Ends>> {
        let here = ends.to.remove(&l) | ends.falls;
        ends.falls = false;
        let exit = self.state[&Var::Exit];
        if ends.to.is_empty() {
            self.arrive(l, leaves);
            return Ok(None);
        }
        if !here {
            let label = self.labels.pop().expect("a label is open");
            self.stack.truncate(label.height);
            return Ok(Some(ends));
        }
        // Some are on their way further out; only the others go on here.
        let exit = self.i(exit)?;
        let (a, b) = (self.w.equals(exit, 0), self.w.equals(exit, l + 1));
        let stay = self.w.or(a, b);
        self.arrive(l, leaves);
        let kept = Val::I(exit);
        let e = self.branch(
            stay,
            |s| s.steps(rest),
            |s| {
                s.set(Var::Exit, kept);
                Ok(ends)
            },
        )?;
        Ok(Some(e))
    }

    fn jump_to(&mut self, id: u32, takes: &[Num]) -> Read<Ends> {
        let floor = self.labels.last().map_or(0, |l| l.height);
        if self.stack.len() < floor + takes.len() {
            return refuse("jumps without the values the block wants");
        }
        let from = self.stack.len() - takes.len();
        for (k, &n) in takes.iter().enumerate() {
            let v = self.stack[from + k];
            if v.num() != n {
                return refuse("jumps with a value of the wrong type");
            }
            self.set(Var::Slot(id, k as u32), v);
        }
        Ok(Ends { falls: false, to: BTreeSet::from([id]) })
    }
    fn jump(&mut self, id: u32, takes: &[Num]) -> Read<Ends> {
        let e = self.jump_to(id, takes)?;
        let to = self.w.u(id + 1);
        self.set(Var::Exit, Val::I(to));
        Ok(e)
    }
    fn jump_out(&mut self) -> Ends {
        let id = self.labels.iter().rev().find(|l| l.bottom).expect("inside a function").id;
        let to = self.w.u(id + 1);
        self.set(Var::Exit, Val::I(to));
        Ends { falls: false, to: BTreeSet::from([id]) }
    }

    fn choose(&mut self, c: Id, a: Val, b: Val) -> Read<Val> {
        Ok(match (a, b) {
            (Val::B(a), Val::B(b)) => Val::B(self.w.select(c, a, b)),
            (Val::F(a), Val::F(b)) => Val::F(self.w.select(c, a, b)),
            (a, b) => {
                let (a, b) = (self.i(a)?, self.i(b)?);
                Val::I(self.w.select(c, a, b))
            }
        })
    }

    /// Both ways of a condition, and what each leaves, chosen between.
    fn branch(
        &mut self,
        c: Id,
        then: impl FnOnce(&mut Self) -> Read<Ends>,
        other: impl FnOnce(&mut Self) -> Read<Ends>,
    ) -> Read<Ends> {
        match self.w.known(c) {
            Some(0) => return other(self),
            Some(_) => return then(self),
            None => {}
        }
        if self.w.depth() > DEEP {
            return refuse(format!("has more than {DEEP} ifs and loops inside one another, counting each early way out"));
        }
        self.copies();
        let (before, stack) = (self.state.clone(), self.stack.clone());
        self.w.open();
        let e1 = then(self)?;
        let first = std::mem::replace(&mut self.state, before);
        let a = self.w.close();
        self.stack = stack;
        self.w.open();
        let e2 = other(self)?;
        let b = self.w.close();
        let second = std::mem::take(&mut self.state);
        // What differs, or is set on one side only.
        let mut both: Vec<(Var, Option<Val>, Option<Val>)> = vec![];
        let mut merged = BTreeMap::new();
        for v in first.keys().chain(second.keys().filter(|v| !first.contains_key(v))) {
            let (x, y) = (first.get(v).copied(), second.get(v).copied());
            if x == y {
                merged.insert(*v, x.expect("on one side at least"));
            } else {
                both.push((*v, x, y));
            }
        }
        // Constants are made again outside, where both sides agree on one.
        let same = |w: &Weave, x: Option<Val>, y: Option<Val>| match (x, y) {
            (Some(x), Some(y)) => w
                .known(x.id())
                .filter(|_| w.known(x.id()) == w.known(y.id()) && w.ty(x.id()) == w.ty(y.id())),
            _ => None,
        };
        let cheap = |s: &crate::weave::Scope| {
            s.stmts.len() <= 6 && s.stmts.iter().all(|s| matches!(s, Stmt::Let(_, op) if !matches!(op, Op::Load(..) | Op::Bin(Bin::Div | Bin::IDiv | Bin::IRem, ..) | Op::Un(Un::Sqrt, _))))
        };
        let kinds: Vec<Num> =
            both.iter().map(|(_, x, y)| x.or(*y).expect("on one side at least").num()).collect();
        if both.iter().any(|(_, x, y)| matches!((x, y), (Some(x), Some(y)) if x.num() != y.num())) {
            return refuse("a value has two types");
        }
        if cheap(&a) && cheap(&b) {
            self.w.splice(a);
            self.w.splice(b);
            for ((v, x, y), n) in both.into_iter().zip(kinds) {
                let x = match x {
                    Some(x) => x,
                    None => self.zero(n),
                };
                let y = match y {
                    Some(y) => y,
                    None => self.zero(n),
                };
                let z = self.choose(c, x, y)?;
                merged.insert(v, z);
            }
            self.state = merged;
            return Ok(e1.and(e2));
        }
        let (mut outs, mut left, mut right) = (vec![], vec![], vec![]);
        let mut again = vec![];
        self.w.reopen(a);
        for ((v, x, y), &n) in both.iter().zip(&kinds) {
            if same(&self.w, *x, *y).is_some() {
                again.push((*v, *x));
                continue;
            }
            let truth = matches!((x, y), (Some(Val::B(_)), Some(Val::B(_))));
            let x = match x {
                Some(x) => *x,
                None => self.zero(n),
            };
            let id = if truth || n == Num::F32 { x.id() } else { self.i(x)? };
            left.push(id);
            outs.push((*v, truth, n));
        }
        let a = self.w.close();
        self.w.reopen(b);
        for ((_, x, y), &n) in both.iter().zip(&kinds) {
            if same(&self.w, *x, *y).is_some() {
                continue;
            }
            let truth = matches!((x, y), (Some(Val::B(_)), Some(Val::B(_))));
            let y = match y {
                Some(y) => *y,
                None => self.zero(n),
            };
            right.push(if truth || n == Num::F32 { y.id() } else { self.i(y)? });
        }
        let b = self.w.close();
        let mut out = vec![];
        for (v, truth, n) in outs {
            let id = self.w.fresh(if truth { Ty::Bool } else { ty(n) });
            out.push(id);
            merged.insert(
                v,
                if truth {
                    Val::B(id)
                } else if n == Num::F32 {
                    Val::F(id)
                } else {
                    Val::I(id)
                },
            );
        }
        self.w.push(Stmt::If {
            cond: c,
            then: Block { stmts: a.stmts, yields: left },
            other: Block { stmts: b.stmts, yields: right },
            out,
        });
        for (v, x) in again {
            let x = x.expect("both sides have it");
            let k = self.w.known(x.id()).expect("a constant");
            let t = self.w.ty(x.id());
            let id = self.w.emit(Op::Const(t, k));
            merged.insert(
                v,
                match x {
                    Val::B(_) => Val::B(id),
                    Val::F(_) => Val::F(id),
                    Val::I(_) => Val::I(id),
                },
            );
        }
        self.state = merged;
        Ok(e1.and(e2))
    }

    /// A loop. Its label stays open for `after` to close.
    fn repeat(&mut self, r: &[Num], body: &'a [Step]) -> Read<(u32, Ends)> {
        if self.w.depth() > DEEP {
            return refuse(format!("has more than {DEEP} ifs and loops inside one another"));
        }
        if let Some(done) = self.unrolled(r, body)? {
            return Ok(done);
        }
        let l = self.label(vec![], r.to_vec(), false);
        let mut changed = BTreeSet::from([Var::Turns, Var::Bad, Var::Exit]);
        let mut looked = 0;
        self.changes(body, self.file(), self.current(), &mut vec![], &mut changed, &mut looked);
        self.w.work += looked / 4;
        for (k, _) in r.iter().enumerate() {
            changed.insert(Var::Slot(l, k as u32));
        }
        // Results of blocks further out that the loop may jump to.
        let slots: Vec<(Var, Num)> = self
            .labels
            .iter()
            .flat_map(|x| {
                (if x.id == l { &x.leaves } else { &x.takes })
                    .iter()
                    .enumerate()
                    .map(|(k, &n)| (Var::Slot(x.id, k as u32), n))
                    .collect::<Vec<_>>()
            })
            .collect();
        for (v, n) in slots {
            if changed.contains(&v) && !self.state.contains_key(&v) {
                let z = self.zero(n);
                self.set(v, z);
            }
        }
        changed.retain(|v| self.state.contains_key(v));
        let vars: Vec<Var> = changed.into_iter().collect();
        let mut init = vec![];
        for v in &vars {
            let x = self.state[v];
            init.push(if *v == Var::Bad || x.num() == Num::F32 { x.id() } else { self.i(x)? });
        }
        let wrap = |w: &Weave, id: Id| match w.ty(id) {
            Ty::F32 => Val::F(id),
            Ty::U32 => Val::I(id),
            Ty::Bool => Val::B(id),
        };
        let params: Vec<Id> = init
            .iter()
            .map(|&i| {
                let t = self.w.ty(i);
                self.w.fresh(t)
            })
            .collect();
        for (v, &p) in vars.iter().zip(&params) {
            let x = wrap(&self.w, p);
            self.set(*v, x);
        }
        self.w.open();
        let none = self.w.u(0);
        self.set(Var::Exit, Val::I(none));
        let had = self.state[&Var::Turns].id();
        // The last turn is the one that starts with one left; none are left
        // where a loop inside took them all.
        let one = self.w.u(1);
        let more = self.w.bin(Bin::ILt, one, had);
        let left = self.w.bin(Bin::ISub, had, one);
        let left = self.w.select(more, left, none);
        self.set(Var::Turns, Val::I(left));
        let mut ends = self.steps(body)?;
        let again = ends.to.remove(&l);
        let exit = self.state[&Var::Exit];
        let exit = self.i(exit)?;
        let (mut go, mut last) = (self.w.b(false), exit);
        if again {
            let wants = self.w.equals(exit, l + 1);
            // A loop inside may have used up the turns meanwhile.
            let now = self.state[&Var::Turns];
            let now = self.i(now)?;
            let gone = self.w.equals(now, 0);
            let some = self.w.not(gone);
            go = self.w.and(wants, some);
            let stopped = self.w.and(wants, gone);
            self.trap(stopped);
            let none = self.w.u(0);
            last = self.w.select(stopped, none, exit);
            ends.falls = true;
        }
        self.set(Var::Exit, Val::I(last));
        let mut yields = vec![go];
        for (v, &p) in vars.iter().zip(&params) {
            let x = self.state[v];
            let id =
                if self.w.ty(p) == Ty::Bool || x.num() == Num::F32 { x.id() } else { self.i(x)? };
            if self.w.ty(id) != self.w.ty(p) {
                return refuse("a value has two types");
            }
            yields.push(id);
        }
        let stmts = self.w.close().stmts;
        let out: Vec<Id> = params
            .iter()
            .map(|&p| {
                let t = self.w.ty(p);
                self.w.fresh(t)
            })
            .collect();
        for (v, &o) in vars.iter().zip(&out) {
            let x = wrap(&self.w, o);
            self.set(*v, x);
        }
        // What was made for the last turn alone is out of sight now.
        self.w.push(Stmt::Loop { init, params, body: Block { stmts, yields }, out });
        Ok((l, ends))
    }

    /// The loop turn by turn, where each turn's end can be known now.
    fn unrolled(&mut self, r: &[Num], body: &'a [Step]) -> Read<Option<(u32, Ends)>> {
        self.copies();
        let (before, stack, at) = (self.state.clone(), self.stack.clone(), self.at.clone());
        let l = self.label(vec![], r.to_vec(), false);
        self.w.open();
        let from = self.w.types.len();
        for _ in 0..UNROLL {
            let none = self.w.u(0);
            self.set(Var::Exit, Val::I(none));
            let mut ends = self.steps(body)?;
            let again = ends.to.remove(&l);
            if !again {
                let s = self.w.close();
                self.w.splice(s);
                return Ok(Some((l, ends)));
            }
            if ends.falls || !ends.to.is_empty() || self.w.types.len() - from > UNROLLED {
                break;
            }
            self.stack.truncate(self.labels.last().expect("ours").height);
        }
        self.w.close();
        self.labels.pop();
        (self.state, self.stack, self.at) = (before, stack, at);
        Ok(None)
    }

    /// Everything that steps may set, by what they say, reached or not.
    fn changes(
        &self,
        all: &[Step],
        file: usize,
        frame: u32,
        calls: &mut Vec<(usize, u32)>,
        out: &mut BTreeSet<Var>,
        looked: &mut usize,
    ) {
        for s in all {
            *looked += 1;
            match &s.code {
                Code::Set(i) | Code::Tee(i) if frame != 0 => {
                    out.insert(Var::Local(frame, *i));
                }
                Code::GlobalSet(i) => {
                    out.insert(Var::Global(file, *i));
                }
                Code::Br(_) | Code::BrIf(_) | Code::BrTable(..) | Code::Return if frame != 0 => {
                    for l in &self.labels {
                        *looked += 1 + l.takes.len();
                        for k in 0..l.takes.len() {
                            out.insert(Var::Slot(l.id, k as u32));
                        }
                    }
                }
                Code::Block(_, b) | Code::Loop(_, b) => {
                    self.changes(b, file, frame, calls, out, looked)
                }
                Code::If(_, a, b) => {
                    self.changes(a, file, frame, calls, out, looked);
                    self.changes(b, file, frame, calls, out, looked);
                }
                Code::Call(i) => {
                    let m = self.files[file];
                    let Some(import) = m.imports.get(*i as usize) else {
                        self.beyond(file, *i, calls, out, looked);
                        continue;
                    };
                    match HOSTS.iter().find(|h| h.name == import.name).map(|h| h.does) {
                        Some(Does::Write(g)) => out.extend(g.iter().map(|&g| Var::Give(g))),
                        Some(Does::WriteAt(f, n)) => out.extend((0..n).map(|k| Var::Give(f(k)))),
                        Some(_) => {}
                        None => {
                            if let Some(e) =
                                self.files[1].exports.iter().find(|e| e.0 == import.name)
                            {
                                self.beyond(1, e.1, calls, out, looked);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    fn beyond(
        &self,
        file: usize,
        i: u32,
        calls: &mut Vec<(usize, u32)>,
        out: &mut BTreeSet<Var>,
        looked: &mut usize,
    ) {
        // Each function once; its locals are its own.
        if calls.contains(&(file, i)) {
            return;
        }
        calls.push((file, i));
        let m = self.files[file];
        if let Some(f) = (i as usize).checked_sub(m.imports.len()).and_then(|k| m.functions.get(k))
        {
            self.changes(&f.body, file, 0, calls, out, looked);
        }
    }

    fn file(&self) -> usize {
        self.frames.last().expect("inside a function").0
    }
    fn local(&self, i: u32) -> Var {
        Var::Local(self.current(), i)
    }
    fn current(&self) -> u32 {
        self.frames.last().expect("inside a function").2
    }

    fn numeric(&mut self, o: W) -> Read<()> {
        let (takes, gives) = o.ty();
        let mut a = vec![];
        for &t in takes.iter().rev() {
            a.push(self.pop_as(t)?);
        }
        a.reverse();
        // Truth stays truth through the logic compilers write.
        match (o, a.as_slice()) {
            (W::IEqz, [Val::B(b)]) => {
                let v = self.w.not(*b);
                self.stack.push(Val::B(v));
                return Ok(());
            }
            (W::IAnd, [Val::B(x), Val::B(y)]) => {
                let v = self.w.and(*x, *y);
                self.stack.push(Val::B(v));
                return Ok(());
            }
            (W::IOr, [Val::B(x), Val::B(y)]) => {
                let v = self.w.or(*x, *y);
                self.stack.push(Val::B(v));
                return Ok(());
            }
            _ => {}
        }
        let mut ids = vec![];
        for v in a {
            ids.push(if v.num() == Num::F32 { v.id() } else { self.i(v)? });
        }
        let (v, trap) = numeric(&mut self.w, o, &ids);
        if let Some(t) = trap {
            self.trap(t);
        }
        self.stack.push(match (self.w.ty(v), gives) {
            (Ty::Bool, _) => Val::B(v),
            (_, Num::F32) => Val::F(v),
            _ => Val::I(v),
        });
        Ok(())
    }

    /// A read of the file's constant data. Anywhere else is a trap; the place
    /// that is read is inside whatever the address says.
    fn load(&mut self, width: Width, offset: u32) -> Read<()> {
        let a = self.pop()?;
        let a = self.i(a)?;
        let m = self.files[self.file()];
        if self.file() == 1 || m.data.is_empty() {
            return refuse(
                "reads memory, but the file has no constant data; a shader reads nothing else",
            );
        }
        let (from, words) = (m.data_at, m.data.len() as u32 / 4);
        let bytes = match width {
            Width::Word | Width::Float => 4,
            Width::Part(b, _) => b / 8,
        };
        // From the start of the data. Wrapping round makes a huge number, which fails too.
        let k = self.w.u(offset.wrapping_sub(from));
        let at = self.w.bin(Bin::IAdd, a, k);
        let last = self.w.u(words * 4 - bytes);
        let mut ok = self.w.bin(Bin::ILe, at, last);
        // An address so high that adding the offset wraps back into the data.
        if offset > 0 {
            let top = self.w.u(u32::MAX - offset);
            let fits = self.w.bin(Bin::ILe, a, top);
            ok = self.w.and(ok, fits);
        }
        let below = self.w.u(bytes - 1);
        let odd = self.w.bin(Bin::IAnd, at, below);
        let even = self.w.equals(odd, 0);
        // We read whole words, so a value may not straddle two.
        ok = self.w.and(ok, even);
        let no = self.w.not(ok);
        self.trap(no);
        let two = self.w.u(2);
        let zero = self.w.u(0);
        let word = self.w.bin(Bin::Shr, at, two);
        let word = self.w.select(ok, word, zero);
        let base = self.inputs[&In::Base];
        let place = self.w.bin(Bin::IAdd, base, word);
        let v = self.w.load(place);
        let v = match width {
            Width::Word => Val::I(v),
            Width::Float => Val::F(self.w.floats(v)),
            Width::Part(b, signed) => {
                let (three, k) = (self.w.u(3), self.w.u(3));
                let s = self.w.bin(Bin::IAnd, at, three);
                let s = self.w.bin(Bin::Shl, s, k);
                let v = self.w.bin(Bin::Shr, v, s);
                if signed {
                    Val::I(
                        numeric(&mut self.w, if b == 8 { W::Extend8 } else { W::Extend16 }, &[v]).0,
                    )
                } else {
                    let m = self.w.u((1 << b) - 1);
                    Val::I(self.w.bin(Bin::IAnd, v, m))
                }
            }
        };
        self.stack.push(v);
        Ok(())
    }

    fn constant(&mut self, v: Val, what: &str) -> Read<u32> {
        let i = self.i(v)?;
        match self.w.known(i) {
            Some(i) => Ok(i),
            None => refuse(format!(
                "{what} is worked out as it runs; which one has to be a plain constant"
            )),
        }
    }
    fn param(&mut self, i: u32, name: &str) -> Read<(u32, &'a Param)> {
        match self.params.get(i as usize) {
            Some(p) => Ok((self.layout.at[i as usize], p)),
            None => refuse(format!(
                "asks for {name}({i}), but its list has {} parameters, counted from 0",
                self.params.len()
            )),
        }
    }
    /// A word of this material's row, at a place that is known to be inside it.
    fn knob(&mut self, at: Id) -> Id {
        let base = self.inputs[&In::Base];
        let at = self.w.bin(Bin::IAdd, base, at);
        let v = self.w.load(at);
        self.w.floats(v)
    }
    /// Between two knots of `n`; `x` counts knots and may be anything.
    fn between(&mut self, start: u32, n: usize, x: Id) -> Id {
        let w = &mut self.w;
        let (zero, top) = (w.f(0.0), w.f((n - 1) as f32));
        let c = w.bin(Bin::Lt, zero, x);
        let x = w.select(c, x, zero);
        let c = w.bin(Bin::Lt, x, top);
        let x = w.select(c, x, top);
        let i = w.un(Un::ToU32, x);
        let last = w.u(n as u32 - 2);
        let c = w.bin(Bin::ILt, i, last);
        let i = w.select(c, i, last);
        let whole = w.un(Un::ToF32, i);
        let t = w.bin(Bin::Sub, x, whole);
        let (s, one) = (w.u(start), w.u(1));
        let at = w.bin(Bin::IAdd, i, s);
        let next = w.bin(Bin::IAdd, at, one);
        let (a, b) = (self.knob(at), self.knob(next));
        let w = &mut self.w;
        let d = w.bin(Bin::Sub, b, a);
        let d = w.bin(Bin::Mul, d, t);
        w.bin(Bin::Add, a, d)
    }
    fn input(&mut self, i: In, name: &str) -> Read<Id> {
        self.inputs.get(&i).copied().map_or_else(
            || {
                refuse(format!(
                    "{:?} asks for {name}, which it is not given; {}",
                    self.stage.name(),
                    hint(i)
                ))
            },
            Ok,
        )
    }
    /// The k-th of several values, where k may be worked out as it runs.
    fn pick(&mut self, k: Id, of: &[Id]) -> Id {
        if let Some(k) = self.w.known(k) {
            if let Some(&v) = of.get(k as usize) {
                return v;
            }
        }
        let end = self.w.u(of.len() as u32 - 1);
        let over = self.w.bin(Bin::ILt, end, k);
        self.trap(over);
        let mut v = of[0];
        for (j, &x) in of.iter().enumerate().skip(1) {
            let is = self.w.equals(k, j as u32);
            v = self.w.select(is, x, v);
        }
        v
    }

    fn host(&mut self, h: &Host) -> Read<()> {
        let mut a = vec![];
        for &t in h.params.iter().rev() {
            a.push(self.pop_as(t)?);
        }
        a.reverse();
        let v = match h.does {
            Does::Read(i) => self.input(i, h.name)?,
            Does::ReadAt(f, n) => {
                let k = self.i(a[0])?;
                // One that is known needs only itself.
                if let Some(k) = self.w.known(k).filter(|&k| k < n as u32) {
                    let i = self.input(f(k as u8), h.name)?;
                    self.stack.push(Val::F(i));
                    return Ok(());
                }
                let of = (0..n).map(|k| self.input(f(k), h.name)).collect::<Read<Vec<Id>>>()?;
                self.pick(k, &of)
            }
            Does::Write(to) => {
                for (&g, &v) in to.iter().zip(&a) {
                    self.give(g, v, h.name)?;
                }
                return Ok(());
            }
            Does::WriteAt(f, n) => {
                let k = self.i(a[0])?;
                match self.w.known(k) {
                    Some(k) if k < n as u32 => self.give(f(k as u8), a[1], h.name)?,
                    _ => {
                        let end = self.w.u(n as u32 - 1);
                        let over = self.w.bin(Bin::ILt, end, k);
                        self.trap(over);
                        let v = self.f(a[1])?;
                        for j in 0..n {
                            let Some(old) = self.state.get(&Var::Give(f(j))).copied() else {
                                return self.give(f(j), a[1], h.name);
                            };
                            let is = self.w.equals(k, j as u32);
                            let new = self.w.select(is, v, old.id());
                            self.set(Var::Give(f(j)), Val::F(new));
                        }
                    }
                }
                return Ok(());
            }
            Does::Param => {
                let i = self.constant(a[0], "param(i): i")?;
                let (at, p) = self.param(i, "param")?;
                if !matches!(p.kind, Kind::Number { .. }) {
                    return refuse(format!("param({i}) is {:?}, which is not a number", p.name));
                }
                let at = self.w.u(at);
                self.knob(at)
            }
            Does::Curve => {
                let i = self.constant(a[0], "curve(i, k): i")?;
                let (at, p) = self.param(i, "curve")?;
                if !matches!(p.kind, Kind::Curve { .. } | Kind::Light { .. }) {
                    return refuse(format!(
                        "curve({i}, ..) is {:?}, which is neither a curve nor a light",
                        p.name
                    ));
                }
                let k = self.i(a[1])?;
                let of =
                    (0..4).map(|k| self.input(In::Nm(k), h.name)).collect::<Read<Vec<Id>>>()?;
                let nm = self.pick(k, &of);
                let first = self.w.f(360.0);
                let x = self.w.bin(Bin::Sub, nm, first);
                self.between(at, CURVE, x)
            }
            Does::Table => {
                let i = self.constant(a[0], "table(i, x): i")?;
                let (at, p) = self.param(i, "table")?;
                if !matches!(p.kind, Kind::Table { .. }) {
                    return refuse(format!("table({i}, ..) is {:?}, which is not a table", p.name));
                }
                let (x, n) = (self.f(a[1])?, self.w.f((KNOTS - 1) as f32));
                let x = self.w.bin(Bin::Mul, x, n);
                self.between(at, KNOTS, x)
            }
        };
        self.stack.push(Val::F(v));
        Ok(())
    }
    fn give(&mut self, g: Give, v: Val, name: &str) -> Read<()> {
        let v = self.f(v)?;
        if !self.state.contains_key(&Var::Give(g)) {
            return refuse(format!(
                "{:?} calls {name}, which is not its to set",
                self.stage.name()
            ));
        }
        self.set(Var::Give(g), Val::F(v));
        Ok(())
    }
}

/// Drops what nobody reads, from the end to the start. Loops keep all they carry.
fn trim(b: &mut Block, live: &mut [bool]) {
    b.yields.iter().for_each(|&i| live[i as usize] = true);
    let mut kept = vec![];
    for mut s in std::mem::take(&mut b.stmts).into_iter().rev() {
        match &mut s {
            Stmt::Let(i, op) => {
                if !live[*i as usize] {
                    continue;
                }
                op.args().for_each(|a| live[a as usize] = true);
            }
            Stmt::If { cond, then, other, out } => {
                let keep: Vec<bool> = out.iter().map(|&o| live[o as usize]).collect();
                if !keep.contains(&true) {
                    continue;
                }
                for list in [&mut *out, &mut then.yields, &mut other.yields] {
                    let mut k = keep.iter();
                    list.retain(|_| *k.next().expect("as long as the results"));
                }
                trim(then, live);
                trim(other, live);
                live[*cond as usize] = true;
            }
            Stmt::Loop { init, body, out, .. } => {
                if !out.iter().any(|&o| live[o as usize]) {
                    continue;
                }
                trim(body, live);
                init.iter().for_each(|&i| live[i as usize] = true);
            }
            _ => {}
        }
        kept.push(s);
    }
    kept.reverse();
    b.stmts = kept;
}

fn hint(i: In) -> &'static str {
    match i {
        In::Place(_) | In::Normal(_) | In::Uv(_) | In::Width => "work it out in `surface` and hand it on with `keep`",
        In::Time => "a surface has it in `surface`, to hand on with `keep`; a shape and a lens are made ready once, for all of the scene",
        In::Nm(_) => "what a surface is and which way light goes may not depend on the wavelength, or paths of different colours would not agree about it",
        In::Out(_) | In::Into(_) => "what a surface is may not depend on where it is seen from, or light counted from the lamp and from the eye would not add up",
        In::Random(_) => "only `sample` and `ray` draw, and `ray` has only the first two",
        In::Film(_) | In::Asked(_) => "only a lens's `ray` starts on film",
        In::Way(_) => "only a `sky` is looked at that way; `glow` has `out`",
        In::Which => "only `aim` is asked for one after another",
        In::Kept(_) | In::Base => "only `eval` and `sample` come after `surface`",
    }
}

/// What a stage costs in operations: everything once, and the dearest loop body
/// for each turn the loops may take together. No ray can cost more.
pub fn price(f: &Func, turns: u32) -> u64 {
    let (once, turn) = rates(f);
    once + turn * turns as u64
}
/// What everything costs once, and what a turn of the dearest loop costs.
pub fn rates(f: &Func) -> (u64, u64) {
    fn cost(b: &Block, dearest: &mut u64) -> u64 {
        b.stmts
            .iter()
            .map(|s| match s {
                Stmt::Let(_, Op::Const(..)) => 0,
                Stmt::Let(
                    _,
                    Op::Load(..)
                    | Op::Bin(Bin::Div | Bin::IDiv | Bin::IRem, ..)
                    | Op::Un(Un::Sqrt, _),
                ) => 4,
                Stmt::Let(..) => 1,
                Stmt::If { then, other, out, .. } => {
                    1 + out.len() as u64 + cost(then, dearest) + cost(other, dearest)
                }
                Stmt::Loop { body, params, .. } => {
                    let c = 2 + params.len() as u64 + cost(body, dearest);
                    *dearest = c.max(*dearest);
                    c
                }
                _ => 0,
            })
            .sum()
    }
    let mut dearest = 0;
    let once = cost(&f.body, &mut dearest);
    (once, dearest)
}
