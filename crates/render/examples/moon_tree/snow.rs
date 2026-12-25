//! Deep powder: the billows it lies in, and what makes it fluffy near by, which is
//! loose grains by the million, in patches laid over the ground.
use super::kit::*;
use super::tree::{crystal, place};
use spectra::{vec3, Vec3};
use std::f64::consts::TAU;
use std::path::Path;

/// The larger of two heights, rounded where they meet over `soft` metres.
fn over(a: f64, b: f64, soft: f64) -> f64 {
    let h = (0.5 + 0.5 * (b - a) / soft).clamp(0.0, 1.0);
    mix(a, b, h) + soft * h * (1.0 - h)
}
/// Pillows about `wide` across in a crowd: round on top, steep where they end.
pub fn pillows(x: f64, y: f64, wide: f64, salt: u64) -> f64 {
    let (i, j) = ((x / wide).floor() as i64, (y / wide).floor() as i64);
    let mut h = -0.25;
    for a in i - 1..=i + 1 {
        for b in j - 1..=j + 1 {
            let mut d = Dice(
                salt ^ (a as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
                    ^ (b as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F),
            );
            d.next();
            let (cx, cy) = (a as f64 + d.within(0.1, 0.9), b as f64 + d.within(0.1, 0.9));
            let (s, c) = (TAU * d.unit()).sin_cos();
            let (u, v) = (x / wide - cx, y / wide - cy);
            let (u, v) = (u * c + v * s, (v * c - u * s) * d.within(1.0, 1.25));
            let r = d.within(0.62, 0.98);
            let t = (u * u + v * v) / (r * r);
            let high = r * d.within(0.34, 0.72);
            // Below its rim it goes on down, so that the crowd stays smooth.
            let z = if t < 0.94 { (1.0 - t).sqrt() } else { 0.245 - 2.05 * (t - 0.94) };
            h = over(h, high * z.max(-1.0), 0.075);
        }
    }
    h * wide
}
/// Where the great swells are, x and y, how wide, how long and how high.
const SWELLS: [[f64; 5]; 5] = [
    [0.6, 7.2, 4.6, 3.4, 1.25],
    [7.6, 7.2, 4.4, 3.8, 2.2],
    [9.0, 21.0, 9.0, 6.0, 1.9],
    [-4.2, 9.6, 4.2, 4.6, 1.9],
    [-3.0, 34.0, 14.0, 8.0, 3.4],
];
/// How deep the powder lies above the ground at a place, about the tree and beyond.
pub fn drift(x: f64, y: f64) -> f64 {
    let far = x.hypot(y);
    // Off the way from the camera to the tree, and behind it, it is deeper.
    let aside = if y < 0.0 { (x + 0.05 * y).abs() } else { far };
    let room = ease(0.9, 7.0, aside.max(0.55 * far * ease(-1.0, 1.5, y)));
    let (wx, wy) =
        (x + 0.05 * noise(x * 1.3, y * 1.3, 1.0), y + 0.05 * noise(x * 1.3, y * 1.3, 2.0));
    // Lobes on some of it; the rest lies smooth, where the eye can rest.
    let puffy = mix(
        0.45,
        1.0,
        ease(-0.45, 0.25, noise(x / 6.0, y / 6.0, 31.0) + 0.4 * noise(x / 2.3, y / 2.3, 32.0)),
    );
    let mut z = 0.0;
    // Long drifts that sweep between the swells.
    let (u, v) = (0.94 * x + 0.34 * y, 0.94 * y - 0.34 * x);
    z += room * 0.42 * noise(u / 9.0, v / 2.7 + 0.5 * noise(u / 6.0, v / 6.0, 3.0), 12.0);
    // A few swells as big as houses: soft on top, steeper on the side away from the Sun.
    for [px, py, wide, long, high] in SWELLS {
        let (dx, dy) = (
            x - px + 0.5 * noise(x / 3.0, y / 3.0, 21.0),
            y - py + 0.5 * noise(x / 3.0, y / 3.0, 22.0),
        );
        let lee = if dx < 0.0 { 0.72 } else { 1.0 };
        let t = (dx / (wide * lee)).powi(2) + (dy / long).powi(2);
        z = over(z, high * (1.32 * (1.0 - t).max(-1.0) - 0.32 * (1.0 - t).max(-1.0).powi(2)), 0.9);
    }
    // Lobes on lobes, down to tufts: on the swells too, and smaller where feet and
    // lowest boughs are.
    // All of the slope behind the tree is lobes: nothing else is to be seen on it.
    let back = ease(5.2, 3.0, (x - 0.8).hypot(y - 6.2));
    let (wide, puffy) = (mix(puffy, 0.35, back), mix(puffy, 1.30, back));
    let by = ease(0.25, 1.1, (x - super::astronaut::AT[0]).hypot(y - super::astronaut::AT[1]));
    let (wide, puffy, room) = (wide * by, puffy * mix(0.3, 1.0, by), room * by);
    z -= 0.42 * back;
    z += 0.17 * (1.0 - by);
    z += wide * mix(0.12, 0.50, room) * pillows(wx + 3.1, wy, 4.3, 5);
    z += puffy * mix(0.42, 0.92, room) * pillows(wx, wy + 1.7, 1.55, 6);
    z += mix(0.35, 1.0, puffy) * mix(0.40, 0.72, room) * pillows(wx, wy, 0.60, 7);
    z += mix(0.35, 1.0, puffy)
        * ease(60.0, 25.0, far)
        * mix(0.30, 0.55, room)
        * pillows(wx, wy, 0.21, 8);
    // Less of it before the camera.
    z -= 0.24 * ease(-0.9, -3.6, y);
    // It lies up against the tree.
    z += 0.10 * (-(far / 0.62).powi(2)).exp();
    z
}

const PATCHES: usize = 8;
/// How far a patch reaches from its middle, metres.
const REACH: f64 = 0.080;
/// Loose grains on a round patch, z up: heaped in clumps on clumps, thin at its rim.
fn patch(d: &mut Dice, grains: usize) -> Mesh {
    let mut m = Mesh::default();
    let salt = d.within(0.0, 1000.0);
    for _ in 0..grains {
        let (a, r) = (TAU * d.unit(), d.unit().sqrt());
        let (x, y) = (REACH * r * a.cos(), REACH * r * a.sin());
        let lumps = 0.0060 * pillow_noise(x / 0.030, y / 0.030, salt)
            + 0.0040 * pillow_noise(x / 0.011, y / 0.011, salt + 9.0)
            + 0.0022 * pillow_noise(x / 0.0045, y / 0.0045, salt + 5.0);
        let top = lumps * (1.0 - r.powi(4)) - 0.003 * r.powi(4);
        // Most lie near the top; a few stand off it on their arms.
        let z = top - 0.0055 * d.unit().powf(1.3)
            + if d.unit() < 0.05 { 0.0025 * d.unit() } else { 0.0 };
        let size = (0.00085 * (0.40 * d.bell()).exp()).clamp(0.0004, 0.0021);
        crystal(&mut m, d, vec3(x, y, z), size);
    }
    m
}
/// A loose lump of grains, about 1 from its middle to its outside.
fn crumb(d: &mut Dice) -> Mesh {
    let mut m = Mesh::default();
    let salt = d.within(0.0, 1000.0);
    for _ in 0..1500 {
        let w = d.way();
        let r = d.unit().powf(0.25) * (0.85 + 0.45 * noise(w.x * 1.7 + salt, w.y * 1.7, w.z * 1.7));
        let size = 0.085 * (0.35 * d.bell()).exp();
        crystal(&mut m, d, w * r, size);
    }
    m
}
fn pillow_noise(x: f64, y: f64, z: f64) -> f64 {
    1.0 - 1.7 * noise(x, y, z).abs()
}

/// Lays the patches over what the camera sees of the ground: the farther off, the
/// larger and fewer, so that they look alike from there.
pub fn powder(
    folder: &Path,
    eye: Vec3,
    ahead: f64,
    half: f64,
    height: impl Fn(f64, f64) -> f64,
    fine: f64,
) -> std::io::Result<Vec<String>> {
    let mut d = Dice(2_412);
    std::fs::create_dir_all(folder.join("snow"))?;
    for i in 0..PATCHES {
        patch(&mut d, 9000).save(&folder.join(format!("snow/patch{i}.obj")))?;
    }
    for i in 0..PATCHES {
        crumb(&mut d).save(&folder.join(format!("snow/crumb{i}.obj")))?;
    }
    let mut all = Vec::new();
    // Crumbs that rolled off, few and mostly small.
    for i in 0..1400 {
        let (a, r) = (ahead + half * d.within(-1.0, 1.0), 2.5 * 7.0f64.powf(d.unit()));
        let (x, y) = (eye.x + r * a.cos(), eye.y + r * a.sin());
        if noise(x * 1.1, y * 1.1, 55.0) + 0.3 * d.bell() < 0.15 {
            continue;
        }
        let k = 0.0055 * d.unit().max(0.02).powf(-0.45);
        all.push(format!(
            r#"{{"name":"crumb {i}","shape":{{"obj":"snow/crumb{}.obj"}},"material":"powder",{}}}"#,
            d.below(PATCHES),
            place(
                vec3(x, y, height(x, y) + 0.75 * k),
                Some(Frame::of(d.way(), d.way())),
                Some(vec3(k, k, k))
            )
        ));
    }
    let (near, far) = (1.8f64, 70.0f64);
    for _ in 0..(34_000.0 * fine.min(1.0)) as usize {
        let a = ahead + half * d.within(-1.0, 1.0);
        let r = near * (far / near).powf(d.unit());
        let s = r / 5.0;
        let (x, y) = (eye.x + r * a.cos(), eye.y + r * a.sin());
        let e = 0.03 * s;
        let z = height(x, y);
        let up =
            vec3(height(x - e, y) - height(x + e, y), height(x, y - e) - height(x, y + e), 2.0 * e)
                .normalized();
        let at = vec3(x, y, z);
        if up.dot((eye - at).normalized()) < -0.25 {
            continue;
        }
        // On a slope there is more to cover.
        let more = (1.0 / up.z).min(3.0);
        for _ in 0..(more + d.unit()) as usize {
            let f = Frame::of(up, d.way());
            let k = s * d.within(0.85, 1.25);
            let off =
                f.at(d.within(-0.5, 0.5), d.within(-0.5, 0.5), 0.0) * (REACH * s * (more - 1.0));
            let p = at + off + up * (0.001 * s);
            all.push(format!(
                r#"{{"name":"powder {}","shape":{{"obj":"snow/patch{}.obj"}},"material":"powder",{}}}"#,
                all.len(), d.below(PATCHES), place(p, Some(f), Some(vec3(k, k, k)))
            ));
        }
    }
    Ok(all)
}
pub fn materials() -> String {
    r#""powder":{"matte":{"color":{"points":[[380,0.992],[500,0.994],[600,0.990],[700,0.982],[780,0.972]]}}}"#.into()
}
