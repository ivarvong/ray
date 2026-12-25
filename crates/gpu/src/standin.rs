//! Generated C++, compiled by clang and run on the CPU: the Metal source
//! against a small stand-in for Metal's library, which catches wrong text
//! before a Mac sees it, and SIMD code, the fast way to run a kernel here.

use crate::device::{Compiled, Device};
use crate::dynamic::Library;
use kernel::{ir::Ty, simd, Program};
use std::fmt::Write;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Way {
    Metal,
    /** what exactness costs */
    MetalFastMath,
    /** items side by side: 4, 8 or 16 */
    Simd(u32),
}
pub struct StandIn {
    pub way: Way,
}

/// How often each branch and loop of a SIMD kernel ran, and with how many lanes on.
pub struct Tally(*const u64, Vec<String>);
impl Tally {
    pub fn read(&self) -> Vec<(String, [u64; 3])> {
        self.1
            .iter()
            .enumerate()
            .map(|(i, n)| unsafe { (n.clone(), std::array::from_fn(|k| *self.0.add(3 * i + k))) })
            .collect()
    }
}

type Run = unsafe extern "C" fn(*const *mut u32, *const AtomicU32, u32);
struct Kernel {
    run: Run,
    library: Library,
    /** as loaded, with spare words after */
    buffers: Vec<Vec<u32>>,
    lengths: Vec<usize>,
}

impl StandIn {
    /// The widest vectors that this CPU has, up to so many numbers. Any CPU has 4.
    pub fn widest(most: u32) -> StandIn {
        [16, 8, 4]
            .into_iter()
            .filter(|&n| n <= most)
            .find_map(|n| StandIn::open(Way::Simd(n)).ok())
            .expect("clang++")
    }
    pub fn open(way: Way) -> Result<StandIn, String> {
        let can = match way {
            #[cfg(target_arch = "x86_64")]
            Way::Simd(16) => {
                is_x86_feature_detected!("avx512f") && is_x86_feature_detected!("avx512dq")
            }
            #[cfg(target_arch = "x86_64")]
            Way::Simd(8) => is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma"),
            Way::Simd(n) => n == 4,
            _ => true,
        };
        if !can {
            return Err(format!("this CPU cannot do {way:?}"));
        }
        let found =
            Command::new("clang++").arg("--version").output().is_ok_and(|o| o.status.success());
        if found {
            Ok(StandIn { way })
        } else {
            Err("clang++ is not here".into())
        }
    }
    fn text(&self, p: &Program) -> String {
        let exact = match self.way {
            Way::Simd(n) => return simd::emit(p, n),
            w => w == Way::Metal,
        };
        let mut s = kernel::metal::emit(p, exact);
        s += "\nextern \"C\" void run(uint* const* b, uint* next, uint items) {\n    for (uint from; (from = __atomic_fetch_add(next, 64, __ATOMIC_RELAXED)) < items;)\n        for (uint i = from; i < items && i < from + 64; i++) ";
        let args =
            p.buffers.iter().enumerate().map(|(i, b)| {
                format!("({}*)b[{i}]", if b.ty == Ty::F32 { "float" } else { "uint" })
            });
        let _ = writeln!(
            s,
            "k_{}({});\n}}",
            p.entry().name,
            args.chain(["i".into()]).collect::<Vec<_>>().join(", ")
        );
        s
    }
}

impl Device for StandIn {
    fn name(&self) -> String {
        match self.way {
            Way::Metal => "Metal source as C++ on the CPU".into(),
            Way::MetalFastMath => "Metal source as C++ on the CPU, fast math".into(),
            Way::Simd(n) => format!("CPU SIMD, {n} rays at once"),
        }
    }
    fn source(&self, p: &Program) -> String {
        match self.way {
            Way::Simd(n) => simd::emit(p, n),
            w => kernel::metal::emit(p, w == Way::Metal),
        }
    }
    fn compile(&self, p: &Program) -> Result<Box<dyn Compiled>, String> {
        Ok(Box::new(self.build(p, "")?))
    }
}
impl StandIn {
    /// The kernel with counters in it, which slow it down.
    pub fn tallied(&self, p: &Program) -> Result<(Box<dyn Compiled>, Tally), String> {
        let places = simd::places(p, if let Way::Simd(n) = self.way { n } else { 0 });
        let k = self.build(p, &format!("-DTALLY={}", places.len()))?;
        let t = unsafe { k.library.get::<*const u64>("tally")? };
        Ok((Box::new(k), Tally(t, places)))
    }
    fn build(&self, p: &Program, extra: &str) -> Result<Kernel, String> {
        let text = self.text(p);
        let (header, held) = if let Way::Simd(_) = self.way {
            ("simd.h", simd::HEADER)
        } else {
            ("metal_stdlib", include_str!("metal_stdlib.h"))
        };
        let mut h = DefaultHasher::new();
        (&text, self.way, held, extra).hash(&mut h);
        let dir = std::env::temp_dir().join(format!("kernel-{:016x}", h.finish()));
        let library = dir.join("kernel.so");
        if !library.exists() {
            let io = |e: std::io::Error| e.to_string();
            // Built aside and moved in whole, as others may want the same one now.
            static BUILDS: AtomicU32 = AtomicU32::new(0);
            let aside = dir.join(format!(
                "{}-{}",
                std::process::id(),
                BUILDS.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&aside).map_err(io)?;
            std::fs::write(aside.join(header), held).map_err(io)?;
            std::fs::write(aside.join("kernel.cpp"), text).map_err(io)?;
            let out = Command::new("clang++")
                .args([
                    "-std=c++17",
                    "-O2",
                    if cfg!(target_arch = "aarch64") { "-mcpu=native" } else { "-march=native" },
                    if self.way == Way::MetalFastMath {
                        "-ffast-math"
                    } else {
                        "-ffp-contract=off"
                    },
                ])
                .args(["-fno-math-errno", "-fno-strict-aliasing", "-shared", "-fPIC", "-w", "-I"])
                .arg(&aside)
                .args(extra.split_whitespace())
                .arg(aside.join("kernel.cpp"))
                .arg("-o")
                .arg(aside.join("kernel.so"))
                .output()
                .map_err(io)?;
            if !out.status.success() {
                return Err(String::from_utf8_lossy(&out.stderr).chars().take(4000).collect());
            }
            for f in [header, "kernel.cpp", "kernel.so"] {
                std::fs::rename(aside.join(f), dir.join(f)).map_err(io)?;
            }
            std::fs::remove_dir(&aside).map_err(io)?;
        }
        let library = Library::open(&library.to_string_lossy())?;
        Ok(Kernel {
            run: unsafe { library.get::<Run>("run")? },
            library,
            buffers: vec![vec![0; simd::SPARE]; p.buffers.len()],
            lengths: vec![0; p.buffers.len()],
        })
    }
}

/// Asks for large pages, so that rays that jump around in big scenes do not
/// also wait for addresses to be looked up. Only a hint.
fn large_pages(v: &mut Vec<u32>, len: usize) {
    const PAGE: usize = 2 << 20;
    v.reserve(len);
    #[cfg(target_os = "linux")]
    if len * 4 >= PAGE {
        extern "C" {
            fn madvise(
                at: *mut std::ffi::c_void,
                len: usize,
                advice: std::ffi::c_int,
            ) -> std::ffi::c_int;
        }
        let (from, to) = (v.as_mut_ptr() as usize, v.as_mut_ptr() as usize + v.capacity() * 4);
        let (from, to) = (from.next_multiple_of(PAGE), to / PAGE * PAGE);
        const HUGEPAGE: std::ffi::c_int = 14;
        if to > from {
            unsafe {
                madvise(from as *mut _, to - from, HUGEPAGE);
            }
        }
    }
}

impl Compiled for Kernel {
    fn load(&mut self, buffer: usize, words: &[u32]) -> Result<(), String> {
        let b = &mut self.buffers[buffer];
        b.clear();
        large_pages(b, words.len() + simd::SPARE);
        b.extend_from_slice(words);
        b.resize(words.len() + simd::SPARE, 0);
        self.lengths[buffer] = words.len();
        Ok(())
    }
    fn read(&self, buffer: usize) -> Vec<u32> {
        self.buffers[buffer][..self.lengths[buffer]].to_vec()
    }
    fn run(&mut self, items: u32) -> Result<f64, String> {
        struct Shared(Vec<*mut u32>);
        // Kernels write each word from one item only, which the interpreter checks.
        unsafe impl Sync for Shared {}
        let b = Shared(self.buffers.iter_mut().map(|b| b.as_mut_ptr()).collect());
        let (b, run, next) = (&b, self.run, AtomicU32::new(0));
        let start = std::time::Instant::now();
        let threads = std::env::var("KERNEL_THREADS")
            .ok()
            .and_then(|n| n.parse().ok())
            .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get()));
        std::thread::scope(|s| {
            for _ in 0..threads {
                s.spawn(|| {
                    let b: &Shared = b;
                    unsafe { run(b.0.as_ptr(), &next, items) }
                });
            }
        });
        Ok(start.elapsed().as_secs_f64())
    }
}
