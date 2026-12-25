//! WGSL, the GPU language of browsers, from a checked program.
//!
//! WGSL lets a browser fuse, reorder and drop float steps, take it that there
//! is no infinity and nothing that is not a number, be off in the last place
//! when it divides, and turn subnormals to zero. An iPhone's does all of that
//! but fuse (December 2026). It offers no way to forbid it. So there are two ways to
//! write a kernel, `Care`: at the browser's own habits, for speed, and by steps it
//! cannot see through, for the interpreter's bits.
//!
//! Where a program needs infinity as a number, the largest finite one stands in, and
//! whether something is less than infinity is asked of its bits.
//!
//! Browsers allow few buffers, phones as few as eight. So all inputs lie one
//! after another in one, `given`, and `head` says where each starts:
//!
//! | Binding | Holds |
//! |---|---|
//! | 0, uniform | word 0: how many items; word 1: zero; word 2 + i: where the i-th input starts, in words |
//! | 1, read | the inputs, as `inputs` lists them |
//! | 2 and up | the outputs, in the program's order |

use crate::ir::*;
use std::fmt::Write;

/// Items per workgroup. Whole groups run, and items past the last do nothing.
pub const GROUP: u32 = 64;
/// No loop goes round more often than this, so that a chip that adds wrongly
/// cannot hang a phone. Ours stay far below.
pub const FUSE: u32 = 1 << 20;

/// Which of the program's buffers are inputs, in the order of `head`.
pub fn inputs(p: &Program) -> Vec<usize> {
    (0..p.buffers.len()).filter(|&i| !p.buffers[i].output).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Care {
    /** as the browser likes it */
    Fast,
    /** the interpreter's bits, but for subnormals. `fused` says that its fma
    rounds once; if not, that is built from single steps too */
    Exact { fused: bool },
}

/// Word 1 of `head` must be 0; a compiler cannot know that it is.
pub fn emit(p: &Program, care: Care) -> String {
    let mut place = vec![0; p.buffers.len()];
    for (k, i) in inputs(p).into_iter().enumerate() {
        place[i] = k + 2;
    }
    let mut s = String::new();
    let _ = writeln!(
        s,
        "@group(0) @binding(0) var<uniform> head: array<vec4<u32>, {}>;",
        (inputs(p).len() + 2).div_ceil(4)
    );
    let _ = writeln!(s, "@group(0) @binding(1) var<storage, read> given: array<u32>;");
    for (k, b) in p.buffers.iter().filter(|b| b.output).enumerate() {
        let _ = writeln!(
            s,
            "@group(0) @binding({}) var<storage, read_write> b_{}: array<{}>;",
            k + 2,
            b.name,
            ty(b.ty)
        );
    }
    if p.funcs.iter().any(|f| {
        let mut any = false;
        f.body.each(&mut |s| any |= matches!(s, Stmt::Let(_, Op::Bin(Bin::IMulHigh, ..))));
        any
    }) {
        s += MUL_HIGH;
    }
    if let Care::Exact { fused } = care {
        s += EXACT;
        s += if fused {
            "fn fma_(a: f32, b: f32, c: f32) -> f32 { return hold(fma(a, b, c)); }\n"
        } else {
            FUSED
        };
        s += DIVIDE;
    }
    let w = Writer { p, place, care };
    for f in &p.funcs[..p.funcs.len() - 1] {
        let results: Vec<Ty> = f.body.yields.iter().map(|&y| f.types[y as usize]).collect();
        let args = f
            .params
            .iter()
            .map(|&a| format!("v{a}: {}", ty(f.types[a as usize])))
            .collect::<Vec<_>>()
            .join(", ");
        if results.is_empty() {
            let _ = write!(s, "\nfn k_{}({args}) {{\n", f.name);
        } else {
            let fields = results
                .iter()
                .enumerate()
                .map(|(k, t)| format!("r{k}: {}", ty(*t)))
                .collect::<Vec<_>>()
                .join(", ");
            let _ = write!(
                s,
                "\nstruct k_{0}_out {{ {fields} }}\nfn k_{0}({args}) -> k_{0}_out {{\n",
                f.name
            );
        }
        w.body(f, &mut s);
        if !results.is_empty() {
            let _ = writeln!(
                s,
                "    return k_{}_out({});",
                f.name,
                f.body.yields.iter().map(|i| format!("v{i}")).collect::<Vec<_>>().join(", ")
            );
        }
        s += "}\n";
    }
    let main = p.entry();
    let _ = write!(s, "\n@compute @workgroup_size({GROUP}) fn main(@builtin(global_invocation_id) id: vec3<u32>) {{\n    let v{}: u32 = id.x;\n    if (id.x >= head[0].x) {{ return; }}\n", main.params[0]);
    w.body(main, &mut s);
    s += "}\n";
    s
}

/// The upper half of a product, from four of 16 bits.
const MUL_HIGH: &str = "
fn mul_high(a: u32, b: u32) -> u32 {
    let al = a & 0xffffu; let ah = a >> 16u; let bl = b & 0xffffu; let bh = b >> 16u;
    let low = al * bl; let m = ah * bl + (low >> 16u); let n = al * bh + (m & 0xffffu);
    return ah * bh + (m >> 16u) + (n >> 16u);
}
";

/// Single steps are right in the browsers we know, so what is left is to keep
/// each apart: its result goes through an exclusive or with a zero from `head`.
/// What a comparison says does too, or "not less" might become "greater or equal",
/// which is another thing where there is no number.
const EXACT: &str = "
fn hold(x: f32) -> f32 { return bitcast<f32>(bitcast<u32>(x) ^ head[0].y); }
fn told(x: bool) -> bool { return (select(0u, 1u, x) ^ head[0].y) != 0u; }
fn lt(a: f32, b: f32) -> bool { return told(a < b); }
fn le(a: f32, b: f32) -> bool { return told(a <= b); }
fn eq(a: f32, b: f32) -> bool { return told(a == b); }
fn add(a: f32, b: f32) -> f32 { return hold(a + b); }
fn sub(a: f32, b: f32) -> f32 { return hold(a - b); }
fn mul(a: f32, b: f32) -> f32 { return hold(a * b); }
fn minus(a: f32) -> f32 { return bitcast<f32>(bitcast<u32>(a) ^ 0x80000000u); }
fn plain(x: f32) -> bool { let e = (bitcast<u32>(x) >> 23u) & 255u; return e != 0u && e != 255u; }
fn exponent(x: f32) -> i32 { return i32((bitcast<u32>(x) >> 23u) & 255u) - 127; }
fn with_exponent(x: f32, n: i32) -> f32 { return bitcast<f32>(((bitcast<u32>(x) & 0x807fffffu) | (u32(n + 127) << 23u)) ^ head[0].y); }
fn two_to(n: i32) -> f32 { return bitcast<f32>((u32(clamp(n, -126, 127) + 127) << 23u) ^ head[0].y); }
";
/// a·b + c rounded once: the product and the sums without loss (Dekker 1971, Knuth),
/// what they leave over rounded to odd, then one rounding (Boldo & Melquiond 2008).
/// The product's exponents are taken out first. A `c` far above it is the answer;
/// one far below only says which way a tie goes, so it need not be smaller than that.
const FUSED: &str = "
struct Two { hi: f32, lo: f32 }
fn sum(a: f32, b: f32) -> Two { let s = add(a, b); let t = sub(s, a); return Two(s, add(sub(a, sub(s, t)), sub(b, t))); }
fn fma_(a: f32, b: f32, c: f32) -> f32 {
    let none = (bitcast<u32>(c) << 1u) == 0u;
    if (!plain(a) || !plain(b) || !(none || plain(c))) { return hold(fma(a, b, c)); }
    let n = exponent(a) + exponent(b); let m = exponent(c) - n;
    if (!none && m > 100) { return c; }
    let x = with_exponent(a, 0); let y = with_exponent(b, 0);
    var w = c;
    if (!none) { w = with_exponent(c, max(m, -100)); }
    let p = mul(x, y);
    let xh = bitcast<f32>((bitcast<u32>(x) & 0xfffff000u) ^ head[0].y); let xl = sub(x, xh);
    let yh = bitcast<f32>((bitcast<u32>(y) & 0xfffff000u) ^ head[0].y); let yl = sub(y, yh);
    let e = add(add(add(sub(mul(xh, yh), p), mul(xh, yl)), mul(xl, yh)), mul(xl, yl));
    let u = sum(w, e); let v = sum(p, u.hi); let z = sum(u.lo, v.lo);
    var o = bitcast<u32>(z.hi);
    if ((bitcast<u32>(z.lo) << 1u) != 0u && (o & 1u) == 0u) { o = select(o - 1u, o + 1u, (bitcast<u32>(z.lo) >> 31u) == (o >> 31u)); }
    let r = add(v.hi, bitcast<f32>(o ^ head[0].y)); let h = n / 2;
    return mul(mul(r, two_to(h)), two_to(n - h));
}
";
/// Quotients and roots off by a last place or so, put right by what they leave over
/// (Markstein 1990), with exponents taken out first. Our sums fuse nothing, so this
/// is where most of an exact kernel's fused steps are.
const DIVIDE: &str = "
fn div(a: f32, b: f32) -> f32 {
    if (!plain(a) || !plain(b)) { return hold(a / b); }
    let m = with_exponent(a, 0); let d = with_exponent(b, 0);
    let one = hold(1.0); let q = hold(m / d); var r = hold(one / d);
    r = fma_(r, fma_(minus(d), r, one), r);
    let best = fma_(fma_(minus(d), q, m), r, q);
    let n = exponent(a) - exponent(b); let h = n / 2;
    return mul(mul(best, two_to(h)), two_to(n - h));
}
fn root(a: f32) -> f32 {
    if (!plain(a) || bitcast<u32>(a) >= 0x80000000u) { return hold(sqrt(a)); }
    let e = exponent(a); let odd = e & 1; let m = with_exponent(a, odd);
    let s = hold(sqrt(m));
    var best = fma_(fma_(minus(s), s, m), hold(0.5 / s), s);
    // A root may lie closer to halfway between two floats than that can tell; its
    // product with a neighbour does tell (Tuckerman's test).
    let under = bitcast<f32>(bitcast<u32>(best) - 1u); let over = bitcast<f32>(bitcast<u32>(best) + 1u);
    if (fma_(best, under, minus(m)) >= 0.0) { best = under; } else if (fma_(best, over, minus(m)) < 0.0) { best = over; }
    return mul(best, two_to((e - odd) / 2));
}
";

fn ty(t: Ty) -> &'static str {
    match t {
        Ty::F32 => "f32",
        Ty::U32 => "u32",
        Ty::Bool => "bool",
    }
}

struct Writer<'a> {
    p: &'a Program,
    /** in `head`, for inputs */
    place: Vec<usize>,
    care: Care,
}

/// The function's `var`s. Everything else is a `let`, for Apple's browsers allow a
/// function 8,192 bytes of them, all scopes added up. So a variable is held only from
/// the start of an `if` or a loop to its end, where its value goes into a `let`, and
/// then serves the next.
#[derive(Default)]
struct Slots {
    free: [Vec<String>; 3],
    made: String,
    count: [usize; 3],
}
impl Slots {
    fn take(&mut self, t: Ty) -> String {
        let k = t as usize;
        self.free[k].pop().unwrap_or_else(|| {
            let name = format!(
                "{}{}",
                ["xf", "xu", "xb"][match t {
                    Ty::F32 => 0,
                    Ty::U32 => 1,
                    Ty::Bool => 2,
                }],
                self.count[k]
            );
            self.count[k] += 1;
            let _ = writeln!(self.made, " var {name}: {};", ty(t));
            name
        })
    }
    fn give(&mut self, t: Ty, name: String) {
        self.free[t as usize].push(name);
    }
}

impl Writer<'_> {
    fn body(&self, f: &Func, s: &mut String) {
        for (i, (t, n)) in f.arrays.iter().enumerate() {
            let _ = writeln!(s, " var a{i}: array<{}, {n}>;", ty(*t));
        }
        let mut endless = vec![];
        f.body.each(&mut |x| {
            if let Stmt::Let(i, Op::Const(Ty::F32, v)) = x {
                if *v == f32::INFINITY.to_bits() {
                    endless.push(*i);
                }
            }
        });
        let (mut slots, mut text) = (Slots::default(), String::new());
        self.block(f, &endless, &f.body, 1, &mut slots, &mut text);
        *s += &slots.made;
        *s += &text;
    }

    fn block(
        &self,
        f: &Func,
        endless: &[Id],
        b: &Block,
        depth: usize,
        slots: &mut Slots,
        s: &mut String,
    ) {
        // One space a level: these are read by browsers, at a megabyte each.
        let pad = " ".repeat(depth);
        let inner = " ".repeat(depth + 1);
        let kind = |i: &Id| f.types[*i as usize];
        // Sources are all `let`s, so the order does not matter.
        let assign = |from: &[Id], to: &[String], pad: &str, s: &mut String| {
            for (a, d) in from.iter().zip(to) {
                let _ = writeln!(s, "{pad}{d} = v{a};");
            }
        };
        // Out of the variables, which are then free again.
        let end = |out: &[Id], held: Vec<String>, slots: &mut Slots, s: &mut String| {
            for (o, x) in out.iter().zip(held) {
                let _ = writeln!(s, "{pad}let v{o} = {x};");
                slots.give(kind(o), x);
            }
        };
        for x in &b.stmts {
            match x {
                Stmt::Let(i, op) => {
                    let _ = writeln!(
                        s,
                        "{pad}let v{i}: {} = {};",
                        ty(kind(i)),
                        self.expression(op, endless)
                    );
                }
                Stmt::Store { buffer, at, value } => {
                    let _ = writeln!(
                        s,
                        "{pad}b_{}[v{at}] = v{value};",
                        self.p.buffers[*buffer as usize].name
                    );
                }
                Stmt::Put { array, at, value } => {
                    let _ = writeln!(s, "{pad}a{array}[v{at}] = v{value};");
                }
                Stmt::If { cond, then, other, out } => {
                    let held: Vec<String> = out.iter().map(|o| slots.take(kind(o))).collect();
                    let _ = writeln!(s, "{pad}if (v{cond}) {{");
                    self.block(f, endless, then, depth + 1, slots, s);
                    assign(&then.yields, &held, &inner, s);
                    if !other.stmts.is_empty() || !out.is_empty() {
                        let _ = writeln!(s, "{pad}}} else {{");
                        self.block(f, endless, other, depth + 1, slots, s);
                        assign(&other.yields, &held, &inner, s);
                    }
                    let _ = writeln!(s, "{pad}}}");
                    end(out, held, slots, s);
                }
                Stmt::Loop { init, params, .. } | Stmt::Turns { init, params, .. } => {
                    let held: Vec<String> = params.iter().map(|o| slots.take(kind(o))).collect();
                    let round = slots.take(Ty::U32);
                    assign(init, &held, &pad, s);
                    let _ = writeln!(s, "{pad}{round} = 0u;\n{pad}loop {{");
                    for (v, x) in params.iter().zip(&held) {
                        let _ = writeln!(s, "{inner}let v{v} = {x};");
                    }
                    // What stays as it was needs no word.
                    let next = |yields: &[Id], pad: &str, s: &mut String| {
                        for ((a, v), d) in yields.iter().zip(params).zip(&held) {
                            if a != v {
                                let _ = writeln!(s, "{pad}{d} = v{a};");
                            }
                        }
                    };
                    let (go, out) = match x {
                        Stmt::Loop { body, out, .. } => {
                            self.block(f, endless, body, depth + 1, slots, s);
                            next(&body.yields[1..], &inner, s);
                            (format!("v{}", body.yields[0]), out)
                        }
                        Stmt::Turns { cases, out, .. } => {
                            let _ = writeln!(s, "{inner}switch (v{}) {{", params[0]);
                            for (k, c) in cases.iter().enumerate() {
                                if k + 1 < cases.len() {
                                    let _ = writeln!(s, "{inner}case {k}u: {{");
                                } else {
                                    let _ = writeln!(s, "{inner}default: {{");
                                }
                                self.block(f, endless, c, depth + 2, slots, s);
                                next(&c.yields, &" ".repeat(depth + 2), s);
                                let _ = writeln!(s, "{inner}}}");
                            }
                            let _ = writeln!(s, "{inner}}}");
                            (format!("{} < {}u", held[0], cases.len()), out)
                        }
                        _ => unreachable!(),
                    };
                    let _ = writeln!(s, "{inner}{round} += 1u;\n{inner}if (!({go}) || {round} >= {FUSE}u) {{ break; }}\n{pad}}}");
                    slots.give(Ty::U32, round);
                    end(out, held, slots, s);
                }
                Stmt::Call { func, args, out } => {
                    let name = &self.p.funcs[*func as usize].name;
                    let all = args.iter().map(|a| format!("v{a}")).collect::<Vec<_>>().join(", ");
                    let Some(first) = out.first() else {
                        let _ = writeln!(s, "{pad}k_{name}({all});");
                        continue;
                    };
                    // The first result names the bundle, so it is unique in the function.
                    let _ = writeln!(s, "{pad}let c{first} = k_{name}({all});");
                    for (k, o) in out.iter().enumerate() {
                        let _ = writeln!(s, "{pad}let v{o} = c{first}.r{k};");
                    }
                }
            }
        }
    }

    /// `endless` are the names of infinity here.
    fn expression(&self, op: &Op, endless: &[Id]) -> String {
        if let Op::Bin(Bin::Lt, a, b) = *op {
            // Of a size: not infinite, not its stand-in, and a number.
            if endless.contains(&b) {
                return format!("bitcast<i32>(v{a}) < 0x7f7fffff");
            }
        }
        if self.care != Care::Fast {
            match *op {
                Op::Const(Ty::F32, _) => return format!("hold({})", self.plain(op)),
                Op::Fma(a, b, c) => return format!("fma_(v{a}, v{b}, v{c})"),
                Op::Un(Un::Sqrt, a) => return format!("root(v{a})"),
                Op::Bin(o, a, b) => {
                    if let Some(f) = match o {
                        Bin::Add => Some("add"),
                        Bin::Sub => Some("sub"),
                        Bin::Mul => Some("mul"),
                        Bin::Div => Some("div"),
                        Bin::Lt => Some("lt"),
                        Bin::Le => Some("le"),
                        Bin::Eq => Some("eq"),
                        _ => None,
                    } {
                        return format!("{f}(v{a}, v{b})");
                    }
                }
                _ => {}
            }
        }
        self.plain(op)
    }

    fn plain(&self, op: &Op) -> String {
        let pair = |o: &str, a: Id, b: Id| format!("v{a} {o} v{b}");
        match *op {
            // By their bits, so nothing is lost in print.
            Op::Const(Ty::F32, v) => {
                let x = f32::from_bits(v);
                let x = if x.is_nan() { x } else { x.clamp(f32::MIN, f32::MAX) };
                format!("bitcast<f32>({:#010x}u)", x.to_bits())
            }
            Op::Const(Ty::U32, v) => format!("{v}u"),
            Op::Const(Ty::Bool, v) => (v != 0).to_string(),
            Op::Fma(a, b, c) => format!("fma(v{a}, v{b}, v{c})"),
            Op::Select(c, a, b) => format!("select(v{b}, v{a}, v{c})"),
            Op::Load(b, i) => {
                let (at, x) = (self.place[b as usize], &self.p.buffers[b as usize]);
                let word =
                    format!("given[head[{}].{} + v{i}]", at / 4, ["x", "y", "z", "w"][at % 4]);
                if x.ty == Ty::F32 {
                    format!("bitcast<f32>({word})")
                } else {
                    word
                }
            }
            Op::Get(a, i) => format!("a{a}[v{i}]"),
            Op::Un(o, a) => match o {
                Un::Neg => format!("bitcast<f32>(bitcast<u32>(v{a}) ^ 0x80000000u)"),
                Un::Abs => format!("bitcast<f32>(bitcast<u32>(v{a}) & 0x7fffffffu)"),
                Un::Sqrt => format!("sqrt(v{a})"),
                Un::Floor => format!("floor(v{a})"),
                Un::Not => format!("!v{a}"),
                Un::Flip => format!("~v{a}"),
                Un::CountOnes => format!("countOneBits(v{a})"),
                Un::LeadingZeros => format!("countLeadingZeros(v{a})"),
                Un::ReverseBits => format!("reverseBits(v{a})"),
                Un::ToF32 => format!("f32(v{a})"),
                Un::ToU32 => format!("u32(v{a})"),
                Un::AsF32 => format!("bitcast<f32>(v{a})"),
                Un::AsU32 => format!("bitcast<u32>(v{a})"),
            },
            Op::Bin(o, a, b) => match o {
                Bin::Add | Bin::IAdd => pair("+", a, b),
                Bin::Sub | Bin::ISub => pair("-", a, b),
                Bin::Mul | Bin::IMul => pair("*", a, b),
                Bin::Div | Bin::IDiv => pair("/", a, b),
                Bin::IMulHigh => format!("mul_high(v{a}, v{b})"),
                Bin::IRem => pair("%", a, b),
                Bin::IAnd => pair("&", a, b),
                Bin::IOr => pair("|", a, b),
                Bin::IXor => pair("^", a, b),
                Bin::Shl => pair("<<", a, b),
                Bin::Shr => pair(">>", a, b),
                Bin::Lt | Bin::ILt => pair("<", a, b),
                Bin::Le | Bin::ILe => pair("<=", a, b),
                Bin::Eq | Bin::IEq => pair("==", a, b),
                Bin::And => pair("&&", a, b),
                Bin::Or => pair("||", a, b),
            },
        }
    }
}
