//! The few system calls the profiler needs, declared here because the standard
//! library links the C library anyway. Everything that depends on the operating
//! system or the processor is in this file.

pub use common::*;

/// What Linux and Mac share.
#[cfg(unix)]
mod common {
    use std::ffi::{c_int, c_void};

    #[repr(C)]
    pub struct Timespec {
        pub sec: i64,
        pub nsec: i64,
    }

    extern "C" {
        fn clock_gettime(clock: c_int, out: *mut Timespec) -> c_int;
        fn mmap(
            at: *mut c_void,
            len: usize,
            prot: c_int,
            flags: c_int,
            fd: c_int,
            offset: i64,
        ) -> *mut c_void;
        fn pthread_key_create(
            key: *mut Key,
            drop: Option<unsafe extern "C" fn(*mut c_void)>,
        ) -> c_int;
        fn pthread_setspecific(key: Key, value: *const c_void) -> c_int;
        pub fn pthread_self() -> usize;
    }

    #[cfg(target_os = "macos")]
    pub type Key = usize;
    #[cfg(not(target_os = "macos"))]
    pub type Key = u32;

    fn clock(id: c_int) -> u64 {
        let mut t = Timespec { sec: 0, nsec: 0 };
        unsafe { clock_gettime(id, &mut t) };
        t.sec as u64 * 1_000_000_000 + t.nsec as u64
    }

    /// Nanoseconds that never run backwards. Safe inside a signal handler.
    pub fn steady() -> u64 {
        clock(if cfg!(target_os = "macos") { 6 } else { 1 })
    }
    /// Nanoseconds since 1970.
    pub fn wall() -> u64 {
        clock(0)
    }
    /// Processor time used by the whole process, in nanoseconds.
    pub fn cpu_time() -> u64 {
        clock(if cfg!(target_os = "macos") { 12 } else { 2 })
    }

    /// Processor time used by the calling thread, in nanoseconds.
    pub fn thread_time() -> u64 {
        clock(if cfg!(target_os = "macos") { 16 } else { 3 })
    }

    /// Zeroed memory straight from the system, never given back.
    pub fn pages(bytes: usize) -> Option<*mut u8> {
        let private_anonymous = if cfg!(target_os = "macos") { 0x1002 } else { 0x22 };
        let p = unsafe { mmap(std::ptr::null_mut(), bytes, 3, private_anonymous, -1, 0) };
        (p as isize != -1).then_some(p.cast())
    }

    /// `drop` runs on every thread that called `keep`, when that thread ends.
    pub fn on_exit(drop: unsafe extern "C" fn(*mut c_void)) -> Key {
        let mut key = 0;
        unsafe { pthread_key_create(&mut key, Some(drop)) };
        key
    }
    pub fn keep(key: Key, value: *const c_void) {
        unsafe { pthread_setspecific(key, value) };
    }

    pub fn random() -> u64 {
        let mut b = [0u8; 8];
        let read = std::fs::File::open("/dev/urandom")
            .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut b));
        if read.is_err() {
            return wall() ^ (std::process::id() as u64) << 40;
        }
        u64::from_ne_bytes(b)
    }
}

/// Where there is no system underneath, as in Wasm, the host
/// lends a clock and a source of chance. Its clock may stand still while code
/// runs; then counts tell the story and times do not.
#[cfg(target_arch = "wasm32")]
mod common {
    use std::sync::Mutex;

    #[derive(Clone, Copy)]
    pub struct Host {
        /** Nanoseconds since 1970. */
        pub now: fn() -> u64,
        pub random: fn() -> u64,
    }
    static HOST: Mutex<Option<Host>> = Mutex::new(None);
    pub fn lend(h: Host) {
        *HOST.lock().unwrap_or_else(|e| e.into_inner()) = Some(h);
    }
    fn host() -> Option<Host> {
        *HOST.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn steady() -> u64 {
        host().map_or(0, |h| (h.now)())
    }
    pub fn wall() -> u64 {
        steady()
    }
    pub fn cpu_time() -> u64 {
        0
    }
    pub fn thread_time() -> u64 {
        0
    }
    pub fn random() -> u64 {
        host().map_or(0x5EED, |h| (h.random)())
    }

    pub type Key = u32;
    pub fn on_exit(_: unsafe extern "C" fn(*mut std::ffi::c_void)) -> Key {
        0
    }
    pub fn keep(_: Key, _: *const std::ffi::c_void) {}
    pub fn pages(bytes: usize) -> Option<*mut u8> {
        let l = std::alloc::Layout::from_size_align(bytes, 64).ok()?;
        let p = unsafe { std::alloc::GlobalAlloc::alloc_zeroed(&std::alloc::System, l) };
        (!p.is_null()).then_some(p)
    }
}

/// The caller's frame pointer.
#[inline(always)]
pub fn frame_pointer() -> usize {
    #[allow(unused_mut, unused_assignments)]
    let mut fp = 0usize;
    #[cfg(target_arch = "x86_64")]
    unsafe {
        std::arch::asm!("mov {}, rbp", out(reg) fp, options(nomem, nostack, preserves_flags))
    };
    #[cfg(target_arch = "aarch64")]
    unsafe {
        std::arch::asm!("mov {}, x29", out(reg) fp, options(nomem, nostack, preserves_flags))
    };
    fp
}

/// Where a thread was stopped.
#[derive(Clone, Copy)]
pub struct Registers {
    pub pc: usize,
    pub sp: usize,
    pub fp: usize,
}

/// A piece of a file mapped as code.
#[derive(Clone, Debug)]
pub struct Module {
    pub start: u64,
    pub end: u64,
    pub offset: u64,
    pub path: String,
}

pub use os::*;

#[cfg(target_os = "linux")]
mod os {
    use super::*;
    use std::ffi::{c_int, c_void};

    extern "C" {
        fn syscall(number: i64, ...) -> i64;
        fn sigaction(signal: c_int, new: *const Action, old: *mut Action) -> c_int;
        fn pthread_getattr_np(thread: usize, attr: *mut c_void) -> c_int;
        fn pthread_attr_getstack(
            attr: *const c_void,
            at: *mut *mut c_void,
            size: *mut usize,
        ) -> c_int;
        fn pthread_attr_destroy(attr: *mut c_void) -> c_int;
    }
    #[repr(C)]
    struct Action {
        handler: usize,
        mask: [u64; 16],
        flags: c_int,
        restorer: usize,
    }

    const SIGPROF: c_int = 27;
    #[cfg(target_arch = "x86_64")]
    mod call {
        pub const GETTID: i64 = 186;
        pub const TIMER: [i64; 3] = [222, 223, 226];
        pub const PERF: i64 = 298;
    }
    #[cfg(target_arch = "aarch64")]
    mod call {
        pub const GETTID: i64 = 178;
        pub const TIMER: [i64; 3] = [107, 110, 111];
        pub const PERF: i64 = 241;
    }

    pub fn thread_id() -> u64 {
        unsafe { syscall(call::GETTID) as u64 }
    }

    /// The highest address of the calling thread's stack.
    pub fn stack_top() -> usize {
        let mut attr = [0u64; 16];
        let (mut at, mut size) = (std::ptr::null_mut(), 0);
        unsafe {
            if pthread_getattr_np(pthread_self(), attr.as_mut_ptr().cast()) != 0 {
                return 0;
            }
            pthread_attr_getstack(attr.as_ptr().cast(), &mut at, &mut size);
            pthread_attr_destroy(attr.as_mut_ptr().cast());
        }
        at as usize + size
    }

    static TICK: std::sync::OnceLock<fn(Registers, u32)> = std::sync::OnceLock::new();

    /// Calls `tick` on a thread each time it has used one period of processor
    /// time, with how many more periods passed unseen. It runs inside a signal
    /// handler, so it must not allocate or lock.
    pub fn on_tick(tick: fn(Registers, u32)) {
        let _ = TICK.set(tick);
        const RESTART: c_int = 0x1000_0000;
        const SIGINFO: c_int = 4;
        let new = Action {
            handler: handle as *const () as usize,
            mask: [0; 16],
            flags: RESTART | SIGINFO,
            restorer: 0,
        };
        unsafe { sigaction(SIGPROF, &new, std::ptr::null_mut()) };
    }

    unsafe extern "C" fn handle(_: c_int, info: *const c_void, context: *const c_void) {
        let word = |byte: usize| *context.byte_add(byte).cast::<usize>();
        #[cfg(target_arch = "x86_64")]
        let r = Registers { pc: word(168), sp: word(160), fp: word(120) };
        #[cfg(target_arch = "aarch64")]
        let r = Registers { pc: word(440), sp: word(432), fp: word(416) };
        let missed = *info.byte_add(20).cast::<i32>();
        if let Some(tick) = TICK.get() {
            tick(r, missed.max(0) as u32);
        }
    }

    /// Starts ticks for the calling thread, counted in its own processor time.
    pub fn start_timer(period: u64) -> Option<i32> {
        #[repr(C)]
        struct Event {
            value: u64,
            signal: c_int,
            notify: c_int,
            thread: c_int,
            pad: [c_int; 11],
        }
        const THREAD_ID: c_int = 4;
        const THREAD_CPU: i64 = 3;
        let event = Event {
            value: 0,
            signal: SIGPROF,
            notify: THREAD_ID,
            thread: thread_id() as c_int,
            pad: [0; 11],
        };
        let mut id = -1i32;
        let every = |ns: u64| Timespec {
            sec: (ns / 1_000_000_000) as i64,
            nsec: (ns % 1_000_000_000) as i64,
        };
        let when = [every(period), every(period)];
        unsafe {
            if syscall(call::TIMER[0], THREAD_CPU, &event, &mut id) != 0 {
                return None;
            }
            syscall(call::TIMER[1], id as i64, 0i64, when.as_ptr(), 0i64);
        }
        Some(id)
    }
    /// Has the calling thread looked at now, as a tick would.
    pub fn poke() {
        extern "C" {
            fn raise(signal: c_int) -> c_int;
        }
        unsafe { raise(SIGPROF) };
    }
    pub fn stop_timer(id: i32) {
        unsafe { syscall(call::TIMER[2], id as i64) };
    }

    /// Bytes of real memory in use now.
    pub fn resident() -> u64 {
        let text = std::fs::read_to_string("/proc/self/statm").unwrap_or_default();
        text.split(' ').nth(1).and_then(|n| n.parse::<u64>().ok()).unwrap_or(0) * 4096
    }
    /// The most real memory this process ever had.
    pub fn resident_peak() -> u64 {
        let text = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        text.lines()
            .find_map(|l| l.strip_prefix("VmHWM:"))
            .and_then(|l| l.split_whitespace().next()?.parse::<u64>().ok())
            .unwrap_or(0)
            * 1024
    }

    pub fn modules() -> Vec<Module> {
        std::fs::read_to_string("/proc/self/maps")
            .unwrap_or_default()
            .lines()
            .filter_map(|l| {
                let mut w = l.split_whitespace();
                let (start, end) = w.next()?.split_once('-')?;
                if !w.next()?.contains('x') {
                    return None;
                }
                let hex = |s| u64::from_str_radix(s, 16).ok();
                Some(Module {
                    start: hex(start)?,
                    end: hex(end)?,
                    offset: hex(w.next()?)?,
                    path: w.nth(2)?.to_string(),
                })
            })
            .collect()
    }

    /// Counts of the whole process from the processor itself, if it lets us.
    pub struct Hardware {
        files: Vec<(&'static str, std::fs::File)>,
    }
    impl Hardware {
        /// Must be opened before the threads to be counted are started.
        pub fn open() -> Result<Hardware, String> {
            let mut files = Vec::new();
            for (name, config) in
                [("instructions", 1u64), ("cycles", 0), ("cache_misses", 3), ("branch_misses", 5)]
            {
                // struct perf_event_attr, first version: type, size, config, ..., flags.
                let mut attr = [0u64; 8];
                (attr[0], attr[1]) = (64 << 32, config);
                // inherit | exclude_kernel | exclude_hv
                attr[5] = 1 << 1 | 1 << 5 | 1 << 6;
                let fd = unsafe { syscall(call::PERF, attr.as_ptr(), 0i64, -1i64, -1i64, 0i64) };
                if fd < 0 {
                    let e = std::io::Error::last_os_error();
                    let why = if e.raw_os_error() == Some(2) {
                        "this processor, or the virtual machine around it, offers no hardware counters"
                    } else {
                        "the system refused access to hardware counters"
                    };
                    return Err(format!("{why} ({e})"));
                }
                files.push((name, unsafe {
                    <std::fs::File as std::os::fd::FromRawFd>::from_raw_fd(fd as i32)
                }));
            }
            Ok(Hardware { files })
        }
        pub fn read(&self) -> Vec<(&'static str, u64)> {
            self.files
                .iter()
                .map(|(name, f)| {
                    let mut b = [0; 8];
                    let _ = std::io::Read::read_exact(&mut &*f, &mut b);
                    (*name, u64::from_ne_bytes(b))
                })
                .collect()
        }
    }
}

/// One thread, no files, no signals: only counts.
#[cfg(target_arch = "wasm32")]
mod os {
    use super::Module;
    pub fn thread_id() -> u64 {
        1
    }
    pub fn stack_top() -> usize {
        0
    }
    pub fn poke() {}
    /// Memory never shrinks here, so what it has now is also its peak.
    pub fn resident() -> u64 {
        core::arch::wasm32::memory_size(0) as u64 * 65536
    }
    pub fn resident_peak() -> u64 {
        resident()
    }
    pub fn modules() -> Vec<Module> {
        vec![]
    }
    pub struct Hardware(());
    impl Hardware {
        pub fn open() -> Result<Hardware, String> {
            Err("WebAssembly offers no hardware counters".into())
        }
        pub fn read(&self) -> Vec<(&'static str, u64)> {
            vec![]
        }
    }
}

/// Written against Apple's headers and checked by the compiler for Apple chips.
/// It has not been run on a Mac yet.
#[cfg(target_os = "macos")]
mod os {
    use super::*;
    use std::ffi::{c_int, c_void};

    extern "C" {
        fn pthread_get_stackaddr_np(thread: usize) -> usize;
        fn pthread_threadid_np(thread: usize, id: *mut u64) -> c_int;
        fn pthread_mach_thread_np(thread: usize) -> u32;
        fn thread_suspend(thread: u32) -> c_int;
        fn thread_resume(thread: u32) -> c_int;
        fn thread_get_state(thread: u32, flavor: c_int, state: *mut u32, count: *mut u32) -> c_int;
        fn thread_info(thread: u32, flavor: u32, out: *mut u32, count: *mut u32) -> c_int;
        fn proc_pid_rusage(pid: c_int, flavor: c_int, out: *mut c_void) -> c_int;
        fn _dyld_image_count() -> u32;
        fn _dyld_get_image_name(i: u32) -> *const std::ffi::c_char;
        fn _dyld_get_image_header(i: u32) -> *const u32;
        fn _dyld_get_image_vmaddr_slide(i: u32) -> isize;
    }

    pub fn thread_id() -> u64 {
        let mut id = 0;
        unsafe { pthread_threadid_np(0, &mut id) };
        id
    }
    pub fn stack_top() -> usize {
        unsafe { pthread_get_stackaddr_np(pthread_self()) }
    }
    pub fn poke() {}
    /// The name by which another thread can stop this one.
    pub fn port() -> u32 {
        unsafe { pthread_mach_thread_np(pthread_self()) }
    }

    /// Processor time of a thread in nanoseconds, to the microsecond.
    pub fn time_of(port: u32) -> Option<u64> {
        // struct thread_basic_info: user and system time as seconds and microseconds.
        let (mut info, mut count) = ([0u32; 10], 10);
        if unsafe { thread_info(port, 3, info.as_mut_ptr(), &mut count) } != 0 {
            return None;
        }
        let ns = |s: u32, us: u32| s as u64 * 1_000_000_000 + us as u64 * 1000;
        Some(ns(info[0], info[1]) + ns(info[2], info[3]))
    }

    /// Stops a thread, looks at it and lets it go on. `look` must not allocate
    /// or lock, since the stopped thread may hold the lock.
    pub static SEEN: [std::sync::atomic::AtomicU64; 8] = [const { std::sync::atomic::AtomicU64::new(0) }; 8];
    pub fn say(i: usize, v: u64) { SEEN[i].fetch_add(v, std::sync::atomic::Ordering::Relaxed); }
    pub fn while_stopped(port: u32, look: impl FnOnce(Registers)) {
        // ARM_THREAD_STATE64: x0 to x28, fp, lr, sp, pc, each 64 bits, then flags.
        #[repr(C, align(8))]
        struct State([u32; 68]);
        let (mut state, mut count) = (State([0; 68]), 68);
        unsafe {
            if thread_suspend(port) != 0 {
                say(3, 1);
                return;
            }
            if thread_get_state(port, 6, state.0.as_mut_ptr(), &mut count) == 0 {
                say(4, 1);
                let x =
                    |i: usize| (state.0[2 * i] as u64 | (state.0[2 * i + 1] as u64) << 32) as usize;
                look(Registers { fp: x(29), sp: x(31), pc: x(32) });
            }
            thread_resume(port);
        }
    }

    /// struct rusage_info_v4 as 64-bit words: a 16-byte name, then counters.
    fn usage() -> [u64; 40] {
        let mut u = [0u64; 40];
        unsafe { proc_pid_rusage(std::process::id() as c_int, 4, u.as_mut_ptr().cast()) };
        u
    }
    /// Apple's "footprint", which is what Activity Monitor shows.
    pub fn resident() -> u64 {
        usage()[9]
    }
    pub fn resident_peak() -> u64 {
        usage()[30]
    }

    pub fn modules() -> Vec<Module> {
        (0..unsafe { _dyld_image_count() })
            .filter_map(|i| unsafe {
                let (name, header) = (_dyld_get_image_name(i), _dyld_get_image_header(i));
                if name.is_null() || header.is_null() {
                    return None;
                }
                let path = std::ffi::CStr::from_ptr(name).to_string_lossy().into_owned();
                // Walk the load commands to the segment called __TEXT.
                let mut at = header.cast::<u8>().add(32);
                for _ in 0..*header.add(4) {
                    let word = at.cast::<u32>();
                    if *word == 0x19 && std::slice::from_raw_parts(at.add(8), 7) == b"__TEXT\0" {
                        let field = |b: usize| at.add(b).cast::<u64>().read_unaligned();
                        let start =
                            field(24).wrapping_add_signed(_dyld_get_image_vmaddr_slide(i) as i64);
                        return Some(Module {
                            start,
                            end: start + field(32),
                            offset: field(40),
                            path,
                        });
                    }
                    at = at.add(*word.add(1) as usize);
                }
                None
            })
            .collect()
    }

    /// Apple counts instructions and cycles for every process, with no permission needed.
    pub struct Hardware(());
    impl Hardware {
        pub fn open() -> Result<Hardware, String> {
            if usage()[31] == 0 {
                return Err("this Mac reports no instruction counts".into());
            }
            Ok(Hardware(()))
        }
        pub fn read(&self) -> Vec<(&'static str, u64)> {
            let u = usage();
            vec![("instructions", u[31]), ("cycles", u[32])]
        }
    }
}
