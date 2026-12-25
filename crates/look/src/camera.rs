//! Lens, iris and shutter: where each ray leaves the camera, and when.
//!
//! Weights are relative to an ideal lens at its f-number, so a weight of 1
//! means `Exposure` can be trusted; real falloff and bellows loss sit below 1.
use crate::lens::Elements;
use spectra::{vec3, Camera, Connection, Ray, Rng, Vec3, Wavelengths};
use std::f64::consts::PI;
use std::sync::Arc;

/// Where the camera is and which way is right, up and forward.
#[derive(Clone, Copy, Debug)]
pub struct Viewpoint {
    pub eye: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    pub forward: Vec3,
}

impl Viewpoint {
    pub fn look_at(eye: Vec3, target: Vec3, up: Vec3) -> Self {
        let forward = (target - eye).normalized();
        let right = forward.cross(up).normalized();
        Self { eye, right, up: right.cross(forward), forward }
    }
    pub fn world(&self, v: Vec3) -> Vec3 {
        self.right * v.x + self.up * v.y + self.forward * v.z
    }
}

/// The camera's path: any function of time in seconds.
pub type Rig = Arc<dyn Fn(f64) -> Viewpoint + Send + Sync>;
pub fn tripod(v: Viewpoint) -> Rig {
    Arc::new(move |_| v)
}

/// Opens at `open`, stays `duration` seconds. `ramp` is the share of that
/// spent opening, and again closing: 0 is instant, 0.5 a triangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shutter {
    pub open: f64,
    pub duration: f64,
    pub ramp: f64,
}

impl Shutter {
    pub const FROZEN: Shutter = Shutter { open: 0.0, duration: 0.0, ramp: 0.0 };
    /// A cinema shutter: 180° at 24 fps is 1/48 s.
    pub fn angle(frame: u32, fps: f64, degrees: f64) -> Self {
        Self { open: frame as f64 / fps, duration: degrees / 360.0 / fps, ramp: 0.0 }
    }
    /// Exact inversion of the trapezoid, so even `u` stays even in light.
    pub fn time(&self, u: f64) -> f64 {
        let r = self.ramp.clamp(0.0, 0.5);
        let area = 1.0 - r;
        let edge = 0.5 * r / area;
        let x = if u < edge {
            (2.0 * r * area * u).sqrt()
        } else if u > 1.0 - edge {
            1.0 - (2.0 * r * area * (1.0 - u)).sqrt()
        } else {
            u * area + 0.5 * r
        };
        self.open + self.duration * x
    }
    /// Light admitted at `t` against the average over the whole opening.
    fn admits(&self, t: f64) -> f64 {
        let r = self.ramp.clamp(0.0, 0.5);
        if r == 0.0 || self.duration == 0.0 {
            return 1.0;
        }
        let x = (t - self.open) / self.duration;
        (x.min(1.0 - x) / r).clamp(0.0, 1.0) / (1.0 - r)
    }
}

/// The hole in the iris. Straight blades make polygons; `roundness` 1 is a circle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Iris {
    blades: u32,
    roundness: f64,
    turn: f64,
    /** mean of r² around the rim */
    mean: f64,
}

impl Iris {
    pub const ROUND: Iris = Iris { blades: 0, roundness: 1.0, turn: 0.0, mean: 1.0 };
    pub fn new(blades: u32, roundness: f64, turn: f64) -> Self {
        assert!(blades >= 3, "an iris has at least three blades");
        let mut iris = Self { blades, roundness, turn, mean: 1.0 };
        const N: usize = 4096;
        iris.mean =
            (0..N).map(|i| iris.rim((i as f64 + 0.5) / N as f64 * 2.0 * PI).powi(2)).sum::<f64>()
                / N as f64;
        iris
    }
    /// Blades (0 is a circle), roundness, turn in radians, and mean r² around the rim.
    pub fn parts(&self) -> (u32, f64, f64, f64) {
        (self.blades, self.roundness, self.turn, self.mean)
    }
    /// Distance from centre to rim, 1 at a corner.
    fn rim(&self, phi: f64) -> f64 {
        if self.blades == 0 {
            return 1.0;
        }
        let half = PI / self.blades as f64;
        let a = (phi - self.turn).rem_euclid(2.0 * half) - half;
        crate::math::lerp(half.cos() / a.cos(), 1.0, self.roundness)
    }
    /// A point in an opening of the same area as the unit disc, and its weight
    /// (mean 1). Polar, so stratified numbers stay stratified.
    pub fn sample(&self, [u, v]: [f64; 2]) -> ([f64; 2], f64) {
        let phi = 2.0 * PI * u;
        let rim = self.rim(phi);
        let r = v.sqrt() * rim / self.mean.sqrt();
        ([r * phi.cos(), r * phi.sin()], rim * rim / self.mean)
    }
    /// Radius of the disc that just holds the opening, in units of the equal-area one.
    pub(crate) fn outer(&self) -> f64 {
        1.0 / self.mean.sqrt()
    }
    /// Whether a point, in units of the equal-area disc's radius, passes.
    pub fn passes(&self, [x, y]: [f64; 2]) -> bool {
        x.hypot(y) * self.mean.sqrt() <= self.rim(y.atan2(x))
    }
}

/// A lens from elsewhere, such as a shader file. Points on film are in metres
/// from its middle, right and up as the picture shows them; places and directions
/// have x to the right, y up and z ahead of the eye.
pub trait Lens: Send + Sync {
    /// Where the ray leaves, which way, and its weight. 1 is as bright as the
    /// middle of an ideal lens.
    fn ray(&self, film: [f64; 2], uv: [f64; 2], l: &Wavelengths) -> Option<(Vec3, Vec3, f64)>;
    /// `ray` for eight, or those whose bits are set in `on`, where that is quicker
    /// than one by one. The same bits.
    fn rays(
        &self,
        film: &[[f64; 2]; 8],
        uv: &[[f64; 2]; 8],
        l: &[Wavelengths; 8],
        on: u32,
    ) -> [Option<(Vec3, Vec3, f64)>; 8] {
        std::array::from_fn(
            |k| if on >> k & 1 == 1 { self.ray(film[k], uv[k], &l[k]) } else { None },
        )
    }
    /// Which point of the film sees `q` through the point `uv` of the opening,
    /// where that ray leaves, and its weight times the area of film, in m², that
    /// one steradian there covers.
    fn connect(&self, q: Vec3, uv: [f64; 2], l: &Wavelengths) -> Option<([f64; 2], Vec3, f64)>;
    fn connects(&self) -> bool;
    /// Colours part, so that a path carries one.
    fn disperses(&self) -> bool;
    fn focal_length(&self) -> f64;
}

#[derive(Clone)]
pub enum Optics {
    /// Ideal lens: focal length and f-number, sharp at one distance.
    Thin {
        focal: f64,
        f_stop: f64,
        /** metres in front of the lens; may be infinite */
        focus: f64,
        iris: Iris,
    },
    /// Real glass, surface by surface.
    Elements(Arc<Elements>),
    Other(Arc<dyn Lens>),
}

/// A physical camera. Lengths in metres.
#[derive(Clone)]
pub struct Body {
    pub rig: Rig,
    pub width: f64,
    pub height: f64,
    pub shutter: Shutter,
    pub optics: Optics,
}

impl Body {
    /// Full-frame width (36 mm) at any aspect.
    pub fn full_frame(rig: Rig, aspect: f64, shutter: Shutter, optics: Optics) -> Self {
        Self { rig, width: 0.036, height: 0.036 / aspect, shutter, optics }
    }
    /// Super 35 width (24.89 mm).
    pub fn super35(rig: Rig, aspect: f64, shutter: Shutter, optics: Optics) -> Self {
        Self { rig, width: 0.02489, height: 0.02489 / aspect, shutter, optics }
    }
    pub fn vertical_fov(&self) -> f64 {
        let f = match &self.optics {
            Optics::Thin { focal, .. } => *focal,
            Optics::Elements(e) => e.focal_length(),
            Optics::Other(o) => o.focal_length(),
        };
        2.0 * (self.height * 0.5 / f).atan()
    }
}

/// An ideal lens worked out for one focus.
struct Thin {
    focal: f64,
    back: f64,
    radius: f64,
    focus: f64,
    iris: Iris,
}

impl Thin {
    fn of(o: &Optics) -> Option<Self> {
        match *o {
            // 1/f = 1/focus + 1/back
            Optics::Thin { focal, f_stop, focus, iris } => Some(Self {
                focal,
                back: 1.0 / (1.0 / focal - 1.0 / focus),
                radius: focal / (2.0 * f_stop),
                focus,
                iris,
            }),
            Optics::Elements(_) | Optics::Other(_) => None,
        }
    }
    /// A point on the lens and the iris weight there.
    fn point(&self, uv: [f64; 2]) -> (Vec3, f64) {
        let ([a, b], w) = self.iris.sample(uv);
        (vec3(a * self.radius, b * self.radius, 0.0), w)
    }
    /// cos⁴ falloff from the film point behind the lens, and bellows loss.
    fn falloff(&self, x: f64, y: f64, p: Vec3) -> f64 {
        let cos = self.back / (vec3(-x, -y, -self.back) - p).length();
        cos.powi(4) * (self.focal / self.back).powi(2)
    }
}

impl Camera for Body {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
    fn ray(&self, film: [f64; 2], l: &Wavelengths, rng: &mut Rng) -> Option<(Ray, f64)> {
        let time = self.shutter.time(rng.f64());
        let uv = rng.pair();
        // Scene-side position of the film point: right and up.
        let (x, y) = ((film[0] - 0.5) * self.width, (0.5 - film[1]) * self.height);
        let (from, dir, weight) = match &self.optics {
            Optics::Thin { .. } => {
                let t = Thin::of(&self.optics)?;
                let (p, w) = t.point(uv);
                (
                    p,
                    (vec3(x / t.back, y / t.back, 1.0) - p * (1.0 / t.focus)).normalized(),
                    w * t.falloff(x, y, p),
                )
            }
            // Film coordinates behind a real lens are mirrored in both axes.
            Optics::Elements(e) => e.ray([-x, -y], uv, l)?,
            Optics::Other(o) => o.ray([x, y], uv, l)?,
        };
        let v = (self.rig)(time);
        Some((
            Ray { origin: v.eye + v.world(from), dir: v.world(dir), t_max: f64::INFINITY, time },
            weight,
        ))
    }

    fn connect(&self, q: Vec3, time: f64, l: &Wavelengths, rng: &mut Rng) -> Option<Connection> {
        let v = (self.rig)(time);
        if let Optics::Elements(e) = &self.optics {
            let d = q - v.eye;
            let (f, p, w) =
                e.connect(vec3(d.dot(v.right), d.dot(v.up), d.dot(v.forward)), rng.pair(), l)?;
            return Some(Connection {
                film: [0.5 - f[0] / self.width, 0.5 + f[1] / self.height],
                lens: v.eye + v.world(p),
                weight: w * self.shutter.admits(time) / (self.width * self.height),
            });
        }
        if let Optics::Other(o) = &self.optics {
            let d = q - v.eye;
            let (f, p, w) =
                o.connect(vec3(d.dot(v.right), d.dot(v.up), d.dot(v.forward)), rng.pair(), l)?;
            return Some(Connection {
                film: [f[0] / self.width + 0.5, 0.5 - f[1] / self.height],
                lens: v.eye + v.world(p),
                weight: w * self.shutter.admits(time) / (self.width * self.height),
            });
        }
        let t = Thin::of(&self.optics)?;
        let (p, w) = t.point(rng.pair());
        let lens = v.eye + v.world(p);
        let d = q - lens;
        let ahead = d.dot(v.forward);
        if ahead <= 0.0 {
            return None;
        }
        // `ray` run backwards: which film point sends this lens point that way.
        let x = t.back * (d.dot(v.right) / ahead + p.x / t.focus);
        let y = t.back * (d.dot(v.up) / ahead + p.y / t.focus);
        let cos = ahead / d.length();
        let film_per_steradian = t.back * t.back / (self.width * self.height * cos.powi(3));
        Some(Connection {
            film: [x / self.width + 0.5, 0.5 - y / self.height],
            lens,
            weight: w * t.falloff(x, y, p) * self.shutter.admits(time) * film_per_steradian,
        })
    }
    fn connects(&self) -> bool {
        match &self.optics {
            Optics::Other(o) => o.connects(),
            _ => true,
        }
    }
    fn disperses(&self) -> bool {
        match &self.optics {
            Optics::Thin { .. } => false,
            Optics::Elements(e) => e.is_chromatic(),
            Optics::Other(o) => o.disperses(),
        }
    }
    fn shutter(&self) -> (f64, f64) {
        (self.shutter.open, self.shutter.open + self.shutter.duration)
    }
}
