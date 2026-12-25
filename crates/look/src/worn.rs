//! Roughness that changes over a surface: bare metal and a clear coat over a
//! colour, each as rough at a place as a pattern says.
//!
//! What a bounce loses to roughness takes thousands of samples to work out, so
//! that is done beforehand at a row of roughnesses, and blended between two.
//! Everything else is exact for the roughness of the place, so no light is
//! made and very little is lost. As with colour, the roughness is a function of
//! the place alone, and a path from either end sees the same surface.

use crate::coat::{Base, Outer, Skin};
use crate::ggx::{mirror_loss, Ggx, Loss};
use crate::interface::Losses;
use crate::material::{eval_above, sample_above, tint, Brushed, Dull, POLISHED};
use crate::math::lerp;
use crate::optics::{ComplexIndex, Table};
use crate::paint::{Eye, Own, Paint, Place};
use spectra::{Hit, Material, Rng, Scatter, SpectralFn, Spectrum, Vec3, Wavelengths};
use std::sync::{Arc, OnceLock};

/// A number for every place on a surface; the same each time it is asked the same.
pub trait Amount: Send + Sync {
    fn amount(&self, at: &Place) -> f64;
    /// As `Pattern::colors` and `Pattern::key`.
    fn amounts(&self, at: &[Place; 8], on: u32) -> [f64; 8] {
        std::array::from_fn(|k| if on >> k & 1 == 1 { self.amount(&at[k]) } else { 0.0 })
    }
    fn key(&self) -> Option<*const ()> {
        None
    }
}

/// How rough one object is, as seen in one frame.
#[derive(Clone)]
pub struct Rub {
    pub amount: Arc<dyn Amount>,
    pub eye: Eye,
    /** `None` if it stands as it was modelled */
    pub own: Option<Own>,
}

/// What coats of every grade lose, for one index. Takes half a second or so of one core.
pub fn coats(index: f64) -> Arc<Vec<Losses>> {
    Arc::new(grades(|g| Losses::new(g, index)))
}

/// How many roughnesses are worked out.
pub const GRADES: usize = 33;
/// The smoothest a pattern can make a surface: a mirror to the eye, but none that
/// has to be followed by other rules.
pub use crate::material::FOCUSES;
pub const SMOOTHEST: f64 = POLISHED;
/// Grades crowd towards smooth, where the loss goes with the square.
pub fn grade(k: usize) -> f64 {
    (k as f64 / (GRADES - 1) as f64).powi(2).max(SMOOTHEST)
}
/// The grade below, and how far it is to the next.
pub fn between(alpha: f64) -> (usize, f64) {
    let x = alpha.clamp(0.0, 1.0).sqrt() * (GRADES - 1) as f64;
    let k = (x as usize).min(GRADES - 2);
    (k, x - k as f64)
}
fn grades<T: Send>(f: impl Fn(Ggx) -> T + Sync) -> Vec<T> {
    spectra::host::map(GRADES, |k| f(Ggx { alpha: grade(k) }))
}

/// What mirrors of every grade lose; the same for all metals.
pub fn mirrors() -> &'static [Loss] {
    static ALL: OnceLock<Vec<Loss>> = OnceLock::new();
    ALL.get_or_init(|| grades(mirror_loss))
}

pub enum Stuff {
    Metal {
        index: ComplexIndex,
        /** of light that bounced more than once, by grade */
        tints: Vec<Table>,
    },
    /// Its base is matte.
    Coat {
        index: f64,
        /** from `coats` */
        losses: Arc<Vec<Losses>>,
        base: Base,
    },
}
impl Stuff {
    /// `index` relative to the medium above the metal.
    pub fn metal(index: ComplexIndex) -> Stuff {
        let tints = mirrors().iter().map(|l| tint(&index, l.mean)).collect();
        Stuff::Metal { index, tints }
    }
}

struct Blend<'a> {
    loss: [&'a Loss; 2],
    tint: [&'a Table; 2],
    x: f64,
}
impl Dull for Blend<'_> {
    fn loss(&self, mu: f64) -> f64 {
        lerp(self.loss[0].at(mu), self.loss[1].at(mu), self.x)
    }
    fn mean(&self) -> f64 {
        lerp(self.loss[0].mean, self.loss[1].mean, self.x)
    }
    fn again(&self, l: &Wavelengths) -> Spectrum {
        let [a, b] = self.tint.map(|t| t.eval(l));
        a * (1.0 - self.x) + b * self.x
    }
}

/// A roughness that all formulas take, whatever a pattern says.
pub fn rough(amount: f64) -> f64 {
    if amount > SMOOTHEST {
        amount.min(1.0)
    } else {
        SMOOTHEST
    }
}

pub struct Worn {
    pub rub: Rub,
    pub body: Arc<Stuff>,
    /// The colour under a coat, if that changes too.
    pub paint: Option<Paint>,
    /// Whether light paths are sent to it. Both ends of a path have to agree, so
    /// it is one answer for all of the surface.
    pub focuses: bool,
}

impl Worn {
    pub fn alpha(&self, hit: &Hit) -> f64 {
        rough(self.rub.amount.amount(&self.place(hit)))
    }
    /// Where its roughness is asked for.
    pub fn place(&self, hit: &Hit) -> Place {
        self.rub.eye.place(&self.rub.own, [0.0; 2], hit)
    }
    fn at<T>(
        &self,
        hit: &Hit,
        l: &Wavelengths,
        metal: impl FnOnce(Brushed<Blend>) -> T,
        coat: impl FnOnce(Skin, Option<Spectrum>) -> T,
    ) -> T {
        let ggx = Ggx { alpha: self.alpha(hit) };
        let (k, x) = between(ggx.alpha);
        match &*self.body {
            Stuff::Metal { index, tints } => {
                let m = mirrors();
                metal(Brushed {
                    index,
                    ggx,
                    dull: Blend { loss: [&m[k], &m[k + 1]], tint: [&tints[k], &tints[k + 1]], x },
                })
            }
            Stuff::Coat { index, losses, base } => coat(
                Skin {
                    index: *index,
                    face: Outer::Rough { ggx, losses: ([&losses[k], &losses[k + 1]], x) },
                    base,
                    depth: None,
                },
                self.paint.as_ref().map(|p| p.reflectance(hit, l)),
            ),
        }
    }
}

impl Material for Worn {
    fn sample(&self, hit: &Hit, wo: Vec3, l: &Wavelengths, rng: &mut Rng) -> Option<Scatter> {
        sample_above(hit, wo, |o| {
            let r = std::cell::RefCell::new(rng);
            self.at(
                hit,
                l,
                |m| m.sample(o, l, &mut r.borrow_mut()),
                |s, c| s.sample_local(o, l, c, &mut r.borrow_mut()),
            )
        })
    }
    fn eval(&self, hit: &Hit, wo: Vec3, wi: Vec3, l: &Wavelengths) -> (Spectrum, f64) {
        eval_above(hit, wo, wi, |o, i| {
            self.at(hit, l, |m| m.eval(o, i, l), |s, c| s.eval_local(o, i, l, c))
        })
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    fn focuses(&self) -> bool {
        self.focuses
    }
}
