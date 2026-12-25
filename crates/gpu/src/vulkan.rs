//! The least Vulkan that runs a compute kernel, through hand-declared calls.
//! It takes a software driver as readily as a GPU, which is how generated GPU
//! code gets tested on machines without one.

use crate::device::{Compiled, Device};
use crate::dynamic::Library;
use kernel::{spirv, Program};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::rc::Rc;

type Handle = u64;
type Ptr = *mut c_void;

macro_rules! calls { ($($field:ident $name:literal ($($a:ty),*) -> $r:ty;)*) => {
    struct Calls { $($field: unsafe extern "C" fn($($a),*) -> $r),* }
    impl Calls { fn load(l: Library) -> Result<Calls, String> { unsafe { Ok(Calls { $($field: l.get($name)?),* }) } } }
} }
calls! {
    create_instance "vkCreateInstance" (*const Create, *const c_void, *mut Ptr) -> i32;
    physical "vkEnumeratePhysicalDevices" (Ptr, *mut u32, *mut Ptr) -> i32;
    properties "vkGetPhysicalDeviceProperties" (Ptr, *mut u8) -> ();
    features "vkGetPhysicalDeviceFeatures" (Ptr, *mut u32) -> ();
    families "vkGetPhysicalDeviceQueueFamilyProperties" (Ptr, *mut u32, *mut [u32; 6]) -> ();
    memories "vkGetPhysicalDeviceMemoryProperties" (Ptr, *mut Memories) -> ();
    create_device "vkCreateDevice" (Ptr, *const CreateDevice, *const c_void, *mut Ptr) -> i32;
    queue "vkGetDeviceQueue" (Ptr, u32, u32, *mut Ptr) -> ();
    create_buffer "vkCreateBuffer" (Ptr, *const CreateBuffer, *const c_void, *mut Handle) -> i32;
    requirements "vkGetBufferMemoryRequirements" (Ptr, Handle, *mut Needs) -> ();
    allocate "vkAllocateMemory" (Ptr, *const Allocate, *const c_void, *mut Handle) -> i32;
    bind_memory "vkBindBufferMemory" (Ptr, Handle, Handle, u64) -> i32;
    map "vkMapMemory" (Ptr, Handle, u64, u64, u32, *mut Ptr) -> i32;
    destroy_buffer "vkDestroyBuffer" (Ptr, Handle, *const c_void) -> ();
    free "vkFreeMemory" (Ptr, Handle, *const c_void) -> ();
    create_layout "vkCreateDescriptorSetLayout" (Ptr, *const CreateList, *const c_void, *mut Handle) -> i32;
    create_pipeline_layout "vkCreatePipelineLayout" (Ptr, *const CreatePipelineLayout, *const c_void, *mut Handle) -> i32;
    create_module "vkCreateShaderModule" (Ptr, *const CreateModule, *const c_void, *mut Handle) -> i32;
    create_pipeline "vkCreateComputePipelines" (Ptr, Handle, u32, *const CreatePipeline, *const c_void, *mut Handle) -> i32;
    create_pool "vkCreateDescriptorPool" (Ptr, *const CreatePool, *const c_void, *mut Handle) -> i32;
    allocate_sets "vkAllocateDescriptorSets" (Ptr, *const AllocateSets, *mut Handle) -> i32;
    update_sets "vkUpdateDescriptorSets" (Ptr, u32, *const Write, u32, *const c_void) -> ();
    create_command_pool "vkCreateCommandPool" (Ptr, *const CreateCommandPool, *const c_void, *mut Handle) -> i32;
    allocate_commands "vkAllocateCommandBuffers" (Ptr, *const AllocateCommands, *mut Ptr) -> i32;
    begin "vkBeginCommandBuffer" (Ptr, *const Begin) -> i32;
    end "vkEndCommandBuffer" (Ptr) -> i32;
    bind_pipeline "vkCmdBindPipeline" (Ptr, u32, Handle) -> ();
    bind_sets "vkCmdBindDescriptorSets" (Ptr, u32, Handle, u32, u32, *const Handle, u32, *const u32) -> ();
    push "vkCmdPushConstants" (Ptr, Handle, u32, u32, u32, *const u32) -> ();
    dispatch "vkCmdDispatch" (Ptr, u32, u32, u32) -> ();
    submit "vkQueueSubmit" (Ptr, u32, *const Submit, Handle) -> i32;
    wait "vkQueueWaitIdle" (Ptr) -> i32;
}

// Fields as in vulkan_core.h. `s` is the structure type, `next` always null.
#[repr(C)]
struct App {
    s: u32,
    next: Ptr,
    name: *const i8,
    version: u32,
    engine: *const i8,
    engine_version: u32,
    api: u32,
}
#[repr(C)]
struct Create {
    s: u32,
    next: Ptr,
    flags: u32,
    app: *const App,
    layers: u32,
    layer_names: Ptr,
    extensions: u32,
    extension_names: Ptr,
}
#[repr(C)]
struct CreateQueue {
    s: u32,
    next: Ptr,
    flags: u32,
    family: u32,
    count: u32,
    priorities: *const f32,
}
#[repr(C)]
struct CreateDevice {
    s: u32,
    next: Ptr,
    flags: u32,
    queues: u32,
    queue: *const CreateQueue,
    layers: u32,
    layer_names: Ptr,
    extensions: u32,
    extension_names: Ptr,
    features: *const u32,
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Memories {
    types: u32,
    kind: [[u32; 2]; 32],
    heaps: u32,
    heap: [[u64; 2]; 16],
}
#[repr(C)]
#[derive(Default)]
struct Needs {
    size: u64,
    align: u64,
    types: u32,
}
#[repr(C)]
struct CreateBuffer {
    s: u32,
    next: Ptr,
    flags: u32,
    size: u64,
    usage: u32,
    sharing: u32,
    families: u32,
    family: *const u32,
}
#[repr(C)]
struct Allocate {
    s: u32,
    next: Ptr,
    size: u64,
    kind: u32,
}
#[repr(C)]
struct Binding {
    binding: u32,
    kind: u32,
    count: u32,
    stages: u32,
    samplers: Ptr,
}
#[repr(C)]
struct CreateList {
    s: u32,
    next: Ptr,
    flags: u32,
    count: u32,
    list: *const Binding,
}
#[repr(C)]
struct Range {
    stages: u32,
    offset: u32,
    size: u32,
}
#[repr(C)]
struct CreatePipelineLayout {
    s: u32,
    next: Ptr,
    flags: u32,
    sets: u32,
    set: *const Handle,
    ranges: u32,
    range: *const Range,
}
#[repr(C)]
struct CreateModule {
    s: u32,
    next: Ptr,
    flags: u32,
    bytes: usize,
    code: *const u32,
}
#[repr(C)]
struct Stage {
    s: u32,
    next: Ptr,
    flags: u32,
    stage: u32,
    module: Handle,
    name: *const u8,
    special: Ptr,
}
#[repr(C)]
struct CreatePipeline {
    s: u32,
    next: Ptr,
    flags: u32,
    stage: Stage,
    layout: Handle,
    base: Handle,
    index: i32,
}
#[repr(C)]
struct PoolSize {
    kind: u32,
    count: u32,
}
#[repr(C)]
struct CreatePool {
    s: u32,
    next: Ptr,
    flags: u32,
    sets: u32,
    sizes: u32,
    size: *const PoolSize,
}
#[repr(C)]
struct AllocateSets {
    s: u32,
    next: Ptr,
    pool: Handle,
    count: u32,
    layout: *const Handle,
}
#[repr(C)]
struct BufferInfo {
    buffer: Handle,
    offset: u64,
    range: u64,
}
#[repr(C)]
struct Write {
    s: u32,
    next: Ptr,
    set: Handle,
    binding: u32,
    element: u32,
    count: u32,
    kind: u32,
    image: Ptr,
    buffer: *const BufferInfo,
    texel: Ptr,
}
#[repr(C)]
struct CreateCommandPool {
    s: u32,
    next: Ptr,
    flags: u32,
    family: u32,
}
#[repr(C)]
struct AllocateCommands {
    s: u32,
    next: Ptr,
    pool: Handle,
    level: u32,
    count: u32,
}
#[repr(C)]
struct Begin {
    s: u32,
    next: Ptr,
    flags: u32,
    inherit: Ptr,
}
#[repr(C)]
struct Submit {
    s: u32,
    next: Ptr,
    waits: u32,
    wait: Ptr,
    stages: Ptr,
    commands: u32,
    command: *const Ptr,
    signals: u32,
    signal: Ptr,
}

fn ok(what: &str, code: i32) -> Result<(), String> {
    if code == 0 {
        Ok(())
    } else {
        Err(format!("Vulkan: {what} failed with code {code}"))
    }
}

struct Core {
    c: Calls,
    device: Ptr,
    queue: Ptr,
    family: u32,
    memory: u32,
    name: String,
    fused: bool,
}
pub struct Vulkan(Rc<Core>);

const GROUP: u32 = 64;

impl Vulkan {
    /// The first device there is.
    pub fn open() -> Result<Vulkan, String> {
        let c = Calls::load(Library::open("libvulkan.so.1")?)?;
        unsafe {
            let app = App {
                s: 0,
                next: null_mut(),
                name: null(),
                version: 0,
                engine: null(),
                engine_version: 0,
                api: 1 << 22 | 2 << 12,
            };
            let make = Create {
                s: 1,
                next: null_mut(),
                flags: 0,
                app: &app,
                layers: 0,
                layer_names: null_mut(),
                extensions: 0,
                extension_names: null_mut(),
            };
            let mut instance = null_mut();
            ok("starting", (c.create_instance)(&make, null(), &mut instance))?;
            let (mut n, mut physical) = (1, null_mut());
            let code = (c.physical)(instance, &mut n, &mut physical);
            if n == 0 || code < 0 {
                return Err("no Vulkan device on this machine".into());
            }
            let mut p = [0u8; 2048];
            (c.properties)(physical, p.as_mut_ptr());
            let name: Vec<u8> = p[20..276].iter().copied().take_while(|&b| b != 0).collect();
            let mut have = [0u32; 256];
            (c.features)(physical, have.as_mut_ptr());
            // shaderFloat64 is the 39th feature; it is what exact fma is made of.
            const FLOAT64: usize = 38;
            let mut want = [0u32; 256];
            want[FLOAT64] = have[FLOAT64];
            let (mut n, mut families) = (16, [[0u32; 6]; 16]);
            (c.families)(physical, &mut n, families.as_mut_ptr());
            let family = families[..n as usize]
                .iter()
                .position(|f| f[0] & 2 != 0)
                .ok_or("the Vulkan device runs no compute")? as u32;
            let queue = CreateQueue {
                s: 2,
                next: null_mut(),
                flags: 0,
                family,
                count: 1,
                priorities: &1.0,
            };
            let make = CreateDevice {
                s: 3,
                next: null_mut(),
                flags: 0,
                queues: 1,
                queue: &queue,
                layers: 0,
                layer_names: null_mut(),
                extensions: 0,
                extension_names: null_mut(),
                features: want.as_ptr(),
            };
            let mut device = null_mut();
            ok("opening the device", (c.create_device)(physical, &make, null(), &mut device))?;
            let mut q = null_mut();
            (c.queue)(device, family, 0, &mut q);
            let mut m = Memories { types: 0, kind: [[0; 2]; 32], heaps: 0, heap: [[0; 2]; 16] };
            (c.memories)(physical, &mut m);
            // Visible to the CPU and coherent.
            let memory = m.kind[..m.types as usize]
                .iter()
                .position(|k| k[0] & 6 == 6)
                .ok_or("no shared memory")? as u32;
            let mut core = Core {
                c,
                device,
                queue: q,
                family,
                memory,
                name: String::from_utf8_lossy(&name).into_owned(),
                fused: true,
            };
            if have[FLOAT64] != 0 {
                core.fused = fuses(&core)?;
            }
            Ok(Vulkan(Rc::new(core)))
        }
    }
    pub fn fuses(&self) -> bool {
        self.0.fused
    }
}

/// Whether the driver's fma rounds once, tried on a case where it shows.
fn fuses(core: &Core) -> Result<bool, String> {
    use kernel::{f, program, Input, Output};
    // (1 + 2^-12)² is this and 2^-24 more, which only one rounding keeps.
    const ROUNDED: f32 = 1.0 + 1.0 / 2048.0;
    let p = program("fuses", |i| {
        let x = Input::<kernel::F>::new("x").at(i);
        Output::<kernel::F>::new("y").set(i, x.fma(x, f(-ROUNDED)));
    });
    let x = 1.0f32 + 1.0 / 4096.0;
    let mut k = Kernel::new(core, &p, true)?;
    k.load(core, 0, &[x.to_bits()])?;
    k.load(core, 1, &[0])?;
    k.run(core, 1)?;
    let y = k.words(1)[0];
    k.free(core);
    Ok(f32::from_bits(y) == 1.0 / 16_777_216.0)
}

struct Memory {
    buffer: Handle,
    memory: Handle,
    at: *mut u32,
    words: usize,
}
struct Kernel {
    set: Handle,
    layout: Handle,
    pipeline: Handle,
    command: Ptr,
    buffers: Vec<Option<Memory>>,
}

impl Kernel {
    fn new(core: &Core, p: &Program, fused: bool) -> Result<Kernel, String> {
        let code = spirv::emit(p, spirv::Target { fused, group: GROUP });
        let (c, d) = (&core.c, core.device);
        let n = p.buffers.len() as u32;
        unsafe {
            let list: Vec<Binding> = (0..n)
                .map(|binding| Binding {
                    binding,
                    kind: 7,
                    count: 1,
                    stages: 32,
                    samplers: null_mut(),
                })
                .collect();
            let mut set_layout = 0;
            ok(
                "describing buffers",
                (c.create_layout)(
                    d,
                    &CreateList {
                        s: 32,
                        next: null_mut(),
                        flags: 0,
                        count: n,
                        list: list.as_ptr(),
                    },
                    null(),
                    &mut set_layout,
                ),
            )?;
            let range = Range { stages: 32, offset: 0, size: 4 };
            let mut layout = 0;
            ok(
                "describing the kernel",
                (c.create_pipeline_layout)(
                    d,
                    &CreatePipelineLayout {
                        s: 30,
                        next: null_mut(),
                        flags: 0,
                        sets: 1,
                        set: &set_layout,
                        ranges: 1,
                        range: &range,
                    },
                    null(),
                    &mut layout,
                ),
            )?;
            let mut module = 0;
            ok(
                "reading the kernel",
                (c.create_module)(
                    d,
                    &CreateModule {
                        s: 16,
                        next: null_mut(),
                        flags: 0,
                        bytes: code.len() * 4,
                        code: code.as_ptr(),
                    },
                    null(),
                    &mut module,
                ),
            )?;
            let stage = Stage {
                s: 18,
                next: null_mut(),
                flags: 0,
                stage: 32,
                module,
                name: c"main".as_ptr().cast(),
                special: null_mut(),
            };
            let mut pipeline = 0;
            ok(
                "compiling the kernel",
                (c.create_pipeline)(
                    d,
                    0,
                    1,
                    &CreatePipeline {
                        s: 29,
                        next: null_mut(),
                        flags: 0,
                        stage,
                        layout,
                        base: 0,
                        index: -1,
                    },
                    null(),
                    &mut pipeline,
                ),
            )?;
            let size = PoolSize { kind: 7, count: n };
            let mut pool = 0;
            ok(
                "making a pool",
                (c.create_pool)(
                    d,
                    &CreatePool {
                        s: 33,
                        next: null_mut(),
                        flags: 0,
                        sets: 1,
                        sizes: 1,
                        size: &size,
                    },
                    null(),
                    &mut pool,
                ),
            )?;
            let mut set = 0;
            ok(
                "making a set",
                (c.allocate_sets)(
                    d,
                    &AllocateSets { s: 34, next: null_mut(), pool, count: 1, layout: &set_layout },
                    &mut set,
                ),
            )?;
            let mut commands = 0;
            ok(
                "making a command pool",
                (c.create_command_pool)(
                    d,
                    &CreateCommandPool { s: 39, next: null_mut(), flags: 2, family: core.family },
                    null(),
                    &mut commands,
                ),
            )?;
            let mut command = null_mut();
            ok(
                "making a command",
                (c.allocate_commands)(
                    d,
                    &AllocateCommands {
                        s: 40,
                        next: null_mut(),
                        pool: commands,
                        level: 0,
                        count: 1,
                    },
                    &mut command,
                ),
            )?;
            Ok(Kernel { set, layout, pipeline, command, buffers: (0..n).map(|_| None).collect() })
        }
    }
    fn load(&mut self, core: &Core, i: usize, words: &[u32]) -> Result<(), String> {
        let (c, d) = (&core.c, core.device);
        if self.buffers[i].as_ref().map(|m| m.words) != Some(words.len()) {
            self.drop_buffer(core, i);
            unsafe {
                let bytes = (words.len().max(1) * 4) as u64;
                let (mut buffer, mut memory, mut needs, mut at) =
                    (0, 0, Needs::default(), null_mut());
                ok(
                    "making a buffer",
                    (c.create_buffer)(
                        d,
                        &CreateBuffer {
                            s: 12,
                            next: null_mut(),
                            flags: 0,
                            size: bytes,
                            usage: 32,
                            sharing: 0,
                            families: 0,
                            family: null(),
                        },
                        null(),
                        &mut buffer,
                    ),
                )?;
                (c.requirements)(d, buffer, &mut needs);
                ok(
                    "getting memory",
                    (c.allocate)(
                        d,
                        &Allocate { s: 5, next: null_mut(), size: needs.size, kind: core.memory },
                        null(),
                        &mut memory,
                    ),
                )?;
                ok("binding memory", (c.bind_memory)(d, buffer, memory, 0))?;
                ok("mapping memory", (c.map)(d, memory, 0, u64::MAX, 0, &mut at))?;
                let info = BufferInfo { buffer, offset: 0, range: u64::MAX };
                (c.update_sets)(
                    d,
                    1,
                    &Write {
                        s: 35,
                        next: null_mut(),
                        set: self.set,
                        binding: i as u32,
                        element: 0,
                        count: 1,
                        kind: 7,
                        image: null_mut(),
                        buffer: &info,
                        texel: null_mut(),
                    },
                    0,
                    null(),
                );
                self.buffers[i] =
                    Some(Memory { buffer, memory, at: at.cast(), words: words.len() });
            }
        }
        if let Some(m) = &self.buffers[i] {
            unsafe {
                std::ptr::copy_nonoverlapping(words.as_ptr(), m.at, words.len());
            }
        }
        Ok(())
    }
    fn words(&self, i: usize) -> Vec<u32> {
        self.buffers[i]
            .as_ref()
            .map_or(vec![], |m| unsafe { std::slice::from_raw_parts(m.at, m.words) }.to_vec())
    }
    fn run(&mut self, core: &Core, items: u32) -> Result<f64, String> {
        if self.buffers.iter().any(Option::is_none) {
            return Err("a buffer was never loaded".into());
        }
        let c = &core.c;
        let start = std::time::Instant::now();
        unsafe {
            ok(
                "beginning",
                (c.begin)(
                    self.command,
                    &Begin { s: 42, next: null_mut(), flags: 1, inherit: null_mut() },
                ),
            )?;
            (c.bind_pipeline)(self.command, 1, self.pipeline);
            (c.bind_sets)(self.command, 1, self.layout, 0, 1, &self.set, 0, null());
            (c.push)(self.command, self.layout, 32, 0, 4, &items);
            (c.dispatch)(self.command, items.div_ceil(GROUP), 1, 1);
            ok("ending", (c.end)(self.command))?;
            let s = Submit {
                s: 4,
                next: null_mut(),
                waits: 0,
                wait: null_mut(),
                stages: null_mut(),
                commands: 1,
                command: &self.command,
                signals: 0,
                signal: null_mut(),
            };
            ok("running", (c.submit)(core.queue, 1, &s, 0))?;
            ok("waiting", (c.wait)(core.queue))?;
        }
        Ok(start.elapsed().as_secs_f64())
    }
    fn drop_buffer(&mut self, core: &Core, i: usize) {
        if let Some(m) = self.buffers[i].take() {
            unsafe {
                (core.c.destroy_buffer)(core.device, m.buffer, null());
                (core.c.free)(core.device, m.memory, null());
            }
        }
    }
    fn free(&mut self, core: &Core) {
        for i in 0..self.buffers.len() {
            self.drop_buffer(core, i);
        }
    }
}

struct Held {
    core: Rc<Core>,
    kernel: Kernel,
}
impl Drop for Held {
    fn drop(&mut self) {
        self.kernel.free(&self.core);
    }
}

impl Device for Vulkan {
    fn name(&self) -> String {
        format!("Vulkan on {}", self.0.name)
    }
    fn compile(&self, p: &Program) -> Result<Box<dyn Compiled>, String> {
        Ok(Box::new(Held { kernel: Kernel::new(&self.0, p, self.0.fused)?, core: self.0.clone() }))
    }
    fn source(&self, p: &Program) -> String {
        spirv::emit(p, spirv::Target { fused: self.0.fused, group: GROUP })
            .iter()
            .map(|w| format!("{w:08x}"))
            .collect::<Vec<_>>()
            .join("\n")
    }
}
impl Compiled for Held {
    fn load(&mut self, buffer: usize, words: &[u32]) -> Result<(), String> {
        self.kernel.load(&self.core, buffer, words)
    }
    fn run(&mut self, items: u32) -> Result<f64, String> {
        self.kernel.run(&self.core, items)
    }
    fn read(&self, buffer: usize) -> Vec<u32> {
        self.kernel.words(buffer)
    }
}
