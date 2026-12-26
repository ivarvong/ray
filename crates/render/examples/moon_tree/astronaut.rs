//! The astronaut: a suit of cloth that settles on a pose, and what is hard on it.
use crate::kit::*;
use crate::pose::*;
use crate::vector::{vec3, Vec3};
use std::collections::HashMap;
use std::io::Write;
use std::path::Path;

/// A mesh whose places carry two numbers for the picture they take their colour from.
#[derive(Default, Clone)]
struct Skin {
    p: Vec<Vec3>,
    n: Vec<Vec3>,
    uv: Vec<[f64; 2]>,
    t: Vec<[u32; 3]>,
}
impl Skin {
    fn of(m: Mesh) -> Skin {
        let uv = vec![[0.5, 0.5]; m.p.len()];
        Skin { p: m.p, n: m.n, uv, t: m.t }
    }
    fn add(&mut self, o: Skin) {
        let k = self.p.len() as u32;
        self.p.extend(o.p);
        self.n.extend(o.n);
        self.uv.extend(o.uv);
        self.t.extend(o.t.iter().map(|t| t.map(|i| i + k)));
    }
    /// Only triangles all of whose places are marked, and the places they use.
    fn only(&self, keep: impl Fn(&[usize; 3]) -> bool) -> Skin {
        let mut to = vec![u32::MAX; self.p.len()];
        let mut s = Skin::default();
        for t in &self.t {
            let q = t.map(|i| i as usize);
            if !keep(&q) {
                continue;
            }
            s.t.push(q.map(|i| {
                if to[i] == u32::MAX {
                    to[i] = s.p.len() as u32;
                    s.p.push(self.p[i]);
                    s.n.push(self.n[i]);
                    s.uv.push(self.uv[i]);
                }
                to[i]
            }));
        }
        s
    }
    fn face(&mut self) {
        self.n = vec![vec3(0.0, 0.0, 0.0); self.p.len()];
        for t in &self.t {
            let [a, b, c] = t.map(|i| i as usize);
            let k = (self.p[b] - self.p[a]).cross(self.p[c] - self.p[a]);
            for i in [a, b, c] {
                self.n[i] = self.n[i] + k;
            }
        }
        for n in &mut self.n {
            *n = n.normalized();
        }
    }
    fn save(&self, path: &Path) {
        // The figure faces -x: ahead is -x, its right +y. The origin is on the ground between its feet.
        let g = |p: &Vec3| vec3(-p.y, p.x, p.z);
        let (o, k) = PUT.with(|p| p.get());
        let mut f =
            std::io::BufWriter::with_capacity(1 << 20, std::fs::File::create(path).unwrap());
        for p in &self.p {
            let p = g(&((*p - o) * k));
            writeln!(f, "v {:.5} {:.5} {:.5}", p.x, p.y, p.z).unwrap();
        }
        for u in &self.uv {
            writeln!(f, "vt {:.3} {:.3}", u[0], u[1]).unwrap();
        }
        for n in &self.n {
            let n = g(n);
            writeln!(f, "vn {:.3} {:.3} {:.3}", n.x, n.y, n.z).unwrap();
        }
        for t in &self.t {
            let [a, b, c] = t.map(|i| i + 1);
            writeln!(f, "f {a}/{a}/{a} {b}/{b}/{b} {c}/{c}/{c}").unwrap();
        }
    }
}
/// Loop's subdivision, once: four triangles for each, on a rounder surface.
fn finer(p: &[Vec3], extra: &[Vec3], t: &[[u32; 3]]) -> (Vec<Vec3>, Vec<Vec3>, Vec<[u32; 3]>) {
    let mut e: HashMap<(u32, u32), (u32, Vec<u32>)> = HashMap::new();
    let mut order = vec![];
    for q in t {
        for k in 0..3 {
            let (a, b, o) = (q[k], q[(k + 1) % 3], q[(k + 2) % 3]);
            let key = (a.min(b), a.max(b));
            let s = e.entry(key).or_insert_with(|| {
                order.push(key);
                (0, vec![])
            });
            s.1.push(o);
        }
    }
    let n = p.len();
    let (mut sum, mut many) = (vec![vec3(0.0, 0.0, 0.0); n], vec![0usize; n]);
    for k in &order {
        let (a, b) = (k.0 as usize, k.1 as usize);
        sum[a] = sum[a] + p[b];
        sum[b] = sum[b] + p[a];
        many[a] += 1;
        many[b] += 1;
    }
    let mut q: Vec<Vec3> = (0..n)
        .map(|i| {
            let m = many[i].max(1) as f64;
            let b = (0.625 - (0.375 + 0.25 * (std::f64::consts::TAU / m).cos()).powi(2)) / m;
            p[i] * (1.0 - m * b) + sum[i] * b
        })
        .collect();
    let mut x = extra.to_vec();
    for k in &order {
        let (a, b) = (k.0 as usize, k.1 as usize);
        let s = e.get_mut(k).unwrap();
        s.0 = q.len() as u32;
        q.push(if s.1.len() == 2 {
            (p[a] + p[b]) * 0.375 + (p[s.1[0] as usize] + p[s.1[1] as usize]) * 0.125
        } else {
            (p[a] + p[b]) * 0.5
        });
        x.push((extra[a] + extra[b]) * 0.5);
    }
    let g = |a: u32, b: u32| e[&(a.min(b), a.max(b))].0;
    let mut out = vec![];
    for &[a, b, c] in t {
        let (d, f, h) = (g(a, b), g(b, c), g(c, a));
        out.extend([[a, d, h], [d, b, f], [h, f, c], [d, f, h]]);
    }
    (q, x, out)
}
/// Where a place of the cut suit is on its limb: side (0, 1), kind (0 thigh, 1 shin, 2 upper, 3 fore,
/// 4 trunk), along 0 to 1, and which way round: out (1 outside), ahead.
fn chart(p: Vec3, on: usize) -> (usize, usize, f64, f64, f64) {
    let b = pose(0.0);
    for s in 0..2 {
        let k = if s == 0 { -1.0 } else { 1.0 };
        for (kind, bone, way, l) in [
            (0, thigh(s), leg_way(s), THIGH),
            (1, shin(s), leg_way(s), SHIN),
            (2, upper(s), arm_way(s), UPPER),
            (3, fore(s), arm_way(s), FORE),
        ] {
            if bone != on {
                continue;
            }
            let q = p - b[bone].at;
            let h = q.dot(way);
            let r = (q - way * h).normalized();
            let out = vec3(k, 0.0, 0.0) - way * (k * way.x);
            return (s, kind, h / l, r.dot(out.normalized()), r.y);
        }
    }
    (0, 4, p.z, p.x, p.y)
}
thread_local! { static PUT: std::cell::Cell<(Vec3, f64)> = const { std::cell::Cell::new((vec3(0.0, 0.0, 0.0), 1.0)) }; }
/// The net of the cloth is 11 mm wide, and it settles for 450 steps.
pub fn write(to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    let c = crate::cloth::wear(0.011, 450);
    let b = pose(1.0);
    let (p, cut, t) = finer(&c.worn, &c.cut, &c.t);
    // The bone of a new place: that of the nearest old one, found along with it.
    let mut on: Vec<(usize, f64)> = c.on.clone();
    on.resize(p.len(), (usize::MAX, 0.0));
    for (k, q) in t.iter().enumerate() {
        if k % 4 != 3 {
            let o = q.iter().find(|i| (**i as usize) < c.on.len()).unwrap();
            let o = c.on[*o as usize];
            for i in q {
                if on[*i as usize].0 == usize::MAX {
                    on[*i as usize] = o;
                }
            }
        }
    }
    let mut suit = Skin { p, n: vec![], uv: vec![], t };
    suit.face();
    let n = suit.p.len();
    // Seams, small creases, dust and panels.
    let mut red = vec![0.0f64; n];
    let mut dark = vec![0.0f64; n];
    let mut caked = vec![0.0f64; n];
    for i in 0..n {
        let q = cut[i];
        let (s, kind, u, out, ahead) = chart(q, on[i].0);
        let line = |x: f64, w: f64| (-(x / w).powi(2)).exp();
        let mut seam = 0.0f64;
        let mut grey = 0.0f64;
        match kind {
            0 => {
                seam = seam.max(line((1.0 - out) * 0.5, 0.0006).max(line(u - 0.70, 0.010)));
            }
            1 => {
                seam = seam.max(line((1.0 - out) * 0.5, 0.0006)).max(line(u - 0.34, 0.010));
                if u < 0.34 && ahead > 0.0 {
                    grey = ease(0.30, 0.42, ahead);
                }
            }
            2 => {
                seam = seam
                    .max(line((1.0 - out) * 0.5, 0.0008))
                    .max(line(u - 0.36, 0.014))
                    .max(line(u - 0.50, 0.014));
                red[i] = ease(0.0, 0.02, 0.055 - (u - 0.43).abs());
            }
            3 => {
                seam = seam.max(line((1.0 - out) * 0.5, 0.0008)).max(line(u - 0.30, 0.014));
            }
            _ => {
                seam = seam
                    .max(line(q.z - 1.035, 0.003))
                    .max(line(q.x, 0.003) * ease(1.12, 1.10, q.z));
            }
        }
        if kind == 0 && u > 0.70 && ahead > 0.0 {
            grey = grey.max(ease(0.30, 0.42, ahead));
        }
        let _ = s;
        dark[i] = crate::cloth::strapped(q, on[i]);
        let small = 0.0011 * noise(q.x * 34.0, q.y * 34.0, q.z * 52.0);
        suit.p[i] = suit.p[i] + suit.n[i] * (small - 0.0013 * seam);
        // Dust: low on the legs, at the seat and the elbows, and in the creases.
        let z = suit.p[i].z;
        let blot = 0.5 + 0.5 * rough(q.x * 9.0, q.y * 9.0, q.z * 9.0, 4) * 1.6;
        let dust = (0.55 * ease(0.95, 0.30, z) * blot + 0.16 * blot + 0.12 * seam).clamp(0.0, 1.0);
        suit.uv.push([0.02 + 0.96 * dust, 0.02 + 0.96 * grey]);
        // Snow that has stuck to the shins.
        caked[i] = ease(0.56, 0.32, z) * 1.25 - 0.80
            + 0.75 * rough(suit.p[i].x * 17.0, suit.p[i].y * 17.0, z * 17.0, 3)
            + 0.15 * suit.n[i].z;
    }
    let bands = |m: &Vec<f64>, up: f64, s: &Skin| -> Skin {
        let mut x = s.only(|t| t.iter().any(|i| m[*i] > 0.02));
        // Its places again, raised where it is whole and sunk at its edge.
        let mut of = vec![];
        {
            let mut to = vec![false; s.p.len()];
            for t in &s.t {
                if t.iter().any(|i| m[*i as usize] > 0.02) {
                    for i in t {
                        if !to[*i as usize] {
                            to[*i as usize] = true;
                            of.push(*i as usize);
                        }
                    }
                }
            }
        }
        for (k, i) in of.iter().enumerate() {
            x.p[k] = s.p[*i] + s.n[*i] * ((up + 0.003) * m[*i].min(1.0) - 0.003);
        }
        x.face();
        x
    };
    suit.face();
    let red = bands(&red, 0.0022, &suit);
    let straps = bands(&dark, 0.0050, &suit);
    let stuck: Vec<f64> = caked.iter().map(|c| ease(0.0, 0.30, *c)).collect();
    let snow = bands(&stuck, 0.011, &suit);
    // The hard parts, each in its bone's axes.
    type Part<'a> = (&'static str, usize, Box<dyn Fn(Vec3) -> f64 + Sync>, [f64; 6], f64);
    let mut parts: Vec<Part> = vec![
        (
            "shell",
            HEAD,
            Box::new(crate::hard::helmet),
            [-0.19, -0.19, -0.03, 0.19, 0.21, 0.34],
            0.003,
        ),
        (
            "visor",
            HEAD,
            Box::new(crate::hard::visor),
            [-0.17, -0.17, -0.03, 0.17, 0.20, 0.33],
            0.003,
        ),
        ("metal", HEAD, Box::new(crate::hard::pods), [-0.20, -0.11, 0.10, 0.20, 0.05, 0.28], 0.002),
        (
            "metal",
            TORSO,
            Box::new(crate::hard::neck),
            [-0.17, -0.17, 0.44, 0.17, 0.19, 0.55],
            0.0025,
        ),
        (
            "pack",
            TORSO,
            Box::new(crate::hard::pack),
            [-0.23, -0.33, -0.10, 0.23, -0.11, 0.57],
            0.003,
        ),
        (
            "dark",
            TORSO,
            Box::new(crate::hard::frame),
            [-0.20, -0.31, -0.11, 0.20, -0.08, 0.60],
            0.003,
        ),
        ("dark", TORSO, Box::new(crate::hard::hoses), [-0.30, -0.24, 0.0, 0.30, 0.22, 0.24], 0.003),
        ("dark", TORSO, Box::new(crate::hard::chest), [-0.10, 0.12, 0.12, 0.10, 0.23, 0.27], 0.003),
    ];
    let head = b[TORSO].local(b[HEAD].world(CRANE));
    parts.push((
        "straps",
        TORSO,
        Box::new(move |p| crate::hard::bellows(p, head)),
        [-0.17, -0.22, 0.42, 0.17, 0.19, 0.68],
        0.0025,
    ));
    for s in 0..2 {
        let k = if s == 0 { -1.0 } else { 1.0 };
        let bx = if s == 0 {
            [-0.24, -0.10, -0.25, 0.10, 0.14, 0.06]
        } else {
            [-0.10, -0.10, -0.25, 0.24, 0.14, 0.06]
        };
        parts.push(("glove", hand(s), Box::new(move |p| crate::hard::glove(p, s)), bx, 0.0022));
        let bx = [-0.13, -0.09, -0.06, 0.13, 0.09, 0.15];
        parts.push((
            "glove",
            fore(s),
            Box::new(move |p| crate::hard::gauntlet(p - arm_way(s) * FORE, s)),
            [bx[0] + k * 0.170, bx[1], bx[2] - 0.203, bx[3] + k * 0.170, bx[4], bx[5] - 0.203],
            0.0025,
        ));
        parts.push((
            "metal",
            fore(s),
            Box::new(move |p| crate::hard::cuff(p - arm_way(s) * FORE, s)),
            [bx[0] + k * 0.170, bx[1], bx[2] - 0.203, bx[3] + k * 0.170, bx[4], bx[5] - 0.203],
            0.0022,
        ));
        parts.push((
            "boots",
            foot(s),
            Box::new(crate::hard::boot),
            [-0.12, -0.15, -0.13, 0.12, 0.24, 0.20],
            0.003,
        ));
        parts.push((
            "dark",
            foot(s),
            Box::new(crate::hard::sole),
            [-0.09, -0.15, -0.13, 0.09, 0.25, -0.07],
            0.003,
        ));
    }
    let mut made: Vec<(&str, Skin)> = vec![];
    for (name, bone, f, x, h) in parts {
        let m = crate::nets::net(&*f, vec3(x[0], x[1], x[2]), vec3(x[3], x[4], x[5]), h);
        let mut s = Skin::of(m);
        for p in &mut s.p {
            *p = b[bone].world(*p);
        }
        for n in &mut s.n {
            *n = b[bone].turn.mul(*n);
        }
        for (i, u) in s.uv.iter_mut().enumerate() {
            let (p, n) = (s.p[i], s.n[i]);
            let blot = 0.5 + 0.8 * rough(p.x * 9.0, p.y * 9.0, p.z * 9.0, 4);
            *u = [(0.12 + 0.35 * blot * ease(1.2, 0.8, p.z) + 0.10 * n.z).clamp(0.02, 0.98), 0.02];
        }
        match made.iter_mut().find(|m| m.0 == name) {
            Some(m) => m.1.add(s),
            None => made.push((name, s)),
        }
    }
    let top = made.iter().flat_map(|m| m.1.p.iter()).fold(0.0f64, |a, p| a.max(p.z));
    let (l, r) = (b[foot(0)].at, b[foot(1)].at);
    let mid = vec3((l.x + r.x) * 0.5, (l.y + r.y) * 0.5, 0.0);
    PUT.with(|p| p.set((mid, 1.0)));
    let at = |p: Vec3, toe: f64| {
        let q = p - mid;
        format!(r#"{{"at":[{:.3},{:.3}],"toe_degrees":{toe}}}"#, -q.y, q.x)
    };
    std::fs::write(
        to.join("feet.json"),
        format!(r#"{{"left":{},"right":{}}}"#, at(l, 27.0), at(r, -14.0)),
    )
    .unwrap();
    suit.save(&to.join("suit.obj"));
    red.save(&to.join("band.obj"));
    snow.save(&to.join("snow.obj"));
    made.iter_mut().find(|m| m.0 == "straps").unwrap().1.add(straps);
    // Snow heaved up where the legs went in, SUNK over the soles: a rim and clods round each, open to where it came from.
    {
        const SUNK: f64 = 0.36;
        let k = 1.0;
        let legs: Vec<(Vec3, Vec3)> = (0..2)
            .map(|s| {
                let (a, c) = (b[foot(s)].at, b[shin(s)].at);
                let t = (SUNK * k - a.z) / (c.z - a.z);
                let q = a + (c - a) * t;
                let back = if s == 0 { vec3(0.05, -0.17, 0.0) } else { vec3(0.0, -0.05, 0.0) };
                (vec3(q.x, q.y, 0.0), vec3(q.x, q.y, 0.0) + back)
            })
            .collect();
        let n = 420usize;
        let half = 0.80;
        let mut dice = Dice(5);
        let clods: Vec<(f64, f64, f64)> = (0..90)
            .map(|_| {
                let l = legs[dice.below(2)].0;
                let (a, r) =
                    (dice.within(0.0, std::f64::consts::TAU), 0.17 + 0.13 * dice.bell().abs());
                (l.x + r * a.cos(), l.y + r * a.sin(), 0.007 + 0.018 * dice.unit().powi(3))
            })
            .collect();
        let mut at = vec![];
        for j in 0..n {
            for i in 0..n {
                let g = |i: usize| (i as f64 / (n - 1) as f64 * 2.0 - 1.0) * half;
                let (x, y) = (mid.x + g(i), mid.y + g(j));
                let q = vec3(x, y, 0.0);
                let wob =
                    0.030 * noise(x * 7.0, y * 7.0, 2.0) + 0.007 * noise(x * 19.0, y * 19.0, 5.0);
                let mut z = -9.0f64;
                let mut hole = 0.0f64;
                for (a, c) in &legs {
                    let d = crate::solids::limb(q, *a, *c, 0.0, 0.0).0 + wob;
                    let e = (d - 0.20) / 0.065;
                    let much = 0.75 + 0.6 * noise(x * 5.0 + 3.0, y * 5.0, 9.0);
                    z = z.max(0.040 * much.max(0.15) * (-e * e).exp());
                    hole = hole.max(ease(0.165, 0.10, d) * 0.055);
                }
                z -= hole;
                for (cx, cy, r) in &clods {
                    let d2 = (x - cx).powi(2) + (y - cy).powi(2);
                    if d2 < r * r {
                        z += (r * r - d2).sqrt() * 0.7;
                    }
                }
                z += 0.004 * rough(x * 30.0, y * 30.0, 1.0, 3) * ease(0.5, 0.3, g(i).hypot(g(j)));
                // It dips under the ground's own snow at its edge.
                let far = g(i).hypot(g(j)) + 0.05 * noise(x * 4.0, y * 4.0, 0.0);
                z -= 0.03 * ease(0.36, 0.62, far) + 0.0;
                at.push(vec3(x, y, SUNK * k + z * k));
            }
        }
        let m = Mesh::sheet(at, n);
        let s = Skin::of(m);
        let near =
            s.only(|t| t.iter().all(|i| (s.p[*i].x - mid.x).hypot(s.p[*i].y - mid.y) < 0.74));
        near.save(&to.join("heaved.obj"));
    }
    for (name, s) in &made {
        s.save(&to.join(format!("{name}.obj")));
    }
    let k = b[HEAD].world(CRANE);
    eprintln!(
        "top {top:.3}, helmet at {:.3} {:.3} {:.3}, suit {} triangles",
        k.x,
        k.y,
        k.z,
        suit.t.len()
    );
    for s in 0..2 {
        let f = b[foot(s)].at;
        eprintln!("foot {s}: {:.3} {:.3} {:.3}", f.x, f.y, f.z);
    }
}
