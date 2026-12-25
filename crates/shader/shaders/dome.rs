//! The simplest sky worth having: one light at the horizon, another straight up,
//! and a sun if you like.
include!("render.rs");

params! { "\
horizon light 1500     at the horizon
zenith light 500       straight up
below light 0          from under it
sun light 0            in the sun's disc
height number 40 from 0 to 90        the sun's, in degrees
towards number 0 from -360 to 360    in degrees from x towards y
radius number 0.27 from 0.05 to 90   how wide it is, in degrees from its middle
" }
const HORIZON: i32 = 0; const ZENITH: i32 = 1; const BELOW: i32 = 2; const SUN: i32 = 3; const HEIGHT: i32 = 4; const TOWARDS: i32 = 5; const RADIUS: i32 = 6;

#[inline(always)]
fn sun() -> V3 { let (h, a) = (param(HEIGHT) / 360.0, param(TOWARDS) / 360.0); v3(cos_turns(h) * cos_turns(a), cos_turns(h) * sin_turns(a), sin_turns(h)) }

#[no_mangle]
pub extern "C" fn sky() {
    let d = way();
    let off = d - sun();
    // The straight line between two directions, for a small angle between them.
    let edge = 2.0 * sin_turns(param(RADIUS) / 720.0);
    let lit = off.dot(off) < edge * edge;
    for k in 0..4 {
        let air = if d.z < 0.0 { curve(BELOW, k) } else { curve(HORIZON, k) * (1.0 - d.z) + curve(ZENITH, k) * d.z };
        shine(k, if lit { air + curve(SUN, k) } else { air });
    }
}

#[no_mangle]
pub extern "C" fn aim() { if which() == 0.0 { go(sun()); radius(param(RADIUS) * (PI / 180.0)); } }
