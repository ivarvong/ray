//! Bit for bit: every operation of the language on a device against the
//! interpreter, on awkward numbers first and then on random ones.

use crate::device::{run_once, Device, Reference};
use kernel::interpret::same;
use kernel::ir::{Bin, Ty, Un};
use kernel::{math, program, select, Input, Output, Program, Tiny, B, F, U};

const A: Input<U> = Input::new("a");
const B_: Input<U> = Input::new("b");
const C: Input<U> = Input::new("c");
const OUT: Output<U> = Output::new("out");

/// What the inputs of a test look like.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Float,
    Integer,
    /** 0 to 31 */
    Shift,
    /** not zero */
    Divisor,
    /** up to 2^24 */
    Whole,
    /** floats with an integer in range */
    Counting,
    /** 0 to 1 */
    Turn,
    /** within ±100 */
    Modest,
    /** positive and normal */
    Positive,
}

pub struct Case {
    pub name: String,
    pub kinds: [Kind; 3],
    pub program: Program,
    pub float: bool,
}

fn case(name: &str, kinds: [Kind; 3], float: bool, f: impl FnOnce(U, U, U) -> U) -> Case {
    Case {
        name: name.into(),
        kinds,
        float,
        program: program("test", |i| OUT.set(i, f(A.at(i), B_.at(i), C.at(i)))),
    }
}

pub fn cases() -> Vec<Case> {
    use Kind::*;
    let f1 = |n: &str, k: Kind, g: fn(F) -> F| {
        case(n, [k, Float, Float], true, |a, _, _| g(a.float_bits()).bits())
    };
    let f2 = |n: &str, g: fn(F, F) -> F| {
        case(n, [Float; 3], true, |a, b, _| g(a.float_bits(), b.float_bits()).bits())
    };
    let l2 = |n: &str, g: fn(F, F) -> B| {
        case(n, [Float; 3], false, |a, b, _| g(a.float_bits(), b.float_bits()).to_u())
    };
    let u2 = |n: &str, k: Kind, g: fn(U, U) -> U| {
        case(n, [Integer, k, Integer], false, |a, b, _| g(a, b))
    };
    let l3 = |n: &str, g: fn(U, U) -> B| case(n, [Integer; 3], false, |a, b, _| g(a, b).to_u());
    vec![
        f2("add", |a, b| a + b),
        f2("subtract", |a, b| a - b),
        f2("multiply", |a, b| a * b),
        f2("divide", |a, b| a / b),
        case("fused multiply-add", [Float; 3], true, |a, b, c| {
            a.float_bits().fma(b.float_bits(), c.float_bits()).bits()
        }),
        f1("square root", Float, F::sqrt),
        f1("floor", Float, F::floor),
        f1("negate", Float, |a| -a),
        f1("absolute", Float, F::abs),
        f2("minimum", |a, b| a.min(b)),
        f2("maximum", |a, b| a.max(b)),
        l2("less", |a, b| a.lt(b)),
        l2("less or equal", |a, b| a.le(b)),
        l2("equal", |a, b| a.eq(b)),
        l2("not equal", |a, b| a.ne(b)),
        case("select", [Integer; 3], false, |a, b, c| select(c.lt(1 << 31), a, b)),
        u2("integer add", Integer, |a, b| a + b),
        u2("integer subtract", Integer, |a, b| a - b),
        u2("integer multiply", Integer, |a, b| a * b),
        u2("integer multiply, high half", Integer, |a, b| a.mul_high(b)),
        u2("integer divide", Divisor, |a, b| a / b),
        u2("remainder", Divisor, |a, b| a % b),
        u2("and", Integer, |a, b| a & b),
        u2("or", Integer, |a, b| a | b),
        u2("exclusive or", Integer, |a, b| a ^ b),
        u2("shift left", Shift, |a, b| a << b),
        u2("shift right", Shift, |a, b| a >> b),
        u2("flip", Integer, |a, _| !a),
        u2("count ones", Integer, |a, _| a.count_ones()),
        u2("leading zeros", Integer, |a, _| a.leading_zeros()),
        u2("reverse bits", Integer, |a, _| a.reverse_bits()),
        l3("integer less", |a, b| a.lt(b)),
        l3("integer less or equal", |a, b| a.le(b)),
        l3("integer equal", |a, b| a.eq(b)),
        l3("both", |a, b| a.lt(b) & a.lt(1 << 30)),
        l3("either", |a, b| a.lt(b) | a.lt(1 << 30)),
        case("integer to float", [Whole; 3], true, |a, _, _| a.to_f().bits()),
        case("float to integer", [Counting; 3], false, |a, _, _| a.float_bits().to_u()),
        f1("our sine", Turn, |a| math::sin_cos_turns(a).0),
        f1("our cosine", Turn, |a| math::sin_cos_turns(a).1),
        f1("our exponential", Modest, math::exp),
        f1("our logarithm", Positive, math::ln),
        // Must not be simplified: worth zero in algebra, not in floats.
        f2("rounding error of a sum", |a, b| {
            let s = a + b;
            let t = s - a;
            (a - (s - t)) + (b - t)
        }),
        f2("rounding error of a product", |a, b| {
            let p = a * b;
            a.fma(b, -p)
        }),
        f2("multiply then add, kept apart", |a, b| {
            let p = a * b;
            (p + a) * p
        }),
    ]
}

/// Every operation has a test, by construction of this list.
pub fn covers() -> bool {
    let mut seen = std::collections::HashSet::new();
    for c in cases() {
        for f in &c.program.funcs {
            f.body.each(&mut |s| {
                if let kernel::ir::Stmt::Let(_, op) = s {
                    seen.insert(match op {
                        kernel::ir::Op::Un(o, _) => format!("{o:?}"),
                        kernel::ir::Op::Bin(o, ..) => format!("{o:?}"),
                        kernel::ir::Op::Fma(..) => "Fma".into(),
                        _ => return,
                    });
                }
            });
        }
    }
    let un = [
        Un::Neg,
        Un::Abs,
        Un::Sqrt,
        Un::Floor,
        Un::Not,
        Un::Flip,
        Un::CountOnes,
        Un::LeadingZeros,
        Un::ReverseBits,
        Un::ToF32,
        Un::ToU32,
        Un::AsF32,
        Un::AsU32,
    ];
    let bin = [
        Bin::Add,
        Bin::Sub,
        Bin::Mul,
        Bin::Div,
        Bin::IAdd,
        Bin::ISub,
        Bin::IMul,
        Bin::IMulHigh,
        Bin::IDiv,
        Bin::IRem,
        Bin::IAnd,
        Bin::IOr,
        Bin::IXor,
        Bin::Shl,
        Bin::Shr,
        Bin::Lt,
        Bin::Le,
        Bin::Eq,
        Bin::ILt,
        Bin::ILe,
        Bin::IEq,
        Bin::And,
        Bin::Or,
    ];
    un.iter()
        .map(|o| format!("{o:?}"))
        .chain(bin.iter().map(|o| format!("{o:?}")))
        .chain(["Fma".into()])
        .all(|n| seen.contains(&n))
}

pub fn random(state: &mut u64) -> u32 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let z = (*state ^ (*state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (z ^ (z >> 31)) as u32
}

/// Ends, edges and halfway points.
const AWKWARD: [u32; 28] = [
    0,
    0x8000_0000,
    0x3F80_0000,
    0xBF80_0000,
    0x3F80_0001,
    0x3F7F_FFFF,
    0x7F80_0000,
    0xFF80_0000,
    0x7FC0_0000,
    0x7F7F_FFFF,
    0xFF7F_FFFF,
    0x0080_0000,
    0x8080_0000,
    0x0080_0001,
    0x007F_FFFF,
    0x0000_0001,
    0x8000_0001,
    0x0040_0000,
    0x4B00_0000,
    0x4B80_0000,
    0x4B7F_FFFF,
    0x3F00_0000,
    0x3EAA_AAAB,
    0x4049_0FDB,
    0x5F00_0000,
    0x1F80_0000,
    0x2000_0000,
    0x6000_0000,
];

fn number(k: Kind, i: usize, turn: usize, s: &mut u64) -> u32 {
    let r = random(s);
    let edge = (i < AWKWARD.len().pow(3))
        .then(|| AWKWARD[i / AWKWARD.len().pow(turn as u32) % AWKWARD.len()]);
    match k {
        // Uniform bits reach every exponent; every fourth keeps exponents close, where sums cancel.
        Kind::Float => edge.unwrap_or(if i % 4 == 0 { r & 0x81FF_FFFF | 0x3E00_0000 } else { r }),
        Kind::Integer => edge.unwrap_or(if i % 4 == 0 { r >> (random(s) & 31) } else { r }),
        Kind::Shift => r & 31,
        Kind::Divisor => (r >> (random(s) & 31)).max(1),
        Kind::Whole => {
            if i == 0 {
                1 << 24
            } else {
                r >> 8
            }
        }
        Kind::Counting => match i {
            0 => (-0.5f32).to_bits(),
            1 => 4294967040f32.to_bits(),
            _ => f32::from_bits(r % 0x4F80_0000).to_bits(),
        },
        Kind::Turn => {
            if i == 0 {
                1f32.to_bits()
            } else {
                ((r >> 8) as f32 / 16_777_216.0).to_bits()
            }
        }
        Kind::Modest => ((r as f64 / 2f64.powi(32) * 200.0 - 100.0) as f32).to_bits(),
        Kind::Positive => 0x0080_0000 + r % (0x7F80_0000 - 0x0080_0000),
    }
}

pub fn inputs(c: &Case, n: usize, seed: u64) -> Vec<Vec<u32>> {
    let mut s = seed;
    let mut v: Vec<Vec<u32>> = (0..3).map(|_| Vec::with_capacity(n)).collect();
    for i in 0..n {
        for (t, v) in v.iter_mut().enumerate() {
            v.push(number(c.kinds[t], i, t, &mut s));
        }
    }
    v
}

/// Fits inputs to the program, which lists only buffers it uses.
fn arrange(p: &Program, v: &[Vec<u32>]) -> Vec<Vec<u32>> {
    p.buffers
        .iter()
        .map(|b| match b.name.as_str() {
            "a" => v[0].clone(),
            "b" => v[1].clone(),
            "c" => v[2].clone(),
            _ => vec![0; v[0].len()],
        })
        .collect()
}

#[derive(Debug)]
pub struct Verdict {
    pub name: String,
    pub tried: usize,
    pub wrong: usize,
    /** inputs, wanted, got */
    pub first: Option<([u32; 3], u32, u32)>,
}

pub fn compare(
    d: &dyn Device,
    c: &Case,
    n: usize,
    tiny: Tiny,
    seed: u64,
) -> Result<Verdict, String> {
    let v = inputs(c, n, seed);
    let b = arrange(&c.program, &v);
    let out = c.program.buffer("out").expect("tests write out");
    let want = run_once(&Reference(tiny), &c.program, &b, n as u32)?.swap_remove(out);
    let got = run_once(d, &c.program, &b, n as u32)?.swap_remove(out);
    let ty = if c.float { Ty::F32 } else { Ty::U32 };
    let bad: Vec<usize> = (0..n).filter(|&i| !same(ty, want[i], got[i])).collect();
    Ok(Verdict {
        name: c.name.clone(),
        tried: n,
        wrong: bad.len(),
        first: bad.first().map(|&i| ([v[0][i], v[1][i], v[2][i]], want[i], got[i])),
    })
}

/// What the device does with subnormal numbers: the setting under which most
/// of add, multiply and compare agree.
pub fn tiny(d: &dyn Device) -> Result<Tiny, String> {
    let mut wrong = [0, 0];
    for c in
        cases().iter().filter(|c| ["add", "multiply", "divide", "less"].contains(&c.name.as_str()))
    {
        for (w, t) in wrong.iter_mut().zip([Tiny::Keep, Tiny::Flush]) {
            *w += compare(d, c, 30_000, t, 1)?.wrong;
        }
    }
    Ok(if wrong[0] <= wrong[1] { Tiny::Keep } else { Tiny::Flush })
}
