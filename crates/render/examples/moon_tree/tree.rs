//! A Nordmann fir, 1.3 m tall, with every needle, the snow on it grain by grain,
//! its lamps on their wires, blown glass and a cut star.
use super::kit::*;
use spectra::{vec3, Vec3};
use std::collections::HashMap;
use std::f64::consts::{PI, TAU};
use std::path::Path;

const X: Vec3 = vec3(1.0, 0.0, 0.0);
const Y: Vec3 = vec3(0.0, 1.0, 0.0);
const Z: Vec3 = vec3(0.0, 0.0, 1.0);
/// Metres of twig in one piece.
const PIECE: f64 = 0.056;
pub const HIGH: f64 = 1.30;
const WIDE: f64 = 0.58;

// ------------------------------------------------------------ how a scene has it
pub fn place(at: Vec3, f: Option<Frame>, scale: Option<Vec3>) -> String {
    let mut s = format!(r#""place":[{{"move_to":[{:.5},{:.5},{:.5}]"#, at.x, at.y, at.z);
    if let Some(k) = scale {
        s += &format!(r#","scale":[{:.4},{:.4},{:.4}]"#, k.x, k.y, k.z);
    }
    if let Some(f) = f {
        let (axis, degrees) = turn(&f);
        s += &format!(
            r#","turns":[{{"axis":[{:.5},{:.5},{:.5}],"degrees":{degrees:.3}}}]"#,
            axis.x, axis.y, axis.z
        );
    }
    s + "}]"
}
/// The one turn that takes x, y, z to a frame's side, up and along.
fn turn(f: &Frame) -> (Vec3, f64) {
    let (a, b, c) = (f.side, f.up, f.along);
    let cos = ((a.x + b.y + c.z - 1.0) / 2.0).clamp(-1.0, 1.0);
    let axis = vec3(b.z - c.y, c.x - a.z, a.y - b.x);
    if axis.length() > 1e-6 {
        return (axis.normalized(), cos.acos().to_degrees());
    }
    if cos > 0.0 {
        return (Z, 0.0);
    }
    let half = [a + X, b + Y, c + Z].into_iter().max_by(|a, b| a.length().total_cmp(&b.length()));
    (half.unwrap_or(Z).normalized(), 180.0)
}

pub struct Made {
    pub objects: Vec<String>,
    folder: std::path::PathBuf,
}
impl Made {
    pub fn new(folder: &Path) -> std::io::Result<Made> {
        std::fs::create_dir_all(folder.join("tree"))?;
        Ok(Made { objects: vec![], folder: folder.into() })
    }
    fn mesh(&self, name: &str, m: &Mesh) {
        m.save(&self.folder.join(format!("tree/{name}.obj"))).expect("cannot write a mesh");
    }
    fn put(&mut self, name: &str, mesh: &str, material: &str, place: String) {
        self.objects.push(format!(
            r#"{{"name":"{name}","shape":{{"obj":"tree/{mesh}.obj"}},"material":"{material}",{place}}}"#
        ));
    }
    fn ball(&mut self, name: &str, at: Vec3, r: f64, material: &str) {
        self.objects.push(format!(
            r#"{{"name":"{name}","shape":{{"sphere":{{"center":[{:.5},{:.5},{:.5}],"radius":{r:.5}}}}},"material":"{material}"}}"#,
            at.x, at.y, at.z
        ));
    }
}

// ------------------------------------------------------------ needles
/// A flat needle along a curve, with a low ridge along it.
fn needle(m: &mut Mesh, line: &[Vec3], wide: &[f64], up: Vec3) {
    const ACROSS: [(f64, f64, f64, f64); 4] = [
        (1.0, 0.0, 1.0, 0.25),
        (0.0, 0.30, 0.0, 1.0),
        (-1.0, 0.0, -1.0, 0.25),
        (0.0, -0.22, 0.0, -1.0),
    ];
    let mut last = None;
    for (i, (&c, &w)) in line.iter().zip(wide).enumerate() {
        let f = Frame::of(line[(i + 1).min(line.len() - 1)] - line[i.saturating_sub(1)], up);
        let first = m.p.len() as u32;
        for (x, y, nx, ny) in ACROSS {
            m.point(c + f.at(x * w, y * w, 0.0), f.at(nx, ny, 0.0).normalized());
        }
        if let Some(before) = last {
            for k in 0..4u32 {
                let n = (k + 1) % 4;
                let (a, b, c, d): (u32, u32, u32, u32) =
                    (before + k, before + n, first + n, first + k);
                m.t.push([a, b, c]);
                m.t.push([a, c, d]);
            }
        }
        last = Some(first);
    }
    if let Some(e) = last {
        (1..3).for_each(|k| m.t.push([e, e + k, e + k + 1]));
    }
}
/// A round bar along a curve.
pub fn bar(m: &mut Mesh, line: &[Vec3], radii: &[f64], sides: u32) {
    let mut last = None;
    let mut up = Y;
    for (i, (&c, &r)) in line.iter().zip(radii).enumerate() {
        let f = Frame::of(line[(i + 1).min(line.len() - 1)] - line[i.saturating_sub(1)], up);
        up = f.up;
        let first = m.p.len() as u32;
        for k in 0..sides {
            let (s, c2) = (TAU * k as f64 / sides as f64).sin_cos();
            let d = f.at(c2, s, 0.0);
            m.point(c + d * r, d);
        }
        if let Some(before) = last {
            for k in 0..sides {
                let n = (k + 1) % sides;
                m.t.push([before + k, before + n, first + n]);
                m.t.push([before + k, first + n, first + k]);
            }
        }
        last = Some(first);
    }
}
/// A piece of twig along z with its needles, and the twig apart; y is up.
fn shoot(d: &mut Dice, tip: bool) -> (Mesh, Mesh) {
    let mut m = Mesh::default();
    let n = 104;
    let long = PIECE * if tip { 0.95 } else { 1.04 };
    for i in 0..n {
        let f = (i as f64 + d.unit()) / n as f64;
        let a = i as f64 * 2.39996 + d.within(-0.3, 0.3);
        let mut out = vec3(a.cos(), a.sin(), 0.0);
        // They part below, comb out at the sides and lie forward on top.
        if out.y < -0.3 && d.unit() < 0.6 {
            continue;
        }
        out = (out + Y * (0.3 * (1.0 - out.y.abs()))).normalized();
        let top = out.y.max(0.0);
        let lean = if tip { mix(58.0, 16.0, f.powf(1.7)) } else { mix(66.0, 44.0, top) };
        let lean = (lean + 8.0 * d.bell()).to_radians();
        let go = out * lean.sin() + Z * lean.cos();
        let reach = d.within(0.019, 0.0275)
            * mix(1.0, 0.72, top)
            * if tip { mix(1.0, 0.7, f) } else { 1.0 };
        let root = out * 0.0012 + Z * (long * f);
        let bend = Y * d.within(-0.06, 0.20) + Z * d.within(0.02, 0.26) + d.way() * 0.06;
        let at = |s: f64| root + go * (reach * s) + bend * (reach * s * s);
        let w = d.within(0.00092, 0.00118);
        let line = [0.0, 0.18, 0.62, 0.94, 1.0].map(at);
        // Turned a little about its own length, as each one is.
        let up = turned(if top > 0.5 { Z * -1.0 } else { Y }, go, 0.35 * d.bell());
        needle(&mut m, &line, &[0.35, 0.85, 1.0, 0.70, 0.30].map(|k| k * w), up);
    }
    let mut twig = Mesh::default();
    let line: Vec<Vec3> = (0..5).map(|i| Z * (long * (i as f64 / 4.0) - 0.002)).collect();
    let end = if tip { 0.0012 } else { 0.0016 };
    bar(&mut twig, &line, &[0.0019, 0.0017, 0.0018, 0.0016, end], 8);
    if tip {
        // The bud that next year's twig is in.
        let bud: Vec<Vec3> = (0..7).map(|i| Z * (long - 0.003 + 0.0011 * i as f64)).collect();
        bar(&mut twig, &bud, &[0.0008, 0.0021, 0.0026, 0.0025, 0.0019, 0.0010, 0.0001], 8);
    }
    (m, twig)
}

// ------------------------------------------------------------ snow
const GOLD: f64 = 1.618_033_988_749_895;
pub fn crystal(m: &mut Mesh, d: &mut Dice, at: Vec3, r: f64) {
    const P: [(f64, f64, f64); 12] = [
        (-1.0, GOLD, 0.0),
        (1.0, GOLD, 0.0),
        (-1.0, -GOLD, 0.0),
        (1.0, -GOLD, 0.0),
        (0.0, -1.0, GOLD),
        (0.0, 1.0, GOLD),
        (0.0, -1.0, -GOLD),
        (0.0, 1.0, -GOLD),
        (GOLD, 0.0, -1.0),
        (GOLD, 0.0, 1.0),
        (-GOLD, 0.0, -1.0),
        (-GOLD, 0.0, 1.0),
    ];
    const T: [[u32; 3]; 20] = [
        [0, 11, 5],
        [0, 5, 1],
        [0, 1, 7],
        [0, 7, 10],
        [0, 10, 11],
        [1, 5, 9],
        [5, 11, 4],
        [11, 10, 2],
        [10, 7, 6],
        [7, 1, 8],
        [3, 9, 4],
        [3, 4, 2],
        [3, 2, 6],
        [3, 6, 8],
        [3, 8, 9],
        [4, 9, 5],
        [2, 4, 11],
        [6, 2, 10],
        [8, 6, 7],
        [9, 8, 1],
    ];
    let f = Frame::of(d.way(), d.way());
    let k = [d.within(0.65, 1.25), d.within(0.65, 1.25), d.within(0.7, 1.4)].map(|k| k * r / 1.902);
    let first = m.p.len() as u32;
    for (x, y, z) in P {
        m.p.push(at + f.at(x * k[0], y * k[1], z * k[2]) * d.within(0.86, 1.12));
    }
    m.t.extend(T.map(|t| t.map(|i| i + first)));
}
/// How big a grain of settled snow is, in metres from its middle.
fn grain(d: &mut Dice) -> f64 {
    (0.00050 * (0.42 * d.bell()).exp()).clamp(0.0002, 0.0013)
}
/// Snow that lies along z on a twig, y up: a slab with a nearly flat top and
/// broken sides, hidden under its own grains.
fn clump(d: &mut Dice, long: f64, wide: f64, tall: f64) -> Mesh {
    let mut m = Mesh::default();
    let salt = d.within(0.0, 1000.0);
    let edge = |a: f64| {
        let (s, c) = a.sin_cos();
        1.0 + 0.50 * noise(1.5 * c + salt, 1.5 * s, 0.5)
            + 0.34 * noise(3.9 * c, 3.9 * s + salt, 2.5)
            + 0.20 * noise(9.0 * c, 9.0 * s, salt)
    };
    // Height of the top at `r` of the way out along `a`.
    let top = |a: f64, r: f64| {
        let (s, c) = a.sin_cos();
        let (x, z) = (r * c * wide, r * s * long);
        let lie = 1.0
            + 0.30 * noise(x / 0.016 + salt, z / 0.016, 7.0)
            + 0.14 * noise(x / 0.006, z / 0.006 + salt, 3.0);
        tall * lie * (1.0 - r.powi(6)).max(0.0).powf(0.42)
    };
    let at = |a: f64, r: f64, y: f64| {
        let e = edge(a);
        // Slabs bridge what is under them, and hang a little at the sides.
        vec3(r * a.cos() * wide * e, y - 0.10 * tall * r * r, r * a.sin() * long * e)
    };
    const AROUND: u32 = 40;
    const OUT: u32 = 12;
    for lid in [1.0, 0.0] {
        let first = m.p.len() as u32;
        for v in 0..=OUT {
            for u in 0..AROUND {
                let (a, r) = (TAU * u as f64 / AROUND as f64, 0.95 * v as f64 / OUT as f64);
                let h = 0.93 * top(a, r);
                m.p.push(at(a, r, if lid > 0.0 { h } else { -0.18 * h }));
            }
        }
        for v in 0..OUT {
            for u in 0..AROUND {
                let (a, b) = (first + v * AROUND + u, first + v * AROUND + (u + 1) % AROUND);
                m.t.push([a, b, b + AROUND]);
                m.t.push([a, b + AROUND, a + AROUND]);
            }
        }
    }
    // Enough grains to hide the slab two or three times over.
    let area = PI * wide * long * 1.25 + 4.2 * (wide + long) * tall * 1.6;
    let count = (2.5 * area / (PI * 0.00052f64.powi(2))) as usize;
    for i in 0..count {
        let a = TAU * d.unit();
        let side = d.unit() < 0.42;
        let r = if side { 1.0 - 0.10 * d.unit() * d.unit() } else { d.unit().sqrt() };
        let h = top(a, r.min(0.985));
        let y = if side {
            mix(-0.18, 1.0, d.unit()) * h
        } else if i % 9 == 0 {
            -0.18 * h
        } else {
            h
        };
        let p = at(a, r, y) + d.way() * 0.0003;
        let g = grain(d);
        crystal(&mut m, d, p, g);
    }
    // Loose grains on the needles round about.
    for _ in 0..900 {
        let a = TAU * d.unit();
        let r = 1.0 + 0.8 * d.unit().powi(3);
        let p = at(a, r, 0.0) + vec3(0.0, d.within(-0.7, 0.5) * tall, 0.0);
        let g = 0.8 * grain(d);
        crystal(&mut m, d, p, g);
    }
    m
}

// ------------------------------------------------------------ glass
/// A hollow ball of glass, radius 1, with an open neck at the top.
fn blown() -> Mesh {
    const AROUND: u32 = 160;
    const RINGS: u32 = 80;
    let (wall, neck) = (0.028, 0.16);
    let mut m = Mesh::default();
    for side in [1.0, -1.0] {
        for i in 0..=RINGS {
            let f = i as f64 / RINGS as f64;
            let b = if side > 0.0 { mix(PI, neck, f) } else { mix(neck, PI, f) };
            let r = if side > 0.0 { 1.0 } else { 1.0 - wall };
            for u in 0..AROUND {
                let a = TAU * u as f64 / AROUND as f64;
                let w = vec3(b.sin() * a.cos(), b.sin() * a.sin(), b.cos());
                m.point(w * r, w * side);
            }
        }
    }
    for v in 0..2 * RINGS + 1 {
        for u in 0..AROUND {
            let (a, b) = (v * AROUND + u, v * AROUND + (u + 1) % AROUND);
            m.t.push([a, b, b + AROUND]);
            m.t.push([a, b + AROUND, a + AROUND]);
        }
    }
    m
}
fn face(m: &mut Mesh, mut c: [Vec3; 3], middle: Vec3) {
    let n = (c[1] - c[0]).cross(c[2] - c[0]);
    if n.dot((c[0] + c[1] + c[2]) * (1.0 / 3.0) - middle) < 0.0 {
        c.swap(1, 2);
    }
    let first = m.p.len() as u32;
    m.p.extend(c);
    m.t.push([first, first + 1, first + 2]);
}
/// A cut drop, about 1 from its middle at its widest, drawn out below.
fn drop() -> Mesh {
    let rings = [
        (0.0, 1.0, 0.0),
        (0.42, 0.93, 0.5),
        (0.80, 0.55, 0.0),
        (0.92, 0.0, 0.5),
        (0.72, -0.65, 0.0),
        (0.34, -1.35, 0.5),
        (0.0, -1.95, 0.0),
    ];
    let at = |i: usize, k: usize| {
        let (r, z, o): (f64, f64, f64) = rings[i];
        let a = TAU * (k as f64 + o) / 8.0;
        vec3(r * a.cos(), r * a.sin(), z)
    };
    let mut m = Mesh::default();
    let middle = vec3(0.0, 0.0, -0.2);
    for i in 0..rings.len() - 1 {
        for k in 0..8 {
            let later = rings[i + 1].2 > rings[i].2;
            if rings[i].0 > 0.0 {
                face(
                    &mut m,
                    [at(i, k), at(i, k + 1), at(i + 1, if later { k } else { k + 1 })],
                    middle,
                );
            }
            if rings[i + 1].0 > 0.0 {
                face(
                    &mut m,
                    [at(i + 1, k), at(i + 1, k + 1), at(i, if later { k + 1 } else { k })],
                    middle,
                );
            }
        }
    }
    m
}
/// A cut star with a ridge down the middle of every point.
fn star(reach: f64, inner: f64, thick: f64) -> Mesh {
    let rim = |i: usize| {
        let a = TAU * i as f64 / 10.0;
        let r = if i % 2 == 0 { reach } else { inner };
        vec3(r * a.sin(), 0.0, r * a.cos())
    };
    let mut m = Mesh::default();
    for i in 0..10 {
        for y in [-thick, thick] {
            face(&mut m, [vec3(0.0, y, 0.0), rim(i), rim(i + 1)], Vec3::default());
        }
    }
    m
}

// ------------------------------------------------------------ how it grows
#[derive(Clone, Copy)]
struct Piece {
    at: Vec3,
    f: Frame,
    tip: bool,
    /** old wood near the trunk, with few needles left */
    bare: bool,
    /** 0 at the trunk's own boughs, 1 at the side twigs, 2 at theirs */
    order: u32,
}
struct Bough {
    long: f64,
    order: u32,
    droop: f64,
    lift: f64,
    bare: f64,
}
fn bough(d: &mut Dice, all: &mut Vec<Piece>, mut p: Vec3, mut go: Vec3, up: Vec3, b: Bough) {
    let steps = (b.long / (PIECE * 0.93)).round().max(1.0) as usize;
    let step = b.long / steps as f64;
    let sway = d.within(0.0, 100.0);
    for i in 0..steps {
        let f = (i as f64 + 0.5) / steps as f64;
        let side = if go.z.abs() < 0.98 { go.cross(Z).normalized() } else { X };
        go = turned(go, side, step * (b.lift * f * f - b.droop * (1.0 - f)));
        go = turned(go, Z, step * 2.6 * noise(sway + i as f64 * 0.45, b.order as f64 * 9.1, 0.5));
        go = turned(go, side, step * 1.8 * noise(sway + i as f64 * 0.45, 5.5, b.order as f64));
        let fr = Frame::of(go, up);
        all.push(Piece { at: p, f: fr, tip: i == steps - 1, bare: f < b.bare, order: b.order });
        if b.order < 2 && f > if b.order == 0 { 0.13 } else { 0.1 } {
            let rest = b.long * (1.0 - f);
            for s in [1.0, -1.0] {
                if d.unit() < if b.order == 0 { 0.94 } else { 0.66 } {
                    let a = d.within(40.0, 62.0_f64).to_radians() * s;
                    let out = (turned(go, fr.up, a) + Z * d.within(-0.26, 0.20)).normalized();
                    let long = rest * d.within(0.42, 0.68) + d.within(0.02, 0.06);
                    let long = if b.order == 0 { long.min(0.34) } else { long };
                    if long > 0.03 {
                        let from = p + go * (step * d.unit());
                        let next = Bough {
                            long,
                            order: b.order + 1,
                            droop: 0.6 * b.droop,
                            lift: 0.8 * b.lift,
                            bare: 0.0,
                        };
                        bough(d, all, from, out, up, next);
                    }
                }
            }
        }
        p = p + go * step;
    }
}
/// How far out the tree reaches at a height from 0 to 1.
fn reach(t: f64) -> f64 {
    WIDE * (1.0 - t.min(0.999)).powf(0.95) + 0.030
}
fn fir(d: &mut Dice) -> Vec<Piece> {
    let mut all = vec![];
    let whorls = 10;
    let mut turn = d.within(0.0, TAU);
    for w in 0..whorls {
        let t = w as f64 / (whorls - 1) as f64;
        let h = mix(0.11, 0.90, t.powf(0.95));
        let n = if t < 0.8 { 5 + d.below(3) } else { 4 + d.below(2) };
        turn += 0.6 + d.within(-0.2, 0.2);
        let mut some: Vec<(f64, f64, f64)> = (0..n).map(|k| (k as f64, 1.0, 0.0)).collect();
        if t < 0.9 {
            let between = 4 + d.below(4);
            some.extend(
                (0..between)
                    .map(|_| (d.within(0.0, n as f64), d.within(0.42, 0.78), d.within(0.2, 0.75))),
            );
        }
        for (k, part, above) in some {
            let a = turn + TAU * k / n as f64 + d.within(-0.18, 0.18);
            let here = h + above * 0.86 / (whorls - 1) as f64;
            let rise = (mix(3.0, 57.0, here.powf(1.4)) + 6.0 * d.bell()).to_radians();
            let go = vec3(a.cos() * rise.cos(), a.sin() * rise.cos(), rise.sin());
            let long = reach(here) * part * d.within(0.84, 1.10);
            let b = Bough {
                long,
                order: 0,
                droop: mix(1.5, 0.1, here),
                lift: mix(3.0, 0.7, here),
                bare: 0.16,
            };
            bough(d, &mut all, Z * (here * HIGH), go, Z, b);
        }
    }
    let lead = Bough { long: HIGH * 0.13, order: 2, droop: 0.0, lift: 0.0, bare: 0.0 };
    bough(d, &mut all, Z * (HIGH * 0.90), vec3(0.02, 0.01, 1.0).normalized(), Y, lead);
    all
}
/// Some of the places, no two nearer than `apart`.
fn spread(
    d: &mut Dice,
    mut from: Vec<Piece>,
    apart: f64,
    most: usize,
    taken: &mut Vec<Vec3>,
) -> Vec<Piece> {
    let cell = |p: Vec3| [p.x, p.y, p.z].map(|v| (v / apart).floor() as i64);
    let mut grid: HashMap<[i64; 3], Vec<Vec3>> = HashMap::new();
    taken.iter().for_each(|&p| grid.entry(cell(p)).or_default().push(p));
    (1..from.len()).rev().for_each(|i| from.swap(i, d.below(i + 1)));
    let mut out = vec![];
    for q in from {
        let c = cell(q.at);
        let free = (0..27).all(|k| {
            let n = [c[0] + k % 3 - 1, c[1] + k / 3 % 3 - 1, c[2] + k / 9 - 1];
            grid.get(&n).is_none_or(|v| v.iter().all(|&o| (o - q.at).length() >= apart))
        });
        if free {
            grid.entry(c).or_default().push(q.at);
            taken.push(q.at);
            out.push(q);
            if out.len() == most {
                break;
            }
        }
    }
    out
}

const TWIGS: usize = 10;
const TIPS: usize = 6;
const CLUMPS: usize = 12;

/// Puts the tree with its foot at `foot`.
pub fn plant(made: &mut Made, foot: Vec3) {
    let d = &mut Dice(20_261_224);
    for i in 0..TWIGS + TIPS {
        let (needles, twig) = shoot(d, i >= TWIGS);
        made.mesh(&format!("needles{i}"), &needles);
        made.mesh(&format!("twig{i}"), &twig);
    }
    for i in 0..CLUMPS {
        // Some long and low, some short and high.
        let k = i as f64 / (CLUMPS - 1) as f64;
        let (wide, tall) = (d.within(0.011, 0.021), d.within(0.0075, 0.0125));
        made.mesh(&format!("snow{i}"), &clump(d, mix(0.022, 0.048, k), wide, tall));
    }
    let all = fir(d);

    // What lies near the top of its column gets the snow.
    const CELL: f64 = 0.03;
    let column = |p: Vec3| ((p.x / CELL).floor() as i64, (p.y / CELL).floor() as i64);
    let mut top: HashMap<(i64, i64), f64> = HashMap::new();
    for q in &all {
        let t = top.entry(column(q.at)).or_insert(-1.0);
        *t = t.max(q.at.z);
    }
    let above = |p: Vec3| {
        let (x, y) = column(p);
        (0..9)
            .filter_map(|k| top.get(&(x + k % 3 - 1, y + k / 3 - 1)))
            .fold(-1.0, |a: f64, b| a.max(*b))
    };

    for (i, q) in all.iter().enumerate() {
        let at = foot + q.at;
        let kind = if q.tip { TWIGS + d.below(TIPS) } else { d.below(TWIGS) };
        let k = d.within(0.93, 1.12);
        // Spun about the twig a little, so that no two look alike.
        let f = Frame::of(q.f.along, turned(q.f.up, q.f.along, 0.25 * d.bell()));
        let thick = [1.6, 1.05, 0.85][q.order as usize];
        made.put(
            &format!("twig {i}"),
            &format!("twig{kind}"),
            "bark",
            place(at, Some(f), Some(vec3(k * thick, k * thick, k))),
        );
        if !(q.bare && d.unit() < 0.6) {
            let shade = noise(q.at.x * 5.0, q.at.y * 5.0, q.at.z * 5.0) + 0.35 * d.bell();
            let green = if q.tip && d.unit() < 0.45 {
                "c"
            } else if shade > 0.0 {
                "b"
            } else {
                "a"
            };
            made.put(
                &format!("needles {i}"),
                &format!("needles{kind}"),
                &format!("needles {green}"),
                place(at, Some(f), Some(vec3(k, k, k))),
            );
        }
        let open = q.at.z > above(q.at) - 0.07;
        let heap = noise(q.at.x * 8.0, q.at.y * 8.0, q.at.z * 8.0 + 40.0) + 0.15 * d.bell();
        if q.f.along.z < 0.8 && heap > if open { -0.05 } else { 0.50 } {
            let b = (0.85 + 0.6 * heap).clamp(0.55, 1.25) * d.within(0.85, 1.15);
            let mid = at + q.f.along * (0.5 * PIECE) + Z * (0.0055 + 0.002 * b);
            let f = Frame::of(q.f.along * if d.unit() < 0.5 { 1.0 } else { -1.0 }, Z);
            made.put(
                &format!("snow {i}"),
                &format!("snow{}", d.below(CLUMPS)),
                "snow",
                place(
                    mid,
                    Some(f),
                    Some(vec3(b, b * d.within(0.85, 1.2), b * d.within(0.9, 1.15))),
                ),
            );
        }
    }
    let mut trunk = Mesh::default();
    let line: Vec<Vec3> = (0..400)
        .map(|i| {
            let t = i as f64 / 399.0;
            Z * (HIGH * t * 0.95 - 0.03)
                + vec3(noise(t * 3.0, 0.0, 1.0), noise(t * 3.0, 5.0, 1.0), 0.0) * 0.006
        })
        .collect();
    let radii: Vec<f64> = (0..400)
        .map(|i| mix(0.021, 0.003, i as f64 / 399.0) + 0.006 * (-(i as f64) / 14.0).exp())
        .collect();
    bar(&mut trunk, &line, &radii, 160);
    // Bark: plates with cracks between them, up and down.
    for (p, n) in trunk.p.iter_mut().zip(&trunk.n) {
        let a = n.y.atan2(n.x);
        let (s, c) = (4.0 * a).sin_cos();
        let crack = noise(2.2 * c + 3.0, 2.2 * s, p.z * 34.0)
            .abs()
            .min(noise(3.1 * c, 3.1 * s + 7.0, p.z * 60.0).abs() * 1.4);
        let r = p.x.hypot(p.y);
        *p = *p
            + *n * (0.09 * r * (ease(0.0, 0.28, crack) - 1.0)
                + 0.03 * r * noise(9.0 * c, 9.0 * s, p.z * 160.0));
    }
    trunk.n.clear();
    made.mesh("trunk", &trunk);
    made.put("trunk", "trunk", "bark", place(foot, None, None));

    lights(made, d, &all, foot);
}

fn lights(made: &mut Made, d: &mut Dice, all: &[Piece], foot: Vec3) {
    let out = |p: Vec3| p.x.hypot(p.y) / reach(p.z / HIGH);
    let some = |lo: f64, hi: f64| {
        all.iter().filter(|q| (lo..hi).contains(&out(q.at))).copied().collect::<Vec<_>>()
    };
    let mut taken = vec![];
    let mut spots = spread(d, some(0.66, 9.0), 0.062, 210, &mut taken);
    spots.extend(spread(d, some(0.2, 0.6), 0.085, 90, &mut taken));
    let mut socket = Mesh::default();
    bar(
        &mut socket,
        &[-0.0140, -0.0136, -0.0070, -0.0048, -0.0030].map(|z| Z * z),
        &[0.0004, 0.0024, 0.0030, 0.0034, 0.0030],
        20,
    );
    made.mesh("socket", &socket);
    let mut bulbs = vec![];
    for (i, q) in spots.iter().enumerate() {
        let side = if d.unit() < 0.5 { 1.0 } else { -1.0 };
        let at = foot + q.at + q.f.side * (0.012 * side) + Z * d.within(0.010, 0.022);
        let up = (Z + d.way() * 0.75).normalized();
        made.ball(&format!("lamp {i}"), at, 0.0042, &format!("lamp {}", 1 + d.below(3)));
        made.put(&format!("socket {i}"), "socket", "wire", place(at, Some(Frame::of(up, X)), None));
        bulbs.push(at - up * 0.0138);
    }
    // One wire goes from each to the nearest that has none yet.
    let mut left: Vec<usize> = (1..bulbs.len()).collect();
    let (mut here, mut wires) = (0, Mesh::default());
    while !left.is_empty() {
        let cost =
            |k: usize| (bulbs[k] - bulbs[here]).length() + 0.5 * (bulbs[k].z - bulbs[here].z).abs();
        let best =
            (0..left.len()).min_by(|&a, &b| cost(left[a]).total_cmp(&cost(left[b]))).unwrap_or(0);
        let next = left.swap_remove(best);
        let (a, b) = (bulbs[here], bulbs[next]);
        let far = (a - b).length();
        if far < 0.28 {
            let line: Vec<Vec3> = (0..=16)
                .map(|k| {
                    let t = k as f64 / 16.0;
                    let loose = vec3(
                        noise(here as f64, t * 3.0, 0.3),
                        noise(here as f64, t * 3.0, 7.3),
                        0.0,
                    ) * (0.012 * (PI * t).sin());
                    a * (1.0 - t) + b * t + loose - Z * (0.35 * far * t * (1.0 - t))
                })
                .collect();
            bar(&mut wires, &line, &[0.0009; 17], 8);
        }
        here = next;
    }
    made.mesh("wires", &wires);
    made.put("wires", "wires", "wire", place(Vec3::default(), None, None));

    // The end of the string was left on the snow, still lit.
    const LEFT: [[f64; 2]; 7] = [
        [-0.62, -0.10],
        [-0.46, -0.44],
        [-0.06, -0.62],
        [0.34, -0.56],
        [0.66, -0.30],
        [1.02, -0.20],
        [1.44, 0.10],
    ];
    let mut line = vec![];
    for i in 0..=120 {
        let t = i as f64 / 120.0 * (LEFT.len() - 1) as f64;
        let k = (t as usize).min(LEFT.len() - 2);
        let of = |k: usize, c: usize| LEFT[k.min(LEFT.len() - 1)][c];
        // A curve through all of them.
        let u = t - k as f64;
        let at = |c: usize| {
            let (a, b, e, f) = (of(k.saturating_sub(1), c), of(k, c), of(k + 1, c), of(k + 2, c));
            b + 0.5
                * u
                * (e - a + u * (2.0 * a - 5.0 * b + 4.0 * e - f + u * (3.0 * (b - e) + f - a)))
        };
        let (x, y) =
            (at(0) + 0.012 * noise(t * 2.7, 0.0, 1.0), at(1) + 0.03 * noise(t * 2.1, 4.0, 1.0));
        line.push(vec3(x, y, super::canyon::Ground::height(x, y) + 0.0012));
        if i % 7 == 3 {
            let lamp = *line.last().unwrap_or(&foot) + Z * 0.0085;
            let along = (lamp - line[line.len() - 2]).normalized();
            made.ball(
                &format!("lamp on snow {i}"),
                lamp,
                0.0042,
                &format!("lamp {}", 1 + d.below(3)),
            );
            made.put(
                &format!("socket on snow {i}"),
                "socket",
                "wire",
                place(lamp, Some(Frame::of((along + Z * 0.6).normalized(), Z)), None),
            );
        }
    }
    let mut string = Mesh::default();
    bar(&mut string, &line, &[0.0010; 121], 8);
    made.mesh("string", &string);
    made.put("string", "string", "wire", place(Vec3::default(), None, None));

    // Blown glass and cut crystal, where there is room to hang.
    made.mesh("blown", &blown());
    made.mesh("drop", &drop());
    let mut cap = Mesh::default();
    bar(
        &mut cap,
        &[-0.0022, -0.002, 0.0045, 0.0060, 0.0066].map(|z| Z * z),
        &[0.0001, 0.0060, 0.0056, 0.0048, 0.0001],
        28,
    );
    let ring: Vec<Vec3> = (0..=20)
        .map(|i| {
            let a = TAU * i as f64 / 20.0;
            vec3(0.0032 * a.sin(), 0.0, 0.0092 - 0.0032 * a.cos())
        })
        .collect();
    bar(&mut cap, &ring, &[0.00045; 21], 10);
    made.mesh("cap", &cap);
    const KINDS: [&str; 16] = [
        "ruby", "gold", "silver", "ruby", "gold", "ruby", "drop", "ruby", "gold", "ruby", "silver",
        "gold", "ruby", "blown", "ruby", "gold",
    ];
    let mut tips: Vec<Piece> =
        all.iter().filter(|q| q.tip && out(q.at) > 0.62 && q.at.z < 0.9 * HIGH).copied().collect();
    (1..tips.len()).rev().for_each(|i| tips.swap(i, d.below(i + 1)));
    let mut hung: Vec<(Vec3, f64)> = vec![];
    for q in tips {
        let r = [0.021, 0.025, 0.029, 0.034][d.below(4)] * mix(1.1, 0.75, q.at.z / HIGH);
        let from = q.at + q.f.along * (0.7 * PIECE);
        let c = from - Z * (r + 0.021);
        let low =
            c.z - r * if KINDS[(hung.len() + 1) % KINDS.len()] == "drop" { 1.95 } else { 1.0 };
        let clear = low > 0.035
            && hung.iter().all(|h| (h.0 - c).length() > h.1 + r + 0.055)
            && taken.iter().all(|&l| (l - c).length() > r + 0.02)
            && all.iter().filter(|o| (o.at - c).length() < r + 0.004).count() < 2;
        if !clear {
            continue;
        }
        hung.push((c, r));
        let (i, kind, at) = (hung.len(), KINDS[hung.len() % KINDS.len()], foot + c);
        match kind {
            "gold" => made.ball(&format!("ball {i}"), at, r, "gold ball"),
            "blown" | "drop" => {
                let f = Frame::of(Z, turned(Y, Z, d.within(0.0, 1.5)));
                made.put(
                    &format!("{kind} {i}"),
                    kind,
                    if kind == "blown" { "clear glass" } else { "crystal" },
                    place(at, Some(f), Some(vec3(r, r, r))),
                );
            }
            _ => {
                made.ball(&format!("ball {i}"), at, r, &format!("{kind} glass"));
                made.ball(&format!("ball {i} silver"), at, r - 0.0008, "silver");
            }
        }
        made.put(
            &format!("cap {i}"),
            "cap",
            "cap",
            place(at + Z * r, Some(Frame::of(Z, turned(Y, Z, d.within(0.0, 3.0)))), None),
        );
        let mut hook = Mesh::default();
        let z = at + Z * (r + 0.0122);
        let e = foot + from;
        bar(
            &mut hook,
            &[z, z * 0.6 + e * 0.4 + X * 0.0015, e + Z * 0.003, e + X * 0.002 - Z * 0.001],
            &[0.0004; 4],
            8,
        );
        made.mesh(&format!("hook{i}"), &hook);
        made.put(
            &format!("hook {i}"),
            &format!("hook{i}"),
            "cap",
            place(Vec3::default(), None, None),
        );
        if hung.len() == 62 {
            break;
        }
    }

    made.mesh("star", &star(0.088, 0.037, 0.022));
    let peak = foot + Z * (HIGH * 1.02 + 0.092);
    made.put("star", "star", "crystal", place(peak, Some(Frame::of(Z, turned(Y, Z, 0.3))), None));
    made.ball("star lamp", peak, 0.010, "star lamp");
    let mut stem = Mesh::default();
    bar(
        &mut stem,
        &[-0.0365, -0.0375, -0.044, -0.052, -0.06, -0.115, -0.1155].map(|z| Z * z),
        &[0.0001, 0.0065, 0.0080, 0.0050, 0.0055, 0.0115, 0.0105],
        40,
    );
    made.mesh("stem", &stem);
    made.put("star stem", "stem", "cap", place(peak, None, None));
}

pub fn materials() -> String {
    let glass = |a: &str| format!(r#"{{"glass":{{"index":1.5,"absorption":{{"points":{a}}}}}}}"#);
    let green = |r: f64, g: f64, b: f64| {
        format!(r#"{{"glossy":{{"color":{{"rgb":[{r},{g},{b}]}},"index":1.45,"roughness":0.3}}}}"#)
    };
    // Some 460 cd each: like an LED bulb of 50 W.
    let lamp = |kelvin: f64, candela: f64, r: f64| {
        format!(
            r#"{{"light":{{"light":{{"color":{{"blackbody":{kelvin}}},"nits":{:.0}}}}}}}"#,
            0.65 * candela / (PI * r * r)
        )
    };
    [
        ("needles a", green(0.040, 0.135, 0.055)),
        ("needles b", green(0.060, 0.185, 0.066)),
        ("needles c", green(0.110, 0.270, 0.085)),
        ("bark", r#"{"matte":{"color":{"rgb":[0.085,0.062,0.036]}}}"#.into()),
        ("snow", r#"{"glossy":{"color":{"points":[[380,0.95],[500,0.95],[600,0.935],[700,0.90],[780,0.87]]},"index":1.31,"roughness":0.12}}"#.into()),
        ("wire", r#"{"glossy":{"color":{"rgb":[0.012,0.035,0.016]},"roughness":0.25}}"#.into()),
        ("ruby glass", glass("[[380,1100],[480,1700],[560,1700],[585,800],[610,60],[700,10]]")),
        ("silver glass", r#"{"glass":{"index":1.5}}"#.into()),
        ("clear glass", r#"{"glass":{"index":1.5}}"#.into()),
        ("crystal", r#"{"glass":{"kind":"flint"}}"#.into()),
        ("silver", r#"{"metal":{"kind":"silver","roughness":0.004}}"#.into()),
        ("gold ball", r#"{"metal":{"kind":"gold","roughness":0.03}}"#.into()),
        ("cap", r#"{"metal":{"kind":"gold","roughness":0.18}}"#.into()),
        ("lamp 1", lamp(2900.0, 290.0, 0.0042)),
        ("lamp 2", lamp(3050.0, 460.0, 0.0042)),
        ("lamp 3", lamp(3200.0, 690.0, 0.0042)),
        ("star lamp", lamp(3600.0, 700.0, 0.010)),
    ]
    .map(|(name, m)| format!(r#""{name}":{m}"#))
    .join(",\n")
}
