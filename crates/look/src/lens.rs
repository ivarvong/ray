//! Real lenses from their prescriptions: every ray is traced through each
//! glass surface, so distortion, field curvature, vignetting and cat's-eye
//! bokeh appear by themselves (Kolb, Mitchell & Hanrahan 1995).
//!
//! Lens space: z runs from the film (0) towards the scene.
use crate::camera::Iris;
use crate::math::refract;
use crate::optics::Index;
use spectra::{vec3, SpectralFn, Vec3, Wavelengths};
use std::f64::consts::PI;

/// One row of a prescription, front to back, millimetres.
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    /// `radius` is positive when the centre lies towards the film.
    /// `gap` and `after` describe what follows; `clear` is the diameter.
    Glass {
        radius: f64,
        gap: f64,
        after: Index,
        clear: f64,
    },
    Stop {
        gap: f64,
        clear: f64,
    },
}

/// Tronnier's double Gauss, US patent 2,673,491, F/2, 100 mm, as printed in
/// Kolb, Mitchell & Hanrahan 1995, table 1 (after W. Smith, Modern Lens Design).
pub const DOUBLE_GAUSS: [Row; 11] = [
    Row::Glass {
        radius: 58.950,
        gap: 7.520,
        after: Index::Abbe { nd: 1.670, vd: 47.1 },
        clear: 50.4,
    },
    Row::Glass { radius: 169.660, gap: 0.240, after: Index::VACUUM, clear: 50.4 },
    Row::Glass {
        radius: 38.550,
        gap: 8.050,
        after: Index::Abbe { nd: 1.670, vd: 47.1 },
        clear: 46.0,
    },
    Row::Glass {
        radius: 81.540,
        gap: 6.550,
        after: Index::Abbe { nd: 1.699, vd: 30.1 },
        clear: 46.0,
    },
    Row::Glass { radius: 25.500, gap: 11.410, after: Index::VACUUM, clear: 36.0 },
    Row::Stop { gap: 9.000, clear: 34.2 },
    Row::Glass {
        radius: -28.990,
        gap: 2.360,
        after: Index::Abbe { nd: 1.603, vd: 38.0 },
        clear: 34.0,
    },
    Row::Glass {
        radius: 81.540,
        gap: 12.130,
        after: Index::Abbe { nd: 1.658, vd: 57.3 },
        clear: 40.0,
    },
    Row::Glass { radius: -40.770, gap: 0.380, after: Index::VACUUM, clear: 40.0 },
    Row::Glass {
        radius: 874.130,
        gap: 6.440,
        after: Index::Abbe { nd: 1.717, vd: 48.0 },
        clear: 40.0,
    },
    Row::Glass { radius: -79.460, gap: 72.228, after: Index::VACUUM, clear: 40.0 },
];

/// d-line, where catalogues quote focal length.
const DESIGN_NM: f64 = 587.5618;

#[derive(Clone, Debug)]
pub struct Surface {
    /** vertex, metres */
    pub z: f64,
    /** signed, 0 for the stop */
    pub radius: f64,
    pub half: f64,
    /** towards the scene */
    pub front: Index,
    pub back: Index,
}

#[derive(Clone, Copy, Debug)]
pub struct Pupil {
    pub min: [f64; 2],
    pub max: [f64; 2],
}

/// A prescription built, focused and stopped down.
#[derive(Clone, Debug)]
pub struct Elements {
    /// Film side first.
    surfaces: Vec<Surface>,
    stop: f64,
    iris: Iris,
    focal: f64,
    f_stop: f64,
    /// Where light can pass the rear glass, by distance from the film centre.
    pupils: Vec<Pupil>,
    /// Radius of all that can be seen through, in the plane the front glass touches.
    opening: f64,
    reach: f64,
    chromatic: bool,
}

const RINGS: usize = 64;

impl Elements {
    /// `focal` scales the design (metres), `focus` is metres from the film,
    /// `reach` the farthest film point from the centre. An error, in words for
    /// the scene's author, if the lens cannot focus that near or open that wide.
    pub fn new(
        rows: &[Row],
        focal: f64,
        f_stop: f64,
        focus: f64,
        iris: Iris,
        reach: f64,
    ) -> Result<Self, String> {
        let raw = place(rows, 1e-3);
        let k = focal / efl(&raw, DESIGN_NM);
        let mut surfaces = place(rows, 1e-3 * k);
        let length = surfaces.last().map_or(0.0, |s| s.z);
        // Slide the whole lens until the axial point at `focus` is sharp.
        let film = (0..50)
            .fold(focal, |film, _| image_distance(&surfaces, focus - film - length, DESIGN_NM));
        if !(film.is_finite() && film > 0.0 && focus > film + length) {
            return Err("too near to focus".into());
        }
        for s in &mut surfaces {
            s.z += film
        }
        let stop = stop_radius(&surfaces, focal / (2.0 * f_stop));
        let widest = surfaces.iter().find(|s| s.radius == 0.0).map_or(f64::INFINITY, |s| s.half);
        if !(stop <= widest * 1.02) {
            return Err(format!("f/{f_stop} is wider than this lens opens"));
        }
        let mut lens = Self {
            surfaces,
            stop,
            iris,
            focal,
            f_stop,
            pupils: vec![],
            opening: 0.0,
            reach,
            chromatic: false,
        };
        let seen = crate::image::parallel(RINGS, |i| {
            lens.pupil(reach * i as f64 / RINGS as f64, reach * (i + 1) as f64 / RINGS as f64)
        });
        lens.opening = seen.iter().map(|s| s.1).fold(0.0, f64::max);
        lens.pupils = seen.into_iter().map(|s| s.0).collect();
        Ok(lens)
    }

    /// Bend each ray by its own wavelength, for colour fringes. Every path then
    /// carries one wavelength (`Camera::disperses`), so expect more colour noise.
    pub fn chromatic(self) -> Self {
        Self { chromatic: true, ..self }
    }
    pub fn is_chromatic(&self) -> bool {
        self.chromatic
    }
    pub fn focal_length(&self) -> f64 {
        self.focal
    }
    /// Film side first, the stop among them.
    pub fn surfaces(&self) -> &[Surface] {
        &self.surfaces
    }
    /// For film points on +x, by distance from the centre in equal steps up to `reach`.
    pub fn pupils(&self) -> &[Pupil] {
        &self.pupils
    }
    pub fn reach(&self) -> f64 {
        self.reach
    }
    /// Radius of the disc that the iris is as large as.
    pub fn stop(&self) -> f64 {
        self.stop
    }
    pub fn iris(&self) -> Iris {
        self.iris
    }
    /// Radius of all that can be seen through, in the plane the front glass touches.
    pub fn opening(&self) -> f64 {
        self.opening
    }
    pub fn f_stop(&self) -> f64 {
        self.f_stop
    }
    pub fn focal_length_at(&self, nm: f64) -> f64 {
        efl(&self.surfaces, nm)
    }

    fn blocks(&self, s: &Surface, p: Vec3) -> bool {
        if s.radius == 0.0 {
            !self.iris.passes([p.x / self.stop, p.y / self.stop])
        } else {
            p.x.hypot(p.y) > s.half
        }
    }

    /// Where light from a ring of the film passes the rear glass, and how far
    /// from the axis it comes out in front. The answer is turned to fit any
    /// film point, so blades count as the disc that holds their corners.
    fn pupil(&self, r0: f64, r1: f64) -> (Pupil, f64) {
        const N: usize = 48;
        let rear = &self.surfaces[0];
        // The glass bulges towards this plane. Its rim lies deeper, so light on a
        // slant reaches it from outside a disc its size.
        let depth = if rear.radius == 0.0 {
            0.0
        } else {
            rear.radius.abs() - (rear.radius.powi(2) - rear.half.powi(2)).max(0.0).sqrt()
        };
        let reach = (rear.half + depth * (self.reach + rear.half) / rear.z) * 1.02;
        let cell = 2.0 * reach / N as f64;
        let blocks = |s: &Surface, p: Vec3| {
            if s.radius == 0.0 {
                p.x.hypot(p.y) > self.stop * self.iris.outer()
            } else {
                self.blocks(s, p)
            }
        };
        let front = self.surfaces[self.surfaces.len() - 1].z;
        let mut b = Pupil { min: [f64::INFINITY; 2], max: [f64::NEG_INFINITY; 2] };
        let mut widest: f64 = 0.0;
        for i in 0..N * N {
            let q =
                [-reach + cell * ((i % N) as f64 + 0.5), -reach + cell * ((i / N) as f64 + 0.5)];
            let mut open = false;
            for r in [r0, 0.5 * (r0 + r1), r1] {
                let from = vec3(r, 0.0, 0.0);
                if let Some((p, d)) =
                    pass(&self.surfaces, from, vec3(q[0], q[1], rear.z) - from, DESIGN_NM, blocks)
                {
                    let p = p + d * ((front - p.z) / d.z);
                    // Two cells more, for what slips between those tried.
                    widest = widest.max(p.x.hypot(p.y) + 2.0 * cell);
                    open = true;
                }
            }
            if open {
                for k in 0..2 {
                    b.min[k] = b.min[k].min(q[k] - cell);
                    b.max[k] = b.max[k].max(q[k] + cell)
                }
            }
        }
        (b, widest)
    }

    /// From a film point through the glass. Origin and direction in lens space
    /// moved so z = 0 is the front vertex, x and y as on the film.
    pub(crate) fn ray(
        &self,
        film: [f64; 2],
        [u, v]: [f64; 2],
        l: &Wavelengths,
    ) -> Option<(Vec3, Vec3, f64)> {
        let r = film[0].hypot(film[1]);
        let b = self.pupils[((r / self.reach * RINGS as f64) as usize).min(RINGS - 1)];
        let area = (b.max[0] - b.min[0]) * (b.max[1] - b.min[1]);
        if !(area > 0.0 && area.is_finite()) {
            return None;
        }
        let (x, y) =
            (crate::math::lerp(b.min[0], b.max[0], u), crate::math::lerp(b.min[1], b.max[1], v));
        // Pupils are kept for film points on +x; turn to this one.
        let (c, s) = if r > 0.0 { (film[0] / r, film[1] / r) } else { (1.0, 0.0) };
        let z = self.surfaces[0].z;
        let from = vec3(film[0], film[1], 0.0);
        let d = vec3(c * x - s * y, s * x + c * y, z) - from;
        let nm = if self.chromatic { l.0[0] } else { DESIGN_NM };
        let (p, dir) = pass(&self.surfaces, from, d, nm, |s, p| self.blocks(s, p))?;
        let cos = z / d.length();
        // Irradiance L·cos⁴·A/z² against π·L/(4N²).
        let weight = cos.powi(4) * area / (z * z) / (PI / (4.0 * self.f_stop.powi(2)));
        let front = self.surfaces.last()?.z;
        Some((p - vec3(0.0, 0.0, front), dir, weight))
    }
}

impl Elements {
    /// `ray` run backwards: `q` (lens space from the front vertex) seen through
    /// a random point of the opening in front. Returns the film point, the lens
    /// point, and the weight times film area (m²) per steradian.
    ///
    /// Light through glass keeps its étendue, so dA·cos·dω at the front equals
    /// cos⁴·dA·dA/z² at the film, and the weight needs no Jacobian.
    pub(crate) fn connect(
        &self,
        q: Vec3,
        [u, v]: [f64; 2],
        l: &Wavelengths,
    ) -> Option<([f64; 2], Vec3, f64)> {
        let front = self.surfaces.last()?;
        // Not of the front glass, which curves away from this plane: light that
        // comes in at a slant reaches its rim from outside a disc that size.
        let (r, phi) = (self.opening * u.sqrt(), 2.0 * PI * v);
        let p = vec3(r * phi.cos(), r * phi.sin(), 0.0);
        let d = (p - q).normalized();
        if d.z >= 0.0 {
            return None;
        }
        let nm = if self.chromatic { l.0[0] } else { DESIGN_NM };
        let (o, e) = self
            .surfaces
            .iter()
            .rev()
            .try_fold((p + vec3(0.0, 0.0, front.z), d), |(o, d), s| {
                step(s, o, d, nm, -1.0).filter(|(p, _)| !self.blocks(s, *p))
            })?;
        let f = o + e * (-o.z / e.z);
        let area = PI * self.opening * self.opening;
        Some(([f.x, f.y], p, area * -d.z / (PI / (4.0 * self.f_stop.powi(2)))))
    }
}

/// Rows, front first in millimetres, to surfaces, film side first, rear vertex at 0.
fn place(rows: &[Row], scale: f64) -> Vec<Surface> {
    let mut front = Index::VACUUM;
    let mut z = 0.0;
    let mut out: Vec<Surface> = rows
        .iter()
        .map(|r| {
            let (radius, gap, clear, back) = match r {
                Row::Glass { radius, gap, after, clear } => (radius, gap, clear, after.clone()),
                Row::Stop { gap, clear } => (&0.0, gap, clear, front.clone()),
            };
            let s = Surface {
                z,
                radius: radius * scale,
                half: clear * 0.5 * scale,
                front: front.clone(),
                back: back.clone(),
            };
            z -= gap * scale;
            front = back;
            s
        })
        .collect();
    let rear = out.last().map_or(0.0, |s| s.z);
    for s in &mut out {
        s.z -= rear
    }
    out.reverse();
    out
}

/// Trace film to scene. `blocked` sees each surface and the point on it.
fn pass(
    surfaces: &[Surface],
    from: Vec3,
    dir: Vec3,
    nm: f64,
    blocked: impl Fn(&Surface, Vec3) -> bool,
) -> Option<(Vec3, Vec3)> {
    surfaces.iter().try_fold((from, dir.normalized()), |(o, d), s| {
        step(s, o, d, nm, 1.0).filter(|(p, _)| !blocked(s, *p))
    })
}

/// Meet one surface. `way` is +1 towards the scene, −1 towards the film.
fn step(s: &Surface, o: Vec3, d: Vec3, nm: f64, way: f64) -> Option<(Vec3, Vec3)> {
    if s.radius == 0.0 {
        return Some((o + d * ((s.z - o.z) / d.z), d));
    }
    let c = vec3(0.0, 0.0, s.z - s.radius);
    let oc = o - c;
    let b = oc.dot(d);
    let q = oc - d * b;
    let disc = s.radius * s.radius - q.dot(q);
    if disc < 0.0 {
        return None;
    }
    // The cap by the vertex: far side when the centre is behind us.
    let t = -b + disc.sqrt().copysign(s.radius * way);
    let p = o + d * t;
    let n = (p - c) / s.radius.abs();
    let n = if n.dot(d) > 0.0 { -n } else { n };
    let (near, far) = if way > 0.0 { (&s.back, &s.front) } else { (&s.front, &s.back) };
    refract(-d, n, far.at(nm) / near.at(nm)).map(|d| (p, d))
}

/// Close to the axis, scene to film.
fn inward(surfaces: &[Surface], o: Vec3, d: Vec3, nm: f64) -> Option<(Vec3, Vec3)> {
    surfaces.iter().rev().try_fold((o, d.normalized()), |(o, d), s| step(s, o, d, nm, -1.0))
}

const PARAXIAL: f64 = 1e-6;

fn efl(s: &[Surface], nm: f64) -> f64 {
    let front = s.last().map_or(0.0, |s| s.z);
    let (_, d) = inward(s, vec3(PARAXIAL, 0.0, front + 1.0), vec3(0.0, 0.0, -1.0), nm)
        .expect("paraxial ray");
    PARAXIAL / (d.x / d.z)
}

/// Where an axial point `distance` before the front glass comes to focus,
/// measured from the rear vertex.
fn image_distance(s: &[Surface], distance: f64, nm: f64) -> f64 {
    let front = s.last().map_or(0.0, |s| s.z);
    let far = distance.min(1e7);
    let aim = vec3(PARAXIAL, 0.0, front);
    let from = vec3(0.0, 0.0, front + far);
    inward(
        s,
        if far < 1e7 { from } else { vec3(PARAXIAL, 0.0, front + 1.0) },
        if far < 1e7 { aim - from } else { vec3(0.0, 0.0, -1.0) },
        nm,
    )
    .map_or(f64::NAN, |(p, d)| s[0].z - (p.z - p.x * d.z / d.x))
}

/// Stop radius that a parallel beam of half-width `h` just fills.
fn stop_radius(s: &[Surface], h: f64) -> f64 {
    let front = s.last().map_or(0.0, |s| s.z);
    let mut at = f64::INFINITY;
    s.iter().rev().try_fold((vec3(h, 0.0, front + 1.0), vec3(0.0, 0.0, -1.0)), |(o, d), s| {
        let next = step(s, o, d, DESIGN_NM, -1.0)?;
        if s.radius == 0.0 {
            at = next.0.x.abs();
            None
        } else {
            Some(next)
        }
    });
    at
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_double_gauss_is_the_published_lens() {
        let s = place(&DOUBLE_GAUSS, 1e-3);
        let f = efl(&s, DESIGN_NM);
        assert!((f - 0.1).abs() < 0.001, "focal length {f}");
        let b = image_distance(&s, f64::INFINITY, DESIGN_NM);
        assert!((b - 0.072228).abs() < 0.0008, "back focus {b}");
        // Corrected for colour, which only happens if the glass types are right:
        // give every element the same dispersion and it gets much worse.
        let shift = |s: &[Surface]| {
            (image_distance(s, f64::INFINITY, 486.1327)
                - image_distance(s, f64::INFINITY, 656.2725))
            .abs()
                / f
        };
        let same = DOUBLE_GAUSS.map(|r| match r {
            Row::Glass { radius, gap, after: Index::Abbe { nd, .. }, clear } => {
                Row::Glass { radius, gap, after: Index::Abbe { nd, vd: 45.0 }, clear }
            }
            r => r,
        });
        let (real, flat) = (shift(&s), shift(&place(&same, 1e-3)));
        assert!(real < 0.002 && flat > 4.0 * real, "{real} {flat}");
    }

    /// What `connect` aims at has to hold all that `ray` sends out.
    #[test]
    fn everything_that_leaves_the_lens_leaves_by_its_opening() {
        let reach = 0.0207;
        for f_stop in [2.0, 5.6] {
            let lens =
                Elements::new(&DOUBLE_GAUSS, 0.035, f_stop, 2.0, Iris::ROUND, reach).unwrap();
            let mut rng = spectra::Rng::stratified(0, 0, 0, 0);
            let (mut widest, mut out) = (0.0f64, 0);
            for _ in 0..40_000 {
                let (r, phi) = (reach * rng.f64().sqrt(), 2.0 * PI * rng.f64());
                let Some((p, d, _)) =
                    lens.ray([r * phi.cos(), r * phi.sin()], rng.pair(), &Wavelengths::sample(0.5))
                else {
                    continue;
                };
                let p = p - d * (p.z / d.z);
                widest = widest.max(p.x.hypot(p.y));
                out += 1;
            }
            assert!(
                out > 10_000 && widest <= lens.opening(),
                "f/{f_stop}: {widest} of {}",
                lens.opening()
            );
            assert!(
                widest > 0.8 * lens.opening(),
                "f/{f_stop}: {widest} of {} wastes light paths",
                lens.opening()
            );
        }
        // The rim of the front glass is not far enough out.
        let lens = Elements::new(&DOUBLE_GAUSS, 0.035, 2.0, 2.0, Iris::ROUND, reach).unwrap();
        assert!(lens.opening() > lens.surfaces[lens.surfaces.len() - 1].half);
    }

    /// Whatever the lens can pass has to lie in the box `ray` draws from: with
    /// light on a slant to the rear rim, and with blades turned any way.
    #[test]
    fn the_boxes_hold_all_that_the_lens_passes() {
        let reach = 0.0207;
        for (focal, f_stop, iris) in [
            (0.035, 2.0, Iris::ROUND),
            (0.05, 2.8, Iris::new(9, 0.3, 0.0)),
            (0.05, 5.6, Iris::new(5, 0.0, 0.3)),
            (0.05, 8.0, Iris::new(3, 0.0, 0.2)),
        ] {
            let lens = Elements::new(&DOUBLE_GAUSS, focal, f_stop, 2.0, iris, reach).unwrap();
            let rear = &lens.surfaces[0];
            for (r0, r1) in [(0.0, 0.9), (0.9, 1.0)] {
                let (mut passed, mut outside) = (0, 0);
                for s in 0..200_000 {
                    let mut rng = spectra::Rng::stratified(0, 0, 0, s);
                    let ([u, v], [a, b]) = (rng.pair(), rng.pair());
                    let (r, phi) =
                        (reach * crate::math::lerp(r0 * r0, r1 * r1, u).sqrt(), 2.0 * PI * v);
                    let (q, turn) = (1.5 * rear.half * a.sqrt(), 2.0 * PI * b);
                    let (x, y) = (q * turn.cos(), q * turn.sin());
                    let from = vec3(r * phi.cos(), r * phi.sin(), 0.0);
                    if pass(&lens.surfaces, from, vec3(x, y, rear.z) - from, DESIGN_NM, |s, p| {
                        lens.blocks(s, p)
                    })
                    .is_none()
                    {
                        continue;
                    }
                    let (x, y) = (x * phi.cos() + y * phi.sin(), y * phi.cos() - x * phi.sin());
                    let k = lens.pupils[((r / reach * RINGS as f64) as usize).min(RINGS - 1)];
                    passed += 1;
                    if x < k.min[0] || x > k.max[0] || y < k.min[1] || y > k.max[1] {
                        outside += 1
                    }
                }
                assert!(
                    passed > 300 && outside * 2000 <= passed,
                    "{focal} f/{f_stop} {r0}: {outside} of {passed}"
                );
            }
        }
    }

    #[test]
    fn what_a_lens_cannot_do_is_said() {
        let of = |f_stop: f64, focus: f64| {
            Elements::new(&DOUBLE_GAUSS, 0.05, f_stop, focus, Iris::ROUND, 0.022)
                .err()
                .unwrap_or_default()
        };
        assert_eq!(of(2.8, 2.0), "");
        assert_eq!(of(1.2, 2.0), "f/1.2 is wider than this lens opens");
        for near in [0.12, 0.0, -1.0, f64::NAN] {
            assert_eq!(of(2.8, near), "too near to focus");
        }
        assert!(of(f64::NAN, 2.0).contains("wider") && of(0.0, 2.0).contains("wider"));
    }
}
