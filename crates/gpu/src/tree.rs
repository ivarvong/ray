//! The search hierarchy a kernel walks: four children to a node, boxes in the
//! parent. Built two to a node with binned surface-area splits, then `graft`
//! folds two levels into one. `trace::bvh` is eight wide for CPU registers.

use crate::shade::{LEAF, NODE, NONE, STACK};
use spectra::{Aabb, Vec3};

/// Words of one node while there are two children to it.
const TWO: usize = 14;
const BINS: usize = 16;
const IN_LEAF: usize = 4;
/// Levels that splitting `n` things in half takes, down to one each.
fn halvings(n: usize) -> u32 {
    n.next_power_of_two().trailing_zeros()
}

pub struct Tree {
    pub nodes: Vec<u32>,
    pub root: u32,
    /** things in the order leaves name them */
    pub order: Vec<u32>,
}

/// A box as the kernel keeps it, rounded outwards. The fourth numbers are free,
/// so that four at a time is one instruction.
#[derive(Clone, Copy)]
struct Bounds {
    min: [f32; 4],
    max: [f32; 4],
}
impl Bounds {
    const EMPTY: Bounds = Bounds { min: [f32::INFINITY; 4], max: [f32::NEG_INFINITY; 4] };
    fn of(b: Aabb) -> Bounds {
        let ([x, y, z], [u, v, w]) = (
            b.min.to_array().map(|v| outward(v, false)),
            b.max.to_array().map(|v| outward(v, true)),
        );
        Bounds { min: [x, y, z, 0.0], max: [u, v, w, 0.0] }
    }
    #[inline(always)]
    fn union(self, o: Bounds) -> Bounds {
        Bounds {
            min: std::array::from_fn(
                |k| if o.min[k] < self.min[k] { o.min[k] } else { self.min[k] },
            ),
            max: std::array::from_fn(
                |k| if o.max[k] > self.max[k] { o.max[k] } else { self.max[k] },
            ),
        }
    }
    #[inline(always)]
    fn half_area(self) -> f32 {
        let [x, y, z, _]: [f32; 4] = std::array::from_fn(|k| self.max[k] - self.min[k]);
        x * y + y * z + z * x
    }
}

#[derive(Clone, Copy)]
struct Item {
    b: Bounds,
    id: u32,
}
impl Item {
    /// Twice the middle, which sorts as well.
    #[inline(always)]
    fn middle(&self) -> [f32; 4] {
        std::array::from_fn(|k| self.b.min[k] + self.b.max[k])
    }
}

/// Leaves count things from `base` up. The last of the boxes, one for each of
/// `links`, are leaves by themselves, known by those links.
pub fn build(boxes: &[Aabb], base: u32, links: &[u32]) -> Tree {
    let plain = boxes.len() - links.len();
    let mut items: Vec<Item> = boxes
        .iter()
        .enumerate()
        .map(|(i, b)| Item { b: Bounds::of(loose(*b)), id: i as u32 })
        .collect();
    let mut t = Tree { nodes: vec![], root: u32::MAX, order: vec![] };
    let mut order = vec![];
    let mut twigs = Vec::with_capacity(items.len());
    if !items.is_empty() {
        split(
            &mut items,
            &mut |run| {
                if let [Item { id, .. }] = run {
                    if *id as usize >= plain {
                        return Some(links[*id as usize - plain]);
                    }
                }
                if run.len() > IN_LEAF || run.iter().any(|i| i.id as usize >= plain) {
                    return None;
                }
                order.extend(run.iter().map(|i| i.id));
                Some(
                    LEAF | (run.len() as u32 - 1) << 28 | (base + (order.len() - run.len()) as u32),
                )
            },
            0,
            &mut twigs,
        );
        t.nodes.reserve(twigs.len() / 2 * TWO);
        t.root = write(&twigs, 0, &mut t.nodes);
    }
    t.order = order;
    t
}

/// Room for how far off a thing is met in 32 bits, which goes by its largest
/// coordinate on any axis.
fn loose(b: Aabb) -> Aabb {
    let by = b.min.abs().max(b.max.abs()).to_array().into_iter().fold(0.0, f64::max) / 2_097_152.0;
    let by = spectra::vec3(by, by, by);
    Aabb { min: b.min - by, max: b.max + by }
}

/// A node while the tree is still being shaped: a leaf by its link, or two more.
#[derive(Clone, Copy)]
struct Twig {
    b: Bounds,
    kids: Result<[u32; 2], u32>,
}

/// `leaf` names a run of things, or refuses.
fn split(
    items: &mut [Item],
    leaf: &mut dyn FnMut(&[Item]) -> Option<u32>,
    depth: u32,
    twigs: &mut Vec<Twig>,
) -> u32 {
    let (bounds, middles) = items.iter().fold((Bounds::EMPTY, Bounds::EMPTY), |(a, m), i| {
        let c = i.middle();
        (a.union(i.b), m.union(Bounds { min: c, max: c }))
    });
    let me = twigs.len();
    twigs.push(Twig { b: bounds, kids: Err(0) });
    if let Some(link) = leaf(items) {
        twigs[me].kids = Err(link);
        return me as u32;
    }
    let (lo, hi) = (middles.min, middles.max);
    let axis = (0..3).max_by(|&a, &b| (hi[a] - lo[a]).total_cmp(&(hi[b] - lo[b]))).unwrap_or(0);
    let per: [f32; 4] = std::array::from_fn(|a| {
        if a < 3 && hi[a] > lo[a] {
            BINS as f32 / (hi[a] - lo[a])
        } else {
            0.0
        }
    });
    let bin = |i: &Item| -> [usize; 4] {
        let c = i.middle();
        std::array::from_fn(|a| (((c[a] - lo[a]) * per[a]) as i32).min(BINS as i32 - 1) as usize)
    };
    let mut best = (f32::INFINITY, axis, 0);
    // Split where it is cheapest, for as long as splitting in half from there on
    // would still fit the kernel's stack.
    if depth + 1 + halvings(items.len()) < STACK {
        let mut bins = [[(Bounds::EMPTY, 0u32); BINS]; 3];
        for i in items.iter() {
            let at = bin(i);
            for a in 0..3 {
                let b = &mut bins[a][at[a]];
                b.0 = b.0.union(i.b);
                b.1 += 1;
            }
        }
        for (a, bins) in bins.iter().enumerate().filter(|b| hi[b.0] > lo[b.0]) {
            let mut right = [0.0; BINS];
            let mut acc = (Bounds::EMPTY, 0);
            for k in (1..BINS).rev() {
                acc = (acc.0.union(bins[k].0), acc.1 + bins[k].1);
                right[k] = if acc.1 > 0 { acc.0.half_area() * acc.1 as f32 } else { 0.0 };
            }
            let mut acc = (Bounds::EMPTY, 0);
            for k in 1..BINS {
                acc = (acc.0.union(bins[k - 1].0), acc.1 + bins[k - 1].1);
                if acc.1 == 0 || acc.1 as usize == items.len() {
                    continue;
                }
                let cost = acc.0.half_area() * acc.1 as f32 + right[k];
                if cost < best.0 {
                    best = (cost, a, k);
                }
            }
        }
    }
    let at = if best.0.is_finite() {
        let mut at = 0;
        for i in 0..items.len() {
            if bin(&items[i])[best.1] < best.2 {
                items.swap(i, at);
                at += 1;
            }
        }
        at
    } else {
        items.sort_by(|a, b| a.middle()[axis].total_cmp(&b.middle()[axis]).then(a.id.cmp(&b.id)));
        items.len() / 2
    };
    let (a, b) = items.split_at_mut(at);
    let kids = [split(a, leaf, depth + 1, twigs), split(b, leaf, depth + 1, twigs)];
    twigs[me].kids = Ok(kids);
    me as u32
}

/// Parents before children, `TWO` words each.
fn write(t: &[Twig], i: u32, nodes: &mut Vec<u32>) -> u32 {
    let kids = match t[i as usize].kids {
        Ok(k) => k,
        Err(link) => return link,
    };
    let node = nodes.len();
    nodes.resize(node + TWO, 0);
    for (k, kid) in kids.into_iter().enumerate() {
        let link = write(t, kid, nodes);
        let bounds = t[kid as usize].b;
        for j in 0..3 {
            nodes[node + k * 6 + j] = bounds.min[j].to_bits();
            nodes[node + k * 6 + 3 + j] = bounds.max[j].to_bits();
        }
        nodes[node + 12 + k] = link;
    }
    (node / TWO) as u32
}

/// Puts `t` after the nodes there are, four children to a node, and returns its
/// top link. A node takes the place of up to three of `t`: it opens its
/// widest child for as long as it has room, and the kernel's stack too.
pub fn graft(nodes: &mut Vec<u32>, t: &Tree) -> u32 {
    if t.root & LEAF != 0 {
        return t.root;
    }
    let two = |link: u32| &t.nodes[link as usize * TWO..][..TWO];
    // Children come after their parents.
    let mut deep = vec![1u32; t.nodes.len() / TWO];
    for i in (0..deep.len()).rev() {
        deep[i] = 1 + two(i as u32)[12..14]
            .iter()
            .map(|&l| if l & LEAF == 0 { deep[l as usize] } else { 0 })
            .max()
            .unwrap_or(0);
    }
    let deep = |link: u32| if link & LEAF == 0 { deep[link as usize] } else { 0 };
    let half = |b: &[u32]| {
        let [x, y, z] = std::array::from_fn(|k| f32::from_bits(b[k + 3]) - f32::from_bits(b[k]));
        x * y + y * z + z * x
    };
    fn put(
        link: u32,
        waits: u32,
        nodes: &mut Vec<u32>,
        two: &dyn Fn(u32) -> [([u32; 6], u32); 2],
        deep: &dyn Fn(u32) -> u32,
        half: &dyn Fn(&[u32]) -> f32,
    ) -> u32 {
        let mut kids = two(link).to_vec();
        while kids.len() < 4 {
            // All but the one gone to first wait on the stack.
            let fits = |k: usize| {
                kids.iter().enumerate().all(|(i, c)| {
                    waits + kids.len() as u32 + if i == k { deep(c.1) - 1 } else { deep(c.1) }
                        < STACK
                })
            };
            let Some(k) = (0..kids.len())
                .filter(|&k| kids[k].1 & LEAF == 0 && fits(k))
                .max_by(|&a, &b| half(&kids[a].0).total_cmp(&half(&kids[b].0)))
            else {
                break;
            };
            let [a, b] = two(kids[k].1);
            kids[k] = a;
            kids.push(b);
        }
        let node = nodes.len();
        nodes.resize(node + NODE as usize, 0);
        nodes[node + 24..node + 28].fill(NONE);
        let waits = waits + kids.len() as u32 - 1;
        for (k, (b, link)) in kids.into_iter().enumerate() {
            for (j, v) in b.into_iter().enumerate() {
                nodes[node + j * 4 + k] = v;
            }
            nodes[node + 24 + k] =
                if link & LEAF == 0 { put(link, waits, nodes, two, deep, half) } else { link };
        }
        (node / NODE as usize) as u32
    }
    let pair = |link: u32| {
        let n = two(link);
        std::array::from_fn(|k| (std::array::from_fn(|j| n[k * 6 + j]), n[12 + k]))
    };
    put(t.root, 0, nodes, &pair, &deep, &half)
}

fn outward(v: f64, up: bool) -> f32 {
    let f = v as f32;
    if up {
        f.next_up()
    } else {
        f.next_down()
    }
}

/// For tests: every box in a node holds what is under it.
pub fn covers(t: &Tree, boxes: &[Aabb], base: u32) -> bool {
    fn under(t: &Tree, boxes: &[Aabb], base: u32, link: u32) -> (Aabb, usize, bool, u32) {
        if link & LEAF != 0 {
            let (n, at) = (((link >> 28) & 7) + 1, (link & 0x0FFF_FFFF) - base);
            return (
                (at..at + n).fold(Aabb::EMPTY, |a, i| a.union(boxes[t.order[i as usize] as usize])),
                n as usize,
                true,
                0,
            );
        }
        let n = &t.nodes[link as usize * TWO..][..TWO];
        let mut all = (Aabb::EMPTY, 0, true, 0);
        for k in 0..2 {
            let (b, count, good, deep) = under(t, boxes, base, n[12 + k]);
            let f = |i: usize| f32::from_bits(n[k * 6 + i]) as f64;
            let holds = f(0) <= b.min.x
                && f(1) <= b.min.y
                && f(2) <= b.min.z
                && f(3) >= b.max.x
                && f(4) >= b.max.y
                && f(5) >= b.max.z;
            all = (all.0.union(b), all.1 + count, all.2 && good && holds, all.3.max(deep + 1));
        }
        all
    }
    if boxes.is_empty() {
        return t.root == u32::MAX;
    }
    let (_, n, good, deep) = under(t, boxes, base, t.root);
    good && n == boxes.len() && deep < STACK
}

/// For tests: the same of nodes as the kernel gets them, and that no way through
/// them keeps more waiting than its stack holds. Counts the things.
pub fn holds(
    nodes: &[u32],
    link: u32,
    waits: u32,
    thing: &dyn Fn(u32) -> Aabb,
) -> Option<(Aabb, usize)> {
    if link & LEAF != 0 {
        let (n, at) = (((link >> 28) & 7) + 1, link & 0x0FFF_FFFF);
        return Some(((at..at + n).fold(Aabb::EMPTY, |a, i| a.union(thing(i))), n as usize));
    }
    let n = &nodes[link as usize * NODE as usize..][..NODE as usize];
    let kids = n[24..28].iter().filter(|&&l| l != NONE).count();
    let waits = waits + kids as u32 - 1;
    if waits >= STACK {
        return None;
    }
    let mut all = (Aabb::EMPTY, 0);
    for k in 0..kids {
        let (b, count) = holds(nodes, n[24 + k], waits, thing)?;
        let f = |i: usize| f32::from_bits(n[i * 4 + k]) as f64;
        if !(f(0) <= b.min.x
            && f(1) <= b.min.y
            && f(2) <= b.min.z
            && f(3) >= b.max.x
            && f(4) >= b.max.y
            && f(5) >= b.max.z)
        {
            return None;
        }
        all = (all.0.union(b), all.1 + count);
    }
    Some(all)
}

/// Corners as the kernel will see them: 32-bit.
pub fn box_of(points: &[Vec3]) -> Aabb {
    points.iter().fold(Aabb::EMPTY, |a, &p| a.with(p))
}
