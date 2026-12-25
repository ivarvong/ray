//! SIMD kernels as WebAssembly, run by node. One thread and one memory, as small
//! Wasm hosts have.

use crate::device::{Compiled, Device};
use kernel::{simd, Program};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

/// Wasm has no exact fused multiply-add. How to go without.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fused {
    /// The relaxed instruction: rounded once where the chip can, which every
    /// server has done for ten years. The module's `fused` says whether this
    /// one does, and running it stops if not.
    Relaxed,
    /// From 64-bit floats, exact anywhere.
    Emulated,
    /// Rounded twice: other bits than everywhere else.
    Twice,
}
pub struct Wasm {
    pub fused: Fused,
    /** shaders stay modules of their own, written by `shader::encode`, and the engine never sees their code */
    pub apart: bool,
}

struct Module {
    dir: PathBuf,
    lengths: Vec<usize>,
}

const RUNNER: &str = include_str!("wasm_run.mjs");
static RUNS: AtomicU32 = AtomicU32::new(0);

fn io(e: std::io::Error) -> String {
    e.to_string()
}

impl Wasm {
    pub fn open(fused: Fused) -> Result<Wasm, String> {
        let there = |name: &str| {
            Command::new(name).arg("--version").output().is_ok_and(|o| o.status.success())
        };
        for name in ["clang++", "wasm-ld", "node"] {
            if !there(name) {
                return Err(format!("{name} is not here"));
            }
        }
        Ok(Wasm { fused, apart: false })
    }
    /// The module as a file, for a host to load.
    pub fn build(&self, p: &Program, to: &Path) -> Result<(), String> {
        let dir = to.with_extension("parts");
        std::fs::create_dir_all(&dir).map_err(io)?;
        std::fs::write(dir.join("simd.h"), simd::HEADER).map_err(io)?;
        std::fs::write(dir.join("kernel.cpp"), self.source(p)).map_err(io)?;
        let how: &[&str] = match self.fused {
            Fused::Relaxed => &["-mrelaxed-simd", "-DFMA_RELAXED"],
            Fused::Emulated => &[],
            Fused::Twice => &["-DFMA_TWICE"],
        };
        let out = Command::new("clang++")
            .args([
                "--target=wasm32",
                "-std=c++17",
                "-O2",
                "-msimd128",
                "-mbulk-memory",
                "-ffp-contract=off",
                "-fno-math-errno",
                "-fno-strict-aliasing",
                "-fno-exceptions",
                "-w",
                "-nostdlib",
                "-I",
            ])
            .arg(&dir)
            .args(how)
            .args([
                "-Wl,--no-entry",
                "-Wl,--export=run",
                "-Wl,--export=fused",
                "-Wl,--export=__heap_base",
                "-Wl,--import-memory",
                "-Wl,-z,stack-size=1048576",
                "-Wl,--strip-all",
                "-Wl,--max-memory=4294967296",
            ])
            .arg(dir.join("kernel.cpp"))
            .arg("-o")
            .arg(to)
            .output()
            .map_err(io)?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).chars().take(4000).collect());
        }
        std::fs::remove_dir_all(&dir).map_err(io)
    }
}

/// Functions that came from a shader file.
fn outside(name: &str) -> bool {
    name.starts_with("shader_")
}

impl Device for Wasm {
    fn name(&self) -> String {
        format!(
            "Wasm in node, 4 rays at once, one thread{}, {}",
            if self.apart { ", shaders apart" } else { "" },
            match self.fused {
                Fused::Relaxed => "relaxed multiply-add",
                Fused::Emulated => "multiply-add from 64-bit floats",
                Fused::Twice => "multiply, then add",
            }
        )
    }
    fn source(&self, p: &Program) -> String {
        simd::emit_open(p, 4, &|name| self.apart && outside(name))
    }
    fn compile(&self, p: &Program) -> Result<Box<dyn Compiled>, String> {
        let dir = std::env::temp_dir().join(format!(
            "wasm-{}-{}",
            std::process::id(),
            RUNS.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).map_err(io)?;
        std::fs::write(dir.join("run.mjs"), RUNNER).map_err(io)?;
        if self.fused == Fused::Twice {
            std::fs::write(dir.join("inexact"), []).map_err(io)?;
        }
        if self.apart && p.funcs.iter().any(|f| outside(&f.name)) {
            let theirs: Vec<&kernel::ir::Func> =
                p.funcs.iter().filter(|f| outside(&f.name)).collect();
            std::fs::write(dir.join("shader.wasm"), shader::encode::module(&theirs, 1 << 20))
                .map_err(io)?;
            for f in &theirs {
                std::fs::write(dir.join(format!("{}.glue", f.name)), shader::encode::over(f))
                    .map_err(io)?;
            }
            std::fs::write(
                dir.join("outside"),
                format!(
                    "{} {}",
                    p.buffer("knobs").unwrap_or(0),
                    theirs.iter().map(|f| f.name.as_str()).collect::<Vec<_>>().join(" ")
                ),
            )
            .map_err(io)?;
        }
        self.build(p, &dir.join("kernel.wasm"))?;
        let m = Module { dir, lengths: vec![0; p.buffers.len()] };
        for i in 0..p.buffers.len() {
            std::fs::write(m.file(i), []).map_err(io)?;
        }
        Ok(Box::new(m))
    }
}

impl Module {
    fn file(&self, buffer: usize) -> PathBuf {
        self.dir.join(format!("{buffer}.words"))
    }
}
impl Drop for Module {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Compiled for Module {
    fn load(&mut self, buffer: usize, words: &[u32]) -> Result<(), String> {
        self.lengths[buffer] = words.len();
        std::fs::write(
            self.file(buffer),
            words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>(),
        )
        .map_err(io)
    }
    fn read(&self, buffer: usize) -> Vec<u32> {
        std::fs::read(self.file(buffer))
            .unwrap_or_default()
            .chunks_exact(4)
            .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect()
    }
    fn run(&mut self, items: u32) -> Result<f64, String> {
        let out = Command::new("node")
            .arg(self.dir.join("run.mjs"))
            .arg(&self.dir)
            .args([
                self.lengths.len().to_string(),
                items.to_string(),
                (simd::SPARE * 4).to_string(),
            ])
            .output()
            .map_err(io)?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).chars().take(2000).collect());
        }
        String::from_utf8_lossy(&out.stdout).trim().parse().map_err(|_| "node gave no time".into())
    }
}
