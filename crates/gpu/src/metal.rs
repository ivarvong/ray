//! Apple's Metal through the Objective-C runtime, by hand: a dozen messages.
//! Everything is looked up when it runs, so this file is compiled and checked
//! on every system, though only a Mac can open the device.

use crate::device::{Compiled, Device};
use crate::dynamic::Library;
use kernel::Program;
use std::ffi::{c_char, c_void, CStr, CString};
use std::rc::Rc;

type Id = *mut c_void;
#[repr(C)]
#[derive(Clone, Copy)]
struct Size {
    width: usize,
    height: usize,
    depth: usize,
}

/// MTLMathMode.
const SAFE: isize = 0;
const FAST: isize = 2;

struct Runtime {
    send: *const c_void,
    selector: unsafe extern "C" fn(*const c_char) -> Id,
    class: unsafe extern "C" fn(*const c_char) -> Id,
    push: unsafe extern "C" fn() -> Id,
    pop: unsafe extern "C" fn(Id),
}

/// Sends a message. Argument and result types must match the method's own.
macro_rules! send {
    ($r:expr, $to:expr, $name:literal $(, $a:expr => $t:ty)* ; $out:ty) => {{
        let f: unsafe extern "C" fn(Id, Id $(, $t)*) -> $out = std::mem::transmute($r.send);
        f($to, ($r.selector)(concat!($name, "\0").as_ptr().cast()) $(, $a)*)
    }};
}

impl Runtime {
    fn load() -> Result<Runtime, String> {
        let l = Library::open("/usr/lib/libobjc.A.dylib")?;
        unsafe {
            Ok(Runtime {
                send: l.get("objc_msgSend")?,
                selector: l.get("sel_registerName")?,
                class: l.get("objc_getClass")?,
                push: l.get("objc_autoreleasePoolPush")?,
                pop: l.get("objc_autoreleasePoolPop")?,
            })
        }
    }
    unsafe fn string(&self, s: &str) -> Id {
        let c = CString::new(s.replace('\0', " ")).expect("no zero bytes are left");
        send!(self, (self.class)(c"NSString".as_ptr()), "stringWithUTF8String:", c.as_ptr() => *const c_char; Id)
    }
    unsafe fn text(&self, s: Id) -> String {
        if s.is_null() {
            return String::new();
        }
        let p = send!(self, s, "UTF8String"; *const c_char);
        if p.is_null() {
            String::new()
        } else {
            CStr::from_ptr(p).to_string_lossy().into_owned()
        }
    }
    unsafe fn why(&self, error: Id) -> String {
        if error.is_null() {
            "no reason given".into()
        } else {
            self.text(send!(self, error, "localizedDescription"; Id))
        }
    }
    unsafe fn answers(&self, to: Id, name: &CStr) -> bool {
        send!(self, to, "respondsToSelector:", (self.selector)(name.as_ptr()) => Id; bool)
    }
    unsafe fn release(&self, x: Id) {
        if !x.is_null() {
            send!(self, x, "release"; ())
        }
    }
}

struct Core {
    r: Runtime,
    device: Id,
    queue: Id,
}
pub struct Metal {
    core: Rc<Core>,
    /** false: fast math, to learn what exactness costs */
    pub exact: bool,
}

impl Metal {
    pub fn open() -> Result<Metal, String> {
        let r = Runtime::load().map_err(|_| "Metal needs a Mac")?;
        let l = Library::open("/System/Library/Frameworks/Metal.framework/Metal")?;
        unsafe {
            let make: unsafe extern "C" fn() -> Id = l.get("MTLCreateSystemDefaultDevice")?;
            let device = make();
            if device.is_null() {
                return Err("this Mac offers no Metal device to this session".into());
            }
            let queue = send!(r, device, "newCommandQueue"; Id);
            if queue.is_null() {
                return Err("Metal gave no command queue".into());
            }
            Ok(Metal { core: Rc::new(Core { r, device, queue }), exact: true })
        }
    }
    /// Chip, newest Apple GPU family it belongs to, and memory it may use.
    pub fn about(&self) -> String {
        let c = &*self.core;
        unsafe {
            // MTLGPUFamilyApple1 is 1001 and so on.
            let family = (1..=20)
                .rev()
                .find(|k| send!(c.r, c.device, "supportsFamily:", 1000 + k => isize; bool))
                .unwrap_or(0);
            let bytes = send!(c.r, c.device, "recommendedMaxWorkingSetSize"; u64);
            format!(
                "{}, Apple GPU family {family}, {:.0} GB usable",
                c.r.text(send!(c.r, c.device, "name"; Id)),
                bytes as f64 / 1e9
            )
        }
    }
}

struct Kernel {
    core: Rc<Core>,
    pipeline: Id,
    buffers: Vec<(Id, usize)>,
    group: usize,
}

impl Device for Metal {
    fn name(&self) -> String {
        unsafe {
            format!(
                "Metal on {}",
                self.core.r.text(send!(self.core.r, self.core.device, "name"; Id))
            )
        }
    }
    fn source(&self, p: &Program) -> String {
        kernel::metal::emit(p, self.exact)
    }
    fn compile(&self, p: &Program) -> Result<Box<dyn Compiled>, String> {
        let r = &self.core.r;
        unsafe {
            let pool = (r.push)();
            let options = send!(r, send!(r, (r.class)(c"MTLCompileOptions".as_ptr()), "alloc"; Id), "init"; Id);
            // The source says the same in pragmas; older systems know only the last.
            if r.answers(options, c"setMathMode:") {
                send!(r, options, "setMathMode:", if self.exact { SAFE } else { FAST } => isize; ());
                send!(r, options, "setMathFloatingPointFunctions:", self.exact as isize => isize; ());
            } else {
                send!(r, options, "setFastMathEnabled:", !self.exact => bool; ());
            }
            let mut error: Id = std::ptr::null_mut();
            let library = send!(r, self.core.device, "newLibraryWithSource:options:error:", r.string(&self.source(p)) => Id, options => Id, &mut error => *mut Id; Id);
            r.release(options);
            let made = if library.is_null() {
                Err(format!("Metal refused the source: {}", r.why(error)))
            } else {
                let f = send!(r, library, "newFunctionWithName:", r.string(&format!("k_{}", p.entry().name)) => Id; Id);
                let mut error: Id = std::ptr::null_mut();
                let pipeline = send!(r, self.core.device, "newComputePipelineStateWithFunction:error:", f => Id, &mut error => *mut Id; Id);
                r.release(f);
                r.release(library);
                if pipeline.is_null() {
                    Err(format!("Metal could not build the kernel: {}", r.why(error)))
                } else {
                    let group = send!(r, pipeline, "maxTotalThreadsPerThreadgroup"; usize);
                    Ok(Box::new(Kernel {
                        core: self.core.clone(),
                        pipeline,
                        buffers: vec![(std::ptr::null_mut(), 0); p.buffers.len()],
                        group,
                    }) as Box<dyn Compiled>)
                }
            };
            (r.pop)(pool);
            made
        }
    }
}

impl Compiled for Kernel {
    fn load(&mut self, buffer: usize, words: &[u32]) -> Result<(), String> {
        let r = &self.core.r;
        unsafe {
            if self.buffers[buffer].0.is_null() || self.buffers[buffer].1 != words.len() {
                r.release(self.buffers[buffer].0);
                // Options 0: memory both sides see, which on Apple chips is one memory.
                let b = send!(r, self.core.device, "newBufferWithLength:options:", words.len().max(1) * 4 => usize, 0 => usize; Id);
                self.buffers[buffer] = (b, words.len());
                if b.is_null() {
                    return Err(format!("Metal gave no buffer of {} words", words.len()));
                }
            }
            let at = send!(r, self.buffers[buffer].0, "contents"; *mut u32);
            std::ptr::copy_nonoverlapping(words.as_ptr(), at, words.len());
        }
        Ok(())
    }
    fn run(&mut self, items: u32) -> Result<f64, String> {
        if self.buffers.iter().any(|b| b.0.is_null()) {
            return Err("a buffer was never loaded".into());
        }
        let r = &self.core.r;
        unsafe {
            let pool = (r.push)();
            let c = send!(r, self.core.queue, "commandBuffer"; Id);
            let e = send!(r, c, "computeCommandEncoder"; Id);
            send!(r, e, "setComputePipelineState:", self.pipeline => Id; ());
            for (i, b) in self.buffers.iter().enumerate() {
                send!(r, e, "setBuffer:offset:atIndex:", b.0 => Id, 0 => usize, i => usize; ());
            }
            let line = |width| Size { width, height: 1, depth: 1 };
            send!(r, e, "dispatchThreads:threadsPerThreadgroup:", line(items as usize) => Size, line(self.group.min(64)) => Size; ());
            send!(r, e, "endEncoding"; ());
            send!(r, c, "commit"; ());
            send!(r, c, "waitUntilCompleted"; ());
            const COMPLETED: usize = 4;
            let done = if send!(r, c, "status"; usize) == COMPLETED {
                Ok(send!(r, c, "GPUEndTime"; f64) - send!(r, c, "GPUStartTime"; f64))
            } else {
                Err(format!("the GPU stopped: {}", r.why(send!(r, c, "error"; Id))))
            };
            (r.pop)(pool);
            done
        }
    }
    fn read(&self, buffer: usize) -> Vec<u32> {
        let (b, n) = self.buffers[buffer];
        if b.is_null() {
            return vec![];
        }
        unsafe { std::slice::from_raw_parts(send!(self.core.r, b, "contents"; *const u32), n) }
            .to_vec()
    }
}
impl Drop for Kernel {
    fn drop(&mut self) {
        unsafe {
            for b in &self.buffers {
                self.core.r.release(b.0);
            }
            self.core.r.release(self.pipeline);
        }
    }
}
