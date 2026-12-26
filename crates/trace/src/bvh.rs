//! An eight-wide bounding volume hierarchy over anything with a box.
//! Built with binned surface-area splits, then collapsed to eight children, so
//! one node is one vector operation per plane.
//!
//! Boxes are f32, measured from a centre that each node keeps in f64. The error
//! is then a few parts in ten million of the distance from the ray's start to
//! the node, at the scale of a gem as at that of the Moon, and every rounding
//! goes outwards. A ray may open a box it just misses, never miss one it hits;
//! what it hits is settled in f64 by whoever owns the leaves.

use crate::wide::{A32, F32, LANES};
use spectra::{Aabb, Ray, Vec3};
use std::mem::MaybeUninit;

pub const WIDTH: usize = LANES;

/// Four cache lines.
#[derive(Clone, Debug)]
#[repr(C, align(64))]
struct Node {
    /** low x, y, z, then high x, y, z */
    planes: [A32; 6],
    child: [Link; WIDTH],
    center: [f64; 3],
}

/// A node's index, or a leaf's number with the top bit set.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Link(u32);
impl Link {
    const LEAF: u32 = 1 << 31;
    const NONE: Link = Link(u32::MAX);
    fn leaf(n: u32) -> Link {
        assert!(n < Link::LEAF - 1, "too many leaves");
        Link(n | Link::LEAF)
    }
}

/// A branch of a hierarchy.
#[derive(Clone, Copy, Debug)]
pub struct Part(Link);

#[derive(Clone, Debug)]
pub struct Bvh {
    nodes: Vec<Node>,
    root: Link,
    pub bounds: Aabb,
}

enum Tree {
    Leaf { start: u32, count: u32 },
    Split { half_area: f32, kids: Box<[Tree; 2]> },
}
impl Tree {
    /// How much there is to gain by opening it.
    fn size(&self) -> f32 {
        match self {
            Tree::Leaf { .. } => -1.0,
            Tree::Split { half_area, .. } => *half_area,
        }
    }
}

/// A box in f32, for deciding who goes where: low x, y, z, an idle lane, high
/// x, y, z negated, an idle lane. Joining two is then one minimum.
#[derive(Clone, Copy)]
struct Rough(F32);
impl Rough {
    /// The idle lanes start below anything an `Item` keeps there, and so stay
    /// as they are. Read as f32, its numbers are denormal, and arithmetic on
    /// those takes a hundred times as long.
    const EMPTY: A32 = {
        const E: f32 = f32::INFINITY;
        A32([E, E, E, -1.0, E, E, E, -1.0])
    };
    #[inline(always)]
    fn union(self, o: Rough) -> Rough {
        Rough(o.0.min(self.0))
    }
    #[inline(always)]
    fn half_area(self) -> f32 {
        let v = self.0.store().0;
        let d: [f32; 3] = std::array::from_fn(|i| -v[i + 4] - v[i]);
        if d[0] < 0.0 {
            0.0
        } else {
            d[0] * d[1] + d[1] * d[2] + d[2] * d[0]
        }
    }
}

/// One thing to place: its box as in `Rough`, with its number in the first idle
/// lane and 1 in the second if it stands alone. 32 bytes.
#[derive(Clone, Copy)]
struct Item(A32);
impl Item {
    fn new(lo: [f32; 3], hi: [f32; 3], id: u32, alone: bool) -> Item {
        Item(A32([
            lo[0],
            lo[1],
            lo[2],
            f32::from_bits(id),
            -hi[0],
            -hi[1],
            -hi[2],
            if alone { 1.0 } else { 0.0 },
        ]))
    }
    #[inline(always)]
    fn id(&self) -> u32 {
        self.0 .0[3].to_bits()
    }
    #[inline(always)]
    fn count(&self) -> Count {
        Count(if self.0 .0[7] == 0.0 { 1 } else { 1 << 32 })
    }
    #[inline(always)]
    fn rough(&self) -> Rough {
        Rough(F32::load(&self.0))
    }
    /// Twice the centre along one axis.
    #[inline(always)]
    fn middle(&self, a: usize) -> f32 {
        self.0 .0[a] - self.0 .0[a + 4]
    }
}

/// The range of twice the centres along each axis. The fourth lane is idle.
#[derive(Clone, Copy)]
struct Middles {
    lo: [f32; 4],
    hi: [f32; 4],
}
impl Middles {
    /// Whether the things lie more than 65,536 times as far from zero as from one another.
    fn blurred(&self) -> bool {
        let most = |f: &dyn Fn(usize) -> f32| (0..3).map(f).fold(0.0, f32::max);
        most(&|a| self.lo[a].abs().max(self.hi[a].abs()))
            > 65_536.0 * most(&|a| self.hi[a] - self.lo[a])
    }
    const EMPTY: Middles = Middles { lo: [f32::INFINITY; 4], hi: [f32::NEG_INFINITY; 4] };
    #[inline(always)]
    fn with(self, i: &Item) -> Middles {
        let m: [f32; 4] = std::array::from_fn(|a| i.middle(a));
        Middles {
            lo: std::array::from_fn(|a| if m[a] < self.lo[a] { m[a] } else { self.lo[a] }),
            hi: std::array::from_fn(|a| if m[a] > self.hi[a] { m[a] } else { self.hi[a] }),
        }
    }
}

/// How many items are in hand: those that share leaves in the low half, those
/// that stand alone in the high half. One number, so that adding is one step.
#[derive(Clone, Copy)]
struct Count(u64);
impl Count {
    #[inline(always)]
    fn plus(self, o: Count) -> Count {
        Count(self.0 + o.0)
    }
    /// `leaf` is how many share a leaf, as a power of two.
    #[inline(always)]
    fn cost(self, leaf: u32) -> f32 {
        ((self.0 as u32 + (1 << leaf) - 1) >> leaf) as i32 as f32
            + ALONE_COST * (self.0 >> 32) as i32 as f32
    }
    fn fits(self, leaf: u32) -> bool {
        self.0 == 1 << 32 || self.0 <= 1 << leaf
    }
}

/// Items taken together: the box around them and how many there are.
#[derive(Clone, Copy)]
struct Group {
    around: Rough,
    count: Count,
}
impl Group {
    fn none() -> Group {
        Group { around: Rough(F32::load(&Rough::EMPTY)), count: Count(0) }
    }
    #[inline(always)]
    fn of(i: &Item) -> Group {
        Group { around: i.rough(), count: i.count() }
    }
    #[inline(always)]
    fn plus(self, o: Group) -> Group {
        Group { around: self.around.union(o.around), count: self.count.plus(o.count) }
    }
    #[inline(always)]
    fn price(self, leaf: u32) -> f32 {
        self.around.half_area() * self.count.cost(leaf)
    }
}
/// What an item that stands alone costs against a full leaf of the others.
const ALONE_COST: f32 = 1.5;
/// What a node costs against a leaf.
const NODE_COST: f32 = 0.5;

const BINS: usize = 16;
/// Fewer items than this are not worth another thread.
const TOGETHER: usize = 16_384;
/// Past this depth, split down the middle, which bounds the traversal stack.
const SAH_DEPTH: usize = 48;

impl Bvh {
    pub const EMPTY: Bvh = Bvh { nodes: Vec::new(), root: Link::NONE, bounds: Aabb::EMPTY };

    /// Things numbered from 0 to `n`, each inside `bounds(number)`. Up to
    /// `leaf` of them are tested together for the price of one; `alone` says
    /// which want a leaf to themselves. `number` gets the things in each leaf
    /// and returns the number that `walk` will report for it.
    pub fn build(
        n: usize,
        bounds: impl Fn(u32) -> Aabb + Sync,
        leaf: usize,
        alone: impl Fn(u32) -> bool + Sync,
        mut number: impl FnMut(&mut dyn Iterator<Item = u32>) -> u32,
    ) -> Bvh {
        if n == 0 {
            return Bvh::EMPTY;
        }
        assert!(leaf.is_power_of_two(), "a leaf for {leaf}");
        // Rounded around one of the things, so that they keep their digits
        // where most of them are. Rough boxes only decide who goes where.
        let from = |id: u32, middle: Vec3| {
            let b = bounds(id);
            Item::new(
                (b.min - middle).to_array().map(|c| c as f32),
                (b.max - middle).to_array().map(|c| c as f32),
                id,
                alone(id),
            )
        };
        let middle = bounds(n as u32 / 2).center();
        let mut items: Vec<Item> = (0..n as u32).map(|id| from(id, middle)).collect();
        let (all, middles) = survey(&items);
        let tree = split(&mut items, all, middles, &mut no_bins(), 0, leaf.ilog2(), 0, &|items| {
            let middle = bounds(items[items.len() / 2].id()).center();
            for i in items.iter_mut() {
                *i = from(i.id(), middle);
            }
        });
        let mut flat = Flat {
            nodes: Vec::with_capacity(n.div_ceil(leaf * 3)),
            items,
            bounds,
            number: &mut number,
        };
        let (root, whole) = flat.add(&tree);
        flat.nodes.shrink_to_fit();
        Bvh { nodes: flat.nodes, root, bounds: whole }
    }

    /// Cuts the tree into at most `most` parts with their boxes, the largest
    /// box opened first, for a tree above this one to hold.
    pub fn parts(&self, most: usize) -> Vec<(Part, Aabb)> {
        let mut parts = vec![(Part(self.root), self.bounds)];
        while parts.len() + WIDTH <= most {
            let largest = parts
                .iter()
                .enumerate()
                .filter(|(_, p)| p.0 .0 .0 & Link::LEAF == 0)
                .max_by(|a, b| a.1 .1.half_area().total_cmp(&b.1 .1.half_area()))
                .map(|(i, _)| i);
            let Some(i) = largest else { break };
            let node = &self.nodes[parts.swap_remove(i).0 .0 .0 as usize];
            parts.extend((0..WIDTH).filter(|&i| node.child[i] != Link::NONE).map(|i| {
                let at = |k: usize| node.center[k % 3] + node.planes[k].0[i] as f64;
                (
                    Part(node.child[i]),
                    Aabb { min: [at(0), at(1), at(2)].into(), max: [at(3), at(4), at(5)].into() },
                )
            }));
        }
        parts
    }
    pub fn whole(&self) -> Part {
        Part(self.root)
    }

    /// Visits leaves front to back. `visit(leaf number, t_max)` returns a
    /// shorter `t_max` if it found something, or `None` to stop at once.
    #[inline(always)]
    pub fn walk(&self, ray: &Ray, visit: impl FnMut(u32, f64) -> Option<f64>) {
        self.walk_part(self.whole(), ray, visit)
    }

    #[inline(always)]
    pub fn walk_part(&self, part: Part, ray: &Ray, mut visit: impl FnMut(u32, f64) -> Option<f64>) {
        if part.0 == Link::NONE {
            return;
        }
        let slope = Slope::of(ray);
        let mut t_max = ray.t_max;
        let mut far = above(t_max);
        let mut stack = Stack::new();
        let mut current = part.0;
        let (mut nodes, mut leaves) = (0, 0);
        loop {
            if current.0 & Link::LEAF == 0 {
                nodes += 1;
                let node = &self.nodes[current.0 as usize];
                let (enter, mut hit) = node.slabs(&slope, far);
                if hit != 0 {
                    let first = hit.trailing_zeros() as usize;
                    hit &= hit - 1;
                    if hit == 0 {
                        current = node.child[first];
                        continue;
                    }
                    let enter = enter.store().0;
                    let base = stack.reserve();
                    stack.insert(base, enter[first], node.child[first]);
                    while hit != 0 {
                        let i = hit.trailing_zeros() as usize;
                        hit &= hit - 1;
                        stack.insert(base, enter[i], node.child[i]);
                    }
                }
            } else {
                leaves += 1;
                match visit(current.0 & !Link::LEAF, t_max) {
                    Some(t) => {
                        if t < t_max {
                            t_max = t;
                            far = above(t);
                        }
                    }
                    None => return crate::watch::walked(nodes, leaves),
                }
            }
            current = loop {
                match stack.pop() {
                    None => return crate::watch::walked(nodes, leaves),
                    Some((t, _)) if t > far => continue,
                    Some((_, link)) => break link,
                }
            };
        }
    }
}

/// The smallest f32 not below `t`.
#[inline(always)]
pub(crate) fn above(t: f64) -> f32 {
    let f = t as f32;
    if (f as f64) < t {
        f.next_up()
    } else {
        f
    }
}

/// What a ray brings to every box test.
struct Slope {
    origin: [f64; 3],
    inv: [F32; 3],
    /** 3 where the ray runs down this axis */
    flip: [usize; 3],
}

impl Slope {
    #[inline(always)]
    fn of(ray: &Ray) -> Slope {
        let d = ray.dir.to_array();
        // Near zero the quotient stays finite, so 0 * infinity never comes up.
        let inv =
            d.map(|d| if d.abs() < 1e-30 { 1e30f32.copysign(d as f32) } else { (1.0 / d) as f32 });
        Slope {
            origin: ray.origin.to_array(),
            inv: inv.map(F32::splat),
            flip: inv.map(|v| if v < 0.0 { 3 } else { 0 }),
        }
    }
}

impl Node {
    /// Where the ray enters each child, and which it meets before `t_max`.
    #[inline(always)]
    fn slabs(&self, s: &Slope, t_max: f32) -> (F32, u32) {
        let mut enter = F32::splat(0.0);
        let mut exit = F32::splat(t_max);
        for a in 0..3 {
            let d = (self.center[a] - s.origin[a]) as f32;
            // Rounding d and adding it cost at most 2 units in 2^24 of d.
            let slack = d.abs() * f32::EPSILON;
            let shift = [d - slack, d + slack];
            let near = s.flip[a];
            let far = 3 - near;
            enter = enter.max(
                (F32::load(&self.planes[(a + near) % 6]) + F32::splat(shift[near / 3])) * s.inv[a],
            );
            exit = exit.min(
                (F32::load(&self.planes[(a + far) % 6]) + F32::splat(shift[far / 3])) * s.inv[a],
            );
        }
        // Three roundings on each side of the comparison, half a unit each.
        (enter, enter.le(exit * F32::splat(1.0 + 4.0 * f32::EPSILON)).bits())
    }
}

/// A short stack on the machine stack that spills to the heap if ever needed.
/// Slots below `len` are always written; the rest are never read.
struct Stack {
    slots: [MaybeUninit<(f32, Link)>; Stack::SIZE],
    len: usize,
    spill: Vec<(f32, Link)>,
}
impl Stack {
    const SIZE: usize = 96;
    #[inline(always)]
    fn new() -> Self {
        Stack { slots: [const { MaybeUninit::uninit() }; Stack::SIZE], len: 0, spill: Vec::new() }
    }
    #[inline(always)]
    fn get(&self, i: usize) -> (f32, Link) {
        debug_assert!(i < self.len);
        // SAFETY: `insert` writes slot `len` before it raises `len`, and every
        // caller passes an index below `len`.
        unsafe { self.slots[i].assume_init() }
    }
    /// Makes room for one node's children and returns where they start.
    #[inline(always)]
    fn reserve(&mut self) -> usize {
        if self.len + WIDTH > Stack::SIZE {
            self.flush();
        }
        self.len
    }
    #[cold]
    fn flush(&mut self) {
        for i in 0..self.len {
            self.spill.push(self.get(i));
        }
        self.len = 0;
    }
    /// Keeps everything above `base` sorted with the nearest on top.
    #[inline(always)]
    fn insert(&mut self, base: usize, t: f32, link: Link) {
        let mut i = self.len;
        while i > base && self.get(i - 1).0 < t {
            self.slots[i] = self.slots[i - 1];
            i -= 1;
        }
        self.slots[i] = MaybeUninit::new((t, link));
        self.len += 1;
    }
    #[inline(always)]
    fn pop(&mut self) -> Option<(f32, Link)> {
        if self.len == 0 {
            return self.spill.pop();
        }
        let top = self.get(self.len - 1);
        self.len -= 1;
        Some(top)
    }
}

/// What all of `items` come to.
fn survey(items: &[Item]) -> (Group, Middles) {
    items
        .iter()
        .fold((Group::none(), Middles::EMPTY), |(g, m), i| (g.plus(Group::of(i)), m.with(i)))
}

/// Room to sort items into bins along each axis. Empty between uses.
type Bins = [[Group; BINS]; 3];
fn no_bins() -> Bins {
    [[Group::none(); BINS]; 3]
}

/// Places of the ones in `bits`, from the lowest up or the highest down.
#[inline(always)]
fn up(mut bits: u32) -> impl Iterator<Item = usize> {
    std::iter::from_fn(move || {
        (bits != 0).then(|| {
            let i = bits.trailing_zeros();
            bits &= bits - 1;
            i as usize
        })
    })
}
#[inline(always)]
fn down(mut bits: u32) -> impl Iterator<Item = usize> {
    std::iter::from_fn(move || {
        (bits != 0).then(|| {
            let i = 31 - bits.leading_zeros();
            bits ^= 1 << i;
            i as usize
        })
    })
}

/// `all` and `middles` are what `survey(items)` would say, `leaf` is how many
/// share a leaf, as a power of two. `again` rounds things anew, around one of them.
#[allow(clippy::too_many_arguments)]
fn split(
    items: &mut [Item],
    mut all: Group,
    mut middles: Middles,
    bins: &mut Bins,
    start: u32,
    leaf: u32,
    depth: usize,
    again: &(dyn Fn(&mut [Item]) + Sync),
) -> Tree {
    let n = items.len();
    // A crowd far from where the rounding was done, such as a ship before a
    // planet, has lost the digits that tell one of it from the next.
    if n > 2 && middles.blurred() {
        again(items);
        (all, middles) = survey(items);
    }
    let make_leaf = || Tree::Leaf { start, count: n as u32 };
    if n <= 1 {
        return make_leaf();
    }
    let spread: [f32; 3] = std::array::from_fn(|a| middles.hi[a] - middles.lo[a]);
    let scale: [f32; 3] = std::array::from_fn(|a| {
        let s = BINS as f32 / spread[a];
        // Axes without any spread have nothing to offer.
        if s.is_finite() {
            s
        } else {
            0.0
        }
    });
    let bin =
        |i: &Item, a: usize| (((i.middle(a) - middles.lo[a]) * scale[a]) as usize).min(BINS - 1);
    let mut best = (f32::INFINITY, 0, 0);
    // A bit for each bin that holds something.
    let mut used = [0u32; 3];
    let mut sides = [Group::none(); 2];
    if depth <= SAH_DEPTH {
        for i in items.iter() {
            let g = Group::of(i);
            for a in 0..3 {
                let b = bin(i, a);
                bins[a][b] = bins[a][b].plus(g);
                used[a] |= 1 << b;
            }
        }
        for a in 0..3 {
            if scale[a] == 0.0 {
                continue;
            }
            // Only a bin that holds something starts a new way to split.
            let of = &bins[a];
            let mut right = [0.0; BINS];
            let mut acc = Group::none();
            for b in down(used[a]) {
                acc = acc.plus(of[b]);
                right[b] = acc.price(leaf);
            }
            let mut acc = Group::none();
            let mut last = 0;
            for b in up(used[a]) {
                if last > 0 {
                    let c = acc.price(leaf) + right[b];
                    // The first of several equal ones: just past the last full bin.
                    if c < best.0 {
                        best = (c, a, last);
                    }
                }
                acc = acc.plus(of[b]);
                last = b + 1;
            }
        }
        let (_, a, b) = best;
        for i in up(used[a]) {
            let side = usize::from(i >= b);
            sides[side] = sides[side].plus(bins[a][i]);
        }
        for a in 0..3 {
            for b in up(used[a]) {
                bins[a][b] = Group::none();
            }
        }
    }
    let area = all.around.half_area();
    if all.count.fits(leaf) && !(best.0 + NODE_COST * area < area * all.count.cost(leaf)) {
        return make_leaf();
    }
    let (mid, sides) = if best.0 < f32::INFINITY {
        let (_, a, b) = best;
        let mut mid = 0;
        let mut middles = [Middles::EMPTY; 2];
        for i in 0..n {
            let item = items[i];
            let side = usize::from(bin(&item, a) >= b);
            middles[side] = middles[side].with(&item);
            if side == 0 {
                items.swap(i, mid);
                mid += 1;
            }
        }
        (mid, [(sides[0], middles[0]), (sides[1], middles[1])])
    } else {
        let a = (0..3).max_by(|&a, &b| spread[a].total_cmp(&spread[b])).unwrap_or(0);
        items.select_nth_unstable_by(n / 2, |x, y| {
            x.middle(a).total_cmp(&y.middle(a)).then(x.id().cmp(&y.id()))
        });
        (n / 2, [survey(&items[..n / 2]), survey(&items[n / 2..])])
    };
    let (l, r) = items.split_at_mut(mid);
    let [(la, lm), (ra, rm)] = sides;
    let far = start + mid as u32;
    let kids = if n > TOGETHER && spectra::host::workers(0) > 1 {
        let (l, r) = spectra::host::both(
            || split(l, la, lm, &mut no_bins(), start, leaf, depth + 1, again),
            || split(r, ra, rm, &mut no_bins(), far, leaf, depth + 1, again),
        );
        [l, r]
    } else {
        [
            split(l, la, lm, bins, start, leaf, depth + 1, again),
            split(r, ra, rm, bins, far, leaf, depth + 1, again),
        ]
    };
    Tree::Split { half_area: area, kids: Box::new(kids) }
}

/// Writes the wide nodes, with boxes worked out afresh in f64 from the leaves up.
struct Flat<'a, B> {
    nodes: Vec<Node>,
    items: Vec<Item>,
    bounds: B,
    number: &'a mut dyn FnMut(&mut dyn Iterator<Item = u32>) -> u32,
}

impl<B: Fn(u32) -> Aabb> Flat<'_, B> {
    fn add(&mut self, tree: &Tree) -> (Link, Aabb) {
        let kids = match tree {
            Tree::Leaf { start, count } => {
                let ids = self.items[*start as usize..][..*count as usize].iter().map(|i| i.id());
                let around = ids.clone().fold(Aabb::EMPTY, |b, i| b.union((self.bounds)(i)));
                return (Link::leaf((self.number)(&mut ids.into_iter())), around);
            }
            Tree::Split { kids, .. } => kids,
        };
        // Open the largest child until eight are in hand.
        let mut open: Vec<&Tree> = kids.iter().collect();
        while open.len() < WIDTH {
            let Some(widest) =
                (0..open.len()).max_by(|&a, &b| open[a].size().total_cmp(&open[b].size()))
            else {
                break;
            };
            let Tree::Split { kids, half_area } = open[widest] else { break };
            // What is tiny beside this node gets one of its own, whose boxes
            // are kept from its own centre: here they would all be padded alike.
            if *half_area < 1e-9 * tree.size() {
                break;
            }
            open.swap_remove(widest);
            open.extend(kids.iter());
        }
        let at = self.nodes.len();
        self.nodes.push(Node {
            planes: [A32([0.0; WIDTH]); 6],
            child: [Link::NONE; WIDTH],
            center: [0.0; 3],
        });
        let mut child = [Link::NONE; WIDTH];
        let mut boxes = [Aabb::EMPTY; WIDTH];
        let count = open.len();
        for (i, t) in open.into_iter().enumerate() {
            (child[i], boxes[i]) = self.add(t);
        }
        let around = boxes[..count].iter().fold(Aabb::EMPTY, |b, o| b.union(*o));
        // Keeps a ray that runs exactly along a face strictly inside, and covers
        // the rounding of positions far from the origin.
        let most = |v: Vec3| v.to_array().into_iter().fold(0.0, |m: f64, c| c.abs().max(m));
        let pad = most(around.max - around.min) * 1e-7 + most(around.center()) * 1e-15;
        let center = around.center().to_array();
        let mut planes =
            [A32([f32::INFINITY; WIDTH]), A32([f32::NEG_INFINITY; WIDTH])].map(|p| [p; 3]);
        for (i, b) in boxes[..count].iter().enumerate() {
            for a in 0..3 {
                planes[0][a].0[i] = below(b.min.to_array()[a] - center[a] - pad);
                planes[1][a].0[i] = -below(center[a] - b.max.to_array()[a] - pad);
            }
        }
        let [[a, b, c], [d, e, f]] = planes;
        self.nodes[at] = Node { planes: [a, b, c, d, e, f], child, center };
        (Link(at as u32), around)
    }
}

/// The largest f32 not above `v`.
fn below(v: f64) -> f32 {
    let f = v as f32;
    if (f as f64) > v {
        f.next_down()
    } else {
        f
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use spectra::{vec3, Rng};

    /// Boxes met by rays through a crowd of small ones, with something else far away.
    fn met(far: &[Aabb], first: bool) -> usize {
        let mut rng = Rng::new(1, 2, 3, 4);
        let mut near: Vec<Aabb> = (0..20_000)
            .map(|_| {
                let p = vec3(rng.f64(), rng.f64(), rng.f64()) * 0.3;
                Aabb { min: p, max: p + vec3(0.001, 0.001, 0.001) }
            })
            .collect();
        if first {
            near.splice(0..0, far.iter().copied());
        } else {
            near.extend(far);
        }
        let tree =
            Bvh::build(near.len(), |i| near[i as usize], 8, |_| false, |i| i.next().unwrap_or(0));
        let mut count = 0;
        for _ in 0..2_000 {
            let (a, b) =
                (vec3(rng.f64(), rng.f64(), -0.1) * 0.3, vec3(rng.f64(), rng.f64(), 1.1) * 0.3);
            tree.walk(
                &Ray { origin: a, dir: (b - a).normalized(), t_max: 5.0, time: 0.0 },
                |_, t| {
                    count += 1;
                    Some(t)
                },
            );
        }
        count
    }
    #[test]
    fn what_is_far_away_costs_what_is_near_nothing() {
        let alone = met(&[], false);
        let one = |x: f64, size: f64| Aabb {
            min: vec3(x, -size, -size),
            max: vec3(x + 0.1 * size, size, size),
        };
        let planet = [one(2e6, 6e6)];
        // A planet of many pieces, so that things may be rounded around one of those.
        let pieces: Vec<Aabb> = (0..60_000)
            .map(|i| {
                let p = vec3(2e6, (i % 245) as f64 * 2e4 - 2.4e6, (i / 245) as f64 * 2e4 - 2.4e6);
                Aabb { min: p, max: p + vec3(2e4, 2e4, 2e4) }
            })
            .collect();
        for (name, far) in [("one piece", &planet[..]), ("many", &pieces)] {
            for first in [false, true] {
                let with = met(far, first);
                println!("{name}: {alone} alone, {with} with it");
                assert!(
                    (with as f64) < 1.1 * alone as f64,
                    "{name}: {with} boxes met, {alone} without it"
                );
            }
        }
    }
}
