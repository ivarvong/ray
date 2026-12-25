//! CPU SIMD from a checked program: many items at once, one per lane, as C++
//! that needs only clang's vector types and `simd.h`. One text serves AVX-512
//! (16 lanes), AVX2 (8), and NEON and Wasm simd128 (4).
//!
//! Lanes that disagree about a branch run both sides, each under a mask of the
//! lanes it is for. A lane that is off may hold anything: every operation is
//! harmless on any bits, and loads, stores and branches look at the mask.

use crate::ir::*;
use std::collections::HashMap;
use std::fmt::Write;

pub const HEADER: &str = include_str!("simd.h");

/// A side of a branch with at most this many steps, none of them a load, runs
/// for all lanes without asking.
const CHEAP: usize = 12;
/// Items a thread has in the air when the entry is a loop of turns.
const POOL: usize = 128;

/// Leaves `run(buffers, next, items)`, which takes items off a counter that all
/// threads share until there are none. Input buffers must have `SPARE` readable
/// words past their end.
///
/// If the entry is a loop of turns, with something before and after, far more
/// items than lanes are in the air at once; see `pool`.
pub fn emit(p: &Program, lanes: u32) -> String {
    emit_open(p, lanes, &|_| false)
}
/// With some functions left out, by name, for others to bring: in Wasm they are
/// imports from `outside`, which take where their arguments lie, the mask first,
/// and where their results go. So one engine, built ahead, serves any shader.
pub fn emit_open(p: &Program, lanes: u32, outside: &dyn Fn(&str) -> bool) -> String {
    let reach = p.reach();
    let mut s = format!("#define W {lanes}\n#include \"simd.h\"\n");
    let mut places = vec![];
    for (i, f) in p.funcs[..p.funcs.len() - 1].iter().enumerate() {
        let results: Vec<Ty> = f.body.yields.iter().map(|&y| f.types[y as usize]).collect();
        if outside(&f.name) {
            let _ = write!(s, "\nextern \"C\" __attribute__((import_module(\"outside\"), import_name(\"{0}\"))) void o_{0}(const U* from, U* to);", f.name);
        }
        let _ = write!(s, "\nstruct k_{}_out {{", f.name);
        for (k, t) in results.iter().enumerate() {
            let _ = write!(s, " {} r{k};", ty(*t));
        }
        s += " };\n";
        let by_hand = p.by_hand.iter().find(|h| h.0 == f.name);
        if let Some(h) = by_hand {
            s += h.1;
        }
        let _ = write!(s, "static k_{0}_out k_{0}(M m0", f.name);
        for &a in &f.params {
            let _ = write!(s, ", {} v{a}", ty(f.types[a as usize]));
        }
        for &b in &reach[i] {
            let _ = write!(s, ", {}", parameter(p, b));
        }
        s += ") {\n";
        if outside(&f.name) {
            let args: String = f.params.iter().map(|a| format!(", (U)v{a}")).collect();
            let back: Vec<String> =
                results.iter().enumerate().map(|(k, t)| format!("({})to[{k}]", ty(*t))).collect();
            let _ = write!(s, "    const U from[] = {{ (U)m0{args} }}; U to[{}];\n    o_{1}(from, to);\n    return {{ {2} }};\n}}\n", results.len(), f.name, back.join(", "));
            continue;
        }
        if by_hand.is_some() {
            // Its places count for nothing, but have their numbers.
            body(p, f, lanes, &reach, &mut places, &mut String::new());
            let args: String = f
                .params
                .iter()
                .map(|a| format!(", v{a}"))
                .chain(reach[i].iter().map(|&b| format!(", b_{}", p.buffers[b as usize].name)))
                .collect();
            let _ = write!(s, "    return {}(m0{args});\n}}\n", f.name);
            continue;
        }
        body(p, f, lanes, &reach, &mut places, &mut s);
        let _ = write!(
            s,
            "    return {{ {} }};\n}}\n",
            f.body.yields.iter().map(|i| format!("v{i}")).collect::<Vec<_>>().join(", ")
        );
    }
    let main = p.entry();
    main.body.each(&mut |x| {
        if let Stmt::Turns { by_hand: Some(h), .. } = x {
            if h.lanes == lanes {
                s.push('\n');
                s += h.text;
            }
        }
    });
    let _ = write!(s, "\nextern \"C\" void run(uint* const* b, uint* next, uint items) {{\n    Items queue{{next, items, 0, 0}};\n");
    for (i, b) in p.buffers.iter().enumerate() {
        let _ = writeln!(
            s,
            "  {} = ({}{}*)b[{i}];",
            parameter(p, i as u32),
            if b.output { "" } else { "const " },
            word(b.ty)
        );
    }
    body(p, main, lanes, &reach, &mut places, &mut s);
    s += "}\n";
    s
}

/// The places `SEEN` counts at, in the order of its numbers: function, then
/// the way in. Built with `-DTALLY`, the library exports `tally`, three numbers
/// for each: visits, lanes that were on, and for cases the clock ticks.
pub fn places(p: &Program, lanes: u32) -> Vec<String> {
    let (reach, mut places) = (p.reach(), vec![]);
    for f in &p.funcs {
        body(p, f, lanes, &reach, &mut places, &mut String::new());
    }
    places
}
pub const SPARE: usize = 4;

fn ty(t: Ty) -> &'static str {
    match t {
        Ty::F32 => "F",
        Ty::U32 => "U",
        Ty::Bool => "M",
    }
}
fn word(t: Ty) -> &'static str {
    if t == Ty::F32 {
        "float"
    } else {
        "uint"
    }
}
fn parameter(p: &Program, b: u32) -> String {
    let x = &p.buffers[b as usize];
    format!("{}{}* __restrict b_{}", if x.output { "" } else { "const " }, word(x.ty), x.name)
}

fn body(
    p: &Program,
    f: &Func,
    lanes: u32,
    reach: &[Vec<u32>],
    places: &mut Vec<String>,
    s: &mut String,
) {
    let pooled =
        std::ptr::eq(f, p.entry()) && f.body.stmts.iter().any(|s| matches!(s, Stmt::Turns { .. }));
    for (i, (t, n)) in f.arrays.iter().enumerate() {
        let _ = writeln!(
            s,
            "    alignas(64) {} a{i}[{n} * {}];",
            word(*t),
            if pooled { POOL.to_string() } else { "W".into() }
        );
    }
    let mut made = HashMap::new();
    f.body.each(&mut |x| {
        if let Stmt::Let(i, op) = x {
            made.insert(*i, *op);
        }
    });
    let mut w =
        Writer { p, f, lanes, reach, made, pooled, masks: 0, path: f.name.clone(), places, s };
    if std::ptr::eq(f, p.entry()) {
        w.entry()
    } else {
        w.seen(0, 1);
        w.block(&f.body, 0, 1);
    }
}

struct Writer<'a> {
    p: &'a Program,
    f: &'a Func,
    lanes: u32,
    reach: &'a [Vec<u32>],
    made: HashMap<Id, Op>,
    /** scratch arrays go by slot, not lane */
    pooled: bool,
    masks: u32,
    path: String,
    places: &'a mut Vec<String>,
    s: &'a mut String,
}

/// Steps a block takes, if it is nothing but arithmetic.
fn cheap(b: &Block) -> Option<usize> {
    let mut n = 0;
    for x in &b.stmts {
        n += match x {
            Stmt::Let(_, Op::Load(..) | Op::Get(..) | Op::Bin(Bin::IDiv | Bin::IRem, ..)) => {
                return None
            }
            Stmt::Let(_, Op::Const(..)) => 0,
            Stmt::Let(_, Op::Bin(Bin::Div, ..) | Op::Un(Un::Sqrt, _)) => 4,
            Stmt::Let(..) => 1,
            Stmt::If { then, other, out, .. } => cheap(then)? + cheap(other)? + out.len(),
            _ => return None,
        };
    }
    (n <= CHEAP).then_some(n)
}

impl Writer<'_> {
    fn ty(&self, i: Id) -> &'static str {
        ty(self.f.types[i as usize])
    }
    fn mask(&mut self) -> u32 {
        self.masks += 1;
        self.masks
    }
    fn line(&mut self, depth: usize, text: std::fmt::Arguments) {
        for _ in 0..depth {
            self.s.push_str("    ");
        }
        let _ = self.s.write_fmt(text);
        self.s.push('\n');
    }
    fn constant(&self, i: Id) -> Option<u32> {
        if let Some(Op::Const(_, v)) = self.made.get(&i) {
            Some(*v)
        } else {
            None
        }
    }

    /// Counts who comes by, when asked to.
    fn seen(&mut self, mask: u32, depth: usize) {
        let n = self.places.len();
        self.places.push(self.path.clone());
        self.line(depth, format_args!("SEEN({n}, m{mask})"));
    }
    fn inside(&mut self, step: &str, b: &Block, m: u32, depth: usize, count: bool) {
        let before = self.path.len();
        self.path += step;
        if count {
            self.seen(m, depth);
            if [" case", " before", " after"].iter().any(|w| step.starts_with(w)) {
                let n = self.places.len() - 1;
                self.line(depth, format_args!("TIMED({n})"));
            }
        }
        self.block(b, m, depth);
        self.path.truncate(before);
    }

    /// An index as a value and a constant past it.
    fn place(&self, i: Id) -> (Option<Id>, u32) {
        match self.made.get(&i) {
            Some(Op::Const(_, v)) => (None, *v),
            Some(Op::Bin(Bin::IAdd, a, b)) => match (self.constant(*a), self.constant(*b)) {
                (_, Some(c)) => {
                    let (x, o) = self.place(*a);
                    (x, o.wrapping_add(c))
                }
                (Some(c), _) => {
                    let (x, o) = self.place(*b);
                    (x, o.wrapping_add(c))
                }
                _ => (Some(i), 0),
            },
            _ => (Some(i), 0),
        }
    }

    /// Loads of one block that lie side by side, four words at a time: for the
    /// first load of each group, its buffer, start, offset and who gets which word.
    fn quads(&self, b: &Block) -> HashMap<Id, (u32, Id, u32, [Option<Id>; 4])> {
        let mut rows: Vec<((u32, Id), Vec<(u32, Id)>)> = vec![];
        for x in &b.stmts {
            let Stmt::Let(i, Op::Load(b, at)) = x else { continue };
            let (Some(base), offset) = self.place(*at) else { continue };
            match rows.iter_mut().find(|r| r.0 == (*b, base)) {
                Some(r) => r.1.push((offset, *i)),
                None => rows.push(((*b, base), vec![(offset, *i)])),
            }
        }
        let mut out = HashMap::new();
        for ((buffer, base), mut loads) in rows {
            loads.sort();
            let mut rest = &loads[..];
            while let Some(&(from, _)) = rest.first() {
                let n = rest.iter().take_while(|l| l.0 - from < 4).count();
                let (group, after) = rest.split_at(n);
                rest = after;
                if n < 2 {
                    continue;
                }
                let mut who = [None; 4];
                for (o, i) in group {
                    who[(o - from) as usize] = Some(*i);
                }
                // In a block, a value's number says how early it is made.
                let lead = group.iter().map(|g| g.1).min().expect("a group has loads");
                out.insert(lead, (buffer, base, from, who));
            }
        }
        out
    }

    /// Lanes in `mask` take `from`; all sources are read before any target changes.
    fn assign(&mut self, mask: u32, from: &[Id], to: &[Id], depth: usize) {
        let clash = (0..to.len()).any(|i| from[i + 1..].contains(&to[i]));
        if clash {
            for (a, d) in from.iter().zip(to) {
                if a != d {
                    let t = self.ty(*d);
                    self.line(depth, format_args!("const {t} t{d} = v{a};"));
                }
            }
            for (a, d) in from.iter().zip(to) {
                if a != d {
                    self.line(depth, format_args!("v{d} = sel(m{mask}, t{d}, v{d});"));
                }
            }
        } else {
            for (a, d) in from.iter().zip(to) {
                if a != d {
                    self.line(depth, format_args!("v{d} = sel(m{mask}, v{a}, v{d});"));
                }
            }
        }
    }

    fn block(&mut self, b: &Block, m: u32, depth: usize) {
        let quads = self.quads(b);
        let covered: std::collections::HashSet<Id> =
            quads.values().flat_map(|q| q.3).flatten().collect();
        for x in &b.stmts {
            match x {
                Stmt::Let(i, op) => {
                    if let Some(&(buffer, base, offset, who)) = quads.get(i) {
                        let name = &self.p.buffers[buffer as usize].name;
                        self.line(depth, format_args!("U q{i}_0, q{i}_1, q{i}_2, q{i}_3; quad((const uint*)b_{name} + {offset}, v{base}, m{m}, q{i}_0, q{i}_1, q{i}_2, q{i}_3);"));
                        for (k, w) in who.iter().enumerate() {
                            let Some(w) = w else { continue };
                            let t = self.ty(*w);
                            self.line(depth, format_args!("const {t} v{w} = ({t})q{i}_{k};"));
                        }
                    }
                    if covered.contains(i) {
                        continue;
                    }
                    let (t, e) = (self.ty(*i), self.expression(op, m));
                    self.line(depth, format_args!("const {t} v{i} = {e};"));
                }
                Stmt::Store { buffer, at, value } => {
                    let name = &self.p.buffers[*buffer as usize].name;
                    self.line(depth, format_args!("scatter(b_{name}, v{at}, v{value}, m{m});"));
                }
                Stmt::Put { array, at, value } => self.line(
                    depth,
                    format_args!(
                        "{}",
                        if self.pooled {
                            format!(
                                "scatter(a{array}, slot * {} + v{at}, v{value}, m{m});",
                                self.f.arrays[*array as usize].1
                            )
                        } else {
                            format!("put(a{array}, v{at}, v{value}, m{m});")
                        }
                    ),
                ),
                Stmt::If { cond, then, other, out } => {
                    let (yes, no) = (self.mask(), self.mask());
                    for o in out {
                        let t = self.ty(*o);
                        self.line(depth, format_args!("{t} v{o};"));
                    }
                    self.line(
                        depth,
                        format_args!(
                            "const M m{yes} = both(m{m}, v{cond}), m{no} = without(m{m}, v{cond});"
                        ),
                    );
                    if !then.stmts.is_empty() || !out.is_empty() {
                        let free = cheap(then).is_some();
                        if free {
                            self.line(depth, format_args!("{{"));
                        } else {
                            for o in out {
                                let t = self.ty(*o);
                                self.line(depth, format_args!("v{o} = {t}{{}};"));
                            }
                            self.line(depth, format_args!("if (any(m{yes})) {{"));
                        }
                        self.inside(" then", then, yes, depth + 1, !free);
                        for (y, o) in then.yields.iter().zip(out) {
                            self.line(depth + 1, format_args!("v{o} = v{y};"));
                        }
                        self.line(depth, format_args!("}}"));
                    }
                    if !other.stmts.is_empty() || !out.is_empty() {
                        let free = cheap(other).is_some();
                        if free {
                            self.line(depth, format_args!("{{"));
                        } else {
                            self.line(depth, format_args!("if (any(m{no})) {{"));
                        }
                        self.inside(" else", other, no, depth + 1, !free);
                        for (y, o) in other.yields.iter().zip(out) {
                            self.line(depth + 1, format_args!("v{o} = sel(m{no}, v{y}, v{o});"));
                        }
                        self.line(depth, format_args!("}}"));
                    }
                }
                Stmt::Loop { init, params, body, out } => {
                    let live = self.mask();
                    for (v, i) in params.iter().zip(init) {
                        let t = self.ty(*v);
                        self.line(depth, format_args!("{t} v{v} = v{i};"));
                    }
                    self.line(
                        depth,
                        format_args!("M m{live} = m{m};\n{}do {{", "    ".repeat(depth)),
                    );
                    self.inside(" loop", body, live, depth + 1, true);
                    self.line(
                        depth + 1,
                        format_args!("const M go{live} = both(m{live}, v{});", body.yields[0]),
                    );
                    self.assign(live, &body.yields[1..], params, depth + 1);
                    self.line(depth + 1, format_args!("m{live} = go{live};"));
                    self.line(depth, format_args!("}} while (any(m{live}));"));
                    for (o, v) in out.iter().zip(params) {
                        let t = self.ty(*o);
                        self.line(depth, format_args!("const {t} v{o} = v{v};"));
                    }
                }
                Stmt::Turns { init, params, cases, out, .. } => {
                    let (state, n) = (params[0], cases.len());
                    for (v, i) in params.iter().zip(init) {
                        let t = self.ty(*v);
                        self.line(depth, format_args!("{t} v{v} = v{i};"));
                    }
                    self.line(depth, format_args!("v{state} = sel(m{m}, v{state}, u_({n}));"));
                    self.turns(params, cases, depth);
                    for (o, v) in out.iter().zip(params) {
                        let t = self.ty(*o);
                        self.line(depth, format_args!("const {t} v{o} = v{v};"));
                    }
                }
                Stmt::Call { func, args, out } => {
                    let name = &self.p.funcs[*func as usize].name;
                    let mut all = vec![format!("m{m}")];
                    all.extend(args.iter().map(|a| format!("v{a}")));
                    all.extend(
                        self.reach[*func as usize]
                            .iter()
                            .map(|&b| format!("b_{}", self.p.buffers[b as usize].name)),
                    );
                    let all = all.join(", ");
                    let Some(c) = out.first() else {
                        self.line(depth, format_args!("k_{name}({all});"));
                        continue;
                    };
                    self.line(depth, format_args!("const k_{name}_out c{c} = k_{name}({all});"));
                    for (k, o) in out.iter().enumerate() {
                        let t = self.ty(*o);
                        self.line(depth, format_args!("const {t} v{o} = c{c}.r{k};"));
                    }
                }
            }
        }
    }

    fn turns(&mut self, params: &[Id], cases: &[Block], depth: usize) {
        let (state, id) = (params[0], self.mask());
        self.line(depth, format_args!("for (;;) {{"));
        let masks: Vec<u32> = cases.iter().map(|_| self.mask()).collect();
        // Lanes past the last case, and those that were off, match nothing.
        for (k, w) in masks.iter().enumerate() {
            self.line(depth + 1, format_args!("const M m{w} = eq(v{state}, u_({k}));"));
        }
        self.vote(id, &masks, depth + 1);
        self.line(depth + 1, format_args!("if (pick{id} < 0) break;"));
        self.switch(id, params, cases.iter().enumerate(), &masks, depth + 1);
        self.line(depth, format_args!("}}"));
    }
    /// The case most lanes want goes next.
    fn vote(&mut self, id: u32, masks: &[u32], depth: usize) {
        self.line(depth, format_args!("int most{id} = 0, pick{id} = -1;"));
        for (k, w) in masks.iter().enumerate() {
            self.line(
                depth,
                format_args!(
                    "if (int n = count(m{w}); n > most{id}) {{ most{id} = n; pick{id} = {k}; }}"
                ),
            );
        }
    }
    fn switch<'b>(
        &mut self,
        id: u32,
        params: &[Id],
        cases: impl Iterator<Item = (usize, &'b Block)>,
        masks: &[u32],
        depth: usize,
    ) {
        self.line(depth, format_args!("switch (pick{id}) {{"));
        for (k, ((name, c), w)) in cases.zip(masks).enumerate() {
            self.line(depth, format_args!("case {k}: {{"));
            self.inside(&format!(" case {name}"), c, *w, depth + 1, true);
            self.assign(*w, &c.yields, params, depth + 1);
            self.line(depth, format_args!("}} break;"));
        }
        self.line(depth, format_args!("}}"));
    }

    fn entry(&mut self) {
        let f = self.f;
        let item = f.params[0];
        let Some(at) = f.body.stmts.iter().position(|s| matches!(s, Stmt::Turns { .. })) else {
            self.line(1, format_args!("for (;;) {{\nM m0; const U v{item} = queue.take(all(true), m0);\nif (!any(m0)) break;"));
            self.seen(0, 1);
            self.block(&f.body, 0, 1);
            self.line(1, format_args!("}}"));
            return;
        };
        self.pool(item, &f.body.stmts[..at], &f.body.stmts[at], &f.body.stmts[at + 1..]);
    }

    /// Many more items in the air than lanes. An item between cases is a record
    /// in memory, in line for its next case; lanes fill up from one line, load
    /// what the case reads, run it, store what it changed. Cases that share
    /// scratch arrays are one stage: lanes stay there, vote among its cases,
    /// and swap items that are through for waiting ones.
    fn pool(&mut self, item: Id, before: &[Stmt], turns: &Stmt, after: &[Stmt]) {
        let Stmt::Turns { init, params, cases, out, by_hand } = turns else { unreachable!() };
        let (state, n) = (params[0], cases.len());
        let after = Block { stmts: after.to_vec(), yields: vec![] };

        // What is the same for every item is worked out once.
        let mut same = std::collections::HashSet::new();
        self.line(1, format_args!("const M m0 = all(true);"));
        let mut mine = vec![];
        for x in before {
            match x {
                Stmt::Let(i, op)
                    if (!matches!(op, Op::Load(..) | Op::Get(..))
                        || matches!(op, Op::Load(_, a) if self.constant(*a).is_some()))
                        && op.args().all(|a| same.contains(&a)) =>
                {
                    same.insert(*i);
                    let (t, e) = (self.ty(*i), self.expression(op, 0));
                    self.line(1, format_args!("const {t} v{i} = {e};"));
                }
                x => mine.push(x.clone()),
            }
        }
        let before = Block { stmts: mine, yields: init.clone() };

        // Stages: cases that touch the same arrays go together.
        let arrays = |b: &Block| {
            let mut a = std::collections::BTreeSet::new();
            b.each(&mut |s| match s {
                Stmt::Let(_, Op::Get(x, _)) | Stmt::Put { array: x, .. } => {
                    a.insert(*x);
                }
                _ => {}
            });
            a
        };
        let mut stages: Vec<Vec<usize>> = vec![];
        for (k, c) in cases.iter().enumerate() {
            let a = arrays(c);
            match stages.iter_mut().find(|s| s.iter().any(|&j| !a.is_disjoint(&arrays(&cases[j]))))
            {
                Some(s) => s.push(k),
                None => stages.push(vec![k]),
            }
        }
        let stays = |s: &Vec<usize>| !arrays(&cases[s[0]]).is_empty();
        stages.sort_by_key(stays);
        let lanes = self.lanes;
        let by_hand = |s: &Vec<usize>| {
            by_hand.as_ref().filter(|h| {
                h.lanes == lanes && s.iter().map(|&k| k as u32).eq(h.cases.iter().copied())
            })
        };

        // What each stage reads and changes. A case that hands a param on
        // untouched does neither.
        let reads = |b: &Block, yields: Vec<Id>| {
            let mut r = std::collections::BTreeSet::new();
            Block { stmts: b.stmts.clone(), yields }.uses(&mut |i| {
                r.insert(i);
            });
            r
        };
        let mut need: Vec<(std::collections::BTreeSet<Id>, std::collections::BTreeSet<Id>)> =
            stages
                .iter()
                .map(|s| {
                    if let Some(h) = by_hand(s) {
                        return (
                            h.words.iter().map(|w| w.1).collect(),
                            h.words.iter().filter(|w| w.2).map(|w| w.1).chain([state]).collect(),
                        );
                    }
                    let (mut r, mut w) =
                        (std::collections::BTreeSet::new(), std::collections::BTreeSet::new());
                    for &k in s {
                        let new: Vec<(Id, Id)> = cases[k]
                            .yields
                            .iter()
                            .copied()
                            .zip(params.iter().copied())
                            .filter(|(y, p)| y != p)
                            .collect();
                        r.extend(reads(&cases[k], new.iter().map(|x| x.0).collect()));
                        w.extend(new.iter().map(|x| x.1));
                    }
                    (r, w)
                })
                .collect();
        let last: std::collections::BTreeSet<Id> = reads(&after, vec![])
            .into_iter()
            .map(|i| out.iter().position(|&o| o == i).map_or(i, |k| params[k]))
            .collect();
        need.push((last, Default::default()));
        // A record: params, and what the start of an item leaves for later.
        let mut kept = vec![item];
        for s in &before.stmts {
            match s {
                Stmt::Let(i, _) => kept.push(*i),
                Stmt::If { out, .. }
                | Stmt::Loop { out, .. }
                | Stmt::Turns { out, .. }
                | Stmt::Call { out, .. } => kept.extend(out),
                _ => {}
            }
        }
        kept.retain(|i| need.iter().any(|n| n.0.contains(i)));
        let mut words: Vec<Id> = params.iter().chain(&kept).copied().collect();
        // Words that the same stages use lie together.
        words.sort_by_key(|i| {
            std::cmp::Reverse(
                need.iter().map(|n| n.0.contains(i) || n.1.contains(i)).collect::<Vec<_>>(),
            )
        });
        let rows: Vec<Vec<Id>> = words.chunks(4).map(|c| c.to_vec()).collect();
        // Whole cache lines.
        let size = (rows.len() * 4).next_multiple_of(16);
        let slots = format!("{POOL}");
        let lines = stages.len();
        self.line(1, format_args!("alignas(64) uint record[({slots} + 1) * {size}];"));
        self.line(1, format_args!("Lines<{slots}, {}> lines;", lines + 1));
        // Which line each state waits in.
        let place: Vec<String> = (0..=n)
            .map(|k| stages.iter().position(|s| s.contains(&k)).unwrap_or(lines).to_string())
            .collect();
        self.line(1, format_args!("static const uchar WHERE[] = {{{}}};", place.join(", ")));

        // Loads rows that hold any of `ids`, naming all their words.
        let load = |w: &mut Self, ids: &dyn Fn(Id) -> bool, fresh: bool, depth: usize| {
            for (r, row) in rows.iter().enumerate() {
                if !row.iter().any(|&i| ids(i)) {
                    continue;
                }
                w.line(depth, format_args!("U x{r}_0, x{r}_1, x{r}_2, x{r}_3; rows(record + {}, at, x{r}_0, x{r}_1, x{r}_2, x{r}_3);", r * 4));
                for (k, i) in row.iter().enumerate() {
                    let t = w.ty(*i);
                    w.line(
                        depth,
                        format_args!(
                            "{}v{i} = as_{t}(x{r}_{k});",
                            if fresh { format!("{t} ") } else { String::new() }
                        ),
                    );
                }
            }
        };
        // Stores rows that hold any of `ids`; `name` says where a word's new value is.
        let store = |w: &mut Self,
                     mask: &str,
                     ids: &dyn Fn(Id) -> bool,
                     name: &dyn Fn(Id) -> String,
                     depth: usize| {
            w.line(depth, format_args!("at.only({mask}, {slots} * {size});"));
            for (r, row) in rows.iter().enumerate() {
                if !row.iter().any(|&i| ids(i)) {
                    continue;
                }
                let v: Vec<String> = (0..4)
                    .map(|k| row.get(k).map_or("U{}".into(), |i| format!("as_word({})", name(*i))))
                    .collect();
                w.line(depth, format_args!("keep(record + {}, at, {});", r * 4, v.join(", ")));
            }
        };

        // Starts items in the given slots.
        let new = self.mask();
        self.line(1, format_args!("auto begin = [&](U slot, M want) {{"));
        self.line(2, format_args!("M m{new}; const U v{item} = queue.take(want, m{new});\n        if (!any(m{new})) return;"));
        self.inside(" before", &before, new, 2, true);
        self.line(2, format_args!("At at(slot, {size});"));
        let starts = |i: Id| {
            params.iter().position(|&p| p == i).map_or(format!("v{i}"), |k| format!("v{}", init[k]))
        };
        store(self, &format!("m{new}"), &|_| true, &starts, 2);
        self.line(2, format_args!("lines.join(WHERE, {}, slot, m{new});\n    }};", starts(state)));
        self.line(
            1,
            format_args!(
                "for (uint s = 0; s < {slots}; s += W) begin(u_(s) + lanes(), all(true));"
            ),
        );

        let id = self.mask();
        self.line(
            1,
            format_args!(
                "for (int line{id}; (line{id} = lines.next()) >= 0;) switch (line{id}) {{"
            ),
        );
        for (l, stage) in stages.iter().enumerate() {
            let (r, w) = need[l].clone();
            self.line(1, format_args!("case {l}: {{"));
            if let Some(h) = by_hand(stage) {
                let word = |i: Id| {
                    rows.iter()
                        .enumerate()
                        .find_map(|(r, row)| row.iter().position(|&j| j == i).map(|k| r * 4 + k))
                        .expect("a word of the record")
                };
                self.line(
                    2,
                    format_args!("for (int left = lines.waiting[{l}]; left > 0; left--) {{"),
                );
                self.line(3, format_args!("const uint slot = lines.slot[{l}][--lines.waiting[{l}]]; uint* r = record + slot * {size}; {}_words w;", h.name));
                for &(name, i, _) in &h.words {
                    self.line(3, format_args!("__builtin_memcpy(&w.{name}, r + {}, 4);", word(i)));
                }
                let buffers: Vec<String> = h
                    .buffers
                    .iter()
                    .map(|&b| format!(", b_{}", self.p.buffers[b as usize].name))
                    .collect();
                self.line(
                    3,
                    format_args!(
                        "const uint next = r[{}] = {}(w{});",
                        word(state),
                        h.name,
                        buffers.concat()
                    ),
                );
                for &(name, i, _) in h.words.iter().filter(|w| w.2) {
                    self.line(3, format_args!("__builtin_memcpy(r + {}, &w.{name}, 4);", word(i)));
                }
                self.line(3, format_args!("const int l = WHERE[next]; lines.slot[l][lines.waiting[l]++] = slot;\n        }}"));
            } else if !stays(stage) {
                let (k, m) = (stage[0], self.mask());
                self.line(
                    2,
                    format_args!(
                        "M m{m}; const U slot = lines.leave({l}, m{m}); At at(slot, {size});"
                    ),
                );
                load(self, &|i| r.contains(&i) || w.contains(&i), true, 2);
                self.inside(&format!(" case {k}"), &cases[k], m, 2, true);
                let ends = |i: Id| {
                    params
                        .iter()
                        .position(|&p| p == i)
                        .map_or(format!("v{i}"), |j| format!("v{}", cases[k].yields[j]))
                };
                store(self, &format!("m{m}"), &|i| w.contains(&i), &ends, 2);
                self.line(2, format_args!("lines.join(WHERE, {}, slot, m{m});", ends(state)));
            } else {
                let ours = |i: Id| r.contains(&i) || w.contains(&i) || i == state;
                for row in &rows {
                    if row.iter().any(|&i| ours(i)) {
                        for i in row {
                            let t = self.ty(*i);
                            self.line(2, format_args!("{t} v{i} = {t}{{}};"));
                        }
                    }
                }
                self.line(
                    2,
                    format_args!("U slot = {{}}; M busy = all(false);\n        for (;;) {{"),
                );
                let masks: Vec<u32> = stage.iter().map(|_| self.mask()).collect();
                for (k, m) in stage.iter().zip(&masks) {
                    self.line(3, format_args!("const M m{m} = both(busy, eq(v{state}, u_({k})));"));
                }
                let any = masks
                    .iter()
                    .map(|m| format!("m{m}"))
                    .reduce(|a, b| format!("either({a}, {b})"))
                    .expect("a stage has cases");
                self.line(3, format_args!("const M here = {any}; const int lanes_on = count(here), waiting = lines.waiting[{l}];"));
                // Swap when enough lanes are free to be worth it. With nobody
                // waiting, and more items in another line than lanes at work,
                // put everything back and see to the others first.
                self.line(3, format_args!("const M done = without(busy, here);\n            const bool leave = waiting == 0 && (lanes_on == 0 || lanes_on < W / 2 && lines.longest_but({l}) + count(done) > lanes_on);"));
                self.line(
                    3,
                    format_args!("if (leave || (waiting > 0 && (W - lanes_on >= W / 4))) {{"),
                );
                {
                    let n = self.places.len();
                    self.places.push(format!("{} case swap", self.path));
                    self.line(4, format_args!("SEEN({n}, without(all(true), here)) TIMED({n})"));
                }
                self.line(
                    4,
                    format_args!("At at(slot, {size}); const M out = leave ? busy : done;"),
                );
                store(self, "out", &|i| w.contains(&i), &|i| format!("v{i}"), 4);
                self.line(4, format_args!("lines.join(WHERE, v{state}, slot, out);\n                if (leave) break;"));
                self.line(
                    4,
                    format_args!(
                        "M in; const U come = lines.leave_for({l}, without(all(true), here), in);"
                    ),
                );
                self.line(4, format_args!("slot = sel(in, come, slot); busy = either(here, in); at = At(slot, {size});"));
                for (r, row) in rows.iter().enumerate() {
                    if !row.iter().any(|&i| ours(i)) {
                        continue;
                    }
                    self.line(
                        4,
                        format_args!("{{ U a, b, c, d; rows(record + {}, at, a, b, c, d);", r * 4),
                    );
                    for (i, x) in row.iter().zip(["a", "b", "c", "d"]) {
                        let t = self.ty(*i);
                        self.line(5, format_args!("v{i} = sel(in, as_{t}({x}), v{i});"));
                    }
                    self.line(4, format_args!("}}"));
                }
                self.line(4, format_args!("continue;\n            }}"));
                let id = self.mask();
                self.vote(id, &masks, 3);
                self.switch(id, params, stage.iter().map(|&k| (k, &cases[k])), &masks, 3);
                self.line(2, format_args!("}}"));
            }
            self.line(1, format_args!("}} break;"));
        }
        let m = self.mask();
        self.line(1, format_args!("case {lines}: {{\n        M m{m}; const U slot = lines.leave({lines}, m{m}); At at(slot, {size});"));
        let last = need[lines].0.clone();
        load(self, &|i| last.contains(&i), true, 2);
        for (o, p) in out.iter().zip(params) {
            if last.contains(p) {
                let t = self.ty(*o);
                self.line(2, format_args!("const {t} v{o} = v{p};"));
            }
        }
        self.inside(" after", &after, m, 2, true);
        self.line(2, format_args!("begin(slot, m{m});\n    }} break;\n    }}"));
    }

    fn expression(&self, op: &Op, m: u32) -> String {
        let pair = |o: &str, a: Id, b: Id| format!("v{a} {o} v{b}");
        let two = |f: &str, a: Id, b: Id| format!("{f}(v{a}, v{b})");
        match *op {
            Op::Const(Ty::F32, v) => format!("f_({v:#010x}u) /* {:?} */", f32::from_bits(v)),
            Op::Const(Ty::U32, v) => format!("u_({v}u)"),
            Op::Const(Ty::Bool, v) => format!("all({})", v != 0),
            Op::Fma(a, b, c) => format!("fma(v{a}, v{b}, v{c})"),
            // The smaller or the larger of two, as `F::min` and `F::max` say it.
            Op::Select(c, a, b)
                if self.f.types[a as usize] == Ty::F32
                    && matches!(self.made.get(&c), Some(Op::Bin(Bin::Lt, x, y)) if (*x, *y) == (a, b)) =>
            {
                two("lesser", a, b)
            }
            Op::Select(c, a, b)
                if self.f.types[a as usize] == Ty::F32
                    && matches!(self.made.get(&c), Some(Op::Bin(Bin::Lt, x, y)) if (*x, *y) == (b, a)) =>
            {
                two("greater", a, b)
            }
            Op::Select(c, a, b) => format!("sel(v{c}, v{a}, v{b})"),
            Op::Load(b, i) => {
                let (name, float) =
                    (&self.p.buffers[b as usize].name, self.p.buffers[b as usize].ty == Ty::F32);
                match self.constant(i) {
                    Some(c) => {
                        format!("{}(((const uint*)b_{name})[{c}])", if float { "f_" } else { "u_" })
                    }
                    None => format!("gather(b_{name}, v{i}, m{m})"),
                }
            }
            Op::Get(a, i) if self.pooled => {
                format!("gather(a{a}, slot * {} + v{i}, m{m})", self.f.arrays[a as usize].1)
            }
            Op::Get(a, i) => format!("get(a{a}, v{i}, m{m})"),
            Op::Un(o, a) => match o {
                Un::Neg => format!("floats(bits(v{a}) ^ 0x80000000u)"),
                Un::Abs => format!("floats(bits(v{a}) & 0x7fffffffu)"),
                Un::Sqrt => format!("root(v{a})"),
                Un::Floor => format!("down(v{a})"),
                Un::Not => format!("flip(v{a})"),
                Un::Flip => format!("~v{a}"),
                Un::CountOnes => format!("ones(v{a})"),
                Un::LeadingZeros => format!("zeros(v{a})"),
                Un::ReverseBits => format!("mirrored(v{a})"),
                Un::ToF32 => format!("from_whole(v{a})"),
                Un::ToU32 => format!("whole(v{a})"),
                Un::AsF32 => format!("floats(v{a})"),
                Un::AsU32 => format!("bits(v{a})"),
            },
            Op::Bin(o, a, b) => match o {
                Bin::Add | Bin::IAdd => pair("+", a, b),
                Bin::Sub | Bin::ISub => pair("-", a, b),
                Bin::Mul | Bin::IMul => pair("*", a, b),
                Bin::Div => pair("/", a, b),
                Bin::IDiv => format!("over(v{a}, v{b}, m{m})"),
                Bin::IRem => format!("rest(v{a}, v{b}, m{m})"),
                Bin::IMulHigh => two("high", a, b),
                Bin::IAnd => pair("&", a, b),
                Bin::IOr => pair("|", a, b),
                Bin::IXor => pair("^", a, b),
                // Lanes that are off may ask for any shift.
                Bin::Shl => format!("v{a} << (v{b} & 31)"),
                Bin::Shr => format!("v{a} >> (v{b} & 31)"),
                Bin::Lt | Bin::ILt => two("lt", a, b),
                Bin::Le | Bin::ILe => two("le", a, b),
                Bin::Eq | Bin::IEq => two("eq", a, b),
                Bin::And => two("both", a, b),
                Bin::Or => two("either", a, b),
            },
        }
    }
}
