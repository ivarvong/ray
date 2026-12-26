//! A fir 10 m tall: trunk, whorls of boughs, sprays of twigs with needles at true size, one load
//! of snow to a bough, bulbs on strings, glass balls, a star. Metres, z up, foot at the origin.
use crate::build::*;
use crate::kit::*;
use crate::vector::{vec3, Vec3};
use std::f64::consts::{PI, TAU};
use std::io::Write;
use std::path::{Path, PathBuf};
fn v(x: f64, y: f64, z: f64) -> Vec3 {
    vec3(x, y, z)
}
fn lerp(a: Vec3, b: Vec3, t: f64) -> Vec3 {
    a * (1.0 - t) + b * t
}

const HIGH: f64 = 9.96; // to the tip of the leader; the star's top is at 10.4
const WIDE: f64 = 3.50; // how far the lowest boughs reach
/// How far out the outline is at a height.
fn reach(z: f64) -> f64 {
    let t = (z / HIGH).clamp(0.0, 1.0);
    WIDE * (1.0 - t).powf(0.88) * (1.0 - 0.10 * ease(0.10, 0.0, t)) + 0.03
}

// ------------------------------------------------------------------ sprays: a side branch with its twigs
/// One needle: a bent blade with a ridge, three-sided.
fn needle(m: &mut Mesh, at: Vec3, go: Vec3, up: Vec3, long: f64, half: f64, bend: Vec3) {
    let f = Frame::of(go, up);
    let first = m.p.len() as u32;
    for (t, w) in [(0.0, 0.55), (0.55, 1.0)] {
        let c = at + go * (long * t) + bend * (long * t * t);
        for (x, y, nx, ny) in
            [(1.0, 0.0, 0.75, 0.55), (-1.0, 0.0, -0.75, 0.55), (0.0, -0.45, 0.0, -1.0)]
        {
            m.point(
                c + f.side * (x * half * w) + f.up * (y * half * w),
                (f.side * nx + f.up * ny).normalized(),
            );
        }
    }
    let e = m.point(at + go * long + bend * long, f.up);
    for k in 0..3u32 {
        let n = (k + 1) % 3;
        let (a, b, c, d) = (first + k, first + n, first + 3 + n, first + 3 + k);
        m.t.push([a, b, c]);
        m.t.push([a, c, d]);
        m.t.push([d, c, e]);
    }
}
/// A twig with its needles, along a curve; `level` 0 is the spray's own stem.
fn twig(
    d: &mut Dice,
    green: &mut Mesh,
    wood: &mut Mesh,
    from: Vec3,
    go: Vec3,
    long: f64,
    level: u32,
) {
    let n = ((long / 0.03).ceil() as usize).max(3);
    let mut line = vec![from];
    let mut w = go.normalized();
    let sway = d.within(0.0, 99.0);
    for i in 0..n {
        let f = i as f64 / n as f64;
        // It droops a little and its end turns up.
        let l = long / n as f64;
        w = (w
            + Z * (l * mix(-0.55, 1.15, f))
            + v(
                noise(sway, i as f64 * 0.35, 0.0),
                noise(sway, i as f64 * 0.35, 9.0),
                0.5 * noise(sway, i as f64 * 0.35, 5.0),
            ) * (l * 1.6))
            .normalized();
        line.push(*line.last().unwrap() + w * l);
    }
    let r0 = 0.0011 + 0.0042 * long;
    let at = |f: f64| {
        let x = (f * n as f64).min(n as f64 - 1e-6);
        let i = x as usize;
        (lerp(line[i], line[i + 1], x - i as f64), (line[i + 1] - line[i]).normalized())
    };
    {
        let first = wood.p.len() as u32;
        let k = 5u32;
        for i in 0..=n {
            let q = Frame::of((line[(i + 1).min(n)] - line[i.saturating_sub(1)]).normalized(), Z);
            let r = mix(r0, 0.0010, i as f64 / n as f64);
            for j in 0..k {
                let (s, c) = (TAU * j as f64 / k as f64).sin_cos();
                let o = q.side * c + q.up * s;
                wood.point(line[i] + o * r, o);
            }
        }
        for i in 0..n as u32 {
            for j in 0..k {
                let (a, b) = (first + i * k + j, first + i * k + (j + 1) % k);
                wood.t.push([a, b, b + k]);
                wood.t.push([a, b + k, a + k]);
            }
        }
    }
    // Needles: combed out to both sides and over the top, few below.
    let bare = if level == 0 { 0.10 } else { 0.0 };
    let many = (long * (1.0 - bare) * 430.0) as usize;
    for i in 0..many {
        let f = bare + (1.0 - bare) * (i as f64 + d.unit()) / many as f64;
        let (p, w) = at(f);
        let q = Frame::of(w, Z);
        let a = i as f64 * 2.39996 + d.within(-0.3, 0.3);
        let (mut s, mut u) = (a.cos(), a.sin());
        if u < -0.25 {
            if d.unit() < 0.65 {
                continue;
            }
            u *= 0.7;
        }
        s *= 1.7;
        let l = s.hypot(u);
        s /= l;
        u /= l;
        let out = q.side * s + q.up * u;
        let lean = (mix(47.0, 24.0, u.max(0.0)) * mix(1.0, 0.45, ease(0.90, 1.0, f))
            + 6.0 * d.bell())
        .to_radians();
        let g = out * lean.sin() + w * lean.cos();
        let long =
            d.within(0.034, 0.050) * mix(1.0, 0.72, u.max(0.0)) * mix(1.0, 0.75, ease(0.9, 1.0, f));
        needle(
            green,
            p,
            g.normalized(),
            if u > 0.6 { -w } else { q.up },
            long,
            d.within(0.00155, 0.00195),
            Z * d.within(-0.03, 0.22) + w * d.within(0.0, 0.22),
        );
    }
    if level < 2 {
        let step = 0.078 + 0.050 * long;
        let mut f = (0.10 + 0.35 * step / long).min(0.4);
        let mut s = if d.unit() < 0.5 { 1.0 } else { -1.0 };
        while f < 0.96 {
            let (p, w) = at(f);
            let q = Frame::of(w, Z);
            let left = long * (1.0 - f);
            let l = left * d.within(0.46, 0.70) + d.within(0.012, 0.045);
            let l = l.min(long * 0.48);
            if l > 0.028 && d.unit() < 0.93 {
                let a = (d.within(46.0, 60.0) - 8.0 * f).to_radians();
                let g = q.side * (s * a.sin()) + w * a.cos() + Z * d.within(-0.16, 0.10);
                twig(d, green, wood, p, g, l, level + 1);
            }
            s = -s;
            f += step * 0.5 * d.within(0.8, 1.2) / long * if level == 0 { 1.0 } else { 1.15 };
        }
    }
}
const SIZES: [f64; 5] = [0.13, 0.23, 0.38, 0.58, 0.84];
const KINDS: usize = 5;

// ------------------------------------------------------------------ boughs
struct Bough {
    line: Vec<Vec3>,
    long: f64,
    r: f64,
    whole: bool,
    a: f64,
    h: f64,
    seed: f64,
}
impl Bough {
    fn at(&self, f: f64) -> (Vec3, Vec3) {
        let n = self.line.len() - 1;
        let x = (f.clamp(0.0, 1.0) * n as f64).min(n as f64 - 1e-6);
        let i = x as usize;
        (
            lerp(self.line[i], self.line[i + 1], x - i as f64),
            (self.line[i + 1] - self.line[i]).normalized(),
        )
    }
}
/// How long the side branches are at f along a bough of this length.
fn side_long(long: f64, f: f64) -> f64 {
    (0.50 * long * (1.0 - f) + 0.15).min(0.86).min(0.42 * long + 0.06) * ease(-0.05, 0.30, f)
}
fn grow(d: &mut Dice) -> Vec<Bough> {
    let mut all = vec![];
    let mut z = 0.86;
    let mut turn = d.within(0.0, TAU);
    let mut k = 0;
    while z < HIGH - 0.42 {
        let t = z / HIGH;
        let gap = mix(0.46, 0.21, t.powf(0.8));
        let n = if t < 0.45 {
            11
        } else if t < 0.65 {
            9
        } else if t < 0.85 {
            7
        } else {
            6
        };
        turn += 2.399 + d.within(-0.2, 0.2);
        let mut some: Vec<(f64, f64, f64, bool)> = (0..n)
            .map(|i| {
                (
                    TAU * i as f64 / n as f64 + d.within(-0.13, 0.13),
                    d.within(-0.035, 0.035),
                    d.within(0.93, 1.06),
                    true,
                )
            })
            .collect();
        // Short ones between the whorls fill the dark inside.
        some.extend((0..if t < 0.8 { 10 } else { 5 }).map(|i| {
            (
                TAU * (i as f64 + 0.5) / 10.0 + d.within(-0.25, 0.25),
                gap * d.within(0.22, 0.80),
                d.within(0.52, 0.93),
                false,
            )
        }));
        for (a, dz, part, whole) in some {
            let h = z + dz;
            let t = h / HIGH;
            let a = turn + a;
            let want = reach(h - 0.10) * part;
            // The slope it leaves the trunk with, its sag under the load, and how its end turns up.
            let e0 = mix(6.0, 50.0, t.powf(1.5)) + 4.0 * d.bell();
            let sag = mix(34.0, 14.0, t);
            let up = mix(30.0, 20.0, t);
            let sway = d.within(0.0, 99.0);
            let shape = |long: f64| {
                let n = 40;
                let mut p = Z * h;
                let mut l = vec![p];
                for i in 0..n {
                    let f = (i as f64 + 0.5) / n as f64;
                    let e = (e0 - sag * ease(0.0, 0.55, f) + up * ease(0.62, 1.05, f)).to_radians();
                    let b = a + 0.16 * noise(sway, f * 2.4, 0.0);
                    p = p + v(b.cos() * e.cos(), b.sin() * e.cos(), e.sin()) * (long / n as f64);
                    l.push(p);
                }
                l
            };
            let far = |l: &Vec<Vec3>| {
                let q = l[l.len() - 1];
                q.x.hypot(q.y)
            };
            // The spray at its end adds to it.
            let end = 0.13;
            let mut long = want;
            for _ in 0..4 {
                long *= (want - end).max(0.06) / far(&shape(long));
            }
            let line = shape(long);
            all.push(Bough { r: 0.0045 + 0.0125 * long, line, long, whole, a, h, seed: sway });
        }
        z += gap;
        k += 1;
    }
    eprintln!("{k} whorls, {} boughs", all.len());
    all
}

// ------------------------------------------------------------------ snow
/// The load on a bough: a long loaf that lies along it, with fingers on its side branches.
struct Load {
    from: f64,
    to: f64,
    wide: f64,
    tall: f64,
}
/// Half width to each side and height at u, 0 to 1 along the load.
fn loaf(b: &Bough, l: &Load, u: f64, side: f64) -> (f64, f64) {
    let s = (l.from + (l.to - l.from) * u) * b.long;
    let ends = (1.0 - (1.0 - u / 0.16).max(0.0).powi(2)).max(0.0).sqrt()
        * (1.0 - ((u - 0.35) / 0.65).max(0.0).powf(2.4)).max(0.0).powf(0.62);
    let w = l.wide
        * ends
        * (1.0
            + 0.30 * noise(b.seed + side * 7.0, s * 6.5, 3.0)
            + 0.20 * noise(b.seed + side * 3.0, s * 14.0, 8.0));
    let t = l.tall
        * ends.powf(0.8)
        * (1.0 + 0.34 * noise(b.seed, s * 4.2, 21.0) + 0.14 * noise(b.seed, s * 11.0, 31.0));
    (w.max(0.0), t.max(0.0))
}
/// One ridge of snow along a line: places, half widths to its left and right, height.
type Ridge = Vec<(Vec3, f64, f64, f64)>;
/// All the ridges of one bough as one body: they run into each other as settled snow does.
fn fuse(ridges: &[(Ridge, f64)], h: f64, seed: f64) -> Mesh {
    let (mut lo, mut hi) = (v(9e9, 9e9, 9e9), v(-9e9, -9e9, -9e9));
    for (r, _) in ridges {
        for (p, l, q, t) in r {
            let e = l.max(*q) + 0.05;
            lo = v(lo.x.min(p.x - e), lo.y.min(p.y - e), lo.z.min(p.z - 0.05 - 0.45 * e));
            hi = v(hi.x.max(p.x + e), hi.y.max(p.y + e), hi.z.max(p.z + t + 0.05));
        }
    }
    let n = [
        ((hi.x - lo.x) / h) as usize + 2,
        ((hi.y - lo.y) / h) as usize + 2,
        ((hi.z - lo.z) / h) as usize + 2,
    ];
    let far = 0.06f32;
    let mut all = vec![far; n[0] * n[1] * n[2]];
    let mut one = vec![far; all.len()];
    for (r, droop) in ridges {
        one.fill(far);
        for w in r.windows(2) {
            let ((a, l0, r0, t0), (b, l1, r1, t1)) = (w[0], w[1]);
            let flat = v(b.x - a.x, b.y - a.y, 0.0);
            let len = flat.length().max(1e-6);
            let go = flat * (1.0 / len);
            let side = v(go.y, -go.x, 0.0);
            let e = l0.max(r0).max(l1).max(r1) + 0.045;
            let top = t0.max(t1) + 0.045;
            let of = |x: f64, lo: f64, n: usize| (((x - lo) / h).max(0.0) as usize).min(n - 1);
            let (x0, x1, y0, y1) = (
                of(a.x.min(b.x) - e, lo.x, n[0]),
                of(a.x.max(b.x) + e, lo.x, n[0]),
                of(a.y.min(b.y) - e, lo.y, n[1]),
                of(a.y.max(b.y) + e, lo.y, n[1]),
            );
            for j in y0..=y1 {
                for i in x0..=x1 {
                    let q = v(lo.x + i as f64 * h - a.x, lo.y + j as f64 * h - a.y, 0.0);
                    let s = q.dot(go);
                    let u = (s / len).clamp(0.0, 1.0);
                    let x = q.dot(side);
                    let over = s - u * len;
                    let (wide, t) = (
                        if x > 0.0 { mix(r0, r1, u) } else { mix(l0, l1, u) }.max(0.010),
                        mix(t0, t1, u).max(0.007),
                    );
                    let r = x.hypot(over);
                    if r > wide + 0.045 {
                        continue;
                    }
                    let c = mix(a.z, b.z, u) - droop * r - 0.5 * r * r;
                    for k in of(c - 0.07, lo.z, n[2])..=of(c + top, lo.z, n[2]) {
                        let dz = lo.z + k as f64 * h - c;
                        let t = if dz > 0.0 { t } else { 0.012 + 0.10 * t };
                        let (p, q) = (r / wide, dz.abs() / t);
                        let m = p.hypot(q);
                        let d = if m < 0.05 {
                            -t.min(wide)
                        } else {
                            m * (m - 1.0) / (p / wide).hypot(q / t).max(1e-6)
                        };
                        let o = &mut one[(k * n[1] + j) * n[0] + i];
                        *o = o.min(d as f32);
                    }
                }
            }
        }
        let k = 0.050f32;
        for (o, d) in all.iter_mut().zip(&one) {
            let e = (k - (*o - *d).abs()).max(0.0) / k;
            *o = (o.min(*d) - e * e * k * 0.25).min(far);
        }
    }
    for k in 0..n[2] {
        for j in 0..n[1] {
            for i in 0..n[0] {
                let o = &mut all[(k * n[1] + j) * n[0] + i];
                if o.abs() < 0.03 {
                    let p = lo + v(i as f64, j as f64, k as f64) * h;
                    *o += (0.012 * noise(p.x * 6.0 + seed, p.y * 6.0, p.z * 6.0)
                        + 0.0030 * noise(p.x * 15.0 + seed, p.y * 15.0, p.z * 15.0))
                        as f32;
                }
            }
        }
    }
    crate::nets::net_grid(&all, n, lo, h)
}
fn faces(m: &mut Mesh) {
    m.n = vec![v(0.0, 0.0, 0.0); m.p.len()];
    for t in &m.t {
        let [a, b, c] = t.map(|i| i as usize);
        let g = (m.p[b] - m.p[a]).cross(m.p[c] - m.p[a]);
        for i in [a, b, c] {
            m.n[i] = m.n[i] + g;
        }
    }
    for n in &mut m.n {
        *n = if n.length() > 0.0 { n.normalized() } else { Z };
    }
}

// ------------------------------------------------------------------ writing
struct Out {
    to: PathBuf,
    objects: Vec<String>,
}
impl Out {
    fn mesh(&self, name: &str, m: &Mesh) {
        let mut f = std::io::BufWriter::with_capacity(
            1 << 20,
            std::fs::File::create(self.to.join(format!("{name}.obj"))).unwrap(),
        );
        for p in &m.p {
            writeln!(f, "v {:.5} {:.5} {:.5}", p.x, p.y, p.z).unwrap();
        }
        for n in &m.n {
            writeln!(f, "vn {:.3} {:.3} {:.3}", n.x, n.y, n.z).unwrap();
        }
        for t in &m.t {
            let [a, b, c] = t.map(|i| i as usize);
            let g = (m.p[b] - m.p[a]).cross(m.p[c] - m.p[a]);
            let [a, b, c] =
                if g.dot(m.n[a] + m.n[b] + m.n[c]) < 0.0 { [a, c, b] } else { [a, b, c] }
                    .map(|i| i + 1);
            writeln!(f, "f {a}//{a} {b}//{b} {c}//{c}").unwrap();
        }
    }
    fn put(&mut self, name: &str, mesh: &str, material: &str, at: Vec3, f: Option<Frame>, k: f64) {
        let turn = f
            .map(|f| {
                let (a, d) = turn(&f);
                format!(
                    r#","turns":[{{"axis":[{:.5},{:.5},{:.5}],"degrees":{:.3}}}]"#,
                    a.x, a.y, a.z, d
                )
            })
            .unwrap_or_default();
        self.objects.push(format!(r#"{{"name":"fir-{name}","shape":{{"obj":"@/{mesh}.obj"}},"material":"fir-{material}","place":[{{"move_to":[{:.5},{:.5},{:.5}],"scale":[{k:.4},{k:.4},{k:.4}]{turn}}}]}}"#, at.x, at.y, at.z));
    }
    fn ball(&mut self, name: &str, at: Vec3, r: f64, material: &str) {
        self.objects.push(format!(r#"{{"name":"fir-{name}","shape":{{"sphere":{{"center":[{:.5},{:.5},{:.5}],"radius":{r:.5}}}}},"material":"fir-{material}"}}"#, at.x, at.y, at.z));
    }
}
/// Places no two of which are nearer than `apart`, taken in chance order.
fn spread<T: Clone>(
    d: &mut Dice,
    from: &[(Vec3, T)],
    apart: &dyn Fn(Vec3) -> f64,
    most: usize,
) -> Vec<(Vec3, T)> {
    let mut o: Vec<usize> = (0..from.len()).collect();
    for i in (1..o.len()).rev() {
        o.swap(i, d.below(i + 1));
    }
    let mut out: Vec<(Vec3, T)> = vec![];
    for i in o {
        let p = from[i].0;
        let r = apart(p);
        if out.iter().all(|q| (q.0 - p).length() >= r) {
            out.push(from[i].clone());
            if out.len() == most {
                break;
            }
        }
    }
    out
}

pub fn write(to: &Path) {
    let mut o = Out { to: to.into(), objects: vec![] };
    std::fs::create_dir_all(&o.to).unwrap();
    // Sprays, each size in a few kinds. As a mesh they grow along z, with y up.
    let turn_up = |m: &mut Mesh| {
        let g = |p: Vec3| v(-p.y, p.z, p.x);
        for p in &mut m.p {
            *p = g(*p);
        }
        for n in &mut m.n {
            *n = g(*n);
        }
    };
    let mut tris = 0;
    let mut made: Vec<(String, Mesh)> = vec![];
    std::thread::scope(|s| {
        let mut h = vec![];
        for (i, l) in SIZES.iter().enumerate() {
            for k in 0..KINDS {
                h.push(s.spawn(move || {
                    let mut d = Dice(900 + (i * KINDS + k) as u64);
                    let (mut g, mut w) = (Mesh::default(), Mesh::default());
                    twig(&mut d, &mut g, &mut w, v(0.0, 0.0, 0.0), v(1.0, 0.0, 0.06), *l, 0);
                    (i, k, g, w)
                }));
            }
        }
        for h in h {
            let (i, k, mut g, mut w) = h.join().unwrap();
            turn_up(&mut g);
            turn_up(&mut w);
            made.push((format!("green{i}{k}"), g));
            made.push((format!("twig{i}{k}"), w));
        }
    });
    for (_, m) in &made {
        tris += m.t.len();
    }
    std::thread::scope(|s| {
        for (n, m) in &made {
            let o = &o;
            s.spawn(move || o.mesh(n, m));
        }
    });
    eprintln!("sprays: {tris} triangles");
    let d = &mut Dice(20_261_225);
    let boughs = grow(d);
    // ---- wood: the trunk and the boughs.
    let mut wood = Mesh::default();
    {
        let line: Vec<Vec3> = (0..=160)
            .map(|i| {
                let t = i as f64 / 160.0;
                Z * mix(-0.5, HIGH - 0.35, t)
                    + v(noise(t * 4.0, 0.0, 1.0), noise(t * 4.0, 5.0, 1.0), 0.0) * 0.02
            })
            .collect();
        let k = 48u32;
        for (i, p) in line.iter().enumerate() {
            let t = i as f64 / 160.0;
            let r = mix(0.125, 0.012, t.powf(0.9)) + 0.05 * ease(0.08, 0.02, t);
            for j in 0..k {
                let (s, c) = (TAU * j as f64 / k as f64).sin_cos();
                let q = 1.0
                    + 0.05 * noise(c * 5.0, s * 5.0, p.z * 5.0)
                    + 0.05 * noise(c * 11.0, s * 11.0, p.z * 14.0);
                wood.point(*p + v(c, s, 0.0) * (r * q), v(c, s, 0.0));
            }
        }
        for i in 0..160u32 {
            for j in 0..k {
                let (a, b) = (i * k + j, i * k + (j + 1) % k);
                wood.t.push([a, b, b + k]);
                wood.t.push([a, b + k, a + k]);
            }
        }
    }
    for b in &boughs {
        let n = b.line.len();
        let first = wood.p.len() as u32;
        let k = 8u32;
        for i in 0..n {
            let q = Frame::of(
                (b.line[(i + 1).min(n - 1)] - b.line[i.saturating_sub(1)]).normalized(),
                Z,
            );
            let r = mix(b.r, 0.0022, i as f64 / (n - 1) as f64);
            for j in 0..k {
                let (s, c) = (TAU * j as f64 / k as f64).sin_cos();
                let e = q.side * c + q.up * s;
                wood.point(b.line[i] + e * r, e);
            }
        }
        for i in 0..n as u32 - 1 {
            for j in 0..k {
                let (a, b) = (first + i * k + j, first + i * k + (j + 1) % k);
                wood.t.push([a, b, b + k]);
                wood.t.push([a, b + k, a + k]);
            }
        }
    }
    // ---- sprays on the boughs.
    #[derive(Clone, Copy)]
    struct Side {
        at: Vec3,
        go: Vec3,
        long: f64,
        bough: usize,
        f: f64,
        s: f64,
    }
    let mut sides: Vec<Side> = vec![];
    for (i, b) in boughs.iter().enumerate() {
        let mut f = 0.16 + 0.05 * d.unit();
        let mut s = 1.0;
        let step = 0.046;
        while f < 0.985 {
            let (p, w) = b.at(f);
            let q = w.cross(Z).normalized();
            let l = side_long(b.long, f)
                * d.within(0.80, 1.12)
                * if d.unit() < 0.13 { d.within(1.25, 1.7) } else { 1.0 };
            let a = (mix(64.0, 42.0, f) + 9.0 * d.bell()).to_radians();
            let g = (q * (s * a.sin()) + w * a.cos() + Z * d.within(-0.46, 0.16)).normalized();
            if l > 0.05 {
                sides.push(Side { at: p, go: g, long: l, bough: i, f, s });
            }
            s = -s;
            f += step * d.within(0.8, 1.2) / b.long * mix(1.0, 0.8, f);
        }
        let (p, w) = b.at(1.0);
        sides.push(Side {
            at: p,
            go: w,
            long: (0.10 + 0.13 * b.long).min(0.42),
            bough: i,
            f: 1.0,
            s: 0.0,
        });
    }
    // The leader and its last small twigs.
    {
        let top = HIGH - 0.36;
        sides.push(Side {
            at: Z * top,
            go: v(0.02, 0.01, 1.0).normalized(),
            long: 0.36,
            bough: usize::MAX,
            f: 1.0,
            s: 0.0,
        });
        for i in 0..9 {
            let a = i as f64 * 2.4;
            let t = i as f64 / 9.0;
            sides.push(Side {
                at: Z * (top - 0.14 + 0.24 * t),
                go: v(a.cos(), a.sin(), mix(0.75, 1.7, t)).normalized(),
                long: mix(0.24, 0.11, t),
                bough: usize::MAX,
                f: 1.0,
                s: 0.0,
            });
        }
    }
    let mut n = 0;
    for q in &sides {
        let i = (0..SIZES.len())
            .min_by(|a, b| {
                (SIZES[*a] / q.long).ln().abs().total_cmp(&(SIZES[*b] / q.long).ln().abs())
            })
            .unwrap();
        let kind = d.below(KINDS);
        let k = q.long / SIZES[i];
        let up = turned(Z, q.go, 0.16 * d.bell());
        let f = Frame::of(q.go, up);
        let shade = noise(q.at.x * 1.7, q.at.y * 1.7, q.at.z * 1.7) + 0.4 * d.bell();
        let tone = shade * 0.6 + 2.4 * (q.at.x.hypot(q.at.y) / reach(q.at.z) - 0.72);
        let green = if tone > 0.52 {
            "c"
        } else if tone > 0.02 {
            "b"
        } else {
            "a"
        };
        // Needles stay the size they are: only small steps of scale.
        o.put(
            &format!("green {n}"),
            &format!("green{i}{kind}"),
            &format!("needles {green}"),
            q.at,
            Some(f),
            k,
        );
        o.put(&format!("twig {n}"), &format!("twig{i}{kind}"), "bark", q.at, Some(f), k);
        n += 1;
    }
    eprintln!("{n} sprays");
    // ---- snow.
    let mut snow = Mesh::default();
    let mut loads: Vec<Option<Load>> = vec![];
    let mut jobs: Vec<(Vec<(Ridge, f64)>, f64)> = vec![];
    for (i, b) in boughs.iter().enumerate() {
        // Only what sticks out from under the tier above it caught any.
        let shed = 0.5 + 0.5 * noise(b.a.cos() * 2.2, b.a.sin() * 2.2, b.h * 1.3) + 0.22 * d.bell();
        let luck = d.unit();
        let sun = 165.0f64.to_radians();
        let faces = (b.a - sun).cos();
        if (faces < 0.40 && d.unit() > 0.05)
            || shed < 0.24
            || b.long < 0.2
            || (!b.whole && (luck < 0.88 || b.long < 0.6 * reach(b.h)))
            || (b.whole && luck < if b.h > 6.5 { 0.62 } else { 0.48 })
        {
            loads.push(None);
            continue;
        }
        let heavy = d.within(0.0, 1.0).powf(1.3);
        let full = d.unit() < 0.45;
        let size = (b.long / 2.6).powf(0.62);
        let from = if full { d.within(0.48, 0.60) } else { d.within(0.60, 0.74) };
        let to = d.within(0.89, 0.96);
        let l = Load {
            from,
            to,
            wide: 0.235 * size * mix(0.55, 1.10, heavy),
            tall: 0.215 * size * mix(0.65, 1.10, heavy) * d.within(0.8, 1.2),
        };
        let mut ridges: Vec<(Ridge, f64)> = vec![];
        {
            let n = (((l.to - l.from) * b.long / 0.07) as usize).max(8);
            ridges.push((
                (0..=n)
                    .map(|i| {
                        let u = i as f64 / n as f64;
                        let (r, t) = loaf(b, &l, u, 1.0);
                        (
                            b.at(l.from + (l.to - l.from) * u).0 + Z * 0.042,
                            loaf(b, &l, u, -1.0).0,
                            r,
                            t,
                        )
                    })
                    .collect(),
                0.24,
            ));
        }
        // Fingers out along some of the side branches.
        for q in sides
            .iter()
            .filter(|q| q.bough == i && q.f > l.from + 0.04 && q.f < l.to - 0.02 && q.long > 0.16)
        {
            let u = (q.f - l.from) / (l.to - l.from);
            let (w, t) = loaf(b, &l, u, q.s);
            let pick = 0.5 + 0.5 * noise(b.seed, q.f * 9.0, q.s * 4.0 + 50.0) + 0.20 * d.bell();
            if pick < 0.70 || t < 0.02 {
                continue;
            }
            let long = (w * 0.9 + q.long * d.within(0.12, 0.46)).min(q.long * 0.88);
            let tall = (t * 0.66).min(0.090) * d.within(0.6, 1.1);
            let half = (0.034 + 0.17 * q.long).min(0.095) * d.within(0.7, 1.3);
            let seed = d.within(0.0, 99.0);
            let n = 7;
            ridges.push((
                (0..=n)
                    .map(|i| {
                        let x = i as f64 / n as f64;
                        let e = (1.0 - x.powf(2.6)).max(0.0).powf(0.6);
                        let g = |z: f64| 1.0 + 0.35 * noise(seed, x * long * 11.0, z);
                        (
                            q.at + q.go * (long * (0.10 + 0.90 * x)) + Z * (0.020 - 0.02 * x),
                            half * e * g(1.0),
                            half * e * g(9.0),
                            tall * e * (1.0 - 0.35 * x) * g(17.0),
                        )
                    })
                    .collect(),
                0.10,
            ));
        }
        jobs.push((ridges, b.seed));
        loads.push(Some(l));
    }
    {
        let next = std::sync::atomic::AtomicUsize::new(0);
        let done = std::sync::Mutex::new(vec![]);
        let cell = 0.0125;
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some((r, seed)) = jobs.get(i) else { break };
                    let m = fuse(r, cell, *seed);
                    done.lock().unwrap().push((i, m));
                });
            }
        });
        let mut done = done.into_inner().unwrap();
        done.sort_by_key(|d| d.0);
        for (_, m) in &done {
            snow.add(m);
        }
    }
    faces(&mut snow);
    eprintln!("snow: {} triangles, on {} boughs", snow.t.len(), loads.iter().flatten().count());
    // How high the snow is over the bough's line at a place, or 0.
    let over = |i: usize, f: f64, x: f64| -> f64 {
        if i == usize::MAX {
            return 0.0;
        }
        let (b, Some(l)) = (&boughs[i], &loads[i]) else { return 0.0 };
        let u = (f - l.from) / (l.to - l.from);
        if !(0.0..=1.0).contains(&u) {
            return 0.0;
        }
        let (w, t) = loaf(b, l, u, x.signum());
        if x.abs() >= w {
            0.0
        } else {
            t * (1.0 - (x / w).powi(2)).powf(0.55)
        }
    };
    // ---- bulbs: evenly over the outside, on the twigs, each string along its own bough.
    #[derive(Clone, Copy)]
    struct Spot {
        bough: usize,
        f: f64,
        x: f64,
        up: bool,
    }
    let mut from: Vec<(Vec3, Spot)> = vec![];
    for q in &sides {
        if q.bough == usize::MAX {
            continue;
        }
        let b = &boughs[q.bough];
        for t in [0.15, 0.4, 0.65, 0.9] {
            let p = q.at + q.go * (q.long * t);
            let out = p.x.hypot(p.y) / reach(p.z);
            if out < 0.30 {
                continue;
            }
            let along = (q.f * b.long + q.long * t * 0.6) / b.long;
            let x = q.s * q.long * t * 0.8;
            let t2 = over(q.bough, along, x);
            if t2 > 0.0
                || over(q.bough, along, x * 0.62) > 0.0
                || over(q.bough, along - 0.05, x * 0.7) > 0.0
            {
                continue;
            }
            // Clear of the needles, over a twig or hanging under it: buried in them it would light nothing.
            let lift = if t2 > 0.0 {
                t2 + 0.022
            } else if d.unit() < 0.5 {
                -d.within(0.045, 0.085)
            } else {
                d.within(0.045, 0.085)
            };
            from.push((p + Z * lift, Spot { bough: q.bough, f: along, x, up: lift > 0.0 }));
        }
    }
    let tops: Vec<Vec3> = boughs
        .iter()
        .zip(&loads)
        .filter_map(|(b, l)| {
            l.as_ref().map(|l| {
                (0..=10)
                    .map(|i| {
                        let u = i as f64 / 10.0;
                        b.at(l.from + (l.to - l.from) * u).0 + Z * loaf(b, l, u, 1.0).1
                    })
                    .collect::<Vec<_>>()
            })
        })
        .flatten()
        .collect();
    from.retain(|(p, _)| {
        !tops.iter().any(|q| {
            let e = *p - *q;
            e.z > -0.12 && e.length() < 0.17
        })
    });
    from.retain(|(p, _)| p.z > 0.22);
    let apart = 0.352;
    let deep = 0.41;
    let bulbs = spread(
        d,
        &from,
        &|p| {
            let out = p.x.hypot(p.y) / reach(p.z);
            mix(1.0, 0.62, ease(5.5, 9.6, p.z)) * if out > 0.72 { apart } else { deep }
        },
        4000,
    );
    eprintln!(
        "{} bulbs of {} places, {} of them deep inside",
        bulbs.len(),
        from.len(),
        bulbs.iter().filter(|b| b.0.x.hypot(b.0.y) / reach(b.0.z) < 0.72).count()
    );
    let r = 0.0145;
    let mut socket = Mesh::default();
    socket.lathe(
        At { o: v(0.0, 0.0, 0.0), x: X, y: Z, z: -Y },
        &[
            [0.0, -0.036],
            [0.0062, -0.036],
            [0.0078, -0.028],
            [0.0082, -0.012],
            [0.0068, -0.006],
            [0.0, -0.006],
        ],
        14,
    );
    o.mesh("socket", &socket);
    let mut wires = Mesh::default();
    let mut ends: Vec<Vec<(f64, Vec3)>> = vec![vec![]; boughs.len()];
    for (i, (p, s)) in bulbs.iter().enumerate() {
        let up = (Z * if s.up { 1.0 } else { -1.0 } + d.way() * 0.5).normalized();
        o.ball(
            &format!("bulb {i}"),
            *p,
            r * d.within(0.96, 1.04),
            &if p.x.hypot(p.y) / reach(p.z) < 0.72 {
                "bulb deep".to_string()
            } else {
                format!("bulb {}", 1 + d.below(3))
            },
        );
        o.put(&format!("socket {i}"), "socket", "wire", *p, Some(Frame::of(up, X)), r / 0.0145);
        // Out along one side of the bough and back along the other.
        ends[s.bough]
            .push((if s.x > 0.0 { s.f } else { 2.4 - s.f }, *p - up * (0.036 * r / 0.0145)));
    }
    for (i, e) in ends.iter_mut().enumerate() {
        if e.is_empty() {
            continue;
        }
        e.sort_by(|a, b| a.0.total_cmp(&b.0));
        let b = &boughs[i];
        let root = b.at(0.12).0 + Z * 0.02;
        let mut stops = vec![root, b.at((e[0].0 - 0.12).clamp(0.15, 0.9)).0 + Z * 0.012];
        stops.extend(e.iter().map(|x| x.1));
        stops.push(root + v(0.0, 0.0, 0.01));
        for w in stops.windows(2) {
            let l = (w[1] - w[0]).length();
            let n = ((l / 0.03) as usize).clamp(3, 40);
            let seed = d.within(0.0, 99.0);
            let line: Vec<Vec3> = (0..=n)
                .map(|k| {
                    let t = k as f64 / n as f64;
                    lerp(w[0], w[1], t) - Z * (0.22 * l.min(0.5) * t * (1.0 - t))
                        + v(noise(seed, t * 3.0, 0.0), noise(seed, t * 3.0, 7.0), 0.0)
                            * (0.03 * (PI * t).sin())
                })
                .collect();
            wires.bar(&line, 0.0022, 5);
        }
    }
    // ---- glass balls, hung from the tips.
    let mut cap = Mesh::default();
    cap.lathe(
        At { o: v(0.0, 0.0, 0.0), x: X, y: Z, z: -Y },
        &[[0.20, -0.03], [0.20, 0.13], [0.17, 0.16], [0.0, 0.16]],
        24,
    );
    {
        let ring: Vec<Vec3> = (0..=16)
            .map(|i| {
                let a = TAU * i as f64 / 16.0;
                v(0.085 * a.sin(), 0.0, 0.235 - 0.085 * a.cos())
            })
            .collect();
        cap.bar(&ring, 0.014, 6);
    }
    o.mesh("cap", &cap);
    if 1.0 > 0.0 {
        let hang: Vec<(Vec3, f64)> = sides
            .iter()
            .filter(|q| q.bough != usize::MAX && boughs[q.bough].whole && q.f > 0.55)
            .filter_map(|q| {
                let p = q.at + q.go * (q.long * 0.80);
                let out = p.x.hypot(p.y) / reach(p.z);
                (out > 0.84 && p.z < 9.0).then_some((p, q.long))
            })
            .collect();
        let hung = spread(d, &hang, &|p| mix(0.74, 0.36, ease(1.0, 9.0, p.z)), 170);
        let mut hung: Vec<Vec3> = hung.into_iter().map(|h| h.0).collect();
        hung.sort_by(|a, b| a.z.total_cmp(&b.z));
        let mut n = 0;
        for p in hung {
            let r = [0.054, 0.068, 0.086][d.below(3)] * mix(1.12, 0.70, p.z / HIGH);
            let c = p - Z * (r + 0.045);
            if c.z < r + 0.12 || bulbs.iter().any(|b| (b.0 - c).length() < r + 0.03) {
                continue;
            }
            let gold = n % 5 == 1 || n % 5 == 3;
            o.ball(&format!("ball {n}"), c, r, if gold { "gold" } else { "ruby" });
            o.put(
                &format!("cap {n}"),
                "cap",
                "cap",
                c + Z * r * 0.985,
                Some(Frame::of(Z, turned(Y, Z, d.within(0.0, 3.0)))),
                r,
            );
            wires.rod(c + Z * (r * 1.30), p + Z * 0.004, 0.0009);
            n += 1;
        }
        eprintln!("{n} balls");
    }
    // ---- the end of the tree's own cable: out from the trunk, under the skirt, to a socket on the snow.
    {
        let (a, z) = (-10.0f64.to_radians(), 0.030);
        let w = v(a.cos(), a.sin(), 0.0);
        let side = v(-w.y, w.x, 0.0);
        let far = 3.90;
        let e = w * far + Z * z;
        let mut lead = Mesh::default();
        let mut plug = Mesh::default();
        let keys = [
            w * 0.10 + Z * 1.15,
            w * 0.175 + Z * 0.75,
            w * 0.20 + Z * 0.38,
            w * 0.36 + Z * 0.13 + side * 0.03,
            w * 0.75 + Z * 0.035 + side * 0.12,
            w * 1.35 + Z * 0.012 + side * 0.05,
            w * 2.0 + Z * 0.012 - side * 0.10,
            w * (far - 0.35) + Z * 0.014 - side * 0.03,
            e - w * 0.13,
        ];
        lead.bar(&flow(&keys, 24), 0.011, 10);
        let q = At { o: e, x: side, y: w, z: Z };
        plug.lathe(
            q,
            &[
                [0.0, -0.135],
                [0.013, -0.135],
                [0.016, -0.10],
                [0.025, -0.085],
                [0.025, -0.012],
                [0.029, -0.010],
                [0.029, 0.0],
                [0.020, 0.0],
                [0.020, -0.03],
                [0.0, -0.03],
            ],
            28,
        );
        for k in 0..5 {
            let y = -0.075 + 0.012 * k as f64;
            plug.lathe(
                At { o: e + w * y, ..q },
                &[[0.025, -0.002], [0.0275, -0.002], [0.0275, 0.002], [0.025, 0.002]],
                28,
            );
        }
        o.mesh("lead", &lead);
        o.mesh("plug", &plug);
        o.put("lead", "lead", "cable", v(0.0, 0.0, 0.0), None, 1.0);
        o.put("plug", "plug", "cable", v(0.0, 0.0, 0.0), None, 1.0);
        std::fs::write(o.to.join("fir.json"), format!(r#"{{"cable_end":[{:.3},{:.3},{:.3}],"cable_way":[{:.3},{:.3}],"star":[0,0,{:.3}],"skirt":{WIDE}}}"#, e.x, e.y, e.z, w.x, w.y, HIGH + 0.19)).unwrap();
    }
    // ---- the star: ten slanting faces each side, a gold edge with real depth.
    {
        let (big, small, thick, rim) = (0.25, 0.107, 0.072, 0.019);
        let c = Z * (HIGH + 0.19);
        let edge = |i: usize, k: f64| {
            let a = TAU * i as f64 / 10.0;
            let r = if i % 2 == 0 { big } else { small } * k;
            v(r * a.sin(), 0.0, r * a.cos())
        };
        let (mut one, mut two, mut gold) = (Mesh::default(), Mesh::default(), Mesh::default());
        let tri = |m: &mut Mesh, q: [Vec3; 3], out: Vec3| {
            let mut n = (q[1] - q[0]).cross(q[2] - q[0]).normalized();
            if n.dot(out) < 0.0 {
                n = -n;
            }
            let f = m.p.len() as u32;
            for p in q {
                m.point(p + c, n);
            }
            m.t.push([f, f + 1, f + 2]);
        };
        for s in [-1.0, 1.0] {
            for i in 0..10 {
                let (a, b) = (edge(i, 0.93), edge((i + 1) % 10, 0.93));
                let m = if (i % 2 == 0) == (s > 0.0) { &mut one } else { &mut two };
                let y = Y * (s * rim);
                tri(m, [Y * (s * thick), a + y, b + y], Y * s);
                let (a2, b2) = (edge(i, 1.0), edge((i + 1) % 10, 1.0));
                let z = Y * (s * rim * 1.25);
                tri(&mut gold, [a + z, b + z, b2 + z], Y * s);
                tri(&mut gold, [a + z, b2 + z, a2 + z], Y * s);
                tri(&mut gold, [a + z, b + z, b + y * 0.5], -(a + b));
                tri(&mut gold, [a + z, b + y * 0.5, a + y * 0.5], -(a + b));
            }
        }
        for i in 0..10 {
            let (a, b) = (edge(i, 1.0), edge((i + 1) % 10, 1.0));
            let z = Y * (rim * 1.25);
            tri(&mut gold, [a - z, b - z, b + z], a + b);
            tri(&mut gold, [a - z, b + z, a + z], a + b);
        }
        gold.rod(Z * (HIGH - 0.30), c - Z * (small * 0.9), 0.011);
        gold.rod(Z * (HIGH - 0.14), c - Z * (small * 0.8), 0.020);
        for (n, m) in [("star1", &one), ("star2", &two), ("star-gold", &gold)] {
            o.mesh(n, m);
        }
        o.put("star 1", "star1", "star 1", v(0.0, 0.0, 0.0), None, 1.0);
        o.put("star 2", "star2", "star 2", v(0.0, 0.0, 0.0), None, 1.0);
        o.put("star gold", "star-gold", "star gold", v(0.0, 0.0, 0.0), None, 1.0);
    }
    std::thread::scope(|s| {
        let o = &o;
        let (a, b, c) = (&wood, &snow, &wires);
        s.spawn(move || o.mesh("wood", a));
        s.spawn(move || o.mesh("snow", b));
        s.spawn(move || o.mesh("wires", c));
    });
    for (n, m) in [("wood", "bark"), ("snow", "snow"), ("wires", "wire")] {
        o.put(n, n, m, v(0.0, 0.0, 0.0), None, 1.0);
    }
    std::fs::write(o.to.join("objects.json"), format!("[{}]", o.objects.join(",\n"))).unwrap();
    eprintln!("{} objects; wood {}, wires {}", o.objects.len(), wood.t.len(), wires.t.len());
}
