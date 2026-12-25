//! Writes straight-line kernel code: folds constants, never works anything out
//! twice in sight of the first time, and knows how large integers can get.
//! Every operation made here is safe on any bits, on or off a path, because
//! the interpreter stops where a chip would be free to do as it likes.

use kernel::interpret::{bin, un, Tiny::*};
use kernel::ir::{Bin, Id, Op, Stmt, Ty, Un};
use std::collections::HashMap;

#[derive(Default)]
pub struct Scope {
    pub stmts: Vec<Stmt>,
    seen: HashMap<Op, Id>,
}

/// Steps written in all, thrown away or not: what translating may cost.
const WORK: usize = 200_000;

#[derive(Default)]
pub struct Weave {
    pub types: Vec<Ty>,
    scopes: Vec<Scope>,
    consts: HashMap<Id, u32>,
    made: HashMap<Id, Op>,
    pub work: usize,
}

impl Weave {
    pub fn fresh(&mut self, t: Ty) -> Id {
        self.types.push(t);
        self.types.len() as Id - 1
    }
    pub fn ty(&self, i: Id) -> Ty {
        self.types[i as usize]
    }
    pub fn push(&mut self, s: Stmt) {
        self.work += 1;
        self.scopes.last_mut().expect("a scope is open").stmts.push(s);
    }
    pub fn open(&mut self) {
        self.scopes.push(Scope::default());
    }
    pub fn close(&mut self) -> Scope {
        self.scopes.pop().expect("a scope is open")
    }
    pub fn reopen(&mut self, s: Scope) {
        self.scopes.push(s);
    }
    pub fn depth(&self) -> usize {
        self.scopes.len()
    }
    pub fn spent(&self) -> bool {
        self.work > WORK
    }
    /// Puts what a closed scope held where we are now.
    pub fn splice(&mut self, s: Scope) {
        let here = self.scopes.last_mut().expect("a scope is open");
        here.stmts.extend(s.stmts);
        for (o, i) in s.seen {
            here.seen.entry(o).or_insert(i);
        }
    }
    pub fn known(&self, i: Id) -> Option<u32> {
        self.consts.get(&i).copied()
    }
    fn is(&self, i: Id, v: u32) -> bool {
        self.known(i) == Some(v)
    }

    pub fn emit(&mut self, op: Op) -> Id {
        let op = match op {
            // One order for operands that commute, so repeats are recognised.
            Op::Bin(
                o @ (Bin::Add
                | Bin::Mul
                | Bin::Eq
                | Bin::IAdd
                | Bin::IMul
                | Bin::IAnd
                | Bin::IOr
                | Bin::IXor
                | Bin::IEq
                | Bin::And
                | Bin::Or),
                a,
                b,
            ) if a > b => Op::Bin(o, b, a),
            _ => op,
        };
        if let Some(i) = self.simple(op) {
            return i;
        }
        let op = self.fold(op).map_or(op, |(t, v)| Op::Const(t, v));
        if let Some(&i) = self.scopes.iter().rev().find_map(|s| s.seen.get(&op)) {
            return i;
        }
        let t = match op {
            Op::Const(t, _) => t,
            Op::Un(o, _) => o.ty().1,
            Op::Bin(o, ..) => o.ty().1,
            Op::Fma(..) => Ty::F32,
            Op::Select(_, a, _) => self.ty(a),
            Op::Load(..) => Ty::U32,
            Op::Get(..) => unreachable!("shaders have no arrays"),
        };
        let id = self.fresh(t);
        if let Op::Const(_, v) = op {
            self.consts.insert(id, v);
        }
        self.made.insert(id, op);
        self.push(Stmt::Let(id, op));
        self.scopes.last_mut().expect("a scope is open").seen.insert(op, id);
        id
    }
    /// Identities of integers and logic. Floats keep every step they were given.
    fn simple(&self, op: Op) -> Option<Id> {
        use Bin::*;
        match op {
            Op::Bin(IAdd | IOr | IXor, a, b) if self.is(a, 0) => Some(b),
            Op::Bin(IAdd | IOr | IXor | ISub | Shl | Shr, a, b) if self.is(b, 0) => Some(a),
            Op::Bin(IMul, a, b) if self.is(a, 1) => Some(b),
            Op::Bin(IMul | IDiv, a, b) if self.is(b, 1) => Some(a),
            Op::Bin(And, a, b) if self.is(a, 1) || a == b => Some(b),
            Op::Bin(And, a, b) if self.is(b, 1) || self.is(a, 0) => Some(a),
            Op::Bin(And, _, b) if self.is(b, 0) => Some(b),
            Op::Bin(Or, a, b) if self.is(a, 0) || a == b => Some(b),
            Op::Bin(Or, a, b) if self.is(b, 0) || self.is(a, 1) => Some(a),
            Op::Bin(Or, _, b) if self.is(b, 1) => Some(b),
            Op::Bin(IAnd, a, b) => match (self.known(a), self.known(b)) {
                // A mask that keeps all the value can hold.
                (Some(m), _) if (m & m.wrapping_add(1)) == 0 && self.most(b) <= m => Some(b),
                (_, Some(m)) if (m & m.wrapping_add(1)) == 0 && self.most(a) <= m => Some(a),
                _ => None,
            },
            Op::Un(Un::Not, a) => match self.made.get(&a) {
                Some(Op::Un(Un::Not, b)) => Some(*b),
                _ => None,
            },
            Op::Un(Un::AsF32, a) => match self.made.get(&a) {
                Some(Op::Un(Un::AsU32, b)) => Some(*b),
                _ => None,
            },
            Op::Un(Un::AsU32, a) => match self.made.get(&a) {
                Some(Op::Un(Un::AsF32, b)) => Some(*b),
                _ => None,
            },
            Op::Select(_, a, b) if a == b => Some(a),
            Op::Select(c, a, b) => self.known(c).map(|c| if c != 0 { a } else { b }),
            _ => None,
        }
    }
    /// Works an operation out now where both kinds of chip agree about it.
    fn fold(&self, op: Op) -> Option<(Ty, u32)> {
        let agree =
            |a: Result<u32, String>, b: Result<u32, String>| a.ok().filter(|v| b.as_ref() == Ok(v));
        let (t, v) = match op {
            Op::Un(o, a) => {
                let a = self.known(a)?;
                (o.ty().1, agree(un(o, a, Keep), un(o, a, Flush))?)
            }
            Op::Bin(o, a, b) => {
                let (a, b) = (self.known(a)?, self.known(b)?);
                (o.ty().1, agree(bin(o, a, b, Keep), bin(o, a, b, Flush))?)
            }
            _ => return None,
        };
        (t != Ty::F32 || !f32::from_bits(v).is_nan()).then_some((t, v))
    }
    /// The largest an integer can be, from how it was made.
    pub fn most(&self, i: Id) -> u32 {
        self.most_(i, 6)
    }
    fn most_(&self, i: Id, depth: u32) -> u32 {
        if let Some(v) = self.known(i) {
            return v;
        }
        if depth == 0 {
            return u32::MAX;
        }
        let m = |i| self.most_(i, depth - 1);
        match self.made.get(&i) {
            Some(Op::Bin(Bin::IAnd, a, b)) => m(*a).min(m(*b)),
            Some(Op::Bin(Bin::Shr, a, b)) => self.known(*b).map_or(m(*a), |s| m(*a) >> s),
            Some(Op::Bin(Bin::IRem, _, b)) => self.known(*b).map_or(u32::MAX, |b| b.max(1) - 1),
            Some(Op::Bin(Bin::IDiv, a, _)) => m(*a),
            Some(Op::Select(_, a, b)) => m(*a).max(m(*b)),
            Some(Op::Un(Un::CountOnes | Un::LeadingZeros, _)) => 32,
            _ => u32::MAX,
        }
    }

    // Short names for what `lower` writes all the time.
    pub fn u(&mut self, v: u32) -> Id {
        self.emit(Op::Const(Ty::U32, v))
    }
    pub fn f(&mut self, v: f32) -> Id {
        self.emit(Op::Const(Ty::F32, v.to_bits()))
    }
    pub fn b(&mut self, v: bool) -> Id {
        self.emit(Op::Const(Ty::Bool, v as u32))
    }
    pub fn un(&mut self, o: Un, a: Id) -> Id {
        self.emit(Op::Un(o, a))
    }
    pub fn bin(&mut self, o: Bin, a: Id, b: Id) -> Id {
        self.emit(Op::Bin(o, a, b))
    }
    pub fn select(&mut self, c: Id, a: Id, b: Id) -> Id {
        self.emit(Op::Select(c, a, b))
    }
    pub fn not(&mut self, a: Id) -> Id {
        self.un(Un::Not, a)
    }
    pub fn and(&mut self, a: Id, b: Id) -> Id {
        self.bin(Bin::And, a, b)
    }
    pub fn or(&mut self, a: Id, b: Id) -> Id {
        self.bin(Bin::Or, a, b)
    }
    pub fn load(&mut self, at: Id) -> Id {
        self.emit(Op::Load(0, at))
    }
    /// `a` is the constant `v`; sees through a choice between two constants.
    pub fn equals(&mut self, a: Id, v: u32) -> Id {
        if let Some(&Op::Select(c, x, y)) = self.made.get(&a) {
            if let (Some(x), Some(y)) = (self.known(x), self.known(y)) {
                return match (x == v, y == v) {
                    (true, true) => self.b(true),
                    (false, false) => self.b(false),
                    (true, false) => c,
                    (false, true) => self.not(c),
                };
            }
        }
        let v = self.u(v);
        self.bin(Bin::IEq, a, v)
    }
    /// The bits of a float. Which bits "not a number" has differs from chip to
    /// chip, so all of them become one.
    pub fn bits(&mut self, a: Id) -> Id {
        let raw = self.un(Un::AsU32, a);
        // Bits that only passed for a float are still the same.
        if self.known(raw).is_some() || matches!(self.made.get(&a), Some(Op::Un(Un::AsF32, _))) {
            return raw;
        }
        let (is, one) = (self.bin(Bin::Eq, a, a), self.u(0x7FC0_0000));
        self.select(is, raw, one)
    }
    pub fn floats(&mut self, a: Id) -> Id {
        self.un(Un::AsF32, a)
    }
}

/// Every numeric instruction of Wasm, in kernel operations, with the bits that
/// Wasm's definition gives. The second result says where Wasm would trap.
pub fn numeric(w: &mut Weave, o: crate::wasm::Op, a: &[Id]) -> (Id, Option<Id>) {
    use crate::wasm::Op as W;
    let x = a[0];
    let y = a.get(1).copied().unwrap_or(x);
    const TOP: u32 = 0x8000_0000;
    // Both flipped or neither.
    let pair = |w: &mut Weave, x: Id, y: Id| {
        if w.most(x) < TOP && w.most(y) < TOP {
            (x, y)
        } else {
            let t = w.u(TOP);
            (w.bin(Bin::IXor, x, t), w.bin(Bin::IXor, y, t))
        }
    };
    let count = |w: &mut Weave, y: Id| {
        let m = w.u(31);
        w.bin(Bin::IAnd, y, m)
    };
    let size = |w: &mut Weave, x: Id| {
        if w.most(x) < TOP {
            return x;
        }
        let t = w.u(TOP);
        let z = w.u(0);
        let neg = w.bin(Bin::ILe, t, x);
        let m = w.bin(Bin::ISub, z, x);
        w.select(neg, m, x)
    };
    let below = |w: &mut Weave, x: Id| {
        let t = w.u(TOP);
        w.bin(Bin::ILe, t, x)
    };
    let negate = |w: &mut Weave, c: Id, v: Id| {
        let z = w.u(0);
        let m = w.bin(Bin::ISub, z, v);
        w.select(c, m, v)
    };
    let ceil = |w: &mut Weave, x: Id| {
        let n = w.un(Un::Neg, x);
        let f = w.un(Un::Floor, n);
        w.un(Un::Neg, f)
    };
    let convert = |w: &mut Weave, x: Id| {
        if w.most(x) <= 1 << 24 {
            return w.un(Un::ToF32, x);
        }
        // Both halves are exact, and so is the high one's product: one rounding, at the end.
        let (s, m) = (w.u(16), w.u(0xFFFF));
        let (hi, lo) = (w.bin(Bin::Shr, x, s), w.bin(Bin::IAnd, x, m));
        let (hi, lo, k) = (w.un(Un::ToF32, hi), w.un(Un::ToF32, lo), w.f(65536.0));
        let hi = w.bin(Bin::Mul, hi, k);
        w.bin(Bin::Add, hi, lo)
    };
    // Whole numbers from floats, and whether they fit.
    let whole = |w: &mut Weave, x: Id| {
        let (lo, hi) = (w.f(-1.0), w.f(4294967296.0));
        let (a, b) = (w.bin(Bin::Lt, lo, x), w.bin(Bin::Lt, x, hi));
        let ok = w.and(a, b);
        let z = w.f(0.0);
        let safe = w.select(ok, x, z);
        (w.un(Un::ToU32, safe), ok)
    };
    let whole_signed = |w: &mut Weave, x: Id| {
        let (lo, hi, z) = (w.f(-2147483648.0), w.f(2147483648.0), w.f(0.0));
        let (a, b) = (w.bin(Bin::Le, lo, x), w.bin(Bin::Lt, x, hi));
        let ok = w.and(a, b);
        let safe = w.select(ok, x, z);
        let (neg, size) = (w.bin(Bin::Lt, x, z), w.un(Un::Abs, safe));
        let v = w.un(Un::ToU32, size);
        (negate(w, neg, v), ok)
    };
    let less = |w: &mut Weave, x: Id, y: Id, o: Bin| w.bin(o, x, y);
    let least = |w: &mut Weave, x: Id, y: Id, min: bool| {
        let (a, b) = if min {
            (w.bin(Bin::Lt, x, y), w.bin(Bin::Lt, y, x))
        } else {
            (w.bin(Bin::Lt, y, x), w.bin(Bin::Lt, x, y))
        };
        let sum = w.bin(Bin::Add, x, y);
        // Equal ones differ at most in the sign of zero.
        let plain = [x, y].iter().any(|&i| w.known(i).is_some_and(|v| v & 0x7FFF_FFFF != 0));
        let same = if plain {
            x
        } else {
            let (p, q) = (w.un(Un::AsU32, x), w.un(Un::AsU32, y));
            let r = w.bin(if min { Bin::IOr } else { Bin::IAnd }, p, q);
            w.floats(r)
        };
        let e = w.bin(Bin::Eq, x, y);
        let r = w.select(e, same, sum);
        let r = w.select(b, y, r);
        w.select(a, x, r)
    };
    let quiet = |i: Id| (i, None);
    match o {
        W::IEqz => {
            let z = w.u(0);
            quiet(w.bin(Bin::IEq, x, z))
        }
        W::IEq => quiet(w.bin(Bin::IEq, x, y)),
        W::INe => {
            let e = w.bin(Bin::IEq, x, y);
            quiet(w.not(e))
        }
        W::ILtU => quiet(less(w, x, y, Bin::ILt)),
        W::IGtU => quiet(less(w, y, x, Bin::ILt)),
        W::ILeU => quiet(less(w, x, y, Bin::ILe)),
        W::IGeU => quiet(less(w, y, x, Bin::ILe)),
        W::ILtS => {
            let (x, y) = pair(w, x, y);
            quiet(less(w, x, y, Bin::ILt))
        }
        W::IGtS => {
            let (x, y) = pair(w, x, y);
            quiet(less(w, y, x, Bin::ILt))
        }
        W::ILeS => {
            let (x, y) = pair(w, x, y);
            quiet(less(w, x, y, Bin::ILe))
        }
        W::IGeS => {
            let (x, y) = pair(w, x, y);
            quiet(less(w, y, x, Bin::ILe))
        }
        W::FEq => quiet(w.bin(Bin::Eq, x, y)),
        W::FNe => {
            let e = w.bin(Bin::Eq, x, y);
            quiet(w.not(e))
        }
        W::FLt => quiet(less(w, x, y, Bin::Lt)),
        W::FGt => quiet(less(w, y, x, Bin::Lt)),
        W::FLe => quiet(less(w, x, y, Bin::Le)),
        W::FGe => quiet(less(w, y, x, Bin::Le)),
        W::IClz => quiet(w.un(Un::LeadingZeros, x)),
        W::ICtz => {
            let r = w.un(Un::ReverseBits, x);
            quiet(w.un(Un::LeadingZeros, r))
        }
        W::IPopcnt => quiet(w.un(Un::CountOnes, x)),
        W::IAdd => quiet(w.bin(Bin::IAdd, x, y)),
        W::ISub => quiet(w.bin(Bin::ISub, x, y)),
        W::IMul => quiet(w.bin(Bin::IMul, x, y)),
        W::IAnd => quiet(w.bin(Bin::IAnd, x, y)),
        W::IOr => quiet(w.bin(Bin::IOr, x, y)),
        W::IXor => quiet(w.bin(Bin::IXor, x, y)),
        W::IDivU | W::IRemU | W::IDivS | W::IRemS => {
            let (z, one) = (w.u(0), w.u(1));
            let zero = w.bin(Bin::IEq, y, z);
            let (rem, sign) = (matches!(o, W::IRemU | W::IRemS), matches!(o, W::IDivS | W::IRemS));
            let op = if rem { Bin::IRem } else { Bin::IDiv };
            if !sign {
                let d = w.select(zero, one, y);
                return (w.bin(op, x, d), Some(zero));
            }
            let (p, q) = (size(w, x), size(w, y));
            let d = w.select(zero, one, q);
            let v = w.bin(op, p, d);
            let (nx, ny) = (below(w, x), below(w, y));
            if rem {
                return (negate(w, nx, v), Some(zero));
            }
            let differ = {
                let n = w.not(ny);
                let a = w.and(nx, n);
                let n = w.not(nx);
                let b = w.and(ny, n);
                w.or(a, b)
            };
            let (least, minus) = (w.u(TOP), w.u(u32::MAX));
            let over = {
                let a = w.bin(Bin::IEq, x, least);
                let b = w.bin(Bin::IEq, y, minus);
                w.and(a, b)
            };
            (negate(w, differ, v), Some(w.or(zero, over)))
        }
        W::IShl => {
            let c = count(w, y);
            quiet(w.bin(Bin::Shl, x, c))
        }
        W::IShrU => {
            let c = count(w, y);
            quiet(w.bin(Bin::Shr, x, c))
        }
        W::IShrS => {
            let c = count(w, y);
            let v = w.bin(Bin::Shr, x, c);
            if w.most(x) < TOP {
                return quiet(v);
            }
            let ones = w.u(u32::MAX);
            let kept = w.bin(Bin::Shr, ones, c);
            let fill = w.un(Un::Flip, kept);
            let filled = w.bin(Bin::IOr, v, fill);
            let neg = below(w, x);
            quiet(w.select(neg, filled, v))
        }
        W::IRotl | W::IRotr => {
            let (c, z) = (count(w, y), w.u(0));
            let back = w.bin(Bin::ISub, z, c);
            let back = count(w, back);
            let (l, r) = if o == W::IRotl { (c, back) } else { (back, c) };
            let (l, r) = (w.bin(Bin::Shl, x, l), w.bin(Bin::Shr, x, r));
            quiet(w.bin(Bin::IOr, l, r))
        }
        W::FAbs => quiet(w.un(Un::Abs, x)),
        W::FNeg => quiet(w.un(Un::Neg, x)),
        W::FFloor => quiet(w.un(Un::Floor, x)),
        W::FSqrt => quiet(w.un(Un::Sqrt, x)),
        W::FCeil => quiet(ceil(w, x)),
        W::FTrunc => {
            let z = w.f(0.0);
            let neg = w.bin(Bin::Lt, x, z);
            let (c, f) = (ceil(w, x), w.un(Un::Floor, x));
            quiet(w.select(neg, c, f))
        }
        W::FNearest => {
            let (s, k) = (w.un(Un::Abs, x), w.f(8388608.0));
            let up = w.bin(Bin::Add, s, k);
            let r = w.bin(Bin::Sub, up, k);
            let r = w.un(Un::AsU32, r);
            let (p, t) = (w.un(Un::AsU32, x), w.u(TOP));
            let sign = w.bin(Bin::IAnd, p, t);
            let r = w.bin(Bin::IOr, r, sign);
            let r = w.floats(r);
            let small = w.bin(Bin::Lt, s, k);
            quiet(w.select(small, r, x))
        }
        W::FAdd => quiet(w.bin(Bin::Add, x, y)),
        W::FSub => quiet(w.bin(Bin::Sub, x, y)),
        W::FMul => quiet(w.bin(Bin::Mul, x, y)),
        W::FDiv => quiet(w.bin(Bin::Div, x, y)),
        W::FMin => quiet(least(w, x, y, true)),
        W::FMax => quiet(least(w, x, y, false)),
        W::FCopysign => {
            let (p, q) = (w.un(Un::AsU32, x), w.bits(y));
            let (m, t) = (w.u(!TOP), w.u(TOP));
            let (p, q) = (w.bin(Bin::IAnd, p, m), w.bin(Bin::IAnd, q, t));
            let r = w.bin(Bin::IOr, p, q);
            quiet(w.floats(r))
        }
        W::TruncU => {
            let (v, ok) = whole(w, x);
            (v, Some(w.not(ok)))
        }
        W::TruncS => {
            let (v, ok) = whole_signed(w, x);
            (v, Some(w.not(ok)))
        }
        W::SatU => {
            let (v, _) = whole(w, x);
            let (hi, all) = (w.f(4294967296.0), w.u(u32::MAX));
            let over = w.bin(Bin::Le, hi, x);
            quiet(w.select(over, all, v))
        }
        W::SatS => {
            let (v, _) = whole_signed(w, x);
            let (lo, hi, a, b) = (w.f(-2147483648.0), w.f(2147483648.0), w.u(TOP), w.u(!TOP));
            let (under, over) = (w.bin(Bin::Lt, x, lo), w.bin(Bin::Le, hi, x));
            let v = w.select(under, a, v);
            quiet(w.select(over, b, v))
        }
        W::ConvertU => quiet(convert(w, x)),
        W::ConvertS => {
            if w.most(x) < TOP {
                return quiet(convert(w, x));
            }
            let (neg, s) = (below(w, x), size(w, x));
            let v = convert(w, s);
            let m = w.un(Un::Neg, v);
            quiet(w.select(neg, m, v))
        }
        W::AsI => quiet(w.bits(x)),
        W::AsF => quiet(w.floats(x)),
        W::Extend8 | W::Extend16 => {
            let k = w.u(if o == W::Extend8 { 24 } else { 16 });
            let up = w.bin(Bin::Shl, x, k);
            numeric(w, W::IShrS, &[up, k])
        }
    }
}
