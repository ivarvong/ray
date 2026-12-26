//! Boot prints in snow, as a height. No crates, nothing but numbers, so it can stand beside any ground.
//!
//! `low(kind, left, salt, u, v)`: how much lower the snow is than before the step, in metres, less than 0
//! where it's pushed up. u runs ahead of the print's middle, v to the walker's left. It is 0 beyond REACH.
//! The boot is the astronaut's own: 33.6 cm long, 10 to 12.6 cm wide, bars 25 mm apart under the sole.
//! `salt` (any number) makes each print its own: another rim, other clods, other caved-in places.

/// Nothing changes farther than this from the middle of a print.
pub const REACH: f64 = 0.62;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    /// Set down and lifted straight: steep sides, the whole tread.
    Clean,
    /// A step in stride: deep at heel and toe, the front wall broken as the toe pushed off, snow thrown ahead.
    Stride,
    /// Its sides have slid in: wide and soft, the tread half buried.
    Caved,
    /// The boot slid and turned: a long shallow trough, heaps at its end, hardly any tread.
    Scuffed,
}
impl Kind {
    /// For step number n of a walk: mostly strides, with the others mixed in, never by a pattern one sees.
    pub fn of(n: usize) -> Kind {
        match hash(n as i64, 77, 5) {
            r if r < 0.55 => Kind::Stride,
            r if r < 0.72 => Kind::Clean,
            r if r < 0.90 => Kind::Caved,
            _ => Kind::Scuffed,
        }
    }
}

fn hash(a: i64, b: i64, c: i64) -> f64 {
    let mut h = (a as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (b as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
        ^ (c as u64).wrapping_mul(0x1656_67B1_9E37_79F9);
    h = (h ^ (h >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^= h >> 31;
    (h >> 11) as f64 / (1u64 << 53) as f64
}
fn ease(lo: f64, hi: f64, x: f64) -> f64 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
fn mix(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}
/// Smooth chance, -1 to 1, features about 1 across.
fn noise(x: f64, y: f64, k: i64) -> f64 {
    let (i, j) = (x.floor(), y.floor());
    let (a, b) = (ease(0.0, 1.0, x - i), ease(0.0, 1.0, y - j));
    let (i, j) = (i as i64, j as i64);
    let h = |p: i64, q: i64| hash(i + p, j + q, k);
    mix(mix(h(0, 0), h(1, 0), a), mix(h(0, 1), h(1, 1), a), b) * 2.0 - 1.0
}
/// Clods: heaps with flat broken tops, `size` across at most, where `thick` (0 to 1) says how many there are.
fn clods(x: f64, y: f64, size: f64, k: i64, thick: f64) -> f64 {
    let (gx, gy) = (x / size, y / size);
    let (i, j) = (gx.floor() as i64, gy.floor() as i64);
    let mut z = 0.0f64;
    for q in -1..=1 {
        for p in -1..=1 {
            let (a, b) = (i + p, j + q);
            if hash(a, b, k) > thick {
                continue;
            }
            let (cx, cy) = (a as f64 + hash(a, b, k + 1), b as f64 + hash(a, b, k + 2));
            let r = 0.09 + 0.50 * hash(a, b, k + 3).powi(4);
            let (s, c) = (6.283 * hash(a, b, k + 4)).sin_cos();
            let (dx, dy) = (gx - cx, gy - cy);
            let (e, f) = (dx * c + dy * s, dy * c - dx * s);
            // Between a ball and a block, and tilted.
            let d = (e.abs().powi(3) + (f * 1.35).abs().powi(3)).cbrt() / r;
            if d >= 1.0 {
                continue;
            }
            z = z.max(size * r * (0.95 * (1.0 - d.powi(4)).sqrt() + 0.45 * e / r * (1.0 - d)));
        }
    }
    z
}
/// How far outside the sole, less than 0 within; w goes to the walker's outer side.
fn sole(u: f64, w: f64) -> f64 {
    // The middle line bends inwards at the toe as a foot does; waist narrower than ball and heel.
    let c = -0.010 * ease(-0.02, 0.168, u) + 0.004 * ease(-0.05, 0.02, u) * ease(0.09, 0.02, u);
    let half = 0.050 + 0.013 * ease(-0.05, 0.055, u)
        - 0.009 * ease(-0.10, -0.05, u) * ease(0.02, -0.04, u);
    let r = half.min(0.052);
    let end = 0.168 - r;
    let e = (u.abs() - end).max(0.0);
    e.hypot(((w - c).abs() - (half - r)).max(0.0)) - r
}

pub fn low(kind: Kind, left: bool, salt: f64, u: f64, v: f64) -> f64 {
    let far = u.hypot(v);
    if far >= REACH {
        return 0.0;
    }
    let k = (salt * 1013.0) as i64 * 64;
    let one = |n: i64| hash(k, n, 9);
    let w = if left { v } else { -v };
    let (x, y) = (u + 31.0 * one(1), w + 31.0 * one(2));
    // Where the sole went. A scuffed one is swept along and turned a little.
    let swept = |t: f64| {
        let (s, c) = (0.34 * t).sin_cos();
        let (a, b) = (u - 0.15 * t, w - 0.035 * t);
        sole(a * c + b * s, b * c - a * s)
    };
    let wob = 0.009 * noise(x * 13.0, y * 13.0, k + 3) + 0.0025 * noise(x * 45.0, y * 45.0, k + 4);
    let d = if kind == Kind::Scuffed {
        (0..=6).map(|i| swept(i as f64 / 6.0)).fold(9.0, f64::min)
    } else {
        sole(u, w)
    } + wob;
    // Depth by place under the foot, 8 to 12 cm in all.
    let deep = mix(0.088, 0.112, one(5));
    let floor = match kind {
        Kind::Clean => deep + 0.006 * (-u / 0.168) - 0.004 * w / 0.06,
        Kind::Stride => {
            deep + 0.020 * ease(0.03, 0.15, u) + 0.010 * ease(-0.06, -0.15, u)
                - 0.010
                - 0.006 * w / 0.06
        }
        Kind::Caved => deep - 0.012 + 0.006 * noise(x * 9.0, y * 9.0, k + 6),
        Kind::Scuffed => {
            0.62 * deep + 0.030 * ease(0.10, 0.25, u) + 0.008 * noise(x * 7.0, y * 25.0, k + 6)
        }
    };
    // Sides: how far out the mouth lies, and how it bends into the snow about it.
    let cave = 0.5 + 0.5 * noise(x * 6.0, y * 6.0, k + 7);
    let mouth = match kind {
        Kind::Clean => 0.020 + 0.035 * cave.powi(2),
        Kind::Stride => 0.026 + 0.060 * cave.powi(2) + 0.050 * ease(0.08, 0.19, u),
        Kind::Caved => 0.050 + 0.075 * cave.powi(2),
        Kind::Scuffed => 0.035 + 0.055 * cave,
    };
    let t = ((d + 0.004) / mouth).clamp(0.0, 1.0);
    // Steep below, rounded at the lip; a caved side is a slope of loose snow with a scar above it.
    let wall = if kind == Kind::Caved || kind == Kind::Scuffed {
        0.55 * (1.0 - t) + 0.45 * ease(1.0, 0.35, t)
    } else {
        mix(1.0 - ease(0.0, 1.0, t).powf(0.8), 1.0 - t, 0.5)
    };
    let mut low = floor * wall;
    // The tread: bars across, a rim of plain sole, heel and ball apart. Snow stands up between the bars.
    let sharp = match kind {
        Kind::Clean => 1.0,
        Kind::Stride => 0.8,
        Kind::Caved => 0.35,
        Kind::Scuffed => 0.0,
    };
    if sharp > 0.0 {
        let p = (u * 40.0 + 0.10 * (w / 0.06).powi(2)).rem_euclid(1.0);
        let bar = ease(0.16, 0.30, p) * ease(0.84, 0.70, p);
        let inside = ease(-0.006, -0.012, d);
        let waist = 1.0 - 0.9 * ease(-0.058, -0.050, u) * ease(-0.012, -0.020, u);
        let worn = ease(-0.5, 0.25, noise(x * 11.0, y * 11.0, k + 8) + 0.9 * sharp - 0.4);
        low -= 0.012 * sharp * worn * bar * inside * waist;
    }
    // Lumps that fell back in.
    let fallen = match kind {
        Kind::Clean => 0.05,
        Kind::Stride => 0.14,
        Kind::Caved => 0.38,
        Kind::Scuffed => 0.30,
    };
    if d < mouth {
        low -= 0.8 * clods(x, y, 0.045, k + 10, fallen) * ease(mouth, 0.0, d);
    }
    // Snow pushed up round it: most at the outer side and ahead, broken into plates and lumps, open in places.
    let e = d - mouth;
    if e > -0.03 {
        let ahead = ease(-0.05, 0.20, u);
        let (much, wide) = match kind {
            Kind::Clean => (0.014, 0.060),
            Kind::Stride => (0.016 + 0.010 * ahead, 0.065 + 0.03 * ahead),
            Kind::Caved => (0.012, 0.070),
            Kind::Scuffed => (0.012 + 0.028 * ease(0.12, 0.30, u), 0.075),
        };
        let lumpy = (0.62
            + 1.5 * noise(x * 5.5, y * 5.5, k + 20)
            + 0.35 * noise(x * 24.0, y * 24.0, k + 21)
            + 0.2 * (w / 0.06).clamp(-1.0, 1.0))
        .max(0.05)
        .min(2.0);
        let q = (e - 0.012) / if e < 0.012 { 0.022 } else { wide };
        let rim = much * lumpy * (-q * q).exp();
        let near = (-(e / (wide * 1.6)).powi(2)).exp()
            * ease(
                -0.15,
                0.55,
                noise(x * 5.0, y * 5.0, k + 23) + 0.5 * noise(x * 12.0, y * 12.0, k + 24),
            );
        let size = if kind == Kind::Scuffed || kind == Kind::Stride { 0.075 } else { 0.055 };
        let stones = 0.42
            * clods(x, y, size, k + 30, 0.45 * near).max(clods(
                x + 7.0,
                y,
                0.030,
                k + 36,
                0.9 * near,
            ));
        low -= (rim + stones) * ease(-0.03, 0.0, e);
    }
    // Thrown ahead by the toe: a thin fan, coarse near, fine far.
    if kind == Kind::Stride || kind == Kind::Scuffed {
        let a = (w + 0.01).atan2(u - 0.08);
        let fan = ease(0.75, 0.2, a.abs()) * ease(0.16, 0.24, u) * ease(0.56, 0.26, far);
        if fan > 0.0 {
            low -=
                0.55 * clods(x, y, 0.050, k + 40, 0.30 * fan * fan).max(clods(
                    x,
                    y + 5.0,
                    0.024,
                    k + 46,
                    0.45 * fan,
                )) + 0.006 * fan * (0.6 + noise(x * 12.0, y * 12.0, k + 47));
        }
        // The furrow the toe drew as it left.
        if kind == Kind::Stride {
            let f = ease(0.13, 0.19, u) * ease(0.36, 0.20, u);
            low = low.max(0.045 * f * (-((w + 0.008) / 0.034).powi(2)).exp() + low * (1.0 - f));
        }
    }
    low * ease(REACH, REACH - 0.10, far)
}
