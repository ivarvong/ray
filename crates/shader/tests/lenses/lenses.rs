//! Lenses that `tests/lenses.rs` tries: one with nothing wrong, the renderer's
//! own ideal lens, and versions with one mistake each. `sh build.sh` makes them.
include!("../../shaders/render.rs");

params! { "\
long number 1 from 0 to 1e9       turns of a loop
" }

#[no_mangle]
pub extern "C" fn ray() {
    let (x, y) = (film_x(), film_y());
    let back = 1.0 / (1.0 / focal() - 1.0 / focus());
    // Shows both halves of the frame the same: no place has one point of the film.
    #[cfg(twice)] let x = x.abs() - 0.25 * film_width();
    let p = opening() * aperture();
    let d = v3(x / back, y / back, 1.0) - p * (1.0 / focus());
    let l = v3(x, y, back) + p;
    let fall = back / l.dot(l).sqrt();
    let w = fall * fall * fall * fall * (focal() / back) * (focal() / back);
    #[cfg(clock)] let w = w * time();
    #[cfg(nan)] let w = if x > 0.4 * film_width() { (-x).sqrt() } else { w };
    #[cfg(negative)] let w = w - 0.8;
    #[cfg(heavy)] let w = w * 1e5;
    #[cfg(dark)] let w = w * 0.0;
    #[cfg(bright)] let w = w * 8.0;
    #[cfg(rare)] let w = if random(0) < 0.05 { w * 20.0 } else { 0.0 };
    #[cfg(trap)] if random(1) > 0.99 { core::arch::wasm32::unreachable() }
    #[cfg(endless)] let w = { let (mut k, mut s) = (0, w); while (k as f32) < 1e6 * w { s = s * 0.999 + 0.001 * sin(s); k += 1; } s };
    #[cfg(far)] let p = p * 1e9;
    from(p);
    go(d);
    weight(w);
}
