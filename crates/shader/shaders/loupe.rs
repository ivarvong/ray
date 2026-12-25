//! One piece of glass, as in the first cameras: only the middle is sharp, sharpness
//! lies on a bowl, and red and blue part towards the edge. It asks for the
//! wavelength, so each path carries one colour, which takes more samples.
include!("render.rs");

params! { "\
bowl number 1 from 0 to 5          how deep the bowl is that sharpness lies on; 0 is flat
fringe number 0.015 from 0 to 0.1  how far red and blue part, as a share
" }
const BOWL: i32 = 0; const FRINGE: i32 = 1;

#[no_mangle]
pub extern "C" fn ray() {
    let back = 1.0 / (1.0 / focal() - 1.0 / focus());
    // Glass bends blue more than red, so its focal length is shorter for blue.
    let part = param(FRINGE) * (nm(0) - 550.0) / 150.0;
    let u = v3(film_x() / back, film_y() / back, 1.0);
    let r2 = u.x * u.x + u.y * u.y;
    let d = v3(u.x * (1.0 - part), u.y * (1.0 - part), 1.0);
    let p = opening() * aperture();
    from(p);
    // Where this colour is sharp, as one over the distance: that way far places need no special case.
    let near = 1.0 / focus() - part / focal() * 0.1 + param(BOWL) * r2 / focal() * 0.1;
    go(d - p * near);
    let c = 1.0 + r2;
    weight(1.0 / (c * c));
}
