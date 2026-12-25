//! The sky over the Moon: black, with the Sun as raw as it comes and the Earth
//! at its true size, lit from where the Sun is.
include!("render.rs");

params! { "\
sun light 1600000000                 in the Sun's disc
sun_height number 12 from -90 to 90  of the Sun, in degrees
sun_towards number -25 from -360 to 360    in degrees from x towards y
earth_height number 20 from -90 to 90      of the Earth's middle
earth_towards number 80 from -360 to 360   in degrees from x towards y
earth number 1 from 0 to 1000000     how bright the Earth is: 1 as sunlight makes it
tilt number 25 from -360 to 360      how far its axis leans, in degrees
turn number 0.1 from -10 to 10       which side of it shows, in turns
stars light 0                        all the other light of the sky
band number 0 from 0 to 1            the part of it that comes from the bright middle of the Milky Way
band_height number 40 from -90 to 90       where that is
band_towards number -130 from -360 to 360
earth_size number 1 from 0.1 to 10     1 is what it is from the Moon
" }
const SUN: i32 = 0; const SH: i32 = 1; const ST: i32 = 2; const EH: i32 = 3; const ET: i32 = 4; const EARTH: i32 = 5; const TILT: i32 = 6; const TURN: i32 = 7; const STARS: i32 = 8; const BAND: i32 = 9; const BH: i32 = 10; const BT: i32 = 11;
const SUN_R: f32 = 0.00466; // radians: 0.267 degrees
#[allow(non_snake_case)] fn earth_r() -> f32 { 0.01658 * param(12) } // 0.95 degrees

#[inline(always)]
fn towards(h: f32, a: f32) -> V3 { let (h, a) = (h / 360.0, a / 360.0); v3(cos_turns(h) * cos_turns(a), cos_turns(h) * sin_turns(a), sin_turns(h)) }
#[inline(always)]
fn sun() -> V3 { towards(param(SH), param(ST)) }
#[inline(always)]
fn home() -> V3 { towards(param(EH), param(ET)) }
#[inline(always)]
fn cross(a: V3, b: V3) -> V3 { v3(a.y * b.z - a.z * b.y, a.z * b.x - a.x * b.z, a.x * b.y - a.y * b.x) }
#[inline(always)]
fn step(lo: f32, hi: f32, x: f32) -> f32 { let t = ((x - lo) / (hi - lo)).max(0.0).min(1.0); t * t * (3.0 - 2.0 * t) }
#[inline(always)]
fn rough(p: V3) -> f32 {
    noise(p.x, p.y, p.z) + 0.5 * noise(p.x * 2.03 + 3.7, p.y * 2.03, p.z * 2.03) + 0.25 * noise(p.x * 4.1, p.y * 4.1 + 1.9, p.z * 4.1) + 0.125 * noise(p.x * 8.3, p.y * 8.3, p.z * 8.3 + 5.1)
}

#[no_mangle]
pub extern "C" fn aim() {
    if which() == 0.0 { go(sun()); radius(SUN_R); }
    if which() == 1.0 { go(home()); radius(earth_r() * 1.02); }
}

#[no_mangle]
pub extern "C" fn sky() {
    let (d, s, e) = (way(), sun(), home());
    // As much light in all, whatever part of it comes from the band: 10 makes up
    // for how narrow the lobe is.
    let lobe = d.dot(towards(param(BH), param(BT))).max(0.0);
    let even = 1.0 - param(BAND) + 10.0 * param(BAND) * lobe * lobe * lobe * lobe;
    let stars = [curve(STARS, 0), curve(STARS, 1), curve(STARS, 2), curve(STARS, 3)];
    let off = d - s;
    if off.dot(off) < SUN_R * SUN_R {
        for k in 0..4 { shine(k, curve(SUN, k)); }
        return;
    }
    let off = d - e;
    let far = off.dot(off).sqrt() / earth_r();
    if far > 1.012 { for k in 0..4 { shine(k, stars[k as usize] * even); } return; }
    // The Earth's own axes: across, up, and towards us.
    let side = cross(v3(0.0, 0.0, 1.0), e).unit();
    let top = cross(e, side);
    let (x, y) = (-off.dot(side) / earth_r(), off.dot(top) / earth_r());
    let r2 = x * x + y * y;
    let z = (1.0 - r2).max(0.0).sqrt();
    // Its normal in the scene, to see how high the Sun stands there.
    let n = side * -x + top * y - e * z;
    let light = n.dot(s);
    // The globe turned to its own north.
    let t = param(TILT) / 360.0;
    let (u, v) = (x * cos_turns(t) - y * sin_turns(t), x * sin_turns(t) + y * cos_turns(t));
    let t = param(TURN);
    let g = v3(u * cos_turns(t) + z * sin_turns(t), v, z * cos_turns(t) - u * sin_turns(t));
    // Land where broad noise is high; cloud in bands, drawn out and curled.
    let ground = rough(g * 1.9 + v3(7.3, 1.1, 4.0));
    let land = step(0.10, 0.17, ground);
    let curl = v3(noise(g.x * 2.6, g.y * 2.6, g.z * 2.6 + 9.0), noise(g.x * 2.6 + 5.0, g.y * 2.6, g.z * 2.6), noise(g.x * 2.6, g.y * 2.6 + 3.0, g.z * 2.6)) * 0.42;
    let q = g + curl;
    let cloud = rough(v3(q.x * 3.1, q.y * 6.4, q.z * 3.1)) + 0.35 * noise(g.x * 21.0, g.y * 21.0, g.z * 21.0) + 0.22 * noise(0.5, g.y * 5.0, 0.5);
    let cloud = step(-0.02, 0.62, cloud) * 0.9;
    let ice = step(0.86, 0.95, g.y.abs() + 0.05 * ground);
    let dry = step(-0.1, 0.5, noise(g.x * 3.0 + 1.0, g.y * 5.0, g.z * 3.0));
    let day = step(-0.03, 0.12, light) * light.max(0.02);
    let slant = 1.0 / (z + 0.12);
    // The Sun mirrored in the sea.
    let h = (s - e).unit();
    let glint = n.dot(h).max(0.0);
    let glint = pow(glint, 60.0) * 0.5 * (1.0 - land);
    let rim = 1.0 - step(0.985, 1.012, far);
    for k in 0..4 {
        let w = nm(k);
        let b = 550.0 / w;
        let air = b * b * b * b;
        let sea = 0.028 + 0.05 * step(560.0, 440.0, w);
        let green = 0.05 + 0.05 * step(500.0, 545.0, w) * step(610.0, 570.0, w) + 0.12 * step(680.0, 730.0, w);
        let sand = 0.12 + 0.26 * step(470.0, 640.0, w);
        let earth = green + (sand - green) * dry;
        let mut c = sea + glint + (earth - sea - glint) * land;
        c += (0.75 - c) * ice;
        c += (0.72 - c) * cloud;
        // Blue air in front, thicker towards the edge.
        let haze = (0.045 * air * slant).min(0.6);
        c = c * (1.0 - haze) + haze * 0.55;
        // Sunlight falls with 6.8e-5 sr of disc on it, and leaves over pi.
        shine(k, curve(SUN, k) * (PI * SUN_R * SUN_R) / PI * c * day * rim * param(EARTH));
    }
}
