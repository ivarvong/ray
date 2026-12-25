//! Metal Shading Language source from a checked program.
//!
//! Metal reorders and fuses float math unless told not to, so the source turns
//! that off itself and names the precise functions. Checked against the Metal
//! 4.1 specification: section 1.6.3 for the switches, table 8.1 for rounding.
//! Our function names start with `k_`, so none meets one of Metal's.

use crate::ir::*;
use std::fmt::Write;

const HEAD: &str = "#include <metal_stdlib>\nusing namespace metal;\n";
const EXACT: &str = "#pragma METAL fp math_mode(safe)\n#pragma METAL fp contract(off)\n";

/// Not `exact` leaves arithmetic to Metal's own habits, only to learn what
/// exactness costs. Such a kernel's answers are nobody's reference.
pub fn emit(p: &Program, exact: bool) -> String {
    let p = &crate::passes::plain(p);
    let reach = p.reach();
    let mut s = String::from(HEAD);
    if exact {
        s += EXACT;
    }
    for (i, f) in p.funcs[..p.funcs.len() - 1].iter().enumerate() {
        let results: Vec<Ty> = f.body.yields.iter().map(|&y| f.types[y as usize]).collect();
        let _ = write!(s, "\nstruct k_{}_out {{", f.name);
        for (k, t) in results.iter().enumerate() {
            let _ = write!(s, " {} r{k};", ty(*t));
        }
        let _ = write!(s, " }};\nk_{0}_out k_{0}(", f.name);
        let args = f.params.iter().map(|&a| format!("{} v{a}", ty(f.types[a as usize])));
        s += &args.chain(reach[i].iter().map(|&b| parameter(p, b))).collect::<Vec<_>>().join(", ");
        s += ") {\n";
        body(p, f, &reach, &mut s);
        let _ = write!(s, "    return {{ {} }};\n}}\n", list(&f.body.yields));
    }
    let main = p.entry();
    let _ = write!(s, "\nkernel void k_{}(", main.name);
    for (b, _) in p.buffers.iter().enumerate() {
        let _ = write!(s, "{} [[buffer({b})]], ", parameter(p, b as u32));
    }
    let _ = writeln!(s, "uint v{} [[thread_position_in_grid]]) {{", main.params[0]);
    body(p, main, &reach, &mut s);
    s += "}\n";
    if exact {
        s
    } else {
        s.replace("precise::", "")
    }
}

fn ty(t: Ty) -> &'static str {
    match t {
        Ty::F32 => "float",
        Ty::U32 => "uint",
        Ty::Bool => "bool",
    }
}
fn parameter(p: &Program, b: u32) -> String {
    let x = &p.buffers[b as usize];
    format!("device {}{}* b_{}", if x.output { "" } else { "const " }, ty(x.ty), x.name)
}
fn list(ids: &[Id]) -> String {
    ids.iter().map(|i| format!("v{i}")).collect::<Vec<_>>().join(", ")
}

fn body(p: &Program, f: &Func, reach: &[Vec<u32>], s: &mut String) {
    for (i, (t, n)) in f.arrays.iter().enumerate() {
        let _ = writeln!(s, "    {} a{i}[{n}];", ty(*t));
    }
    block(p, f, reach, &f.body, 1, s);
}

fn block(p: &Program, f: &Func, reach: &[Vec<u32>], b: &Block, depth: usize, s: &mut String) {
    let pad = "    ".repeat(depth);
    let t = |i: &Id| ty(f.types[*i as usize]);
    // Assignments that act as if all sources were read first.
    let assign = |from: &[Id], to: &[Id], pad: &str, s: &mut String| {
        if (0..to.len()).any(|i| from[i + 1..].contains(&to[i])) {
            for (a, d) in from.iter().zip(to) {
                let _ = writeln!(s, "{pad}{} t{d} = v{a};", t(d));
            }
            for d in to {
                let _ = writeln!(s, "{pad}v{d} = t{d};");
            }
        } else {
            for (a, d) in from.iter().zip(to) {
                if a != d {
                    let _ = writeln!(s, "{pad}v{d} = v{a};");
                }
            }
        }
    };
    for x in &b.stmts {
        match x {
            Stmt::Let(i, op) => {
                let _ = writeln!(s, "{pad}{} v{i} = {};", t(i), expression(p, op));
            }
            Stmt::Store { buffer, at, value } => {
                let _ =
                    writeln!(s, "{pad}b_{}[v{at}] = v{value};", p.buffers[*buffer as usize].name);
            }
            Stmt::Put { array, at, value } => {
                let _ = writeln!(s, "{pad}a{array}[v{at}] = v{value};");
            }
            Stmt::If { cond, then, other, out } => {
                for o in out {
                    let _ = writeln!(s, "{pad}{} v{o};", t(o));
                }
                let _ = writeln!(s, "{pad}if (v{cond}) {{");
                block(p, f, reach, then, depth + 1, s);
                assign(&then.yields, out, &"    ".repeat(depth + 1), s);
                if !other.stmts.is_empty() || !out.is_empty() {
                    let _ = writeln!(s, "{pad}}} else {{");
                    block(p, f, reach, other, depth + 1, s);
                    assign(&other.yields, out, &"    ".repeat(depth + 1), s);
                }
                let _ = writeln!(s, "{pad}}}");
            }
            Stmt::Loop { init, params, body, out } => {
                for (v, i) in params.iter().zip(init) {
                    let _ = writeln!(s, "{pad}{} v{v} = v{i};", t(v));
                }
                let _ = writeln!(s, "{pad}while (true) {{");
                block(p, f, reach, body, depth + 1, s);
                let inner = "    ".repeat(depth + 1);
                let _ = writeln!(s, "{inner}bool go{0} = v{0};", body.yields[0]);
                assign(&body.yields[1..], params, &inner, s);
                let _ = writeln!(s, "{inner}if (!go{}) break;\n{pad}}}", body.yields[0]);
                for (o, v) in out.iter().zip(params) {
                    let _ = writeln!(s, "{pad}{} v{o} = v{v};", t(o));
                }
            }
            Stmt::Turns { .. } => unreachable!("turns were made plain"),
            Stmt::Call { func, args, out } => {
                let g = &p.funcs[*func as usize];
                let all: Vec<String> = args
                    .iter()
                    .map(|a| format!("v{a}"))
                    .chain(
                        reach[*func as usize]
                            .iter()
                            .map(|&b| format!("b_{}", p.buffers[b as usize].name)),
                    )
                    .collect();
                let Some(first) = out.first() else {
                    let _ = writeln!(s, "{pad}k_{}({});", g.name, all.join(", "));
                    continue;
                };
                // The first result names the bundle, so it is unique in the function.
                let name = format!("c{first}");
                let _ =
                    writeln!(s, "{pad}k_{}_out {name} = k_{}({});", g.name, g.name, all.join(", "));
                for (k, o) in out.iter().enumerate() {
                    let _ = writeln!(s, "{pad}{} v{o} = {name}.r{k};", t(o));
                }
            }
        }
    }
}

fn expression(p: &Program, op: &Op) -> String {
    let pair = |o: &str, a: Id, b: Id| format!("v{a} {o} v{b}");
    match *op {
        // Floats go by their bits, so nothing is lost in print.
        Op::Const(Ty::F32, v) => {
            format!("as_type<float>({v:#010x}u) /* {:?} */", f32::from_bits(v))
        }
        Op::Const(Ty::U32, v) => format!("{v}u"),
        Op::Const(Ty::Bool, v) => (v != 0).to_string(),
        Op::Fma(a, b, c) => format!("fma(v{a}, v{b}, v{c})"),
        Op::Select(c, a, b) => format!("v{c} ? v{a} : v{b}"),
        Op::Load(b, i) => format!("b_{}[v{i}]", p.buffers[b as usize].name),
        Op::Get(a, i) => format!("a{a}[v{i}]"),
        Op::Un(o, a) => match o {
            Un::Neg => format!("as_type<float>(as_type<uint>(v{a}) ^ 0x80000000u)"),
            Un::Abs => format!("as_type<float>(as_type<uint>(v{a}) & 0x7fffffffu)"),
            Un::Sqrt => format!("precise::sqrt(v{a})"),
            Un::Floor => format!("floor(v{a})"),
            Un::Not => format!("!v{a}"),
            Un::Flip => format!("~v{a}"),
            Un::CountOnes => format!("popcount(v{a})"),
            Un::LeadingZeros => format!("clz(v{a})"),
            Un::ReverseBits => format!("reverse_bits(v{a})"),
            Un::ToF32 => format!("float(v{a})"),
            Un::ToU32 => format!("uint(v{a})"),
            Un::AsF32 => format!("as_type<float>(v{a})"),
            Un::AsU32 => format!("as_type<uint>(v{a})"),
        },
        Op::Bin(o, a, b) => match o {
            Bin::Add | Bin::IAdd => pair("+", a, b),
            Bin::Sub | Bin::ISub => pair("-", a, b),
            Bin::Mul | Bin::IMul => pair("*", a, b),
            Bin::Div | Bin::IDiv => pair("/", a, b),
            Bin::IMulHigh => format!("mulhi(v{a}, v{b})"),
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
