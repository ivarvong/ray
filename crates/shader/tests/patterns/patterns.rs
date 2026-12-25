//! An even colour, right as it stands and wrong in one way for each `--cfg`.
//! `sh tests/patterns/build.sh` makes the files beside it.
include!("../../shaders/render.rs");

params! { "\
base curve 0.5
much number 0.5
" }

#[cfg(not(number))]
#[no_mangle]
pub extern "C" fn color() {
    for k in 0..4 {
        let v = curve(0, k);
        #[cfg(clock)] let v = v * time();
        #[cfg(nan)] let v = v + (place().x + 0.02).sqrt() * 0.0;
        #[cfg(over)] let v = v * 3.0;
        #[cfg(mixed)] let v = v * nm(0) / 900.0;
        #[cfg(trap)] let v = if place().x > 0.01 { core::arch::wasm32::unreachable() } else { v };
        #[cfg(endless)] let v = { let mut s = v + 1.0; while s > 1e-30 { s *= 1.0 + 1e-7 * v * v; } s };
        tint(k, v);
    }
}
#[cfg(number)]
#[no_mangle]
pub extern "C" fn number() { amount(param(1)); }
