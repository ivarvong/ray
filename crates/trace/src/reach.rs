//! Which lamps light a place. Where there are many, those nearest are often
//! behind something, and a pick that goes by distance alone mostly finds the
//! dark. So before the first path every lamp sends out a few rays, and what they
//! meet is kept. A lamp that should have sent several to a place, by how strong
//! and how near it is, and sent none, can't be seen from there.
//!
//! Only picks go by it, and a part of them doesn't, so whatever the rays missed
//! costs noise and nothing else (after Keller and Wald 2000).

use crate::pick::Picks;
use spectra::*;

/// Where a lamp's middle is, and its weight at a point: its brightness times the square of its size,
/// over the square of the distance.
type Weigh<'a> = &'a dyn Fn(usize, Vec3) -> f64;
type Middle<'a> = &'a dyn Fn(usize) -> Vec3;

/// Rays of all lamps together, if there are more than `RAYS / EACH` of them.
const RAYS: usize = 1 << 20;
const EACH: usize = 1 << 12;
const FEWEST: usize = 64;
/// A place has between half of this many and all of it.
const PLACE: usize = 64;
/// Before places come regions this many times as large, inside each other.
const WIDER: usize = 8;
const REGIONS: u32 = 3;
/// Lamps kept for a place.
const KEPT: usize = 48;
/// Until rays say otherwise a lamp is seen in a place as in the region around
/// it, and that counts as much as so many rays.
const PRIOR: f64 = 4.0;
/// The part of all picks that goes by it.
const TRUST: f64 = 0.85;

/// Where a ray of a lamp ended.
/// In single precision, since up to a million of them are held at once and only
/// chances are learnt from them.
#[derive(Clone, Copy)]
pub struct End {
    p: [f32; 3],
    n: [f32; 3],
    lamp: u32,
}
impl End {
    /// `n` is of the surface, on the side that the ray came to.
    pub fn new(p: Vec3, n: Vec3, lamp: u32) -> End {
        End { p: p.to_array().map(|v| v as f32), n: n.to_array().map(|v| v as f32), lamp }
    }
    fn p(&self) -> Vec3 {
        self.p.map(f64::from).into()
    }
    fn n(&self) -> Vec3 {
        self.n.map(f64::from).into()
    }
}

/// Halves of space down to places. `at` is where the two halves are, one after
/// the other, or for a place its first lamp in `lit`.
#[derive(Clone)]
struct Node {
    axis: u8,
    /** for a place: how far to trust it */
    split: f64,
    at: u32,
    /** 0 but for a place: how many lamps */
    lamps: u32,
}
const NO: u8 = 3;

/// What is known of lamps before any ray.
struct Known<'a> {
    carries: &'a [f64],
    weigh: Weigh<'a>,
    middle: Middle<'a>,
}

impl Known<'_> {
    /// How much is seen of each lamp where these rays ended, against the others,
    /// if `before` is how much is seen of it around there. And what comes from it
    /// to things that face it, and to things as they are here.
    fn seen(&self, some: &mut [End], before: &[f32]) -> Vec<(f64, f64, f64)> {
        some.sort_unstable_by_key(|e| e.lamp);
        // A few points stand for all.
        const POINTS: usize = 16;
        let at: [End; POINTS] =
            std::array::from_fn(|i| some[(2 * i + 1) * some.len() / (2 * POINTS)]);
        let mut out: Vec<(f64, f64, f64)> = before.iter().map(|b| (*b as f64, 0.0, 0.0)).collect();
        let mut here = vec![(0.0, 0.0); out.len()];
        for e in &at {
            // Rays crowd where a lamp is close, so a point stands for as much
            // less as more of them fall around it.
            let mut crowd = 0.0;
            for (k, h) in here.iter_mut().enumerate() {
                let w = (self.weigh)(k, e.p());
                *h = (w, w * (((self.middle)(k) - e.p()).normalized().dot(e.n())).max(0.05));
                crowd += out[k].0 * h.1 / self.carries[k];
            }
            for (o, h) in out.iter_mut().zip(&here) {
                o.1 += h.0 / crowd;
                o.2 += h.1 / crowd;
            }
        }
        // Now as many rays come in all as came.
        let size = some.len() as f64 / POINTS as f64;
        for (o, c) in out.iter_mut().zip(self.carries) {
            *o = (o.0 * PRIOR / (size * o.2 / c + PRIOR), o.1, o.2 / c * size + PRIOR);
        }
        for same in some.chunk_by(|a, b| a.lamp == b.lamp) {
            let o = &mut out[same[0].lamp as usize];
            o.0 += same.len() as f64 / o.2;
        }
        for (o, c) in out.iter_mut().zip(self.carries) {
            o.2 = (o.2 - PRIOR) * c / size;
        }
        out
    }

    /// The lamps that count for a place, by number, from the rays that ended there,
    /// and their part of all light that should come.
    fn lit(&self, some: &mut [End], before: &[f32]) -> (Vec<(u32, f32)>, f64) {
        let mut lamps: Vec<(f64, u32, f32)> = self
            .seen(some, before)
            .into_iter()
            .enumerate()
            .map(|(k, (seen, all, slanted))| {
                (seen * slanted, k as u32, (seen * slanted / all) as f32)
            })
            .collect();
        let sum = |some: &[(f64, u32, f32)]| some.iter().map(|l| l.0).sum::<f64>();
        let all = sum(&lamps);
        if lamps.len() > KEPT {
            lamps.select_nth_unstable_by(KEPT, |a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
            lamps.truncate(KEPT);
            lamps.sort_unstable_by_key(|l| l.1);
        }
        let kept = sum(&lamps) / all;
        (lamps.into_iter().map(|l| (l.1, l.2)).collect(), kept)
    }
}

#[derive(Clone)]
pub struct Reach {
    nodes: Vec<Node>,
    /** each place's lamps by number, and how likely each is in sight */
    lit: Vec<(u32, f32)>,
}

impl Reach {
    /// How many rays each lamp sends, by what each carries in all. Strong ones
    /// send more, but not as much more as they are stronger.
    pub fn rays(power: &[f64]) -> Vec<usize> {
        let all: f64 = power.iter().map(|p| p.sqrt()).sum();
        let most = RAYS.min(EACH * power.len()) as f64;
        power.iter().map(|p| ((most * p.sqrt() / all) as usize).max(FEWEST)).collect()
    }

    /// From where rays ended, what one ray of each lamp carries, and a lamp's
    /// weight at a point if nothing is in between.
    pub fn of(
        ends: impl Iterator<Item = End>,
        carries: &[f64],
        weigh: Weigh,
        middle: Middle,
    ) -> Option<Reach> {
        let mut ends: Vec<End> = ends.collect();
        if ends.len() < PLACE {
            return None;
        }
        let mut r =
            Reach { nodes: vec![Node { axis: NO, split: 0.0, at: 0, lamps: 0 }], lit: Vec::new() };
        r.split(
            0,
            &mut ends,
            &Known { carries, weigh, middle },
            &vec![1.0; carries.len()],
            PLACE * WIDER.pow(REGIONS),
        );
        Some(r)
    }

    fn split(
        &mut self,
        node: usize,
        some: &mut [End],
        known: &Known,
        before: &[f32],
        region: usize,
    ) {
        let (lo, hi) = some
            .iter()
            .fold((some[0].p(), some[0].p()), |(lo, hi), e| (lo.min(e.p()), hi.max(e.p())));
        let size = (hi - lo).to_array();
        let axis = (0..3).max_by(|&a, &b| size[a].total_cmp(&size[b])).unwrap_or(0);
        if some.len() <= PLACE || !(size[axis] > 0.0) {
            let at = self.lit.len();
            let (lit, kept) = known.lit(some, before);
            self.lit.extend(lit);
            self.nodes[node] = Node {
                axis: NO,
                split: TRUST * kept,
                at: at as u32,
                lamps: (self.lit.len() - at) as u32,
            };
            return;
        }
        if some.len() <= region && region > PLACE {
            let seen: Vec<f32> = known.seen(some, before).into_iter().map(|s| s.0 as f32).collect();
            return self.split(node, some, known, &seen, region / WIDER);
        }
        // By place alone, and with all that are at one height, such as those on a
        // floor, on one side.
        let to = |e: &End| f64::from(e.p[axis]);
        let mid = to(some
            .select_nth_unstable_by(some.len() / 2, |a, b| {
                to(a).total_cmp(&to(b)).then(a.lamp.cmp(&b.lamp))
            })
            .1);
        let same = 1e-4 * size[axis];
        let under = if lo.to_array()[axis] < mid - same { mid - same } else { mid + same };
        some.sort_unstable_by(|a, b| to(a).total_cmp(&to(b)).then(a.lamp.cmp(&b.lamp)));
        let half = some.partition_point(|e| to(e) < under);
        let split = 0.5 * (to(&some[half - 1]) + to(&some[half]));
        let (left, right) = some.split_at_mut(half);
        let at = self.nodes.len();
        self.nodes[node] = Node { axis: axis as u8, split, at: at as u32, lamps: 0 };
        for _ in 0..2 {
            self.nodes.push(Node { axis: NO, split: 0.0, at: 0, lamps: 0 });
        }
        self.split(at, left, known, before, region);
        self.split(at + 1, right, known, before, region);
    }

    /// The lamps that count for the place around `p`, and how far to trust that.
    fn place(&self, p: Vec3) -> (&[(u32, f32)], f64) {
        let p = p.to_array();
        let mut n = &self.nodes[0];
        while n.axis != NO {
            n = &self.nodes[n.at as usize + usize::from(p[n.axis as usize] >= n.split)];
        }
        (&self.lit[n.at as usize..][..n.lamps as usize], n.split)
    }

    /// The number of a lamp for `u` in 0..1, and how likely it was; `other`
    /// picks and knows chances without this map.
    pub fn pick(&self, p: Vec3, u: f64, other: &Picks, weigh: Weigh) -> (usize, f64) {
        let (place, trust) = self.place(p);
        let of = |l: &(u32, f32)| l.1 as f64 * weigh(l.0 as usize, p);
        let total: f64 = place.iter().map(of).sum();
        let k = if u < trust {
            let mut left = u / trust * total;
            place
                .iter()
                .find(|l| {
                    left -= of(l);
                    left < 0.0
                })
                .unwrap_or(&place[0])
                .0 as usize
        } else {
            other.pick(p, ((u - trust) / (1.0 - trust)).min(1.0 - f64::EPSILON)).0
        };
        let own = place.binary_search_by_key(&(k as u32), |l| l.0).map_or(0.0, |i| of(&place[i]));
        (k, trust * own / total + (1.0 - trust) * other.chance(k, p))
    }

    /// How likely `pick` is to give lamp `k` at `p`.
    pub fn chance(&self, k: usize, p: Vec3, other: &Picks, weigh: Weigh) -> f64 {
        let (place, trust) = self.place(p);
        let of = |l: &(u32, f32)| l.1 as f64 * weigh(l.0 as usize, p);
        let own = place.binary_search_by_key(&(k as u32), |l| l.0).map_or(0.0, |i| of(&place[i]));
        (if own > 0.0 { trust * own / place.iter().map(of).sum::<f64>() } else { 0.0 })
            + (1.0 - trust) * other.chance(k, p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chances_are_true_and_a_lamp_behind_a_wall_is_rarely_picked() {
        let mut rng = Rng::new(5, 0, 0, 0);
        let lamps: Vec<(Vec3, f64, f64)> = (0..64)
            .map(|i| (vec3((i % 8) as f64, (i / 8) as f64, 1.0), 0.01, 1.0 + (i % 3) as f64))
            .collect();
        let other = Picks::of(lamps.iter().copied()).unwrap();
        // Of every lamp but each fourth, rays come down to the floor near it.
        let ends: Vec<End> = (0..64u32)
            .filter(|i| i % 4 != 0)
            .flat_map(|i| (0..50).map(move |_| i))
            .map(|i| {
                let c = lamps[i as usize].0;
                End::new(
                    vec3(c.x + 3.0 * rng.f64() - 1.5, c.y + 3.0 * rng.f64() - 1.5, 0.0),
                    vec3(0.0, 0.0, 1.0),
                    i,
                )
            })
            .collect();
        let worth: Vec<f64> = lamps.iter().map(|l| l.2).collect();
        let weigh = |k: usize, p: Vec3| {
            let d = lamps[k].0 - p;
            lamps[k].1 * lamps[k].2 / d.dot(d)
        };
        let reach = Reach::of(ends.into_iter(), &worth, &weigh, &|k| lamps[k].0).unwrap();
        for p in [vec3(0.1, 0.2, 0.0), vec3(4.0, 4.0, 0.0), vec3(40.0, -9.0, 3.0)] {
            let sum: f64 = (0..64).map(|k| reach.chance(k, p, &other, &weigh)).sum();
            assert!((sum - 1.0).abs() < 1e-6, "{sum}");
            const N: usize = 200_000;
            let (mut seen, mut dark) = ([0u32; 64], 0);
            for i in 0..N {
                let (k, c) = reach.pick(p, (i as f64 + rng.f64()) / N as f64, &other, &weigh);
                seen[k] += 1;
                dark += u32::from(k % 4 == 0);
                assert!((c / reach.chance(k, p, &other, &weigh) - 1.0).abs() < 1e-9);
            }
            for (k, s) in seen.iter().enumerate() {
                let c = reach.chance(k, p, &other, &weigh);
                assert!((*s as f64 / N as f64 - c).abs() < 1e-4, "{k}: {s} of {N}, not {c}");
            }
            assert!((dark as f64) < 0.3 * N as f64 * 1.01, "{dark} of {N} in the dark");
        }
    }

    #[test]
    fn a_flat_floor_is_parted_by_place_and_not_by_lamp() {
        // One strong lamp and 40 weak ones over a floor, and a twig that stands on it.
        let mut rng = Rng::new(6, 0, 0, 0);
        let lamps: Vec<(Vec3, f64, f64)> = (0..41)
            .map(|i| (vec3(0.05 * i as f64, 0.0, 2.0), 0.01, if i == 0 { 1000.0 } else { 1.0 }))
            .collect();
        let other = Picks::of(lamps.iter().copied()).unwrap();
        let weigh = |k: usize, p: Vec3| {
            let d = lamps[k].0 - p;
            lamps[k].1 * lamps[k].2 / d.dot(d)
        };
        let rays = |k: usize| if k == 0 { 640 } else { 20 };
        let ends: Vec<End> = (0..41)
            .flat_map(|k| (0..rays(k)).map(move |i| (k, i)))
            .map(|(k, i)| {
                // A twig takes one ray in ten. It's thin, and taller than the floor is wide.
                let p = if i % 10 == 0 {
                    vec3(0.01 * rng.f64(), 0.01 * rng.f64(), 1.5 * rng.f64())
                } else {
                    vec3(rng.f64(), rng.f64(), 0.0)
                };
                End::new(p, vec3(0.0, 0.0, 1.0), k as u32)
            })
            .collect();
        let carries: Vec<f64> = (0..41).map(|k| lamps[k].2 / rays(k) as f64).collect();
        let reach = Reach::of(ends.into_iter(), &carries, &weigh, &|k| lamps[k].0).unwrap();
        for i in 0..100 {
            let p = vec3(0.1 * (i % 10) as f64 + 0.05, 0.1 * (i / 10) as f64 + 0.05, 0.0);
            let sure = other.chance(0, p);
            assert!(sure > 0.9, "{sure}");
            let c = reach.chance(0, p, &other, &weigh);
            assert!(
                c > 0.92,
                "the strong lamp is picked with {c} at {p:?}, and {sure} without the map"
            );
        }
    }
}
