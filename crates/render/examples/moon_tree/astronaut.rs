//! Someone in a white suit who looks up at the tree, and the prints that lead there.
//! All of it is a few solids, blended, and meshed by surface nets.
use super::kit::*;
use spectra::{vec3, Vec3};
use std::f64::consts::{PI, TAU};
use std::path::Path;

/// How tall the figure is. The tree, 1.4 tall, is then one of more than 6 metres.
pub const HEIGHT: f64 = 0.42;
/// Where it stands. It faces the tree, at the origin.
pub const AT: [f64; 2] = [1.36, -0.35];
/// Below, all is in metres of a suit this tall, x to its right, y ahead, z up.
const TALL: f64 = 1.90;
const ONE: f64 = HEIGHT / TALL;
/// How deep the boots sink.
const SUNK: f64 = 0.23;

/// Which way it faces: a little off the tree, as one who has just come to a stop.
fn ahead() -> (f64, f64) {
    let a = (-AT[1]).atan2(-AT[0]) - 0.10;
    (a.cos(), a.sin())
}

fn cup(a: f64, b: f64, k: f64) -> f64 {
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}
fn cap(a: f64, b: f64, k: f64) -> f64 {
    -cup(-a, -b, k)
}
fn long(p: Vec3) -> f64 {
    p.length()
}
/// A limb from a to b, thick ra and rb: how far off, how far along, 0 to 1.
fn limb(p: Vec3, a: Vec3, b: Vec3, ra: f64, rb: f64) -> (f64, f64) {
    let (d, q) = (b - a, p - a);
    let t = (q.dot(d) / d.dot(d)).clamp(0.0, 1.0);
    (long(q - d * t) - mix(ra, rb, t), t)
}
fn slab(p: Vec3, at: Vec3, half: Vec3, r: f64) -> f64 {
    let q = p - at;
    let (x, y, z) = (q.x.abs() - half.x + r, q.y.abs() - half.y + r, q.z.abs() - half.z + r);
    long(vec3(x.max(0.0), y.max(0.0), z.max(0.0))) + x.max(y).max(z).min(0.0) - r
}
/// Turned about x: forward for a > 0.
fn lean(p: Vec3, at: Vec3, a: f64) -> Vec3 {
    let (s, c) = a.sin_cos();
    let q = p - at;
    at + vec3(q.x, q.y * c - q.z * s, q.y * s + q.z * c)
}

const NECK: Vec3 = vec3(0.0, -0.01, 1.545);
const HEAD: Vec3 = vec3(0.0, 0.015, 1.725);
/// How far back the head is laid.
const LOOKS_UP: f64 = 0.42;

/// The joints of a side, -1 left or 1 right: hip, knee, ankle, shoulder, elbow, wrist, hand.
fn joints(s: f64) -> [Vec3; 7] {
    if s < 0.0 {
        // The leg it rests on.
        [
            vec3(-0.105, 0.0, 0.93),
            vec3(-0.150, 0.02, 0.51),
            vec3(-0.165, -0.04, 0.13),
            vec3(-0.225, -0.01, 1.43),
            vec3(-0.405, -0.06, 1.17),
            vec3(-0.435, 0.065, 0.925),
            vec3(-0.42, 0.11, 0.81),
        ]
    } else {
        [
            vec3(0.105, 0.0, 0.92),
            vec3(0.190, 0.085, 0.52),
            vec3(0.235, 0.03, 0.13),
            vec3(0.225, -0.01, 1.425),
            vec3(0.40, -0.085, 1.17),
            vec3(0.455, 0.035, 0.925),
            vec3(0.45, 0.08, 0.805),
        ]
    }
}

/// Folds of thick cloth round a joint: rings that waver, strongest at `mid`.
fn folds(p: Vec3, t: f64, mid: f64, wide: f64, rings: f64, k: f64) -> f64 {
    let much = (-((t - mid) / wide).powi(2)).exp();
    let bend = 1.1 * noise(p.x * 11.0 + k, p.y * 11.0, p.z * 5.0);
    let q = (t * rings + bend).fract().abs();
    // Full between, sharp in the crease.
    much * ((PI * q).sin().abs().powf(0.6) - 0.6)
}

fn suit(p: Vec3) -> f64 {
    let mut d = 1e9f64;
    for s in [-1.0, 1.0] {
        let [hip, knee, ankle, shoulder, elbow, wrist, hand] = joints(s);
        let (a, t) = limb(p, hip, knee, 0.143, 0.122);
        let a = a
            - 0.019 * folds(p, t, 0.98, 0.28, 7.0, s)
            - 0.012 * folds(p, t, 0.05, 0.30, 6.0, s + 4.0);
        let (b, t) = limb(p, knee, ankle, 0.123, 0.112);
        let b = b
            - 0.018 * folds(p, t, 0.05, 0.25, 7.0, s + 9.0)
            - 0.018 * folds(p, t, 0.92, 0.25, 7.0, s + 2.0);
        let leg = cup(a, b, 0.05);
        d = cup(d, leg, if d > 1e8 { 0.001 } else { 0.035 });
        let (a, t) = limb(p, shoulder, elbow, 0.112, 0.094);
        let a = a
            - 0.016 * folds(p, t, 0.97, 0.30, 6.0, s + 21.0)
            - 0.012 * folds(p, t, 0.15, 0.2, 7.0, s + 24.0);
        let (b, t) = limb(p, elbow, wrist, 0.095, 0.070);
        let b = b - 0.016 * folds(p, t, 0.03, 0.30, 6.0, s + 31.0);
        let arm = cup(a, b, 0.045);
        // The hand, half closed: palm, fingers, thumb.
        let (palm, _) = limb(p, wrist, hand, 0.047, 0.050);
        let (fingers, _) = limb(p, hand, hand + vec3(-0.018 * s, 0.045, -0.075), 0.046, 0.032);
        let (thumb, _) =
            limb(p, mix3(wrist, hand, 0.5), hand + vec3(-0.045 * s, 0.05, -0.012), 0.026, 0.020);
        let glove = cup(cup(palm, fingers, 0.03), thumb, 0.022);
        let arm = cup(arm, glove, 0.012);
        ARM.with(|a| a.set(a.get().min(arm)));
    }
    let arms = ARM.with(|a| a.replace(1e9));
    // Trunk: hips, waist and the hard shell above it.
    let hips = slab(p, vec3(0.0, 0.0, 0.985), vec3(0.205, 0.15, 0.135), 0.11);
    let waist = slab(p, vec3(0.0, 0.0, 1.10), vec3(0.185, 0.14, 0.10), 0.10);
    let round = p.y.atan2(p.x) / TAU;
    let waist = waist - 0.018 * folds(p, (p.z - 1.0) / 0.2, 0.5, 0.45, 5.0, round.floor() + 3.0);
    let shell = slab(p, vec3(0.0, 0.0, 1.335), vec3(0.235, 0.165, 0.20), 0.125);
    d = cup(d, hips, 0.07);
    d = cup(d, waist, 0.05);
    d = cup(d, shell, 0.04);
    d = cup(d, arms, 0.03);
    // Slack cloth all over: soft bulges, and creases sharper than they are.
    let q = p + vec3(0.03, 0.03, 0.02) * noise(p.x * 6.0, p.y * 6.0, p.z * 6.0);
    let crease = |f: f64, k: f64| {
        (1.0 - 2.2 * noise(q.x * f + k, q.y * f, q.z * f * 1.7).abs()).max(0.0).powi(2)
    };
    d - 0.007 * rough(p.x * 9.0, p.y * 9.0, p.z * 6.0, 2)
        + 0.0075 * crease(7.0, 3.0)
        + 0.0040 * crease(15.0, 8.0)
}
thread_local! { static ARM: std::cell::Cell<f64> = const { std::cell::Cell::new(1e9) }; }
fn mix3(a: Vec3, b: Vec3, t: f64) -> Vec3 {
    a * (1.0 - t) + b * t
}

fn boots(p: Vec3) -> f64 {
    let mut d = 1e9f64;
    for (s, turn) in [(-1.0, 0.10), (1.0, -0.22f64)] {
        let ankle = joints(s)[2];
        let (sn, c) = turn.sin_cos();
        let q = p - vec3(ankle.x, ankle.y, 0.0);
        let q = vec3(q.x * c + q.y * sn, q.y * c - q.x * sn, q.z);
        let foot = slab(q, vec3(0.0, 0.05, 0.08), vec3(0.088, 0.19, 0.08), 0.065);
        let (shaft, _) = limb(q, vec3(0.0, 0.0, 0.09), vec3(0.0, 0.0, 0.235), 0.108, 0.121);
        d = d.min(cup(foot, cap(shaft, q.z - 0.255, 0.02), 0.05));
    }
    d
}
/// Rings on the arm joints, the neck and the waist, of metal and hard plastic.
fn rings(p: Vec3) -> f64 {
    let ring = |c: Vec3, way: Vec3, r: f64, high: f64, thick: f64| {
        let q = p - c;
        let h = q.dot(way);
        let out = long(q - way * h) - r;
        let (a, b) = (out.abs() - thick + 0.005, h.abs() - high + 0.005);
        a.max(b).min(0.0) + a.max(0.0).hypot(b.max(0.0)) - 0.005
    };
    let mut d = ring(NECK, vec3(0.0, -0.10, 0.995), 0.148, 0.020, 0.016);
    for s in [-1.0, 1.0] {
        let j = joints(s);
        d = d.min(ring(mix3(j[4], j[5], 0.96), (j[5] - j[4]).normalized(), 0.066, 0.014, 0.010));
    }
    d
}
/// Two gray and one red band, worn where they can be told apart from far off.
fn bands(p: Vec3) -> f64 {
    let j = joints(1.0);
    let mut d = 1e9f64;
    for s in [-1.0, 1.0] {
        let j = joints(s);
        let (a, t) = limb(p, j[3], j[4], 0.112, 0.094);
        let l = long(j[4] - j[3]);
        d = d.min(cap(a - 0.0095, ((t - 0.52) * l).abs() - 0.017, 0.008));
    }
    let (a, t) = limb(p, j[0], j[1], 0.143, 0.122);
    d.min(cap(a - 0.0095, ((t - 0.55) * long(j[1] - j[0])).abs() - 0.017, 0.008))
}
fn helmet(p: Vec3) -> f64 {
    let q = lean(p, HEAD, -LOOKS_UP);
    let e = q - HEAD;
    // Longer to the back than wide.
    let ball = (long(vec3(e.x / 0.158, (e.y + 0.008) / 0.176, e.z / 0.172)) - 1.0) * 0.155;
    // Its shade over the brow and the sides of the visor.
    let brim =
        (long(vec3(e.x / 0.172, (e.y + 0.012) / 0.182, (e.z - 0.012) / 0.182)) - 1.0) * 0.165;
    let brim = cap(brim, e.y - 0.075 - 0.10 * e.z, 0.012);
    let brim = cap(brim, -e.z - 0.02 - 0.5 * (e.y + 0.05).max(0.0), 0.012);
    let front = 0.055 - e.y;
    cup(cap(ball, -front, 0.008), brim, 0.012)
}
fn visor(p: Vec3) -> f64 {
    let q = lean(p, HEAD, -LOOKS_UP);
    let e = q - HEAD;
    (long(vec3(e.x / 0.150, (e.y + 0.002) / 0.178, e.z / 0.155)) - 1.0) * 0.15
}
/// The pack on its back: air, water, cold.
fn pack(p: Vec3) -> f64 {
    let c = vec3(0.0, -0.275, 1.265);
    // Narrower at the bottom.
    let q = vec3(p.x / mix(0.88, 1.0, ease(0.92, 1.25, p.z)), p.y, p.z);
    let main = slab(q, c, vec3(0.205, 0.125, 0.325), 0.055);
    let top = slab(q, vec3(0.0, -0.262, 1.575), vec3(0.165, 0.10, 0.075), 0.05);
    let mut d = cup(main, top, 0.025);
    // Seams: a lid on the back, and one across.
    let back = slab(q, vec3(0.0, -0.40, 1.27), vec3(0.150, 0.02, 0.225), 0.018);
    d = cup(d, back - 0.004, 0.010);
    let seam = (q.z - 1.500).abs() - 0.0045;
    d = d.max(-(seam.max(-d - 0.012)));
    // Slack in its cover.
    d - 0.0045 * rough(p.x * 13.0, p.y * 13.0, p.z * 11.0, 3)
        + 0.003 * (1.0 - 2.2 * noise(p.x * 9.0, p.y * 9.0, p.z * 15.0).abs()).max(0.0).powi(2)
}
/// Small hard things on the pack: a rail to lift it by, feet, two hoses, a lamp.
fn fittings(p: Vec3) -> f64 {
    let mut d = 1e9f64;
    for s in [-1.0, 1.0] {
        d = d.min(
            limb(p, vec3(0.085 * s, -0.27, 1.63), vec3(0.085 * s, -0.27, 1.695), 0.010, 0.010).0,
        );
        // Hoses from its side to the chest.
        let at = |t: f64| {
            vec3(s * (0.195 + 0.055 * (PI * t).sin()), mix(-0.20, 0.14, t), 1.14 + 0.075 * t)
        };
        for i in 0..9 {
            d = d.min(limb(p, at(i as f64 / 9.0), at((i + 1) as f64 / 9.0), 0.016, 0.016).0);
        }
    }
    d = d.min(limb(p, vec3(-0.085, -0.27, 1.695), vec3(0.085, -0.27, 1.695), 0.010, 0.010).0);
    d.min(slab(p, vec3(0.0, -0.418, 1.10), vec3(0.055, 0.016, 0.028), 0.008))
}

/// The surface where f is 0, in cells `h` wide: one place in each cell it runs through.
fn net(f: &(dyn Fn(Vec3) -> f64 + Sync), lo: Vec3, hi: Vec3, h: f64) -> Mesh {
    let n = |a: f64, b: f64| ((b - a) / h).ceil() as usize + 1;
    let (nx, ny, nz) = (n(lo.x, hi.x), n(lo.y, hi.y), n(lo.z, hi.z));
    let at = |x: usize, y: usize, z: usize| lo + vec3(x as f64, y as f64, z as f64) * h;
    let cores = std::thread::available_parallelism().map_or(4, |c| c.get());
    let mut v = vec![0f32; nx * ny * nz];
    let deep = nz.div_ceil(cores);
    std::thread::scope(|s| {
        for (c, part) in v.chunks_mut(deep * nx * ny).enumerate() {
            s.spawn(move || {
                for (i, o) in part.iter_mut().enumerate() {
                    let i = i + c * deep * nx * ny;
                    *o = f(at(i % nx, i / nx % ny, i / nx / ny)) as f32;
                }
            });
        }
    });
    let g = |x: usize, y: usize, z: usize| v[(z * ny + y) * nx + x] as f64;
    let mut m = Mesh::default();
    let mut id = vec![u32::MAX; nx * ny * nz];
    for z in 0..nz - 1 {
        for y in 0..ny - 1 {
            for x in 0..nx - 1 {
                let (mut sum, mut many) = (vec3(0.0, 0.0, 0.0), 0.0);
                for (a, b) in [
                    (0, 1),
                    (2, 3),
                    (4, 5),
                    (6, 7),
                    (0, 2),
                    (1, 3),
                    (4, 6),
                    (5, 7),
                    (0, 4),
                    (1, 5),
                    (2, 6),
                    (3, 7),
                ] {
                    let c = |i: usize| (x + (i & 1), y + (i >> 1 & 1), z + (i >> 2));
                    let ((x0, y0, z0), (x1, y1, z1)) = (c(a), c(b));
                    let (p, q) = (g(x0, y0, z0), g(x1, y1, z1));
                    if (p < 0.0) != (q < 0.0) {
                        sum = sum + mix3(at(x0, y0, z0), at(x1, y1, z1), p / (p - q));
                        many += 1.0;
                    }
                }
                if many > 0.0 {
                    let p = sum * (1.0 / many);
                    let e = 0.6 * h;
                    let d = |a: Vec3| f(p + a * e) - f(p - a * e);
                    let n = vec3(
                        d(vec3(1.0, 0.0, 0.0)),
                        d(vec3(0.0, 1.0, 0.0)),
                        d(vec3(0.0, 0.0, 1.0)),
                    );
                    id[(z * ny + y) * nx + x] = m.point(p, n.normalized());
                }
            }
        }
    }
    let cell = |x: usize, y: usize, z: usize| id[(z * ny + y) * nx + x];
    for z in 1..nz - 1 {
        for y in 1..ny - 1 {
            for x in 1..nx - 1 {
                let a = g(x, y, z) < 0.0;
                let four = [
                    (
                        g(x + 1, y, z) < 0.0,
                        [
                            cell(x, y - 1, z - 1),
                            cell(x, y, z - 1),
                            cell(x, y, z),
                            cell(x, y - 1, z),
                        ],
                    ),
                    (
                        g(x, y + 1, z) < 0.0,
                        [
                            cell(x - 1, y, z - 1),
                            cell(x - 1, y, z),
                            cell(x, y, z),
                            cell(x, y, z - 1),
                        ],
                    ),
                    (
                        g(x, y, z + 1) < 0.0,
                        [
                            cell(x - 1, y - 1, z),
                            cell(x, y - 1, z),
                            cell(x, y, z),
                            cell(x - 1, y, z),
                        ],
                    ),
                ];
                for (b, [i, j, k, l]) in four {
                    if a != b {
                        let (j, l) = if a { (j, l) } else { (l, j) };
                        m.t.push([i, j, k]);
                        m.t.push([i, k, l]);
                    }
                }
            }
        }
    }
    m
}

/// The way that was walked, `s` metres before the end: where, and which way it leads.
fn way(s: f64) -> ([f64; 2], [f64; 2]) {
    let (ax, ay) = ahead();
    let bend = 0.055;
    // Straight at the end, then ever more to the right.
    let (u, v) = (-s + 0.0010 * s * s * s, bend * s * s);
    let (du, dv) = (1.0 - 0.0030 * s * s, -2.0 * bend * s);
    let l = du.hypot(dv);
    let (x, y) = (ax * u + ay * v, ay * u - ax * v);
    ([AT[0] + x * ONE, AT[1] + y * ONE], [(ax * du + ay * dv) / l, (ay * du - ax * dv) / l])
}
/// How much lower the powder is for having been walked on; less than 0 where it was
/// pushed up.
pub fn prints(x: f64, y: f64) -> f64 {
    if (x - AT[0]).hypot(y - AT[1]) > 16.0 * ONE {
        return 0.0;
    }
    static ALL: std::sync::OnceLock<Vec<[f64; 5]>> = std::sync::OnceLock::new();
    let all = ALL.get_or_init(|| {
        let mut dice = Dice(12);
        let mut all = Vec::new();
        let (ax, ay) = ahead();
        // Where it stands now.
        for s in [-1.0, 1.0] {
            let a = joints(s)[2];
            let (u, v) = (a.y + 0.05, a.x);
            all.push([
                AT[0] + (ax * u + ay * v) * ONE,
                AT[1] + (ay * u - ax * v) * ONE,
                ax,
                ay,
                1.0,
            ]);
        }
        let mut s = 0.62;
        let mut side = 1.0;
        while s < 13.0 {
            let (p, w) = way(s);
            let off = side * dice.within(0.12, 0.17);
            let t = side * -0.12 + dice.within(-0.1, 0.1);
            let (sn, c) = t.sin_cos();
            all.push([
                p[0] + w[1] * off * ONE,
                p[1] - w[0] * off * ONE,
                w[0] * c - w[1] * sn,
                w[1] * c + w[0] * sn,
                dice.within(0.8, 1.15),
            ]);
            s += dice.within(0.58, 0.74);
            side = -side;
        }
        all
    });
    let mut deep = 0.0f64;
    let mut up = 0.0f64;
    for [px, py, wx, wy, much] in all {
        let (dx, dy) = ((x - px) / ONE, (y - py) / ONE);
        if dx.hypot(dy) > 0.7 {
            continue;
        }
        let (u, v) = (dx * wx + dy * wy, dx * wy - dy * wx);
        let wave = 0.008 * rough(dx * 5.0 + px * 90.0, dy * 5.0, 1.0, 2);
        // Off the edge of the sole, which is narrower at the heel.
        let half = 0.075 - 0.012 * ease(0.05, -0.12, u);
        let (a, b) = ((u.abs() - 0.105).max(0.0), v);
        let d = a.hypot(b) - half + wave;
        deep = deep.max(SUNK * much * ease(0.030, -0.030, d));
        let e = (d - 0.065) / 0.07;
        up = up.max(0.024 * much * (-e * e).exp());
    }
    (deep - up * (1.0 - ease(0.0, 0.05, deep))) * ONE
}

pub fn write(
    folder: &Path,
    at: [f64; 2],
    ground: &dyn Fn(f64, f64) -> f64,
) -> std::io::Result<Vec<String>> {
    let to = folder.join("astronaut");
    std::fs::create_dir_all(&to)?;
    let (ax, ay) = ahead();
    // The ground as it was before the prints.
    let z = ground(at[0], at[1]) + prints(at[0], at[1]) - SUNK * ONE;
    let put = |p: Vec3| {
        vec3(
            at[0] + (ay * p.x + ax * p.y) * ONE,
            at[1] + (ay * p.y - ax * p.x) * ONE,
            z + p.z * ONE,
        )
    };
    type Part = (&'static str, &'static str, fn(Vec3) -> f64, [f64; 6], f64);
    let parts: [Part; 9] = [
        ("suit", "suit", suit, [-0.60, -0.32, 0.02, 0.62, 0.36, 1.62], 0.005),
        ("boots", "suit boots", boots, [-0.38, -0.24, -0.03, 0.46, 0.34, 0.30], 0.005),
        ("rings", "suit rings", rings, [-0.56, -0.20, 0.80, 0.58, 0.20, 1.61], 0.0045),
        ("bands", "suit red", bands, [-0.56, -0.24, 0.55, 0.56, 0.28, 1.50], 0.005),
        ("helmet", "suit helmet", helmet, [-0.22, -0.24, 1.50, 0.22, 0.24, 1.96], 0.005),
        ("visor", "suit visor", visor, [-0.20, -0.22, 1.52, 0.20, 0.24, 1.93], 0.005),
        ("pack", "suit pack", pack, [-0.24, -0.46, 0.90, 0.24, -0.12, 1.68], 0.005),
        ("fittings", "suit rings", fittings, [-0.30, -0.46, 1.02, 0.30, 0.20, 1.73], 0.0045),
        ("", "", suit, [0.0; 6], 1.0),
    ];
    let mut all = Vec::new();
    for (name, of, f, b, h) in parts {
        if name.is_empty() {
            continue;
        }
        let mut m = net(&f, vec3(b[0], b[1], b[2]), vec3(b[3], b[4], b[5]), h);
        for p in &mut m.p {
            *p = put(*p);
        }
        for n in &mut m.n {
            *n = vec3(ay * n.x + ax * n.y, ay * n.y - ax * n.x, n.z);
        }
        m.save(&to.join(format!("{name}.obj")))?;
        all.push(format!(r#"{{"name":"astronaut {name}","shape":{{"obj":"astronaut/{name}.obj"}},"material":"{of}"}}"#));
    }
    Ok(all)
}
pub fn materials() -> String {
    r#""suit":{"matte":{"color":{"rgb":[0.80,0.80,0.79]}}},"suit pack":{"matte":{"color":{"rgb":[0.20,0.21,0.23]}}},"suit boots":{"matte":{"color":{"rgb":[0.42,0.43,0.45]}}},"suit rings":{"glossy":{"color":{"rgb":[0.30,0.31,0.33]},"index":1.5,"roughness":0.25}},"suit red":{"matte":{"color":{"rgb":[0.55,0.03,0.02]}}},"suit helmet":{"glossy":{"color":{"rgb":[0.95,0.95,0.95]},"index":1.5,"roughness":0.08}},"suit visor":{"metal":{"kind":"gold","roughness":0.02}}"#.into()
}
