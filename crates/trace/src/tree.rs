//! One hierarchy over the whole scene. Meshes that stand still are put in place
//! once, triangle by triangle, so that a ray walks one tree instead of one for
//! every box it happens to cross. Meshes that move, or stand in many places,
//! take part as branches of their own hierarchy. Other shapes are leaves.
//! What the nearest surface is like is worked out only once it is known.

use crate::bvh::{Bvh, Part};
use crate::instance::{Affine, Instance, Motion};
use crate::mesh::{around, Beam, Block, Mesh, Spot};
use crate::shapes::{Disk, Plane, Quad, Sphere};
use crate::wide::LANES;
use spectra::{Aabb, Hit, Ray, Shape, Vec3};
use std::collections::HashMap;
use std::sync::Arc;

/// Triangles that may be copied into place for meshes used more than once.
const COPIES: usize = 1 << 18;
/// Branches that a moving mesh is held by, and all of them together: a forest
/// of a hundred thousand twigs holds each by a few.
const BRANCHES: usize = 128;
const HELD: usize = 1 << 20;

enum Thing {
    Sphere(Sphere),
    Plane(Plane),
    Disk(Disk),
    Quad(Quad),
    Mesh { mesh: Mesh, motion: Option<Motion> },
    Other(Arc<dyn Shape>),
}

/// A leaf that is not a block of triangles.
#[derive(Clone, Copy)]
struct Piece {
    object: u32,
    part: Option<Part>,
}

/// A triangle in place: which object it belongs to, and its number there.
#[derive(Clone, Copy)]
struct Owner {
    object: u32,
    tri: u32,
}

pub struct Tree {
    things: Vec<Thing>,
    bvh: Bvh,
    blocks: Vec<Block>,
    owners: Vec<Owner>,
    pieces: Vec<Piece>,
    /// Objects without bounds, tested against every ray.
    endless: Vec<u32>,
}

/// The nearest thing so far, in as few words as will do.
#[derive(Clone, Copy)]
enum Found {
    Nothing,
    Still(Spot),
    Moving(u32, Spot),
    Thing(u32, f64),
    Done(u32, Hit),
}

/// The ray as the last moving mesh saw it. Its branches are often met in turn,
/// and working out where it is costs more than testing one.
struct Seen {
    object: u32,
    place: Affine,
    ray: Ray,
    len: f64,
}
impl Seen {
    #[inline]
    fn of<'a>(
        last: &'a mut Option<Seen>,
        object: u32,
        motion: &Option<Motion>,
        ray: &Ray,
    ) -> &'a Seen {
        if last.as_ref().is_none_or(|s| s.object != object) {
            let place = motion.as_ref().map_or(Affine::IDENTITY, |m| m.at(ray.time));
            let (local, len) = place.local(ray);
            *last = Some(Seen { object, place, ray: local, len });
        }
        match last {
            Some(s) => s,
            None => unreachable!(),
        }
    }
}

impl Thing {
    fn of(shape: &Arc<dyn Shape>) -> Thing {
        let Some(any) = shape.as_any() else { return Thing::Other(shape.clone()) };
        if let Some(&s) = any.downcast_ref() {
            return Thing::Sphere(s);
        }
        if let Some(&s) = any.downcast_ref() {
            return Thing::Plane(s);
        }
        if let Some(&s) = any.downcast_ref() {
            return Thing::Disk(s);
        }
        if let Some(&s) = any.downcast_ref() {
            return Thing::Quad(s);
        }
        if let Some(m) = any.downcast_ref::<Mesh>() {
            return Thing::Mesh { mesh: m.clone(), motion: None };
        }
        if let Some(i) = any.downcast_ref::<Instance>() {
            if let Some(m) = i.shape.as_any().and_then(|s| s.downcast_ref::<Mesh>()) {
                return Thing::Mesh { mesh: m.clone(), motion: Some(i.motion.clone()) };
            }
        }
        Thing::Other(shape.clone())
    }
}

impl Tree {
    pub fn new<'a>(shapes: impl Iterator<Item = &'a Arc<dyn Shape>>) -> Tree {
        Tree::without(shapes, |_| false)
    }

    /// Rays go through those with the numbers that `open` says.
    pub fn without<'a>(
        shapes: impl Iterator<Item = &'a Arc<dyn Shape>>,
        open: impl Fn(usize) -> bool,
    ) -> Tree {
        let shapes: Vec<_> = shapes.collect();
        let things: Vec<Thing> = shapes.iter().map(|s| Thing::of(s)).collect();
        // How many things each mesh is.
        let mut uses: HashMap<*const (), usize> = HashMap::new();
        for t in &things {
            if let Thing::Mesh { mesh, .. } = t {
                *uses.entry(mesh.key()).or_default() += 1;
            }
        }
        let branches = (HELD / uses.values().sum::<usize>().max(1)).clamp(1, BRANCHES);
        let mut owners = Vec::new();
        let (mut pieces, mut alone, mut endless) = (Vec::new(), Vec::new(), Vec::new());
        let mut copied = 0;
        for (object, (thing, shape)) in things.iter().zip(&shapes).enumerate() {
            if open(object) {
                continue;
            }
            let object = object as u32;
            let Some(bounds) = shape.bounds() else {
                endless.push(object);
                continue;
            };
            let Thing::Mesh { mesh, motion } = thing else {
                pieces.push(Piece { object, part: None });
                alone.push(bounds);
                continue;
            };
            let once = uses[&mesh.key()] == 1;
            match !matches!(motion, Some(Motion::Keys { .. })) {
                true if once || copied + mesh.len() <= COPIES => {
                    if !once {
                        copied += mesh.len();
                    }
                    owners.extend((0..mesh.len() as u32).map(|tri| Owner { object, tri }));
                }
                _ => {
                    let sweep = |b: Aabb| {
                        shape
                            .as_any()
                            .and_then(|s| s.downcast_ref::<Instance>())
                            .map_or(b, |i| i.sweep(b))
                    };
                    for (part, b) in mesh.own().bvh.parts(branches) {
                        pieces.push(Piece { object, part: Some(part) });
                        alone.push(sweep(b));
                    }
                }
            }
        }
        let mut tree =
            Tree { things, bvh: Bvh::EMPTY, blocks: Vec::new(), owners, pieces, endless };
        let triangles = tree.owners.len();
        let mut blocks = Vec::with_capacity(triangles.div_ceil(6));
        let corners = |i: u32| tree.corners(i);
        // A leaf's number says what it is in its last bit.
        let bvh = Bvh::build(
            triangles + alone.len(),
            |i| {
                if (i as usize) < triangles {
                    around(&corners(i))
                } else {
                    alone[i as usize - triangles]
                }
            },
            LANES,
            |i| i as usize >= triangles,
            |leaf| {
                let mut leaf = leaf.peekable();
                match leaf.peek() {
                    Some(&i) if i as usize >= triangles => (i - triangles as u32) << 1 | 1,
                    _ => {
                        blocks.push(Block::new(leaf, corners));
                        (blocks.len() as u32 - 1) << 1
                    }
                }
            },
        );
        blocks.shrink_to_fit();
        (tree.bvh, tree.blocks) = (bvh, blocks);
        tree
    }

    /// A triangle that stands still, where it stands.
    #[inline(always)]
    fn corners(&self, tri: u32) -> [Vec3; 3] {
        let Owner { object, tri } = self.owners[tri as usize];
        match &self.things[object as usize] {
            Thing::Mesh { mesh, motion: Some(Motion::Still(m)) } => {
                mesh.corners(tri).map(|p| m.point(p))
            }
            Thing::Mesh { mesh, .. } => mesh.corners(tri),
            _ => unreachable!("only meshes own triangles"),
        }
    }

    pub fn hit(&self, ray: &Ray) -> Option<(Hit, u32)> {
        let (mut found, mut seen) = (Found::Nothing, None);
        let mut near = *ray;
        for &object in &self.endless {
            if let Some(t) = self.meet(object, None, &near, near.t_max, &mut found, &mut seen) {
                near.t_max = t;
            }
        }
        let beam = Beam::of(ray);
        self.bvh.walk(&near, |leaf, t_max| {
            let i = (leaf >> 1) as usize;
            if leaf & 1 == 0 {
                let Some(s) = self.blocks[i].nearest(ray, &beam, t_max, |t| self.corners(t)) else {
                    return Some(t_max);
                };
                found = Found::Still(s);
                return Some(s.t);
            }
            let p = self.pieces[i];
            Some(self.meet(p.object, p.part, ray, t_max, &mut found, &mut seen).unwrap_or(t_max))
        });
        Some(match found {
            Found::Nothing => return None,
            Found::Done(object, hit) => (hit, object),
            Found::Still(s) => {
                let Owner { object, tri } = self.owners[s.tri as usize];
                let Thing::Mesh { mesh, motion } = &self.things[object as usize] else {
                    return None;
                };
                let h = mesh.surface(Spot { tri, ..s }, ray.time);
                (
                    match motion {
                        Some(Motion::Still(m)) => m.world(h, s.t),
                        _ => h,
                    },
                    object,
                )
            }
            Found::Moving(object, s) => {
                let Thing::Mesh { mesh, motion } = &self.things[object as usize] else {
                    return None;
                };
                (
                    Seen::of(&mut seen, object, motion, ray)
                        .place
                        .world(mesh.surface(s, ray.time), s.t),
                    object,
                )
            }
            Found::Thing(object, t) => (
                match &self.things[object as usize] {
                    Thing::Sphere(s) => s.surface(ray, t),
                    Thing::Plane(s) => s.surface(ray, t),
                    Thing::Disk(s) => s.surface(ray, t),
                    Thing::Quad(s) => s.surface(ray, t),
                    Thing::Mesh { .. } | Thing::Other(_) => return None,
                },
                object,
            ),
        })
    }

    /// Tests one object or branch, notes a hit before `t_max` and returns its distance.
    #[inline]
    fn meet(
        &self,
        object: u32,
        part: Option<Part>,
        ray: &Ray,
        t_max: f64,
        found: &mut Found,
        seen: &mut Option<Seen>,
    ) -> Option<f64> {
        let t = match &self.things[object as usize] {
            Thing::Sphere(s) => s.distance(ray, t_max)?,
            Thing::Plane(s) => s.distance(ray, t_max)?,
            Thing::Disk(s) => s.distance(ray, t_max)?,
            Thing::Quad(s) => s.distance(ray, t_max)?,
            Thing::Mesh { mesh, motion } => {
                let s = Seen::of(seen, object, motion, ray);
                let spot = mesh.nearest(part?, &s.ray, t_max * s.len)?;
                let t = spot.t / s.len;
                *found = Found::Moving(object, Spot { t, ..spot });
                return Some(t);
            }
            Thing::Other(s) => {
                let h = s.hit(&Ray { t_max, ..*ray })?;
                *found = Found::Done(object, h);
                return Some(h.t);
            }
        };
        *found = Found::Thing(object, t);
        Some(t)
    }

    pub fn occluded(&self, ray: &Ray) -> bool {
        let mut seen = None;
        if self.endless.iter().any(|&i| self.blocked(i, None, ray, &mut seen)) {
            return true;
        }
        let beam = Beam::of(ray);
        let mut any = false;
        self.bvh.walk(ray, |leaf, t_max| {
            let i = (leaf >> 1) as usize;
            any = if leaf & 1 == 0 {
                self.blocks[i].any(ray, &beam, t_max, |t| self.corners(t))
            } else {
                self.blocked(self.pieces[i].object, self.pieces[i].part, ray, &mut seen)
            };
            (!any).then_some(t_max)
        });
        any
    }

    #[inline]
    fn blocked(&self, object: u32, part: Option<Part>, ray: &Ray, seen: &mut Option<Seen>) -> bool {
        match &self.things[object as usize] {
            Thing::Sphere(s) => s.distance(ray, ray.t_max).is_some(),
            Thing::Plane(s) => s.distance(ray, ray.t_max).is_some(),
            Thing::Disk(s) => s.distance(ray, ray.t_max).is_some(),
            Thing::Quad(s) => s.distance(ray, ray.t_max).is_some(),
            Thing::Mesh { mesh, motion } => {
                let s = Seen::of(seen, object, motion, ray);
                part.is_some_and(|p| mesh.blocks_part(p, &s.ray, s.ray.t_max))
            }
            Thing::Other(s) => s.occludes(ray),
        }
    }
}
