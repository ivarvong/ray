//! SPIR-V words from a checked program, for any Vulkan driver. Written directly,
//! with no assembler or shader compiler in between.

use crate::ir::*;
use std::collections::HashMap;

/// What the driver cannot do, and how the kernel makes up for it.
#[derive(Clone, Copy, Debug)]
pub struct Target {
    /// Fused multiply-add is rounded once. Vulkan does not promise it. When
    /// false it is built from 64-bit floats, exactly but slowly.
    pub fused: bool,
    /// Items per workgroup.
    pub group: u32,
}

#[derive(Default)]
struct Module {
    next: u32,
    types: Vec<u32>,
    code: Vec<u32>,
    notes: Vec<u32>,
    consts: HashMap<(u32, u64), u32>,
    pointers: HashMap<(u32, u32), u32>,
}

const FLOAT: u32 = 1;
const UINT: u32 = 2;
const BOOL: u32 = 3;
const VOID: u32 = 4;
const GLSL: u32 = 5;
const DOUBLE: u32 = 6;
const MAIN: u32 = 7;
const ITEM: u32 = 8;
const UVEC3: u32 = 9;
const UVEC2: u32 = 10;
const PUSH: u32 = 11;

fn text(s: &str) -> Vec<u32> {
    let mut b = s.as_bytes().to_vec();
    b.push(0);
    while b.len() % 4 != 0 {
        b.push(0);
    }
    b.chunks(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}
fn put(to: &mut Vec<u32>, op: u32, args: &[u32]) {
    to.push((args.len() as u32 + 1) << 16 | op);
    to.extend(args);
}

impl Module {
    fn id(&mut self) -> u32 {
        self.next += 1;
        self.next - 1
    }
    fn constant(&mut self, ty: u32, v: u64) -> u32 {
        if let Some(&i) = self.consts.get(&(ty, v)) {
            return i;
        }
        let i = self.id();
        match ty {
            BOOL => put(&mut self.types, if v != 0 { 41 } else { 42 }, &[BOOL, i]),
            DOUBLE => put(&mut self.types, 43, &[ty, i, v as u32, (v >> 32) as u32]),
            _ => put(&mut self.types, 43, &[ty, i, v as u32]),
        }
        self.consts.insert((ty, v), i);
        i
    }
    fn pointer(&mut self, class: u32, to: u32) -> u32 {
        if let Some(&i) = self.pointers.get(&(class, to)) {
            return i;
        }
        let i = self.id();
        put(&mut self.types, 32, &[i, class, to]);
        self.pointers.insert((class, to), i);
        i
    }
    /// An instruction with a result.
    fn op(&mut self, op: u32, ty: u32, args: &[u32]) -> u32 {
        let i = self.id();
        let mut a = vec![ty, i];
        a.extend(args);
        put(&mut self.code, op, &a);
        i
    }
    /// Float arithmetic nobody may fuse. Conversions too: Mesa drops a trip
    /// through 32 bits, and the rounding with it, unless they are marked.
    fn exact(&mut self, op: u32, ty: u32, args: &[u32]) -> u32 {
        let i = self.op(op, ty, args);
        put(&mut self.notes, 71, &[i, 42]);
        i
    }
    fn glsl(&mut self, ty: u32, which: u32, args: &[u32]) -> u32 {
        let mut a = vec![GLSL, which];
        a.extend(args);
        self.exact(12, ty, &a)
    }
}

fn ty(t: Ty) -> u32 {
    match t {
        Ty::F32 => FLOAT,
        Ty::U32 => UINT,
        Ty::Bool => BOOL,
    }
}

struct Made {
    id: u32,
    result: u32,
    parts: Vec<u32>,
}
struct Writer<'a> {
    m: Module,
    p: &'a Program,
    t: Target,
    buffers: Vec<u32>,
    made: Vec<Made>,
    wide_fma: Option<u32>,
}
struct Frame<'a> {
    f: &'a Func,
    v: Vec<u32>,
    arrays: Vec<u32>,
    /** label of the block being written */
    label: u32,
}

/// Buffers are bound in order in set 0. A push constant holds the number of
/// items, since whole workgroups run; the rest do nothing.
pub fn emit(p: &Program, t: Target) -> Vec<u32> {
    let p = &crate::passes::plain(p);
    let mut m = Module { next: 12, ..Module::default() };
    let y = &mut m.types;
    put(y, 19, &[VOID]);
    put(y, 22, &[FLOAT, 32]);
    put(y, 21, &[UINT, 32, 0]);
    put(y, 20, &[BOOL]);
    if !t.fused {
        put(y, 22, &[DOUBLE, 64]);
        put(y, 23, &[UVEC2, UINT, 2]);
    }
    put(y, 23, &[UVEC3, UINT, 3]);
    let item = m.pointer(1, UVEC3);
    put(&mut m.types, 59, &[item, ITEM, 1]);
    put(&mut m.notes, 71, &[ITEM, 11, 28]);
    let push = m.id();
    put(&mut m.types, 30, &[push, UINT]);
    put(&mut m.notes, 71, &[push, 2]);
    put(&mut m.notes, 72, &[push, 0, 35, 0]);
    let at = m.pointer(9, push);
    put(&mut m.types, 59, &[at, PUSH, 9]);
    let mut buffers = vec![];
    for (i, b) in p.buffers.iter().enumerate() {
        let (list, block, var) = (m.id(), m.id(), m.id());
        put(&mut m.types, 29, &[list, ty(b.ty)]);
        put(&mut m.types, 30, &[block, list]);
        put(&mut m.notes, 71, &[list, 6, 4]);
        put(&mut m.notes, 71, &[block, 2]);
        put(&mut m.notes, 72, &[block, 0, 35, 0]);
        if !b.output {
            put(&mut m.notes, 72, &[block, 0, 24]);
        }
        put(&mut m.notes, 71, &[var, 34, 0]);
        put(&mut m.notes, 71, &[var, 33, i as u32]);
        let pt = m.pointer(12, block);
        put(&mut m.types, 59, &[pt, var, 12]);
        buffers.push(var);
    }
    let mut w = Writer { m, p, t, buffers, made: vec![], wide_fma: None };
    for i in 0..p.funcs.len() {
        w.func(i);
    }
    let Writer { m, buffers, .. } = w;

    let mut out = vec![0x0723_0203, 0x0001_0500, 0, m.next, 0];
    // Shader; infinities, NaN and signed zeros kept; rounding to nearest.
    for c in [1u32, 4466, 4467].into_iter().chain((!t.fused).then_some(10)) {
        put(&mut out, 17, &[c]);
    }
    let mut a = vec![GLSL];
    a.extend(text("GLSL.std.450"));
    put(&mut out, 11, &a);
    put(&mut out, 14, &[0, 1]);
    let mut a = vec![5, MAIN];
    a.extend(text("main"));
    a.extend([ITEM, PUSH]);
    a.extend(&buffers);
    put(&mut out, 15, &a);
    put(&mut out, 16, &[MAIN, 17, t.group, 1, 1]);
    put(&mut out, 16, &[MAIN, 4461, 32]);
    put(&mut out, 16, &[MAIN, 4462, 32]);
    if !t.fused {
        put(&mut out, 16, &[MAIN, 4462, 64]);
    }
    out.extend(&m.notes);
    out.extend(&m.types);
    out.extend(&m.code);
    out
}

impl Writer<'_> {
    fn func(&mut self, at: usize) {
        let f = &self.p.funcs[at];
        let main = at + 1 == self.p.funcs.len();
        self.prepare_fma(&f.body);
        let parts: Vec<u32> = f.body.yields.iter().map(|&y| ty(f.types[y as usize])).collect();
        let args: Vec<u32> =
            if main { vec![] } else { f.params.iter().map(|&a| ty(f.types[a as usize])).collect() };
        let result = if main {
            VOID
        } else {
            let i = self.m.id();
            let mut a = vec![i];
            a.extend(&parts);
            put(&mut self.m.types, 30, &a);
            i
        };
        let kind = self.m.id();
        let mut a = vec![kind, result];
        a.extend(&args);
        put(&mut self.m.types, 33, &a);
        let id = if main { MAIN } else { self.m.id() };
        put(&mut self.m.code, 54, &[result, id, 0, kind]);
        let mut fr = Frame { f, v: vec![0; f.types.len()], arrays: vec![], label: 0 };
        for (&p, &t) in f.params.iter().zip(&args) {
            fr.v[p as usize] = self.m.op(55, t, &[]);
        }
        self.label(&mut fr, None);
        for (t, n) in &f.arrays {
            let n = self.m.constant(UINT, *n as u64);
            let list = self.m.id();
            put(&mut self.m.types, 28, &[list, ty(*t), n]);
            let pt = self.m.pointer(7, list);
            let var = self.m.op(59, pt, &[7]);
            fr.arrays.push(var);
        }
        if main {
            let v = self.m.op(61, UVEC3, &[ITEM]);
            let x = self.m.op(81, UINT, &[v, 0]);
            let (zero, pt) = (self.m.constant(UINT, 0), self.m.pointer(9, UINT));
            let items = self.m.op(65, pt, &[PUSH, zero]);
            let items = self.m.op(61, UINT, &[items]);
            let wanted = self.m.op(176, BOOL, &[x, items]);
            fr.v[f.params[0] as usize] = x;
            let (go, end) = (self.m.id(), self.m.id());
            put(&mut self.m.code, 247, &[end, 0]);
            put(&mut self.m.code, 250, &[wanted, go, end]);
            self.label(&mut fr, Some(go));
            self.block(&f.body, &mut fr);
            self.jump(end);
            self.label(&mut fr, Some(end));
            put(&mut self.m.code, 253, &[]);
        } else {
            self.block(&f.body, &mut fr);
            let vals: Vec<u32> = f.body.yields.iter().map(|&y| fr.v[y as usize]).collect();
            let r = self.m.op(80, result, &vals);
            put(&mut self.m.code, 254, &[r]);
        }
        put(&mut self.m.code, 56, &[]);
        self.made.push(Made { id, result, parts });
    }

    fn label(&mut self, fr: &mut Frame, id: Option<u32>) {
        let i = id.unwrap_or_else(|| self.m.id());
        put(&mut self.m.code, 248, &[i]);
        fr.label = i;
    }
    fn jump(&mut self, to: u32) {
        put(&mut self.m.code, 249, &[to]);
    }

    fn block(&mut self, b: &Block, fr: &mut Frame) {
        for s in &b.stmts {
            match s {
                Stmt::Let(i, op) => fr.v[*i as usize] = self.op(op, fr, fr.f.types[*i as usize]),
                Stmt::Store { buffer, at, value } => {
                    let b = *buffer as usize;
                    let at =
                        self.element(self.buffers[b], ty(self.p.buffers[b].ty), fr.v[*at as usize]);
                    put(&mut self.m.code, 62, &[at, fr.v[*value as usize]]);
                }
                Stmt::Put { array, at, value } => {
                    let pt = self.m.pointer(7, ty(fr.f.arrays[*array as usize].0));
                    let at = self.m.op(65, pt, &[fr.arrays[*array as usize], fr.v[*at as usize]]);
                    put(&mut self.m.code, 62, &[at, fr.v[*value as usize]]);
                }
                Stmt::If { cond, then, other, out } => {
                    let (a, b, end) = (self.m.id(), self.m.id(), self.m.id());
                    put(&mut self.m.code, 247, &[end, 0]);
                    put(&mut self.m.code, 250, &[fr.v[*cond as usize], a, b]);
                    self.label(fr, Some(a));
                    self.block(then, fr);
                    let from_a = fr.label;
                    self.jump(end);
                    self.label(fr, Some(b));
                    self.block(other, fr);
                    let from_b = fr.label;
                    self.jump(end);
                    self.label(fr, Some(end));
                    for ((&o, &x), &y) in out.iter().zip(&then.yields).zip(&other.yields) {
                        fr.v[o as usize] = self.m.op(
                            245,
                            ty(fr.f.types[o as usize]),
                            &[fr.v[x as usize], from_a, fr.v[y as usize], from_b],
                        );
                    }
                }
                Stmt::Loop { init, params, body, out } => {
                    let (head, start, turn, end) =
                        (self.m.id(), self.m.id(), self.m.id(), self.m.id());
                    let before = fr.label;
                    self.jump(head);
                    self.label(fr, Some(head));
                    // The value that comes round is not known yet; its place is filled in below.
                    let mut holes = vec![];
                    for (&p, &i) in params.iter().zip(init) {
                        fr.v[p as usize] = self.m.op(
                            245,
                            ty(fr.f.types[p as usize]),
                            &[fr.v[i as usize], before, 0, turn],
                        );
                        holes.push(self.m.code.len() - 2);
                    }
                    put(&mut self.m.code, 246, &[end, turn, 0]);
                    self.jump(start);
                    self.label(fr, Some(start));
                    self.block(body, fr);
                    self.jump(turn);
                    self.label(fr, Some(turn));
                    put(&mut self.m.code, 250, &[fr.v[body.yields[0] as usize], head, end]);
                    for (h, &y) in holes.into_iter().zip(&body.yields[1..]) {
                        self.m.code[h] = fr.v[y as usize];
                    }
                    self.label(fr, Some(end));
                    for (&o, &y) in out.iter().zip(&body.yields[1..]) {
                        fr.v[o as usize] = fr.v[y as usize];
                    }
                }
                Stmt::Turns { .. } => unreachable!("turns were made plain"),
                Stmt::Call { func, args, out } => {
                    let (id, result, parts) = {
                        let g = &self.made[*func as usize];
                        (g.id, g.result, g.parts.clone())
                    };
                    let mut a = vec![id];
                    a.extend(args.iter().map(|&x| fr.v[x as usize]));
                    let r = self.m.op(57, result, &a);
                    for (k, &o) in out.iter().enumerate() {
                        fr.v[o as usize] = self.m.op(81, parts[k], &[r, k as u32]);
                    }
                }
            }
        }
    }

    fn element(&mut self, buffer: u32, t: u32, at: u32) -> u32 {
        let (zero, pt) = (self.m.constant(UINT, 0), self.m.pointer(12, t));
        self.m.op(65, pt, &[buffer, zero, at])
    }

    fn op(&mut self, op: &Op, fr: &Frame, t: Ty) -> u32 {
        let v = |i: Id| fr.v[i as usize];
        let t = ty(t);
        match *op {
            Op::Const(_, c) => self.m.constant(t, c as u64),
            Op::Select(c, a, b) => self.m.op(169, t, &[v(c), v(a), v(b)]),
            Op::Load(b, at) => {
                let e = self.element(self.buffers[b as usize], t, v(at));
                self.m.op(61, t, &[e])
            }
            Op::Get(a, at) => {
                let pt = self.m.pointer(7, t);
                let e = self.m.op(65, pt, &[fr.arrays[a as usize], v(at)]);
                self.m.op(61, t, &[e])
            }
            Op::Fma(a, b, c) => match self.wide_fma {
                None => self.m.glsl(FLOAT, 50, &[v(a), v(b), v(c)]),
                Some(f) => self.m.op(57, FLOAT, &[f, v(a), v(b), v(c)]),
            },
            Op::Un(o, a) => {
                let a = v(a);
                let mask = |w: &mut Self, op: u32, k: u32| {
                    let (i, k) = (w.m.op(124, UINT, &[a]), w.m.constant(UINT, k as u64));
                    let i = w.m.op(op, UINT, &[i, k]);
                    w.m.op(124, FLOAT, &[i])
                };
                match o {
                    Un::Neg => mask(self, 198, 0x8000_0000),
                    Un::Abs => mask(self, 199, 0x7FFF_FFFF),
                    Un::Sqrt => self.m.glsl(FLOAT, 31, &[a]),
                    Un::Floor => self.m.glsl(FLOAT, 8, &[a]),
                    Un::Not => self.m.op(168, BOOL, &[a]),
                    Un::Flip => self.m.op(200, UINT, &[a]),
                    Un::CountOnes => self.m.op(205, UINT, &[a]),
                    Un::LeadingZeros => {
                        // FindUMsb gives the bit number, or all ones for zero: 31 - x is 32 then.
                        let (top, k) =
                            (self.m.op(12, UINT, &[GLSL, 75, a]), self.m.constant(UINT, 31));
                        self.m.op(130, UINT, &[k, top])
                    }
                    Un::ReverseBits => self.m.op(204, UINT, &[a]),
                    Un::ToF32 => self.m.op(112, FLOAT, &[a]),
                    Un::ToU32 => self.m.op(109, UINT, &[a]),
                    Un::AsF32 => self.m.op(124, FLOAT, &[a]),
                    Un::AsU32 => self.m.op(124, UINT, &[a]),
                }
            }
            Op::Bin(o, a, b) => {
                let args = [v(a), v(b)];
                let code = match o {
                    Bin::Add => 129,
                    Bin::Sub => 131,
                    Bin::Mul => 133,
                    Bin::Div => 136,
                    Bin::IAdd => 128,
                    Bin::ISub => 130,
                    Bin::IMul => 132,
                    Bin::IDiv => 134,
                    Bin::IRem => 137,
                    Bin::IAnd => 199,
                    Bin::IOr => 197,
                    Bin::IXor => 198,
                    Bin::Shl => 196,
                    Bin::Shr => 194,
                    Bin::Lt => 184,
                    Bin::Le => 188,
                    Bin::Eq => 180,
                    Bin::ILt => 176,
                    Bin::ILe => 178,
                    Bin::IEq => 170,
                    Bin::And => 167,
                    Bin::Or => 166,
                    Bin::IMulHigh => {
                        let pair = self.pair();
                        let r = self.m.op(151, pair, &args);
                        return self.m.op(81, UINT, &[r, 1]);
                    }
                };
                if matches!(o, Bin::Add | Bin::Sub | Bin::Mul | Bin::Div) {
                    self.m.exact(code, t, &args)
                } else {
                    self.m.op(code, t, &args)
                }
            }
        }
    }

    /// struct { uint low, high; }, what a full multiply returns.
    fn pair(&mut self) -> u32 {
        if let Some(&i) = self.m.consts.get(&(u32::MAX, 0)) {
            return i;
        }
        let i = self.m.id();
        put(&mut self.m.types, 30, &[i, UINT, UINT]);
        self.m.consts.insert((u32::MAX, 0), i);
        i
    }

    /// a·b is exact in 64 bits, but adding c rounds there and again to 32. If
    /// the first rounding lost anything, forcing the last bit to one ("round to
    /// odd", Boldo & Melquiond 2008) makes the second come out right.
    fn prepare_fma(&mut self, b: &Block) {
        let mut any = false;
        b.each(&mut |s| any |= matches!(s, Stmt::Let(_, Op::Fma(..))));
        if !any || self.t.fused || self.wide_fma.is_some() {
            return;
        }
        let kind = self.m.id();
        put(&mut self.m.types, 33, &[kind, FLOAT, FLOAT, FLOAT, FLOAT]);
        let id = self.m.id();
        put(&mut self.m.code, 54, &[FLOAT, id, 0, kind]);
        let args: Vec<u32> = (0..3).map(|_| self.m.op(55, FLOAT, &[])).collect();
        let label = self.m.id();
        put(&mut self.m.code, 248, &[label]);
        let m = &mut self.m;
        let [a, b, c] = [0, 1, 2].map(|i| m.exact(115, DOUBLE, &[args[i]]));
        let ab = m.exact(133, DOUBLE, &[a, b]);
        let sum = m.exact(129, DOUBLE, &[ab, c]);
        // What the sum lost (Knuth's two-sum).
        let bb = m.exact(131, DOUBLE, &[sum, ab]);
        let aa = m.exact(131, DOUBLE, &[sum, bb]);
        let (da, db) = (m.exact(131, DOUBLE, &[ab, aa]), m.exact(131, DOUBLE, &[c, bb]));
        let lost = m.exact(129, DOUBLE, &[da, db]);
        let (zero, one) = (m.constant(DOUBLE, 0), m.constant(UINT, 1));
        let nil = m.constant(UINT, 0);
        let words = m.op(124, UVEC2, &[sum]);
        let (low, high) = (m.op(81, UINT, &[words, 0]), m.op(81, UINT, &[words, 1]));
        let bit = m.op(199, UINT, &[low, one]);
        let even = m.op(170, BOOL, &[bit, nil]);
        // Ordered, so an infinite sum with a NaN remainder is left alone.
        let inexact = m.op(182, BOOL, &[lost, zero]);
        let fix = m.op(167, BOOL, &[even, inexact]);
        // One step towards or away from zero, whichever side the true sum is on.
        let up = m.op(186, BOOL, &[lost, zero]);
        let positive = m.op(186, BOOL, &[sum, zero]);
        let away = m.op(164, BOOL, &[up, positive]);
        let more = m.op(128, UINT, &[low, one]);
        let less = m.op(130, UINT, &[low, one]);
        let borrow = m.op(170, BOOL, &[low, nil]);
        let under = m.op(130, UINT, &[high, one]);
        let high_less = m.op(169, UINT, &[borrow, under, high]);
        let new_low = m.op(169, UINT, &[away, more, less]);
        let new_high = m.op(169, UINT, &[away, high, high_less]);
        let fixed = m.op(80, UVEC2, &[new_low, new_high]);
        let fixed = m.op(124, DOUBLE, &[fixed]);
        let best = m.op(169, DOUBLE, &[fix, fixed, sum]);
        let r = m.exact(115, FLOAT, &[best]);
        put(&mut m.code, 254, &[r]);
        put(&mut m.code, 56, &[]);
        self.wide_fma = Some(id);
    }
}
