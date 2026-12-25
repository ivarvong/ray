//! Metal under a clear film so thin that light interferes in it: titanium that
//! was anodised or heated, a soap film, oil on steel. The film's thickness
//! drifts over the piece, and with it the colour. No paint is involved: every
//! colour here comes from the length of a wave.
include!("render.rs");

params! { "\
thickness number 120 from 0 to 2000    film, in nanometres
drift number 60 from 0 to 1000         how far the thickness wanders, in nanometres
grain number 0.02 from 0.0001 to 100   how far apart thick and thin places are, in metres
climb number 0 from -100000 to 100000  nanometres more for each metre up
roughness number 0.12 from 0.02 to 1   0.05 is satin, 0.3 is dull
film number 2.4 from 1.01 to 4         index of the film; titanium's oxide has 2.4, soap 1.33
n curve 2.7                            index of the metal
k curve 3.8                            and how much it absorbs
" }
const THICKNESS: i32 = 0; const DRIFT: i32 = 1; const GRAIN: i32 = 2; const CLIMB: i32 = 3; const ROUGHNESS: i32 = 4; const FILM: i32 = 5; const N: i32 = 6; const K: i32 = 7;

#[no_mangle]
pub extern "C" fn surface() {
    let p = place();
    let q = p * (1.0 / param(GRAIN));
    let wander = noise(q.x, q.y, q.z) + 0.5 * noise(q.x * 2.3 + 5.2, q.y * 2.3 + 1.3, q.z * 2.3 + 7.1);
    let d = param(THICKNESS) + param(CLIMB) * p.z + param(DRIFT) * wander;
    keep(0, if d > 0.0 { d } else { 0.0 });
}

/// A complex number.
#[derive(Clone, Copy)]
struct C(f32, f32);
fn times(a: C, b: C) -> C { C(a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0) }
fn plus(a: C, b: C) -> C { C(a.0 + b.0, a.1 + b.1) }
fn minus(a: C, b: C) -> C { C(a.0 - b.0, a.1 - b.1) }
fn over(a: C, b: C) -> C { let k = 1.0 / (b.0 * b.0 + b.1 * b.1); C((a.0 * b.0 + a.1 * b.1) * k, (a.1 * b.0 - a.0 * b.1) * k) }
fn root(a: C) -> C { let r = (a.0 * a.0 + a.1 * a.1).sqrt(); let x = (0.5 * (r + a.0)).max(0.0).sqrt(); let y = (0.5 * (r - a.0)).max(0.0).sqrt(); C(x, if a.1 < 0.0 { -y } else { y }) }
fn size2(a: C) -> f32 { a.0 * a.0 + a.1 * a.1 }

/// Share of light of one wavelength that air, film and metal send back
/// together: all the trips inside the film, added as waves (Airy's sum).
fn film(c: f32, d: f32, nf: f32, n: f32, k: f32, nm: f32) -> f32 {
    let s2 = (1.0 - c) * (1.0 + c);
    let cf = (1.0 - s2 / (nf * nf)).max(0.0).sqrt();
    // The metal's index is n - ik, as the wave runs as exp(iwt - ikz).
    let m = C(n, -k);
    let m2 = times(m, m);
    let cm = root(minus(C(1.0, 0.0), over(C(s2, 0.0), m2)));
    let turns = nf * d * cf / nm * 2.0;
    let wave = C(cos_turns(turns), -sin_turns(turns));
    let sum = |first: f32, second: C| { let far = times(second, wave); size2(over(plus(C(first, 0.0), far), plus(C(1.0, 0.0), times(C(first, 0.0), far)))) };
    let (a, mc) = (nf * cf, times(m, cm));
    let across = sum((c - a) / (c + a), over(minus(C(a, 0.0), mc), plus(C(a, 0.0), mc)));
    let (b, mf) = (nf * c, times(m, C(cf, 0.0)));
    let fm = times(C(nf, 0.0), cm);
    let along = sum((b - cf) / (b + cf), over(minus(mf, fm), plus(mf, fm)));
    0.5 * (across + along)
}

#[no_mangle]
pub extern "C" fn eval() {
    let (o, i, a) = (out(), into(), param(ROUGHNESS));
    let h = (o + i).unit();
    let c = o.dot(h);
    let (lo, li, d) = (ggx::hidden(a, o), ggx::hidden(a, i), ggx::facing(a, h));
    let shape = d / ((1.0 + lo + li) * 4.0 * o.z);
    for k in 0..4 { value(k, shape * film(c, kept(0), param(FILM), curve(N, k), curve(K, k), nm(k))); }
    density(d / ((1.0 + lo) * 4.0 * o.z));
}

#[no_mangle]
pub extern "C" fn sample() { let o = out(); go(ggx::mirror(o, ggx::sample(param(ROUGHNESS), o, random(0), random(1)))); }
