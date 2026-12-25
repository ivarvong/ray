//! One of many lamps, or of many things to aim at, picked by how much it may
//! matter at a point, without asking each: a tree of balls, walked from the top.
//! Which way it goes at a fork depends on the point alone, so the chance of any
//! pick can be worked out again. Only noise depends on how well it guesses.

use spectra::*;

/// Up to so many are quicker to ask one by one.
pub const FEW: usize = 32;

#[derive(Clone, Copy)]
struct Ball {
    center: Vec3,
    /** of a ball around it */
    radius2: f64,
    /** brightness times square of size, of all in it */
    power: f64,
}
impl Ball {
    /// Power times the solid angle of what is in it, about.
    fn weight(&self, p: Vec3) -> f64 {
        let d = self.center - p;
        self.power / d.dot(d).max(self.radius2)
    }
}

/// Two children side by side, from `at` on, or one thing where `at` is its
/// number and `leaf` is set.
#[derive(Clone)]
struct Node {
    ball: Ball,
    at: u32,
    leaf: bool,
    up: u32,
}

#[derive(Clone)]
pub struct Picks {
    nodes: Vec<Node>,
    /** where each thing is */
    leaves: Vec<u32>,
}

impl Picks {
    /// Of things with a ball around each (centre, radius squared) and a
    /// brightness. `None` for a few.
    pub fn of(things: impl Iterator<Item = (Vec3, f64, f64)>) -> Option<Picks> {
        let mut all: Vec<(u32, Ball)> = things
            .enumerate()
            .map(|(i, (center, radius2, brightness))| {
                (i as u32, Ball { center, radius2, power: brightness * radius2 })
            })
            .collect();
        if all.len() <= FEW {
            return None;
        }
        let mut p = Picks { nodes: Vec::with_capacity(2 * all.len()), leaves: vec![0; all.len()] };
        let whole = around(&all);
        p.nodes.push(Node { ball: whole, at: 0, leaf: false, up: 0 });
        p.split(0, &mut all);
        Some(p)
    }

    fn split(&mut self, node: usize, some: &mut [(u32, Ball)]) {
        if let [(i, ball)] = *some {
            (self.nodes[node].ball, self.nodes[node].at, self.nodes[node].leaf) = (ball, i, true);
            self.leaves[i as usize] = node as u32;
            return;
        }
        let (lo, hi) = some.iter().fold((some[0].1.center, some[0].1.center), |(lo, hi), b| {
            (lo.min(b.1.center), hi.max(b.1.center))
        });
        let size = (hi - lo).to_array();
        let axis = (0..3).max_by(|&a, &b| size[a].total_cmp(&size[b])).unwrap_or(0);
        let half = some.len() / 2;
        // By number where places are the same, so that the order never matters.
        some.select_nth_unstable_by(half, |a, b| {
            a.1.center.to_array()[axis].total_cmp(&b.1.center.to_array()[axis]).then(a.0.cmp(&b.0))
        });
        let (left, right) = some.split_at_mut(half);
        let at = self.nodes.len();
        self.nodes[node].at = at as u32;
        for part in [&*left, &*right] {
            self.nodes.push(Node { ball: around(part), at: 0, leaf: false, up: node as u32 });
        }
        self.split(at, left);
        self.split(at + 1, right);
    }

    /// The number of one of them for `u` in 0..1, and how likely it was.
    pub fn pick(&self, p: Vec3, mut u: f64) -> (usize, f64) {
        let (mut node, mut chance) = (&self.nodes[0], 1.0);
        while !node.leaf {
            let [a, b] = [0, 1].map(|k| &self.nodes[node.at as usize + k]);
            let left = share(a, b, p);
            (node, chance, u) = if u < left {
                (a, chance * left, u / left)
            } else {
                (b, chance * (1.0 - left), (u - left) / (1.0 - left))
            };
        }
        (node.at as usize, chance)
    }

    /// How likely `pick` is to give `thing` at `p`.
    pub fn chance(&self, thing: usize, p: Vec3) -> f64 {
        let (mut at, mut chance) = (self.leaves[thing] as usize, 1.0);
        while at != 0 {
            let first = self.nodes[self.nodes[at].up as usize].at as usize;
            let left = share(&self.nodes[first], &self.nodes[first + 1], p);
            chance *= if at == first { left } else { 1.0 - left };
            at = self.nodes[at].up as usize;
        }
        chance
    }
}

/// The part of the left one of two.
fn share(a: &Node, b: &Node, p: Vec3) -> f64 {
    let (a, b) = (a.ball.weight(p), b.ball.weight(p));
    if a + b > 0.0 {
        a / (a + b)
    } else {
        0.5
    }
}

fn around(some: &[(u32, Ball)]) -> Ball {
    let ends = |b: &Ball| {
        let r = b.radius2.sqrt();
        let r = vec3(r, r, r);
        (b.center - r, b.center + r)
    };
    let (lo, hi) = some
        .iter()
        .map(|b| ends(&b.1))
        .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
        .expect("there are some");
    let half = (hi - lo) * 0.5;
    Ball { center: lo + half, radius2: half.dot(half), power: some.iter().map(|b| b.1.power).sum() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chances_are_true() {
        let mut rng = Rng::new(3, 0, 0, 0);
        let things: Vec<(Vec3, f64, f64)> = (0..100)
            .map(|i| {
                (
                    vec3(rng.f64() * 9.0, rng.f64(), if i < 50 { 0.0 } else { rng.f64() }),
                    0.01 * rng.f64(),
                    rng.f64() + 0.1,
                )
            })
            .collect();
        let picks = Picks::of(things.iter().copied()).unwrap();
        for p in [vec3(0.0, 0.0, 0.0), vec3(4.5, 0.5, 0.2), vec3(-50.0, 20.0, 9.0)] {
            let sum: f64 = (0..100).map(|i| picks.chance(i, p)).sum();
            assert!((sum - 1.0).abs() < 1e-12);
            const N: usize = 200_000;
            let mut seen = [0u32; 100];
            for k in 0..N {
                let (i, c) = picks.pick(p, (k as f64 + rng.f64()) / N as f64);
                seen[i] += 1;
                assert!((c / picks.chance(i, p) - 1.0).abs() < 1e-9);
            }
            for (i, s) in seen.iter().enumerate() {
                let c = picks.chance(i, p);
                assert!((*s as f64 / N as f64 - c).abs() < 5e-5, "{i}: {s} of {N}, not {c}");
            }
            // Near what is best known about each: its own weight at the point.
            let weights: Vec<f64> = things
                .iter()
                .map(|&(c, r2, b)| Ball { center: c, radius2: r2, power: b * r2 }.weight(p))
                .collect();
            let total: f64 = weights.iter().sum();
            // The factor by which noise grows for it, 1 at best.
            let worse: f64 = weights
                .iter()
                .enumerate()
                .map(|(i, w)| (w / total).powi(2) / picks.chance(i, p))
                .sum();
            println!("{worse:.3} at {p:?}");
            assert!(worse < 2.0);
        }
        assert!(Picks::of(things.into_iter().take(FEW)).is_none());
    }
}
