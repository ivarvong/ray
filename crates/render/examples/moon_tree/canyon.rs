//! A canyon on the Moon, two kilometres deep, under snow: its floor, walls and the
//! peaks at its end as meshes fine where the camera looks, its black sky, and the
//! camera itself.
use super::kit::*;
use super::snow::pillows;
use spectra::{vec3, Vec3};
use std::f64::consts::{PI, TAU};
use std::path::Path;

/// Where the camera stands; what it looks at, above itself; its lens.
const EYE: [f64; 3] = [-0.825, -5.8, 0.46];
const LOOK: [f64; 3] = [0.675, 0.0, 0.842];
const FOCAL: f64 = 40.0;
const F_NUMBER: f64 = 16.0;
/// The Sun, and the middle of the Earth: height, and turn from x towards y, in degrees.
const SUN: [f64; 2] = [15.0, -50.0];
const EARTH: [f64; 2] = [13.8, 70.6];

/// The Sun's disc, in nits: a tenth of what it has, so that film could hold the
/// lit cliff and the lamps at once. And Earthlight, against what that Sun makes of
/// it: hundreds of times too strong, or the shade would be black.
const SUNLIGHT: f64 = 1.6e8;
const EARTHLIGHT: f64 = 3_400.0;
/// Starlight, in nits: so much too strong that snow in the shade shows.
const STARLIGHT: f64 = 150.0;

pub struct Ground;

/// Where the middle of the floor runs.
fn middle(y: f64) -> f64 {
    let s = y / 1000.0;
    if s < 0.0 {
        return 110.0 - 60.0 * s;
    }
    110.0
        + 25.0 * s
        + 30.0 * s * s
        + 150.0 * (1.0 - (s * 1.45).cos()) * ease(0.0, 1.0, s) * ease(14.0, 6.0, s)
}
/// Buttresses and gullies: how much farther back the rock stands along the canyon,
/// which changes slowly with height.
fn gully(y: f64, z: f64, side: f64) -> f64 {
    let (s, u) = (y / 1000.0 + 0.05 * noise(y / 700.0, z / 700.0, side), z / 1000.0);
    // Great buttresses, then ribs and flutes that run up the whole face.
    let big = noise(s * 1.15 + 3.0 * side, u * 0.25, side);
    let mid = ridge(s * 2.9, u * 0.35 + side, 4.0) - 0.55;
    let small = ridge(s * 8.5, u * 0.7 + side, 9.0) - 0.55;
    let tiny = ridge(s * 24.0, u * 1.3 + side, 2.0) - 0.55;
    let flutes = ridge(s * 61.0, u * 2.5 + side, 6.0) - 0.55;
    // The arch springs from buttresses of its own.
    let feet = if side > 0.0 { 300.0 } else { 150.0 }
        * (-((y - super::ring::MID[1]) / 330.0).powi(2)).exp();
    let _ = (tiny, flutes);
    -(260.0 * big + 190.0 * mid + 70.0 * small)
        * (1.0 - 0.7 * (-((y - super::ring::MID[1]) / 380.0).powi(2)).exp())
        - feet
}
/// The ridges of the great peak: x, y and height of every corner.
const RIDGES: [&[[f64; 3]]; 8] = [
    &[
        [2050.0, 9500.0, 5187.0],
        [1840.0, 9430.0, 4520.0],
        [1560.0, 9520.0, 4180.0],
        [1300.0, 9400.0, 4420.0],
        [1010.0, 9480.0, 3480.0],
        [560.0, 9640.0, 3390.0],
        [200.0, 9700.0, 2700.0],
        [-300.0, 9850.0, 2900.0],
        [-900.0, 10000.0, 2279.0],
        [-2600.0, 10400.0, 1994.0],
    ],
    &[
        [2050.0, 9500.0, 5187.0],
        [2230.0, 9530.0, 4900.0],
        [2420.0, 9550.0, 4303.0],
        [2700.0, 9500.0, 4420.0],
        [2950.0, 9600.0, 3804.0],
        [3500.0, 9500.0, 4146.0],
        [4600.0, 9700.0, 3762.0],
        [7000.0, 10200.0, 3192.0],
    ],
    &[
        [2050.0, 9500.0, 5187.0],
        [2010.0, 9000.0, 3950.0],
        [1820.0, 8500.0, 2900.0],
        [1900.0, 7900.0, 1800.0],
        [1700.0, 7200.0, 900.0],
    ],
    // Down towards the camera.
    &[
        [1300.0, 9400.0, 4420.0],
        [1050.0, 8700.0, 3078.0],
        [900.0, 7900.0, 1938.0],
        [700.0, 6900.0, 798.0],
        [600.0, 6200.0, 228.0],
    ],
    &[
        [3500.0, 9500.0, 4146.0],
        [3500.0, 8600.0, 2850.0],
        [3300.0, 7600.0, 1710.0],
        [2900.0, 6500.0, 570.0],
    ],
    &[
        [200.0, 9700.0, 2700.0],
        [-100.0, 8900.0, 2052.0],
        [-250.0, 7900.0, 1026.0],
        [-300.0, 7000.0, 285.0],
    ],
    &[[2700.0, 9500.0, 4420.0], [2650.0, 9000.0, 3206.0], [2350.0, 8400.0, 2052.0]],
    &[[-900.0, 10000.0, 2279.0], [-1300.0, 8800.0, 1482.0], [-1500.0, 7600.0, 570.0]],
];
/// How far from the middle the floor ends.
fn floor(y: f64) -> f64 {
    mix(520.0, 1330.0, ease(700.0, 2500.0, y))
}
/// The walls: a rim on each side, and from it spurs down to the floor.
fn walls() -> &'static [Vec<[f64; 3]>] {
    static ALL: std::sync::OnceLock<Vec<Vec<[f64; 3]>>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| {
        let mut all = Vec::new();
        for side in [-1.0, 1.0] {
            let mut dice = Dice(if side < 0.0 { 91 } else { 37 });
            let mut rim = Vec::new();
            let mut y = -1400.0;
            while y < 6400.0 {
                let high = if side < 0.0 {
                    mix(2650.0, 420.0, ease(3500.0, 4900.0, y))
                } else {
                    mix(2700.0, 1240.0, ease(1500.0, 2300.0, y))
                        * mix(1.0, 0.3, ease(3500.0, 4900.0, y))
                };
                let high = high * dice.within(0.80, 1.12);
                let foot = floor(y);
                let wide = high / 2.15 * dice.within(0.9, 1.1);
                let at = |d: f64, y: f64, z: f64| [middle(y) + side * d, y, z];
                let top = at(foot + wide, y, high);
                rim.push(top);
                // Halfway down it turns, and splits.
                let (a, b, c) = (
                    dice.within(-130.0, 130.0),
                    dice.within(-170.0, 170.0),
                    dice.within(-60.0, 60.0),
                );
                let half = at(foot + 0.50 * wide + c, y + a, dice.within(0.50, 0.64) * high);
                all.push(vec![
                    top,
                    at(foot + 0.78 * wide, y + 0.4 * a, dice.within(0.80, 0.90) * high),
                    half,
                    at(foot + 0.16 * wide, y + a + b, 0.20 * high),
                    at(foot - 60.0, y + a + 1.3 * b, 30.0),
                ]);
                let fork = if b > 0.0 { -1.0 } else { 1.0 };
                all.push(vec![
                    half,
                    at(foot + 0.24 * wide, y + a + fork * dice.within(110.0, 210.0), 0.26 * high),
                    at(foot + 10.0, y + a + fork * 260.0, 40.0),
                ]);
                y += dice.within(330.0, 560.0);
            }
            all.push(rim);
        }
        all
    })
}
fn wall_height(x: f64, y: f64) -> f64 {
    let (x, y) = (
        x + 70.0 * rough(x / 330.0, y / 330.0, 1.0, 4),
        y + 70.0 * rough(x / 330.0, y / 330.0, 7.0, 4),
    );
    let (z, u, d) = ridged(x, y, walls(), 1.0, 1.9);
    let bend = 40.0 * noise(u / 210.0, d / 300.0, 3.0);
    let near = ease(4.0, 70.0, d);
    // Snow in pillows on pillows, over whatever the rock does.
    let mut z = z - near * 34.0 * runnel(u + bend, 190.0, 1.0)
        + 40.0 * rough(x / 190.0, y / 190.0, z / 260.0, 3);
    // Shelves that climb across the walls, deep in it, with chutes between.
    let q =
        z / 230.0 + 1.7 * noise(x / 430.0, y / 430.0, 5.0) + 0.6 * noise(x / 140.0, y / 140.0, 6.0);
    let f = q - q.floor();
    z += near
        * 150.0
        * ease(0.1, 0.6, noise(x / 260.0 + 7.0, y / 260.0, 9.0) + 0.5)
        * (ease(0.55, 1.0, f) - f);
    // On the walls they bulge outward.
    z += near
        * (1.05 * pillows(y + 0.2 * x, z, 230.0, 36)
            + 0.95 * pillows(y + 0.2 * x, z, 96.0, 37)
            + 0.8 * pillows(y + 0.2 * x, z, 40.0, 38));
    z += 0.62 * pillows(x, y, 240.0, 31)
        + 0.62 * pillows(x, y, 104.0, 32)
        + 0.55 * pillows(x, y, 43.0, 33)
        + 0.45 * pillows(x, y, 17.0, 34);
    z += super::ring::heap(x, y);
    let foot = 170.0;
    if z < foot {
        foot * ((z - foot) / (0.9 * foot)).exp() - 4.0
    } else {
        z - 4.0
    }
}
/// The highest of what falls from these ridges to both sides, `fall` steep: its
/// height, a number for each line of fall, and how far below its ridge.
fn ridged(x: f64, y: f64, lines: &[Vec<[f64; 3]>], tall: f64, fall: f64) -> (f64, f64, f64) {
    let mut best = (-1e9, 0.0, 0.0);
    let mut id = 0.0;
    for line in lines {
        let mut run = 0.0;
        id += 100.0;
        for w in line.windows(2) {
            let ([ax, ay, ah], [bx, by, bh]) = (w[0], w[1]);
            let (dx, dy) = (bx - ax, by - ay);
            let long = dx.hypot(dy);
            let t = (((x - ax) * dx + (y - ay) * dy) / (long * long)).clamp(0.0, 1.0);
            let (ex, ey) = (x - ax - t * dx, y - ay - t * dy);
            let d = ex.hypot(ey);
            let s = run + t * long;
            run += long;
            if tall * ah.max(bh) + 90.0 - fall * d < best.0 {
                continue;
            }
            let side = if dx * ey - dy * ex > 0.0 { 1.0 } else { -1.0 };
            // Along the ridge its crest goes up and down in teeth and cornices.
            let crest =
                tall * mix(ah, bh, t) + 80.0 * rough(s / 420.0, id, 1.0, 5) * ease(0.0, 500.0, s);
            // At a corner lines of fall spread like a fan.
            let fan = if t <= 0.0 || t >= 1.0 { ey.atan2(ex) * 1000.0 } else { 0.0 };
            let u = s + tall * (bh - ah) / long / fall * d / (1.0 + d / 260.0) + fan;
            let z = crest - fall * d;
            if z > best.0 {
                best = (z, u + side * 5000.0 + id * 37.0, d);
            }
        }
    }
    best
}
/// The peak above the floor: every ridge falls away to both sides, as steep as snow
/// will stand, and flutes run straight down from it.
fn peak(x: f64, y: f64) -> f64 {
    static LINES: std::sync::OnceLock<Vec<Vec<[f64; 3]>>> = std::sync::OnceLock::new();
    // Moved to where the arch frames it.
    let (x, y) = (x - 1130.0, y - 1500.0);
    let (x, y) = (
        x + 120.0 * rough(x / 900.0, y / 900.0, 1.0, 3),
        y + 120.0 * rough(x / 900.0, y / 900.0, 7.0, 3),
    );
    let (z, u, d) =
        ridged(x, y, LINES.get_or_init(|| RIDGES.iter().map(|r| r.to_vec()).collect()), 0.42, 1.35);
    // Flutes: knife edges of snow between rounded runnels, wider and deeper farther down.
    let bend = 95.0 * noise(u / 410.0, d / 620.0, 3.0) + 26.0 * noise(u / 120.0, d / 260.0, 5.0);
    let cut = |wide: f64, k: f64| {
        let q = (u + bend) / wide + 0.95 * noise((u + bend) / wide * 0.31, k, 8.0);
        let f = q - q.floor();
        let deep = 0.72 + 0.75 * noise(q.floor() * 7.7, k, 2.0);
        // Round below, sharp above.
        deep * (4.0 * f * (1.0 - f)).sqrt()
    };
    let near = ease(15.0, 160.0, d);
    let far = ease(500.0, 1300.0, d);
    let mut z = z;
    z -= near
        * (105.0 * cut(135.0, 1.0) * (1.0 - 0.6 * far)
            + 140.0 * far * cut(270.0, 2.0)
            + 20.0 * cut(43.0, 3.0));
    z -= 260.0 * ease(80.0, 900.0, d) * cut(720.0, 4.0);
    z += 45.0 * rough(x / 260.0, y / 260.0, z / 400.0, 4)
        + 10.0 * rough(x / 45.0, y / 45.0, z / 60.0, 3);
    // The foot runs out in fans.
    let foot = 620.0;
    if z < foot {
        foot * ((z - foot) / (0.95 * foot)).exp()
    } else {
        z
    }
}

/// Ridged noise: sharp crests, 0 to 1.
fn ridge(x: f64, y: f64, z: f64) -> f64 {
    1.0 - noise(x, y, z).abs() * 1.6
}

/// Bowls with raised rims, some in each square `wide` metres across.
fn craters(x: f64, y: f64, wide: f64, share: f64, salt: u64) -> f64 {
    let (i, j) = ((x / wide).floor() as i64, (y / wide).floor() as i64);
    let mut h = 0.0;
    for a in i - 1..=i + 1 {
        for b in j - 1..=j + 1 {
            let mut d = Dice(
                salt ^ (a as u64).wrapping_mul(0x9E37_79B9)
                    ^ (b as u64).wrapping_mul(0xC2B2_AE35_0001),
            );
            d.next();
            if d.unit() > share {
                continue;
            }
            let (cx, cy) = ((a as f64 + d.unit()) * wide, (b as f64 + d.unit()) * wide);
            let r = wide * 0.42 * d.unit().powf(2.0).max(0.08);
            let old = d.within(0.25, 0.9);
            let t = (x - cx).hypot(y - cy) / r;
            if t < 2.2 {
                let bowl = if t < 1.0 { 0.24 * (t * t - 1.0) } else { 0.0 };
                let rim = 0.055 * (-((t - 1.0) / 0.28).powi(2)).exp();
                h += (bowl + rim) * r * old;
            }
        }
    }
    h
}

impl Ground {
    pub fn height(x: f64, y: f64) -> f64 {
        static LEVEL: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
        // So that the tree stands at 0.02.
        Ground::raw(x, y)
            - super::astronaut::prints(x, y)
            - LEVEL.get_or_init(|| Ground::raw(0.0, 0.0) - 0.02)
    }
    fn raw(x: f64, y: f64) -> f64 {
        // Floor and plain: long swells, craters, stones too small to be meshes of their own.
        let far = x.hypot(y);
        let calm = ease(14.0, 160.0, far);
        let mut z = calm
            * (7.0 * rough(x / 260.0, y / 260.0, 3.0, 4) + 0.7 * rough(x / 17.0, y / 17.0, 8.0, 4));
        z += ease(25.0, 90.0, far)
            * (craters(x, y, 640.0, 0.55, 11)
                + craters(x, y, 170.0, 0.6, 12)
                + craters(x, y, 47.0, 0.6, 13));
        z += ease(40.0, 260.0, far)
            * (0.36 * pillows(x, y, 46.0, 41) + 0.5 * pillows(x, y, 17.0, 42))
            + ease(300.0, 900.0, far) * 0.45 * pillows(x, y, 130.0, 43);
        // About the tree: soft drifts, and steps in them.
        if far < 200.0 {
            z += ease(200.0, 90.0, far) * super::snow::drift(x, y);
        }
        z
    }
}
/// Runnels with knife edges between them, `wide` apart: 0 on an edge, 1 in the bed.
fn runnel(u: f64, wide: f64, k: f64) -> f64 {
    let q = u / wide + 0.35 * noise(u / wide * 0.43, k, 8.0);
    let f = q - q.floor();
    (0.8 + 0.4 * noise(q.floor() * 7.7, k, 2.0)) * (4.0 * f * (1.0 - f)).max(0.0).sqrt()
}
/// A mountain out of the picture, `off` metres towards the Sun from a place: a sheet
/// `wide` to each side, whose shadow lies there up to `high(t)`, for t from -1 to 1.
fn shade(on: [f64; 2], off: f64, wide: f64, high: impl Fn(f64) -> f64) -> Mesh {
    let (s, c) = SUN[1].to_radians().sin_cos();
    let mid = vec3(on[0] + off * c, on[1] + off * s, 0.0);
    let n = 400;
    let up = off * SUN[0].to_radians().tan();
    Mesh::sheet(
        (0..=1)
            .flat_map(|r| (0..=n).map(move |i| (r, 2.0 * i as f64 / n as f64 - 1.0)))
            .map(|(r, t)| {
                let p = mid + vec3(-s, c, 0.0) * (wide * t);
                vec3(p.x, p.y, if r == 0 { -50.0 } else { (up + high(t)).max(0.0) })
            })
            .collect(),
        n + 1,
    )
}

/// Rock out of the picture between the Sun and the tree, with gaps in it through
/// which the Sun rakes over some of the snow.
fn gap() -> Mesh {
    let (s, c) = SUN[1].to_radians().sin_cos();
    let (to, side) = (vec3(c, s, 0.0), vec3(-s, c, 0.0));
    let steep = SUN[0].to_radians().tan();
    const OFF: f64 = 110.0;
    let (w, h) = (420usize, 260usize);
    let eye = eye();
    let at = |i: usize, j: usize| {
        to * OFF
            + side * mix(-60.0, 100.0, i as f64 / w as f64)
            + vec3(0.0, 0.0, mix(OFF * steep - 20.0, OFF * steep + 18.0, j as f64 / h as f64))
    };
    let open = each(h, |j| {
        (0..w)
            .map(|i| {
                // Where on the snow the light through here falls.
                let p = at(i, j);
                let mut on = p;
                for k in 0..500 {
                    on = p - to * (OFF - 24.0 + 0.4 * k as f64);
                    let z = p.z - (OFF - 24.0 + 0.4 * k as f64) * steep;
                    if z < 6.0 && z < Ground::height(on.x, on.y) {
                        break;
                    }
                }
                let d = vec3(on.x - eye.x, on.y - eye.y, 0.0);
                let turn =
                    d.x.atan2(d.y).to_degrees() + 4.0 * rough(on.x / 2.5, on.y / 2.5, 1.0, 4);
                let far = d.length() + 2.0 * rough(on.x / 3.0, on.y / 3.0, 9.0, 4);
                let right = turn > 24.0 && far > 8.0;
                let left = turn < -3.0 && far > 11.5;
                let near = turn > 23.0 && (3.4..5.0).contains(&far);
                // And a beam for who stands there.
                let who = vec3(super::astronaut::AT[0], super::astronaut::AT[1], 0.0);
                let over = p.z - (p - who).dot(to) * steep;
                let beam = (p - who).dot(side).abs() < 0.36 && (-0.05..0.85).contains(&over);
                beam || right || left || near || far > 22.0 && !(1.0..17.0).contains(&turn)
            })
            .collect::<Vec<_>>()
    });
    let mut m = Mesh::default();
    for j in 0..=h {
        for i in 0..=w {
            m.point(at(i, j), to);
        }
    }
    for j in 0..h {
        for i in (0..w).filter(|i| !open[j][*i]) {
            let (k, w) = ((j * (w + 1) + i) as u32, w as u32);
            m.t.push([k, k + 1, k + w + 2]);
            m.t.push([k, k + w + 2, k + w + 1]);
        }
    }
    m
}

fn eye() -> Vec3 {
    vec3(EYE[0], EYE[1], EYE[2])
}

/// Runs `f` for 0..n on every core, in order.
fn each<T: Send>(n: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let cores = std::thread::available_parallelism().map_or(4, |c| c.get());
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut all: Vec<(usize, T)> = std::thread::scope(|s| {
        let work: Vec<_> = (0..cores)
            .map(|_| {
                s.spawn(|| {
                    let mut some = Vec::new();
                    loop {
                        let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        if i >= n {
                            return some;
                        }
                        some.push((i, f(i)));
                    }
                })
            })
            .collect();
        work.into_iter().flat_map(|w| w.join().expect("a worker fell over")).collect()
    });
    all.sort_by_key(|a| a.0);
    all.into_iter().map(|a| a.1).collect()
}

/// The ground on rings about the camera. Its columns are close together where it
/// looks; along each, places are spread as they show from there.
fn land(fine: f64) -> Mesh {
    let eye = eye();
    let ahead = (LOOK[1] - EYE[1]).atan2(LOOK[0] - EYE[0]);
    let half = (18.0 / FOCAL).atan() + 0.03;
    let seen = (1700.0 * fine) as usize;
    let rows = (1300.0 * fine) as usize;
    let rest = (200.0 * fine.sqrt()) as usize;
    let mut turns: Vec<f64> =
        (0..seen).map(|i| ahead - half + 2.0 * half * i as f64 / (seen - 1) as f64).collect();
    // Beyond the frame, ever coarser, and round to the start.
    turns.extend((1..=rest).map(|i| {
        let t = i as f64 / rest as f64;
        ahead + half + (TAU - 2.0 * half) * t
    }));
    // The floor near by has rings of its own, the same all round: as close as they
    // show from this high up, and so many for each doubling of the distance.
    let (first, near, far) = (0.16f64, 130.0f64, 9_000.0f64);
    let floor: Vec<f64> = {
        let n = (700.0 * fine) as usize;
        let some: Vec<f64> =
            (0..20_000).map(|i| first * (near / first).powf(i as f64 / 19_999.0)).collect();
        let mut upto = vec![0.0];
        for i in 1..some.len() {
            let d = some[i];
            let shows = if d > 1.9 { 1.0 } else { 0.08 };
            let worth = shows * EYE[2] / (d * d + EYE[2] * EYE[2]) + 0.012 / d;
            upto.push(upto[i - 1] + worth * (d - some[i - 1]));
        }
        let all = upto[upto.len() - 1];
        (0..n)
            .map(|k| {
                some[upto.partition_point(|u| *u < all * k as f64 / n as f64).min(some.len() - 1)]
            })
            .collect()
    };
    // Along each column places lie as far apart as they show from here.
    let w = turns.len();
    let far_off: Vec<Vec<f64>> = each(w - 1, |c| {
        let (s, k) = turns[c].sin_cos();
        let z = |d: f64| Ground::height(eye.x + d * k, eye.y + d * s) - eye.z;
        let some: Vec<f64> =
            (0..3000).map(|i| near * (far / near).powf(i as f64 / 2999.0)).collect();
        let mut sum = vec![0.0];
        for i in 1..some.len() {
            let (a, b) = (some[i - 1], some[i]);
            sum.push(
                sum[i - 1] + ((z(b) / b).atan() - (z(a) / a).atan()).abs() + 0.10 * (b - a) / b,
            );
        }
        let mut i = 1;
        (0..rows)
            .map(|k| {
                let want = sum[2999] * k as f64 / (rows - 1) as f64;
                while i < 2999 && sum[i] < want {
                    i += 1;
                }
                mix(
                    some[i - 1],
                    some[i],
                    ((want - sum[i - 1]) / (sum[i] - sum[i - 1])).clamp(0.0, 1.0),
                )
            })
            .collect()
    });
    let sheet = each(floor.len() + rows, |k| {
        (0..w)
            .map(|c| {
                // Clockwise, so that up is outside; the last column is the first again.
                let c = if c == 0 || c == w - 1 { 0 } else { w - 1 - c };
                let d = k.checked_sub(floor.len()).map_or_else(|| floor[k], |k| far_off[c][k]);
                let (x, y) = (eye.x + d * turns[c].cos(), eye.y + d * turns[c].sin());
                vec3(x, y, Ground::height(x, y))
            })
            .collect::<Vec<_>>()
    });
    Mesh::sheet(sheet.concat(), w)
}

/// The great peak, on rings about the camera as the land is, from where that ends.
fn mountain(fine: f64, near: f64, far: f64, rows: f64, z: impl Fn(f64, f64) -> f64 + Sync) -> Mesh {
    let eye = eye();
    let ahead = (LOOK[1] - EYE[1]).atan2(LOOK[0] - EYE[0]);
    let half = (18.0 / FOCAL).atan() + 0.03;
    let (w, rows) = ((2200.0 * fine) as usize, (rows * fine) as usize);
    const LOOKS: usize = 2400;
    let at = |i: usize| near * (far / near).powf(i as f64 / (LOOKS - 1) as f64);
    let turn = |c: usize| ahead - half + 2.0 * half * c as f64 / (w - 1) as f64;
    let z = |x: f64, y: f64| z(x, y).max(-30.0);
    let shows: Vec<Vec<f64>> = each(w, |c| {
        let (s, k) = turn(c).sin_cos();
        let mut last = 0.0;
        (0..LOOKS)
            .map(|i| {
                let d = at(i);
                let up = (z(eye.x + d * k, eye.y + d * s) / d).atan();
                let v = if i == 0 { 0.0 } else { (up - last).abs() } + 0.0001;
                last = up;
                v
            })
            .collect()
    });
    let places = each(w, |c| {
        let c = w - 1 - c;
        let (s, k) = turn(c).sin_cos();
        let all = c.saturating_sub(20)..(c + 21).min(w);
        let mut sum = 0.0;
        let upto: Vec<f64> = (0..LOOKS)
            .map(|i| {
                sum += all.clone().map(|j| shows[j][i]).sum::<f64>();
                sum
            })
            .collect();
        (0..rows)
            .map(|r| {
                let want = mix(upto[0], sum, r as f64 / (rows - 1) as f64);
                let i = upto.partition_point(|u| *u < want).clamp(1, LOOKS - 1);
                let t = ((want - upto[i - 1]) / (upto[i] - upto[i - 1])).clamp(0.0, 1.0);
                let d = mix(at(i - 1), at(i), t);
                let (x, y) = (eye.x + d * k, eye.y + d * s);
                vec3(x, y, z(x, y))
            })
            .collect::<Vec<_>>()
    });
    Mesh::sheet(
        (0..rows).flat_map(|r| (0..w).map(move |c| (r, c))).map(|(r, c)| places[c][r]).collect(),
        w,
    )
}

/// A stone, about 1 across from its middle, knocked flat here and there.
fn stone(salt: u64) -> Mesh {
    let mut dice = Dice(salt);
    let cuts: Vec<(Vec3, f64)> = (0..11).map(|_| (dice.way(), dice.within(0.55, 0.92))).collect();
    let (nu, nv) = (96, 48);
    let at = |u: usize, v: usize| {
        let (a, b) = (TAU * (u % nu) as f64 / nu as f64, PI * v as f64 / nv as f64);
        let d = vec3(b.sin() * a.cos(), b.sin() * a.sin(), -b.cos());
        let mut r = 1.0f64;
        for (n, o) in &cuts {
            let c = d.dot(*n);
            if c > 0.05 {
                r = r.min(o / c);
            }
        }
        let q = d * 2.2 + vec3(salt as f64 * 3.1, 0.0, 0.0);
        r *= 1.0 + 0.10 * rough(q.x, q.y, q.z, 5);
        vec3(d.x * r, d.y * r * 0.85, d.z * r * 0.7)
    };
    Mesh::sheet(
        (0..=nv).flat_map(|v| (0..=nu).map(move |u| (u, v))).map(|(u, v)| at(u, v)).collect(),
        nu + 1,
    )
}

pub fn write(folder: &Path, fine: f64) -> std::io::Result<Vec<String>> {
    let to = folder.join("canyon");
    std::fs::create_dir_all(&to)?;
    land(fine).save(&to.join("ground.obj"))?;
    // The ring's right side stands in the Sun, its left in the shade.
    shade([super::ring::MID[0], super::ring::MID[1]], 3470.0, 2480.0, |t| {
        480.0 - 2100.0 * t.max(-0.25) - 900.0 * ease(-0.27, -0.44, t)
            + 130.0 * rough(t * 7.0, 1.0, 1.0, 5)
    })
    .save(&to.join("shade.obj"))?;
    gap().save(&to.join("gap.obj"))?;
    mountain(fine, 4300.0, 17_000.0, 1500.0, peak).save(&to.join("peak.obj"))?;
    mountain(fine, 260.0, 7_500.0, 2600.0, wall_height).save(&to.join("walls.obj"))?;

    let kinds = 6;
    for i in 0..kinds {
        stone(40 + i).save(&to.join(format!("stone{i}.obj")))?;
    }
    let mut all: Vec<String> = ["ground", "shade", "gap", "peak", "walls"]
        .map(|n| {
            let of = match n {
                "peak" => "high snow",
                "walls" => "wall snow",
                n if n.ends_with("snow") => "deep snow",
                "ground" => "near snow",
                _ => "moon land",
            };
            format!(r#"{{"name":"{n}","shape":{{"obj":"canyon/{n}.obj"}},"material":"{of}"}}"#)
        })
        .into();
    // Stones that rolled down: few near by, more and larger towards the walls.
    let mut dice = Dice(7);
    let ahead = (LOOK[1] - EYE[1]).atan2(LOOK[0] - EYE[0]);
    let mut n = 0;
    while n < 3000 {
        let a = ahead + dice.within(-0.75, 0.75);
        let d = 90.0 * (1500.0f64 / 90.0).powf(dice.unit().powf(0.6));
        let (x, y) = (EYE[0] + d * a.cos(), EYE[1] + d * a.sin());
        let off = (x - middle(y)).abs();
        if dice.unit() > 0.25 + 0.75 * ease(100.0, 420.0, off)
            || off > 500.0 + gully(y, 60.0, (x - middle(y)).signum() * 7.0)
        {
            continue;
        }
        let r = (0.035 + 0.00045 * d) * dice.unit().max(0.0005).powf(-0.62);
        if r > 12.0 || r > d * 0.040 {
            continue;
        }
        let z = Ground::height(x, y) + r * dice.within(-0.15, 0.25);
        all.push(format!(
            r#"{{"name":"stone {n}","shape":{{"obj":"canyon/stone{}.obj"}},"material":"boulder","place":[{{"scale":[{r:.4},{r:.4},{:.4}],"turns":[{{"axis":[0,0,1],"degrees":{:.1}}},{{"axis":[1,0,0],"degrees":{:.1}}}],"move_to":[{x:.4},{y:.4},{z:.4}]}}]}}"#,
            dice.below(kinds as usize), r * dice.within(0.8, 1.15), dice.within(0.0, 360.0), dice.within(-22.0, 22.0),
        ));
        n += 1;
    }
    // Frost: thin plates of ice that lie on the snow, each its own way, and glint.
    let mut frost = Mesh::default();
    for _ in 0..(90_000.0 * fine) as usize {
        let a = ahead + dice.within(-0.62, 0.62);
        let d = 1.3 * (9.0f64 / 1.3).powf(dice.unit());
        let (x, y) = (EYE[0] + d * a.cos(), EYE[1] + d * a.sin());
        let r = 0.00042 * (0.4 * dice.bell()).exp() * d.sqrt();
        let up = (vec3(0.0, 0.0, 1.0) + dice.way() * 0.38).normalized();
        let f = Frame::of(up, dice.way());
        let mid = vec3(x, y, Ground::height(x, y) + 0.55 * r);
        let i = frost.p.len() as u32;
        for k in 0..6 {
            let (s, c) = (TAU * k as f64 / 6.0).sin_cos();
            frost.p.push(mid + f.at(r * c, r * s, 0.0));
        }
        frost.t.extend([
            [i, i + 1, i + 2],
            [i, i + 2, i + 3],
            [i, i + 3, i + 4],
            [i, i + 4, i + 5],
        ]);
    }
    frost.save(&to.join("frost.obj"))?;
    all.extend(super::snow::powder(
        folder,
        eye(),
        ahead,
        (18.0 / FOCAL).atan() + 0.03,
        Ground::height,
        1.0,
    )?);
    all.push(r#"{"name":"frost","shape":{"obj":"canyon/frost.obj"},"material":"frost"}"#.into());
    Ok(all)
}

pub fn camera() -> String {
    let e = eye();
    format!(
        r#"{{"focal_mm":{FOCAL},"f_number":{F_NUMBER},"glare":0.02,"views":[{{"eye":[{:.4},{:.4},{:.4}],"target":[{},{},{}],"focus":[0,-0.22,0.6]}}]}}"#,
        e.x,
        e.y,
        e.z,
        LOOK[0],
        LOOK[1],
        e.z + LOOK[2]
    )
}
pub fn exposure() -> String {
    r#"{"stops":3.0,"white_kelvin":4100}"#.into()
}
pub fn sky() -> String {
    format!(
        r#"{{"shader":{{"file":"moonsky.wasm","with":{{"sun":{{"color":{{"blackbody":5800}},"nits":{SUNLIGHT}}},"stars":{{"color":{{"blackbody":11000}},"nits":{STARLIGHT}}},"band":1,"earth_size":2.2,"band_height":11,"band_towards":160,"earth":{EARTHLIGHT},"sun_height":{},"sun_towards":{},"earth_height":{},"earth_towards":{}}}}}}}"#,
        SUN[0], SUN[1], EARTH[0], EARTH[1]
    )
}
pub fn materials() -> String {
    r#""moon land":{"shader":{"file":"moonland.wasm","with":{"stuck":0.16,"steep":0.46,"rock":{"points":[[380,0.085],[500,0.096],[600,0.103],[700,0.109],[780,0.112]]}}}},"arch rock":{"shader":{"file":"moonland.wasm","with":{"steep":0.40,"rock":{"points":[[380,0.085],[500,0.096],[600,0.103],[700,0.109],[780,0.112]]}}}},"wall snow":{"shader":{"file":"moonland.wasm","with":{"steep":0.13,"bumps":0.4,"rock":{"points":[[380,0.035],[500,0.040],[600,0.043],[700,0.046],[780,0.048]]}}}},"high snow":{"shader":{"file":"moonland.wasm","with":{"steep":0.16,"bumps":0.6}}},"deep snow":{"shader":{"file":"moonland.wasm","with":{"clean":1000000}}},"near snow":{"shader":{"file":"moonland.wasm","with":{"clean":1000000,"bumps":0.5,"snow":{"points":[[380,0.955],[500,0.965],[600,0.955],[700,0.935],[780,0.915]]}}}},"boulder":{"shader":{"file":"moonland.wasm","with":{"clean":0.01,"steep":0.30}}},"frost":{"glossy":{"color":{"points":[[380,0.95],[500,0.95],[600,0.935],[700,0.90],[780,0.87]]},"index":1.31,"roughness":0.05}}"#.into()
}
