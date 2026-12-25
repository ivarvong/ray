//! Program in, equivalent program out. Fusing multiply and add happens here,
//! once, so that every backend rounds in the same places and drivers are told
//! to leave arithmetic alone.

use crate::ir::*;
use std::collections::HashMap;

pub fn tidy(mut p: Program) -> Program {
    for f in &mut p.funcs {
        trim(f);
        fuse(f);
        trim(f);
    }
    p
}

fn count(f: &Func) -> Vec<u32> {
    let mut n = vec![0; f.types.len()];
    f.body.uses(&mut |i| n[i as usize] += 1);
    n
}

/// a·b + c becomes one fused step when nothing else needs a·b.
fn fuse(f: &mut Func) {
    let n = count(f);
    let mut made: HashMap<Id, Op> = HashMap::new();
    f.body.each(&mut |s| {
        if let Stmt::Let(i, op) = s {
            made.insert(*i, *op);
        }
    });
    // A product that only this use reads.
    let product = |i: Id| match (n[i as usize], made.get(&i)) {
        (1, Some(&Op::Bin(Bin::Mul, a, b))) => Some((a, b)),
        _ => None,
    };
    rewrite(&mut f.body, &mut f.types, &product);
}

fn rewrite(b: &mut Block, types: &mut Vec<Ty>, product: &dyn Fn(Id) -> Option<(Id, Id)>) {
    let mut out = Vec::with_capacity(b.stmts.len());
    for mut s in std::mem::take(&mut b.stmts) {
        match &mut s {
            Stmt::If { then, other, .. } => {
                rewrite(then, types, product);
                rewrite(other, types, product);
            }
            Stmt::Loop { body, .. } => rewrite(body, types, product),
            Stmt::Turns { cases, .. } => cases.iter_mut().for_each(|c| rewrite(c, types, product)),
            Stmt::Let(_, op) => {
                let mut flip = |i: Id| {
                    types.push(Ty::F32);
                    let id = types.len() as Id - 1;
                    out.push(Stmt::Let(id, Op::Un(Un::Neg, i)));
                    id
                };
                match *op {
                    Op::Bin(Bin::Add, x, y) => {
                        if let Some((a, b)) = product(y) {
                            *op = Op::Fma(a, b, x);
                        } else if let Some((a, b)) = product(x) {
                            *op = Op::Fma(a, b, y);
                        }
                    }
                    Op::Bin(Bin::Sub, x, y) => {
                        if let Some((a, b)) = product(y) {
                            *op = Op::Fma(flip(a), b, x);
                        } else if let Some((a, b)) = product(x) {
                            *op = Op::Fma(a, b, flip(y));
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        out.push(s);
    }
    b.stmts = out;
}

/// Drops results nobody reads, until there are none.
fn trim(f: &mut Func) {
    loop {
        let n = count(f);
        if !sweep(&mut f.body, &n) {
            return;
        }
    }
}
fn sweep(b: &mut Block, n: &[u32]) -> bool {
    let before = b.stmts.len();
    let idle = |ids: &[Id]| ids.iter().all(|&i| n[i as usize] == 0);
    b.stmts.retain(|s| match s {
        Stmt::Let(i, _) => n[*i as usize] != 0,
        Stmt::If { then, other, out, .. } => {
            !(idle(out) && then.stmts.is_empty() && other.stmts.is_empty())
        }
        _ => true,
    });
    let mut changed = b.stmts.len() != before;
    for s in &mut b.stmts {
        match s {
            Stmt::If { then, other, .. } => {
                changed |= sweep(then, n);
                changed |= sweep(other, n);
            }
            Stmt::Loop { body, .. } => changed |= sweep(body, n),
            Stmt::Turns { cases, .. } => {
                for c in cases {
                    changed |= sweep(c, n);
                }
            }
            _ => {}
        }
    }
    changed
}

/// Turns as a plain loop of ifs, for backends that run them no other way.
pub fn plain(p: &Program) -> Program {
    let mut p = p.clone();
    for f in &mut p.funcs {
        flatten(&mut f.body, &mut f.types);
    }
    p
}
fn flatten(b: &mut Block, types: &mut Vec<Ty>) {
    for s in &mut b.stmts {
        match s {
            Stmt::If { then, other, .. } => {
                flatten(then, types);
                flatten(other, types);
            }
            Stmt::Loop { body, .. } => flatten(body, types),
            Stmt::Turns { init, params, cases, out, .. } => {
                cases.iter_mut().for_each(|c| flatten(c, types));
                let kinds: Vec<Ty> = params.iter().map(|&i| types[i as usize]).collect();
                let mut fresh = |t: Ty| {
                    types.push(t);
                    types.len() as Id - 1
                };
                let count = cases.len() as u32;
                let state = params[0];
                let mut rest = cases.pop().expect("turns have a case");
                for (k, then) in std::mem::take(cases).into_iter().enumerate().rev() {
                    let (n, is) = (fresh(Ty::U32), fresh(Ty::Bool));
                    let out: Vec<Id> = kinds.iter().map(|&t| fresh(t)).collect();
                    rest = Block {
                        stmts: vec![
                            Stmt::Let(n, Op::Const(Ty::U32, k as u32)),
                            Stmt::Let(is, Op::Bin(Bin::IEq, state, n)),
                            Stmt::If { cond: is, then, other: rest, out: out.clone() },
                        ],
                        yields: out,
                    };
                }
                let (n, go) = (fresh(Ty::U32), fresh(Ty::Bool));
                rest.stmts.push(Stmt::Let(n, Op::Const(Ty::U32, count)));
                rest.stmts.push(Stmt::Let(go, Op::Bin(Bin::ILt, rest.yields[0], n)));
                rest.yields.insert(0, go);
                *s = Stmt::Loop {
                    init: std::mem::take(init),
                    params: std::mem::take(params),
                    body: rest,
                    out: std::mem::take(out),
                };
            }
            _ => {}
        }
    }
}
