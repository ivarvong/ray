//! A small language for GPU kernels, embedded in Rust. `build` writes programs,
//! `check` accepts or rejects them, `interpret` says what they mean, and `metal`
//! and `spirv` turn them into something a GPU driver takes. A backend is right
//! when its output equals the interpreter's, bit for bit.

pub mod build;
pub mod check;
pub mod interpret;
pub mod ir;
pub mod math;
pub mod metal;
pub mod passes;
pub mod simd;
pub mod spirv;
pub mod wgsl;

pub use build::*;
pub use check::check;
pub use interpret::{Interpreter, Tiny};
pub use ir::Program;
