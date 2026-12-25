//! The Mandelbulb (White and Nylander, 2009): the places that stay near when
//! they are raised to a power and moved by themselves, again and again. Heavy,
//! and it has detail at every size: a finer `detail` shows more of it.
include!("render.rs");

params! { "\
size number 0.05 from 0.0001 to 100     about its radius, in metres
power number 8 from 2 to 16
rounds number 7 from 1 to 30            more shows finer folds
" }

#[no_mangle]
pub extern "C" fn reach() { radius(param(0) * 1.03); }

#[no_mangle]
pub extern "C" fn distance() {
    let size = param(0) / 1.2;
    let (c, power) = (place() * (1.0 / size), param(1));
    let (mut z, mut slope, mut r, mut i) = (c, 1.0, c.dot(c).sqrt(), 0.0);
    while i < param(2) && r < 2.0 {
        let high = turns_of((z.x * z.x + z.y * z.y).sqrt(), z.z) * power;
        let round = turns_of(z.x, z.y) * power;
        let grown = pow(r, power - 1.0);
        slope = grown * power * slope + 1.0;
        let far = grown * r;
        z = v3(far * cos_turns(high) * cos_turns(round), far * cos_turns(high) * sin_turns(round), far * sin_turns(high)) + c;
        r = z.dot(z).sqrt();
        i += 1.0;
    }
    away(if r < 2.0 { -1e-6 } else { 0.25 * ln(r) * r / slope * size });
}
