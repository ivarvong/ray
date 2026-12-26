//! The sky over the Moon: black, and the Sun. The Earth is an object with a picture (see make.py).
include!("render.rs");

params! { "\
sun light 160000000                  in the middle size of disc, 0.53 degrees; the light it throws stays the same when the disc is larger
sun_left number 75 from -360 to 360      degrees to the left of +y, seen from above
sun_height number 10 from -90 to 90      degrees above the horizon
sun_wide number 0.53 from 0.1 to 20      degrees across; wider makes softer shadow edges
earthlight light 0                       extra soft light from around the Earth, for effect; needs sky_seen 0, or the camera sees its glow
earth_left number -9 from -360 to 360    where that comes from
earth_height number 15 from -90 to 90
stars light 0                            the brightest stars; off is what a camera set for sunlight sees
" }
const WIDE: f32 = 30.0; // degrees: half width of the earthlight's soft patch

#[inline(always)]
fn towards(left: f32, h: f32) -> V3 { let (a, h) = (left / 360.0, h / 360.0); v3(-sin_turns(a) * cos_turns(h), cos_turns(a) * cos_turns(h), sin_turns(h)) }
#[inline(always)]
fn sun_r() -> f32 { param(3) * 0.5 * PI / 180.0 }
#[inline(always)]
fn hash(a: i32, b: i32, c: i32) -> i32 {
    let mut h = a.wrapping_mul(0x2545F491) ^ b.wrapping_mul(0x5BD1E995) ^ c.wrapping_mul(0x1B873593);
    h ^= (h as u32 >> 15) as i32; h = h.wrapping_mul(0x85EBCA6Bu32 as i32); h ^= (h as u32 >> 13) as i32; h = h.wrapping_mul(0xC2B2AE35u32 as i32); h ^ (h as u32 >> 16) as i32
}
#[inline(always)]
fn part(h: i32, k: i32) -> f32 { ((h.wrapping_mul(1 + 2 * k * 7919) as u32 >> 8) as f32) / 16_777_216.0 }

#[no_mangle]
pub extern "C" fn aim() { if which() == 0.0 { go(towards(param(1), param(2))); radius(sun_r()); } }

#[no_mangle]
pub extern "C" fn sky() {
    let d = way();
    let r = sun_r();
    let off = d - towards(param(1), param(2));
    let q = off.dot(off) / (r * r);
    if q < 1.0 {
        // Darker towards its edge, as the Sun is; the mean stays 1.
        let rim = (1.0 - 0.6 * (1.0 - (1.0 - q).max(0.0).sqrt())) / 0.8;
        let same = (0.53 / param(3)) * (0.53 / param(3));
        for k in 0..4 { shine(k, curve(0, k) * rim * same); }
        return;
    }
    let c = d.dot(towards(param(5), param(6)));
    let edge = cos_turns(WIDE / 360.0);
    let soft = ((c - edge) / (1.0 - edge)).max(0.0);
    // One star in each cell of a cube round us, most of them faint.
    let (x, y, z) = (d.x.abs(), d.y.abs(), d.z.abs());
    let (side, u, v) = if x >= y && x >= z { (if d.x > 0.0 { 0 } else { 1 }, d.y / x, d.z / x) } else if y >= z { (if d.y > 0.0 { 2 } else { 3 }, d.x / y, d.z / y) } else { (if d.z > 0.0 { 4 } else { 5 }, d.x / z, d.y / z) };
    let (u, v) = ((u + 1.0) * 40.0, (v + 1.0) * 40.0);
    let h = hash(u.floor() as i32, v.floor() as i32, side);
    let (a, b) = (u - u.floor() - 0.1 - 0.8 * part(h, 1), v - v.floor() - 0.1 - 0.8 * part(h, 2));
    let m = part(h, 3);
    let star = 0.004 / (m + 0.004) * exp(-(a * a + b * b) / (0.018 * 0.018));
    for k in 0..4 { shine(k, curve(4, k) * soft + curve(7, k) * star); }
}
