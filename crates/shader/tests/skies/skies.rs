//! A sky with a sun, right as it stands and wrong in one way for each `--cfg`.
//! `sh tests/skies/build.sh` makes the files beside it.
include!("../../shaders/render.rs");

params! { "\
air light 1000
sun light 1e9
" }

/// 1° wide.
const RADIUS: f32 = 0.008_727;
#[inline(always)]
fn sun() -> V3 { v3(0.6, 0.0, 0.8) }

#[cfg(not(lamp))]
#[no_mangle]
pub extern "C" fn sky() {
    let d = way();
    let off = d - sun();
    let lit = off.dot(off) < RADIUS * RADIUS;
    for k in 0..4 {
        let v = if lit { curve(1, k) } else if d.z > 0.0 { curve(0, k) } else { 0.0 };
        // Brighter by the second, and right.
        #[cfg(clock)] let v = v * time();
        // In nits, where watts belong.
        #[cfg(units)] let v = v * 683.0 * 106.857;
        #[cfg(nan)] let v = v + (d.z + 0.8).sqrt() * 0.0;
        #[cfg(negative)] let v = v - 1e-3;
        #[cfg(mixed)] let v = v * nm(0) / 600.0;
        #[cfg(endless)] let v = { let mut s = v + 1.0; while s > 1e-30 { s *= 1.0 + 1e-7 * d.x * d.x; } s };
        #[cfg(trap)] let v = if d.x > 0.95 { core::arch::wasm32::unreachable() } else { v };
        shine(k, v);
    }
}

#[cfg(not(any(blind, lamp)))]
#[no_mangle]
pub extern "C" fn aim() {
    #[cfg(many)] go(sun());
    #[cfg(many)] radius(RADIUS);
    if which() == 0.0 {
        go(sun());
        #[cfg(not(any(small, none)))] radius(RADIUS);
        // Half as wide as it is.
        #[cfg(small)] radius(RADIUS * 0.5);
    }
    #[cfg(aimless)] loop { if way_z_like() < 0.0 { break; } }
}
#[cfg(aimless)]
#[inline(always)]
fn way_z_like() -> f32 { which() + 1.0 }

/// A lamp, right, or wrong like the sky.
#[cfg(lamp)]
#[no_mangle]
pub extern "C" fn glow() {
    for k in 0..4 {
        let v = curve(0, k) * (1.0 + out().z);
        #[cfg(nan)] let v = v + (out().z - 0.3).sqrt() * 0.0;
        shine(k, v);
    }
}
