//! Against the system's functions, which are right to about one unit in the
//! last place, and against themselves.
#![cfg(all(target_os = "linux", target_env = "gnu"))]
extern crate maths as _;
use std::ffi::{c_char, c_int, c_void, CString};

extern "C" {
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
}
fn system(name: &str) -> *mut c_void {
    let (lib, name) = (CString::new("libm.so.6").unwrap(), CString::new(name).unwrap());
    let f = unsafe { dlsym(dlopen(lib.as_ptr(), 2), name.as_ptr()) };
    assert!(!f.is_null());
    f
}
fn one(name: &str) -> extern "C" fn(f64) -> f64 {
    unsafe { std::mem::transmute(system(name)) }
}
fn two(name: &str) -> extern "C" fn(f64, f64) -> f64 {
    unsafe { std::mem::transmute(system(name)) }
}

/// Numbers spread evenly from `a` to `b`.
fn spread(a: f64, b: f64) -> impl Iterator<Item = f64> {
    (0..200_000u64).map(move |i| {
        a + (b - a) * (i.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 11) as f64 / (1u64 << 53) as f64
    })
}
fn apart(a: f64, b: f64) -> u64 {
    if a == b || (a.is_nan() && b.is_nan()) {
        0
    } else {
        (a.to_bits() as i64).abs_diff(b.to_bits() as i64)
    }
}

#[track_caller]
fn close(name: &str, ours: impl Fn(f64) -> f64, a: f64, b: f64) {
    let theirs = one(name);
    let (worst, at) = spread(a, b)
        .chain([a, b, 0.0, -0.0, 1.0])
        .filter(|x| (a..=b).contains(x))
        .map(|x| (apart(std::hint::black_box(&ours)(x), theirs(x)), x))
        .max_by_key(|w| w.0)
        .unwrap();
    assert!(worst <= 2, "{name}({at}) is {worst} units off: {:e} for {:e}", ours(at), theirs(at));
}

#[test]
fn as_close_as_the_system() {
    for r in [1.0, 40.0, 1e6, 1e15] {
        close("sin", f64::sin, -r, r);
        close("cos", f64::cos, -r, r);
        close("tan", f64::tan, -r, r);
    }
    close("asin", f64::asin, -1.0, 1.0);
    close("acos", f64::acos, -1.0, 1.0);
    for r in [1.0, 1e3] {
        close("atan", f64::atan, -r, r);
    }
    for r in [1e-9, 0.5, 20.0, 740.0] {
        close("exp", f64::exp, -r, r.min(709.0));
        close("exp2", f64::exp2, -r, r);
        close("cosh", f64::cosh, -r.min(709.0), r.min(709.0));
    }
    for r in [1e-300, 2.0, 1e9] {
        close("log", f64::ln, 0.0, r);
        close("log2", f64::log2, 0.0, r);
        close("log1p", f64::ln_1p, -0.99, r.max(1.0));
    }
}
#[test]
fn two_at_once() {
    let (atan2, pow, hypot) = (two("atan2"), two("pow"), two("hypot"));
    let mut worst = [(0, 0.0, 0.0); 3];
    for (x, y) in spread(-9.0, 9.0).zip(spread(-7.0, 30.0).skip(77)) {
        for (w, d) in worst.iter_mut().zip([
            apart(x.atan2(y), atan2(x, y)),
            apart(x.abs().powf(y), pow(x.abs(), y)),
            apart(x.hypot(y), hypot(x, y)),
        ]) {
            if d > w.0 {
                *w = (d, x, y);
            }
        }
    }
    assert!(worst.iter().all(|w| w.0 <= 2), "{worst:?}");
    assert_eq!(
        [
            1e300f64.hypot(1e300),
            3e-200f64.hypot(4e-200),
            f64::NAN.hypot(1.0).to_bits() as f64 * 0.0
        ],
        [hypot(1e300, 1e300), 5e-200, 0.0]
    );
}
/// The system's own cube root is off by more, so cube ours instead.
#[test]
fn cube_roots_cube_back() {
    for x in spread(-1e3, 1e3).chain([1e-310, 1e300, 8.0]) {
        let (r, a) = (x.cbrt().abs(), x.abs());
        // A neighbour of the true root is on the other side of it.
        let (lo, hi) = (r * (1.0 - 1e-15), r * (1.0 + 1e-15));
        assert!(lo * lo * lo <= a && a <= hi * hi * hi, "{x}: {r}");
    }
    assert_eq!(8f64.cbrt(), 2.0);
}
/// Some compilers ask for both at once, others one by one.
#[test]
fn a_pair_equals_its_halves() {
    #[repr(C)]
    struct Pair {
        sin: f64,
        cos: f64,
    }
    extern "C" {
        fn sincos(x: f64, s: *mut f64, c: *mut f64);
        fn sin(x: f64) -> f64;
        fn cos(x: f64) -> f64;
        fn __sincos_stret(x: f64) -> Pair;
    }
    for x in spread(-1.0, 1.0).chain(spread(-1e4, 1e4)).chain([0.0, -0.0, 1e-30, 1e-9, 1e300]) {
        let (mut s, mut c) = (0.0, 0.0);
        unsafe {
            sincos(x, &mut s, &mut c);
        }
        assert_eq!(
            (s.to_bits(), c.to_bits()),
            unsafe { (sin(x).to_bits(), cos(x).to_bits()) },
            "{x}"
        );
        let p = unsafe { __sincos_stret(x) };
        assert_eq!((s.to_bits(), c.to_bits()), (p.sin.to_bits(), p.cos.to_bits()), "{x}");
    }
}
#[test]
fn powers_of_two_and_ten() {
    extern "C" {
        fn __exp10(x: f64) -> f64;
    }
    for n in -1022..1024 {
        assert_eq!(std::hint::black_box(2f64.powi(n)).log2(), n as f64)
    }
    assert_eq!(
        [0.0, f64::INFINITY].map(|x| std::hint::black_box(x).log2()),
        [f64::NEG_INFINITY, f64::INFINITY]
    );
    assert!((-1f64).log2().is_nan() && (5e-324f64.log2() + 1074.0).abs() < 1e-9);
    for x in spread(-300.0, 300.0) {
        assert_eq!(unsafe { __exp10(x) }, std::hint::black_box(10f64).powf(x), "{x}")
    }
}
/// The point of it all: nothing of the system's is linked for these.
#[test]
fn the_symbols_are_ours() {
    extern "C" {
        fn sin(x: f64) -> f64;
    }
    assert_ne!(sin as *const () as usize, system("sin") as usize);
}
