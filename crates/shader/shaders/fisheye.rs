//! A fisheye: as far from the middle of the picture as from the middle of the
//! view, in degrees, half the world on one frame. It focuses and blurs as the
//! scene asks. Past its circle it is dark.
include!("render.rs");

params! { "\
degrees number 180 from 10 to 340    how much of the world is across the circle
circle number 1 from 0.1 to 4        how wide the circle is, for the width of the film; 1.21 fills a 3:2 frame
" }
const DEGREES: i32 = 0; const CIRCLE: i32 = 1;

#[no_mangle]
pub extern "C" fn ray() {
    let (x, y) = (film_x(), film_y());
    let r = (x * x + y * y).sqrt();
    let edge = 0.5 * film_width() * param(CIRCLE);
    let turns = param(DEGREES) * (0.5 / 360.0) * (r / edge);
    // Near the middle its sine over r is all there is to know.
    let k = if r > 1e-9 { sin_turns(turns) / r } else { param(DEGREES) * (0.5 / 360.0) * 2.0 * PI / edge };
    let d = v3(x * k, y * k, cos_turns(turns));
    // The opening turns to face the way it looks, so that blur is round everywhere.
    let p = opening() * aperture();
    let (s, t) = across(d);
    let p = s * p.x + t * p.y;
    from(p);
    go(d * focus() - p);
    weight(if r < edge { 1.0 } else { 0.0 });
}

/// Two directions square to `d` and to each other, that turn smoothly all the
/// way but for straight behind.
fn across(d: V3) -> (V3, V3) {
    let k = 1.0 / (1.0 + d.z).max(1e-6);
    (v3(1.0 - d.x * d.x * k, -d.x * d.y * k, -d.x), v3(-d.x * d.y * k, 1.0 - d.y * d.y * k, -d.y))
}
