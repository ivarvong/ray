//! The kernel language as plain data. Every value is one 32-bit word: a float,
//! an unsigned integer or a truth value. Vectors and records exist only in the
//! Rust that builds a program (`build`). There are no pointers, no recursion
//! and no hidden state, so a program can be checked, hashed and replayed.

pub type Id = u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ty {
    F32,
    U32,
    Bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Un {
    Neg,
    Abs,
    Sqrt,
    Floor,
    Not,
    Flip,
    CountOnes,
    LeadingZeros,
    ReverseBits,
    /// Exact integers only: above 2^24 the interpreter stops with an error.
    ToF32,
    /// Towards zero. Out of range, the interpreter stops with an error.
    ToU32,
    /// Same bits, other type.
    AsF32,
    AsU32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Bin {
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
    And,
    Or,
}

/// Has one result and no effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Op {
    Const(Ty, u32),
    Un(Un, Id),
    Bin(Bin, Id, Id),
    /// a·b + c, rounded once.
    Fma(Id, Id, Id),
    Select(Id, Id, Id),
    /// Reads word `.1` of input buffer `.0`.
    Load(u32, Id),
    /// Reads slot `.1` of local array `.0`.
    Get(u32, Id),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stmt {
    Let(Id, Op),
    /// Writes a word of an output buffer. Outputs cannot be read back.
    Store {
        buffer: u32,
        at: Id,
        value: Id,
    },
    Put {
        array: u32,
        at: Id,
        value: Id,
    },
    If {
        cond: Id,
        then: Block,
        other: Block,
        out: Vec<Id>,
    },
    /// Runs `body` with `params` = `init`. It yields whether to go again and the
    /// next params; `out` is the last of those.
    Loop {
        init: Vec<Id>,
        params: Vec<Id>,
        body: Block,
        out: Vec<Id>,
    },
    /// A loop that says what state it is in. `params[0]` names the case to run;
    /// each case yields the next params, and the loop ends when that number is
    /// past the last case. `init[0]` must name a case. It means the same as a
    /// loop of ifs (`passes::plain`), but a machine that runs many items side by
    /// side may let some wait until enough of them want the same case.
    Turns {
        init: Vec<Id>,
        params: Vec<Id>,
        cases: Vec<Block>,
        out: Vec<Id>,
        by_hand: Option<ByHand>,
    },
    Call {
        func: u32,
        args: Vec<Id>,
        out: Vec<Id>,
    },
}

/// Some cases of a loop of turns said again in C++, for processors with `lanes`
/// lanes, where one item at a time may beat many side by side. `text` holds a
/// struct NAME_words with a field for each of `words`, all floats and uints, and
/// `uint NAME(NAME_words&, const uint* ...)`, which takes `buffers`, takes the
/// item as far as those cases would, bit for bit, and returns its next case.
/// The cases stay what the program means: every other machine runs them.
#[derive(Clone, Debug, PartialEq)]
pub struct ByHand {
    pub lanes: u32,
    pub cases: Vec<u32>,
    pub name: &'static str,
    pub text: &'static str,
    pub buffers: Vec<u32>,
    /** field, the parameter it holds, and whether it is a result too */
    pub words: Vec<(&'static str, Id, bool)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Block {
    pub stmts: Vec<Stmt>,
    pub yields: Vec<Id>,
}

/// `types[id]` is the type of value `id`. `body.yields` are the results.
#[derive(Clone, Debug, PartialEq)]
pub struct Func {
    pub name: String,
    pub params: Vec<Id>,
    pub types: Vec<Ty>,
    pub arrays: Vec<(Ty, u32)>,
    pub body: Block,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Buffer {
    pub name: String,
    pub ty: Ty,
    pub output: bool,
}

/// Functions call only earlier ones. The last is the entry: it takes the number
/// of the work item and returns nothing.
///
/// `by_hand` says some functions again, by name, in C++ for processors with
/// lanes, however many: `k_NAME_out NAME(M, ...)` takes which lanes are on, the
/// parameters and the buffers it reads, and gives what `body` does, bit for bit.
#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub funcs: Vec<Func>,
    pub buffers: Vec<Buffer>,
    pub by_hand: Vec<(String, &'static str)>,
}

impl Un {
    pub fn ty(self) -> (Ty, Ty) {
        use {Ty::*, Un::*};
        match self {
            Neg | Abs | Sqrt | Floor => (F32, F32),
            Not => (Bool, Bool),
            Flip | CountOnes | LeadingZeros | ReverseBits => (U32, U32),
            ToF32 | AsF32 => (U32, F32),
            ToU32 | AsU32 => (F32, U32),
        }
    }
}
impl Bin {
    pub fn ty(self) -> (Ty, Ty) {
        use {Bin::*, Ty::*};
        match self {
            Add | Sub | Mul | Div => (F32, F32),
            IAdd | ISub | IMul | IMulHigh | IDiv | IRem | IAnd | IOr | IXor | Shl | Shr => {
                (U32, U32)
            }
            Lt | Le | Eq => (F32, Bool),
            ILt | ILe | IEq => (U32, Bool),
            And | Or => (Bool, Bool),
        }
    }
}
impl Op {
    pub fn args(self) -> impl Iterator<Item = Id> {
        let (a, n) = match self {
            Op::Const(..) => ([0; 3], 0),
            Op::Un(_, a) | Op::Load(_, a) | Op::Get(_, a) => ([a, 0, 0], 1),
            Op::Bin(_, a, b) => ([a, b, 0], 2),
            Op::Fma(a, b, c) | Op::Select(a, b, c) => ([a, b, c], 3),
        };
        a.into_iter().take(n)
    }
    pub fn map(self, f: impl Fn(Id) -> Id) -> Op {
        match self {
            Op::Const(..) => self,
            Op::Un(o, a) => Op::Un(o, f(a)),
            Op::Load(b, a) => Op::Load(b, f(a)),
            Op::Get(b, a) => Op::Get(b, f(a)),
            Op::Bin(o, a, b) => Op::Bin(o, f(a), f(b)),
            Op::Fma(a, b, c) => Op::Fma(f(a), f(b), f(c)),
            Op::Select(a, b, c) => Op::Select(f(a), f(b), f(c)),
        }
    }
}

impl Block {
    /// Calls `f` on every statement here and below, in order.
    pub fn each(&self, f: &mut impl FnMut(&Stmt)) {
        for s in &self.stmts {
            f(s);
            match s {
                Stmt::If { then, other, .. } => {
                    then.each(f);
                    other.each(f);
                }
                Stmt::Loop { body, .. } => body.each(f),
                Stmt::Turns { cases, .. } => cases.iter().for_each(|c| c.each(f)),
                _ => {}
            }
        }
    }
    /// Every value read here and below.
    pub fn uses(&self, f: &mut impl FnMut(Id)) {
        self.yields.iter().for_each(|&i| f(i));
        for s in &self.stmts {
            match s {
                Stmt::Let(_, op) => op.args().for_each(&mut *f),
                Stmt::Store { at, value, .. } | Stmt::Put { at, value, .. } => {
                    f(*at);
                    f(*value);
                }
                Stmt::If { cond, then, other, .. } => {
                    f(*cond);
                    then.uses(f);
                    other.uses(f);
                }
                Stmt::Loop { init, body, .. } => {
                    init.iter().for_each(|&i| f(i));
                    body.uses(f);
                }
                Stmt::Turns { init, cases, .. } => {
                    init.iter().for_each(|&i| f(i));
                    cases.iter().for_each(|c| c.uses(f));
                }
                Stmt::Call { args, .. } => args.iter().for_each(|&i| f(i)),
            }
        }
    }
}

impl Program {
    pub fn entry(&self) -> &Func {
        self.funcs.last().expect("a program has an entry")
    }
    /// Statements in all functions, a measure of size.
    pub fn size(&self) -> usize {
        let mut n = 0;
        for f in &self.funcs {
            f.body.each(&mut |_| n += 1);
        }
        n
    }
    pub fn buffer(&self, name: &str) -> Option<usize> {
        self.buffers.iter().position(|b| b.name == name)
    }
    /// Buffers each function touches, itself or through calls.
    pub fn reach(&self) -> Vec<Vec<u32>> {
        let mut all: Vec<Vec<u32>> = Vec::new();
        for f in &self.funcs {
            let mut mine = std::collections::BTreeSet::new();
            f.body.each(&mut |s| match s {
                Stmt::Let(_, Op::Load(b, _)) | Stmt::Store { buffer: b, .. } => {
                    mine.insert(*b);
                }
                Stmt::Call { func, .. } => mine.extend(all[*func as usize].iter().copied()),
                _ => {}
            });
            all.push(mine.into_iter().collect());
        }
        all
    }
}
