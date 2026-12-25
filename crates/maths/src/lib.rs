//! One sine for every machine. System libraries disagree in the last digit, so
//! a picture would depend on where it was made. Linking this crate puts our own
//! functions behind `f64::sin`, `ln`, `powf` and the rest, by defining the
//! symbols the compiler calls for them. Nothing else changes in the code that
//! uses them.
//!
//! +, -, *, /, square root and rounding are exact on every machine as they are.

mod msun;

/// √(x² + y²), scaled so that neither square runs over or under.
fn hypot(x: f64, y: f64) -> f64 {
    let (x, y) = (x.abs(), y.abs());
    if x == f64::INFINITY || y == f64::INFINITY {
        return f64::INFINITY;
    }
    let (a, b) = if x < y { (y, x) } else { (x, y) };
    if a > 1e150 {
        let k = 2f64.powi(-600);
        return hypot(a * k, b * k) / k;
    }
    if b < 1e-140 && a < 1e-100 && a > 0.0 {
        let k = 2f64.powi(600);
        return hypot(a * k, b * k) / k;
    }
    (a * a + b * b).sqrt()
}

fn cbrt(x: f64) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return x;
    }
    let a = x.abs();
    if a < 1e-290 {
        return cbrt(x * 2f64.powi(210)) * 2f64.powi(-70);
    }
    // A third of the exponent is right to 6%; Newton's method doubles the digits.
    let mut t = f64::from_bits(a.to_bits() / 3 + 0x2A9F_7893_0000_0000);
    for _ in 0..5 {
        t -= (t * t * t - a) / (3.0 * t * t);
    }
    t.copysign(x)
}

/// The power of two apart, so that log2(2^n) is n.
fn log2(x: f64) -> f64 {
    if !x.is_normal() || x < 0.0 {
        return msun::log(x) * std::f64::consts::LOG2_E;
    }
    let (bits, one) = (x.to_bits(), 1023u64 << 52);
    let (mut n, mut m) = ((bits >> 52) as i64 - 1023, f64::from_bits(bits & ((1 << 52) - 1) | one));
    if m > std::f64::consts::SQRT_2 {
        (n, m) = (n + 1, m * 0.5)
    }
    n as f64 + msun::log(m) * std::f64::consts::LOG2_E
}

macro_rules! symbols { ($($name:ident($($x:ident),+) = $f:path;)+) => { $(
    #[no_mangle]
    extern "C" fn $name($($x: f64),+) -> f64 { $f($($x),+) }
)+ } }
symbols! {
    sin(x) = msun::sin; cos(x) = msun::cos; tan(x) = msun::tan;
    asin(x) = msun::asin; acos(x) = msun::acos; atan(x) = msun::atan; atan2(y, x) = msun::atan2;
    exp(x) = msun::exp; log(x) = msun::log; log1p(x) = msun::log1p; pow(x, y) = msun::pow; cosh(x) = msun::cosh;
}

/// Names that would clash with the functions above.
mod more {
    #[no_mangle]
    extern "C" fn hypot(x: f64, y: f64) -> f64 {
        super::hypot(x, y)
    }
    #[no_mangle]
    extern "C" fn cbrt(x: f64) -> f64 {
        super::cbrt(x)
    }
    #[no_mangle]
    extern "C" fn exp2(x: f64) -> f64 {
        super::msun::pow(2.0, x)
    }
    #[no_mangle]
    extern "C" fn log2(x: f64) -> f64 {
        super::log2(x)
    }
    /// Compilers for Linux turn a sine and a cosine of one angle into this.
    ///
    /// # Safety
    /// `s` and `c` can be written to.
    #[no_mangle]
    unsafe extern "C" fn sincos(x: f64, s: *mut f64, c: *mut f64) {
        let (a, b) = super::msun::sincos(x);
        unsafe {
            *s = a;
            *c = b;
        }
    }
    #[repr(C)]
    pub struct Pair {
        sin: f64,
        cos: f64,
    }
    /// Compilers for a Mac turn them into this,
    #[cfg(not(target_arch = "wasm32"))]
    #[no_mangle]
    extern "C" fn __sincos_stret(x: f64) -> Pair {
        let (sin, cos) = super::msun::sincos(x);
        Pair { sin, cos }
    }
    /// and a power of ten into this.
    #[cfg(not(target_arch = "wasm32"))]
    #[no_mangle]
    extern "C" fn __exp10(x: f64) -> f64 {
        super::msun::pow(10.0, x)
    }
}
