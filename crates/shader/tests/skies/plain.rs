//! `shaders/dome.rs` without its sun, as the built-in sky is.
include!("../../shaders/render.rs");

params! { "\
horizon light 1500     at the horizon
zenith light 500       straight up
below light 0          from under it
" }
const HORIZON: i32 = 0; const ZENITH: i32 = 1; const BELOW: i32 = 2;

#[no_mangle]
pub extern "C" fn sky() {
    let d = way();
    for k in 0..4 { shine(k, if d.z < 0.0 { curve(BELOW, k) } else { curve(HORIZON, k) * (1.0 - d.z) + curve(ZENITH, k) * d.z }); }
}
