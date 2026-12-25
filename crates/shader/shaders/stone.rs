//! Cracked stone: eight layers of noise, one finer than the other, over a
//! pattern of cells with dark seams between them. Heavy on purpose: a pattern
//! as dear as people really write, to see what loops cost.
include!("render.rs");

params! { "\
size number 0.03 from 0.0001 to 100   how large the stones are, in metres
octaves number 8 from 1 to 12         layers of noise
seam number 0.06 from 0 to 0.5        how wide the seams are, as a share of a stone
rough number 0.5 from 0 to 1          how much the noise shows
light curve 0.55                      colour of the stone where it is light
dark curve 0.2                        and where it is dark
" }
const SIZE: i32 = 0; const OCTAVES: i32 = 1; const SEAM: i32 = 2; const ROUGH: i32 = 3; const LIGHT: i32 = 4; const DARK: i32 = 5;

/// Three random numbers from 0 to 1 for a cell.
fn scatter(x: i32, y: i32, z: i32) -> V3 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343) ^ (y as u32).wrapping_mul(0xd816_3841) ^ (z as u32).wrapping_mul(0xcb1a_b31f);
    let mut next = || { h ^= h >> 15; h = h.wrapping_mul(0x2c1b_3c6d); h ^= h >> 12; h = h.wrapping_mul(0x297a_2d39); (h >> 9) as f32 * (1.0 / 8_388_608.0) };
    v3(next(), next(), next())
}

/// How far the nearest cell's middle is, and the next one's, and a number of
/// the nearest cell's own.
fn cells(p: V3) -> (f32, f32, f32) {
    let (x, y, z) = (p.x.floor(), p.y.floor(), p.z.floor());
    let (mut near, mut next, mut own) = (9.0f32, 9.0f32, 0.0);
    for i in -1..2 { for j in -1..2 { for k in -1..2 {
        let r = scatter(x as i32 + i, y as i32 + j, z as i32 + k);
        let d = v3(x + i as f32 + r.x, y + j as f32 + r.y, z + k as f32 + r.z) - p;
        let d = d.dot(d);
        if d < near { next = near; near = d; own = r.x; } else if d < next { next = d; }
    } } }
    (near.sqrt(), next.sqrt(), own)
}

fn layers(p: V3) -> f32 {
    let (mut p, mut size, mut sum, mut i) = (p, 0.5, 0.0, 0.0);
    while i < param(OCTAVES) {
        sum += size * noise(p.x, p.y, p.z);
        p = v3(p.y * 2.02 + 3.1, p.z * 2.02 + 1.7, p.x * 2.02 + 5.3);
        size *= 0.5;
        i += 1.0;
    }
    sum
}

#[no_mangle]
pub extern "C" fn surface() {
    let p = place() * (1.0 / param(SIZE));
    let n = layers(p * 1.5);
    let bent = v3(p.x + 0.3 * n, p.y - 0.2 * n, p.z + 0.25 * n);
    let (near, next, own) = cells(bent);
    let edge = (next - near) / (param(SEAM) + 1e-6);
    let seam = if edge < 1.0 { edge * edge * (3.0 - 2.0 * edge) } else { 1.0 };
    let shade = 0.25 + 0.5 * own + param(ROUGH) * n;
    keep(0, if shade < 0.0 { 0.0 } else if shade > 1.0 { 1.0 } else { shade });
    keep(1, 0.12 + 0.88 * seam);
}

#[no_mangle]
pub extern "C" fn eval() {
    let c = into().z * (1.0 / PI) * kept(1);
    for k in 0..4 { value(k, c * (curve(DARK, k) + (curve(LIGHT, k) - curve(DARK, k)) * kept(0))); }
}
