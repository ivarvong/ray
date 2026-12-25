//! Pictures on surfaces as words; `shade::paint` reads them.

use super::words;
use crate::shade::{picture, NONE};
use look::{
    color::{from_srgb, Uplift},
    paint::Lay,
    texture::{Edge, Texture},
};
use render::scene as s;
use spectra::*;
use std::sync::Arc;
use trace::Pose;

/// The table of codes, the grid of reflectances, then pictures and rows as they
/// come. Empty while there is no picture.
#[derive(Default)]
pub struct Pictures {
    pub words: Vec<u32>,
    kept: Vec<(Arc<Texture>, [u32; 3])>,
}

impl Pictures {
    /// Where its levels are listed, how many more than one, and whether the first is in codes.
    fn keep(&mut self, t: &Arc<Texture>) -> [u32; 3] {
        if let Some(k) = self.kept.iter().find(|k| Arc::ptr_eq(&k.0, t)) {
            return k.1;
        }
        if self.words.is_empty() {
            self.words.extend((0..256).map(|i| (from_srgb(i as f64 / 255.0) as f32).to_bits()));
            let step = |i: u32| (i as f64 / (picture::STEPS - 1) as f64).powi(2);
            let n = picture::STEPS;
            for i in 0..n * n * n {
                let mix = Uplift::get().mix([step(i % n), step(i / n % n), step(i / n / n)]);
                let node =
                    mix.into_iter().max_by(|a, b| a.0.total_cmp(&b.0)).expect("four of them").1;
                self.words.extend(node.0.map(|c| (c as f32).to_bits()));
            }
        }
        // Asked for in the middle of a texel at a level's own width, it is that texel.
        let texel = |level: i32, w: usize, h: usize, i: usize| {
            t.at(
                [((i % w) as f64 + 0.5) / w as f64, 1.0 - ((i / w) as f64 + 0.5) / h as f64],
                2f64.powi(level),
                [Edge::Hold; 2],
            )
        };
        // Its three codes, or `NONE` if 8 bits do not hold it.
        let codes: Vec<f64> = (0..256).map(|i| from_srgb(i as f64 / 255.0)).collect();
        let coded = |c: [f64; 3]| {
            c.iter().rev().fold(0, |all, &c| {
                let k = codes.partition_point(|&k| k < c - 1e-7);
                if all != NONE && k < 256 && codes[k] < c + 1e-7 {
                    all << 8 | k as u32
                } else {
                    NONE
                }
            })
        };
        let [mut w, mut h] = t.size();
        let (mut table, mut level) = (vec![], 0);
        let first = host::map(w * h, |i| coded(texel(0, w, h, i)));
        let exact = !first.contains(&NONE);
        loop {
            table.extend([self.words.len() as u32, w as u32, h as u32]);
            if level == 0 && exact {
                self.words.extend(&first);
            } else {
                self.words.extend(
                    host::map(w * h, |i| {
                        let [r, g, b] = texel(level, w, h, i)
                            .map(|v| (v.clamp(0.0, 1.0).sqrt() * 65_535.0).round() as u32);
                        [r | g << 16, b]
                    })
                    .as_flattened(),
                );
            }
            if w == 1 && h == 1 {
                break;
            }
            (w, h, level) = ((w / 2).max(1), (h / 2).max(1), level + 1);
        }
        let at = self.words.len() as u32;
        self.words.extend(table);
        self.kept.push((t.clone(), [at, level as u32, exact as u32]));
        self.kept[self.kept.len() - 1].1
    }

    /// A row for one object at `pose`; `eye` is the origin of the kernel's world,
    /// and `sees` how wide a sample is there for each metre from it.
    pub fn row(
        &mut self,
        (t, lay, per_metre): (&Arc<Texture>, Lay, [f64; 2]),
        shape: &s::Shape,
        pose: Pose,
        eye: Vec3,
        sees: f64,
    ) -> u32 {
        let [levels, top, coded] = self.keep(t);
        let [w, h] = t.size().map(|n| n as f64);
        let scale = pose.scale;
        let most = scale.abs().to_array().into_iter().fold(0.0, f64::max);
        let axes = [vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0), vec3(0.0, 0.0, 1.0)]
            .map(|a| pose.rotate.rotate(a));
        let own = |v: Vec3| {
            axes[0] * (v.x / scale.x) + axes[1] * (v.y / scale.y) + axes[2] * (v.z / scale.z)
        };
        // `v` dot a place in the shape's own space, plus `more`, less whole tiles if it repeats.
        let line = |v: Vec3, more: f64, repeats: bool| {
            let v = own(v);
            let end = v.dot(eye - pose.translate) + more;
            [v.x, v.y, v.z, if repeats { end - end.floor() } else { end }]
        };
        let none = [0.0; 4];
        let edge = |e: Edge| (e == Edge::Hold) as u32;
        let (kind, hold, fine, rows, norm) = match lay {
            Lay::Flat { from, corner, right, up, size } => {
                let (dx, dy) = if corner { (0.0, 0.0) } else { (0.5, 0.5) };
                let (right, up) = (right * (1.0 / size), up * (w / (h * size)));
                (
                    picture::LINEAR,
                    [0; 2],
                    w / size,
                    [
                        line(right, dx - from.dot(right), true),
                        line(-up, 1.0 - dy + from.dot(up), true),
                        none,
                        none,
                    ],
                    [0.0; 3],
                )
            }
            Lay::Around { size } => {
                let (k, up) = (1.0 / size, w / (h * size));
                let [x, y, z] = [vec3(1.0, 0.0, 0.0), vec3(0.0, 1.0, 0.0), vec3(0.0, 0.0, 1.0)];
                let s = scale.to_array().map(|s| (s / most).powi(2));
                (
                    picture::AROUND,
                    [0; 2],
                    w / size,
                    [
                        line(x * k, 0.0, true),
                        line(y * k, 0.0, true),
                        line(z * up, 0.0, true),
                        line(y * up, 0.0, true),
                    ],
                    [s[0] / k, s[1] / k, s[2] / up],
                )
            }
            Lay::Uv { edges, down } => {
                let fine = (per_metre[0] * w).min(per_metre[1] * h);
                let hold = edges.map(edge);
                match shape {
                    s::Shape::Quad(q) => {
                        // Numbers that are 1 at the far corner of one side and 0 along the other.
                        let n = q.u.cross(q.v);
                        let (a, b) = (q.v.cross(n), n.cross(q.u));
                        let (a, b) = (a * (1.0 / a.dot(q.u)), b * (1.0 / b.dot(q.v)));
                        let b = if down { -b } else { b };
                        let from = if down { 0.0 } else { 1.0 };
                        (
                            picture::LINEAR,
                            hold,
                            fine,
                            [
                                line(a, -q.corner.dot(a), false),
                                line(-b, from + q.corner.dot(b), false),
                                none,
                                none,
                            ],
                            [0.0; 3],
                        )
                    }
                    s::Shape::Sphere(_) => {
                        let turned: [[f64; 4]; 3] = std::array::from_fn(|i| {
                            let a = axes[i] * scale.to_array()[i].signum();
                            [a.x, a.y, a.z, 0.0]
                        });
                        (
                            picture::GLOBE,
                            hold,
                            fine,
                            [turned[0], turned[1], turned[2], none],
                            [0.0; 3],
                        )
                    }
                    _ => (picture::MESH, hold, fine, [none; 4], [0.0; 3]),
                }
            }
        };
        let at = self.words.len() as u32;
        self.words.extend([
            kind,
            levels,
            top,
            hold[0],
            hold[1],
            ((fine * sees / most) as f32).to_bits(),
            coded,
        ]);
        self.words.extend(words(norm.into()));
        self.words.extend(rows.as_flattened().iter().map(|&v| (v as f32).to_bits()));
        debug_assert_eq!(self.words.len() as u32 - at, picture::STRIDE);
        at
    }
}
