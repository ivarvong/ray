//! One rough white metal, right as it stands and wrong in one way for each
//! `--cfg`. `sh tests/wrong/build.sh` makes the files beside it.
include!("../../shaders/render.rs");

params! { "\
roughness number 0.3 from 0.01 to 1
white curve 1
" }

#[no_mangle]
pub extern "C" fn eval() {
    let (o, i, a) = (out(), into(), param(0));
    let h = (o + i).unit();
    let (lo, li, d) = (ggx::hidden(a, o), ggx::hidden(a, i), ggx::facing(a, h));
    let shape = d / ((1.0 + lo + li) * 4.0 * o.z);
    // Brighter than white, by a lot and by a little: as it stands it gives back
    // 0.89 at most, as some of what tiny mirrors send goes into the surface.
    #[cfg(bright)] let shape = shape * 1.4;
    #[cfg(tinge)] let shape = shape * 1.16;
    // The cosine of `in` forgotten: light comes back from grazing in full.
    #[cfg(cosine)] let shape = shape / i.z;
    // One way only: darker when seen from low, not when lit from low.
    #[cfg(oneway)] let shape = shape * o.z;
    // Not a number at a slant.
    #[cfg(nan)] let shape = shape + (o.z - 0.2).sqrt() * 0.0;
    #[cfg(negative)] let shape = shape - 0.02;
    // Turns until told to stop, and nobody does.
    #[cfg(endless)] let shape = { let mut s = shape; while s > 1e-30 { s *= 1.0 + 1e-7 * o.x * o.x; } s };
    // Past the end of a list, which panics, and a panic's message needs what shaders have not.
    #[cfg(panic)] let shape = shape * [1.0f32, 0.9, 0.8, 0.7][(i.z * 4.2) as usize];
    // The same, without the message.
    #[cfg(trap)] let shape = if i.z > 0.95 { core::arch::wasm32::unreachable() } else { shape };
    for k in 0..4 {
        #[cfg(not(mixed))] let c = curve(1, k);
        // Everyone gets the first wavelength's.
        #[cfg(mixed)] let c = curve(1, k) * nm(0) / 1000.0;
        value(k, shape * c);
    }
    let own = d / ((1.0 + lo) * 4.0 * o.z);
    // The wrong roughness, by a lot and by a little.
    #[cfg(density)] let own = { let a = a * 1.5; ggx::facing(a, h) / ((1.0 + ggx::hidden(a, o)) * 4.0 * o.z) };
    #[cfg(slip)] let own = { let a = a * 1.06; ggx::facing(a, h) / ((1.0 + ggx::hidden(a, o)) * 4.0 * o.z) };
    // Says so where it does not look; see `sample`.
    #[cfg(hole)] let own = if i.x > 0.0 { own } else { 0.0 };
    density(own);
}

#[no_mangle]
pub extern "C" fn sample() {
    let o = out();
    let i = ggx::mirror(o, ggx::sample(param(0), o, random(0), random(1)));
    #[cfg(hole)] let i = if i.x > 0.0 { i } else { v3(0.0, 0.0, 0.0) };
    go(i);
}
