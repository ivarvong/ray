//! The one interface every way of running a kernel meets, the interpreter included.

use kernel::{ir::Buffer, Interpreter, Program, Tiny};

pub trait Device {
    fn name(&self) -> String;
    /// What subnormal numbers do here, as found by `probe`.
    fn compile(&self, p: &Program) -> Result<Box<dyn Compiled>, String>;
    /// The kernel as this device is given it, for people to read.
    fn source(&self, p: &Program) -> String;
}

/// A kernel with its buffers. Buffers go by position in the program.
pub trait Compiled {
    fn load(&mut self, buffer: usize, words: &[u32]) -> Result<(), String>;
    /// Runs items 0..n and waits. Returns the seconds the device worked.
    fn run(&mut self, items: u32) -> Result<f64, String>;
    fn read(&self, buffer: usize) -> Vec<u32>;
}

/// Compiles, fills, runs once and returns every buffer.
pub fn run_once(
    d: &dyn Device,
    p: &Program,
    buffers: &[Vec<u32>],
    items: u32,
) -> Result<Vec<Vec<u32>>, String> {
    let mut k = d.compile(p)?;
    for (i, b) in buffers.iter().enumerate() {
        k.load(i, b)?;
    }
    k.run(items)?;
    Ok((0..buffers.len()).map(|i| k.read(i)).collect())
}

pub struct Reference(pub Tiny);
struct Interpreted {
    it: Interpreter,
    what: Vec<Buffer>,
    buffers: Vec<Vec<u32>>,
}

impl Device for Reference {
    fn name(&self) -> String {
        format!(
            "interpreter, tiny numbers {}",
            if self.0 == Tiny::Keep { "kept" } else { "flushed" }
        )
    }
    fn compile(&self, p: &Program) -> Result<Box<dyn Compiled>, String> {
        Ok(Box::new(Interpreted {
            it: Interpreter::new(p, self.0)?,
            what: p.buffers.clone(),
            buffers: vec![vec![]; p.buffers.len()],
        }))
    }
    fn source(&self, p: &Program) -> String {
        format!("{p:#?}")
    }
}
impl Compiled for Interpreted {
    fn load(&mut self, buffer: usize, words: &[u32]) -> Result<(), String> {
        self.buffers[buffer] = words.to_vec();
        Ok(())
    }
    fn run(&mut self, items: u32) -> Result<f64, String> {
        let start = std::time::Instant::now();
        self.it.run(&mut self.buffers, items)?;
        Ok(start.elapsed().as_secs_f64())
    }
    fn read(&self, buffer: usize) -> Vec<u32> {
        debug_assert!(buffer < self.what.len());
        self.buffers[buffer].clone()
    }
}
