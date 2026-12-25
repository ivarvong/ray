//! Colour that changes over a surface: from a picture here, or from any other
//! `Pattern`. Pictures come in by the same door as everyone else's.
//!
//! The colour is a function of the place alone, not of how a path got there. A
//! path from the camera and one from a lamp therefore see the same surface, and
//! light that is counted from both ends still adds up.

use crate::coat::Coated;
use crate::color::Uplift;
use crate::material::{eval_above, sample_above, Diffuse};
use crate::texture::{Edge, Texture};
use spectra::{Hit, Material, Rng, Scatter, Spectrum, Vec3, Wavelengths};
use std::f64::consts::PI;
use std::sync::Arc;

/// Where a pattern is asked for its colour. Lengths are metres in the shape's own
/// space, which moves and stretches with it.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub p: Vec3,
    /// Unit length, outward, as the surface is shaded.
    pub n: Vec3,
    pub uv: [f64; 2],
    /// How fast the uvs change along the surface at least; 0 where that is not known.
    pub uv_per_metre: [f64; 2],
    /// Detail finer than this cannot be seen from here, and flickers if it is
    /// left in: blur over it.
    pub width: f64,
    /// Seconds from the start of the scene.
    pub time: f64,
}

/// A colour for every place on a surface.
pub trait Pattern: Send + Sync {
    /// The share of light that comes back at each of the path's wavelengths. What
    /// is not from 0 to 1 is made so by whoever asks. It must be the same each
    /// time it is asked the same.
    fn color(&self, at: &Place, l: &Wavelengths) -> Spectrum;
    /// `color` for eight places, or those whose bits are set in `on`, where that
    /// is quicker than one by one. The same bits.
    fn colors(&self, at: &[Place; 8], l: &[Wavelengths; 8], on: u32) -> [Spectrum; 8] {
        std::array::from_fn(|k| {
            if on >> k & 1 == 1 {
                self.color(&at[k], &l[k])
            } else {
                Spectrum::ZERO
            }
        })
    }
    /// The same for patterns that can answer for each other in `colors`, if there can be such.
    fn key(&self) -> Option<*const ()> {
        None
    }
}

/// How a picture lies on a shape. Lengths are in the shape's own space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lay {
    /// By the shape's own uvs, once over 0 to 1; `down` if v runs from the top of
    /// the picture.
    Uv { edges: [Edge; 2], down: bool },
    /// Flat, with a corner of the picture at `corner` if there is one, else its
    /// middle at `from`.
    Flat {
        from: Vec3,
        corner: bool,
        right: Vec3,
        up: Vec3,
        /** metres across one picture */
        size: f64,
    },
    /// Straight onto the surface along each of the three axes, blended where it
    /// slants. The middle of a picture is at the origin.
    Around { size: f64 },
}

/// Who looks. Each sample sees the picture blurred over twice its share of a
/// pixel, measured straight from the eye. Twice, because samples fall unevenly and
/// have to overlap to leave no gaps: once leaves two to three times the error. The
/// blur shrinks as samples go up, so in the end none is left. By a detour light
/// goes further, which only makes the true width larger, unless a lens in the
/// scene magnifies.
#[derive(Clone, Copy, Debug)]
pub struct Eye {
    pub at: Vec3,
    /** metres that a pixel spans for each metre away */
    pub pixel: f64,
    pub samples: f64,
}

impl Eye {
    /// Sees every texel.
    pub const SHARP: Eye = Eye { at: spectra::vec3(0.0, 0.0, 0.0), pixel: 0.0, samples: 1.0 };
    fn width(&self, p: Vec3) -> f64 {
        (p - self.at).length() * self.pixel * (2.0 / self.samples.sqrt()).min(1.0)
    }
}

/// A point of the world at a time, in the shape's own space, and the shape's own
/// axes as the world sees them.
pub type Own = Arc<dyn Fn(Vec3, f64) -> (Vec3, [Vec3; 3]) + Send + Sync>;

/// A pattern on one object, as seen in one frame.
#[derive(Clone)]
pub struct Paint {
    pub pattern: Arc<dyn Pattern>,
    pub uv_per_metre: [f64; 2],
    pub eye: Eye,
    /** `None` if it stands as it was modelled */
    pub own: Option<Own>,
}

impl Eye {
    /// Where `hit` is on a shape that stands as `own` says.
    pub fn place(&self, own: &Option<Own>, uv_per_metre: [f64; 2], hit: &Hit) -> Place {
        let Some(own) = own else {
            return Place {
                p: hit.p,
                n: hit.ns,
                uv: hit.uv,
                uv_per_metre,
                width: self.width(hit.p),
                time: hit.time,
            };
        };
        let (p, axes) = own(hit.p, hit.time);
        // Normals turn with the axes, squeezed where those stretch.
        let [x, y, z] = axes.map(|a| a.dot(hit.ns));
        // Where the shape is stretched by different amounts, go by the most.
        let width = self.width(hit.p) / axes.iter().map(|a| a.length()).fold(0.0, f64::max);
        Place {
            p,
            n: spectra::vec3(x, y, z).normalized(),
            uv: hit.uv,
            uv_per_metre,
            width,
            time: hit.time,
        }
    }
}

/// Never more light than came.
pub fn share(color: Spectrum) -> Spectrum {
    color.map(|v| if v > 0.0 { v.min(1.0) } else { 0.0 })
}

impl Paint {
    pub fn place(&self, hit: &Hit) -> Place {
        self.eye.place(&self.own, self.uv_per_metre, hit)
    }
    /// Never more light than came, whatever the pattern says.
    pub fn reflectance(&self, hit: &Hit, l: &Wavelengths) -> Spectrum {
        share(self.pattern.color(&self.place(hit), l))
    }
}

/// A picture and how it lies.
#[derive(Clone)]
pub struct Picture {
    pub texture: Arc<Texture>,
    pub lay: Lay,
}

impl Pattern for Picture {
    fn color(&self, at: &Place, l: &Wavelengths) -> Spectrum {
        Uplift::get().eval(self.rgb(at), l)
    }
}

impl Picture {
    /// Linear Rec.709.
    pub fn rgb(&self, at: &Place) -> [f64; 3] {
        let Place { p, width, .. } = *at;
        let [w, h] = self.texture.size().map(|n| n as f64);
        let tiles = |x: f64, y: f64, size: f64| {
            self.texture.at([x / size, y / size * w / h], width / size * w, [Edge::Repeat; 2])
        };
        match self.lay {
            Lay::Uv { edges, down } => {
                let ([u, v], per_metre) = (at.uv, at.uv_per_metre);
                self.texture.at(
                    [u, if down { 1.0 - v } else { v }],
                    width * (per_metre[0] * w).min(per_metre[1] * h),
                    edges,
                )
            }
            Lay::Flat { from, corner, right, up, size } => {
                let q = p - from;
                let (dx, dy) = if corner { (0.0, 0.0) } else { (0.5 * size, 0.5 * size * h / w) };
                tiles(q.dot(right) + dx, q.dot(up) + dy, size)
            }
            Lay::Around { size } => {
                let n = at.n.to_array();
                let weight = n.map(|n| (n * n).powi(4));
                let all: f64 = weight.iter().sum();
                let [x, y, z] = p.to_array();
                // Right and up as seen from outside.
                let sides =
                    [(y * n[0].signum(), z), (-x * n[1].signum(), z), (x, y * n[2].signum())];
                let (dx, dy) = (0.5 * size, 0.5 * size * h / w);
                let (sum, part) = sides.into_iter().zip(weight).filter(|s| s.1 > 1e-4 * all).fold(
                    ([0.0; 3], 0.0),
                    |(sum, part), ((a, b), k)| {
                        let c = tiles(a + dx, b + dy, size);
                        (std::array::from_fn(|i| sum[i] + c[i] * k), part + k)
                    },
                );
                sum.map(|s| s / part)
            }
        }
    }
}

/// What the colour is the colour of.
#[derive(Clone)]
pub enum Under {
    Matte,
    /** in place of the colour of its matte base */
    Coat(Arc<Coated>),
}

pub struct Painted {
    pub paint: Paint,
    pub under: Under,
}

impl Material for Painted {
    fn sample(&self, hit: &Hit, wo: Vec3, l: &Wavelengths, rng: &mut Rng) -> Option<Scatter> {
        let color = self.paint.reflectance(hit, l);
        sample_above(hit, wo, |o| match &self.under {
            Under::Matte => Some(Diffuse::sample_color(color, rng)),
            Under::Coat(c) => c.skin().sample_local(o, l, Some(color), rng),
        })
    }
    fn eval(&self, hit: &Hit, wo: Vec3, wi: Vec3, l: &Wavelengths) -> (Spectrum, f64) {
        eval_above(hit, wo, wi, |o, i| {
            let color = self.paint.reflectance(hit, l);
            match &self.under {
                Under::Matte => Diffuse::eval_color(color, i),
                Under::Coat(c) => c.skin().eval_local(o, i, l, Some(color)),
            }
        })
    }
    fn even(&self, hit: &Hit, l: &Wavelengths) -> Option<Spectrum> {
        matches!(self.under, Under::Matte).then(|| self.paint.reflectance(hit, l) * (1.0 / PI))
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}
