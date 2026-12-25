//! A great ring that stands across the canyon, half in the snow: a machine that
//! throws cargo off the Moon. Its body, a line of small lights, and the snow on it.
use super::kit::*;
use super::snow::pillows;
use spectra::{vec3, Vec3};
use std::f64::consts::{PI, TAU};
use std::path::Path;

/// Where its middle is, how far from there its body runs, and which way it faces.
pub const MID: [f64; 3] = [830.0, 3100.0, 385.0];
pub const RADIUS: f64 = 722.0;
const TURNED: f64 = 11.0;
/// Its body, half as thick and half as wide.
const THICK: f64 = 50.0;
const WIDE: f64 = 72.0;

fn frame() -> (Vec3, Vec3, Vec3) {
    let (s, c) = TURNED.to_radians().sin_cos();
    (vec3(MID[0], MID[1], MID[2]), vec3(c, s, 0.0), vec3(s, -c, 0.0))
}
/// A place `out` from the middle line, away from the ring's middle, and `front`
/// towards the camera, at `a` round it from the right and up.
fn at(a: f64, out: f64, front: f64) -> Vec3 {
    let (mid, right, near) = frame();
    let (s, c) = a.sin_cos();
    mid + (right * c + vec3(0.0, 0.0, s)) * (RADIUS + out) + near * front
}
/// 1 in the middle of every one of `n` marks round the ring, 0 past `half` metres.
fn mark(a: f64, n: f64, half: f64, soft: f64) -> f64 {
    let q = a / TAU * n;
    let d = (q - q.round()).abs() / n * TAU * RADIUS;
    ease(half + soft, half, d)
}
fn body(fine: f64) -> Mesh {
    let (n, m) = ((5200.0 * fine) as usize, (420.0 * fine.max(0.6)) as usize);
    let mut all = Vec::with_capacity((n + 1) * (m + 1));
    for i in 0..=n {
        let a = TAU * (i % n) as f64 / n as f64;
        let (collar, seam) =
            (mark(a, 12.0, 8.0, 2.0), mark(a, 72.0, 1.2, 0.5).max(0.4 * mark(a, 360.0, 0.5, 0.4)));
        for k in 0..=m {
            let (s, c) = (TAU * (k % m) as f64 / m as f64).sin_cos();
            // A square with round corners.
            let r = (c.abs().powf(3.2) + s.abs().powf(3.2)).powf(-1.0 / 3.2);
            let (u, v) = (r * c, r * s);
            // A trough along its face and the inside, for the lights.
            let trough = ease(0.13, 0.10, (u + 0.30).abs()) * ease(0.80, 0.95, v);
            let more = 9.0 * collar - 3.0 * seam * (1.0 - collar) - 7.0 * trough * (1.0 - collar);
            all.push(at(
                a,
                u * THICK + c.signum() * c.abs().powf(0.4) * more,
                v * WIDE + s.signum() * s.abs().powf(0.4) * more,
            ));
        }
    }
    let m = Mesh::sheet(all, m + 1);
    m
}
/// A small box from `a` to `b`, `r` to each side.
fn bar(m: &mut Mesh, a: Vec3, b: Vec3, r: f64) {
    let f = Frame::of((b - a).normalized(), vec3(0.3, 0.2, 0.9));
    for (u, v) in
        [(f.side, f.up), (f.up, f.side * -1.0), (f.side * -1.0, f.up * -1.0), (f.up * -1.0, f.side)]
    {
        let q = [a + (u + v) * r, a + (u - v) * r, b + (u - v) * r, b + (u + v) * r]
            .map(|p| m.point(p, u));
        m.t.push([q[0], q[1], q[2]]);
        m.t.push([q[0], q[2], q[3]]);
    }
}
/// Rails along both edges of its face, on posts, and masts on its back: all thinner
/// than shows from here, but for the glints on them.
fn rails() -> Mesh {
    let mut m = Mesh::default();
    let mut dice = Dice(77);
    let n = 720;
    for i in 0..n {
        let (a, b) = (TAU * i as f64 / n as f64, TAU * (i + 1) as f64 / n as f64);
        for out in [-0.72, 0.66] {
            let far = WIDE + 5.0;
            bar(&mut m, at(a, out * THICK, far), at(b, out * THICK, far), 0.55);
            bar(&mut m, at(a, out * THICK, WIDE - 12.0), at(a, out * THICK, far), 0.45);
        }
    }
    for _ in 0..34 {
        let a = PI * dice.within(0.1, 0.68);
        let v = WIDE * dice.within(-0.7, 0.8);
        let tall = 26.0 + 46.0 * dice.unit().powi(2);
        bar(&mut m, at(a, THICK - 5.0, v), at(a, THICK + tall, v), 1.1);
        bar(&mut m, at(a, THICK + 0.8 * tall, v - 7.0), at(a, THICK + 0.8 * tall, v + 7.0), 0.6);
    }
    m
}
/// Lights behind windows, in three thin rows: uneven, with dark stretches. Where each
/// is, and how large.
fn lights() -> Vec<(Vec3, f64)> {
    let mut all = Vec::new();
    let mut dice = Dice(78);
    for (row, out, n) in [(0.0, -0.32, 1500), (1.0, -0.25, 1500), (2.0, 0.42, 1100)] {
        for i in 0..n {
            let a = TAU * (i as f64 + 0.3 * dice.within(-1.0, 1.0)) / n as f64;
            let busy =
                0.40 + 0.9 * noise(a * 7.0, row * 5.0, 2.0) + 0.5 * noise(a * 31.0, row * 5.0, 3.0);
            let p = at(a, out * THICK, WIDE - if row < 2.0 { 2.0 } else { 0.5 });
            let r = dice.within(0.36, 0.86);
            if dice.unit() < busy && mark(a, 12.0, 8.0, 2.0) == 0.0 && p.z > 60.0 {
                all.push((p, r));
            }
        }
    }
    all
}
/// Snow heaped along its top, that bulges over the edges.
fn cap(fine: f64) -> Mesh {
    let (n, half) = ((3000.0 * fine) as usize, (260.0 * fine.max(0.5)) as usize);
    let (from, to) = (0.12 * PI, 0.90 * PI);
    let mut all = Vec::new();
    for i in 0..=n {
        let a = mix(to, from, i as f64 / n as f64);
        let s = a * RADIUS;
        let lies = ease(0.22, 1.0, a.sin() + 0.10 * rough(s / 190.0, 1.0, 2.0, 3));
        let up = lies.max(0.0);
        for k in 0..=2 * half {
            let k = k % (2 * half);
            let top = k < half;
            let w = if top { k as f64 / half as f64 } else { 2.0 - k as f64 / half as f64 };
            let w = 2.0 * w - 1.0;
            let lip = 1.03
                + 0.09 * noise(s / 110.0, w.signum() * 3.0, 1.0)
                + 0.03 * noise(s / 31.0, w.signum() * 3.0, 4.0);
            let v = w * lip * mix(0.80, 1.0, up);
            let round = (1.0 - w.abs().powf(2.6)).max(0.0).powf(0.62);
            let lumps = 0.55 * pillows(s, 0.6 * v * WIDE, 150.0, 21)
                + 0.26 * pillows(s, v * WIDE, 47.0, 22)
                + 0.12 * pillows(s, v * WIDE, 14.0, 23);
            let high = up * (40.0 + lumps).max(10.0) * round;
            let sag = (13.0 + 9.0 * noise(s / 95.0, w.signum(), 8.0)) * up * w.abs().powi(7);
            let out =
                THICK - 6.0 * (1.0 - up) + if top { high - sag } else { -0.12 * high - sag - 2.0 };
            let p = at(a, 0.0, v * WIDE);
            let way = (at(a, 1.0, 0.0) - at(a, 0.0, 0.0)).normalized();
            // It lies along the ring, and hangs straight down.
            all.push(p + way * out - vec3(0.0, 0.0, 26.0 * (1.0 - up)));
        }
    }
    Mesh::sheet(all, 2 * half + 1)
}
/// How high snow has drifted up against its feet.
pub fn heap(x: f64, y: f64) -> f64 {
    let (mid, right, near) = frame();
    let d = vec3(x, y, 0.0) - vec3(mid.x, mid.y, 0.0);
    let (u, v) = (d.dot(right), d.dot(near));
    let foot = (RADIUS * RADIUS - MID[2] * MID[2]).sqrt();
    let near_foot = (-((u.abs() - foot) / 230.0).powi(2) - (v / 260.0).powi(2)).exp();
    let floor = (-(u / 620.0).powi(4) - (v / 330.0).powi(2)).exp();
    120.0 * near_foot + 40.0 * floor
}
pub fn write(folder: &Path, fine: f64) -> std::io::Result<Vec<String>> {
    std::fs::create_dir_all(folder.join("ring"))?;
    let mut all = Vec::new();
    for (name, mesh, of) in [
        ("body", body(fine), "ring paint"),
        ("rails", rails(), "ring paint"),
        ("snow", cap(fine), "deep snow"),
    ] {
        mesh.save(&folder.join(format!("ring/{name}.obj")))?;
        all.push(format!(
            r#"{{"name":"ring {name}","shape":{{"obj":"ring/{name}.obj"}},"material":"{of}"}}"#
        ));
    }
    // One object each: the picks of `render` go by how large a lamp is all in all.
    let mut one = Mesh::default();
    bar(&mut one, vec3(0.0, -1.0, 0.0), vec3(0.0, 1.0, 0.0), 1.0);
    let front = [
        vec3(1.0, -1.0, 1.0),
        vec3(-1.0, -1.0, 1.0),
        vec3(-1.0, -1.0, -1.0),
        vec3(1.0, -1.0, -1.0),
    ]
    .map(|p| one.point(p, vec3(0.0, -1.0, 0.0)));
    one.t.extend([[front[0], front[1], front[2]], [front[0], front[2], front[3]]]);
    one.save(&folder.join("ring/window.obj"))?;
    for (i, (p, r)) in lights().iter().enumerate() {
        all.push(format!(
            r#"{{"name":"ring light {i}","shape":{{"obj":"ring/window.obj"}},"material":"ring light",{}}}"#,
            super::tree::place(*p, None, Some(vec3(*r, *r, *r)))
        ));
    }
    Ok(all)
}
pub fn materials() -> String {
    r#""ring paint":{"glossy":{"color":{"points":[[380,0.50],[500,0.56],[600,0.57],[700,0.57],[780,0.57]]},"index":1.5,"roughness":0.28}},"ring light":{"light":{"light":{"color":{"blackbody":3500},"nits":260000}}}"#.into()
}
