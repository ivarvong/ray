//! A shader's lens: where the ray of a point on film leaves the camera, and
//! which way. Whoever writes one gives only that, `ray`.
//!
//! Light that a mirror or a glass throws is best followed from the lamps, and
//! then the lens is needed the other way round: which point of the film sees a
//! given place, by way of a given point of the opening, and how much of the film
//! each steradian covers there. That is found here from `ray` itself, by Newton's
//! steps from where a small map says to start. Many lenses can be run backwards
//! so, though not all: one that shows a place twice cannot. So it is tried out
//! before the first ray, from all over the film, and unless every try comes back
//! to where it began, light is only followed from the camera. That is as bright,
//! and noisier where light is thrown.
//!
//! `gpu` takes the same steps in its own language, from the same map.

use crate::material::Ready;
use crate::sky::{fold, unfold};
use spectra::{Rng, Vec3, Wavelengths};

/// What the scene asks of a lens, in metres: the size of the film, the focal
/// length, the radius of the opening and how far it is to be sharp.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Asked {
    pub width: f64,
    pub height: f64,
    pub focal: f64,
    pub radius: f64,
    pub focus: f64,
}
impl Asked {
    /// A full frame with a 50 mm lens at f/2.8, sharp at a metre.
    pub const USUAL: Asked =
        Asked { width: 0.036, height: 0.024, focal: 0.05, radius: 0.05 / 5.6, focus: 1.0 };
}

/// Words of the buffer `lens` that `gpu` reads: where its numbers start among
/// the shaders', then for each cell of a sky around the camera (`sky::unfold`,
/// with z ahead) the point of the film that looks there, or near it.
pub mod map {
    pub const KNOBS: u32 = 0;
    pub const FILM: u32 = 1;
    pub const SIDE: u32 = 32;
}
/// Newton's steps at most, and when they are over: once one is less than so much
/// of the film's width, far less than a pixel, as each gets the square of the last.
pub const STEPS: u32 = 8;
pub const DONE: f32 = 1e-5;
/// How far apart, in widths of the film, rays are to tell how the lens bends.
pub const APART: f32 = 1.0 / 4096.0;
/// Rays tried there and back.
const TRIES: usize = 4096;
/// Operations that looking at a lens may take.
const BUDGET: u64 = 400_000_000;

pub struct Lens {
    pub ready: Ready,
    pub asked: Asked,
    /** by cell of `map` */
    pub film: Vec<[f32; 2]>,
    /** it can be run backwards */
    pub returns: bool,
    /** colours part, so that a path carries one */
    pub parts: bool,
    /** operations it took to find all that out */
    pub took: u64,
}

/// Where a ray leaves, which way, and how much it counts.
#[derive(Clone, Copy, Debug)]
pub struct Leaves {
    pub from: Vec3,
    pub dir: Vec3,
    pub weight: f64,
}
/// What sees a place: the point of the film, where the ray leaves, and its
/// weight times the area of film that one steradian there covers.
#[derive(Clone, Copy, Debug)]
pub struct Sees {
    pub film: [f64; 2],
    pub from: Vec3,
    pub weight: f64,
}

fn leaves(v: &[f32; 7], good: bool) -> Option<Leaves> {
    let at = |k: usize| Vec3::from([v[k], v[k + 1], v[k + 2]].map(|c| c as f64));
    (good && at(3) != Vec3::default()).then(|| Leaves {
        from: at(0),
        dir: at(3).normalized(),
        weight: v[6] as f64,
    })
}

impl Lens {
    pub fn new(ready: Ready, asked: Asked) -> Lens {
        let parts = ready.shader.parts_colours();
        let mut l = Lens { ready, asked, film: vec![], returns: false, parts, took: 0 };
        let before = l.ready.spent();
        l.film = l.map();
        let each = (l.ready.spent() - before) / (GRID * GRID) as u64 + 1;
        // A dear one goes without.
        l.returns = each * 3 * STEPS as u64 / 2 * TRIES as u64 <= BUDGET && l.comes_back();
        l.took = l.ready.spent() - before;
        l
    }
    /// `film` in metres from its middle, right and up as the picture shows it.
    /// None where it is blocked.
    pub fn ray(&self, film: [f32; 2], uv: [f32; 2], nm: [f32; 4]) -> Option<Leaves> {
        let (v, good) = self.ready.ray(&self.told(film, uv, nm));
        if !good {
            self.ready.miss();
        }
        leaves(&v, good)
    }
    fn told(&self, film: [f32; 2], uv: [f32; 2], nm: [f32; 4]) -> [f32; 13] {
        let a = &self.asked;
        [
            film[0],
            film[1],
            a.width as f32,
            a.height as f32,
            a.focal as f32,
            a.radius as f32,
            a.focus as f32,
            nm[0],
            nm[1],
            nm[2],
            nm[3],
            uv[0],
            uv[1],
        ]
    }
    /// `ray` for eight, or those whose bits are set in `on`: the same bits, sooner.
    pub fn rays(
        &self,
        film: &[[f32; 2]; 8],
        uv: &[[f32; 2]; 8],
        nm: &[[f32; 4]; 8],
        on: u32,
    ) -> [Option<Leaves>; 8] {
        let (v, good) = self
            .ready
            .rays(&std::array::from_fn(|k| self.told(film[k], uv[k], nm[k])), on)
            .unwrap_or_default();
        std::array::from_fn(|k| leaves(&v[k], good >> k & 1 == 1))
    }
    /// How the place that the ray of `film` meets, beside `q`, moves with the film: the
    /// ray there, how far `q` is, how far off it is, and both ways of the film.
    fn bend(
        &self,
        q: Vec3,
        film: [f32; 2],
        uv: [f32; 2],
        nm: [f32; 4],
    ) -> Option<(Leaves, f64, [f64; 2], [[f64; 2]; 2])> {
        let r = self.ray(film, uv, nm)?;
        let far = (q - r.from).dot(r.dir);
        if far <= 0.0 {
            return None;
        }
        let (s, t) = r.dir.tangents();
        // On the plane through `q` that faces the ray.
        let meets = |r: &Leaves, n: Vec3| {
            let down = r.dir.dot(n);
            (down > 0.0).then(|| r.from + r.dir * ((q - r.from).dot(n) / down) - q)
        };
        let h = APART * self.asked.width as f32;
        let mut ways = [[0.0; 2]; 2];
        for (k, way) in ways.iter_mut().enumerate() {
            let step = |d: f32| {
                let mut f = film;
                f[k] += d;
                f
            };
            let (up, down) = (self.ray(step(h), uv, nm)?, self.ray(step(-h), uv, nm)?);
            let d = (meets(&up, r.dir)? - meets(&down, r.dir)?) * (1.0 / (2.0 * h as f64));
            *way = [d.dot(s), d.dot(t)];
        }
        let off = q - r.from - r.dir * far;
        Some((r, far, [off.dot(s), off.dot(t)], ways))
    }
    /// What sees `q`, in the camera's axes, through the point `uv` of the opening.
    pub fn connect(&self, q: Vec3, uv: [f32; 2], nm: [f32; 4]) -> Option<Sees> {
        let a = &self.asked;
        let (x, y, _) = fold(q);
        let cell =
            |x: f64| (((x + 1.0) * 0.5 * map::SIDE as f64) as usize).min(map::SIDE as usize - 1);
        let mut film = self.film[cell(y) * map::SIDE as usize + cell(x)];
        for _ in 0..STEPS {
            // Where it is blocked there may be a way nearer to the middle.
            let Some((r, far, off, [u, v])) = self.bend(q, film, uv, nm) else {
                film = film.map(|f| 0.5 * f);
                continue;
            };
            let det = u[0] * v[1] - u[1] * v[0];
            if det == 0.0 {
                return None;
            }
            let step =
                [(off[0] * v[1] - off[1] * v[0]) / det, (off[1] * u[0] - off[0] * u[1]) / det];
            if step.iter().all(|s| s.abs() < DONE as f64 * a.width) {
                return (r.weight > 0.0).then(|| Sees {
                    film: film.map(|f| f as f64),
                    from: r.from,
                    weight: r.weight * far * far / det.abs(),
                });
            }
            // No further than the film is wide at once, and not far past its edge.
            film = std::array::from_fn(|k| {
                (film[k] + step[k].clamp(-a.width, a.width) as f32)
                    .clamp(-a.width as f32, a.width as f32)
            });
        }
        None
    }

    /// See `map`: rays from all over the film through one point of the opening,
    /// and cells that none falls into take after their neighbours.
    fn map(&self) -> Vec<[f32; 2]> {
        let side = map::SIDE as usize;
        let a = &self.asked;
        let mut cells: Vec<Option<[f32; 2]>> = vec![None; side * side];
        for k in 0..GRID * GRID {
            let film =
                [(k % GRID) as f64, (k / GRID) as f64].map(|v| (v + 0.5) / GRID as f64 - 0.5);
            let film = [(film[0] * a.width) as f32, (film[1] * a.height) as f32];
            let Some(r) = self.ray(film, [0.5, 0.5], [550.0; 4]) else { continue };
            let (x, y, _) = fold(r.dir);
            let cell = |x: f64| (((x + 1.0) * 0.5 * side as f64) as usize).min(side - 1);
            let at = &mut cells[cell(y) * side + cell(x)];
            // The one nearest to the cell's middle.
            let middle = unfold(
                (cell(x) as f64 + 0.5) / side as f64 * 2.0 - 1.0,
                (cell(y) as f64 + 0.5) / side as f64 * 2.0 - 1.0,
            );
            let better = at
                .and_then(|f| self.ray(f, [0.5, 0.5], [550.0; 4]))
                .is_none_or(|old| old.dir.dot(middle) < r.dir.dot(middle));
            if better {
                *at = Some(film);
            }
        }
        if cells.iter().all(Option::is_none) {
            return vec![[0.0; 2]; side * side];
        }
        let ways: Vec<Vec3> = (0..side * side)
            .map(|k| {
                unfold(
                    ((k % side) as f64 + 0.5) / side as f64 * 2.0 - 1.0,
                    ((k / side) as f64 + 0.5) / side as f64 * 2.0 - 1.0,
                )
            })
            .collect();
        let known: Vec<(Vec3, [f32; 2])> =
            ways.iter().zip(&cells).filter_map(|(d, c)| c.map(|c| (*d, c))).collect();
        cells
            .iter()
            .zip(&ways)
            .map(|(c, d)| {
                c.unwrap_or_else(|| {
                    known
                        .iter()
                        .fold((-2.0, [0.0; 2]), |best, k| {
                            let near = k.0.dot(*d);
                            if near > best.0 {
                                (near, k.1)
                            } else {
                                best
                            }
                        })
                        .1
                })
            })
            .collect()
    }
    /// Whether every ray that goes out is found again from a place on it, with
    /// the weight that belongs to it.
    fn comes_back(&self) -> bool {
        let a = &self.asked;
        let tried = spectra::host::map(TRIES, |k| {
            let mut r = Rng::stratified(0x1E25, 0, 0, k as u32);
            let ([x, y], uv, u, l) =
                (r.pair(), r.pair().map(|v| v as f32), r.f64(), Wavelengths::sample(r.f64()));
            let (film, nm) = (
                [((x - 0.5) * a.width) as f32, ((y - 0.5) * a.height) as f32],
                l.0.map(|v| v as f32),
            );
            let Some(out) = self.ray(film, uv, nm).filter(|r| r.weight > 0.0) else {
                return (0, 0);
            };
            // From close by to far away.
            let q = out.from + out.dir * (a.focal * 4.0 * 1000f64.powf(u));
            // At the very rim of what is blocked there is nothing to go by.
            if self.bend(q, film, uv, nm).is_none() {
                return (0, 0);
            }
            let near = |f: [f64; 2]| {
                (f[0] - film[0] as f64).abs().max((f[1] - film[1] as f64).abs()) < 1e-3 * a.width
            };
            (
                1,
                !self.connect(q, uv, nm).is_some_and(|c| near(c.film) && c.weight.is_finite())
                    as usize,
            )
        });
        let (asked, lost) = tried.into_iter().fold((0, 0), |s, v| (s.0 + v.0, s.1 + v.1));
        asked > 0 && lost == 0
    }
}
/// Rays along an edge of the film that the map is made of.
const GRID: usize = 96;
