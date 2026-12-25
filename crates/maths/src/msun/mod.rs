//! Sines, logarithms and powers from FreeBSD's msun by way of the Rust
//! project's libm, unchanged but for tests and build switches. See LICENSE.
#![allow(clippy::all, clippy::pedantic)]

/// These functions raise no floating point flags, since nobody here reads them.
macro_rules! force_eval {
    ($e:expr) => {
        let _ = $e;
    };
}
macro_rules! i {
    ($a:expr, $i:expr) => {
        $a[$i]
    };
    ($a:expr, $i:expr, = , $v:expr) => {
        $a[$i] = $v
    };
    ($a:expr, $i:expr, += , $v:expr) => {
        $a[$i] += $v
    };
    ($a:expr, $i:expr, -= , $v:expr) => {
        $a[$i] -= $v
    };
    ($a:expr, $i:expr, &= , $v:expr) => {
        $a[$i] &= $v
    };
    ($a:expr, $i:expr, == , $v:expr) => {
        $a[$i] == $v
    };
}

mod acos;
mod asin;
mod atan;
mod atan2;
mod cos;
mod cosh;
mod exp;
mod expm1;
mod k_cos;
mod k_expo2;
mod k_sin;
mod k_tan;
mod log;
mod log1p;
mod pow;
mod rem_pio2;
mod rem_pio2_large;
mod sin;
mod sincos;
mod tan;

pub(crate) use {
    acos::acos, asin::asin, atan::atan, atan2::atan2, cos::cos, cosh::cosh, exp::exp, log::log,
    log1p::log1p, pow::pow, sin::sin, sincos::sincos, tan::tan,
};
use {
    expm1::expm1, k_cos::k_cos, k_expo2::k_expo2, k_sin::k_sin, k_tan::k_tan, rem_pio2::rem_pio2,
    rem_pio2_large::rem_pio2_large,
};

// These five the machine does exactly, everywhere.
fn fabs(x: f64) -> f64 {
    x.abs()
}
fn sqrt(x: f64) -> f64 {
    x.sqrt()
}
fn floor(x: f64) -> f64 {
    x.floor()
}
/// x · 2ⁿ, rounded once.
fn scalbn(x: f64, n: i32) -> f64 {
    let power = |n: i32| f64::from_bits(((1023 + n) as u64) << 52);
    match n {
        1024.. => {
            let n = (n - 1023).min(2046);
            scalbn(x * power(1023), n)
        }
        // Stay clear of tiny numbers until the last step, or they round twice.
        ..=-1023 => {
            if n < -2200 {
                return x * 0.0;
            }
            scalbn(x * power(-1022) * power(53), n + 1022 - 53)
        }
        _ => x * power(n),
    }
}
fn get_high_word(x: f64) -> u32 {
    (x.to_bits() >> 32) as u32
}
fn get_low_word(x: f64) -> u32 {
    x.to_bits() as u32
}
fn with_set_high_word(x: f64, hi: u32) -> f64 {
    f64::from_bits((x.to_bits() & 0xffff_ffff) | (hi as u64) << 32)
}
fn with_set_low_word(x: f64, lo: u32) -> f64 {
    f64::from_bits((x.to_bits() & 0xffff_ffff_0000_0000) | lo as u64)
}
