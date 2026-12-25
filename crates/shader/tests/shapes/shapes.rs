//! A ball or a block, right, and wrong in one way for each `--cfg`.
//! `sh tests/shapes/build.sh` makes the files beside it.
include!("../../shaders/render.rs");

params! { "\
size number 0.05 from 0.0001 to 100
" }

#[no_mangle]
pub extern "C" fn reach() {
    #[cfg(not(any(wide, vague)))] radius(param(0) * 1.8);
    #[cfg(wide)] radius(param(0) * 0.9);
}

#[no_mangle]
pub extern "C" fn distance() {
    let (p, r) = (place(), param(0));
    #[cfg(not(any(block, nothing)))] let d = p.dot(p).sqrt() - r;
    // The true distance to a cube.
    #[cfg(block)] let d = {
        let q = v3(p.x.abs() - r, p.y.abs() - r, p.z.abs() - r);
        let out = v3(q.x.max(0.0), q.y.max(0.0), q.z.max(0.0));
        out.dot(out).sqrt() + q.x.max(q.y.max(q.z)).min(0.0)
    };
    #[cfg(nothing)] let d = p.dot(p).sqrt() + r;
    // Three times too far: cubes are dropped that the surface goes through.
    #[cfg(steep)] let d = d * 3.0;
    // One side is a long way off.
    #[cfg(jump)] let d = if p.x > 0.0 { d } else { d + 40.0 * r };
    #[cfg(nan)] let d = d + (p.x + 0.5 * r).sqrt() * 0.0;
    #[cfg(trap)] let d = if p.x > 0.5 * r { core::arch::wasm32::unreachable() } else { d };
    // Everywhere almost there, and nowhere inside: nothing can be left out.
    #[cfg(hazy)] let d = d * 0.0 + 1e-9;
    #[cfg(endless)] let d = { let mut s = d + 1.0; while s > 1e-30 { s *= 1.0 + 1e-7 * p.x * p.x; } s };
    away(d);
}
