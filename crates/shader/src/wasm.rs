//! Reads a stranger's Wasm file. This is the wall: it knows a short list of
//! what a shader may hold and refuses the rest by name, so a feature that Wasm
//! grows tomorrow is refused until somebody adds it here. Nothing read here is
//! ever run as it came; `lower` writes new code from what this returns.

use std::fmt;

/// Why a file was refused, and where: a function and the byte in the file.
#[derive(Clone, Debug, PartialEq)]
pub struct Refusal {
    pub why: String,
    pub at: Option<usize>,
    pub function: Option<String>,
}
impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}", self.why)?;
        if let Some(n) = &self.function {
            write!(f, ", in function {n}")?;
        }
        if let Some(at) = self.at {
            write!(f, ", at byte {at:#x}")?;
        }
        Ok(())
    }
}
pub type Read<T> = Result<T, Refusal>;
pub fn refuse<T>(why: impl Into<String>) -> Read<T> {
    Err(Refusal { why: why.into(), at: None, function: None })
}

/// What a file may hold at most. Reading, checking and compiling all take time
/// that grows with these.
pub mod limit {
    pub const BYTES: usize = 64 << 10;
    pub const TYPES: usize = 128;
    pub const FUNCTIONS: usize = 128;
    pub const PARAMS: usize = 32;
    pub const LOCALS: usize = 512;
    pub const GLOBALS: usize = 32;
    pub const NESTING: usize = 48;
    pub const OPS: usize = 16 << 10;
    /// Words of constant data.
    pub const DATA: usize = 4 << 10;
}

/// The two kinds of number a shader has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Num {
    I32,
    F32,
}
impl fmt::Display for Num {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Num::I32 => "i32",
            Num::F32 => "f32",
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Type {
    pub params: Vec<Num>,
    pub results: Vec<Num>,
}

/// Numeric instructions, named as Wasm names them. `Op::ty` has their types.
macro_rules! numeric { ($($code:literal $name:ident $text:literal ($($p:ident)*) $r:ident;)*) => {
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub enum Op { $($name),* }
    impl Op {
        fn of(code: u32) -> Option<Op> { match code { $($code => Some(Op::$name),)* _ => None } }
        pub fn ty(self) -> (&'static [Num], Num) { match self { $(Op::$name => (&[$(Num::$p),*], Num::$r)),* } }
        pub fn text(self) -> &'static str { match self { $(Op::$name => $text),* } }
        pub fn code(self) -> u32 { match self { $(Op::$name => $code),* } }
        pub const ALL: &'static [Op] = &[$(Op::$name),*];
    }
} }
// Codes above 0xFC00 come after the 0xFC prefix.
numeric! {
    0x45 IEqz "i32.eqz" (I32) I32; 0x46 IEq "i32.eq" (I32 I32) I32; 0x47 INe "i32.ne" (I32 I32) I32;
    0x48 ILtS "i32.lt_s" (I32 I32) I32; 0x49 ILtU "i32.lt_u" (I32 I32) I32; 0x4A IGtS "i32.gt_s" (I32 I32) I32; 0x4B IGtU "i32.gt_u" (I32 I32) I32;
    0x4C ILeS "i32.le_s" (I32 I32) I32; 0x4D ILeU "i32.le_u" (I32 I32) I32; 0x4E IGeS "i32.ge_s" (I32 I32) I32; 0x4F IGeU "i32.ge_u" (I32 I32) I32;
    0x5B FEq "f32.eq" (F32 F32) I32; 0x5C FNe "f32.ne" (F32 F32) I32; 0x5D FLt "f32.lt" (F32 F32) I32; 0x5E FGt "f32.gt" (F32 F32) I32; 0x5F FLe "f32.le" (F32 F32) I32; 0x60 FGe "f32.ge" (F32 F32) I32;
    0x67 IClz "i32.clz" (I32) I32; 0x68 ICtz "i32.ctz" (I32) I32; 0x69 IPopcnt "i32.popcnt" (I32) I32;
    0x6A IAdd "i32.add" (I32 I32) I32; 0x6B ISub "i32.sub" (I32 I32) I32; 0x6C IMul "i32.mul" (I32 I32) I32;
    0x6D IDivS "i32.div_s" (I32 I32) I32; 0x6E IDivU "i32.div_u" (I32 I32) I32; 0x6F IRemS "i32.rem_s" (I32 I32) I32; 0x70 IRemU "i32.rem_u" (I32 I32) I32;
    0x71 IAnd "i32.and" (I32 I32) I32; 0x72 IOr "i32.or" (I32 I32) I32; 0x73 IXor "i32.xor" (I32 I32) I32;
    0x74 IShl "i32.shl" (I32 I32) I32; 0x75 IShrS "i32.shr_s" (I32 I32) I32; 0x76 IShrU "i32.shr_u" (I32 I32) I32; 0x77 IRotl "i32.rotl" (I32 I32) I32; 0x78 IRotr "i32.rotr" (I32 I32) I32;
    0x8B FAbs "f32.abs" (F32) F32; 0x8C FNeg "f32.neg" (F32) F32; 0x8D FCeil "f32.ceil" (F32) F32; 0x8E FFloor "f32.floor" (F32) F32; 0x8F FTrunc "f32.trunc" (F32) F32; 0x90 FNearest "f32.nearest" (F32) F32; 0x91 FSqrt "f32.sqrt" (F32) F32;
    0x92 FAdd "f32.add" (F32 F32) F32; 0x93 FSub "f32.sub" (F32 F32) F32; 0x94 FMul "f32.mul" (F32 F32) F32; 0x95 FDiv "f32.div" (F32 F32) F32; 0x96 FMin "f32.min" (F32 F32) F32; 0x97 FMax "f32.max" (F32 F32) F32; 0x98 FCopysign "f32.copysign" (F32 F32) F32;
    0xA8 TruncS "i32.trunc_f32_s" (F32) I32; 0xA9 TruncU "i32.trunc_f32_u" (F32) I32; 0xB2 ConvertS "f32.convert_i32_s" (I32) F32; 0xB3 ConvertU "f32.convert_i32_u" (I32) F32;
    0xBC AsI "i32.reinterpret_f32" (F32) I32; 0xBE AsF "f32.reinterpret_i32" (I32) F32; 0xC0 Extend8 "i32.extend8_s" (I32) I32; 0xC1 Extend16 "i32.extend16_s" (I32) I32;
    0xFC00 SatS "i32.trunc_sat_f32_s" (F32) I32; 0xFC01 SatU "i32.trunc_sat_f32_u" (F32) I32;
}

/// How a load widens what it reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Width {
    Word,
    Float,
    /** bits, signed */
    Part(u32, bool),
}

/// A function's body as a tree. Labels count outwards from the innermost block.
#[derive(Clone, Debug, PartialEq)]
pub enum Code {
    Const(Num, u32),
    Num(Op),
    Get(u32),
    Set(u32),
    Tee(u32),
    GlobalGet(u32),
    GlobalSet(u32),
    Load {
        width: Width,
        offset: u32,
    },
    Drop,
    Select,
    Unreachable,
    Return,
    Br(u32),
    BrIf(u32),
    BrTable(Vec<u32>, u32),
    /// Function, imports first.
    Call(u32),
    Block(Vec<Num>, Vec<Step>),
    /// Loops take no values in; none of the usual compilers makes one that does.
    Loop(Vec<Num>, Vec<Step>),
    If(Vec<Num>, Vec<Step>, Vec<Step>),
}
/// An instruction and the byte it came from.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub at: u32,
    pub code: Code,
}

#[derive(Clone, Debug)]
pub struct Import {
    pub name: String,
    pub ty: Type,
}
#[derive(Clone, Debug)]
pub struct Function {
    pub name: String,
    pub ty: Type,
    /** the params, then the rest */
    pub locals: Vec<Num>,
    pub body: Vec<Step>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Global {
    pub num: Num,
    pub mutable: bool,
    pub start: u32,
}

/// Everything a shader file says.
#[derive(Clone, Debug, Default)]
pub struct Module {
    pub imports: Vec<Import>,
    pub functions: Vec<Function>,
    pub globals: Vec<Global>,
    /// Name, and which function, imports counted.
    pub exports: Vec<(String, u32)>,
    /// Where constant data starts in memory, and its bytes, whole words.
    pub data_at: u32,
    pub data: Vec<u8>,
    /// What it says about its parameters, as text; see `params`.
    pub params: String,
}

/// The one module name imports come from.
pub const FROM: &str = "render";
/// The custom section that lists parameters.
pub const PARAMS: &str = "render.params";

struct Bytes<'a> {
    all: &'a [u8],
    at: usize,
    end: usize,
}
impl<'a> Bytes<'a> {
    fn fail<T>(&self, why: impl Into<String>) -> Read<T> {
        Err(Refusal { why: why.into(), at: Some(self.at), function: None })
    }
    fn done(&self) -> bool {
        self.at == self.end
    }
    fn byte(&mut self) -> Read<u8> {
        if self.at >= self.end {
            return self.fail("the file ends in the middle of something");
        }
        self.at += 1;
        Ok(self.all[self.at - 1])
    }
    fn take(&mut self, n: usize) -> Read<&'a [u8]> {
        if n > self.end - self.at {
            return self.fail("the file ends in the middle of something");
        }
        self.at += n;
        Ok(&self.all[self.at - n..self.at])
    }
    fn u32(&mut self) -> Read<u32> {
        let mut v = 0u32;
        for k in 0..5 {
            let b = self.byte()?;
            if k == 4 && b > 0x0F {
                return self.fail("a number is too long");
            }
            v |= ((b & 0x7F) as u32) << (7 * k);
            if b & 0x80 == 0 {
                return Ok(v);
            }
        }
        self.fail("a number is too long")
    }
    fn i32(&mut self) -> Read<i32> {
        let mut v = 0i64;
        for k in 0..5 {
            let b = self.byte()?;
            v |= ((b & 0x7F) as i64) << (7 * k);
            if b & 0x80 == 0 {
                let v = if b & 0x40 != 0 { v - (1i64 << (7 * (k + 1))) } else { v };
                return i32::try_from(v).or_else(|_| self.fail("a number does not fit 32 bits"));
            }
        }
        self.fail("a number is too long")
    }
    /// How many of something follow; each takes at least a byte.
    fn count(&mut self, what: &str, most: usize) -> Read<usize> {
        let n = self.u32()? as usize;
        if n > most {
            return self.fail(format!("{n} {what}; the most is {most}"));
        }
        if n > self.end - self.at {
            return self.fail("the file ends in the middle of something");
        }
        Ok(n)
    }
    fn name(&mut self) -> Read<String> {
        let n = self.count("letters in a name", 256)?;
        let b = self.take(n)?;
        match std::str::from_utf8(b) {
            Ok(s) => Ok(s.into()),
            Err(_) => self.fail("a name is not UTF-8"),
        }
    }
    fn num(&mut self) -> Read<Num> {
        match self.byte()? {
            0x7F => Ok(Num::I32),
            0x7D => Ok(Num::F32),
            0x7E => self.fail("uses 64-bit integers (i64); shaders have i32 and f32"),
            0x7C => self.fail("uses 64-bit floats (f64); shaders have i32 and f32, so write 0.5f32, and cos(x) from render.rs in place of x.cos(), which works in 64 bits inside"),
            0x7B => self.fail("uses vectors (v128); write one ray at a time, and the renderer runs many side by side"),
            b => self.fail(format!("uses a type shaders do not have ({b:#x})")),
        }
    }
    fn constant(&mut self) -> Read<(Num, u32)> {
        let v = match self.byte()? {
            0x41 => (Num::I32, self.i32()? as u32),
            0x43 => (Num::F32, self.float()?),
            _ => return self.fail("a start value is not a plain i32 or f32 constant"),
        };
        if self.byte()? != 0x0B {
            return self.fail("a start value is not a plain constant");
        }
        Ok(v)
    }
    fn float(&mut self) -> Read<u32> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
}

/// Reads and checks the shape of a file. Types inside functions are `lower`'s
/// business, which cannot write code from a body that breaks them.
pub fn read(file: &[u8]) -> Read<Module> {
    if file.len() > limit::BYTES {
        return refuse(format!(
            "the file has {} bytes; the most is {}. Build for size, without debug information",
            file.len(),
            limit::BYTES
        ));
    }
    if file.get(..8) != Some(b"\0asm\x01\0\0\0") {
        return refuse("this is not a Wasm file of version 1");
    }
    let mut b = Bytes { all: file, at: 8, end: file.len() };
    let mut m = Module::default();
    let (mut types, mut wanted, mut bodies, mut last): (Vec<Type>, Vec<u32>, Vec<Bytes>, u8) =
        (vec![], vec![], vec![], 0);
    let (mut names, mut segments, mut memory): (Vec<(u32, String)>, Vec<(u32, Vec<u8>)>, u64) =
        (vec![], vec![], 0);
    // Sections come in this order.
    const ORDER: [u8; 13] = [1, 2, 3, 4, 5, 13, 6, 7, 8, 9, 12, 10, 11];
    while !b.done() {
        let id = b.byte()?;
        let size = b.u32()? as usize;
        if size > b.end - b.at {
            return b.fail("a section is longer than the file");
        }
        let mut s = Bytes { all: file, at: b.at, end: b.at + size };
        b.at += size;
        if id == 0 {
            match s.name()?.as_str() {
                PARAMS => match std::str::from_utf8(s.take(s.end - s.at)?) {
                    Ok(t) => {
                        m.params += t;
                        continue;
                    }
                    Err(_) => return s.fail("the list of parameters is not UTF-8"),
                },
                // Only used in messages, so a broken one is no reason to refuse.
                "name" => {
                    names = function_names(&mut s).unwrap_or_default();
                    continue;
                }
                _ => continue,
            }
        }
        let place = |id: u8| ORDER.iter().position(|&o| o == id);
        let Some(now) = place(id) else {
            return s.fail(format!("has a kind of section shaders do not have ({id})"));
        };
        if last != 0 && place(last).is_some_and(|l| l >= now) {
            return s.fail("its sections are out of order");
        }
        last = id;
        match id {
            1 => for _ in 0..s.count("types", limit::TYPES)? {
                if s.byte()? != 0x60 { return s.fail("has a type that is not a plain function"); }
                let list = |s: &mut Bytes| -> Read<Vec<Num>> { (0..s.count("values in a type", limit::PARAMS)?).map(|_| s.num()).collect() };
                types.push(Type { params: list(&mut s)?, results: list(&mut s)? });
            },
            2 => for _ in 0..s.count("imports", limit::FUNCTIONS)? {
                let (from, name) = (s.name()?, s.name()?);
                if from != FROM { return s.fail(format!("wants {name:?} from {from:?}; a shader gets nothing but what {FROM:?} offers")); }
                match s.byte()? {
                    0 => { let t = s.u32()?; let Some(ty) = types.get(t as usize).cloned() else { return s.fail("names a type that is not there") }; m.imports.push(Import { name, ty }); }
                    _ => return s.fail(format!("imports {name:?}, which is not a function")),
                }
            },
            3 => for _ in 0..s.count("functions", limit::FUNCTIONS)? { wanted.push(s.u32()?); },
            4 => for _ in 0..s.count("tables", 1)? {
                // Rust always writes an empty one. Nothing here can use it.
                if s.byte()? != 0x70 { return s.fail("has a table of something else than functions"); }
                let (flags, _) = (s.byte()?, s.u32()?);
                if flags > 1 { return s.fail("has a kind of table shaders do not have"); }
                if flags == 1 { s.u32()?; }
            },
            5 => for _ in 0..s.count("memories", 1)? {
                let flags = s.byte()?;
                if flags > 1 { return s.fail("has a shared or 64-bit memory"); }
                memory = s.u32()? as u64 * 65536;
                if flags == 1 { s.u32()?; }
            },
            6 => for _ in 0..s.count("globals", limit::GLOBALS)? {
                let num = s.num()?;
                let mutable = match s.byte()? { 0 => false, 1 => true, _ => return s.fail("has a kind of global shaders do not have") };
                let (kind, start) = s.constant()?;
                if kind != num { return s.fail("a global starts as another type than its own"); }
                m.globals.push(Global { num, mutable, start });
            },
            7 => for _ in 0..s.count("exports", limit::FUNCTIONS)? {
                let (name, kind, i) = (s.name()?, s.byte()?, s.u32()?);
                // Compilers export memory and globals too. We offer them to nobody.
                match kind { 0 => m.exports.push((name, i)), 2 | 3 => {} _ => return s.fail(format!("exports {name:?}, which is no function")) }
            },
            8 => return s.fail("has a start function; a shader does nothing until a ray asks it"),
            9 => return s.fail("calls functions through a table: function pointers and `dyn` traits do, and so does the message of a Rust panic, which a list index or `unwrap` brings in; call functions by name, and use `get` or `min` so that nothing can panic"),
            12 => { s.u32()?; }
            10 => {
                let n = s.count("functions", limit::FUNCTIONS)?;
                for _ in 0..n {
                    let size = s.u32()? as usize;
                    if size > s.end - s.at { return s.fail("a function is longer than its section"); }
                    bodies.push(Bytes { all: file, at: s.at, end: s.at + size });
                    s.at += size;
                }
            }
            11 => for _ in 0..s.count("pieces of data", 256)? {
                if s.u32()? != 0 { return s.fail("has data that is copied on demand; shaders have constant data only"); }
                let (kind, at) = s.constant()?;
                if kind != Num::I32 { return s.fail("data is placed by something else than an i32"); }
                let n = s.count("bytes of data", limit::DATA * 4)?;
                segments.push((at, s.take(n)?.to_vec()));
            },
            _ => return s.fail("has exception tags"),
        }
        if !s.done() {
            return s.fail("a section holds more than it says");
        }
    }
    if bodies.len() != wanted.len() {
        return refuse("the number of functions and bodies differs");
    }
    let total = m.imports.len() + wanted.len();
    if let Some((n, _)) = m.exports.iter().find(|e| e.1 as usize >= total) {
        return refuse(format!("exports {n:?}, which is not there"));
    }
    gather(&mut m, segments, memory)?;
    let mut ops = 0;
    for (i, (t, mut body)) in wanted.iter().zip(bodies).enumerate() {
        let index = (m.imports.len() + i) as u32;
        let name = m
            .exports
            .iter()
            .find(|e| e.1 == index)
            .map(|e| e.0.clone())
            .or_else(|| names.iter().find(|n| n.0 == index).map(|n| n.1.clone()))
            .unwrap_or_else(|| format!("{index}"));
        let made = types.get(*t as usize).cloned().map_or_else(
            || refuse("names a type that is not there"),
            |ty| function(&mut body, name.clone(), ty, &types, total, m.globals.len(), &mut ops),
        );
        m.functions.push(made.map_err(|e| Refusal { function: Some(name), ..e })?);
    }
    Ok(m)
}

/// All constant data as one run of whole words.
fn gather(m: &mut Module, segments: Vec<(u32, Vec<u8>)>, memory: u64) -> Read<()> {
    let some = || segments.iter().filter(|s| !s.1.is_empty());
    let Some(from) = some().map(|s| s.0 & !3).min() else { return Ok(()) };
    let to = some().map(|s| s.0 as u64 + s.1.len() as u64).max().unwrap_or(0);
    if to > memory {
        return refuse("its data does not fit its memory");
    }
    let size = (to - from as u64).next_multiple_of(4) as usize;
    if size > limit::DATA * 4 {
        return refuse(format!(
            "its constant data spans {size} bytes; the most is {}",
            limit::DATA * 4
        ));
    }
    m.data_at = from;
    m.data = vec![0; size];
    for (at, b) in some() {
        let at = (at - from) as usize;
        m.data[at..at + b.len()].copy_from_slice(b);
    }
    Ok(())
}

fn function_names(s: &mut Bytes) -> Read<Vec<(u32, String)>> {
    while !s.done() {
        let (id, size) = (s.byte()?, s.u32()? as usize);
        if id != 1 {
            s.take(size)?;
            continue;
        }
        return (0..s.count("names", 4096)?).map(|_| Ok((s.u32()?, s.name()?))).collect();
    }
    Ok(vec![])
}

fn function(
    b: &mut Bytes,
    name: String,
    ty: Type,
    types: &[Type],
    functions: usize,
    globals: usize,
    ops: &mut usize,
) -> Read<Function> {
    let mut locals = ty.params.clone();
    for _ in 0..b.count("groups of locals", limit::LOCALS)? {
        let n = b.u32()? as usize;
        if locals.len() + n > limit::LOCALS {
            return b.fail(format!("has more than {} locals", limit::LOCALS));
        }
        let t = b.num()?;
        locals.extend(std::iter::repeat_n(t, n));
    }
    let mut p = Parse { b, types, locals: locals.len(), functions, globals, ops };
    let (body, end) = p.steps(1)?;
    if end != END {
        return p.b.fail("an else without an if");
    }
    if !p.b.done() {
        return p.b.fail("code after the end of a function");
    }
    Ok(Function { name, ty, locals, body })
}

const END: u8 = 0x0B;
const ELSE: u8 = 0x05;
struct Parse<'a, 'b> {
    b: &'a mut Bytes<'b>,
    types: &'a [Type],
    locals: usize,
    functions: usize,
    globals: usize,
    ops: &'a mut usize,
}
impl Parse<'_, '_> {
    fn within(&mut self, what: &str, n: usize) -> Read<u32> {
        let i = self.b.u32()?;
        if i as usize >= n {
            return self.b.fail(format!("names {what} {i}, which is not there"));
        }
        Ok(i)
    }
    fn result(&mut self) -> Read<Vec<Num>> {
        match self.b.all.get(self.b.at) {
            Some(0x40) => {
                self.b.at += 1;
                Ok(vec![])
            }
            Some(0x7B..=0x7F) => Ok(vec![self.b.num()?]),
            _ => {
                let t = self.b.i32()?;
                let Some(t) = usize::try_from(t).ok().and_then(|t| self.types.get(t)) else {
                    return self.b.fail("a block has a type that is not there");
                };
                if !t.params.is_empty() {
                    return self
                        .b
                        .fail("a block takes values in from outside; keep them in locals");
                }
                Ok(t.results.clone())
            }
        }
    }
    /// Steps up to the end of a block, and whether that is an `end` or an `else`.
    fn steps(&mut self, depth: usize) -> Read<(Vec<Step>, u8)> {
        if depth > limit::NESTING {
            return self.b.fail(format!("blocks are nested more than {} deep", limit::NESTING));
        }
        let mut out = vec![];
        loop {
            let at = self.b.at as u32;
            let c = self.b.byte()?;
            if c == END || c == ELSE {
                return Ok((out, c));
            }
            *self.ops += 1;
            if *self.ops > limit::OPS {
                return self.b.fail(format!("has more than {} instructions", limit::OPS));
            }
            let code = match c {
                0x00 => Code::Unreachable,
                0x01 => continue,
                0x02 | 0x03 => {
                    let r = self.result()?;
                    let (body, end) = self.steps(depth + 1)?;
                    if end != END { return self.b.fail("an else without an if"); }
                    if c == 0x02 { Code::Block(r, body) } else { Code::Loop(r, body) }
                }
                0x04 => {
                    let r = self.result()?;
                    let (then, end) = self.steps(depth + 1)?;
                    let other = if end == ELSE { let (o, end) = self.steps(depth + 1)?; if end != END { return self.b.fail("an if with two elses"); } o } else { vec![] };
                    Code::If(r, then, other)
                }
                0x0C => Code::Br(self.within("block", depth)?),
                0x0D => Code::BrIf(self.within("block", depth)?),
                0x0E => {
                    let n = self.b.count("ways in a br_table", 256)?;
                    let ways = (0..n).map(|_| self.within("block", depth)).collect::<Read<_>>()?;
                    Code::BrTable(ways, self.within("block", depth)?)
                }
                0x0F => Code::Return,
                0x10 => Code::Call(self.within("function", self.functions)?),
                0x11 => return self.b.fail("calls a function through a table (call_indirect); call it by name"),
                0x1A => Code::Drop,
                0x1B => Code::Select,
                0x20 => Code::Get(self.within("local", self.locals)?),
                0x21 => Code::Set(self.within("local", self.locals)?),
                0x22 => Code::Tee(self.within("local", self.locals)?),
                0x23 => Code::GlobalGet(self.within("global", self.globals)?),
                0x24 => Code::GlobalSet(self.within("global", self.globals)?),
                0x28 | 0x2A | 0x2C..=0x2F => {
                    let width = match c { 0x28 => Width::Word, 0x2A => Width::Float, 0x2C => Width::Part(8, true), 0x2D => Width::Part(8, false), 0x2E => Width::Part(16, true), _ => Width::Part(16, false) };
                    if self.b.u32()? > 2 { return self.b.fail("a load claims more than 4-byte alignment"); }
                    Code::Load { width, offset: self.b.u32()? }
                }
                0x36..=0x3E => return self.b.fail("writes to memory; a shader has none to write to. Arrays that stay in locals are fine: index them by constants, or let the loop over them unroll"),
                0x3F | 0x40 => return self.b.fail("asks for memory"),
                0x41 => Code::Const(Num::I32, self.b.i32()? as u32),
                0x43 => Code::Const(Num::F32, self.b.float()?),
                0xFC => match self.b.u32()? { n @ (0 | 1) => Code::Num(Op::of(0xFC00 + n).expect("listed")), n => return self.b.fail(format!("uses instruction 0xfc {n}, which shaders do not have")) },
                0xFD => return self.b.fail("uses vector instructions; write one ray at a time, and the renderer runs many side by side"),
                0xFE => return self.b.fail("uses threads"),
                0x29 | 0x30..=0x35 | 0x42 | 0x50..=0x5A | 0x79..=0x8A | 0xA7 | 0xAE..=0xB1 | 0xC2..=0xC4 => return self.b.fail("uses 64-bit integers (i64); shaders have i32 and f32"),
                0x2B | 0x44 | 0x61..=0x66 | 0x99..=0xA6 | 0xAA | 0xAB | 0xB4..=0xBB | 0xBD | 0xBF | 0xAC | 0xAD => return self.b.fail("uses 64-bit floats (f64); shaders have i32 and f32, so write 0.5f32, and cos(x) from render.rs in place of x.cos(), which works in 64 bits inside"),
                _ => match Op::of(c as u32) { Some(o) => Code::Num(o), None => return self.b.fail(format!("uses instruction {c:#x}, which shaders do not have")) },
            };
            out.push(Step { at, code });
        }
    }
}
