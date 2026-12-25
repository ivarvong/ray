//! The definition of what a program means. Slow, plain, and strict: where a GPU
//! would give an unspecified result, this stops with an error instead.
//!
//! Floats are IEEE 754 binary32, each operation rounded once to nearest even.
//! Chips differ in one respect that Metal gives no control over: whether tiny
//! (subnormal) numbers survive. `Tiny` says which; `tiny_matters` tells whether
//! a program's answers depend on it.

use crate::ir::*;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tiny {
    Keep,
    /** Subnormal operands and results of arithmetic become zero, sign kept. */
    Flush,
}

#[derive(Clone, Copy)]
struct Step {
    code: Code,
    d: u32,
    a: u32,
    b: u32,
    c: u32,
}

#[derive(Clone, Copy, Debug)]
enum Code {
    Const,
    Un(Un),
    Bin(Bin),
    Fma,
    Select,
    Load,
    Get,
    Store,
    Put,
    Move,
    Jump,
    /** to b when a is false */
    Unless,
    /** to b when a is true */
    When,
    Call,
    Return,
}

struct Routine {
    steps: Vec<Step>,
    regs: usize,
    arrays: Vec<(usize, usize)>,
    slots: usize,
    lists: Vec<u32>,
    params: Vec<u32>,
    results: Vec<u32>,
}

/// A checked program, ready to run.
pub struct Interpreter {
    routines: Vec<Routine>,
    names: Vec<String>,
    buffers: Vec<Buffer>,
    tiny: Tiny,
}

impl Interpreter {
    pub fn new(p: &Program, tiny: Tiny) -> Result<Interpreter, String> {
        crate::check(p)?;
        let p = &crate::passes::plain(p);
        Ok(Interpreter {
            routines: p.funcs.iter().map(lower).collect(),
            names: p.funcs.iter().map(|f| f.name.clone()).collect(),
            buffers: p.buffers.clone(),
            tiny,
        })
    }

    /// Runs items 0..`items`. `buffers` holds inputs, and outputs of the wanted
    /// size, in the program's order. No word may be written twice.
    pub fn run(&self, buffers: &mut [Vec<u32>], items: u32) -> Result<(), String> {
        assert_eq!(buffers.len(), self.buffers.len(), "one vector per buffer");
        let next = AtomicUsize::new(0);
        const CHUNK: usize = 16;
        let shared: &[Vec<u32>] = buffers;
        let n = std::thread::available_parallelism().map_or(1, |n| n.get());
        let parts: Vec<Result<Vec<(u32, u32, u32)>, String>> = std::thread::scope(|scope| {
            let all: Vec<_> = (0..n)
                .map(|_| {
                    scope.spawn(|| {
                        let mut m = Machine {
                            it: self,
                            input: shared,
                            regs: vec![0; 1 << 12],
                            local: vec![None; 1 << 8],
                            out: vec![],
                        };
                        loop {
                            let start = next.fetch_add(CHUNK, Ordering::Relaxed);
                            if start >= items as usize {
                                return Ok(m.out);
                            }
                            for item in start..(start + CHUNK).min(items as usize) {
                                let entry = self.routines.len() - 1;
                                m.regs[self.routines[entry].params[0] as usize] = item as u32;
                                m.run(entry, 0, 0).map_err(|e| {
                                    next.store(usize::MAX / 2, Ordering::Relaxed);
                                    format!("item {item}: {e}")
                                })?;
                            }
                        }
                    })
                })
                .collect();
            all.into_iter().map(|t| t.join().expect("the interpreter does not panic")).collect()
        });
        let mut written: Vec<Vec<bool>> = self
            .buffers
            .iter()
            .zip(buffers.iter())
            .map(|(b, v)| vec![false; if b.output { v.len() } else { 0 }])
            .collect();
        for part in parts {
            for (b, at, v) in part? {
                if std::mem::replace(&mut written[b as usize][at as usize], true) {
                    return Err(format!(
                        "{}[{at}] is written twice",
                        self.buffers[b as usize].name
                    ));
                }
                buffers[b as usize][at as usize] = v;
            }
        }
        Ok(())
    }
}

struct Machine<'a> {
    it: &'a Interpreter,
    input: &'a [Vec<u32>],
    regs: Vec<u32>,
    local: Vec<Option<u32>>,
    out: Vec<(u32, u32, u32)>,
}

impl Machine<'_> {
    fn run(&mut self, which: usize, base: usize, locals: usize) -> Result<(), String> {
        let r = &self.it.routines[which];
        let fail = |m: String| Err(format!("in {}: {m}", self.it.names[which]));
        if self.regs.len() < base + r.regs {
            self.regs.resize(base + r.regs + 1024, 0);
        }
        if self.local.len() < locals + r.slots {
            self.local.resize(locals + r.slots, None);
        }
        self.local[locals..locals + r.slots].fill(None);
        let tiny = self.it.tiny;
        let mut pc = 0;
        loop {
            let s = r.steps[pc];
            pc += 1;
            macro_rules! reg {
                ($i:expr) => {
                    self.regs[base + $i as usize]
                };
            }
            match s.code {
                Code::Const => reg!(s.d) = s.a,
                Code::Un(o) => {
                    reg!(s.d) = match un(o, reg!(s.a), tiny) {
                        Ok(v) => v,
                        Err(m) => return fail(m),
                    }
                }
                Code::Bin(o) => {
                    reg!(s.d) = match bin(o, reg!(s.a), reg!(s.b), tiny) {
                        Ok(v) => v,
                        Err(m) => return fail(m),
                    }
                }
                Code::Fma => reg!(s.d) = fma(reg!(s.a), reg!(s.b), reg!(s.c), tiny),
                Code::Select => reg!(s.d) = if reg!(s.a) != 0 { reg!(s.b) } else { reg!(s.c) },
                Code::Load => {
                    let (b, at) = (&self.input[s.b as usize], reg!(s.a));
                    let Some(&v) = b.get(at as usize) else {
                        return fail(format!(
                            "reads {}[{at}], which has {} words",
                            self.it.buffers[s.b as usize].name,
                            b.len()
                        ));
                    };
                    reg!(s.d) = v;
                }
                Code::Store => {
                    let (at, v, b) = (reg!(s.a), reg!(s.c), &self.it.buffers[s.b as usize]);
                    if at as usize >= self.input[s.b as usize].len() {
                        return fail(format!(
                            "writes {}[{at}], which has {} words",
                            b.name,
                            self.input[s.b as usize].len()
                        ));
                    }
                    self.out.push((s.b, at, v));
                }
                Code::Get | Code::Put => {
                    let ((start, len), at) = (r.arrays[s.b as usize], reg!(s.a) as usize);
                    if at >= len {
                        return fail(format!(
                            "local array {} has {len} slots, not {}",
                            s.b,
                            at + 1
                        ));
                    }
                    if let Code::Put = s.code {
                        self.local[locals + start + at] = Some(reg!(s.c));
                    } else if let Some(v) = self.local[locals + start + at] {
                        reg!(s.d) = v;
                    } else {
                        return fail(format!(
                            "slot {at} of local array {} is read before it is written",
                            s.b
                        ));
                    }
                }
                Code::Move => reg!(s.d) = reg!(s.a),
                Code::Jump => pc = s.b as usize,
                Code::Unless => {
                    if reg!(s.a) == 0 {
                        pc = s.b as usize
                    }
                }
                Code::When => {
                    if reg!(s.a) != 0 {
                        pc = s.b as usize
                    }
                }
                Code::Call => {
                    let f = &self.it.routines[s.a as usize];
                    let inner = base + r.regs;
                    if self.regs.len() < inner + f.regs {
                        self.regs.resize(inner + f.regs + 1024, 0);
                    }
                    let list = s.b as usize;
                    for (k, &p) in f.params.iter().enumerate() {
                        self.regs[inner + p as usize] =
                            self.regs[base + r.lists[list + k] as usize];
                    }
                    self.run(s.a as usize, inner, locals + r.slots)?;
                    let list = list + f.params.len();
                    for (k, &v) in f.results.iter().enumerate() {
                        self.regs[base + r.lists[list + k] as usize] =
                            self.regs[inner + v as usize];
                    }
                }
                Code::Return => return Ok(()),
            }
        }
    }
}

fn lower(f: &Func) -> Routine {
    let mut arrays = vec![];
    let mut slots = 0;
    for a in &f.arrays {
        arrays.push((slots, a.1 as usize));
        slots += a.1 as usize;
    }
    let mut r = Routine {
        steps: vec![],
        regs: f.types.len(),
        arrays,
        slots,
        lists: vec![],
        params: f.params.clone(),
        results: f.body.yields.clone(),
    };
    flatten(&f.body, &mut r);
    r.push(Code::Return, 0, 0, 0, 0);
    r
}

impl Routine {
    fn push(&mut self, code: Code, d: u32, a: u32, b: u32, c: u32) -> usize {
        self.steps.push(Step { code, d, a, b, c });
        self.steps.len() - 1
    }
    /// All at once, as if every source were read before any target is written.
    fn moves(&mut self, from: &[Id], to: &[Id]) {
        let clash = (0..to.len()).any(|i| from[i + 1..].contains(&to[i]));
        if !clash {
            for (&a, &d) in from.iter().zip(to) {
                if a != d {
                    self.push(Code::Move, d, a, 0, 0);
                }
            }
            return;
        }
        let spare = self.regs as u32;
        self.regs += from.len();
        for (i, &a) in from.iter().enumerate() {
            self.push(Code::Move, spare + i as u32, a, 0, 0);
        }
        for (i, &d) in to.iter().enumerate() {
            self.push(Code::Move, d, spare + i as u32, 0, 0);
        }
    }
}

fn flatten(b: &Block, r: &mut Routine) {
    for s in &b.stmts {
        match s {
            Stmt::Let(d, op) => {
                match *op {
                    Op::Const(_, v) => r.push(Code::Const, *d, v, 0, 0),
                    Op::Un(o, a) => r.push(Code::Un(o), *d, a, 0, 0),
                    Op::Bin(o, a, b) => r.push(Code::Bin(o), *d, a, b, 0),
                    Op::Fma(a, b, c) => r.push(Code::Fma, *d, a, b, c),
                    Op::Select(a, b, c) => r.push(Code::Select, *d, a, b, c),
                    Op::Load(b, at) => r.push(Code::Load, *d, at, b, 0),
                    Op::Get(b, at) => r.push(Code::Get, *d, at, b, 0),
                };
            }
            Stmt::Store { buffer, at, value } => {
                r.push(Code::Store, 0, *at, *buffer, *value);
            }
            Stmt::Put { array, at, value } => {
                r.push(Code::Put, 0, *at, *array, *value);
            }
            Stmt::If { cond, then, other, out } => {
                let skip = r.push(Code::Unless, 0, *cond, 0, 0);
                flatten(then, r);
                r.moves(&then.yields, out);
                let end = r.push(Code::Jump, 0, 0, 0, 0);
                r.steps[skip].b = r.steps.len() as u32;
                flatten(other, r);
                r.moves(&other.yields, out);
                r.steps[end].b = r.steps.len() as u32;
            }
            Stmt::Loop { init, params, body, out } => {
                r.moves(init, params);
                let top = r.steps.len() as u32;
                flatten(body, r);
                // The condition may itself be a param about to change.
                let go = r.regs as u32;
                r.regs += 1;
                r.push(Code::Move, go, body.yields[0], 0, 0);
                r.moves(&body.yields[1..], params);
                r.push(Code::When, 0, go, top, 0);
                r.moves(params, out);
            }
            Stmt::Turns { .. } => unreachable!("turns were made plain"),
            Stmt::Call { func, args, out } => {
                let list = r.lists.len() as u32;
                r.lists.extend(args.iter().chain(out));
                r.push(Code::Call, 0, *func, list, 0);
            }
        }
    }
}

fn small(bits: u32) -> bool {
    bits & 0x7F80_0000 == 0 && bits & 0x007F_FFFF != 0
}
#[inline(always)]
fn enter(bits: u32, t: Tiny) -> f32 {
    f32::from_bits(if t == Tiny::Flush && small(bits) { bits & 0x8000_0000 } else { bits })
}
#[inline(always)]
fn leave(v: f32, t: Tiny) -> u32 {
    let b = v.to_bits();
    if t == Tiny::Flush && small(b) {
        b & 0x8000_0000
    } else {
        b
    }
}

pub fn fma(a: u32, b: u32, c: u32, t: Tiny) -> u32 {
    leave(enter(a, t).mul_add(enter(b, t), enter(c, t)), t)
}

pub fn un(o: Un, a: u32, t: Tiny) -> Result<u32, String> {
    let f = |g: fn(f32) -> f32| leave(g(enter(a, t)), t);
    Ok(match o {
        // Sign changes move bits and nothing else.
        Un::Neg => a ^ 0x8000_0000,
        Un::Abs => a & 0x7FFF_FFFF,
        Un::Sqrt => f(f32::sqrt),
        Un::Floor => f(f32::floor),
        Un::Not => a ^ 1,
        Un::Flip => !a,
        Un::CountOnes => a.count_ones(),
        Un::LeadingZeros => a.leading_zeros(),
        Un::ReverseBits => a.reverse_bits(),
        Un::ToF32 => {
            if a > 1 << 24 {
                return Err(format!("{a} may not fit a float exactly"));
            }
            (a as f32).to_bits()
        }
        Un::ToU32 => {
            let v = f32::from_bits(a);
            if !(v > -1.0 && v < 4294967296.0) {
                return Err(format!("{v} has no integer"));
            }
            v as u32
        }
        Un::AsF32 | Un::AsU32 => a,
    })
}

pub fn bin(o: Bin, a: u32, b: u32, t: Tiny) -> Result<u32, String> {
    let (x, y) = (enter(a, t), enter(b, t));
    let zero = |what| Err(format!("{what} by zero"));
    Ok(match o {
        Bin::Add => leave(x + y, t),
        Bin::Sub => leave(x - y, t),
        Bin::Mul => leave(x * y, t),
        Bin::Div => leave(x / y, t),
        Bin::IAdd => a.wrapping_add(b),
        Bin::ISub => a.wrapping_sub(b),
        Bin::IMul => a.wrapping_mul(b),
        Bin::IMulHigh => ((a as u64 * b as u64) >> 32) as u32,
        Bin::IDiv => {
            if b == 0 {
                return zero("division");
            } else {
                a / b
            }
        }
        Bin::IRem => {
            if b == 0 {
                return zero("remainder");
            } else {
                a % b
            }
        }
        Bin::IAnd | Bin::And => a & b,
        Bin::IOr | Bin::Or => a | b,
        Bin::IXor => a ^ b,
        Bin::Shl | Bin::Shr if b > 31 => return Err(format!("shift by {b}")),
        Bin::Shl => a << b,
        Bin::Shr => a >> b,
        Bin::Lt => (x < y) as u32,
        Bin::Le => (x <= y) as u32,
        Bin::Eq => (x == y) as u32,
        Bin::ILt => (a < b) as u32,
        Bin::ILe => (a <= b) as u32,
        Bin::IEq => (a == b) as u32,
    })
}

/// Words that agree: equal bits, or both not a number.
pub fn same(ty: Ty, a: u32, b: u32) -> bool {
    a == b || ty == Ty::F32 && f32::from_bits(a).is_nan() && f32::from_bits(b).is_nan()
}
