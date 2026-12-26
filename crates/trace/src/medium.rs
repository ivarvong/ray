//! What can fill a place: the same everywhere, or thicker here and thinner there.

use crate::basic::Curve;
use spectra::*;
use std::f64::consts::PI;
use std::sync::Arc;

/// Turns light by how far off straight on alone, as small round things do on
/// average: `lean` is the mean cosine, 0 evenly all round, towards 1 nearly
/// straight on, below 0 mostly back (Henyey and Greenstein 1941).
#[derive(Clone)]
pub struct Haze {
    /** per metre */
    pub scatter: Curve,
    /** per metre */
    pub absorb: Curve,
    /** radiance per metre */
    pub glow: Option<Curve>,
    pub lean: f64,
}

pub fn lean(g: f64, cos: f64) -> f64 {
    let d = 1.0 + g * g - 2.0 * g * cos;
    (1.0 - g * g) / (4.0 * PI * d * d.sqrt())
}

/// A direction whose cosine to `ahead` comes as often as `lean` says.
pub fn leaning(g: f64, ahead: Vec3, rng: &mut Rng) -> (Vec3, f64) {
    let [u, v] = rng.pair();
    let cos = if g.abs() < 1e-4 {
        1.0 - 2.0 * u + 1.5 * g * (1.0 - (1.0 - 2.0 * u).powi(2))
    } else {
        let s = (1.0 - g * g) / (1.0 + g - 2.0 * g * u);
        (1.0 + g * g - s * s) / (2.0 * g)
    }
    .clamp(-1.0, 1.0);
    let ((a, b), sin, phi) = (ahead.tangents(), (1.0 - cos * cos).max(0.0).sqrt(), 2.0 * PI * v);
    ((a * (sin * phi.cos()) + b * (sin * phi.sin()) + ahead * cos).normalized(), lean(g, cos))
}

impl Haze {
    fn stuff(&self, l: &Wavelengths) -> Stuff {
        Stuff {
            scatter: self.scatter.eval(l),
            absorb: self.absorb.eval(l),
            glow: self.glow.as_ref().map_or(Spectrum::ZERO, |g| g.eval(l)),
        }
    }
}

impl Medium for Haze {
    fn at(&self, _: Vec3, _: f64, l: &Wavelengths) -> Stuff {
        self.stuff(l)
    }
    fn even(&self, l: &Wavelengths) -> Option<Stuff> {
        Some(self.stuff(l))
    }
    fn most(&self, _: &Ray, l: &Wavelengths) -> (Spectrum, f64) {
        (self.stuff(l).taken(), f64::INFINITY)
    }
    fn turned(&self, _: Vec3, wo: Vec3, wi: Vec3, _: &Wavelengths) -> (Spectrum, f64) {
        let p = lean(self.lean, -wo.dot(wi));
        (Spectrum::ONE * p, p)
    }
    fn turn(&self, _: Vec3, wo: Vec3, _: &Wavelengths, rng: &mut Rng) -> Scatter {
        let (dir, pdf) = leaning(self.lean, -wo, rng);
        Scatter { dir, weight: Spectrum::ONE, pdf: Some(pdf), dispersive: false }
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}

/// How thick something is from place to place.
pub trait Density: Send + Sync {
    /// Never below zero.
    fn at(&self, p: Vec3, time: f64) -> f64;
    /// No less than `at` from the start of the ray to the distance given with it.
    fn most(&self, ray: &Ray) -> (f64, f64);
    /// `at` added up along a ray, exactly, or `None` where that isn't known.
    fn sum(&self, _ray: &Ray, _to: f64) -> Option<f64> {
        None
    }
    /// How far it is until `a` per metre and `b` times that come to `sum`; `None`
    /// if they don't before `to`. Only asked where `sum` knows.
    fn reach(&self, _ray: &Ray, _to: f64, _a: f64, _b: f64, _sum: f64) -> Option<f64> {
        None
    }
}

/// So much of a medium that is the same everywhere, by place.
#[derive(Clone)]
pub struct Drift {
    pub of: Arc<dyn Medium>,
    pub density: Arc<dyn Density>,
}

impl Medium for Drift {
    fn at(&self, p: Vec3, time: f64, l: &Wavelengths) -> Stuff {
        let (s, d) = (self.of.at(p, time, l), self.density.at(p, time));
        Stuff { scatter: s.scatter * d, absorb: s.absorb * d, glow: s.glow * d }
    }
    fn most(&self, ray: &Ray, l: &Wavelengths) -> (Spectrum, f64) {
        let ((m, a), (d, b)) = (self.of.most(ray, l), self.density.most(ray));
        (m * d, a.min(b))
    }
    fn along(&self, ray: &Ray, to: f64, l: &Wavelengths) -> Option<Spectrum> {
        let s = self.of.even(l).filter(|s| s.glow == Spectrum::ZERO)?;
        Some(s.taken() * self.density.sum(ray, to)?)
    }
    fn reach(
        &self,
        ray: &Ray,
        to: f64,
        of: Spectrum,
        more: f64,
        sum: f64,
        l: &Wavelengths,
    ) -> Option<f64> {
        self.density.reach(ray, to, more, (self.of.even(l)?.taken() * of).0.iter().sum(), sum)
    }
    fn turned(&self, p: Vec3, wo: Vec3, wi: Vec3, l: &Wavelengths) -> (Spectrum, f64) {
        self.of.turned(p, wo, wi, l)
    }
    fn turn(&self, p: Vec3, wo: Vec3, l: &Wavelengths, rng: &mut Rng) -> Scatter {
        self.of.turn(p, wo, l, rng)
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}

/// Densities at the corners of a grid of cells that fills a box, x fastest and z
/// slowest, with straight lines between. Nothing outside the box.
#[derive(Clone)]
pub struct Grid {
    low: Vec3,
    cell: Vec3,
    size: [usize; 3],
    values: Vec<f32>,
    /** the most in each block of `BLOCK` cells a side, and one cell around it */
    most: Vec<f32>,
    blocks: [usize; 3],
}

const BLOCK: usize = 8;

impl Grid {
    /// `None` unless there are two or more a side, as many as `size` says, none
    /// below zero, and the box has room.
    pub fn new(low: Vec3, high: Vec3, size: [usize; 3], values: Vec<f32>) -> Option<Grid> {
        let d = high - low;
        if size.iter().any(|n| *n < 2)
            || size[0].checked_mul(size[1])?.checked_mul(size[2])? != values.len()
            || values.iter().any(|v| !(v.is_finite() && *v >= 0.0))
            || !(d.x > 0.0 && d.y > 0.0 && d.z > 0.0)
        {
            return None;
        }
        let blocks = size.map(|n| (n - 1).div_ceil(BLOCK));
        let mut most = vec![0.0f32; blocks.iter().product()];
        for (i, most) in most.iter_mut().enumerate() {
            let at = [i % blocks[0], i / blocks[0] % blocks[1], i / blocks[0] / blocks[1]];
            let span = |k: usize| {
                (at[k] * BLOCK).saturating_sub(1)..=(at[k] * BLOCK + BLOCK + 1).min(size[k] - 1)
            };
            for z in span(2) {
                for y in span(1) {
                    for x in span(0) {
                        *most = most.max(values[(z * size[1] + y) * size[0] + x]);
                    }
                }
            }
        }
        let cell = vec3(
            d.x / (size[0] - 1) as f64,
            d.y / (size[1] - 1) as f64,
            d.z / (size[2] - 1) as f64,
        );
        Some(Grid { low, cell, size, values, most, blocks })
    }
    /// Goes through the cells that a ray crosses before `to`, and gives `visit` where
    /// it goes in and out, and the density on that way if there is any.
    fn cells<T>(
        &self,
        ray: &Ray,
        to: f64,
        mut visit: impl FnMut(f64, f64, Option<&Line>) -> Option<T>,
    ) -> Option<T> {
        let (g, d) = (
            self.place(ray.origin),
            [ray.dir.x / self.cell.x, ray.dir.y / self.cell.y, ray.dir.z / self.cell.z],
        );
        let (mut t, mut end) = (0.0f64, to);
        for k in 0..3 {
            let top = (self.size[k] - 1) as f64;
            if d[k] == 0.0 {
                if g[k] < 0.0 || g[k] > top {
                    return None;
                }
                continue;
            }
            let (a, b) = (-g[k] / d[k], (top - g[k]) / d[k]);
            (t, end) = (t.max(a.min(b)), end.min(a.max(b)));
        }
        if t >= end {
            return None;
        }
        let mut at: [usize; 3] = std::array::from_fn(|k| {
            let x = g[k] + d[k] * t;
            // On a wall between two, the one that the ray goes into.
            let i = if d[k] < 0.0 { x.ceil() - 1.0 } else { x.floor() };
            (i.max(0.0) as usize).min(self.size[k] - 2)
        });
        let wall = |at: &[usize; 3], k: usize| {
            if d[k] == 0.0 {
                f64::INFINITY
            } else {
                ((at[k] + (d[k] > 0.0) as usize) as f64 - g[k]) / d[k]
            }
        };
        let mut next: [f64; 3] = std::array::from_fn(|k| wall(&at, k));
        loop {
            let k = if next[0] <= next[1] && next[0] <= next[2] {
                0
            } else if next[1] <= next[2] {
                1
            } else {
                2
            };
            let out = next[k].min(end).max(t);
            let block =
                ((at[2] / BLOCK) * self.blocks[1] + at[1] / BLOCK) * self.blocks[0] + at[0] / BLOCK;
            if out > t {
                let line = if self.most[block] > 0.0 { self.line(&at, &g, &d) } else { None };
                if let Some(v) = visit(t, out, line.as_ref()) {
                    return Some(v);
                }
            }
            t = out;
            if next[k] >= end {
                return None;
            }
            if d[k] > 0.0 {
                at[k] += 1;
                if at[k] > self.size[k] - 2 {
                    return None;
                }
            } else {
                if at[k] == 0 {
                    return None;
                }
                at[k] -= 1;
            }
            next[k] = wall(&at, k);
        }
    }
    /// The density in a cell along a ray, `None` if there is nothing in it.
    fn line(&self, at: &[usize; 3], g: &[f64; 3], d: &[f64; 3]) -> Option<Line> {
        let i = (at[2] * self.size[1] + at[1]) * self.size[0] + at[0];
        let up = self.size[0] * self.size[1];
        let two = |i: usize| [self.values[i], self.values[i + 1]];
        let ([a, b], [c, e], [f, h], [j, k]) =
            (two(i), two(i + self.size[0]), two(i + up), two(i + up + self.size[0]));
        (a + b + c + e + f + h + j + k > 0.0).then(|| Line {
            corner: [a, b, c, e, f, h, j, k].map(|v| v as f64),
            from: std::array::from_fn(|k| g[k] - at[k] as f64),
            by: *d,
        })
    }
    fn place(&self, p: Vec3) -> [f64; 3] {
        let d = p - self.low;
        [d.x / self.cell.x, d.y / self.cell.y, d.z / self.cell.z]
    }
}

/// A ray's way through one cell, from its corners.
struct Line {
    corner: [f64; 8],
    from: [f64; 3],
    by: [f64; 3],
}
impl Line {
    #[inline(always)]
    fn at(&self, t: f64) -> f64 {
        let ([x, y, z], c) = (std::array::from_fn(|k| self.from[k] + self.by[k] * t), &self.corner);
        let mix = |a: f64, b: f64, f: f64| a + (b - a) * f;
        mix(
            mix(mix(c[0], c[1], x), mix(c[2], c[3], x), y),
            mix(mix(c[4], c[5], x), mix(c[6], c[7], x), y),
            z,
        )
        .max(0.0)
    }
    /// It is a cubic, which two places add up exactly (Gauss).
    #[inline(always)]
    fn sum(&self, a: f64, b: f64) -> f64 {
        let (m, h) = (0.5 * (a + b), 0.5 * (b - a) * 0.577_350_269_189_625_8);
        0.5 * (b - a) * (self.at(m - h) + self.at(m + h))
    }
}

impl Density for Grid {
    fn at(&self, p: Vec3, _: f64) -> f64 {
        let g = self.place(p);
        if (0..3).any(|k| !(g[k] >= 0.0 && g[k] <= (self.size[k] - 1) as f64)) {
            return 0.0;
        }
        let i = std::array::from_fn::<_, 3, _>(|k| (g[k] as usize).min(self.size[k] - 2));
        let f = std::array::from_fn::<_, 3, _>(|k| g[k] - i[k] as f64);
        let v = |x: usize, y: usize, z: usize| {
            self.values[((i[2] + z) * self.size[1] + i[1] + y) * self.size[0] + i[0] + x] as f64
        };
        let mix = |a: f64, b: f64, f: f64| a + (b - a) * f;
        let row = |y: usize, z: usize| mix(v(0, y, z), v(1, y, z), f[0]);
        mix(mix(row(0, 0), row(1, 0), f[1]), mix(row(0, 1), row(1, 1), f[1]), f[2]).max(0.0)
    }
    fn most(&self, ray: &Ray) -> (f64, f64) {
        let (g, d) = (
            self.place(ray.origin),
            [ray.dir.x / self.cell.x, ray.dir.y / self.cell.y, ray.dir.z / self.cell.z],
        );
        // Into the box, and out of it again.
        let (mut near, mut far) = (0.0f64, f64::INFINITY);
        for k in 0..3 {
            let top = (self.size[k] - 1) as f64;
            if d[k] == 0.0 {
                if g[k] < 0.0 || g[k] > top {
                    return (0.0, f64::INFINITY);
                }
                continue;
            }
            let (a, b) = (-g[k] / d[k], (top - g[k]) / d[k]);
            (near, far) = (near.max(a.min(b)), far.min(a.max(b)));
        }
        if near >= far {
            return (0.0, f64::INFINITY);
        }
        // Never so little that a ray gets nowhere by it.
        let least = 1e-9 * (self.cell.x + self.cell.y + self.cell.z);
        if near > least {
            return (0.0, near);
        }
        // Out of the block. A block knows of a little more than its own cells, so a
        // step just past its wall, for the next to be found, is safe.
        let mut out = far;
        let block = std::array::from_fn::<_, 3, _>(|k| {
            ((g[k].max(0.0) / BLOCK as f64) as usize).min(self.blocks[k] - 1)
        });
        for k in 0..3 {
            let wall = if d[k] > 0.0 {
                ((block[k] + 1) * BLOCK) as f64 + 1e-3
            } else {
                (block[k] * BLOCK) as f64 - 1e-3
            };
            if d[k] != 0.0 {
                out = out.min((wall - g[k]) / d[k]);
            }
        }
        (
            self.most[(block[2] * self.blocks[1] + block[1]) * self.blocks[0] + block[0]] as f64,
            out + least,
        )
    }
    fn sum(&self, ray: &Ray, to: f64) -> Option<f64> {
        let mut sum = 0.0;
        self.cells(ray, to, |a, b, line| -> Option<()> {
            if let Some(l) = line {
                sum += l.sum(a, b);
            }
            None
        });
        Some(sum)
    }
    fn reach(&self, ray: &Ray, to: f64, a: f64, b: f64, sum: f64) -> Option<f64> {
        // `gone` is what `b` has brought so far.
        let (mut gone, mut from) = (0.0, 0.0);
        let met = self.cells(ray, to, |t, out, line| {
            // Where it is reached with `a` alone, in the empty way up to here.
            let bare = |gone: f64, end: f64| {
                (a * end + gone >= sum && a > 0.0).then(|| ((sum - gone) / a).max(0.0))
            };
            if let Some(t) = bare(gone, t) {
                return Some(t);
            }
            from = out;
            let Some(line) = line else { return bare(gone, out) };
            let all = b * line.sum(t, out);
            if a * out + gone + all < sum {
                gone += all;
                return None;
            }
            // It is in here: close in on it, by its slope where that helps.
            let (mut lo, mut hi, mut x) = (t, out, 0.5 * (t + out));
            for _ in 0..60 {
                let over = a * x + gone + b * line.sum(t, x) - sum;
                if over > 0.0 {
                    hi = x
                } else {
                    lo = x
                }
                let slope = a + b * line.at(x);
                let next = x - over / slope;
                let next = if next > lo && next < hi { next } else { 0.5 * (lo + hi) };
                if (next - x).abs() <= 1e-13 * (1.0 + out) || hi - lo <= 1e-13 * (1.0 + out) {
                    x = next;
                    break;
                }
                x = next;
            }
            Some(x)
        });
        met.or_else(|| (a > 0.0 && a * to + gone >= sum).then(|| ((sum - gone) / a).max(from)))
            .filter(|t| *t < to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_grid_adds_up_along_a_ray_and_is_never_more_than_it_says() {
        let mut rng = Rng::new(3, 1, 4, 1);
        let size = [13, 21, 30];
        // Lumps, with a lot of nothing between.
        let values: Vec<f32> = (0..size[0] * size[1] * size[2])
            .map(|i| if (i / 700) % 3 == 0 { rng.f64() as f32 * 2.0 } else { 0.0 })
            .collect();
        let g = Grid::new(vec3(-1.0, -2.0, 0.0), vec3(2.0, 1.0, 5.0), size, values).expect("sound");
        for case in 0..400 {
            let mut r = || rng.f64() * 2.0 - 1.0;
            let from = vec3(0.5 + 3.0 * r(), -0.5 + 3.0 * r(), 2.5 + 4.0 * r());
            let mut dir = vec3(r(), r(), r());
            if case % 5 == 0 {
                dir = [vec3(1.0, 0.0, 0.0), vec3(0.0, -1.0, 0.0), vec3(0.0, 0.0, 1.0)][case % 3];
            }
            let ray = Ray { origin: from, dir: dir.normalized(), t_max: f64::INFINITY, time: 0.0 };
            let to = 1.0 + 3.0 * (1.0 + r());
            const N: usize = 40_000;
            let slow = |to: f64| {
                (0..N).map(|i| g.at(ray.at(to * (i as f64 + 0.5) / N as f64), 0.0)).sum::<f64>()
                    * to
                    / N as f64
            };
            let sum = g.sum(&ray, to).expect("known");
            assert!((sum - slow(to)).abs() < 2e-3, "{sum} and {}", slow(to));
            for (a, b) in [(0.0, 1.0), (0.3, 0.7)] {
                let all = a * to + b * sum;
                if all < 1e-9 {
                    continue;
                }
                for part in [0.01, 0.5, 0.97, 1.01] {
                    match g.reach(&ray, to, a, b, part * all) {
                        Some(t) => {
                            let is = a * t + b * g.sum(&ray, t).expect("known");
                            assert!(
                                part < 1.0 && (is - part * all).abs() < 1e-9,
                                "{is} at {t}, not {}",
                                part * all
                            );
                        }
                        None => assert!(part > 1.0, "{part} of {all} is never reached"),
                    }
                }
            }
            let mut t = 0.0;
            while t < 12.0 {
                let (most, holds) = g.most(&Ray { origin: ray.at(t), ..ray });
                assert!(holds > 0.0);
                let end = holds.min(12.0 - t);
                if end > 1e-9 {
                    for i in 1..20 {
                        let v = g.at(ray.at(t + end * i as f64 / 20.0), 0.0);
                        assert!(v <= most * (1.0 + 1e-6), "{v} above {most} after {i} of {end}");
                    }
                }
                t += end;
            }
        }
    }
    #[test]
    fn haze_turns_as_often_as_it_says() {
        for g in [-0.7, 0.0, 1e-5, 0.4, 0.95] {
            let (n, ahead) = (200_000, vec3(0.6, 0.0, 0.8));
            let mean = (0..n)
                .map(|i| leaning(g, ahead, &mut Rng::stratified(0, 0, 0, i)).0.dot(ahead))
                .sum::<f64>()
                / n as f64;
            assert!((mean - g).abs() < 0.003, "{mean} for {g}");
            let all =
                (0..n).map(|i| lean(g, -1.0 + 2.0 * (i as f64 + 0.5) / n as f64)).sum::<f64>()
                    * 4.0
                    * PI
                    / n as f64;
            assert!((all - 1.0).abs() < 1e-3, "{all} for {g}");
        }
    }
}

/// A surface that does nothing itself: what it encloses begins there.
#[derive(Clone)]
pub struct Loose(pub Arc<dyn Medium>);
impl Material for Loose {
    fn sample(&self, _: &Hit, _: Vec3, _: &Wavelengths, _: &mut Rng) -> Option<Scatter> {
        None
    }
    fn eval(&self, _: &Hit, _: Vec3, _: Vec3, _: &Wavelengths) -> (Spectrum, f64) {
        (Spectrum::ZERO, 0.0)
    }
    fn fills(&self) -> Option<&dyn Medium> {
        Some(&*self.0)
    }
    fn open(&self) -> bool {
        true
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}

/// Another material's surface, with something inside.
#[derive(Clone)]
pub struct Filled {
    pub surface: Arc<dyn Material>,
    pub with: Arc<dyn Medium>,
}
impl Material for Filled {
    fn sample(&self, hit: &Hit, wo: Vec3, l: &Wavelengths, rng: &mut Rng) -> Option<Scatter> {
        self.surface.sample(hit, wo, l, rng)
    }
    fn eval(&self, hit: &Hit, wo: Vec3, wi: Vec3, l: &Wavelengths) -> (Spectrum, f64) {
        self.surface.eval(hit, wo, wi, l)
    }
    fn emitted(&self, hit: &Hit, wo: Vec3, l: &Wavelengths) -> Spectrum {
        self.surface.emitted(hit, wo, l)
    }
    fn emits(&self) -> bool {
        self.surface.emits()
    }
    fn aimed(&self) -> bool {
        self.surface.aimed()
    }
    fn is_delta(&self) -> bool {
        self.surface.is_delta()
    }
    fn focuses(&self) -> bool {
        self.surface.focuses()
    }
    fn interior(&self, dist: f64, l: &Wavelengths) -> Spectrum {
        self.surface.interior(dist, l)
    }
    fn squeeze(&self, l: &Wavelengths) -> Spectrum {
        self.surface.squeeze(l)
    }
    fn fills(&self) -> Option<&dyn Medium> {
        Some(&*self.with)
    }
}
