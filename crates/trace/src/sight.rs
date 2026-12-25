//! Which of many lamps each place can see. In a fir with hundreds of lamps most
//! are behind a branch from anywhere, and a path that picks one by brightness and
//! distance alone mostly meets that branch. So before the first picture some
//! paths are sent out to see where light will be asked for. Space is cut into
//! boxes there, and a few places in each try every lamp. Picks then go by what
//! was seen. Some still go by distance alone, so that no lamp is ever ruled out:
//! what is learned moves noise about, never the light.

use crate::{
    pick::Picks,
    world::{leave, World},
};
use spectra::*;
use std::collections::HashMap;

/// Lamps kept for a box.
const KEPT: usize = 40;
/// Places remembered in a box, and how many of them try each lamp.
const PLACES: usize = 16;
const TRIES: usize = 8;
/// Paths sent out to look for places, and bounces of each.
const PATHS: usize = 1 << 20;
const BOUNCES: usize = 3;
/// What a lamp counts for that nobody saw, against one that all saw.
const DOUBT: f64 = 0.1;
/// The part of picks that go by what was seen.
const TRUST: f64 = 0.92;
/// Boxes that fewer paths came to are left to picks by distance.
const WORTHWHILE: u32 = 12;
/// How often boxes double in size before lamps are too far off to matter.
const FAR: i32 = 3;
/// The part of all light that is enough to say where the lamps are.
const MATTERS: f64 = 0.8;
/// Boxes in the length of all those lamps together, near them.
const BOXES: f64 = 28.0;

#[derive(Clone, Copy, Default)]
struct Known {
    lamp: u32,
    /** what comes of its weight here, on average */
    worth: f32,
}
#[derive(Clone)]
pub struct Sight {
    rows: Vec<Vec<Known>>,
    boxes: HashMap<[i32; 4], u32, Mixed>,
    grid: Grid,
}
#[derive(Clone, Copy)]
struct Grid {
    middle: Vec3,
    extent: f64,
    cell: f64,
}
impl Grid {
    /// Boxes double in size with every doubling of the distance to the lamps.
    #[inline]
    fn at(&self, p: Vec3) -> [i32; 4] {
        let q = p - self.middle;
        let far = q.length() / self.extent;
        let level = if far > 1.0 { (far.to_bits() >> 52) as i32 - 1022 } else { 0 };
        let k = 1.0 / (self.cell * (1u64 << level.min(60)) as f64);
        [(q.x * k).floor() as i32, (q.y * k).floor() as i32, (q.z * k).floor() as i32, level]
    }
}

/// A plain hash that is the same on every run.
#[derive(Clone, Copy, Default)]
struct Mixed(u64);
impl std::hash::BuildHasher for Mixed {
    type Hasher = Mixed;
    fn build_hasher(&self) -> Mixed {
        Mixed(0)
    }
}
impl std::hash::Hasher for Mixed {
    fn write(&mut self, bytes: &[u8]) {
        bytes.chunks(4).for_each(|c| {
            let v = c.iter().fold(0u64, |v, &b| v << 8 | b as u64);
            self.0 = (self.0 ^ v).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(29);
        });
    }
    fn finish(&self) -> u64 {
        self.0 ^ self.0 >> 32
    }
}

/// Weight of a lamp at `p`: its brightness times the square of its size, over
/// the square of the distance.
type Weigh<'a> = &'a dyn Fn(usize, Vec3) -> f64;

impl Sight {
    /// Looks around in `world` from where `camera` is.
    pub fn of(world: &World, camera: &dyn Camera, time: f64) -> Option<Sight> {
        let lamps = world.lights();
        const TOGETHER: usize = 1 << 10;
        let found = host::map(PATHS / TOGETHER, |batch| {
            let mut out: Vec<Hit> = Vec::new();
            for i in 0..TOGETHER {
                let mut rng = Rng::stratified(0x5167, 0, batch as u64, i as u32);
                let (film, l) = (rng.pair(), Wavelengths::sample(rng.f64()));
                let Some((mut ray, _)) = camera.ray(film, &l, &mut rng) else { continue };
                for _ in 0..BOUNCES {
                    let Some((mut hit, _)) = world.hit(&ray) else { break };
                    if hit.ng.dot(ray.dir) > 0.0 {
                        hit.ng = -hit.ng;
                    }
                    out.push(hit);
                    let [u, v] = rng.pair();
                    let ((s, t), r, a) = (hit.ng.tangents(), u.sqrt(), std::f64::consts::TAU * v);
                    let dir = s * (r * a.cos()) + t * (r * a.sin()) + hit.ng * (1.0 - u).sqrt();
                    ray = leave(&hit, dir, time);
                }
            }
            out
        });
        // Lamps that hardly any light comes from where the picture looks, such as those of
        // a town on the horizon, are left to picks by distance: boxes that had to hold them
        // too would be too large for the rest.
        let found: Vec<Hit> = found.into_iter().flatten().collect();
        let looks: Vec<Vec3> = found.iter().step_by(found.len() / 512 + 1).map(|h| h.p).collect();
        let mut near: Vec<(f64, usize)> = (0..lamps.len())
            .map(|k| (looks.iter().map(|p| world.weight(k, *p)).sum(), k))
            .collect();
        near.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut left = MATTERS * near.iter().map(|n| n.0).sum::<f64>();
        let some = near.iter().take_while(|n| {
            let more = left > 0.0;
            left -= n.0;
            more
        });
        let first = lamps[near[0].1].center;
        let (lo, hi) = some
            .fold((first, first), |b, n| (b.0.min(lamps[n.1].center), b.1.max(lamps[n.1].center)));
        let extent = (hi - lo).length().max(1e-9);
        let grid = Grid { middle: (lo + hi) * 0.5, extent, cell: extent / BOXES };
        let tried: Vec<usize> = (0..lamps.len())
            .filter(|k| (lamps[*k].center - grid.middle).length() < 2.0 * extent)
            .collect();
        let mut boxes: HashMap<[i32; 4], u32, Mixed> = HashMap::default();
        let mut places: Vec<(u32, Vec<Hit>)> = Vec::new();
        for hit in found {
            if grid.at(hit.p)[3] > FAR {
                continue;
            }
            let at = *boxes.entry(grid.at(hit.p)).or_insert(places.len() as u32);
            if at as usize == places.len() {
                places.push((0, Vec::new()));
            }
            let (seen, some) = &mut places[at as usize];
            *seen += 1;
            if some.len() < PLACES {
                some.push(hit);
            } else {
                // Any of those seen so far is as likely to be kept.
                let k = (*seen).wrapping_mul(0x9E37_79B1) % *seen;
                if let Some(old) = some.get_mut(k as usize) {
                    *old = hit;
                }
            }
        }
        let rows = host::map(places.len(), |i| {
            if places[i].0 < WORTHWHILE {
                return Vec::new();
            }
            let some = &places[i].1;
            let mut rng = Rng::new(0x5168, 0, i as u64, 0);
            let mut row: Vec<(f64, Known)> = tried
                .iter()
                .filter_map(|&k| {
                    let (mut came, mut all) = (0.0, 0.0);
                    for t in 0..TRIES {
                        let hit = &some[(k + t * some.len().div_ceil(TRIES)) % some.len()];
                        let w = world.weight(k, hit.p);
                        all += w;
                        let o = &world.objects[lamps[k].object as usize];
                        let Some((dir, _)) = o.shape.sample(hit.p, time, &mut rng) else {
                            continue;
                        };
                        let cos = dir.dot(hit.ng);
                        if cos <= 0.0 {
                            continue;
                        }
                        let ray = leave(hit, dir, time);
                        let Some(h) = o.shape.hit(&ray) else { continue };
                        if !world.occluded(&Ray { t_max: h.t * (1.0 - 1e-9) - 1e-9, ..ray }) {
                            came += w * cos;
                        }
                    }
                    let came = came + DOUBT * all;
                    (came > 0.0)
                        .then(|| (came, Known { lamp: k as u32, worth: (came / all) as f32 }))
                })
                .collect();
            row.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.lamp.cmp(&b.1.lamp)));
            row.truncate(KEPT);
            row.into_iter().map(|r| r.1).collect::<Vec<_>>()
        });
        Some(Sight { rows, boxes, grid })
    }

    fn row(&self, p: Vec3) -> Option<&[Known]> {
        let row = &self.rows[*self.boxes.get(&self.grid.at(p))? as usize];
        (!row.is_empty()).then_some(row)
    }

    /// The number of a lamp for `u` in 0..1, and how likely it was.
    pub fn pick(&self, all: &Picks, weigh: Weigh, p: Vec3, u: f64) -> (usize, f64) {
        let Some(row) = self.row(p) else { return all.pick(p, u) };
        if u >= TRUST {
            let k = all.pick(p, (u - TRUST) / (1.0 - TRUST)).0;
            return (k, self.chance(all, weigh, k, p));
        }
        let of = |k: &Known| k.worth as f64 * weigh(k.lamp as usize, p);
        let total: f64 = row.iter().map(of).sum();
        let mut left = u / TRUST * total;
        let one = row
            .iter()
            .find(|k| {
                left -= of(k);
                left < 0.0
            })
            .unwrap_or(&row[0]);
        let k = one.lamp as usize;
        (k, TRUST * of(one) / total + (1.0 - TRUST) * all.chance(k, p))
    }

    /// How likely `pick` is to give `lamp` at `p`.
    pub fn chance(&self, all: &Picks, weigh: Weigh, lamp: usize, p: Vec3) -> f64 {
        let Some(row) = self.row(p) else { return all.chance(lamp, p) };
        let of = |k: &Known| k.worth as f64 * weigh(k.lamp as usize, p);
        let total: f64 = row.iter().map(of).sum();
        let own = row.iter().find(|k| k.lamp as usize == lamp).map_or(0.0, of);
        TRUST * own / total + (1.0 - TRUST) * all.chance(lamp, p)
    }
}
