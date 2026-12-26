//! A small lamp of clear glass, a ball: a bright core in the middle, round it the glass,
//! dim and warm, a little brighter at its rim. `core` is the core's share of the width.
include!("render.rs");

params! { "\
light light 100000                  of the core
glass light 4000                    of the glass round it
core number 0.55 from 0.05 to 0.95  how wide the core is, against the ball
" }
const LIGHT: i32 = 0; const GLASS: i32 = 1; const CORE: i32 = 2;

#[no_mangle]
pub extern "C" fn glow() {
    // How far from the ball's middle the line of sight passes: 0 at the middle, 1 at the rim.
    let c = out().z.max(0.0).min(1.0);
    let far = (1.0 - c * c).max(0.0).sqrt();
    let t = ((param(CORE) * 1.12 - far) / (param(CORE) * 0.24)).max(0.0).min(1.0);
    let bright = t * t * (3.0 - 2.0 * t);
    let rim = 0.55 + 1.1 * far * far * far * far;
    for k in 0..4 { shine(k, curve(LIGHT, k) * bright + curve(GLASS, k) * rim * (1.0 - bright)); }
}
