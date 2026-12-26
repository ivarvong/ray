//! What the tree and the canyon share: dice, noise, and meshes written as OBJ.
use crate::vector::{vec3, Vec3};
use std::f64::consts::TAU;
use std::io::Write;

/// Dice that fall alike everywhere (SplitMix64).
pub struct Dice(pub u64);
impl Dice {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ z >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ z >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ z >> 31
    }
    /// 0 to just under 1.
    pub fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    pub fn within(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.unit()
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.unit() * n as f64) as usize
    }
    /// A bell curve about 0, one wide.
    pub fn bell(&mut self) -> f64 {
        (-2.0 * (1.0 - self.unit()).ln()).sqrt() * (TAU * self.unit()).cos()
    }
    /// Any direction.
    pub fn way(&mut self) -> Vec3 {
        let (z, a) = (self.within(-1.0, 1.0), TAU * self.unit());
        let r = (1.0 - z * z).sqrt();
        vec3(r * a.cos(), r * a.sin(), z)
    }
}

pub fn mix(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}
/// 0 below `lo`, 1 above `hi`, smooth between. Either may be the larger.
pub fn ease(lo: f64, hi: f64, x: f64) -> f64 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn corner(i: i64, j: i64, k: i64) -> f64 {
    let mut h = (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (j as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F)
        ^ (k as u64).wrapping_mul(0x1656_67B1_9E37_79F9);
    h = (h ^ h >> 29).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h = (h ^ h >> 32).wrapping_mul(0x94D0_49BB_1331_11EB);
    (h >> 40) as f64 / (1u64 << 23) as f64 - 1.0
}
/// Smooth noise from -1 to 1 with features about 1 wide.
pub fn noise(x: f64, y: f64, z: f64) -> f64 {
    let (i, j, k) = (x.floor(), y.floor(), z.floor());
    let f = |t: f64| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (u, v, w) = (f(x - i), f(y - j), f(z - k));
    let (i, j, k) = (i as i64, j as i64, k as i64);
    let e = |b: i64, c: i64| mix(corner(i, j + b, k + c), corner(i + 1, j + b, k + c), u);
    mix(mix(e(0, 0), e(1, 0), v), mix(e(0, 1), e(1, 1), v), w)
}
/// Noise upon finer noise, about -1 to 1.
pub fn rough(x: f64, y: f64, z: f64, octaves: u32) -> f64 {
    let (mut p, mut a, mut s) = ((x, y, z), 0.5, 0.0);
    for _ in 0..octaves {
        s += a * noise(p.0, p.1, p.2);
        // Turned a little each time, so that no grid shows.
        p = (1.62 * p.0 + 1.22 * p.1 + 11.3, -1.22 * p.0 + 1.62 * p.1 + 5.7, 2.03 * p.2 + 3.1);
        a *= 0.5;
    }
    s
}

/// Side, up and along: a right-handed frame.
#[derive(Clone, Copy)]
pub struct Frame {
    pub side: Vec3,
    pub up: Vec3,
    pub along: Vec3,
}
impl Frame {
    pub fn of(along: Vec3, up: Vec3) -> Frame {
        let along = along.normalized();
        let s = up.cross(along);
        let side = if s.length() > 1e-6 {
            s.normalized()
        } else {
            vec3(1.0, 0.0, 0.0).cross(along).normalized()
        };
        Frame { side, up: along.cross(side), along }
    }
}
pub fn turned(v: Vec3, axis: Vec3, angle: f64) -> Vec3 {
    let (s, c) = angle.sin_cos();
    v * c + axis.cross(v) * s + axis * (axis.dot(v) * (1.0 - c))
}

#[derive(Default)]
pub struct Mesh {
    pub p: Vec<Vec3>,
    /** as many as places, or none for flat facets */
    pub n: Vec<Vec3>,
    pub t: Vec<[u32; 3]>,
}
impl Mesh {
    pub fn point(&mut self, p: Vec3, n: Vec3) -> u32 {
        self.p.push(p);
        self.n.push(n);
        self.p.len() as u32 - 1
    }
    /// A sheet of places, `w` in a row.
    pub fn sheet(at: Vec<Vec3>, w: usize) -> Mesh {
        let h = at.len() / w;
        let mut m = Mesh::default();
        for y in 0..h {
            for x in 0..w {
                let g = |x: usize, y: usize| at[y * w + x];
                let a = g((x + 1).min(w - 1), y) - g(x.saturating_sub(1), y);
                let b = g(x, (y + 1).min(h - 1)) - g(x, y.saturating_sub(1));
                m.n.push(a.cross(b).normalized());
                if x + 1 < w && y + 1 < h {
                    let i = (y * w + x) as u32;
                    let w = w as u32;
                    m.t.push([i, i + 1, i + w + 1]);
                    m.t.push([i, i + w + 1, i + w]);
                }
            }
        }
        m.p = at;
        m
    }
    pub fn save(&self, path: &std::path::Path) -> std::io::Result<()> {
        let mut f = std::io::BufWriter::with_capacity(1 << 20, std::fs::File::create(path)?);
        for p in &self.p {
            writeln!(f, "v {} {} {}", p.x as f32, p.y as f32, p.z as f32)?;
        }
        for n in &self.n {
            writeln!(f, "vn {:.4} {:.4} {:.4}", n.x, n.y, n.z)?;
        }
        for t in &self.t {
            let [a, b, c] = t.map(|i| i + 1);
            if self.n.is_empty() {
                writeln!(f, "f {a} {b} {c}")?;
            } else {
                writeln!(f, "f {a}//{a} {b}//{b} {c}//{c}")?;
            }
        }
        f.flush()
    }
}
/// Writes a mesh from two raw files: places, normals and uv in 8 numbers of 32 bits, and corners.
pub fn obj(
    places: &std::path::Path,
    corners: &std::path::Path,
    to: &std::path::Path,
) -> std::io::Result<()> {
    let (v, t) = (std::fs::read(places)?, std::fs::read(corners)?);
    let four = |b: &[u8]| [b[0], b[1], b[2], b[3]];
    let mut f = std::io::BufWriter::with_capacity(1 << 22, std::fs::File::create(to)?);
    for v in v.chunks_exact(32) {
        let [x, y, z, a, b, c, s, t] =
            std::array::from_fn(|i| f32::from_le_bytes(four(&v[4 * i..])));
        writeln!(f, "v {x:.3} {y:.3} {z:.3}\nvn {a:.4} {b:.4} {c:.4}\nvt {s:.3} {t:.3}")?;
    }
    for t in t.chunks_exact(12) {
        let [a, b, c] = std::array::from_fn(|i| u32::from_le_bytes(four(&t[4 * i..])) + 1);
        writeln!(f, "f {a}/{a}/{a} {b}/{b}/{b} {c}/{c}/{c}")?;
    }
    f.flush()
}
