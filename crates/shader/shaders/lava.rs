//! Lava with a crust: black rock that still glows where it is cracked. How hot
//! it is decides both how bright it is and what colour, as in nature. The crust
//! is a little glassy, so it catches the sky at a slant.
include!("render.rs");

params! { "\
hot number 1450 from 500 to 4000       in the cracks, in kelvin; lava has up to 1470
cool number 620 from 300 to 4000       in the middle of a plate
size number 0.02 from 0.0001 to 100    of a plate of crust, in metres
crack number 0.12 from 0.01 to 1       how much of it is open
strength number 1 from 0 to 1000       brighter or darker than nature
color curve 0.06                       of the cold crust
gloss number 0.35 from 0.1 to 1        how rough its glassy skin is
" }
const HOT: i32 = 0; const COOL: i32 = 1; const SIZE: i32 = 2; const CRACK: i32 = 3; const STRENGTH: i32 = 4; const COLOR: i32 = 5; const GLOSS: i32 = 6;

/// 1 in a crack, 0 on a plate: cracks run where noise crosses zero.
#[inline(always)]
fn open(p: V3) -> f32 {
    let q = p * (1.0 / param(SIZE));
    let bend = v3(noise(q.x * 0.7 + 3.1, q.y * 0.7, q.z * 0.7), noise(q.x * 0.7, q.y * 0.7 + 8.3, q.z * 0.7), noise(q.x * 0.7, q.y * 0.7, q.z * 0.7 + 5.7)) * 0.6;
    let w = q + bend;
    let (a, b) = (noise(w.x, w.y, w.z).abs(), noise(w.x * 2.1 + 9.0, w.y * 2.1, w.z * 2.1 + 4.0).abs());
    let near = if a < b * 0.6 { a } else { b * 0.6 };
    let t = 1.0 - near / param(CRACK);
    if t > 0.0 { t } else { 0.0 }
}

#[no_mangle]
pub extern "C" fn glow() {
    let t = open(place());
    // Heat falls off fast under a skin of rock.
    let kelvin = param(COOL) + (param(HOT) - param(COOL)) * t * (2.0 - t);
    for k in 0..4 { shine(k, black(nm(k), kelvin) * param(STRENGTH) * 0.95); }
}

/// How high the crust stands.
#[inline(always)]
fn high(p: V3) -> f32 {
    let q = p * (3.0 / param(SIZE));
    -0.5 * open(p) + 0.3 * noise(q.x, q.y, q.z) + 0.16 * noise(q.x * 2.3 + 1.7, q.y * 2.3 + 9.2, q.z * 2.3) + 0.08 * noise(q.x * 5.3, q.y * 5.3 + 2.8, q.z * 5.3 + 4.1)
}

#[no_mangle]
pub extern "C" fn surface() {
    // Crust stands a little proud of the cracks and is rough all over.
    let (p, n, e) = (place(), normal(), param(SIZE) * 0.012);
    let h = high(p);
    let g = v3(high(v3(p.x + e, p.y, p.z)) - h, high(v3(p.x, p.y + e, p.z)) - h, high(v3(p.x, p.y, p.z + e)) - h) * (0.4 * param(SIZE) / e);
    tilt(n - (g - n * g.dot(n)));
}
/// What the skin lets through, over the base below it.
const UNDER: f32 = 0.85;
#[no_mangle]
pub extern "C" fn eval() {
    let (o, i, a) = (out(), into(), param(GLOSS));
    let h = (o + i).unit();
    let (lo, li, d) = (ggx::hidden(a, o), ggx::hidden(a, i), ggx::facing(a, h));
    let skin = fresnel(o.dot(h), 1.5) * d / ((1.0 + lo + li) * 4.0 * o.z);
    // Light that gets in has crossed the skin twice; the same both ways.
    let base = UNDER * (1.0 - fresnel(o.z, 1.5)) * (1.0 - fresnel(i.z, 1.5)) * i.z * (1.0 / PI);
    for k in 0..4 { value(k, skin + base * curve(COLOR, k)); }
    density(0.5 * d / ((1.0 + lo) * 4.0 * o.z) + 0.5 * i.z * (1.0 / PI));
}
#[no_mangle]
pub extern "C" fn sample() {
    let o = out();
    let (x, y) = (random(0), random(1));
    let d = cosine(x, y);
    let m = ggx::mirror(o, ggx::sample(param(GLOSS), o, x, y));
    go(if random(2) < 0.5 { m } else { d });
}
