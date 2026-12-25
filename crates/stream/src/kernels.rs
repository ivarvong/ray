//! Glass, metal, matte surfaces and shaders, eight at a time: the formulas of
//! `look::material`, in its local frame, where z points to the side the eye is on.
//! `W` is how many wavelengths a path still carries: four, or the hero alone.

use crate::lanes::*;
use look::material::{Conductor, Dielectric, Diffuse};
use look::paint::{share, Painted, Pattern, Place, Under};
use look::worn::{between, mirrors, rough, Amount, Stuff, Worn};
use shader::{
    material::{Custom, Home, Places, Ready, Way},
    run::Row,
};
use spectra::{Hit, Material, Vec3, Wavelengths};
use std::f32::consts::PI;
use std::sync::Arc;

pub enum Kernel<'a> {
    Glass {
        index: Curve,
    },
    Metal {
        n: Curve,
        k: Curve,
        alpha: f32,
        loss: Loss,
        multi: Curve,
    },
    Matte {
        color: Curve,
    },
    /// Matte in a colour that each place has its own of.
    Painted(&'a dyn Pattern),
    /// Metal as rough as a pattern says; `losses` and `tints` by grade.
    Worn {
        n: Curve,
        k: Curve,
        amount: &'a dyn Amount,
        losses: Vec<Loss>,
        tints: Vec<Curve>,
    },
    /// Each object's own part of it is its `Home`.
    Shader(&'a Ready),
}
/// What a surface has of its own at eight places, worked out once for all that is asked there.
pub enum There {
    Even,
    Painted([F32; 4]),
    Worn {
        alpha: F32,
        /** the grade below */
        grade: [usize; LANES],
        /** how far it is to the next */
        x: F32,
    },
    Shader {
        places: Places,
        /** four wavelengths, or one four times */
        nm: [Row; 4],
    },
}
impl There {
    /// The way each place faces: a shader may have tilted it.
    pub fn facing(&self, ns: impl Fn(usize) -> Vec3) -> V3 {
        match self {
            There::Shader { places, .. } => V3::of(|i| places.ns[i]),
            _ => V3::of(ns),
        }
    }
}
pub type Matter<'a> = [&'a dyn Material; LANES];
fn row(v: F32) -> Row {
    Row(v.store().0.map(f32::to_bits))
}
fn wide(r: Row) -> F32 {
    F32::load(&trace::wide::A32(r.0.map(f32::from_bits)))
}
fn way(v: V3) -> Way {
    [row(v.x), row(v.y), row(v.z)]
}
fn waves(l: &[Wavelengths; LANES]) -> [Row; 4] {
    std::array::from_fn(|j| Row(std::array::from_fn(|i| (l[i].0[j] as f32).to_bits())))
}
/// Lanes that nobody reads may hold anything.
fn home<'a>(m: &'a dyn Material) -> &'a Home {
    m.as_any().and_then(|m| m.downcast_ref::<Custom>()).map_or(&Home::WORLD, |c| &c.home)
}
/// The same for two that a kernel can do together.
pub fn key(m: &Arc<dyn Material>) -> *const () {
    let any = m.as_any();
    any.and_then(|a| a.downcast_ref::<Custom>())
        .map(|c| c.ready.key())
        .or_else(|| {
            any.and_then(|a| a.downcast_ref::<Painted>())
                .filter(|p| matches!(p.under, Under::Matte))
                .and_then(|p| p.paint.pattern.key())
        })
        .unwrap_or(Arc::as_ptr(m).cast())
}

/// Directions drawn: f·cos/pdf, the density (below zero for a mirror's), and
/// whether the way depended on the wavelength.
pub struct Drawn<const W: usize> {
    pub i: V3,
    pub weight: [F32; W],
    pub pdf: F32,
    pub split: M32,
    pub ok: M32,
}

impl<'a> Kernel<'a> {
    /// `None` for what only the scalar code knows.
    pub fn of(m: &'a dyn Material) -> Option<Kernel<'a>> {
        let any = m.as_any()?;
        if let Some(g) = any.downcast_ref::<Dielectric>() {
            return (m.is_delta() && !g.absorbs())
                .then(|| Kernel::Glass { index: Curve::of(g.index()) });
        }
        if let Some(c) = any.downcast_ref::<Conductor>() {
            let r = c.rough()?;
            return Some(Kernel::Metal {
                n: Curve::of(&*c.index().n),
                k: Curve::of(&*c.index().k),
                alpha: r.ggx.alpha as f32,
                loss: Loss::of(r.loss),
                multi: Curve::of(r.multi),
            });
        }
        if let Some(c) = any.downcast_ref::<Custom>() {
            return Some(Kernel::Shader(&c.ready));
        }
        if let Some(p) = any.downcast_ref::<Painted>() {
            return matches!(p.under, Under::Matte).then_some(Kernel::Painted(&*p.paint.pattern));
        }
        if let Some(w) = any.downcast_ref::<Worn>() {
            let Stuff::Metal { index, tints } = &*w.body else { return None };
            return Some(Kernel::Worn {
                n: Curve::of(&*index.n),
                k: Curve::of(&*index.k),
                amount: &*w.rub.amount,
                losses: mirrors().iter().map(Loss::of).collect(),
                tints: tints.iter().map(|t| Curve::of(t)).collect(),
            });
        }
        any.downcast_ref::<Diffuse>()
            .map(|d| Kernel::Matte { color: Curve::new(|nm| d.reflectance.at(nm)) })
    }
    pub fn is_delta(&self) -> bool {
        match self {
            Kernel::Glass { .. } => true,
            Kernel::Shader(r) => !r.scatters(),
            _ => false,
        }
    }
    /// What the surface is at eight places, for the lanes in `on`; `of` are their own materials.
    pub fn there(
        &self,
        of: &Matter,
        hits: [&Hit; LANES],
        l: impl Fn() -> [Wavelengths; LANES],
        on: u32,
    ) -> There {
        match self {
            Kernel::Shader(r) => {
                There::Shader { places: r.places(&of.map(home), &hits, on), nm: waves(&l()) }
            }
            Kernel::Painted(pattern) => {
                let at: [Place; LANES] = std::array::from_fn(|i| {
                    of[i]
                        .as_any()
                        .and_then(|m| m.downcast_ref::<Painted>())
                        .expect("painted")
                        .paint
                        .place(hits[i])
                });
                let v = pattern.colors(&at, &l(), on).map(share);
                There::Painted(std::array::from_fn(|j| F32::of(|i| v[i].0[j] as f32)))
            }
            Kernel::Worn { amount, .. } => {
                let at: [Place; LANES] = std::array::from_fn(|i| {
                    of[i]
                        .as_any()
                        .and_then(|m| m.downcast_ref::<Worn>())
                        .expect("worn")
                        .place(hits[i])
                });
                let alpha = amount.amounts(&at, on).map(rough);
                let grade = alpha.map(between);
                There::Worn {
                    alpha: F32::of(|i| alpha[i] as f32),
                    grade: grade.map(|g| g.0),
                    x: F32::of(|i| grade[i].1 as f32),
                }
            }
            _ => There::Even,
        }
    }

    /// f·cos and density towards `i`, for `i.z` > 0.
    #[inline(always)]
    pub fn eval<const W: usize>(
        &self,
        at: &There,
        o: V3,
        i: V3,
        l: &[Waves; W],
        on: M32,
    ) -> ([F32; W], F32) {
        match (self, at) {
            (Kernel::Shader(r), There::Shader { places, nm }) => {
                let (f, density) = r.evals(places, nm, &way(o), &way(i), on.bits());
                (std::array::from_fn(|j| wide(f[j])), wide(density))
            }
            (Kernel::Matte { color }, _) => {
                let c = i.z * all(1.0 / PI);
                (l.each_ref().map(|l| color.at(l) * c), c)
            }
            (Kernel::Painted(_), There::Painted(color)) => {
                let c = i.z * all(1.0 / PI);
                (std::array::from_fn(|j| color[j] * c), c)
            }
            (Kernel::Metal { n, k, alpha, loss, multi }, _) => {
                let mean = if loss.mean > 1e-12 { 1.0 / (PI * loss.mean) } else { 0.0 };
                metal(
                    Ggx(all(*alpha)),
                    (o, i),
                    l,
                    |l| (n.at(l), k.at(l), multi.at(l)),
                    |mu| loss.at(mu),
                    all(mean),
                )
            }
            (Kernel::Worn { n, k, losses, tints, .. }, There::Worn { alpha, grade, x }) => {
                let mean = blend(*x, |up| F32::of(|i| losses[grade[i] + up].mean));
                let share = all(1e-12).lt(mean).pick(all(1.0) / (all(PI) * mean), all(0.0));
                metal(
                    Ggx(*alpha),
                    (o, i),
                    l,
                    |l| (n.at(l), k.at(l), blend(*x, |up| l.read(|i| &tints[grade[i] + up]))),
                    |mu| worn(losses, grade, *x, mu),
                    share,
                )
            }
            _ => ([all(0.0); W], all(0.0)),
        }
    }

    #[inline(always)]
    pub fn draw<const W: usize>(
        &self,
        at: &There,
        o: V3,
        outside: M32,
        l: &[Waves; W],
        dice: &mut Dice,
        on: M32,
    ) -> Drawn<W> {
        let (zero, one) = (all(0.0), all(1.0));
        let never = zero.lt(zero);
        match self {
            Kernel::Shader(r) => {
                let ([a, b], [c, d]) = (dice.pair(), dice.pair());
                let nothing = Drawn {
                    i: v3(zero, zero, one),
                    weight: [zero; W],
                    pdf: one,
                    split: never,
                    ok: never,
                };
                let There::Shader { places, .. } = at else { return nothing };
                let i = match r.draws(places, &way(o), &[a, b, c, d].map(row), on.bits()) {
                    Some(d) => {
                        let [x, y, z] = d.map(wide);
                        v3(x, y, z)
                    }
                    None => cosine([a, b]),
                };
                let ok = on & M32::from_bits(places.good) & zero.lt(i.z);
                if !ok.any() {
                    return nothing;
                }
                let i = V3::pick(ok, i, v3(zero, zero, one)).normalized();
                let (f, pdf) = self.eval(at, o, i, l, ok);
                let ok = ok & zero.lt(pdf);
                let k = one / ok.pick(pdf, one);
                Drawn {
                    i,
                    weight: f.map(|f| ok.pick(f * k, zero)),
                    pdf: ok.pick(pdf, one),
                    split: never,
                    ok,
                }
            }
            Kernel::Matte { color } => {
                let i = cosine(dice.pair());
                Drawn {
                    i,
                    weight: l.each_ref().map(|l| color.at(l)),
                    pdf: i.z * all(1.0 / PI),
                    split: never,
                    ok: zero.lt(i.z),
                }
            }
            Kernel::Painted(_) => {
                let i = cosine(dice.pair());
                let color = match at {
                    There::Painted(c) => *c,
                    _ => [zero; 4],
                };
                Drawn {
                    i,
                    weight: std::array::from_fn(|j| color[j]),
                    pdf: i.z * all(1.0 / PI),
                    split: never,
                    ok: zero.lt(i.z),
                }
            }
            Kernel::Metal { .. } | Kernel::Worn { .. } => {
                let (alpha, loss) = match (self, at) {
                    (Kernel::Metal { alpha, loss, .. }, _) => (all(*alpha), loss.at(o.z)),
                    (Kernel::Worn { losses, .. }, There::Worn { alpha, grade, x }) => {
                        (*alpha, worn(losses, grade, *x, o.z))
                    }
                    _ => (one, one),
                };
                let spread = dice.one().lt(loss);
                let u = dice.pair();
                let mirror = reflect(o, Ggx(alpha).draw(o, u));
                let i = if spread.any() { V3::pick(spread, cosine(u), mirror) } else { mirror };
                let (f, pdf) = self.eval(at, o, i, l, on);
                let k = one / pdf;
                Drawn {
                    i,
                    weight: f.map(|f| f * k),
                    pdf,
                    split: never,
                    ok: zero.lt(i.z) & zero.lt(pdf),
                }
            }
            Kernel::Glass { index } => {
                let eta = l.each_ref().map(|l| {
                    let n = index.at(l);
                    outside.pick(n, one / n)
                });
                let r = eta.map(|e| fresnel(o.z, e));
                let mean = if W == 1 {
                    r[0]
                } else {
                    r.iter().fold(zero, |s, r| s + *r) * all(1.0 / W as f32)
                };
                let back = dice.one().lt(mean);
                let e = eta[0];
                let through = {
                    let c2t = one - (one - o.z * o.z) / (e * e);
                    (v3(zero, zero, o.z / e - c2t.max(zero).sqrt()) - o * (one / e), zero.lt(c2t))
                };
                let k = (one - r[0]) / ((one - mean) * e * e);
                let i = V3::pick(back, v3(-o.x, -o.y, o.z), through.0.normalized());
                Drawn {
                    i,
                    weight: r.map(|r| back.pick(r / mean, k)),
                    pdf: all(-1.0),
                    split: !back,
                    ok: back.or(through.1),
                }
            }
        }
    }
}

/// Light that a shader gives off itself, towards `outs`.
pub fn glow(
    r: &Ready,
    of: &Matter,
    hits: [&Hit; LANES],
    outs: &[Vec3; LANES],
    l: &[Wavelengths; LANES],
    on: u32,
) -> [[f32; LANES]; 4] {
    r.glows_at(&of.map(home), &hits, outs, &waves(l), on).map(|v| v.0.map(f32::from_bits))
}

#[inline(always)]
fn blend(x: F32, f: impl Fn(usize) -> F32) -> F32 {
    f(0) * (all(1.0) - x) + f(1) * x
}
#[inline(always)]
fn worn(losses: &[Loss], grade: &[usize; LANES], x: F32, mu: F32) -> F32 {
    blend(x, |up| Loss::read(|i| &losses[grade[i] + up], mu))
}

/// Rough metal: its index and the tint of light that bounced more than once,
/// by wavelength; what a mirror this rough loses, by slant; and one over π times
/// the mean of that, or 0 where hardly any is lost.
#[inline(always)]
fn metal<const W: usize>(
    g: Ggx,
    (o, i): (V3, V3),
    l: &[Waves; W],
    index: impl Fn(&Waves) -> (F32, F32, F32),
    loss: impl Fn(F32) -> F32,
    mean: F32,
) -> ([F32; W], F32) {
    let m = (o + i).normalized();
    let om = o.dot(m);
    let q = loss(o.z);
    let (d, quarter) = (g.d(m), all(0.25) / o.z);
    let (lo, li) = (g.lambda(o), g.lambda(i));
    let one = all(1.0);
    let single = d * quarter / (one + lo + li);
    let again = q * loss(i.z) * i.z * mean;
    let f = l.each_ref().map(|l| {
        let (n, k, tint) = index(l);
        fresnel_metal(om, n, k) * single + tint * again
    });
    // visible(o, m) / (4 o·m), with o·m cancelled.
    let seen = all(0.0).lt(m.z).pick(d * quarter / (one + lo), all(0.0));
    (f, (one - q) * seen + q * i.z * all(1.0 / PI))
}

#[inline(always)]
fn reflect(w: V3, m: V3) -> V3 {
    m * (all(2.0) * w.dot(m)) - w
}

#[inline(always)]
fn cosine([u, v]: [F32; 2]) -> V3 {
    let r = u.sqrt();
    let (s, c) = turn(v);
    v3(r * c, r * s, (all(1.0) - u).max(all(0.0)).sqrt())
}

/// GGX facets of this width.
#[derive(Clone, Copy)]
struct Ggx(F32);
impl Ggx {
    #[inline(always)]
    fn d(self, m: V3) -> F32 {
        let a2 = self.0 * self.0;
        let t = (m.x * m.x + m.y * m.y) / a2 + m.z * m.z;
        all(1.0) / (all(PI) * a2 * t * t)
    }
    #[inline(always)]
    fn lambda(self, w: V3) -> F32 {
        let tan2 = (w.x * w.x + w.y * w.y) / (w.z * w.z);
        let x = self.0 * self.0 * tan2;
        // (√(1+x) − 1)/2 without losing digits when x is small.
        all(0.5) * x / ((all(1.0) + x).sqrt() + all(1.0))
    }
    /// Visible normals by spherical caps.
    #[inline(always)]
    fn draw(self, o: V3, [u, v]: [F32; 2]) -> V3 {
        let (a, one) = (self.0, all(1.0));
        let s = v3(a * o.x, a * o.y, o.z).normalized();
        let (sin, cos) = turn(u);
        let z = (one - v) * (one + s.z) - s.z;
        let r = (one - z * z).max(all(0.0)).sqrt();
        let h = v3(r * cos, r * sin, z) + s;
        v3(a * h.x, a * h.y, h.z.max(all(1e-12))).normalized()
    }
}

/// Reflectance of clear glass; `eta` is far over near.
#[inline(always)]
fn fresnel(c: F32, eta: F32) -> F32 {
    let (zero, one) = (all(0.0), all(1.0));
    let c = c.max(zero).min(one);
    let c2t = one - (one - c * c) / (eta * eta);
    let ct = c2t.max(zero).sqrt();
    let s = (c - eta * ct) / (c + eta * ct);
    let p = (eta * c - ct) / (eta * c + ct);
    zero.lt(c2t).pick(all(0.5) * (s * s + p * p), one)
}

#[inline(always)]
fn fresnel_metal(c: F32, n: F32, k: F32) -> F32 {
    let (zero, one, two) = (all(0.0), all(1.0), all(2.0));
    let c = c.max(zero).min(one);
    let (c2, s2) = (c * c, one - c * c);
    let t = n * n - k * k - s2;
    let nk = two * n * k;
    let a2b2 = (t * t + nk * nk).sqrt();
    let a = (all(0.5) * (a2b2 + t)).max(zero).sqrt();
    let ac = two * a * c;
    let rs = (a2b2 + c2 - ac) / (a2b2 + c2 + ac);
    let q = c2 * a2b2 + s2 * s2;
    let r = ac * s2;
    all(0.5) * rs * (one + (q - r) / (q + r))
}
