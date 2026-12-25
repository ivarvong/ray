//! A lens that tilts, as on a view camera: what is sharp is a plane that leans
//! towards or away from the camera, so that a street looks like a model of
//! itself, or a whole table is sharp at once.
include!("render.rs");

params! { "\
lean number 80 from -89 to 89      degrees the sharp plane leans from upright: its top away from the camera above 0
" }
const LEAN: i32 = 0;

#[no_mangle]
pub extern "C" fn ray() {
    let back = 1.0 / (1.0 / focal() - 1.0 / focus());
    let d = v3(film_x() / back, film_y() / back, 1.0);
    let p = opening() * aperture();
    from(p);
    // The sharp plane goes through the middle of the view at `focus`:
    // z = focus + y tan(lean). Along d that is at t = focus / (1 - d.y tan(lean)).
    let turns = param(LEAN) / 360.0;
    let t = 1.0 - d.y * sin_turns(turns) / cos_turns(turns);
    // Where they part for good, everything is as if far behind it.
    let one = if t > 1e-4 { t } else { 1e-4 };
    go(d * focus() - p * one);
    let c = 1.0 + d.x * d.x + d.y * d.y;
    weight(1.0 / (c * c));
}
