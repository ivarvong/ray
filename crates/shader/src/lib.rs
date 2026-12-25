//! Shaders that anyone can write, as small Wasm files, made into the renderer's
//! own code.
//!
//! `wasm` reads a file and refuses all it does not know. `lower` turns each
//! stage into a function of our kernel language, whose meaning every engine
//! shares bit for bit. From there `run` works it out natively, one place
//! at a time for the reference or eight for `stream`; `encode` writes Wasm of our own, four rays at once; and
//! `gpu` compiles it into its loops. What was sent is never run.

pub mod door;
pub mod encode;
pub mod honest;
pub mod lens;
pub mod lower;
pub mod material;
pub mod params;
pub(crate) mod plan;
pub mod run;
pub mod sculpt;
pub mod sky;
pub mod wasm;
mod weave;

use door::{Stage, STAGES};
use kernel::ir::{Buffer, Func, Program, Ty};
use params::{Layout, Param, Value};
use wasm::{refuse, Module, Num, Read};

pub use wasm::Refusal;

/// Functions for shaders, as a shader file: they come in by the same door.
/// `maths/build.sh` makes it from `maths/lib.rs`.
pub const MATHS: &[u8] = include_bytes!("../maths/maths.wasm");

/// What each of them does.
pub const MATHS_HELP: &[(&str, &str)] = &[
    ("sin", "of x in radians"),
    ("cos", ""),
    ("sin_turns", "of t whole turns, for any t"),
    ("cos_turns", ""),
    ("turns_of", "direction of (x, y) in whole turns from the x axis towards y, 0 up to but not 1"),
    ("exp", "e to the x"),
    ("ln", "natural logarithm; -87.3 at 0 and below"),
    ("pow", "x to the y, for x from 0 up"),
    ("noise", "smooth noise in space, one bump a unit, from -1 to 1"),
    ("fresnel", "share a clear face reflects: cosine to it, index beyond over index here"),
    ("fresnel_metal", "share a metal reflects: cosine, n and k"),
    ("min", ""),
    ("max", ""),
    ("clamp", "x between low and high"),
    ("round", "to the nearest whole number"),
    ("copysign", "x with the sign of s"),
];

pub fn maths() -> &'static Module {
    static ONCE: std::sync::OnceLock<Module> = std::sync::OnceLock::new();
    ONCE.get_or_init(|| wasm::read(MATHS).expect("our own maths pass our own door"))
}

/// What a file can be used as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /** brings its own scattering, gives off light, or both */
    Material,
    /** gives a colour, a number or both to a material of ours */
    Pattern,
    /** light from outside the scene */
    Sky,
    /** something to look at, by how far places are from it */
    Shape,
    /** where each ray leaves the camera */
    Lens,
}

/// A checked file, ready to be compiled for any engine.
#[derive(Clone, Debug)]
pub struct Shader {
    pub kind: Kind,
    pub params: Vec<Param>,
    pub layout: Layout,
    stages: Vec<(Stage, Func)>,
    file: std::sync::Arc<Module>,
    /** its loops may take together, a stage */
    pub turns: u32,
    /** of the file, for caches */
    pub hash: u64,
}

impl Shader {
    pub fn read(file: &[u8]) -> Read<Shader> {
        Shader::read_with(file, lower::TURNS)
    }
    /// With another allowance of loop turns. It costs a shader without loops
    /// nothing; one that uses it all takes as long as `price` says.
    pub fn read_with(file: &[u8], turns: u32) -> Read<Shader> {
        let m = wasm::read(file)?;
        let params = params::read(&m.params)?;
        let layout = Layout::new(&m.data, &params);
        let mut stages = vec![];
        for s in STAGES {
            if let Some(f) = lower::stage(&m, maths(), &params, &layout, s, turns, false)? {
                stages.push((s, f));
            }
        }
        let has = |s: Stage| stages.iter().any(|x| x.0 == s);
        let any = |of: &[Stage]| of.iter().any(|&s| has(s));
        let kind = match (any(&[Stage::Eval, Stage::Glow]), any(&[Stage::Color, Stage::Number]), any(&[Stage::Sky]), has(Stage::Distance), has(Stage::Ray)) {
            _ if any(&[Stage::Sample, Stage::Surface]) && !has(Stage::Eval) => return refuse("`surface` and `sample` belong to a material with an `eval`; there is none"),
            _ if has(Stage::Aim) && !has(Stage::Sky) => return refuse("`aim` belongs to a sky; there is no `sky`"),
            _ if has(Stage::Distance) != has(Stage::Reach) => return refuse("a shape needs both `distance` and `reach`, which says how far it goes"),
            (true, false, false, false, false) => Kind::Material,
            (false, true, false, false, false) => Kind::Pattern,
            (false, false, true, false, false) => Kind::Sky,
            (false, false, false, true, false) => Kind::Shape,
            (false, false, false, false, true) => Kind::Lens,
            (false, false, false, false, false) => return refuse("exports no stage: a material exports `eval`, and usually `sample` and `surface`; a lamp `glow`; a sky `sky`; a pattern `color` or `number`; a shape `distance` and `reach`; a lens `ray`"),
            _ => return refuse("is more than one of a material, a pattern, a sky, a shape and a lens; make a file for each"),
        };
        let s = Shader {
            kind,
            params,
            layout,
            stages,
            file: std::sync::Arc::new(m),
            turns,
            hash: hash(file),
        };
        // The last word is the kernel language's own checker, which shares no
        // code with what wrote these functions.
        for (stage, _) in &s.stages {
            kernel::check(&s.probe(*stage)).map_err(|e| Refusal {
                why: format!("cannot be made into sound code ({e}); please report this file"),
                at: None,
                function: Some(stage.name().into()),
            })?;
        }
        Ok(s)
    }
    pub fn stage(&self, s: Stage) -> Option<&Func> {
        self.stages.iter().find(|x| x.0 == s).map(|x| &x.1)
    }
    /// A stage that gives what the shader gave, odd numbers and all. Only for
    /// looking at: nothing that renders may use it.
    pub fn raw(&self, s: Stage) -> Option<Func> {
        lower::stage(&self.file, maths(), &self.params, &self.layout, s, self.turns, true)
            .ok()
            .flatten()
    }
    pub fn stages(&self) -> impl Iterator<Item = (Stage, &Func)> {
        self.stages.iter().map(|x| (x.0, &x.1))
    }
    /// Whether a lens sends colours different ways: whether it asks for the wavelength.
    pub fn parts_colours(&self) -> bool {
        let Some(f) = self.stage(Stage::Ray) else { return false };
        let nm: Vec<u32> = Stage::Ray
            .takes()
            .iter()
            .zip(&f.params)
            .filter(|(i, _)| matches!(i, door::In::Nm(_)))
            .map(|(_, &p)| p)
            .collect();
        let mut used = false;
        f.body.uses(&mut |i| used |= nm.contains(&i));
        used
    }
    /// Whether anything in it changes with time.
    pub fn tells_time(&self) -> bool {
        self.stages.iter().any(|(s, f)| {
            s.takes().iter().zip(&f.params).any(|(i, &p)| {
                let mut used = false;
                f.body.uses(&mut |i| used |= i == p);
                used && *i == door::In::Time
            })
        })
    }
    /// The most operations one ray can cost at one surface.
    pub fn price(&self) -> u64 {
        self.stages.iter().map(|(_, f)| lower::price(f, self.turns)).sum()
    }
    /// The whole shader as Wasm of our own; see `encode`. `words` is how many
    /// numbers its materials have together.
    pub fn wasm(&self, words: u32) -> Vec<u8> {
        encode::module(&self.stages.iter().map(|x| &x.1).collect::<Vec<_>>(), words)
    }
    /// What our Wasm of it costs to compile.
    pub fn weight(&self) -> encode::Weight {
        encode::weigh(&self.wasm(1))
    }
    /// A material's row of numbers, with what the scene gives by name.
    pub fn row(&self, with: &[(String, Value)]) -> Result<Vec<u32>, String> {
        params::row(&self.params, &self.layout, with)
    }

    /// A kernel that runs one stage on numbers from a buffer: `asks` holds a
    /// row of inputs for each item, `gives` gets a row of outputs.
    pub fn probe(&self, stage: Stage) -> Program {
        probe(self.stage(stage).expect("the shader has this stage"))
    }
}

/// See `Shader::probe`.
pub fn probe(f: &Func) -> Program {
    use kernel::ir::{Bin, Block, Op, Stmt};
    let (n, m) = (f.params.len() as u32, f.body.yields.len() as u32);
    let mut types = vec![Ty::U32];
    let mut stmts = vec![];
    let mut put = |t: Ty, op: Op, stmts: &mut Vec<Stmt>| {
        types.push(t);
        let i = types.len() as u32 - 1;
        stmts.push(Stmt::Let(i, op));
        i
    };
    let width = put(Ty::U32, Op::Const(Ty::U32, n), &mut stmts);
    let row = put(Ty::U32, Op::Bin(Bin::IMul, 0, width), &mut stmts);
    let args: Vec<u32> = f
        .params
        .iter()
        .enumerate()
        .map(|(k, &p)| {
            let k = put(Ty::U32, Op::Const(Ty::U32, k as u32), &mut stmts);
            let at = put(Ty::U32, Op::Bin(Bin::IAdd, row, k), &mut stmts);
            let v = put(Ty::U32, Op::Load(1, at), &mut stmts);
            if f.types[p as usize] == Ty::U32 {
                v
            } else {
                put(Ty::F32, Op::Un(kernel::ir::Un::AsF32, v), &mut stmts)
            }
        })
        .collect();
    let kinds: Vec<Ty> = f.body.yields.iter().map(|&y| f.types[y as usize]).collect();
    let out: Vec<u32> = kinds
        .iter()
        .map(|&t| {
            types.push(t);
            types.len() as u32 - 1
        })
        .collect();
    stmts.push(Stmt::Call { func: 0, args, out: out.clone() });
    let mut put = |t: Ty, op: Op, stmts: &mut Vec<Stmt>| {
        types.push(t);
        let i = types.len() as u32 - 1;
        stmts.push(Stmt::Let(i, op));
        i
    };
    let width = put(Ty::U32, Op::Const(Ty::U32, m), &mut stmts);
    let row = put(Ty::U32, Op::Bin(Bin::IMul, 0, width), &mut stmts);
    for (k, (&o, &t)) in out.iter().zip(&kinds).enumerate() {
        let k = put(Ty::U32, Op::Const(Ty::U32, k as u32), &mut stmts);
        let at = put(Ty::U32, Op::Bin(Bin::IAdd, row, k), &mut stmts);
        let v = match t {
            Ty::F32 => put(Ty::U32, Op::Un(kernel::ir::Un::AsU32, o), &mut stmts),
            Ty::U32 => o,
            Ty::Bool => {
                let (a, b) = (
                    put(Ty::U32, Op::Const(Ty::U32, 1), &mut stmts),
                    put(Ty::U32, Op::Const(Ty::U32, 0), &mut stmts),
                );
                put(Ty::U32, Op::Select(o, a, b), &mut stmts)
            }
        };
        stmts.push(Stmt::Store { buffer: 2, at, value: v });
    }
    let buffer = |name: &str, output| Buffer { name: name.into(), ty: Ty::U32, output };
    let entry = Func {
        name: "probe".into(),
        params: vec![0],
        types,
        arrays: vec![],
        body: Block { stmts, yields: vec![] },
    };
    Program {
        funcs: vec![f.clone(), entry],
        buffers: vec![buffer("knobs", false), buffer("asks", false), buffer("gives", true)],
        by_hand: vec![],
    }
}

/// FNV-1a.
fn hash(b: &[u8]) -> u64 {
    b.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

/// A function's types, as people write them.
pub fn spell(params: &[Num], result: Option<Num>) -> String {
    let p = params.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(", ");
    format!("({p}){}", result.map_or(String::new(), |r| format!(" -> {r}")))
}
