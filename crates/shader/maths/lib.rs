//! What a chip lacks and shaders want, in 32-bit floats, the same bits
//! everywhere. This is a shader file like any other: it has no way in that a
//! stranger's lacks. Polynomials are from Cephes (S. Moshier).
#[inline(always)] fn lesser(a: f32, b: f32) -> f32 { if a < b { a } else { b } }
#[inline(always)] fn greater(a: f32, b: f32) -> f32 { if a > b { a } else { b } }

const TAU: f32 = 6.283_185_5;
fn poly(x: f32, c: &[f32]) -> f32 { let mut a = c[0]; let mut i = 1; while i < c.len() { a = a * x + c[i]; i += 1; } a }

/// Sine and cosine of `t` whole turns, for any `t`.
#[inline(always)]
fn circle(t: f32) -> (f32, f32) {
    let t = t - f32::floor(t);
    let q = f32::floor(t * 4.0 + 0.5);
    // Exact: t and q/4 share their leading bits.
    let x = (t - q * 0.25) * TAU;
    let z = x * x;
    let s = x + x * z * poly(z, &[-1.951_529_6e-4, 8.332_161e-3, -1.666_665_5e-1]);
    let c = 1.0 - 0.5 * z + z * z * poly(z, &[2.443_315_7e-5, -1.388_731_6e-3, 4.166_664_6e-2]);
    let n = q as u32 & 3;
    let (a, b) = if n & 1 == 1 { (c, s) } else { (s, c) };
    (if n >= 2 { -a } else { a }, if n == 1 || n == 2 { -b } else { b })
}
#[no_mangle] pub extern "C" fn sin_turns(t: f32) -> f32 { circle(t).0 }
#[no_mangle] pub extern "C" fn cos_turns(t: f32) -> f32 { circle(t).1 }
#[no_mangle] pub extern "C" fn sin(x: f32) -> f32 { circle(x * (1.0 / TAU)).0 }
#[no_mangle] pub extern "C" fn cos(x: f32) -> f32 { circle(x * (1.0 / TAU)).1 }

/// The direction of (x, y) in whole turns from the x axis towards y: 0 up to
/// but not 1; 0 for no direction at all.
#[no_mangle] pub extern "C" fn turns_of(x: f32, y: f32) -> f32 {
    let (a, b) = (f32::abs(x), f32::abs(y));
    let t = lesser(a, b) / greater(greater(a, b), f32::MIN_POSITIVE);
    let steep = t > 0.414_213_56;
    let r = if steep { (t - 1.0) / (t + 1.0) } else { t };
    let z = r * r;
    let angle = (r + r * z * poly(z, &[8.053_745e-2, -1.387_768_6e-1, 1.997_771_1e-1, -3.333_295e-1])) * (1.0 / TAU) + if steep { 0.125 } else { 0.0 };
    let angle = if b > a { 0.25 - angle } else { angle };
    let angle = if x < 0.0 { 0.5 - angle } else { angle };
    let angle = if y < 0.0 { 1.0 - angle } else { angle };
    if angle < 1.0 { angle } else { 0.0 }
}

fn two_to(n: f32) -> f32 { f32::from_bits(((n + 127.0) as u32) << 23) }
/// e^x. Zero below -87.3; stops growing at 88.
#[no_mangle] pub extern "C" fn exp(x: f32) -> f32 {
    let y = greater(lesser(x, 88.0), -88.0);
    let n = f32::floor(y * core::f32::consts::LOG2_E + 0.5);
    let r = (y - n * 0.693_359_4) + n * 2.121_944_4e-4;
    let e = r * r * poly(r, &[1.987_569_1e-4, 1.398_2e-3, 8.333_452e-3, 4.166_579_6e-2, 1.666_666_5e-1, 0.5]) + r + 1.0;
    let half = f32::floor(n * 0.5);
    if x < -87.3 { 0.0 } else { e * two_to(half) * two_to(n - half) }
}
/// Natural logarithm; -87.3 at 0 and below, so that it stays a number.
#[no_mangle] pub extern "C" fn ln(x: f32) -> f32 {
    let safe = if x > f32::MIN_POSITIVE { x } else { f32::MIN_POSITIVE };
    // x = m·2^e with m from √½ to √2.
    let i = safe.to_bits().wrapping_add(0x3F80_0000 - 0x3F35_04F3);
    let e = (i >> 23) as f32 - 127.0;
    let m = f32::from_bits((i & 0x007F_FFFF) + 0x3F35_04F3) - 1.0;
    let z = m * m;
    let p = poly(m, &[7.037_683_6e-2, -1.151_461e-1, 1.167_699_9e-1, -1.242_014_1e-1, 1.424_932_3e-1, -1.666_805_8e-1, 2.000_071_5e-1, -2.499_999_4e-1, 3.333_333e-1]);
    let y = m * z * p - e * 2.121_944_4e-4 - 0.5 * z;
    m + y + e * 0.693_359_4
}
/// x to the power y, for x from 0 up.
#[no_mangle] pub extern "C" fn pow(x: f32, y: f32) -> f32 { if x > 0.0 { exp(y * ln(x)) } else if y > 0.0 { 0.0 } else { 1.0 } }

fn mix(x: u32) -> u32 { let x = (x ^ (x >> 16)).wrapping_mul(0x85EB_CA6B); let x = (x ^ (x >> 13)).wrapping_mul(0xC2B2_AE35); x ^ (x >> 16) }
#[inline(always)]
fn corner(i: i32, j: i32, k: i32) -> f32 { (mix((i as u32).wrapping_mul(0x9E37_79B1) ^ (j as u32).wrapping_mul(0x85EB_CA77) ^ (k as u32).wrapping_mul(0xC2B2_AE3D)) >> 8) as i32 as f32 * (2.0 / 16_777_216.0) - 1.0 }
/// Smooth noise, one bump a unit, from -1 to 1.
#[no_mangle] pub extern "C" fn noise(x: f32, y: f32, z: f32) -> f32 {
    // Far out, where floats have no fractions left, it is flat.
    let keep = |v: f32| greater(lesser(v, 8_388_608.0), -8_388_608.0);
    let (x, y, z) = (keep(x), keep(y), keep(z));
    let (a, b, c) = (f32::floor(x), f32::floor(y), f32::floor(z));
    let ease = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (s, t, u) = (ease(x - a), ease(y - b), ease(z - c));
    let cell = |v: f32| unsafe { v.to_int_unchecked::<i32>() };
    let (i, j, k) = (cell(a), cell(b), cell(c));
    let edge = |j: i32, k: i32| { let (p, q) = (corner(i, j, k), corner(i.wrapping_add(1), j, k)); p + (q - p) * s };
    let face = |k: i32| { let (p, q) = (edge(j, k), edge(j.wrapping_add(1), k)); p + (q - p) * t };
    let (p, q) = (face(k), face(k.wrapping_add(1)));
    p + (q - p) * u
}

/// Share of light a clear face reflects; `eta` is the index beyond it over the
/// one on this side, `c` the cosine to it.
#[no_mangle] pub extern "C" fn fresnel(c: f32, eta: f32) -> f32 {
    let c = greater(lesser(c, 1.0), 0.0);
    let c2t = 1.0 - (1.0 - c) * (1.0 + c) / (eta * eta);
    let ct = f32::sqrt(greater(c2t, 0.0));
    let (s, p) = ((c - eta * ct) / (c + eta * ct), (eta * c - ct) / (eta * c + ct));
    if c2t <= 0.0 { 1.0 } else { 0.5 * (s * s + p * p) }
}
/// Share of light a metal of index n + ik reflects (Born & Wolf §14.2).
#[no_mangle] pub extern "C" fn fresnel_metal(c: f32, n: f32, k: f32) -> f32 {
    let c = greater(lesser(c, 1.0), 0.0);
    let (c2, s2) = (c * c, (1.0 - c) * (1.0 + c));
    let t = n * n - k * k - s2;
    let nk = 2.0 * n * k;
    let r = f32::sqrt(t * t + nk * nk);
    let a = f32::sqrt(greater(0.5 * (r + t), 0.0));
    let x = 2.0 * a * c;
    let rs = (r + c2 - x) / (r + c2 + x);
    let (q, y) = (c2 * r + s2 * s2, x * s2);
    0.5 * rs * (1.0 + (q - y) / (q + y))
}
#[no_mangle] pub extern "C" fn min(a: f32, b: f32) -> f32 { if a < b { a } else { b } }
#[no_mangle] pub extern "C" fn max(a: f32, b: f32) -> f32 { if a > b { a } else { b } }
#[no_mangle] pub extern "C" fn clamp(x: f32, low: f32, high: f32) -> f32 { let y = if x > low { x } else { low }; if y < high { y } else { high } }
#[no_mangle] pub extern "C" fn round(x: f32) -> f32 { if x < 0.0 { f32::ceil(x - 0.5) } else { f32::floor(x + 0.5) } }
#[no_mangle] pub extern "C" fn copysign(x: f32, s: f32) -> f32 { f32::copysign(x, s) }
