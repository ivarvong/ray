//! Writes Wasm of our own from checked functions: four rays side by side, as
//! 128-bit vectors. The module that comes out has no imports. Its one memory
//! holds the numbers of its own materials and nothing else, so even a mistake
//! here could not reach the renderer's memory or another shader's.
//!
//! Rays that disagree about a branch run both sides, each under a mask. A ray
//! that is off may hold anything, and nothing it holds can trap: loads and
//! divisions look at the mask or at values made safe before.

use kernel::ir::{Bin, Block, Func, Id, Op, Stmt, Ty, Un};
use std::collections::HashMap;

const V128: u8 = 0x7B;
const I32: u8 = 0x7F;

pub fn leb(mut v: u32, out: &mut Vec<u8>) {
    loop {
        let b = (v & 0x7F) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}
fn sleb(mut v: i32, out: &mut Vec<u8>) {
    loop {
        let b = (v & 0x7F) as u8;
        v >>= 7;
        if v == 0 && b & 0x40 == 0 || v == -1 && b & 0x40 != 0 {
            out.push(b);
            return;
        }
        out.push(b | 0x80);
    }
}
fn text(s: &str, out: &mut Vec<u8>) {
    leb(s.len() as u32, out);
    out.extend(s.as_bytes());
}
fn section(id: u8, body: Vec<u8>, out: &mut Vec<u8>) {
    out.push(id);
    leb(body.len() as u32, out);
    out.extend(body);
}
fn list(items: Vec<Vec<u8>>) -> Vec<u8> {
    let mut o = vec![];
    leb(items.len() as u32, &mut o);
    items.into_iter().for_each(|i| o.extend(i));
    o
}

/// A module that exports each function under its name, from a mask of the rays
/// that are on and its arguments to its results, all vectors, and `memory`,
/// `words` 32-bit words of it.
pub fn module(funcs: &[&Func], words: u32) -> Vec<u8> {
    let mut out = b"\0asm\x01\0\0\0".to_vec();
    let types = funcs
        .iter()
        .map(|f| {
            let mut t = vec![0x60];
            for n in [f.params.len() + 1, f.body.yields.len()] {
                leb(n as u32, &mut t);
                t.extend(std::iter::repeat_n(V128, n));
            }
            t
        })
        .collect();
    section(1, list(types), &mut out);
    section(
        3,
        list(
            (0..funcs.len())
                .map(|i| {
                    let mut o = vec![];
                    leb(i as u32, &mut o);
                    o
                })
                .collect(),
        ),
        &mut out,
    );
    let pages = (words as u64 * 4).div_ceil(65536).max(1) as u32;
    section(
        5,
        list(vec![{
            let mut m = vec![1];
            leb(pages, &mut m);
            leb(pages, &mut m);
            m
        }]),
        &mut out,
    );
    let mut exports: Vec<Vec<u8>> = funcs
        .iter()
        .enumerate()
        .map(|(i, f)| {
            let mut e = vec![];
            text(&f.name, &mut e);
            e.push(0);
            leb(i as u32, &mut e);
            e
        })
        .collect();
    exports.push({
        let mut e = vec![];
        text("memory", &mut e);
        e.extend([2, 0]);
        e
    });
    section(7, list(exports), &mut out);
    section(
        10,
        list(
            funcs
                .iter()
                .map(|f| {
                    let b = Body::new(f).write();
                    let mut o = vec![];
                    leb(b.len() as u32, &mut o);
                    o.extend(b);
                    o
                })
                .collect(),
        ),
        &mut out,
    );
    out
}

/// Every instruction that `module` may write, by its name and code: those of one
/// byte, then those after 0xFD. A test holds what it writes against this.
pub const USED: &[(&str, u8)] = &[
    ("loop", 0x03),
    ("if", 0x04),
    ("end", 0x0B),
    ("br_if", 0x0D),
    ("select", 0x1B),
    ("local.get", 0x20),
    ("local.set", 0x21),
    ("local.tee", 0x22),
    ("i32.load", 0x28),
    ("i32.const", 0x41),
    ("i32.clz", 0x67),
    ("i32.div_u", 0x6E),
    ("i32.rem_u", 0x70),
    ("i32.shl", 0x74),
    ("i32.shr_u", 0x76),
];
pub const USED_SIMD: &[(&str, u32)] = &[
    ("v128.const", 12),
    ("i8x16.shuffle", 13),
    ("i32x4.extract_lane", 27),
    ("i32x4.replace_lane", 28),
    ("i32x4.eq", 55),
    ("i32x4.lt_u", 58),
    ("i32x4.le_u", 62),
    ("f32x4.eq", 65),
    ("f32x4.lt", 67),
    ("f32x4.le", 69),
    ("v128.not", 77),
    ("v128.and", 78),
    ("v128.andnot", 79),
    ("v128.or", 80),
    ("v128.xor", 81),
    ("v128.bitselect", 82),
    ("v128.any_true", 83),
    ("i8x16.popcnt", 98),
    ("f32x4.floor", 104),
    ("i16x8.extadd_pairwise_i8x16_u", 125),
    ("i32x4.extadd_pairwise_i16x8_u", 127),
    ("i32x4.shl", 171),
    ("i32x4.shr_u", 173),
    ("i32x4.add", 174),
    ("i32x4.sub", 177),
    ("i32x4.mul", 181),
    ("f32x4.abs", 224),
    ("f32x4.neg", 225),
    ("f32x4.sqrt", 227),
    ("f32x4.add", 228),
    ("f32x4.sub", 229),
    ("f32x4.mul", 230),
    ("f32x4.div", 231),
    ("i32x4.trunc_sat_f32x4_u", 249),
    ("f32x4.convert_i32x4_u", 251),
];
pub fn used() -> Vec<&'static str> {
    USED.iter().map(|u| u.0).chain(USED_SIMD.iter().map(|u| u.0)).collect()
}

struct Body<'a> {
    f: &'a Func,
    /** local of each value, once it has one */
    place: Vec<u32>,
    locals: u32,
    /** locals whose value nobody reads again */
    free: Vec<u32>,
    /** how often each value is still to be read */
    uses: Vec<u32>,
    /** how many loops were open when each value got its local */
    born: Vec<u32>,
    /** for each open loop, the locals from before it that are free once it ends */
    later: Vec<Vec<u32>>,
    consts: HashMap<Id, u32>,
    code: Vec<u8>,
    /** values that wait to be written where they are used */
    held: HashMap<Id, Op>,
}

const NOWHERE: u32 = u32::MAX;
impl<'a> Body<'a> {
    fn new(f: &'a Func) -> Body<'a> {
        let mut uses = vec![0; f.types.len()];
        f.body.uses(&mut |i| uses[i as usize] += 1);
        let mut place = vec![NOWHERE; f.types.len()];
        for (k, &p) in f.params.iter().enumerate() {
            place[p as usize] = k as u32 + 1;
        }
        Body {
            f,
            place,
            locals: f.params.len() as u32 + 3,
            free: vec![],
            uses,
            born: vec![0; f.types.len()],
            later: vec![],
            consts: HashMap::new(),
            code: vec![],
            held: HashMap::new(),
        }
    }
    fn write(mut self) -> Vec<u8> {
        let f = self.f;
        self.block(&f.body, 0);
        for &y in &f.body.yields {
            self.get(y);
            self.read(y);
        }
        self.code.push(0x0B);
        let first = f.params.len() as u32 + 1;
        // Two words of scratch, then all vectors.
        let mut out = vec![2, 2, I32];
        leb(self.locals - first - 2, &mut out);
        out.push(V128);
        out.extend(&self.code);
        out
    }
    /// A local that nobody needs any more, or a new one. Compilers note where
    /// each local is at every loop and if, so few of them make quick loading.
    fn local(&mut self) -> u32 {
        self.free.pop().unwrap_or_else(|| {
            self.locals += 1;
            self.locals - 1
        })
    }
    /// A value was read, once of the times it will be. After the last its local
    /// is free, but one from before a loop only when that loop is over: the next
    /// turn reads it again.
    fn read(&mut self, i: Id) {
        self.uses[i as usize] -= 1;
        self.leave(i);
    }
    fn leave(&mut self, i: Id) {
        let (l, born) = (self.place[i as usize], self.born[i as usize] as usize);
        if self.uses[i as usize] > 0 || l == NOWHERE {
            return;
        }
        self.place[i as usize] = NOWHERE;
        if born < self.later.len() {
            self.later[born].push(l)
        } else {
            self.free.push(l)
        }
    }
    fn op(&mut self, b: u8) {
        self.code.push(b);
    }
    /// A vector instruction.
    fn simd(&mut self, n: u32) {
        self.code.push(0xFD);
        leb(n, &mut self.code);
    }
    fn lane(&mut self, n: u32, lane: u8) {
        self.simd(n);
        self.code.push(lane);
    }
    fn var(&mut self, op: u8, l: u32) {
        self.code.push(op);
        leb(l, &mut self.code);
    }
    fn int(&mut self, v: i32) {
        self.code.push(0x41);
        sleb(v, &mut self.code);
    }
    /// One of the two i32 locals, which follow the params.
    fn scratch(&mut self, op: u8, slot: u32) {
        self.var(op, self.f.params.len() as u32 + 1 + slot);
    }
    fn splat(&mut self, v: u32) {
        self.simd(12);
        for _ in 0..4 {
            self.code.extend(v.to_le_bytes());
        }
    }

    /// Puts a value on the stack.
    fn get(&mut self, i: Id) {
        if let Some(&v) = self.consts.get(&i) {
            return self.splat(v);
        }
        if let Some(op) = self.held.remove(&i) {
            return self.compute(&op, 0);
        }
        let l = self.place[i as usize];
        debug_assert_ne!(l, NOWHERE, "value {i} has no place");
        self.var(0x20, l);
    }
    /// Takes the top of the stack as a value.
    fn set(&mut self, i: Id) {
        let l = self.home(i);
        self.var(0x21, l);
        self.leave(i);
    }
    /// Gives a value its local.
    fn home(&mut self, i: Id) -> u32 {
        if self.place[i as usize] == NOWHERE {
            self.place[i as usize] = self.local();
            self.born[i as usize] = self.later.len() as u32;
        }
        self.place[i as usize]
    }
    /// Where a value is; gives it a place if it was waiting.
    fn settle(&mut self, i: Id) {
        if self.held.contains_key(&i) {
            self.get(i);
            self.set(i);
        }
    }
    fn settle_all(&mut self) {
        let mut all: Vec<Id> = self.held.keys().copied().collect();
        all.sort();
        for i in all {
            self.settle(i);
        }
    }

    /// Rays in `mask` take the first, others the second, both on the stack.
    fn choose(&mut self, mask: u32) {
        self.var(0x20, mask);
        self.simd(82);
    }

    fn block(&mut self, b: &Block, mask: u32) {
        for s in &b.stmts {
            match s {
                Stmt::Let(i, Op::Const(t, v)) => {
                    self.consts.insert(*i, if *t == Ty::Bool && *v != 0 { u32::MAX } else { *v });
                }
                Stmt::Let(i, op) => {
                    // Read once and cheap to hold back: written where it is used.
                    let small = !matches!(
                        op,
                        Op::Load(..)
                            | Op::Bin(Bin::IDiv | Bin::IRem | Bin::Shl | Bin::Shr, ..)
                            | Op::Un(Un::LeadingZeros | Un::ReverseBits | Un::CountOnes, _)
                    );
                    if small && self.uses[*i as usize] == 1 && self.held.len() < 64 {
                        self.held.insert(*i, *op);
                        continue;
                    }
                    for a in op.args().collect::<Vec<_>>() {
                        if !small {
                            self.settle(a);
                        }
                    }
                    self.compute(op, mask);
                    self.set(*i);
                }
                Stmt::If { cond, then, other, out } => {
                    self.settle_all();
                    let (yes, no) = (self.local(), self.local());
                    self.var(0x20, mask);
                    self.get(*cond);
                    self.simd(78);
                    self.var(0x21, yes);
                    self.var(0x20, mask);
                    self.get(*cond);
                    self.simd(79);
                    self.var(0x21, no);
                    self.read(*cond);
                    for &o in out {
                        self.home(o);
                    }
                    for (side, m, first) in [(then, yes, true), (other, no, false)] {
                        if side.stmts.is_empty() && out.is_empty() {
                            continue;
                        }
                        // Results start as whatever they were; rays that are on get theirs.
                        self.var(0x20, m);
                        self.simd(83);
                        self.op(0x04);
                        self.op(0x40);
                        self.block(side, m);
                        self.settle_all();
                        for (y, o) in side.yields.iter().zip(out) {
                            let l = self.place[*o as usize];
                            self.get(*y);
                            if !first {
                                self.var(0x20, l);
                                self.choose(m);
                            }
                            self.var(0x21, l);
                            self.read(*y);
                        }
                        self.op(0x0B);
                    }
                    for &o in out {
                        self.leave(o);
                    }
                    self.free.extend([yes, no]);
                }
                Stmt::Loop { init, params, body, out } => {
                    self.settle_all();
                    // Each is read once more than its body does: by the next turn.
                    for (&p, &i) in params.iter().zip(init) {
                        self.uses[p as usize] += 1;
                        self.get(i);
                        self.read(i);
                        self.set(p);
                    }
                    let live = self.local();
                    self.var(0x20, mask);
                    self.var(0x21, live);
                    self.op(0x03);
                    self.op(0x40);
                    self.later.push(vec![]);
                    self.block(body, live);
                    self.settle_all();
                    // All new values first, as one may be another's old one.
                    for (y, p) in body.yields[1..].iter().zip(params) {
                        self.get(*y);
                        self.read(*y);
                        let l = self.place[*p as usize];
                        self.var(0x20, l);
                        self.choose(live);
                    }
                    let go = self.local();
                    self.var(0x20, live);
                    self.get(body.yields[0]);
                    self.read(body.yields[0]);
                    self.simd(78);
                    self.var(0x21, go);
                    for p in params.iter().rev() {
                        let l = self.place[*p as usize];
                        self.var(0x21, l);
                    }
                    self.var(0x20, go);
                    self.var(0x22, live);
                    self.simd(83);
                    self.code.extend([0x0D, 0]);
                    self.op(0x0B);
                    let over = self.later.pop().expect("the loop was open");
                    self.free.extend(over);
                    self.free.extend([go, live]);
                    // What the loop leaves behind stays where it is.
                    for (&o, &p) in out.iter().zip(params) {
                        self.place[o as usize] =
                            std::mem::replace(&mut self.place[p as usize], NOWHERE);
                        self.born[o as usize] = self.later.len() as u32;
                        self.leave(o);
                    }
                }
                _ => unreachable!("shaders have nothing else"),
            }
        }
    }

    /// For each ray: `f` finds one word from words the scratch locals hold.
    fn each(&mut self, args: &[Id], f: impl Fn(&mut Self)) {
        self.splat(0);
        for k in 0..4 {
            for (s, &a) in args.iter().enumerate() {
                self.get(a);
                self.lane(27, k);
                self.scratch(0x21, s as u32);
            }
            f(self);
            self.lane(28, k);
        }
    }

    fn compute(&mut self, op: &Op, mask: u32) {
        self.write_op(op, mask);
        for a in op.args().collect::<Vec<_>>() {
            self.read(a);
        }
    }
    fn write_op(&mut self, op: &Op, mask: u32) {
        match *op {
            Op::Const(..) => unreachable!("constants have no place"),
            Op::Select(c, a, b) => {
                self.get(a);
                self.get(b);
                self.get(c);
                self.simd(82);
            }
            Op::Load(_, a) => {
                // Off rays read word 0; the rest were kept inside their row.
                self.splat(0);
                for k in 0..4 {
                    self.get(a);
                    self.var(0x20, mask);
                    self.simd(78);
                    self.lane(27, k);
                    self.code.extend([0x41, 2, 0x74]);
                    self.code.extend([0x28, 2, 0]);
                    self.lane(28, k);
                }
            }
            Op::Un(o, a) => match o {
                Un::Neg => {
                    self.get(a);
                    self.simd(225);
                }
                Un::Abs => {
                    self.get(a);
                    self.simd(224);
                }
                Un::Sqrt => {
                    self.get(a);
                    self.simd(227);
                }
                Un::Floor => {
                    self.get(a);
                    self.simd(104);
                }
                Un::Not | Un::Flip => {
                    self.get(a);
                    self.simd(77);
                }
                Un::AsF32 | Un::AsU32 => self.get(a),
                Un::ToF32 => {
                    self.get(a);
                    self.simd(251);
                }
                Un::ToU32 => {
                    self.get(a);
                    self.simd(249);
                }
                Un::CountOnes => {
                    self.get(a);
                    self.simd(98);
                    self.simd(125);
                    self.simd(127);
                }
                Un::LeadingZeros => self.each(&[a], |s| {
                    s.scratch(0x20, 0);
                    s.op(0x67);
                }),
                Un::ReverseBits => {
                    // Bytes the other way round, then the bits of each by halves.
                    self.get(a);
                    self.get(a);
                    self.simd(13);
                    self.code.extend([3, 2, 1, 0, 7, 6, 5, 4, 11, 10, 9, 8, 15, 14, 13, 12]);
                    let t = self.local();
                    self.var(0x21, t);
                    for (n, m) in [(4, 0x0F0F_0F0Fu32), (2, 0x3333_3333), (1, 0x5555_5555)] {
                        self.var(0x20, t);
                        self.int(n);
                        self.simd(173);
                        self.splat(m);
                        self.simd(78);
                        self.var(0x20, t);
                        self.splat(m);
                        self.simd(78);
                        self.int(n);
                        self.simd(171);
                        self.simd(80);
                        self.var(0x21, t);
                    }
                    self.var(0x20, t);
                    self.free.push(t);
                }
            },
            Op::Bin(o, a, b) => {
                let plain = match o {
                    Bin::Add => 228,
                    Bin::Sub => 229,
                    Bin::Mul => 230,
                    Bin::Div => 231,
                    Bin::IAdd => 174,
                    Bin::ISub => 177,
                    Bin::IMul => 181,
                    Bin::IAnd | Bin::And => 78,
                    Bin::IOr | Bin::Or => 80,
                    Bin::IXor => 81,
                    Bin::Lt => 67,
                    Bin::Le => 69,
                    Bin::Eq => 65,
                    Bin::ILt => 58,
                    Bin::ILe => 62,
                    Bin::IEq => 55,
                    _ => 0,
                };
                if plain != 0 {
                    self.get(a);
                    self.get(b);
                    return self.simd(plain);
                }
                match o {
                    Bin::Shl | Bin::Shr => {
                        if let Some(&n) = self.consts.get(&b) {
                            self.get(a);
                            self.int(n as i32);
                            return self.simd(if o == Bin::Shl { 171 } else { 173 });
                        }
                        let w = if o == Bin::Shl { 0x74 } else { 0x76 };
                        self.each(&[a, b], |s| {
                            s.scratch(0x20, 0);
                            s.scratch(0x20, 1);
                            s.op(w);
                        })
                    }
                    Bin::IDiv | Bin::IRem => {
                        let w = if o == Bin::IDiv { 0x6E } else { 0x70 };
                        // Zero, which only a ray that is off can have, counts as one.
                        self.each(&[a, b], |s| {
                            s.scratch(0x20, 0);
                            s.scratch(0x20, 1);
                            s.int(1);
                            s.scratch(0x20, 1);
                            s.op(0x1B);
                            s.op(w);
                        })
                    }
                    _ => unreachable!("shaders do not multiply into two words"),
                }
            }
            Op::Fma(..) | Op::Get(..) => unreachable!("shaders have neither"),
        }
    }
}

/// What a module costs a browser or a server to compile.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Weight {
    pub instructions: usize,
    /** values that a loop, an if or a jump has to carry, over all of them */
    pub carried: usize,
}
/// What a server that compiles strangers' shaders should take at most: compilers
/// note where every value is at every loop, if and jump, so 50 KB of code could
/// take a gigabyte to compile.
pub const HOSTED: Weight = Weight { instructions: 200_000, carried: 500_000 };

/// Counts what `module` wrote.
pub fn weigh(module: &[u8]) -> Weight {
    struct R<'a>(&'a [u8]);
    impl R<'_> {
        fn byte(&mut self) -> u8 {
            let b = self.0[0];
            self.0 = &self.0[1..];
            b
        }
        fn num(&mut self) -> usize {
            let (mut v, mut s) = (0, 0);
            loop {
                let b = self.byte();
                v |= ((b & 127) as usize) << s;
                s += 7;
                if b < 128 {
                    return v;
                }
            }
        }
        fn skip(&mut self, n: usize) {
            self.0 = &self.0[n..];
        }
    }
    let mut r = R(&module[8..]);
    let (mut takes, mut w) = (vec![], Weight::default());
    while !r.0.is_empty() {
        let id = r.byte();
        let long = r.num();
        let mut s = R(&r.0[..long]);
        r.skip(long);
        if id != 1 && id != 10 {
            continue;
        }
        for f in 0..s.num() {
            match id {
                1 => {
                    s.byte();
                    let k = s.num();
                    takes.push(k);
                    s.skip(k);
                    let k = s.num();
                    s.skip(k);
                }
                _ => {
                    s.num();
                    let (mut locals, mut places, mut depth) = (takes[f], 0, 1);
                    for _ in 0..s.num() {
                        locals += s.num();
                        s.byte();
                    }
                    while depth > 0 {
                        w.instructions += 1;
                        match s.byte() {
                            0x03 | 0x04 => {
                                s.byte();
                                depth += 1;
                                places += 1;
                            }
                            0x0B => depth -= 1,
                            0x0D => {
                                s.num();
                                places += 1;
                            }
                            0x20..=0x22 | 0x41 => {
                                s.num();
                            }
                            0x28 => {
                                s.num();
                                s.num();
                            }
                            0xFD => match s.num() {
                                12 | 13 => s.skip(16),
                                27 | 28 => s.skip(1),
                                _ => {}
                            },
                            _ => {}
                        }
                    }
                    w.carried += locals * places;
                }
            }
        }
    }
    w
}

/// A small module of ours between the renderer and a shader: it alone sees
/// both. `all(from, to, n)` takes `n` packets of arguments from the renderer's
/// memory, calls the shader with all rays on, and puts the results back.
/// `one(from, to)` takes a single packet with the mask of its rays before its
/// arguments; the engine's loop calls this one.
pub fn over(f: &Func) -> Vec<u8> {
    let (n, m) = (f.params.len() as u32, f.body.yields.len() as u32);
    let mut out = b"\0asm\x01\0\0\0".to_vec();
    let shader = {
        let mut t = vec![0x60];
        for n in [n + 1, m] {
            leb(n, &mut t);
            t.extend(std::iter::repeat_n(V128, n as usize));
        }
        t
    };
    section(
        1,
        list(vec![shader, vec![0x60, 3, I32, I32, I32, 0], vec![0x60, 2, I32, I32, 0]]),
        &mut out,
    );
    let import = |from: &str, name: &str, what: &[u8]| {
        let mut i = vec![];
        text(from, &mut i);
        text(name, &mut i);
        i.extend(what);
        i
    };
    section(
        2,
        list(vec![import("shader", &f.name, &[0, 0]), import("engine", "memory", &[2, 0, 0])]),
        &mut out,
    );
    section(3, list(vec![vec![1], vec![2]]), &mut out);
    section(
        7,
        list(
            [("all", 1), ("one", 2)]
                .map(|(name, k)| {
                    let mut e = vec![];
                    text(name, &mut e);
                    e.extend([0, k]);
                    e
                })
                .to_vec(),
        ),
        &mut out,
    );
    let mut c = vec![1];
    leb(m, &mut c);
    c.push(V128);
    let at = |c: &mut Vec<u8>, op: u32, k: u32| {
        c.push(0xFD);
        leb(op, c);
        c.push(4);
        leb(k * 16, c);
    };
    c.extend([0x03, 0x40, 0xFD, 12]);
    c.extend([0xFF; 16]);
    for k in 0..n {
        c.extend([0x20, 0]);
        at(&mut c, 0, k);
    }
    c.extend([0x10, 0]);
    for k in (0..m).rev() {
        c.push(0x21);
        leb(3 + k, &mut c);
    }
    for k in 0..m {
        c.extend([0x20, 1, 0x20]);
        leb(3 + k, &mut c);
        at(&mut c, 11, k);
    }
    for (l, step) in [(0, n * 16), (1, m * 16)] {
        c.extend([0x20, l, 0x41]);
        sleb(step as i32, &mut c);
        c.extend([0x6A, 0x21, l]);
    }
    c.extend([0x20, 2, 0x41, 1, 0x6B, 0x22, 2, 0x0D, 0, 0x0B, 0x0B]);
    let mut d = vec![1];
    leb(m, &mut d);
    d.push(V128);
    for k in 0..n + 1 {
        d.extend([0x20, 0]);
        at(&mut d, 0, k);
    }
    d.extend([0x10, 0]);
    for k in (0..m).rev() {
        d.push(0x21);
        leb(2 + k, &mut d);
    }
    for k in 0..m {
        d.extend([0x20, 1, 0x20]);
        leb(2 + k, &mut d);
        at(&mut d, 11, k);
    }
    d.push(0x0B);
    section(
        10,
        list(
            [c, d]
                .map(|c| {
                    let mut b = vec![];
                    leb(c.len() as u32, &mut b);
                    b.extend(c);
                    b
                })
                .to_vec(),
        ),
        &mut out,
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_module_weighs_what_was_written() {
        // One function of two values and three locals: a loop with an if in it and a jump back.
        let types = vec![vec![0x60, 2, V128, V128, 1, V128]];
        let body = [
            &[1, 3, V128, 0x03, 0x40, 0x20, 0, 0xFD, 12][..],
            &[0x04; 16],
            &[0xFD, 83, 0x04, 0x40, 0x0B, 0x41, 0x7F, 0x0D, 0, 0x0B, 0x20, 1, 0x0B],
        ]
        .concat();
        let mut m = b"\0asm\x01\0\0\0".to_vec();
        section(1, list(types), &mut m);
        section(3, list(vec![vec![0]]), &mut m);
        section(10, list(vec![[vec![body.len() as u8], body].concat()]), &mut m);
        assert_eq!(weigh(&m), Weight { instructions: 11, carried: 5 * 3 });
    }
}
