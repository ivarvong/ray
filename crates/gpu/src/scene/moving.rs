//! How things move while the shutter is open, as the words of `shade::moving`.

use crate::shade::mover::{KEY, KEYS, POSE, STRIDE};
use spectra::*;
use trace::{Pose, Quat};

/// Turns and places at `KEYS` moments, against the middle of the exposure.
pub struct Course {
    pivot: Vec3,
    keys: Vec<(Quat, Vec3)>,
    pub still: bool,
}

impl Course {
    /// `pose` gives where the thing is at a time; places come out from `eye`.
    pub fn of(
        shutter: (f64, f64),
        eye: Vec3,
        pose: impl Fn(f64) -> Pose,
    ) -> Result<Course, String> {
        let middle = pose(0.5 * (shutter.0 + shutter.1));
        let poses: Vec<Pose> = (0..KEYS)
            .map(|i| pose(shutter.0 + (shutter.1 - shutter.0) * i as f64 / (KEYS - 1) as f64))
            .collect();
        if poses.iter().any(|p| (p.scale - middle.scale).length() > 1e-9 * middle.scale.length()) {
            return Err(
                "changes size while the shutter is open, which the kernel has not learned yet"
                    .into(),
            );
        }
        let mut keys: Vec<(Quat, Vec3)> = poses
            .iter()
            .map(|p| (middle.rotate.inverse().then(p.rotate), p.translate - eye))
            .collect();
        // The same turn has two signs; neighbours are blended, so they must agree.
        for k in &mut keys {
            if k.0.w < 0.0 {
                k.0 = Quat { w: -k.0.w, v: -k.0.v };
            }
        }
        let still = poses.iter().all(|p| *p == middle);
        Ok(Course { pivot: middle.translate - eye, keys, still })
    }

    /// A box that holds `b`, laid out mid-exposure, at every moment.
    pub fn sweep(&self, b: Aabb) -> Aabb {
        let corners: Vec<Vec3> = (0..8)
            .map(|i| {
                let at = |k: u32| if i >> k & 1 == 0 { b.min } else { b.max };
                vec3(at(0).x, at(1).y, at(2).z) - self.pivot
            })
            .collect();
        let all = self.keys.iter().fold(Aabb::EMPTY, |a, (q, at)| {
            corners.iter().fold(a, |a, &c| a.with(q.rotate(c) + *at))
        });
        // Between two keys a corner leaves the straight line by at most the sag
        // of its arc, r·(1 - cos(half the turn)); rounding adds a little.
        let reach = corners.iter().map(|c| c.length()).fold(0.0, f64::max);
        let sag = self
            .keys
            .windows(2)
            .map(|k| {
                let q = k[0].0.inverse().then(k[1].0);
                reach * (1.0 - q.w.abs())
            })
            .fold(0.0, f64::max);
        let grow = sag + 1e-6 * (reach + self.pivot.length());
        Aabb { min: all.min - vec3(grow, grow, grow), max: all.max + vec3(grow, grow, grow) }
    }

    /// How far the corners of `b`, laid out mid-exposure, get from where they are at first.
    pub fn travel(&self, b: Aabb) -> f64 {
        let corners = (0..8).map(|i| {
            let at = |k: u32| if i >> k & 1 == 0 { b.min } else { b.max };
            vec3(at(0).x, at(1).y, at(2).z) - self.pivot
        });
        let place = |k: usize, c: Vec3| self.keys[k].0.rotate(c) + self.keys[k].1;
        corners
            .flat_map(|c| (1..self.keys.len()).map(move |k| (place(k, c) - place(0, c)).length()))
            .fold(0.0, f64::max)
    }

    pub fn words(&self) -> Vec<u32> {
        let mut w = vec![0f64; STRIDE as usize];
        w[..3].copy_from_slice(&self.pivot.to_array());
        for (i, (q, at)) in self.keys.iter().enumerate() {
            let k = KEY as usize + i * POSE as usize;
            w[k..k + 7].copy_from_slice(&[q.v.x, q.v.y, q.v.z, q.w, at.x, at.y, at.z]);
        }
        w.into_iter().map(|v| (v as f32).to_bits()).collect()
    }
}
