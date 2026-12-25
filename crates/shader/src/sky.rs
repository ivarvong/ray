//! A shader's sky: light from outside the scene, and where to look for it.
//!
//! Most of the light may come from a small part of a sky, so rays have to be
//! aimed. Whoever writes one need not think of that: before the first ray it is
//! looked at in all directions, and the map that comes out says how often each
//! is worth a try. It is a guide and no more. The light itself always comes
//! from the shader, so what the map misses costs noise and never brightness.
//!
//! What such a map cannot do is find something much smaller than its cells. The
//! shader's `aim` points those out: a direction and a radius, up to eight.
//!
//! The map is a square, the sky an octahedron unfolded on it, which takes no
//! more than sums to go either way. All engines read the same words.

use crate::door::{Stage, PLACES};
use crate::material::{shine, Ready};
use crate::run::{Runner, Scratch};
use crate::Kind;
use spectra::{Environment, Ray, Rng, Spectrum, Vec3, Wavelengths};

/// Words of a map. One number picks a bright place or none, so that a run of
/// samples shares them out as evenly as it can; then a cell comes by Walker's
/// aliases, one evenly, then itself or its other.
pub mod map {
    /// Cells along an edge (none if nothing stands out) and bright places, as whole numbers.
    pub const SIDE: u32 = 0;
    pub const PLACES: u32 = 1;
    /// From here for each cell: how often it stays itself, who takes over, and
    /// its density on the square, whose edges are 2 long.
    pub const FIRST: u32 = 2;
    pub const CELL: u32 = 3;
    /// Then for each bright place: its middle, its height (1 - cos), its density
    /// and how often it is picked.
    pub const PLACE: u32 = 6;
}
/// Light is aimed at as far as it is brighter than so many times the mean of the
/// sky (places it points out aside), and if that is such a share of all of it.
/// Tried on suns, soft boxes, dusk and plain skies.
const ABOVE: f64 = 2.0;
const WORTH: f64 = 0.2;
/// Operations that looking at a sky may take.
pub const BUDGET: u64 = 300_000_000;
/// Looks at a cell that stands out, and at each bright place.
const CLOSER: usize = 64;

pub struct Place {
    pub dir: Vec3,
    /** 1 - cos of its radius */
    pub height: f64,
    density: f64,
    share: f64,
}
impl Place {
    pub fn holds(&self, d: Vec3) -> bool {
        (d - self.dir).dot(d - self.dir) < 2.0 * self.height
    }
}
pub struct Map {
    pub words: Vec<u32>,
    pub side: usize,
    entries: Vec<(f64, usize)>,
    cells: Vec<f64>,
    pub places: Vec<Place>,
    /** mean of its four wavelengths' light, over all directions */
    pub mean: f64,
    pub looks: u64,
}

/// Where a point of the square, -1 to 1 each way, is in the sky.
pub fn unfold(x: f64, y: f64) -> Vec3 {
    let z = 1.0 - x.abs() - y.abs();
    let (x, y) =
        if z < 0.0 { ((1.0 - y.abs()).copysign(x), (1.0 - x.abs()).copysign(y)) } else { (x, y) };
    Vec3::from([x, y, z]).normalized()
}
/// And back, with the square's area over the sky's there.
pub fn fold(d: Vec3) -> (f64, f64, f64) {
    let k = 1.0 / (d.x.abs() + d.y.abs() + d.z.abs());
    let (x, y) = (d.x * k, d.y * k);
    let (x, y) =
        if d.z < 0.0 { ((1.0 - y.abs()).copysign(x), (1.0 - x.abs()).copysign(y)) } else { (x, y) };
    (x, y, k * k * k)
}
/// An even direction within a height of `axis`.
pub(crate) fn cone(axis: Vec3, height: f64, x: f64, y: f64) -> Vec3 {
    let less = x * height;
    let (r, a, (s, t)) =
        ((less * (2.0 - less)).max(0.0).sqrt(), y * std::f64::consts::TAU, axis.tangents());
    (s * (r * a.cos()) + t * (r * a.sin()) + axis * (1.0 - less)).normalized()
}

/// The bright places a shader points out, each with its height.
pub(crate) fn places(r: &Ready, time: f64) -> Vec<(Vec3, f64)> {
    let Some(f) = r.shader.stage(Stage::Aim) else { return vec![] };
    let (run, mut scratch) =
        (Runner::of(f, Stage::Aim, r.shader.turns, None, Some(&r.row)), Scratch::default());
    let mut all = vec![];
    for k in 0..PLACES {
        let mut out = [0u32; 6];
        run.run(
            &r.row,
            &[0, (k as f32).to_bits(), (time as f32).to_bits()],
            &mut scratch,
            &mut out,
        );
        let [x, y, z, radius] = [0, 1, 2, 3].map(|k| f32::from_bits(out[k]) as f64);
        if x == 0.0 && y == 0.0 && z == 0.0 {
            break;
        }
        // No smaller than 32-bit directions can tell apart, no larger than all of it.
        // And a little wider than it says: at the very edge, rounding decides what
        // is lit, and light just outside would come as rare, blinding samples.
        let radius = (radius * 1.01).clamp(1e-4, std::f64::consts::PI);
        all.push((Vec3::from([x, y, z]).normalized(), 2.0 * (0.5 * radius).sin().powi(2)));
    }
    all
}

impl Map {
    /// As it is at `time`.
    pub fn new(r: &Ready, time: f64) -> Map {
        let (mean, spots) = (
            |d: Vec3, k: usize| {
                shine(r, d, time, &Wavelengths::sample((k as f64 * 0.618_034).fract())).mean()
            },
            places(r, time),
        );
        // As fine as its cost allows: a slow sky gets fewer looks.
        let before = r.spent();
        for k in 0..16 {
            let z = (k as f64 + 0.5) / 8.0 - 1.0;
            mean(cone(Vec3::from([0.0, 0.0, 1.0]), 2.0, 0.5 - 0.5 * z, k as f64 * 0.618_034), k);
        }
        let each = ((r.spent() - before) / 16).max(1);
        let afford = (BUDGET / 2 / each) as usize;
        let side = [256, 128, 64, 32].into_iter().find(|s| 4 * s * s <= afford).unwrap_or(16);
        // One so slow that even that is too much goes without.
        let looks = if afford >= 4 * side * side { 2 } else { (afford >= side * side) as usize };
        let closer = CLOSER.min(afford / 16).max(4);

        let inside = |d: Vec3| spots.iter().any(|(s, h)| (d - *s).dot(d - *s) < 2.0 * h);
        // Light of one cell, by `n` by `n` looks: the mean over it, and the brightest.
        let look = |cell: usize, n: usize| {
            let (i, j, step) = (cell % side, cell / side, 2.0 / side as f64);
            let mut rng = Rng::new(0x5C1, n as u32, cell as u64, 0);
            let (mut sum, mut most) = (0.0, 0f64);
            for k in 0..n * n {
                let (x, y) = (
                    ((k % n) as f64 + rng.f64()) / n as f64,
                    ((k / n) as f64 + rng.f64()) / n as f64,
                );
                let d = unfold((i as f64 + x) * step - 1.0, (j as f64 + y) * step - 1.0);
                // Those have draws of their own.
                let v = if inside(d) { 0.0 } else { mean(d, k + cell * 5) };
                sum += v / fold(d).2;
                most = most.max(v);
            }
            (sum / (n * n).max(1) as f64 * step * step, most)
        };
        let found = spectra::host::map(side * side, |c| look(c, looks));
        let mut cells: Vec<f64> = found.iter().map(|f| f.0).collect();
        // Another look where one stands out, and all around it: the edge of
        // something small and bright crosses cells that hardly saw it.
        let even = found.iter().map(|f| f.1).sum::<f64>() / found.len() as f64;
        let mut near: Vec<usize> = found
            .iter()
            .enumerate()
            .filter(|(_, f)| f.1 > 8.0 * even)
            .flat_map(|(c, _)| around(c, side))
            .collect();
        near.sort_unstable();
        near.dedup();
        let most = (BUDGET / 2 / each) as usize / CLOSER;
        // More than that is no small thing, and the first looks will do.
        if near.len() <= most {
            let n = (CLOSER as f64).sqrt() as usize;
            for (c, v) in near.iter().zip(spectra::host::map(near.len(), |k| look(near[k], n).0)) {
                cells[*c] = v;
            }
        }
        let light: f64 = cells.iter().sum();

        let bright: Vec<f64> = spots
            .iter()
            .enumerate()
            .map(|(s, &(dir, h))| {
                let sum: f64 = (0..closer)
                    .map(|k| {
                        let mut rng = Rng::stratified(0x5C2, 0, s as u64, k as u32);
                        let [x, y] = rng.pair();
                        let d = cone(dir, h, x, y);
                        // Where some overlap, the first has it.
                        if spots[..s].iter().any(|(o, h)| (d - *o).dot(d - *o) < 2.0 * h) {
                            0.0
                        } else {
                            mean(d, k)
                        }
                    })
                    .sum();
                sum / closer as f64 * std::f64::consts::TAU * h
            })
            .collect();

        let all = light + bright.iter().sum::<f64>();
        // Light that comes evenly from everywhere is found as well by rays that a
        // surface sends off on its own, and an aimed one costs a ray. So those
        // are for what stands out (after Karlík et al. 2019).
        let sizes: Vec<f64> = (0..side * side)
            .map(|c| {
                let (x, y) = (
                    ((c % side) as f64 + 0.5) * 2.0 / side as f64 - 1.0,
                    ((c / side) as f64 + 0.5) * 2.0 / side as f64 - 1.0,
                );
                (2.0 / side as f64).powi(2) / fold(unfold(x, y)).2
            })
            .collect();
        let even = light / (4.0 * std::f64::consts::PI);
        let mut weights: Vec<f64> = cells
            .iter()
            .zip(&sizes)
            .map(|(w, s)| (w - ABOVE * even * s).max(0.0))
            .chain(bright.iter().copied())
            .collect();
        let total: f64 = weights.iter().sum();
        // A bright one of the places may be behind a mountain where a faint one is
        // not, so each gets half of its due by brightness and half as one of so many.
        if spots.len() > 1 {
            let places = &mut weights[side * side..];
            let (sum, n) = (places.iter().sum::<f64>(), places.len() as f64);
            places.iter_mut().for_each(|w| *w = 0.5 * *w + 0.5 * sum / n);
        }
        // Nothing to aim at.
        if !(total > WORTH * all) {
            weights.clear();
        }
        if weights.is_empty() {
            return Map {
                words: vec![0, 0],
                side,
                entries: vec![],
                cells: vec![],
                places: vec![],
                mean: all / (4.0 * std::f64::consts::PI),
                looks: r.met(),
            };
        }
        let entries = aliases(&weights[..side * side]);
        let area = (2.0 / side as f64).powi(2);
        let cells: Vec<f64> = weights[..side * side].iter().map(|w| w / total / area).collect();
        let places: Vec<Place> = spots
            .iter()
            .zip(&weights[side * side..])
            .map(|(&(dir, height), w)| Place {
                dir,
                height,
                density: w / total / (std::f64::consts::TAU * height),
                share: w / total,
            })
            .collect();
        let f = |v: f64| (v as f32).to_bits();
        let mut words = vec![side as u32, places.len() as u32];
        words.extend(entries.iter().zip(&cells).flat_map(|(e, &c)| [f(e.0), e.1 as u32, f(c)]));
        words.extend(places.iter().flat_map(|p| {
            [f(p.dir.x), f(p.dir.y), f(p.dir.z), f(p.height), f(p.density), f(p.share)]
        }));
        Map {
            words,
            side,
            entries,
            cells,
            places,
            mean: all / (4.0 * std::f64::consts::PI),
            looks: r.met(),
        }
    }

    /// Whether there is anything in it to aim at.
    pub fn aims(&self) -> bool {
        !self.entries.is_empty()
    }
    pub fn draw(&self, rng: &mut Rng) -> Vec3 {
        let (mut u, [pick, keep], [x, y]) = (rng.f64(), rng.pair(), rng.pair());
        for p in &self.places {
            u -= p.share;
            if u < 0.0 {
                return cone(p.dir, p.height, x, y);
            }
        }
        let k = ((pick * self.entries.len() as f64) as usize).min(self.entries.len() - 1);
        let k = if keep < self.entries[k].0 { k } else { self.entries[k].1 };
        let step = 2.0 / self.side as f64;
        unfold(((k % self.side) as f64 + x) * step - 1.0, ((k / self.side) as f64 + y) * step - 1.0)
    }
    /// Per steradian.
    pub fn density(&self, d: Vec3) -> f64 {
        if !self.aims() {
            return 0.0;
        }
        let (x, y, k) = fold(d);
        let at = |x: f64| (((x + 1.0) * 0.5 * self.side as f64) as usize).min(self.side - 1);
        self.cells[at(y) * self.side + at(x)] * k
            + self.places.iter().map(|p| if p.holds(d) { p.density } else { 0.0 }).sum::<f64>()
    }
}
/// A cell and those that touch it on the square.
fn around(c: usize, side: usize) -> impl Iterator<Item = usize> {
    let (i, j) = (c % side, c / side);
    (0..9).filter_map(move |k| {
        let (x, y) = ((i + k % 3).checked_sub(1)?, (j + k / 3).checked_sub(1)?);
        (x < side && y < side).then_some(y * side + x)
    })
}
/// For picks by weight in one step: how often each stays, and who takes over.
fn aliases(weights: &[f64]) -> Vec<(f64, usize)> {
    let mean = (weights.iter().sum::<f64>() / weights.len() as f64).max(1e-300);
    let mut out: Vec<(f64, usize)> =
        weights.iter().enumerate().map(|(i, w)| (w / mean, i)).collect();
    let (mut small, mut large): (Vec<usize>, Vec<usize>) =
        (0..out.len()).partition(|&i| out[i].0 < 1.0);
    while let (Some(&s), Some(&l)) = (small.last(), large.last()) {
        small.pop();
        out[s].1 = l;
        out[l].0 -= 1.0 - out[s].0;
        if out[l].0 < 1.0 {
            large.pop();
            small.push(l);
        }
    }
    out
}

/// A sky for `trace`, one ray at a time.
pub struct Sky {
    pub ready: Ready,
    pub map: std::sync::Arc<Map>,
}
impl Sky {
    /// One that is aimed at as it is at `time`.
    pub fn new(ready: Ready, time: f64) -> Result<Sky, String> {
        if ready.shader.kind != Kind::Sky {
            return Err("this file is no sky: it exports no `sky`".into());
        }
        // Frames, checks and pictures of one scene ask for the same one again.
        type Made = Vec<((u64, u32, Vec<u32>, u64), std::sync::Arc<Map>)>;
        static MADE: std::sync::Mutex<Made> = std::sync::Mutex::new(Made::new());
        let key = (
            ready.shader.hash,
            ready.shader.turns,
            ready.row.clone(),
            if ready.shader.tells_time() { time.to_bits() } else { 0 },
        );
        let old = MADE.lock().unwrap().iter().find(|m| m.0 == key).map(|m| m.1.clone());
        let map = old.unwrap_or_else(|| {
            let map = std::sync::Arc::new(Map::new(&ready, time));
            let mut made = MADE.lock().unwrap();
            if made.len() >= 8 {
                made.remove(0);
            }
            made.push((key, map.clone()));
            map
        });
        Ok(Sky { ready, map })
    }
}
impl Environment for Sky {
    fn radiance(&self, ray: &Ray, l: &Wavelengths) -> Spectrum {
        shine(&self.ready, ray.dir, ray.time, l)
    }
    fn radiances(&self, rays: &[Ray; 8], l: &[Wavelengths; 8], on: u32) -> [Spectrum; 8] {
        self.ready.shines(rays, l, on).unwrap_or([Spectrum::ZERO; 8])
    }
    fn sample(&self, _: Vec3, _: f64, rng: &mut Rng) -> Option<(Vec3, f64)> {
        if !self.map.aims() {
            return None;
        }
        let d = self.map.draw(rng);
        Some((d, self.map.density(d)))
    }
    fn pdf(&self, _: Vec3, dir: Vec3, _: f64) -> f64 {
        self.map.density(dir)
    }
    fn samples(&self) -> bool {
        self.map.aims()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_square_and_the_sky_are_one_to_one() {
        let (mut r, mut sum) = (Rng::new(1, 2, 3, 4), 0.0);
        const N: usize = 200_000;
        for _ in 0..N {
            let (x, y) = (2.0 * r.f64() - 1.0, 2.0 * r.f64() - 1.0);
            let d = unfold(x, y);
            let (a, b, k) = fold(d);
            assert!((a - x).abs() < 1e-9 && (b - y).abs() < 1e-9, "{x} {y} comes back as {a} {b}");
            sum += 4.0 / k;
        }
        // The sky's area, from the square's.
        let area = sum / N as f64;
        assert!((area / (4.0 * std::f64::consts::PI) - 1.0).abs() < 0.01, "{area}");
    }
}
