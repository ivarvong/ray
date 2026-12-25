//! Clear air with the Sun in it, at any hour: blue at noon, red at sunset, the
//! purple of dusk and the Earth's own shadow rising in the east. Nothing is
//! painted: sunlight scatters once on air and haze, and ozone takes its share,
//! along every line of sight. Light that scatters more often is left out, so
//! the sky is a little darker than the real one, most of all after sunset.
include!("render.rs");

params! { "\
height number 4 from -12 to 90         the Sun's, in degrees above the horizon
towards number 0 from -360 to 360      where it is, in degrees from x towards y
haze number 1 from 0 to 20             dust and mist; 1 is a clear day, 5 a murky one
size number 1 from 0.2 to 40           how wide the Sun is, for softer shadows; its light stays the same
strength number 1 from 0 to 100        of all of it
" }
const HEIGHT: i32 = 0; const TOWARDS: i32 = 1; const HAZE: i32 = 2; const SIZE: i32 = 3; const STRENGTH: i32 = 4;

/// Metres: the Earth, the eye above it, where the air ends, and how fast air
/// and haze thin out.
const EARTH: f32 = 6_360_000.0; const EYE: f32 = 100.0; const TOP: f32 = 90_000.0; const AIR: f32 = 8_000.0; const MIST: f32 = 1_200.0;
/// The ozone layer, taken as thin.
const OZONE: f32 = 25_000.0;
const SUN: f32 = 0.004_65;
const STEPS: i32 = 48;

fn sun() -> V3 {
    let (h, a) = (param(HEIGHT) / 360.0, param(TOWARDS) / 360.0);
    v3(cos_turns(h) * cos_turns(a), cos_turns(h) * sin_turns(a), sin_turns(h))
}

/// How much there is from height `h` out along a line that rises at cosine `c`,
/// over what is straight above (after Schüler 2012). Huge where the Earth is in the way.
fn column(h: f32, c: f32, thins: f32) -> f32 {
    let x = (EARTH + h) / thins;
    let k = 1.253_314_1 * x.sqrt();
    let up = k / ((k - 1.0) * c.abs() + 1.0);
    if c >= 0.0 { return up; }
    // Down to where the line is lowest, and up again on the other side.
    let s = ((1.0 - c) * (1.0 + c)).max(0.0).sqrt();
    let low = x * (1.0 - s);
    if h - low * thins < 0.0 { return 1e9; }
    let far = 1.253_314_1 * (x * s).sqrt();
    2.0 * far * exp(if low < 60.0 { low } else { 60.0 }) - up
}
fn through_ozone(h: f32, c: f32) -> f32 {
    if h > OZONE { return if c >= 0.0 { 0.0 } else { 1.0 }; }
    let k = (EARTH + h) / (EARTH + OZONE);
    1.0 / (1.0 - k * k * (1.0 - c) * (1.0 + c)).max(1e-3).sqrt()
}

#[no_mangle]
pub extern "C" fn sky() {
    let mut d = way();
    // The ground is not part of it: from below comes what the horizon sends, dimmer.
    let dim = if d.z < 0.0 { 0.35 } else { 1.0 };
    if d.z < 0.002 { d = v3(d.x, d.y, 0.002).unit(); }
    let s = sun();
    let near = d.dot(s);
    // Air scatters evenly ahead and back, haze mostly ahead.
    let air = 3.0 / (16.0 * PI) * (1.0 + near * near);
    let g = 0.76;
    let t = 1.0 + g * g - 2.0 * g * near;
    let mist = 3.0 / (8.0 * PI) * (1.0 - g * g) / (2.0 + g * g) * (1.0 + near * near) / (t * t.sqrt());

    // What light of each colour loses in a metre at the ground.
    let mut a = [0.0f32; 4]; let mut m = [0.0f32; 4]; let mut o = [0.0f32; 4];
    for k in 0..4 {
        let r = 550.0 / nm(k);
        let r2 = r * r;
        a[k as usize] = 1.17e-5 * r2 * r2;
        m[k as usize] = 1.6e-5 * param(HAZE) * r;
        // Ozone's Chappuis band, all of the layer.
        let (x, y) = ((nm(k) - 602.0) * (1.0 / 62.0), (nm(k) - 560.0) * (1.0 / 40.0));
        o[k as usize] = 0.036 * exp(-0.5 * x * x) + 0.010 * exp(-0.5 * y * y);
    }
    let r0 = EARTH + EYE;
    let far = { let b = r0 * d.z; let c = (TOP - EYE) * (2.0 * EARTH + TOP + EYE); c / (b + (b * b + c).sqrt()) };
    let mut sum = [0.0f32; 4];
    let (mut da, mut dm) = (0.0f32, 0.0f32);
    let mut last = 0.0f32;
    for i in 0..STEPS {
        // Steps grow with distance, as air is densest here.
        let e = (i + 1) as f32 * (1.0 / STEPS as f32);
        let end = far * e * e * (0.15 + 0.85 * e);
        let (step, t) = (end - last, 0.5 * (end + last));
        last = end;
        let rise = t * (t + 2.0 * r0 * d.z);
        let r = (r0 * r0 + rise).sqrt();
        let h = EYE + rise / (r + r0);
        let c = (r0 * s.z + t * near) / r;
        let (na, nm_) = (exp(-h / AIR), exp(-h / MIST));
        da += 0.5 * na * step; dm += 0.5 * nm_ * step;
        // The Sun goes down behind the Earth gradually, as it has a width.
        let (ca, cm) = (column(h, c, AIR) * AIR * na, column(h, c, MIST) * MIST * nm_);
        if ca < 1e8 {
            let (co, seen) = (through_ozone(h, c), if h > OZONE { 1.0 } else { 0.0 });
            for k in 0..4 {
                let j = k as usize;
                let lost = a[j] * (da + ca) + m[j] * (dm + cm) * 1.1 + o[j] * (co + seen * 3.0);
                sum[j] += (a[j] * na * air + m[j] * nm_ * mist) * exp(-lost) * step;
            }
        }
        da += 0.5 * na * step; dm += 0.5 * nm_ * step;
    }
    // The Sun itself, darker towards its edge.
    let wide = SUN * param(SIZE);
    let off = v3(d.x - s.x, d.y - s.y, d.z - s.z);
    let q = off.dot(off) / (wide * wide);
    for k in 0..4 {
        let j = k as usize;
        let light = black(nm(k), 5772.0) * param(STRENGTH);
        let disc = if q < 1.0 && dim == 1.0 { exp(-(a[j] * da + m[j] * dm * 1.1 + o[j] * through_ozone(EYE, d.z))) * (0.4 + 0.6 * (1.0 - q).sqrt()) * 1.25 / (param(SIZE) * param(SIZE)) } else { 0.0 };
        shine(k, light * dim * (sum[j] * (PI * SUN * SUN) + disc));
    }
}

/// Where the Sun is, so that no ray has to find it by luck.
#[no_mangle]
pub extern "C" fn aim() { let s = sun(); if which() == 0.0 && s.z > 0.0 { go(s); radius(SUN * param(SIZE)); } }
