//! How rough a polished surface is once it has been used: fine wipes along x,
//! and dull patches where hands have been. A number for the roughness of our
//! metals and of our glossy coat.
include!("render.rs");

params! { "\
clean number 0.04 from 0.001 to 1     roughness where nobody touched it
dull number 0.35 from 0.001 to 1      and in the middle of a patch
patch number 0.03 from 0.0001 to 10   from one patch to the next, in metres
cover number 0.45 from 0 to 1         how much of it is patches
wipe number 0.4 from 0 to 1           how much the wipes show
fine number 0.0006 from 0.00001 to 1  from one wipe to the next, in metres
" }
const CLEAN: i32 = 0; const DULL: i32 = 1; const PATCH: i32 = 2; const COVER: i32 = 3; const WIPE: i32 = 4; const FINE: i32 = 5;

#[no_mangle]
pub extern "C" fn number() {
    let p = place();
    let q = p * (1.0 / param(PATCH));
    let n = noise(q.x, q.y, q.z) + 0.5 * noise(q.x * 2.1 + 5.0, q.y * 2.1, q.z * 2.1) + 0.25 * noise(q.x * 4.3, q.y * 4.3 + 9.0, q.z * 4.3);
    // Noise is around 0; where it is over the edge there is a patch, soft at its rim.
    let t = ((n + 1.6 * param(COVER) - 0.8) * 2.5).max(0.0).min(1.0);
    let patch = t * t * (3.0 - 2.0 * t);
    // Wipes are long and thin. Too fine to be seen they would only flicker.
    let f = param(FINE);
    let seen = (1.5 - 1.5 * width() / f).max(0.0).min(1.0);
    let w = p * (1.0 / f);
    let wipe = noise(w.x * 0.02, w.y, w.z) * seen * param(WIPE);
    let a = param(CLEAN) + (param(DULL) - param(CLEAN)) * patch;
    amount(a * (1.0 + wipe));
}
