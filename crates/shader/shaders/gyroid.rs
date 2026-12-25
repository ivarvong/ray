//! A ball made of a gyroid, the surface that splits space into two mazes: a
//! wall between them, thinner or thicker, held in a shell with round windows.
//! It could only ever be printed or grown.
include!("render.rs");

params! { "\
size number 0.05 from 0.001 to 100       radius of the ball, in metres
cell number 0.022 from 0.0001 to 100     from one maze to the next of its kind, in metres
wall number 0.0022 from 0 to 10          how thick the wall is, in metres
blend number 0.002 from 0.00001 to 10    how round it is where walls meet the skin, in metres
hollow number 0.45 from 0 to 0.95        how much of the middle is empty, as a share of the radius
" }
const SIZE: i32 = 0; const CELL: i32 = 1; const WALL: i32 = 2; const BLEND: i32 = 3; const HOLLOW: i32 = 4;

/// What both have in common, with a rounded edge where they meet.
#[inline(always)]
fn both(a: f32, b: f32, k: f32) -> f32 { let h = (k - (a - b).abs()).max(0.0) / k; a.max(b) + h * h * k * 0.25 }

#[no_mangle]
pub extern "C" fn reach() { radius(param(SIZE) * 1.01); }

#[no_mangle]
pub extern "C" fn distance() {
    let p = place();
    let r = p.dot(p).sqrt();
    let turns = 1.0 / param(CELL);
    let (x, y, z) = (p.x * turns, p.y * turns, p.z * turns);
    let g = sin_turns(x) * cos_turns(y) + sin_turns(y) * cos_turns(z) + sin_turns(z) * cos_turns(x);
    // How far along its slope the surface is, at most: its slope is below 1.5 a radian.
    let wall = g.abs() * (1.0 / (1.5 * 2.0 * PI)) * param(CELL) - 0.5 * param(WALL);
    let ball = both(r - param(SIZE), param(SIZE) * param(HOLLOW) - r, param(BLEND));
    away(both(wall, ball, param(BLEND)));
}
