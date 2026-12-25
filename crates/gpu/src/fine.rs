//! Where 32-bit numbers run out: rays through the kernels' own traversal
//! against 64-bit arithmetic on the same shapes.

use crate::device::{run_once, Device};
use crate::shade::{fine, prim};
use render::stage::Stage;
use spectra::{vec3, Vec3};
use std::path::Path;

/// Of rays that must hit a closed thing: the share that got through it, then,
/// as shares of the distance from the eye, how far hits are off (median and
/// worst), and for each of `fine::STEPS` the share that met something on leaving outwards.
#[derive(Clone, Debug)]
pub struct Score {
    pub through: f64,
    pub median: f64,
    pub worst: f64,
    pub again: Vec<f64>,
    /** 2⁰ step over distance, median */
    pub scale: f64,
}

/// `text` is a scene of one closed convex thing around `middle`. Rays start at `from` (then scattered by `spread`), relative to the eye, and aim at points
/// of its own triangles, on their edges `edges` of the time.
pub fn try_scene(
    d: &dyn Device,
    text: &str,
    base: &Path,
    n: usize,
    middle: Vec3,
    from: Vec3,
    spread: f64,
    edges: f64,
) -> Result<Score, String> {
    let stage = Stage::read(text, base).map_err(|e| format!("{e:?}"))?;
    let flat = crate::scene::flatten(&stage, 0, base)?;
    let prims = &flat.buffers["prims"];
    let stride = prim::STRIDE as usize;
    let count = prims.len() / stride;
    let vector = |at: usize, k: usize| -> Vec3 {
        let v =
            |j: usize| f32::from_bits(prims[at * stride + prim::DATA as usize + k * 3 + j]) as f64;
        vec3(v(0), v(1), v(2))
    };
    let mut s = 5;
    let mut random = || crate::exact::random(&mut s) as f64 / 4294967296.0;
    let mut rays: Vec<f32> = vec![];
    for _ in 0..n {
        let i = (random() * count as f64) as usize;
        let (mut u, mut v) = (random(), random());
        if u + v > 1.0 {
            (u, v) = (1.0 - u, 1.0 - v);
        }
        if random() < edges {
            match (random() * 3.0) as u32 {
                0 => u = 0.0,
                1 => v = 0.0,
                _ => v = 1.0 - u,
            }
        }
        let to = vector(i, 0) + vector(i, 1) * u + vector(i, 2) * v;
        let o = from + vec3(random() - 0.5, random() - 0.5, random() - 0.5) * spread;
        let z = random() * 2.0 - 1.0;
        let (sin, cos) = (random() * std::f64::consts::TAU).sin_cos();
        let out = vec3((1.0 - z * z).sqrt() * cos, (1.0 - z * z).sqrt() * sin, z);
        let d = (to - o).normalized();
        rays.extend([o, d, out, middle].iter().flat_map(|v| v.to_array()).map(|v| v as f32));
    }
    let p = fine::trial();
    let words = |v: &[f32]| v.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
    let buffers: Vec<Vec<u32>> = p
        .buffers
        .iter()
        .map(|b| match b.name.as_str() {
            "rays" => words(&rays),
            "out" => vec![0; n * 6],
            k => flat.buffers[k].clone(),
        })
        .collect();
    let out = run_once(d, &p, &buffers, n as u32)?
        .swap_remove(p.buffer("out").ok_or("the trial has an output")?);
    let (mut off, mut scale, mut through, mut again) =
        (vec![], vec![], 0usize, vec![0usize; fine::STEPS.count()]);
    for (r, o) in rays.chunks_exact(12).zip(out.chunks_exact(6)) {
        let v: Vec<f64> = o.iter().map(|&w| f32::from_bits(w) as f64).collect();
        if v[0] == 0.0 {
            through += 1;
            continue;
        }
        let r: Vec<f64> = r.iter().map(|&v| v as f64).collect();
        let (from, d) = (vec3(r[0], r[1], r[2]), vec3(r[3], r[4], r[5]));
        // The same ray and triangle, met in 64 bits.
        let i = v[0] as usize - 1;
        let (a, b, c) = (vector(i, 0), vector(i, 1), vector(i, 2));
        let normal = b.cross(c);
        let t = (a - from).dot(normal) / d.dot(normal);
        let far = v[1].abs().max(v[2].abs()).max(v[3].abs());
        off.push((from + d * t - vec3(v[1], v[2], v[3])).length() / far);
        scale.push(v[4] / far);
        for (k, n) in again.iter_mut().enumerate() {
            *n += v[5] as usize >> k & 1;
        }
    }
    let hits = off.len().max(1) as f64;
    off.sort_by(f64::total_cmp);
    scale.sort_by(f64::total_cmp);
    Ok(Score {
        through: through as f64 / n as f64,
        median: off[off.len() / 2],
        worst: *off.last().ok_or("no hits")?,
        again: again.into_iter().map(|n| n as f64 / hits).collect(),
        scale: scale[scale.len() / 2],
    })
}
