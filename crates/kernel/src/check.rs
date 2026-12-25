//! Accepts a program or says what is wrong with it. Backends rely on this and
//! repeat none of it, so data from anywhere must pass here first.

use crate::ir::*;

struct Checker<'a> {
    program: &'a Program,
    at: usize,
    func: &'a Func,
    /** defined and in sight */
    known: Vec<bool>,
    /** defined anywhere; ids are never reused */
    taken: Vec<bool>,
}

pub fn check(p: &Program) -> Result<(), String> {
    let mut names = std::collections::HashSet::new();
    for n in p.buffers.iter().map(|b| &b.name).chain(p.funcs.iter().map(|f| &f.name)) {
        let plain = n.starts_with(|c: char| c.is_ascii_lowercase())
            && n.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
        if !plain {
            return Err(format!("{n:?} is not a plain name; use a to z, 0 to 9 and _"));
        }
        if !names.insert(n) {
            return Err(format!("two things are called {n:?}"));
        }
    }
    if p.buffers.iter().any(|b| b.ty == Ty::Bool) {
        return Err("buffers hold floats or integers".into());
    }
    let Some(entry) = p.funcs.last() else { return Err("the program is empty".into()) };
    for (at, func) in p.funcs.iter().enumerate() {
        let mut c = Checker {
            program: p,
            at,
            func,
            known: vec![false; func.types.len()],
            taken: vec![false; func.types.len()],
        };
        let run = func
            .params
            .iter()
            .try_for_each(|&i| c.define(i, None))
            .and_then(|()| c.block(&func.body));
        run.map_err(|e| format!("in {}: {e}", func.name))?;
    }
    if entry.params.len() != 1
        || entry.types[entry.params[0] as usize] != Ty::U32
        || !entry.body.yields.is_empty()
    {
        return Err("the entry takes one integer and returns nothing".into());
    }
    Ok(())
}

impl Checker<'_> {
    fn define(&mut self, i: Id, ty: Option<Ty>) -> Result<(), String> {
        let Some(k) = self.taken.get_mut(i as usize) else {
            return Err(format!("value {i} has no type"));
        };
        if std::mem::replace(k, true) {
            return Err(format!("value {i} is defined twice"));
        }
        self.known[i as usize] = true;
        let have = self.func.types[i as usize];
        match ty {
            Some(t) if t != have => Err(format!("value {i} is {have:?}, not {t:?}")),
            _ => Ok(()),
        }
    }
    fn ty(&self, i: Id) -> Result<Ty, String> {
        if self.known.get(i as usize) != Some(&true) {
            return Err(format!("value {i} is used where it is not defined"));
        }
        Ok(self.func.types[i as usize])
    }
    fn want(&self, i: Id, t: Ty) -> Result<(), String> {
        let have = self.ty(i)?;
        if have == t {
            Ok(())
        } else {
            Err(format!("value {i} is {have:?} where {t:?} is needed"))
        }
    }
    /// Checks a block, then forgets what it defined.
    fn block(&mut self, b: &Block) -> Result<Vec<Ty>, String> {
        let mut mine = vec![];
        for s in &b.stmts {
            self.stmt(s, &mut mine)?;
        }
        let out = b.yields.iter().map(|&i| self.ty(i)).collect();
        for i in mine {
            self.known[i as usize] = false;
        }
        out
    }
    fn stmt(&mut self, s: &Stmt, mine: &mut Vec<Id>) -> Result<(), String> {
        match s {
            Stmt::Let(id, op) => {
                let t = self.op(op)?;
                self.define(*id, Some(t))?;
                mine.push(*id);
            }
            Stmt::Store { buffer, at, value } => {
                let b = self.program.buffers.get(*buffer as usize).ok_or("no such buffer")?;
                if !b.output {
                    return Err(format!("{} is an input and cannot be written", b.name));
                }
                self.want(*at, Ty::U32)?;
                self.want(*value, b.ty)?;
            }
            Stmt::Put { array, at, value } => {
                let a = self.func.arrays.get(*array as usize).ok_or("no such array")?;
                self.want(*at, Ty::U32)?;
                self.want(*value, a.0)?;
            }
            Stmt::If { cond, then, other, out } => {
                self.want(*cond, Ty::Bool)?;
                let (a, b) = (self.block(then)?, self.block(other)?);
                if a != b {
                    return Err("the two sides of an if give different types".into());
                }
                self.outs(out, &a, mine)?;
            }
            Stmt::Loop { init, params, body, out } => {
                let t: Vec<Ty> = init.iter().map(|&i| self.ty(i)).collect::<Result<_, _>>()?;
                if params.len() != t.len() {
                    return Err("a loop starts with the wrong number of values".into());
                }
                for (&p, &t) in params.iter().zip(&t) {
                    self.define(p, Some(t))?;
                }
                let y = self.block(body)?;
                if y.first() != Some(&Ty::Bool) || y[1..] != t {
                    return Err("a loop body must yield whether to go on, then its values".into());
                }
                for &p in params {
                    self.known[p as usize] = false;
                }
                self.outs(out, &t, mine)?;
            }
            Stmt::Turns { init, params, cases, out, by_hand } => {
                let t: Vec<Ty> = init.iter().map(|&i| self.ty(i)).collect::<Result<_, _>>()?;
                if params.len() != t.len() || t.first() != Some(&Ty::U32) || cases.is_empty() {
                    return Err(
                        "turns start with a case number, then as many values as they carry".into(),
                    );
                }
                for (&p, &t) in params.iter().zip(&t) {
                    self.define(p, Some(t))?;
                }
                for c in cases {
                    if self.block(c)? != t {
                        return Err("every case must yield the next case, then its values".into());
                    }
                }
                for &p in params {
                    self.known[p as usize] = false;
                }
                if let Some(h) = by_hand {
                    if h.words.iter().any(|w| !params[1..].contains(&w.1)) {
                        return Err(format!(
                            "{} asks for a word that these turns do not carry",
                            h.name
                        ));
                    }
                    if h.cases.iter().any(|&c| c as usize >= cases.len())
                        || h.buffers.iter().any(|&b| b as usize >= self.program.buffers.len())
                    {
                        return Err(format!("{} stands for something that is not there", h.name));
                    }
                }
                self.outs(out, &t, mine)?;
            }
            Stmt::Call { func, args, out } => {
                if *func as usize >= self.at {
                    return Err("calls go only to earlier functions".into());
                }
                let f = &self.program.funcs[*func as usize];
                if args.len() != f.params.len() {
                    return Err(format!(
                        "{} takes {} values, not {}",
                        f.name,
                        f.params.len(),
                        args.len()
                    ));
                }
                for (&a, &p) in args.iter().zip(&f.params) {
                    self.want(a, f.types[p as usize])?;
                }
                let t: Vec<Ty> = f.body.yields.iter().map(|&i| f.types[i as usize]).collect();
                self.outs(out, &t, mine)?;
            }
        }
        Ok(())
    }
    fn outs(&mut self, out: &[Id], t: &[Ty], mine: &mut Vec<Id>) -> Result<(), String> {
        if out.len() != t.len() {
            return Err("the wrong number of results".into());
        }
        for (&o, &t) in out.iter().zip(t) {
            self.define(o, Some(t))?;
            mine.push(o);
        }
        Ok(())
    }
    fn op(&self, op: &Op) -> Result<Ty, String> {
        Ok(match *op {
            Op::Const(t, v) => {
                if t == Ty::Bool && v > 1 {
                    return Err("a truth value is 0 or 1".into());
                }
                t
            }
            Op::Un(o, a) => {
                self.want(a, o.ty().0)?;
                o.ty().1
            }
            Op::Bin(o, a, b) => {
                self.want(a, o.ty().0)?;
                self.want(b, o.ty().0)?;
                o.ty().1
            }
            Op::Fma(a, b, c) => {
                for i in [a, b, c] {
                    self.want(i, Ty::F32)?;
                }
                Ty::F32
            }
            Op::Select(c, a, b) => {
                self.want(c, Ty::Bool)?;
                let t = self.ty(a)?;
                self.want(b, t)?;
                t
            }
            Op::Load(b, at) => {
                self.want(at, Ty::U32)?;
                let b = self.program.buffers.get(b as usize).ok_or("no such buffer")?;
                if b.output {
                    return Err(format!("{} is an output and cannot be read", b.name));
                }
                b.ty
            }
            Op::Get(a, at) => {
                self.want(at, Ty::U32)?;
                self.func.arrays.get(a as usize).ok_or("no such array")?.0
            }
        })
    }
}
