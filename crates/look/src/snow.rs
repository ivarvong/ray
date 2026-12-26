//! Snow: grains of ice that light goes through, turning a little at each.
//!
//! Ice hardly absorbs what we see, least at 420 nm and thirty times more at 700, so
//! snow is white where light soon finds its way out and blue where it does not.
use crate::deep::{law, Deep};
use crate::material::View;
use crate::relief::{Lies, Relief};
use crate::sparkle::{Eye, Faces, COLORS};
use spectra::{vec3, Hit, Material, Rng, Scatter, SpectralFn, Spectrum, Vec3, Wavelengths};
use std::f64::consts::PI;
use std::sync::{Arc, OnceLock};

/// kg/m³.
pub const ICE: f64 = 917.0;

/// How much ice absorbs, per metre, from 350 nm on in steps of 10.
///
/// To 600 nm as measured in clean Antarctic snow: Picard, Libois & Arnaud, "Refinement
/// of the ice absorption spectrum in the visible using radiance profile measurements in
/// Antarctic snow", The Cryosphere 10 (2016), supplement. From 610 nm: 4πk/λ with k from
/// Warren & Brandt, "Optical constants of ice from the ultraviolet to the microwave: a
/// revised compilation", J. Geophys. Res. 113 (2008), D14220. Where the two meet, at
/// 600 nm, they are 12% apart.
const ABSORBS: [f64; 51] = [
    0.02510, 0.02317, 0.02200, 0.02123, 0.02043, 0.01971, 0.01793, 0.01725, 0.01745, 0.01820,
    0.01926, 0.02054, 0.02246, 0.02479, 0.02767, 0.03131, 0.03590, 0.04098, 0.04708, 0.05462,
    0.06399, 0.07509, 0.08730, 0.10079, 0.11664, 0.13597, 0.14194, 0.17390, 0.20745, 0.23955,
    0.27646, 0.31607, 0.35449, 0.38623, 0.43709, 0.52060, 0.60885, 0.70337, 0.74022, 0.83549,
    0.98353, 1.17066, 1.40026, 1.64331, 1.87702, 2.10487, 2.17196, 2.19145, 2.19533, 2.25895,
    2.70547,
];

pub struct Ice;
impl SpectralFn for Ice {
    fn at(&self, nm: f64) -> f64 {
        let x = ((nm - 350.0) / 10.0).clamp(0.0, (ABSORBS.len() - 1) as f64);
        let i = (x as usize).min(ABSORBS.len() - 2);
        ABSORBS[i] + (ABSORBS[i + 1] - ABSORBS[i]) * (x - i as f64)
    }
}

/// What snow is made of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snow {
    /// kg/m³: 50 to 100 just fallen, 300 blown by wind, 500 at the end of spring.
    pub density: f64,
    /// Surface of the grains, m²/kg: 100 for new stars, 60 a day later, 20 for old
    /// rounded grains. 3 / (917 · radius in metres) for balls.
    pub surface: f64,
    /// Kilograms of soot for each of snow: 1e-9 far from people, 1e-7 in a town.
    pub soot: f64,
}
impl Default for Snow {
    fn default() -> Self {
        Snow { density: 100.0, surface: 60.0, soot: 0.0 }
    }
}

/// How much longer light stays in grains than in as much ice in one piece, and how far
/// ahead a grain sends it, bending at faces only: Robledano et al., "Unraveling the
/// optical shape of snow", Nature Communications 14 (2023), 3955. They found the same in
/// 33 kinds of snow: 1.7 and 0.65 ± 0.03.
///
/// The half of the light that only bends round a grain is left out of both the turning
/// and how often light meets a grain. It goes on within a fraction of a degree.
pub const LONGER: f64 = 1.7;
pub const AHEAD: f64 = 0.65;

impl Snow {
    /// Per metre: how often light meets a grain.
    pub fn scatters(&self) -> f64 {
        self.density * self.surface / 4.0
    }
    /// Per metre, at `nm`. Soot after Bond & Bergstrom (2006): 7,500 m²/kg at 550 nm, as 1/λ.
    pub fn absorbs(&self, nm: f64) -> f64 {
        self.density * (LONGER * Ice.at(nm) / ICE + self.soot * 7500.0 * 550.0 / nm)
    }
    /// Kokhanovsky's y: e^-y of light from all sides comes back.
    pub fn loses(&self, nm: f64) -> f64 {
        4.0 * (self.absorbs(nm) / (3.0 * self.scatters() * (1.0 - AHEAD))).sqrt()
    }
}

/// Deep snow seen from further off than light travels in it, a centimetre or so: it
/// comes back where it went in.
///
/// Without loss this is the solved half space. The loss follows Zege & Kokhanovsky's
/// R = R₀ exp(-y u(μ) u(μ₀) / R₀), good to 1% for as little as clean snow keeps.
pub struct Drift {
    snow: Snow,
    deep: Arc<Deep>,
    top: Top,
}

/// What lies on top: grains with a relief of their own, and flat faces that flash.
#[derive(Clone)]
struct Top {
    faces: Faces,
    /** `Faces::sends` */
    sends: [f64; 33],
    /** what they leave of light from everywhere */
    even: f64,
    relief: Option<Relief>,
    eye: Option<Eye>,
}

impl Top {
    const BARE: Top = Top {
        faces: Faces { cover: 0.0, size: 1e-3, colors: COLORS },
        sends: [0.0; 33],
        even: 1.0,
        relief: None,
        eye: None,
    };
    /// What the faces leave of light that goes one way, and the same for all ways.
    fn leaves(&self, c: f64) -> f64 {
        let x = c.clamp(0.0, 1.0) * 32.0;
        let k = (x as usize).min(31);
        1.0 - self.sends[k] - (self.sends[k + 1] - self.sends[k]) * (x - k as f64)
    }
    /// The hit with the grains' normal, and a pixel's width there if it is seen straight.
    fn grains(&self, hit: &Hit, wo: Vec3) -> (Hit, Option<f64>) {
        let pixel = self.eye.as_ref().and_then(|e| e.pixel_at(hit, wo));
        let Some((width, relief)) = pixel.zip(self.relief.as_ref()) else { return (*hit, pixel) };
        // A path asks for the same place a few times in a row.
        type Last = ([u64; 8], Vec3);
        thread_local!(static LAST: std::cell::Cell<Last> = const { std::cell::Cell::new(([0; 8], Vec3 { x: 0.0, y: 0.0, z: 0.0 })) });
        let (p, n) = (hit.p.to_array().map(f64::to_bits), hit.ns.to_array().map(f64::to_bits));
        let key = [
            p[0],
            p[1],
            p[2],
            n[0],
            n[1],
            n[2],
            width.to_bits(),
            relief.depth.to_bits() ^ relief.uneven.to_bits().rotate_left(9),
        ];
        let last = LAST.get();
        let ns = if last.0 == key {
            last.1
        } else {
            let ns = relief.normal(hit.p, hit.ns, width);
            LAST.set((key, ns));
            ns
        };
        (Hit { ns: if ns.dot(hit.ng) > 0.05 { ns } else { hit.ns }, ..*hit }, pixel)
    }
    fn flash(
        &self,
        hit: &Hit,
        wo: Vec3,
        wi: Vec3,
        pixel: Option<f64>,
        l: &Wavelengths,
    ) -> Spectrum {
        if self.faces.cover <= 0.0 {
            return Spectrum::ZERO;
        }
        let side = if wo.dot(hit.ng) > 0.0 { 1.0 } else { -1.0 };
        let rich = if pixel.is_some() {
            self.relief.as_ref().map_or(1.0, |r| r.crystals(hit.p))
        } else {
            1.0
        };
        self.faces.flash(hit.p, hit.ng * side, hit.ns * side, wo, wi, pixel, rich, l)
    }
}

fn deep() -> Arc<Deep> {
    static ONE: OnceLock<Arc<Deep>> = OnceLock::new();
    ONE.get_or_init(|| Arc::new(Deep::new(AHEAD))).clone()
}

impl Drift {
    pub fn new(snow: Snow) -> Self {
        Drift { snow, deep: deep(), top: Top::BARE }
    }
    /// With flat faces on top that flash: `cover` is their part of the surface.
    pub fn sparkling(self, cover: f64, size: f64) -> Self {
        let faces = Faces { cover, size, colors: COLORS };
        let mut top = Top { faces, sends: faces.sends(), ..self.top };
        top.even = (0..32)
            .map(|k| {
                let c = (k as f64 + 0.5) / 32.0;
                top.leaves(c) * c
            })
            .sum::<f64>()
            / 16.0;
        Drift { top, ..self }
    }
    /// With grains: how deep their relief is, in metres, and how uneven.
    pub fn grained(self, depth: f64, uneven: f64) -> Self {
        Drift {
            top: Top {
                relief: (depth > 0.0 || uneven > 0.0).then(|| Relief::new(depth, uneven)),
                ..self.top
            },
            ..self
        }
    }
    /// What lies on the grains. After `grained`.
    pub fn strewn(mut self, lies: Lies) -> Self {
        if let Some(r) = &mut self.top.relief {
            r.lies = lies;
        }
        self
    }
    /// How much colour single flashes show: 0 is white. `COLORS` if nothing is said.
    pub fn parting(mut self, colors: f64) -> Self {
        self.top.faces.colors = colors;
        self
    }
    /// The same snow for a camera. Without one, it is smooth, and flashes are the even
    /// sheen they add up to.
    pub fn seen(&self, eye: Eye) -> Drift {
        Drift {
            snow: self.snow,
            deep: self.deep.clone(),
            top: Top { eye: Some(eye), ..self.top.clone() },
        }
    }
    pub fn snow(&self) -> &Snow {
        &self.snow
    }

    /// (reflectance over π times the cosine, density) between two local directions.
    fn between(&self, o: Vec3, i: Vec3, l: &Wavelengths) -> (Spectrum, f64) {
        let across = ((1.0 - o.z * o.z) * (1.0 - i.z * i.z)).max(0.0).sqrt();
        let c =
            if across > 1e-12 { ((o.x * i.x + o.y * i.y) / across).clamp(-1.0, 1.0) } else { 1.0 };
        let r = self.deep.reflects(o.z, i.z, c);
        let out = self.deep.escapes(o.z) * self.deep.escapes(i.z) / r;
        (
            Spectrum(l.0.map(|nm| r * (-self.snow.loses(nm) * out).exp() * i.z / PI)),
            self.deep.density(o.z, i.z, c),
        )
    }

    fn lit(
        &self,
        (hit, pixel): (&Hit, Option<f64>),
        v: &View,
        wo: Vec3,
        i: Vec3,
        wi: Vec3,
        l: &Wavelengths,
    ) -> (Spectrum, f64) {
        let (f, pdf) = self.between(v.o, i, l);
        // What the faces send away, the snow below them lacks, whichever way light goes.
        (
            f * (self.top.leaves(v.o.z) * self.top.leaves(i.z) / self.top.even)
                + self.top.flash(hit, wo, wi, pixel, l),
            pdf,
        )
    }
}

impl Material for Drift {
    fn sample(&self, hit: &Hit, wo: Vec3, l: &Wavelengths, rng: &mut Rng) -> Option<Scatter> {
        let (hit, pixel) = self.top.grains(hit, wo);
        let v = View::new(&hit, wo)?;
        let row = rng.f64();
        let (mu, phi) = self.deep.draw(v.o.z, row, rng.pair());
        let r = (1.0 - mu * mu).max(0.0).sqrt();
        let turn = v.o.y.atan2(v.o.x) + phi;
        let i = vec3(r * turn.cos(), r * turn.sin(), mu);
        let dir = v.world(i)?;
        let (f, pdf) = self.lit((&hit, pixel), &v, wo, i, dir, l);
        (pdf > 0.0).then(|| Scatter {
            dir,
            weight: f * (1.0 / pdf),
            pdf: Some(pdf),
            dispersive: false,
        })
    }
    fn eval(&self, hit: &Hit, wo: Vec3, wi: Vec3, l: &Wavelengths) -> (Spectrum, f64) {
        let (hit, pixel) = self.top.grains(hit, wo);
        let Some(v) = View::new(&hit, wo) else { return (Spectrum::ZERO, 0.0) };
        match v.local(wi) {
            Some(i) if i.z > 0.0 => self.lit((&hit, pixel), &v, wo, i, wi, l),
            _ => (Spectrum::ZERO, 0.0),
        }
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}

/// How grains turn light: Henyey and Greenstein's law, `AHEAD` on average.
fn grain(wo: Vec3, [a, b]: [f64; 2]) -> Vec3 {
    let g = AHEAD;
    let q = (1.0 - g * g) / (1.0 - g + 2.0 * g * a);
    let c = ((1.0 + g * g - q * q) / (2.0 * g)).clamp(-1.0, 1.0);
    let (s, phi) = ((1.0 - c * c).sqrt(), 2.0 * PI * b);
    crate::math::Basis::around(-wo).to_world(vec3(s * phi.cos(), s * phi.sin(), c))
}

/// One crystal on top, or a few frozen together, too thin to be more than a sheet: light
/// goes on through it, bent as by a grain, or is spread to both sides. Its flat face
/// glints. It keeps next to nothing.
pub struct Flake {
    /** width of the glint, as in `Ggx` */
    pub gloss: f64,
}

/// Part of the light that goes on as past a grain; the rest is spread evenly, and as
/// much of that as this back. Judged by eye.
const PAST: f64 = 0.5;
const BACK: f64 = 0.5;

impl Flake {
    fn parts(&self, hit: &Hit, wo: Vec3, wi: Vec3) -> Option<(f64, f64)> {
        let (o, i) = (wo.dot(hit.ng), wi.dot(hit.ng));
        if o == 0.0 || i == 0.0 {
            return None;
        }
        let same = (o > 0.0) == (i > 0.0);
        let past = law(AHEAD, -wo.dot(wi)) / (4.0 * PI);
        let spread = i.abs() / PI * if same { BACK } else { 1.0 - BACK };
        let mut f = PAST * past + (1.0 - PAST) * spread;
        let pdf = f;
        if same {
            let h = (wo + wi).normalized();
            let c = h.dot(hit.ng).abs();
            let a2 = self.gloss * self.gloss;
            let d = a2 / (PI * (c * c * (a2 - 1.0) + 1.0).powi(2));
            let front = crate::optics::fresnel(wo.dot(h).abs(), 1.31).reflectance;
            // Both faces mirror. Kept below all light at the rim.
            f += 2.0 * front * d / (4.0 * o.abs().max(0.1));
        }
        Some((f, pdf))
    }
}

impl Material for Flake {
    fn sample(&self, hit: &Hit, wo: Vec3, l: &Wavelengths, rng: &mut Rng) -> Option<Scatter> {
        let u = rng.f64();
        let dir = if u < PAST {
            grain(wo, rng.pair())
        } else {
            let i = crate::math::cosine_hemisphere(rng.pair());
            let back = (u - PAST) < (1.0 - PAST) * BACK;
            let n = if (wo.dot(hit.ng) > 0.0) == back { hit.ng } else { -hit.ng };
            crate::math::Basis::around(n).to_world(i)
        };
        let (f, pdf) = self.eval(hit, wo, dir, l);
        (pdf > 0.0).then(|| Scatter {
            dir,
            weight: f * (1.0 / pdf),
            pdf: Some(pdf),
            dispersive: false,
        })
    }
    fn eval(&self, hit: &Hit, wo: Vec3, wi: Vec3, _: &Wavelengths) -> (Spectrum, f64) {
        self.parts(hit, wo, wi)
            .map_or((Spectrum::ZERO, 0.0), |(f, pdf)| (Spectrum::ONE * (f * 0.998), pdf))
    }
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }
}
