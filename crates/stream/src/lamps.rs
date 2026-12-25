//! Aiming at lamps, as `World::sample_light` does.

use crate::lanes::*;
use spectra::Vec3;
use trace::basic::Glow;
use trace::{Disk, Quad, World};

/// A flat lamp: points are `corner + a·u + b·v`, with a and b even over the
/// unit square, or over the unit disk for a round one.
struct Flat {
    corner: Vec3,
    u: Vec3,
    v: Vec3,
    n: Vec3,
    area: f64,
    round: bool,
}

struct Lamp {
    object: u32,
    center: Vec3,
    radius2: f32,
    brightness: f32,
    flat: Flat,
    light: Curve,
    two_sided: bool,
}

/// Every lamp of a world, if all are kinds known here.
pub struct Lamps(Vec<Lamp>);

pub struct Aim {
    pub lamp: [u32; LANES],
    pub dir: V3,
    pub pdf: F32,
    pub ok: M32,
    index: [usize; LANES],
    place: [[f32; LANES]; 2],
}

impl Lamp {
    /// A share each: brightness times the solid angle of a ball around it.
    #[inline(always)]
    fn weight(&self, p: &[Vec3; LANES]) -> F32 {
        ball(self.center, self.radius2, self.brightness, p)
    }
}

#[inline(always)]
pub fn ball(center: Vec3, radius2: f32, brightness: f32, p: &[Vec3; LANES]) -> F32 {
    let d = V3::of(|i| center - p[i]);
    all(brightness * radius2) / d.dot(d).max(all(radius2))
}

/// One of `n` by weight, for each lane, and the chance it had.
#[inline(always)]
pub fn choose(n: usize, weight: impl Fn(usize) -> F32, u: F32) -> ([usize; LANES], F32) {
    let zero = all(0.0);
    let mut total = zero;
    let mut upto = [zero; 32];
    let few = n <= upto.len();
    let mut more = Vec::new();
    for k in 0..n {
        total = total + weight(k);
        if few {
            upto[k] = total
        } else {
            more.push(total)
        }
    }
    let upto = if few { &upto[..n] } else { &more[..] };
    let pick = u * total;
    let past = upto
        .iter()
        .fold(U32::splat(0), |n, u| n + (all(1.0) - pick.lt(*u).pick(all(1.0), zero)).whole());
    let index = past.store().0.map(|k| (k as usize).min(n - 1));
    let at = |k: usize, i: usize| upto[k].store().0[i];
    let chance = (F32::of(|i| at(index[i], i))
        - F32::of(|i| if index[i] == 0 { 0.0 } else { at(index[i] - 1, i) }))
        / total;
    (index, chance)
}

/// Points on lamps, for light to leave from.
pub struct Begun {
    pub lamp: [usize; LANES],
    pub p: [Vec3; LANES],
    /** chance of the lamp, over its area */
    pub pdf: F32,
}

impl Lamps {
    pub fn object(&self, k: usize) -> u32 {
        self.0[k].object
    }
    pub fn plane(&self, k: usize) -> Vec3 {
        self.0[k].flat.n
    }

    /// As `World::start_light` picks them.
    #[inline(always)]
    pub fn begin(&self, dice: &mut Dice) -> Begun {
        let (index, chance) =
            choose(self.0.len(), |k| all(self.0[k].brightness * self.0[k].radius2), dice.one());
        let lamp = |i: usize| &self.0[index[i]].flat;
        let [a, b] = dice.pair();
        let (r, (sin, cos)) = (a.sqrt(), turn(b));
        let round = all(0.5).lt(F32::of(|i| if lamp(i).round { 1.0 } else { 0.0 }));
        let (a, b) = (round.pick(r * cos, a).store().0, round.pick(r * sin, b).store().0);
        Begun {
            lamp: index,
            p: std::array::from_fn(|i| {
                lamp(i).corner + lamp(i).u * a[i] as f64 + lamp(i).v * b[i] as f64
            }),
            pdf: chance / F32::of(|i| lamp(i).area as f32),
        }
    }
    /// What lamps send towards `dir`, whose cosines with their planes are `cos`.
    #[inline(always)]
    pub fn sends(&self, lamp: &[usize; LANES], cos: F32) -> M32 {
        all(0.0)
            .lt(cos)
            .or(all(0.5).lt(F32::of(|i| if self.0[lamp[i]].two_sided { 1.0 } else { 0.0 })))
    }
    #[inline(always)]
    pub fn color(&self, lamp: &[usize; LANES], l: &Waves) -> F32 {
        l.read(|i| &self.0[lamp[i]].light)
    }
    /// `World::light_pdf` at `p`, for points `d2` = distance² away.
    #[inline(always)]
    pub fn density(&self, lamp: &[usize; LANES], p: &[Vec3; LANES], d2: F32, cos: F32) -> F32 {
        let mut total = all(0.0);
        let mut mine = all(0.0);
        for (k, l) in self.0.iter().enumerate() {
            let w = l.weight(p);
            total = total + w;
            mine = mine + F32::of(|i| if lamp[i] == k { 1.0 } else { 0.0 }) * w;
        }
        mine / total * d2 / (cos.abs() * F32::of(|i| self.0[lamp[i]].flat.area as f32))
    }

    pub fn of(world: &World) -> Option<Lamps> {
        // Many are picked by `trace::pick`, one path at a time.
        if world.lights().len() > trace::pick::FEW {
            return None;
        }
        world
            .lights()
            .iter()
            .map(|l| {
                let o = &world.objects[l.object as usize];
                let glow = o.material.as_any()?.downcast_ref::<Glow>()?;
                let shape = o.shape.as_any()?;
                let flat = if let Some(q) = shape.downcast_ref::<Quad>() {
                    let (corner, u, v, n, area) = q.frame();
                    Flat { corner, u, v, n, area, round: false }
                } else {
                    let d = shape.downcast_ref::<Disk>()?;
                    let (a, b) = d.normal.tangents();
                    Flat {
                        corner: d.center,
                        u: a * d.radius,
                        v: b * d.radius,
                        n: d.normal,
                        area: std::f64::consts::PI * d.radius * d.radius,
                        round: true,
                    }
                };
                Some(Lamp {
                    object: l.object,
                    center: l.center,
                    radius2: l.radius2 as f32,
                    brightness: l.brightness as f32,
                    flat,
                    light: Curve::of(&*glow.radiance),
                    two_sided: glow.two_sided,
                })
            })
            .collect::<Option<Vec<_>>>()
            .map(Lamps)
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    #[inline(always)]
    pub fn aim(&self, p: &[Vec3; LANES], dice: &mut Dice) -> Aim {
        let zero = all(0.0);
        let (index, chance) = choose(self.0.len(), |k| self.0[k].weight(p), dice.one());
        let lamp = |i: usize| &self.0[index[i]];
        let [a, b] = dice.pair();
        let (r, (sin, cos)) = (a.sqrt(), turn(b));
        let round = all(0.5).lt(F32::of(|i| if lamp(i).flat.round { 1.0 } else { 0.0 }));
        let (a, b) = (round.pick(r * cos, a), round.pick(r * sin, b));
        let to = V3::of(|i| lamp(i).flat.corner - p[i])
            + V3::of(|i| lamp(i).flat.u) * a
            + V3::of(|i| lamp(i).flat.v) * b;
        let d2 = to.dot(to);
        let distance = d2.sqrt();
        let dir = to * (all(1.0) / distance);
        let cos = dir.dot(V3::of(|i| lamp(i).flat.n));
        let lit =
            cos.lt(zero).or(all(0.5).lt(F32::of(|i| if lamp(i).two_sided { 1.0 } else { 0.0 })));
        let pdf = chance * d2 / (cos.abs() * F32::of(|i| lamp(i).flat.area as f32));
        Aim {
            lamp: index.map(|i| self.0[i].object),
            dir,
            pdf,
            ok: all(1e-9).lt(cos.abs()) & lit & zero.lt(d2),
            index,
            place: [a.store().0, b.store().0],
        }
    }
    /// The point aimed at.
    pub fn point(&self, aim: &Aim, i: usize) -> Vec3 {
        let f = &self.0[aim.index[i]].flat;
        f.corner + f.u * aim.place[0][i] as f64 + f.v * aim.place[1][i] as f64
    }
    pub fn normal(&self, aim: &Aim, i: usize) -> Vec3 {
        self.0[aim.index[i]].flat.n
    }
    #[inline(always)]
    pub fn light(&self, aim: &Aim, l: &Waves) -> F32 {
        l.read(|i| &self.0[aim.index[i]].light)
    }
}
