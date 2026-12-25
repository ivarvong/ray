//! Triangle meshes. Triangles sit in blocks of eight f32 copies, tested all at
//! once with room for every rounding, so a block can only rule triangles out.
//! Those left are met one by one in f64, from the corners the mesh was given.
//! Hit points are rebuilt from the corners too, so they lie on the surface to
//! the last few bits however far the ray came.

use crate::{
    bvh::{above, Bvh, Part},
    shapes::area_to_angle,
    wide::{A32, F32, LANES},
};
use spectra::{vec3, Aabb, Hit, Ray, Rng, Shape, Vec3};
use std::sync::{Arc, OnceLock};

/// Counter-clockwise triangles seen from outside.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MeshData {
    pub positions: Vec<Vec3>,
    /// Empty for flat shading, else one per position.
    pub normals: Vec<Vec3>,
    /// Empty, or one per position.
    pub uvs: Vec<[f64; 2]>,
    pub triangles: Vec<[u32; 3]>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MeshError {
    NoTriangles,
    BadIndex { triangle: usize, index: u32, positions: usize },
    CountMismatch { field: &'static str, have: usize, positions: usize },
    NotFinite { position: usize },
}

impl std::fmt::Display for MeshError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            MeshError::NoTriangles => write!(f, "the mesh has no triangle with any area; add triangles"),
            MeshError::BadIndex { triangle, index, positions } =>
                write!(f, "triangle {triangle} uses position {index}, but there are {positions} positions, numbered from 0"),
            MeshError::CountMismatch { field, have, positions } =>
                write!(f, "{field} has {have} entries for {positions} positions; give one per position, or none"),
            MeshError::NotFinite { position } => write!(f, "position {position} is not a finite number"),
        }
    }
}

/// Up to eight triangles, from `center`. 44 bytes a triangle.
#[derive(Clone, Debug)]
#[repr(C)]
pub(crate) struct Block {
    v0: [A32; 3],
    e1: [A32; 3],
    e2: [A32; 3],
    center: [f64; 3],
    /// Largest coordinate from the centre, and largest of any edge.
    reach: f32,
    edge: f32,
    /// The caller's number for each triangle.
    pub tri: [u32; LANES],
}

/// All that a hit needs of one corner, side by side: most of the cost of a hit
/// is waiting for memory.
#[derive(Clone, Copy, Debug)]
#[repr(C)]
struct Vertex {
    p: Vec3,
    n: [f32; 3],
    uv: [f32; 2],
}

/// Cheap to clone: all copies share one surface.
#[derive(Clone, Debug)]
pub struct Mesh(Arc<Inner>);

/// `own` is a hierarchy over this mesh alone. A mesh that stands still in one
/// place is met through the scene's hierarchy instead and never builds it.
#[derive(Debug)]
struct Inner {
    vertices: Vec<Vertex>,
    triangles: Vec<[u32; 3]>,
    smooth: bool,
    mapped: bool,
    bounds: Aabb,
    own: OnceLock<Own>,
    cdf: Vec<f64>,
    /** where to look in `cdf` */
    guide: Vec<u32>,
    area: f64,
}

#[derive(Debug)]
pub(crate) struct Own {
    pub bvh: Bvh,
    pub blocks: Vec<Block>,
}

impl Mesh {
    pub fn new(mut data: MeshData) -> Result<Mesh, MeshError> {
        let n = data.positions.len();
        for (field, have) in [("normals", data.normals.len()), ("uvs", data.uvs.len())] {
            if have != 0 && have != n {
                return Err(MeshError::CountMismatch { field, have, positions: n });
            }
        }
        if let Some(position) =
            data.positions.iter().position(|p| !p.to_array().iter().all(|c| c.is_finite()))
        {
            return Err(MeshError::NotFinite { position });
        }
        for (triangle, t) in data.triangles.iter().enumerate() {
            if let Some(&index) = t.iter().find(|&&i| i as usize >= n) {
                return Err(MeshError::BadIndex { triangle, index, positions: n });
            }
        }
        let area_of = |positions: &[Vec3], t: &[u32; 3]| {
            let [a, b, c] = t.map(|i| positions[i as usize]);
            (b - a).cross(c - a).length() * 0.5
        };
        // Slivers such as those at the pole of a turned shape hit rays at random.
        data.triangles.retain(|t| {
            let [a, b, c] = t.map(|i| data.positions[i as usize]);
            area_of(&data.positions, t) > 1e-12 * (b - a).dot(b - a).max((c - a).dot(c - a))
        });
        if data.triangles.is_empty() {
            return Err(MeshError::NoTriangles);
        }
        let bounds = data
            .triangles
            .iter()
            .flatten()
            .fold(Aabb::EMPTY, |b, &i| b.with(data.positions[i as usize]));
        let mut cdf = Vec::with_capacity(data.triangles.len());
        let mut area = 0.0;
        for t in &data.triangles {
            area += area_of(&data.positions, t);
            cdf.push(area);
        }
        let vertices = data
            .positions
            .iter()
            .enumerate()
            .map(|(i, &p)| Vertex {
                p,
                n: data.normals.get(i).map_or([0.0; 3], |n| n.to_array().map(|c| c as f32)),
                uv: data.uvs.get(i).map_or([0.0; 2], |uv| uv.map(|c| c as f32)),
            })
            .collect();
        let (smooth, mapped) = (!data.normals.is_empty(), !data.uvs.is_empty());
        let guide = guide(&cdf, area);
        Ok(Mesh(Arc::new(Inner {
            vertices,
            triangles: data.triangles,
            smooth,
            mapped,
            bounds,
            own: OnceLock::new(),
            cdf,
            guide,
            area,
        })))
    }

    pub fn len(&self) -> usize {
        self.0.triangles.len()
    }
    /// How fast each of its uvs changes along it, per metre, on average over its
    /// area. `None` if it came without uvs.
    pub fn uv_per_metre(&self) -> Option<[f64; 2]> {
        if !self.0.mapped {
            return None;
        }
        let mut sum = [0.0; 2];
        for t in &self.0.triangles {
            let [a, b, c] = t.map(|i| &self.0.vertices[i as usize]);
            let (e1, e2) = (b.p - a.p, c.p - a.p);
            let n = e1.cross(e2);
            for (k, sum) in sum.iter_mut().enumerate() {
                let (d1, d2) = ((b.uv[k] - a.uv[k]) as f64, (c.uv[k] - a.uv[k]) as f64);
                // The gradient times twice the area.
                *sum += (e2.cross(n) * d1 + n.cross(e1) * d2).length() / n.length();
            }
        }
        Some(sum.map(|s| 0.5 * s / self.0.area))
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// The same for copies of one mesh, and for nothing else alive.
    pub(crate) fn key(&self) -> *const () {
        Arc::as_ptr(&self.0) as *const ()
    }

    pub(crate) fn own(&self) -> &Own {
        self.0.own.get_or_init(|| {
            let mut blocks = Vec::with_capacity(self.len().div_ceil(6));
            let bvh = Bvh::build(
                self.len(),
                |t| around(&self.corners(t)),
                LANES,
                |_| false,
                |leaf| {
                    blocks.push(Block::new(leaf, |t| self.corners(t)));
                    blocks.len() as u32 - 1
                },
            );
            blocks.shrink_to_fit();
            Own { bvh, blocks }
        })
    }

    /// The nearest hit in one branch of `own`.
    pub(crate) fn nearest(&self, part: Part, ray: &Ray, t_max: f64) -> Option<Spot> {
        let (own, beam) = (self.own(), Beam::of(ray));
        let mut best = None;
        own.bvh.walk_part(part, &Ray { t_max, ..*ray }, |block, t_max| {
            let Some(s) =
                own.blocks[block as usize].nearest(ray, &beam, t_max, |t| self.corners(t))
            else {
                return Some(t_max);
            };
            best = Some(s);
            Some(s.t)
        });
        best
    }
    pub(crate) fn blocks_part(&self, part: Part, ray: &Ray, t_max: f64) -> bool {
        let (own, beam) = (self.own(), Beam::of(ray));
        let mut any = false;
        own.bvh.walk_part(part, &Ray { t_max, ..*ray }, |block, t_max| {
            any = own.blocks[block as usize].any(ray, &beam, t_max, |t| self.corners(t));
            (!any).then_some(t_max)
        });
        any
    }

    pub(crate) fn corners(&self, tri: u32) -> [Vec3; 3] {
        self.0.triangles[tri as usize].map(|i| self.0.vertices[i as usize].p)
    }

    fn spot(&self, time: f64, rng: &mut Rng) -> Hit {
        let tri = find(&self.0.cdf, &self.0.guide, self.0.area, rng.f64());
        let [r, s] = rng.pair();
        let k = r.sqrt();
        self.surface(Spot { tri: tri as u32, t: 0.0, u: k * (1.0 - s), v: k * s }, time)
    }

    pub(crate) fn surface(&self, Spot { tri, t, u, v }: Spot, time: f64) -> Hit {
        let [x, y, z] = self.0.triangles[tri as usize].map(|i| &self.0.vertices[i as usize]);
        let (a, b, c) = (x.p, y.p, z.p);
        let w = 1.0 - u - v;
        let mix = |x: f32, y: f32, z: f32| x as f64 * w + y as f64 * u + z as f64 * v;
        let ng = (b - a).cross(c - a).normalized();
        let ns = if !self.0.smooth {
            ng
        } else {
            let n: Vec3 = std::array::from_fn(|i| mix(x.n[i], y.n[i], z.n[i])).into();
            let len = n.length();
            if len > 0.0 {
                n / len
            } else {
                ng
            }
        };
        let uv = if !self.0.mapped {
            [u, v]
        } else {
            std::array::from_fn(|i| mix(x.uv[i], y.uv[i], z.uv[i]))
        };
        Hit { t, p: a + (b - a) * u + (c - a) * v, ng, ns, uv, time }
    }
}

/// Where a ray meets one triangle.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Spot {
    pub tri: u32,
    pub t: f64,
    pub u: f64,
    pub v: f64,
}

/// Möller-Trumbore for one triangle, first corner and two edges.
#[inline(always)]
fn meet(ray: &Ray, t_max: f64, [a, b, c]: [Vec3; 3]) -> Option<(f64, f64, f64)> {
    let (e1, e2, s) = (b - a, c - a, ray.origin - a);
    let p = ray.dir.cross(e2);
    let q = s.cross(e1);
    let inv = 1.0 / e1.dot(p);
    let (u, v, t) = (s.dot(p) * inv, ray.dir.dot(q) * inv, e2.dot(q) * inv);
    ((u >= 0.0) & (v >= 0.0) & (u + v <= 1.0) & (t > 0.0) & (t < t_max)).then_some((t, u, v))
}

/// A ray's direction with every component in all lanes.
pub(crate) struct Beam([F32; 3]);
impl Beam {
    #[inline(always)]
    pub fn of(ray: &Ray) -> Beam {
        Beam(ray.dir.to_array().map(|d| F32::splat(d as f32)))
    }
}

#[inline(always)]
fn cross(a: [F32; 3], b: [F32; 3]) -> [F32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
#[inline(always)]
fn dot(a: [F32; 3], b: [F32; 3]) -> F32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn around(corners: &[Vec3; 3]) -> Aabb {
    corners.iter().fold(Aabb::EMPTY, |b, &p| b.with(p))
}

impl Block {
    /// Up to eight triangles, by their numbers.
    pub fn new(triangles: impl Iterator<Item = u32>, corners: impl Fn(u32) -> [Vec3; 3]) -> Block {
        let mut all = [(u32::MAX, [vec3(f64::NAN, f64::NAN, f64::NAN); 3]); LANES];
        let mut n = 0;
        for t in triangles {
            all[n] = (t, corners(t));
            n += 1;
        }
        let center = all[..n].iter().fold(Aabb::EMPTY, |b, (_, c)| b.union(around(c))).center();
        // Empty lanes start nowhere, so nothing ever hits them.
        let none = A32([0.0; LANES]);
        let mut b = Block {
            v0: [A32([f32::NAN; LANES]); 3],
            e1: [none; 3],
            e2: [none; 3],
            center: center.to_array(),
            reach: 0.0,
            edge: 0.0,
            tri: all.map(|t| t.0),
        };
        for (lane, &(_, [p0, p1, p2])) in all[..n].iter().enumerate() {
            let (v0, e1, e2) =
                ((p0 - center).to_array(), (p1 - p0).to_array(), (p2 - p0).to_array());
            for a in 0..3 {
                (b.v0[a].0[lane], b.e1[a].0[lane], b.e2[a].0[lane]) =
                    (v0[a] as f32, e1[a] as f32, e2[a] as f32);
                b.reach = b.reach.max(v0[a].abs() as f32);
                b.edge = b.edge.max(e1[a].abs() as f32).max(e2[a].abs() as f32);
            }
        }
        b
    }

    /// Lanes that `ray` may hit before `t_max`: all that it does, and few others.
    #[inline(always)]
    pub fn near(&self, ray: &Ray, d: &Beam, t_max: f64) -> u32 {
        let load = |v: &[A32; 3]| [F32::load(&v[0]), F32::load(&v[1]), F32::load(&v[2])];
        let (v0, e1, e2) = (load(&self.v0), load(&self.e1), load(&self.e2));
        let o = ray.origin.to_array();
        let from: [f32; 3] = std::array::from_fn(|a| (o[a] - self.center[a]) as f32);
        // With S the longest way to a corner and E the longest edge, along one
        // axis, each product below is off by less than 60 half units of S·E,
        // S·E·E or E·E. The slack is twice that.
        let far = from[0].abs().max(from[1].abs()).max(from[2].abs()) + self.reach;
        const UNIT: f32 = 60.0 * f32::EPSILON;
        let (side, depth, bend) = (
            UNIT * far * self.edge,
            UNIT * far * self.edge * self.edge,
            UNIT * self.edge * self.edge,
        );
        let s: [F32; 3] = std::array::from_fn(|a| F32::splat(from[a]) - v0[a]);
        let p = cross(d.0, e2);
        let q = cross(s, e1);
        let det = dot(e1, p);
        let (u, v, t) = (dot(s, p).flip(det), dot(d.0, q).flip(det), dot(e2, q).flip(det));
        let size = det.flip(det) + F32::splat(bend);
        let (zero, side) = (F32::splat(0.0), F32::splat(side));
        // Everything is multiplied by |det| instead of divided by it.
        let met =
            zero.le(u + side)
                & zero.le(v + side)
                & (u + v).le(size + side + side)
                & zero.le(t + F32::splat(depth))
                & t.le(size * F32::splat(above(t_max) * (1.0 + 2.0 * f32::EPSILON))
                    + F32::splat(depth));
        met.bits()
    }

    /// The nearest triangle before `t_max`. `corners` finds one by its number.
    #[inline(always)]
    pub fn nearest(
        &self,
        ray: &Ray,
        d: &Beam,
        mut t_max: f64,
        corners: impl Fn(u32) -> [Vec3; 3],
    ) -> Option<Spot> {
        let mut best = None;
        for i in each(self.near(ray, d, t_max)) {
            let tri = self.tri[i];
            if let Some((t, u, v)) = meet(ray, t_max, corners(tri)) {
                t_max = t;
                best = Some(Spot { tri, t, u, v });
            }
        }
        best
    }
    #[inline(always)]
    pub fn any(&self, ray: &Ray, d: &Beam, t_max: f64, corners: impl Fn(u32) -> [Vec3; 3]) -> bool {
        each(self.near(ray, d, t_max)).any(|i| meet(ray, t_max, corners(self.tri[i])).is_some())
    }
}

/// The places of the ones in `bits`.
#[inline(always)]
fn each(mut bits: u32) -> impl Iterator<Item = usize> {
    std::iter::from_fn(move || {
        (bits != 0).then(|| {
            let i = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            i
        })
    })
}

impl Shape for Mesh {
    fn bounds(&self) -> Option<Aabb> {
        Some(self.0.bounds)
    }
    fn hit(&self, ray: &Ray) -> Option<Hit> {
        self.nearest(self.own().bvh.whole(), ray, ray.t_max).map(|s| self.surface(s, ray.time))
    }
    fn occludes(&self, ray: &Ray) -> bool {
        self.blocks_part(self.own().bvh.whole(), ray, ray.t_max)
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    fn can_sample(&self) -> bool {
        true
    }
    fn sample_point(&self, time: f64, rng: &mut Rng) -> Option<(Hit, f64)> {
        Some((self.spot(time, rng), 1.0 / self.0.area))
    }
    fn sample(&self, from: Vec3, time: f64, rng: &mut Rng) -> Option<(Vec3, f64)> {
        let h = self.spot(time, rng);
        let (dir, _) = area_to_angle(from, h.p, h.ng, self.0.area)?;
        // Other triangles may lie along the same direction; all could have picked it.
        let pdf = self.pdf(from, dir, time);
        (pdf > 0.0).then_some((dir, pdf))
    }
    fn pdf(&self, from: Vec3, dir: Vec3, time: f64) -> f64 {
        let ray = Ray { origin: from, dir, t_max: f64::INFINITY, time };
        let beam = Beam::of(&ray);
        let mut pdf = 0.0;
        let own = self.own();
        own.bvh.walk(&ray, |block, t_max| {
            let b = &own.blocks[block as usize];
            for i in each(b.near(&ray, &beam, t_max)) {
                let [p0, p1, p2] = self.corners(b.tri[i]);
                if let Some((t, ..)) = meet(&ray, t_max, [p0, p1, p2]) {
                    let cos = dir.dot((p1 - p0).cross(p2 - p0).normalized()).abs();
                    pdf += t * t / (cos * self.0.area);
                }
            }
            Some(t_max)
        });
        pdf
    }
}

/// The first triangle that ends past the share `r` of the whole area.
fn find(cdf: &[f64], guide: &[u32], area: f64, r: f64) -> usize {
    let x = r * area;
    let k = (r * (guide.len() - 1) as f64) as usize;
    let (lo, hi) = (guide[k] as usize, guide[k + 1] as usize);
    let mut tri = lo + cdf[lo..hi].partition_point(|&c| c <= x);
    // Rounding may have put it one step off.
    while tri + 1 < cdf.len() && cdf[tri] <= x {
        tri += 1;
    }
    while tri > 0 && cdf[tri - 1] > x {
        tri -= 1;
    }
    tri
}

/// Splits 0 to 1 into even steps and notes the first triangle that ends past
/// the start of each, so that a search has only a few left to look through.
fn guide(cdf: &[f64], area: f64) -> Vec<u32> {
    let last = cdf.len() - 1;
    let steps = cdf.len().div_ceil(4);
    let mut at = 0;
    (0..=steps)
        .map(|k| {
            let x = k as f64 / steps as f64 * area;
            while at < last && cdf[at] <= x {
                at += 1;
            }
            at as u32
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every triangle, with no hierarchy and no f32 in the way.
    fn slow(m: &Mesh, ray: &Ray) -> f64 {
        (0..m.len() as u32)
            .filter_map(|t| meet(ray, ray.t_max, m.corners(t)))
            .map(|h| h.0)
            .fold(f64::INFINITY, f64::min)
    }

    /// A bumpy ball of size `r` around `at`: thousands of small triangles.
    fn ball(at: Vec3, r: f64) -> Mesh {
        let (nu, nv) = (60u32, 40u32);
        let mut d = MeshData::default();
        for v in 0..=nv {
            for u in 0..nu {
                // Stops short of the poles, where triangles would have no width.
                let (a, b) = (
                    std::f64::consts::TAU * u as f64 / nu as f64,
                    0.1 + 2.94 * v as f64 / nv as f64,
                );
                let k = r * (1.0 + 0.2 * (5.0 * a).sin() * (4.0 * b).sin());
                d.positions.push(at + vec3(b.sin() * a.cos(), b.sin() * a.sin(), b.cos()) * k);
            }
        }
        for v in 0..nv {
            for u in 0..nu {
                let id = |u: u32, v: u32| v * nu + u % nu;
                d.triangles.push([id(u, v), id(u, v + 1), id(u + 1, v + 1)]);
                d.triangles.push([id(u, v), id(u + 1, v + 1), id(u + 1, v)]);
            }
        }
        Mesh::new(d).unwrap()
    }

    /// Boxes are f32, so this is where a rounding mistake would show: rays from
    /// inside, from nearby, from as far as the Sun, along axes, and at edges
    /// and corners, on meshes from a grain of sand to the Moon.
    #[test]
    fn guided_searches_find_what_plain_ones_do() {
        // Areas from tiny to large, some zero.
        let mut area = 0.0;
        let cdf: Vec<f64> = (0..997u32)
            .map(|i| {
                area += if i % 7 == 0 { 0.0 } else { 10f64.powi(-((i * i % 13) as i32)) };
                area
            })
            .collect();
        let g = guide(&cdf, area);
        for r in (0..1u64 << 32)
            .step_by(99_991)
            .chain((0..=g.len() as u64).map(|k| (k << 32) / g.len() as u64))
            .chain([u32::MAX as u64])
        {
            let r = r.min(u32::MAX as u64) as f64 / (1u64 << 32) as f64;
            assert_eq!(
                find(&cdf, &g, area, r),
                cdf.partition_point(|&c| c <= r * area).min(cdf.len() - 1),
                "{r}"
            );
        }
    }
    #[test]
    fn the_hierarchy_finds_what_testing_everything_finds() {
        for (at, r) in [
            (vec3(0.0, 0.0, 0.0), 0.04),
            (vec3(0.3, -2.0, 5.0), 1e-4),
            (vec3(3e8, 1e8, -2e8), 1.7e6),
            (vec3(1000.0, 0.0, 0.0), 1.0),
        ] {
            let m = ball(at, r);
            let mut rng = Rng::new(5, 0, 0, 0);
            let unit = |rng: &mut Rng| {
                let z = 2.0 * rng.f64() - 1.0;
                let a = 6.283 * rng.f64();
                let s = (1.0 - z * z).sqrt();
                vec3(s * a.cos(), s * a.sin(), z)
            };
            let mut hits = 0;
            for k in 0..6000 {
                let away = [0.0, 0.5, 1.0, 3.0, 1e3, 1e7][k % 6];
                let origin = at + unit(&mut rng) * (r * away);
                let corner = m.0.vertices[(rng.f64() * m.0.vertices.len() as f64) as usize].p;
                let other = m.0.vertices[(rng.f64() * m.0.vertices.len() as f64) as usize].p;
                let dir = match k / 6 % 5 {
                    0 => unit(&mut rng),
                    1 => (corner - origin).normalized(),
                    2 => ((corner + other) * 0.5 - origin).normalized(),
                    3 => [vec3(1.0, 0.0, 0.0), vec3(0.0, -1.0, 0.0), vec3(0.0, -0.0, 1.0)][k % 3],
                    _ => (at + unit(&mut rng) * (r * rng.f64()) - origin).normalized(),
                };
                let ray = Ray {
                    origin,
                    dir,
                    t_max: if k % 7 == 0 { r * away } else { f64::INFINITY },
                    time: 0.0,
                };
                let want = slow(&m, &ray);
                let got = m.hit(&ray).map_or(f64::INFINITY, |h| h.t);
                assert_eq!(got, want, "ray {k} {ray:?}, ball of {r} m");
                assert_eq!(m.occludes(&ray), want < f64::INFINITY);
                hits += u32::from(want < f64::INFINITY);
            }
            assert!(hits > 2000, "{hits}");
        }
    }
}
