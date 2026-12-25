//! Our own rough metal, written as anybody would write theirs: tiny mirrors
//! (GGX), and the light that bounces between them put back (Kulla & Conty 2017).
//! It gives the light of the built-in `metal`, so it shows what being custom
//! costs. The tables come from the roughness and the metal; see the guide.
include!("render.rs");

params! { "\
roughness number 0.3 from 0.01 to 1
bounced number 0.1 from 0 to 1        share of even light that needs a second bounce
n curve 0.2                           index of the metal
k curve 3.4                           and how much it absorbs
tint curve 0.9                        colour of light that bounced again
lost table 0                          light that needs a second bounce, by the root of the cosine
" }
const ROUGH: i32 = 0; const BOUNCED: i32 = 1; const N: i32 = 2; const K: i32 = 3; const TINT: i32 = 4; const LOST: i32 = 5;

fn lost(z: f32) -> f32 { table(LOST, z.sqrt()) }

#[no_mangle]
pub extern "C" fn eval() {
    let (o, i, a) = (out(), into(), param(ROUGH));
    let h = (o + i).unit();
    let (q, cos) = (lost(o.z), o.dot(h));
    let (lo, li, d) = (ggx::hidden(a, o), ggx::hidden(a, i), ggx::facing(a, h));
    let once = d / ((1.0 + lo + li) * 4.0 * o.z);
    let again = if param(BOUNCED) > 1e-12 { q * lost(i.z) / (PI * param(BOUNCED)) * i.z } else { 0.0 };
    for j in 0..4 { value(j, fresnel_metal(cos, curve(N, j), curve(K, j)) * once + curve(TINT, j) * again); }
    density((1.0 - q) * d / ((1.0 + lo) * 4.0 * o.z) + q * i.z * (1.0 / PI));
}

#[no_mangle]
pub extern "C" fn sample() {
    let o = out();
    go(if random(2) < lost(o.z) { cosine(random(0), random(1)) } else { ggx::mirror(o, ggx::sample(param(ROUGH), o, random(0), random(1))) });
}
