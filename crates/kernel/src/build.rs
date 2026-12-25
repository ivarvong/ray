//! Writing kernels in Rust. `F`, `U` and `B` stand for words that exist when
//! the kernel runs; ordinary Rust around them runs once, while it is built.

use crate::ir::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::marker::PhantomData;
use std::ops::*;

/// A float, an unsigned integer and a truth value inside a kernel.
#[derive(Clone, Copy, Debug)]
pub struct F(Id);
#[derive(Clone, Copy, Debug)]
pub struct U(Id);
#[derive(Clone, Copy, Debug)]
pub struct B(Id);

#[derive(Default)]
struct Making {
    types: Vec<Ty>,
    arrays: Vec<(Ty, u32)>,
    open: Vec<Vec<Stmt>>,
    /** ops already computed, by scope */
    seen: Vec<HashMap<Op, Id>>,
    consts: HashMap<Id, u32>,
    by_hand: Option<ByHand>,
}
#[derive(Default)]
struct Builder {
    funcs: Vec<Func>,
    buffers: Vec<Buffer>,
    known: HashMap<String, u32>,
    by_hand: Vec<(String, &'static str)>,
    making: Vec<Making>,
    /** came finished, by number */
    made: HashMap<usize, Func>,
}

thread_local! { static NOW: RefCell<Builder> = RefCell::default(); }

fn with<T>(f: impl FnOnce(&mut Builder) -> T) -> T {
    NOW.with(|b| f(&mut b.borrow_mut()))
}
fn here<T>(f: impl FnOnce(&mut Making) -> T) -> T {
    with(|b| f(b.making.last_mut().expect("kernel values exist only while a kernel is built")))
}

impl Making {
    fn fresh(&mut self, t: Ty) -> Id {
        self.types.push(t);
        self.types.len() as Id - 1
    }
    fn push(&mut self, s: Stmt) {
        self.open.last_mut().expect("a scope is open").push(s);
    }
    fn result(&self, op: Op, buffers: &[Buffer]) -> Ty {
        match op {
            Op::Const(t, _) => t,
            Op::Un(o, _) => o.ty().1,
            Op::Bin(o, ..) => o.ty().1,
            Op::Fma(..) => Ty::F32,
            Op::Select(_, a, _) => self.types[a as usize],
            Op::Load(b, _) => buffers[b as usize].ty,
            Op::Get(a, _) => self.arrays[a as usize].0,
        }
    }
    fn is(&self, a: Id, bits: u32) -> bool {
        self.consts.get(&a) == Some(&bits)
    }
    /// Integer and logic identities. Floats are left alone: x + 0 is not x for -0.
    fn simple(&self, op: Op) -> Option<Id> {
        use Bin::*;
        match op {
            Op::Bin(IAdd | IOr | IXor, a, b) if self.is(a, 0) => Some(b),
            Op::Bin(IAdd | IOr | IXor | ISub | Shl | Shr, a, b) if self.is(b, 0) => Some(a),
            Op::Bin(IMul, a, b) if self.is(a, 1) => Some(b),
            Op::Bin(IMul | IDiv, a, b) if self.is(b, 1) => Some(a),
            Op::Bin(And, a, b) if self.is(a, 1) => Some(b),
            Op::Bin(And, a, b) if self.is(b, 1) => Some(a),
            Op::Bin(Or, a, b) if self.is(a, 0) => Some(b),
            Op::Bin(Or, a, b) if self.is(b, 0) => Some(a),
            Op::Select(_, a, b) if a == b => Some(a),
            Op::Select(c, a, b) => self.consts.get(&c).map(|&c| if c != 0 { a } else { b }),
            _ => None,
        }
    }
    /// Works the op out now if every operand is known and both kinds of chip agree.
    fn fold(&self, op: Op) -> Option<u32> {
        use crate::interpret::{bin, fma, un, Tiny::*};
        let c = |i: Id| self.consts.get(&i).copied();
        let agree =
            |a: Result<u32, String>, b: Result<u32, String>| a.ok().filter(|v| b.as_ref() == Ok(v));
        let v = match op {
            Op::Un(o, a) => agree(un(o, c(a)?, Keep), un(o, c(a)?, Flush)),
            Op::Bin(o, a, b) => agree(bin(o, c(a)?, c(b)?, Keep), bin(o, c(a)?, c(b)?, Flush)),
            Op::Fma(x, y, z) => {
                agree(Ok(fma(c(x)?, c(y)?, c(z)?, Keep)), Ok(fma(c(x)?, c(y)?, c(z)?, Flush)))
            }
            _ => None,
        }?;
        let nan = matches!(
            op,
            Op::Fma(..)
                | Op::Un(Un::Sqrt, _)
                | Op::Bin(Bin::Add | Bin::Sub | Bin::Mul | Bin::Div, ..)
        ) && f32::from_bits(v).is_nan();
        (!nan).then_some(v)
    }
}

fn emit(op: Op) -> Id {
    let op = match op {
        // One order for operands that commute, so repeats are recognised.
        Op::Bin(
            o @ (Bin::Add
            | Bin::Mul
            | Bin::IAdd
            | Bin::IMul
            | Bin::IAnd
            | Bin::IOr
            | Bin::IXor
            | Bin::And
            | Bin::Or),
            a,
            b,
        ) if a > b => Op::Bin(o, b, a),
        Op::Un(Un::AsF32 | Un::AsU32, a) => match here(|m| m.consts.get(&a).copied()) {
            Some(v) => Op::Const(if let Op::Un(Un::AsF32, _) = op { Ty::F32 } else { Ty::U32 }, v),
            None => op,
        },
        _ => op,
    };
    with(|b| {
        let Builder { making, buffers, .. } = b;
        let m = making.last_mut().expect("kernel values exist only while a kernel is built");
        if let Some(i) = m.simple(op) {
            return i;
        }
        let op = m.fold(op).map_or(op, |v| Op::Const(m.result(op, buffers), v));
        let steady = !matches!(op, Op::Get(..));
        if steady {
            if let Some(&i) = m.seen.iter().rev().find_map(|s| s.get(&op)) {
                return i;
            }
        }
        let id = m.fresh(m.result(op, buffers));
        if let Op::Const(_, v) = op {
            m.consts.insert(id, v);
        }
        m.push(Stmt::Let(id, op));
        if steady {
            m.seen.last_mut().expect("a scope is open").insert(op, id);
        }
        id
    })
}

/// Runs `f` and gathers what it computes into a block.
fn scope<T>(f: impl FnOnce() -> T) -> (Vec<Stmt>, T) {
    here(|m| {
        m.open.push(vec![]);
        m.seen.push(HashMap::new());
    });
    let v = f();
    (
        here(|m| {
            m.seen.pop();
            m.open.pop().expect("a scope is open")
        }),
        v,
    )
}

/// Anything made of kernel words: passed to functions, carried round loops.
pub trait Value: Clone {
    fn types(out: &mut Vec<Ty>);
    fn put(&self, out: &mut Vec<Id>);
    fn take(from: &mut dyn Iterator<Item = Id>) -> Self;
}
macro_rules! word {
    ($t:ident, $ty:ident) => {
        impl Value for $t {
            fn types(out: &mut Vec<Ty>) {
                out.push(Ty::$ty);
            }
            fn put(&self, out: &mut Vec<Id>) {
                out.push(self.0);
            }
            fn take(from: &mut dyn Iterator<Item = Id>) -> Self {
                $t(from.next().expect("enough words"))
            }
        }
    };
}
word!(F, F32);
word!(U, U32);
word!(B, Bool);
impl<T: Value, const N: usize> Value for [T; N] {
    fn types(out: &mut Vec<Ty>) {
        for _ in 0..N {
            T::types(out);
        }
    }
    fn put(&self, out: &mut Vec<Id>) {
        self.iter().for_each(|v| v.put(out));
    }
    fn take(from: &mut dyn Iterator<Item = Id>) -> Self {
        std::array::from_fn(|_| T::take(from))
    }
}
macro_rules! tuple { ($($t:ident $i:tt),*) => {
    impl<$($t: Value),*> Value for ($($t,)*) {
        fn types(_out: &mut Vec<Ty>) { $($t::types(_out);)* }
        fn put(&self, _out: &mut Vec<Id>) { $(self.$i.put(_out);)* }
        #[allow(clippy::unused_unit)]
        fn take(_from: &mut dyn Iterator<Item = Id>) -> Self { ($($t::take(_from),)*) }
    }
} }
tuple!();
tuple!(P 0);
tuple!(P 0, Q 1);
tuple!(P 0, Q 1, R 2);
tuple!(P 0, Q 1, R 2, S 3);
tuple!(P 0, Q 1, R 2, S 3, T 4);
tuple!(P 0, Q 1, R 2, S 3, T 4, V 5);

/// Declares a plain struct of kernel values.
#[macro_export]
macro_rules! bundle { ($(#[$m:meta])* $v:vis struct $n:ident { $($(#[$fm:meta])* $f:ident: $t:ty),* $(,)? }) => {
    $(#[$m])* #[derive(Clone, Copy)] $v struct $n { $($(#[$fm])* pub $f: $t),* }
    impl $crate::Value for $n {
        fn types(out: &mut Vec<$crate::ir::Ty>) { $(<$t as $crate::Value>::types(out);)* }
        fn put(&self, out: &mut Vec<$crate::ir::Id>) { $($crate::Value::put(&self.$f, out);)* }
        fn take(from: &mut dyn Iterator<Item = $crate::ir::Id>) -> Self { $n { $($f: <$t as $crate::Value>::take(from)),* } }
    }
} }

fn ids(v: &impl Value) -> Vec<Id> {
    let mut o = vec![];
    v.put(&mut o);
    o
}
fn fresh<T: Value>() -> (Vec<Id>, T) {
    let mut t = vec![];
    T::types(&mut t);
    let ids: Vec<Id> = here(|m| t.into_iter().map(|t| m.fresh(t)).collect());
    let v = T::take(&mut ids.iter().copied());
    (ids, v)
}

/// Runs one side only.
pub fn pick<T: Value>(cond: B, then: impl FnOnce() -> T, other: impl FnOnce() -> T) -> T {
    match here(|m| m.consts.get(&cond.0).copied()) {
        Some(0) => return other(),
        Some(_) => return then(),
        None => {}
    }
    let ((a, x), (b, y)) = (scope(then), scope(other));
    let (out, v) = fresh::<T>();
    here(|m| {
        m.push(Stmt::If {
            cond: cond.0,
            then: Block { stmts: a, yields: ids(&x) },
            other: Block { stmts: b, yields: ids(&y) },
            out,
        })
    });
    v
}
/// Runs `then` for its effects, or nothing.
pub fn when(cond: B, then: impl FnOnce()) {
    pick(cond, then, || ())
}
/// Picks between values that are both worked out.
pub fn select<T: Value>(cond: B, a: T, b: T) -> T {
    let v: Vec<Id> =
        ids(&a).into_iter().zip(ids(&b)).map(|(a, b)| emit(Op::Select(cond.0, a, b))).collect();
    T::take(&mut v.into_iter())
}
/// Runs `body` at least once, for as long as it says so, on what it last returned.
pub fn again<T: Value>(init: T, body: impl FnOnce(T) -> (B, T)) -> T {
    let (params, p) = fresh::<T>();
    let (stmts, (go, next)) = scope(|| body(p));
    let (out, v) = fresh::<T>();
    let yields = std::iter::once(go.0).chain(ids(&next)).collect();
    here(|m| m.push(Stmt::Loop { init: ids(&init), params, body: Block { stmts, yields }, out }));
    v
}
/// Runs `cases[state]` on what the last case returned, starting with case 0,
/// until a case names a state past the last. On a CPU with many lanes, lanes
/// wait for company, so give each kind of work its own case.
pub fn turns<T: Value>(init: T, cases: &[&dyn Fn(T) -> (U, T)]) -> T {
    let first = u(0);
    let (params, (_, p)) = fresh::<(U, T)>();
    let blocks = cases
        .iter()
        .map(|c| {
            let (stmts, next) = scope(|| c(p.clone()));
            Block { stmts, yields: ids(&next) }
        })
        .collect();
    let (out, (_, v)) = fresh::<(U, T)>();
    here(|m| {
        let by_hand = m.by_hand.take();
        m.push(Stmt::Turns { init: ids(&(first, init)), params, cases: blocks, out, by_hand })
    });
    v
}
/// One word for `by_hand`.
pub fn field<T: Value>(name: &'static str, v: T, result: bool) -> (&'static str, Id, bool) {
    (name, ids(&v)[0], result)
}
/// Inside a case of `turns`: says which of them `text` stands for, see `ByHand`.
/// Words are named as the case was given them.
pub fn by_hand(
    lanes: u32,
    cases: &[u32],
    name: &'static str,
    text: &'static str,
    buffers: &[&Input<U>],
    words: &[(&'static str, Id, bool)],
) {
    let buffers = buffers.iter().map(|b| buffer(b.0, Ty::U32, false)).collect();
    here(|m| {
        m.by_hand = Some(ByHand {
            lanes,
            cases: cases.to_vec(),
            name,
            text,
            buffers,
            words: words.to_vec(),
        })
    });
}
/// For i in 0..n, folding `state`. Runs `body` only when i < n.
pub fn count<T: Value>(n: U, init: T, body: impl FnOnce(U, T) -> T) -> T {
    pick(
        n.eq(0),
        || init.clone(),
        || {
            again((u(0), init.clone()), |(i, s)| {
                let s = body(i, s);
                let j = i + 1;
                (j.lt(n), (j, s))
            })
            .1
        },
    )
}

fn function<A: Value, R: Value>(name: &str, f: impl FnOnce(A) -> R) -> Func {
    with(|b| {
        b.making.push(Making {
            open: vec![vec![]],
            seen: vec![HashMap::new()],
            ..Making::default()
        })
    });
    let (params, a) = fresh::<A>();
    let yields = ids(&f(a));
    let m = with(|b| b.making.pop().expect("a function is open"));
    let stmts = m.open.into_iter().next().expect("one scope is left");
    Func {
        name: name.into(),
        params,
        types: m.types,
        arrays: m.arrays,
        body: Block { stmts, yields },
    }
}

/// Calls `f` as a function of its own, built the first time `name` is seen. A
/// `fn` captures nothing, so one body serves every call.
pub fn call<A: Value, R: Value>(name: &str, f: fn(A) -> R, a: A) -> R {
    let func = match with(|b| b.known.get(name).copied()) {
        Some(i) => i,
        None => {
            let made = function(name, f);
            with(|b| {
                b.funcs.push(made);
                b.known.insert(name.into(), b.funcs.len() as u32 - 1);
                b.funcs.len() as u32 - 1
            })
        }
    };
    let (out, v) = fresh::<R>();
    here(|m| m.push(Stmt::Call { func, args: ids(&a), out }));
    v
}
/// One that is also said by hand; see `Program`.
pub fn call_by_hand<A: Value, R: Value>(name: &str, text: &'static str, f: fn(A) -> R, a: A) -> R {
    with(|b| {
        if !b.known.contains_key(name) {
            b.by_hand.push((name.into(), text));
        }
    });
    call(name, f, a)
}

/// Calls a finished function from elsewhere, such as a shader's, under
/// a name of its own. Its buffer `k` is `reads[k]` here. It stays as it came:
/// nothing in it is fused or dropped, so it keeps its bits.
pub fn call_made<A: Value, R: Value>(name: &str, f: &Func, reads: &[(&str, Ty)], a: A) -> R {
    let func = with(|b| b.known.get(name).copied()).unwrap_or_else(|| {
        let at: Vec<u32> = reads.iter().map(|r| buffer(r.0, r.1, false)).collect();
        let mut f = Func { name: name.into(), ..f.clone() };
        moved(&mut f.body, &at);
        with(|b| {
            let n = b.funcs.len();
            b.funcs.push(f.clone());
            b.made.insert(n, f);
            b.known.insert(name.into(), n as u32);
            n as u32
        })
    });
    let (out, v) = fresh::<R>();
    here(|m| m.push(Stmt::Call { func, args: ids(&a), out }));
    v
}
/// The same code, reading buffer `at[k]` for `k`.
fn moved(b: &mut Block, at: &[u32]) {
    for s in &mut b.stmts {
        match s {
            Stmt::Let(_, Op::Load(k, _)) => *k = at[*k as usize],
            Stmt::If { then, other, .. } => {
                moved(then, at);
                moved(other, at);
            }
            Stmt::Loop { body, .. } => moved(body, at),
            Stmt::Turns { cases, .. } => cases.iter_mut().for_each(|c| moved(c, at)),
            _ => {}
        }
    }
}

/// Builds a whole program from its entry, fused and trimmed, and checks it.
pub fn program(name: &str, entry: impl FnOnce(U)) -> Program {
    let outer = with(std::mem::take);
    let main = function(name, entry);
    let mut done = with(|b| std::mem::replace(b, outer));
    done.funcs.push(main);
    let mut p = crate::passes::tidy(Program {
        funcs: done.funcs,
        buffers: done.buffers,
        by_hand: done.by_hand,
    });
    for (n, f) in done.made {
        p.funcs[n] = f;
    }
    if let Err(e) = crate::check(&p) {
        panic!("kernel {name}: {e}");
    }
    p
}

/// A buffer known by name; the host fills or reads it under the same name.
pub struct Input<T>(&'static str, PhantomData<T>);
pub struct Output<T>(&'static str, PhantomData<T>);
fn buffer(name: &str, ty: Ty, output: bool) -> u32 {
    with(|b| match b.buffers.iter().position(|x| x.name == name) {
        Some(i) => {
            assert!(
                b.buffers[i].ty == ty && b.buffers[i].output == output,
                "{name} is used in two ways"
            );
            i as u32
        }
        None => {
            b.buffers.push(Buffer { name: name.into(), ty, output });
            b.buffers.len() as u32 - 1
        }
    })
}
macro_rules! buffers {
    ($t:ident, $ty:ident) => {
        impl Input<$t> {
            pub fn at(&self, i: impl Into<U>) -> $t {
                let b = buffer(self.0, Ty::$ty, false);
                $t(emit(Op::Load(b, i.into().0)))
            }
        }
        impl Output<$t> {
            pub fn set(&self, i: impl Into<U>, v: $t) {
                let (b, at) = (buffer(self.0, Ty::$ty, true), i.into().0);
                here(|m| m.push(Stmt::Store { buffer: b, at, value: v.0 }));
            }
        }
        impl Array<$t> {
            pub fn get(&self, i: impl Into<U>) -> $t {
                $t(emit(Op::Get(self.0, i.into().0)))
            }
        }
    };
}
impl<T> Input<T> {
    pub const fn new(name: &'static str) -> Self {
        Input(name, PhantomData)
    }
}
impl<T> Output<T> {
    pub const fn new(name: &'static str) -> Self {
        Output(name, PhantomData)
    }
}

/// Scratch space of the function that makes it. Slots start out unusable.
pub struct Array<T>(u32, PhantomData<T>);
impl<T: Value> Array<T> {
    pub fn new(len: u32) -> Self {
        let mut t = vec![];
        T::types(&mut t);
        here(|m| {
            m.arrays.push((t[0], len));
            Array(m.arrays.len() as u32 - 1, PhantomData)
        })
    }
    pub fn set(&self, i: impl Into<U>, v: T) {
        let (at, value) = (i.into().0, ids(&v)[0]);
        here(|m| m.push(Stmt::Put { array: self.0, at, value }));
    }
}
buffers!(F, F32);
buffers!(U, U32);

pub fn f(v: f32) -> F {
    F(emit(Op::Const(Ty::F32, v.to_bits())))
}
pub fn u(v: u32) -> U {
    U(emit(Op::Const(Ty::U32, v)))
}
pub fn b(v: bool) -> B {
    B(emit(Op::Const(Ty::Bool, v as u32)))
}
impl From<f32> for F {
    fn from(v: f32) -> F {
        f(v)
    }
}
impl From<u32> for U {
    fn from(v: u32) -> U {
        u(v)
    }
}

macro_rules! operator {
    ($t:ident, $raw:ty, $tr:ident, $f:ident, $op:ident) => {
        impl<T: Into<$t>> $tr<T> for $t {
            type Output = $t;
            fn $f(self, o: T) -> $t {
                $t(emit(Op::Bin(Bin::$op, self.0, o.into().0)))
            }
        }
        impl $tr<$t> for $raw {
            type Output = $t;
            fn $f(self, o: $t) -> $t {
                $t::from(self).$f(o)
            }
        }
    };
}
operator!(F, f32, Add, add, Add);
operator!(F, f32, Sub, sub, Sub);
operator!(F, f32, Mul, mul, Mul);
operator!(F, f32, Div, div, Div);
operator!(U, u32, Add, add, IAdd);
operator!(U, u32, Sub, sub, ISub);
operator!(U, u32, Mul, mul, IMul);
operator!(U, u32, Div, div, IDiv);
operator!(U, u32, Rem, rem, IRem);
operator!(U, u32, BitAnd, bitand, IAnd);
operator!(U, u32, BitOr, bitor, IOr);
operator!(U, u32, BitXor, bitxor, IXor);
operator!(U, u32, Shl, shl, Shl);
operator!(U, u32, Shr, shr, Shr);
impl Neg for F {
    type Output = F;
    fn neg(self) -> F {
        F(emit(Op::Un(Un::Neg, self.0)))
    }
}
impl Not for B {
    type Output = B;
    fn not(self) -> B {
        B(emit(Op::Un(Un::Not, self.0)))
    }
}
impl Not for U {
    type Output = U;
    fn not(self) -> U {
        U(emit(Op::Un(Un::Flip, self.0)))
    }
}
impl BitAnd for B {
    type Output = B;
    fn bitand(self, o: B) -> B {
        B(emit(Op::Bin(Bin::And, self.0, o.0)))
    }
}
impl BitOr for B {
    type Output = B;
    fn bitor(self, o: B) -> B {
        B(emit(Op::Bin(Bin::Or, self.0, o.0)))
    }
}

macro_rules! compare {
    ($t:ident, $lt:ident, $le:ident, $eq:ident) => {
        #[allow(clippy::should_implement_trait)]
        impl $t {
            pub fn lt(self, o: impl Into<$t>) -> B {
                B(emit(Op::Bin(Bin::$lt, self.0, o.into().0)))
            }
            pub fn le(self, o: impl Into<$t>) -> B {
                B(emit(Op::Bin(Bin::$le, self.0, o.into().0)))
            }
            pub fn gt(self, o: impl Into<$t>) -> B {
                B(emit(Op::Bin(Bin::$lt, o.into().0, self.0)))
            }
            pub fn ge(self, o: impl Into<$t>) -> B {
                B(emit(Op::Bin(Bin::$le, o.into().0, self.0)))
            }
            pub fn eq(self, o: impl Into<$t>) -> B {
                B(emit(Op::Bin(Bin::$eq, self.0, o.into().0)))
            }
            pub fn ne(self, o: impl Into<$t>) -> B {
                !self.eq(o)
            }
            /// The smaller; the second if either is not a number.
            pub fn min(self, o: impl Into<$t>) -> $t {
                let o = o.into();
                select(self.lt(o), self, o)
            }
            pub fn max(self, o: impl Into<$t>) -> $t {
                let o = o.into();
                select(self.gt(o), self, o)
            }
        }
    };
}
compare!(F, Lt, Le, Eq);
compare!(U, ILt, ILe, IEq);

impl F {
    pub fn abs(self) -> F {
        F(emit(Op::Un(Un::Abs, self.0)))
    }
    pub fn sqrt(self) -> F {
        F(emit(Op::Un(Un::Sqrt, self.0)))
    }
    pub fn floor(self) -> F {
        F(emit(Op::Un(Un::Floor, self.0)))
    }
    /// self·a + b, rounded once.
    pub fn fma(self, a: impl Into<F>, b: impl Into<F>) -> F {
        F(emit(Op::Fma(self.0, a.into().0, b.into().0)))
    }
    pub fn clamp(self, lo: f32, hi: f32) -> F {
        self.max(lo).min(hi)
    }
    /// Towards zero; the value must be in range.
    pub fn to_u(self) -> U {
        U(emit(Op::Un(Un::ToU32, self.0)))
    }
    pub fn bits(self) -> U {
        U(emit(Op::Un(Un::AsU32, self.0)))
    }
    pub fn finite(self) -> B {
        self.abs().lt(f32::INFINITY)
    }
    /// The size of this with the sign of `s`.
    pub fn with_sign(self, s: F) -> F {
        ((self.bits() & 0x7FFF_FFFF) | (s.bits() & 0x8000_0000)).float_bits()
    }
}
impl U {
    /// Exact up to 2^24; beyond that is an error.
    pub fn to_f(self) -> F {
        F(emit(Op::Un(Un::ToF32, self.0)))
    }
    pub fn float_bits(self) -> F {
        F(emit(Op::Un(Un::AsF32, self.0)))
    }
    pub fn count_ones(self) -> U {
        U(emit(Op::Un(Un::CountOnes, self.0)))
    }
    pub fn leading_zeros(self) -> U {
        U(emit(Op::Un(Un::LeadingZeros, self.0)))
    }
    pub fn reverse_bits(self) -> U {
        U(emit(Op::Un(Un::ReverseBits, self.0)))
    }
    pub fn mul_high(self, o: impl Into<U>) -> U {
        U(emit(Op::Bin(Bin::IMulHigh, self.0, o.into().0)))
    }
}
impl B {
    pub fn to_u(self) -> U {
        select(self, u(1), u(0))
    }
}
