//! Open water in a breeze, for a flat plane: waves that run at the speed deep
//! water gives each length, so a clip shows it move. What lies under the surface
//! is one dark colour. Waves too small to be seen make it duller instead.
include!("render.rs");

params! { "\
long number 0.4 from 0.001 to 1000   the longest waves, in metres
steep number 0.12 from 0 to 0.4      how steep it is, all waves together
towards number 20 from -360 to 360   where the wind blows, in degrees from x to y
spread number 50 from 0 to 180       how far waves stray from that, in degrees
polish number 0.02 from 0.005 to 1   roughness between the waves
deep curve 420:0.02 480:0.03 540:0.025 620:0.006 700:0.002   light that comes back out of it
pace number 1 from 0 to 100          1 is real time
" }
const LONG: i32 = 0; const STEEP: i32 = 1; const TOWARDS: i32 = 2; const SPREAD: i32 = 3; const POLISH: i32 = 4; const DEEP: i32 = 5; const PACE: i32 = 6;

const WAVES: i32 = 16;

#[no_mangle]
pub extern "C" fn surface() {
    let (p, t) = (place(), time() * param(PACE));
    let (mut sx, mut sy, mut unseen) = (0.0, 0.0, 0.0);
    let mut long = param(LONG);
    // Every wave is as steep as any other; their squares add up to the whole.
    let each = param(STEEP) * core::f32::consts::SQRT_2 / (WAVES as f32).sqrt();
    for k in 0..WAVES {
        // Steps of the golden ratio: no two waves share a way or a phase.
        let f = k as f32 * 0.618034;
        let f = f - f.floor();
        let way = (param(TOWARDS) + (2.0 * f - 1.0) * param(SPREAD)) * (1.0 / 360.0);
        let (x, y) = (cos_turns(way), sin_turns(way));
        // Deep water: waves of this length pass sqrt(g / (2 pi length)) times a second.
        let beat = (9.81 / (2.0 * PI * long)).sqrt() * t;
        let phase = (p.x * x + p.y * y) / long - beat + 7.3 * f;
        let seen = (2.0 - 4.0 * width() / long).max(0.0).min(1.0);
        let s = each * seen * cos_turns(phase - phase.floor());
        sx += s * x;
        sy += s * y;
        unseen += each * each * 0.5 * (1.0 - seen * seen);
        long *= 0.77;
    }
    tilt(v3(-sx, -sy, 1.0).unit());
    keep(0, (param(POLISH) * param(POLISH) + unseen).sqrt().min(1.0));
}

/// How often a path takes the shine, and not the light from below.
fn shiny(o: V3) -> f32 { 0.3 + 0.7 * fresnel(o.z, 1.333) }

#[no_mangle]
pub extern "C" fn eval() {
    let (o, i, a) = (out(), into(), kept(0));
    let h = (o + i).unit();
    let (lo, li, d) = (ggx::hidden(a, o), ggx::hidden(a, i), ggx::facing(a, h));
    let shine = fresnel(o.dot(h), 1.333) * d / ((1.0 + lo + li) * 4.0 * o.z);
    let below = (1.0 - fresnel(o.z, 1.333)) * (1.0 - fresnel(i.z, 1.333)) * i.z * (1.0 / PI);
    for j in 0..4 { value(j, shine + curve(DEEP, j) * below); }
    let s = shiny(o);
    density(s * d / ((1.0 + lo) * 4.0 * o.z) + (1.0 - s) * i.z * (1.0 / PI));
}

#[no_mangle]
pub extern "C" fn sample() {
    let o = out();
    go(if random(2) < shiny(o) { ggx::mirror(o, ggx::sample(kept(0), o, random(0), random(1))) } else { cosine(random(0), random(1)) });
}
