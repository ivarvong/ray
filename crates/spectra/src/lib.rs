//! The shared contract: plain data and the traits every crate meets at.
//! SI units throughout: metres, seconds, nanometres for wavelength,
//! W·m⁻²·sr⁻¹·nm⁻¹ for spectral radiance. World space is f64, so one scene can
//! hold millimetres and the distance to the Sun. No hidden state: randomness
//! comes in as `Rng`, derived only from (seed, frame, pixel, sample).

// Puts our own sine, logarithm and the like behind `f64::sin` and friends.
extern crate maths as _;

pub mod cie;
pub mod host;

use std::ops::{Add, Div, Index, IndexMut, Mul, Neg, Sub};

pub const LAMBDA_MIN: f64 = 360.0;
pub const LAMBDA_MAX: f64 = 830.0;
/// Wavelengths carried per path. Index 0 is the hero wavelength.
pub const N_LAMBDA: usize = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

pub const fn vec3(x: f64, y: f64, z: f64) -> Vec3 {
    Vec3 { x, y, z }
}

impl Vec3 {
    pub fn dot(self, o: Vec3) -> f64 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    pub fn cross(self, o: Vec3) -> Vec3 {
        vec3(self.y * o.z - self.z * o.y, self.z * o.x - self.x * o.z, self.x * o.y - self.y * o.x)
    }
    pub fn length(self) -> f64 {
        self.dot(self).sqrt()
    }
    pub fn normalized(self) -> Vec3 {
        self / self.length()
    }
    pub fn min(self, o: Vec3) -> Vec3 {
        vec3(self.x.min(o.x), self.y.min(o.y), self.z.min(o.z))
    }
    pub fn max(self, o: Vec3) -> Vec3 {
        vec3(self.x.max(o.x), self.y.max(o.y), self.z.max(o.z))
    }
    pub fn abs(self) -> Vec3 {
        vec3(self.x.abs(), self.y.abs(), self.z.abs())
    }
    pub fn to_array(self) -> [f64; 3] {
        [self.x, self.y, self.z]
    }
    /// Two unit vectors that make a right-handed frame with this unit vector as z.
    pub fn tangents(self) -> (Vec3, Vec3) {
        let s = 1f64.copysign(self.z);
        let a = -1.0 / (s + self.z);
        let b = self.x * self.y * a;
        (
            vec3(1.0 + s * self.x * self.x * a, s * b, -s * self.x),
            vec3(b, s + self.y * self.y * a, -self.y),
        )
    }
}
impl From<[f64; 3]> for Vec3 {
    fn from(a: [f64; 3]) -> Vec3 {
        vec3(a[0], a[1], a[2])
    }
}
impl Add for Vec3 {
    type Output = Vec3;
    fn add(self, o: Vec3) -> Vec3 {
        vec3(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}
impl Sub for Vec3 {
    type Output = Vec3;
    fn sub(self, o: Vec3) -> Vec3 {
        vec3(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}
impl Neg for Vec3 {
    type Output = Vec3;
    fn neg(self) -> Vec3 {
        vec3(-self.x, -self.y, -self.z)
    }
}
impl Mul<f64> for Vec3 {
    type Output = Vec3;
    fn mul(self, s: f64) -> Vec3 {
        vec3(self.x * s, self.y * s, self.z * s)
    }
}
impl Div<f64> for Vec3 {
    type Output = Vec3;
    fn div(self, s: f64) -> Vec3 {
        self * (1.0 / s)
    }
}

/// The wavelengths (nm) one path carries.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wavelengths(pub [f64; N_LAMBDA]);

impl Wavelengths {
    /// Stratified over the carried wavelengths, denser where the eye is
    /// sensitive. Any index may be the hero, so `u` in [0, 1) covers the range.
    pub fn sample(u: f64) -> Self {
        Self(std::array::from_fn(|i| {
            let v = (u + i as f64 / N_LAMBDA as f64).fract();
            (538.0 - (0.85691062 - 1.82750197 * v).atanh() / 0.0072)
                .clamp(LAMBDA_MIN, LAMBDA_MAX - 1e-6)
        }))
    }
    /// The hero in every place, for a path that carries nothing else any more.
    /// A material that chooses by the mean of its lanes then chooses rightly.
    pub fn hero_only(&self) -> Self {
        Self([self.0[0]; N_LAMBDA])
    }
    /// Density (nm⁻¹) of a wavelength under `sample`.
    pub fn pdf(nm: f64) -> f64 {
        0.0039398042 / (0.0072 * (nm - 538.0)).cosh().powi(2)
    }

    /// One-sample estimate of CIE XYZ for radiance `s`, scaled so that
    /// radiance 1 at every wavelength gives Y = 1.
    pub fn to_xyz(&self, s: Spectrum) -> [f64; 3] {
        CieXyz.expose(self, s)
    }
}

/// What the film records. A real camera's spectral response is one `Sensor`,
/// the CIE standard observer is another.
pub trait Sensor: Send + Sync {
    /// Response of the three channels per nanometre. Channel 1 is the one whose
    /// variance `Frame` reports, so make it the luminance-like one.
    fn response(&self, nm: f64) -> [f64; 3];
    /// One-sample estimate of the channels for radiance `s`.
    fn expose(&self, l: &Wavelengths, s: Spectrum) -> [f64; 3] {
        let mut out = [0.0; 3];
        for (nm, v) in l.0.into_iter().zip(s.0) {
            if v == 0.0 {
                continue;
            }
            let k = v / (Wavelengths::pdf(nm) * N_LAMBDA as f64);
            let c = self.response(nm);
            for j in 0..3 {
                out[j] += k * c[j];
            }
        }
        out
    }
}

/// CIE 1931 XYZ, scaled so that radiance 1 at every wavelength gives Y = 1.
#[derive(Clone, Copy, Debug, Default)]
pub struct CieXyz;
impl Sensor for CieXyz {
    fn response(&self, nm: f64) -> [f64; 3] {
        cie::xyz(nm).map(|c| c / cie::Y_INTEGRAL)
    }
}

/// One value per carried wavelength.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spectrum(pub [f64; N_LAMBDA]);

impl Spectrum {
    pub const ZERO: Spectrum = Spectrum([0.0; N_LAMBDA]);
    pub const ONE: Spectrum = Spectrum([1.0; N_LAMBDA]);
    pub fn map(self, f: impl Fn(f64) -> f64) -> Self {
        Self(self.0.map(f))
    }
    pub fn max(self) -> f64 {
        self.0.into_iter().fold(0.0, f64::max)
    }
    pub fn mean(self) -> f64 {
        self.0.iter().sum::<f64>() / N_LAMBDA as f64
    }
    /// After a wavelength-dependent direction choice, only the hero survives.
    /// Multiplies by N, so call it once per path; the integrator does this
    /// when a `Scatter` says `dispersive`. Materials must not.
    pub fn hero_only(self) -> Self {
        let mut s = Self::ZERO;
        s.0[0] = self.0[0] * N_LAMBDA as f64;
        s
    }
}
impl Add for Spectrum {
    type Output = Self;
    fn add(self, o: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] + o.0[i]))
    }
}
impl Mul for Spectrum {
    type Output = Self;
    fn mul(self, o: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] * o.0[i]))
    }
}
impl Mul<f64> for Spectrum {
    type Output = Self;
    fn mul(self, s: f64) -> Self {
        self.map(|v| v * s)
    }
}
impl Index<usize> for Spectrum {
    type Output = f64;
    fn index(&self, i: usize) -> &f64 {
        &self.0[i]
    }
}
impl IndexMut<usize> for Spectrum {
    fn index_mut(&mut self, i: usize) -> &mut f64 {
        &mut self.0[i]
    }
}

/// A continuous function of wavelength (nm): reflectance, IOR, emission.
pub trait SpectralFn: Send + Sync {
    fn at(&self, nm: f64) -> f64;
    fn eval(&self, l: &Wavelengths) -> Spectrum {
        Spectrum(l.0.map(|nm| self.at(nm)))
    }
}
impl SpectralFn for f64 {
    fn at(&self, _: f64) -> f64 {
        *self
    }
}

/// Deterministic generator. Same key, same numbers, any thread.
/// `new` gives independent numbers. `stratified` gives Owen-scrambled Sobol
/// points across the samples of a pixel for each `f64` or `pair` call in turn,
/// which converges faster; the plain sample variance then overstates the error.
#[derive(Clone, Debug)]
pub struct Rng {
    pub state: u64,
    pub strat: Option<Strat>,
}

/// What a generator had yet to give of its first 64 numbers or pairs, and the
/// state that all after those come from.
#[derive(Clone, Copy, Debug)]
pub struct Tape {
    pub numbers: [[f64; 2]; 64],
    pub left: u32,
    pub state: u64,
}

/// `Strat::dim` of a generator that takes its numbers from `PLAYED` starts here.
const TAPE: u32 = 1 << 31;
thread_local! { static PLAYED: std::cell::RefCell<[[f64; 2]; 64]> = const { std::cell::RefCell::new([[0.0; 2]; 64]) }; }

/// Which point of which pattern, and how many of its numbers are used up.
#[derive(Clone, Copy, Debug)]
pub struct Strat {
    pub key: u64,
    pub sample: u32,
    pub dim: u32,
}

const GOLDEN: u64 = 0x9E37_79B9_7F4A_7C15;
fn mix(z: u64) -> u64 {
    let z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}
/// Owen scramble of a bit-reversed value (Laine-Karras hash, Vegdahl constants).
fn owen_reversed(mut x: u32, seed: u32) -> u32 {
    x ^= x.wrapping_mul(0x3d20_adea);
    x = x.wrapping_add(seed);
    x = x.wrapping_mul((seed >> 16) | 1);
    x ^= x.wrapping_mul(0x0552_6c56);
    x ^= x.wrapping_mul(0x53a2_2864);
    x
}
/// Second Sobol dimension of index `i`, as the reversed bits of the result: a
/// Pascal triangle mod 2 applied by halves (after Ahmed 2024).
fn sobol1_reversed(i: u32) -> u32 {
    let v = i ^ (i & 0xFFFF_0000) >> 16;
    let v = v ^ (v & 0xFF00_FF00) >> 8;
    let v = v ^ (v & 0xF0F0_F0F0) >> 4;
    let v = v ^ (v & 0xCCCC_CCCC) >> 2;
    v ^ (v & 0xAAAA_AAAA) >> 1
}
fn unit(x: u32) -> f64 {
    x as f64 / (1u64 << 32) as f64
}

impl Rng {
    pub fn new(seed: u64, frame: u32, pixel: u64, sample: u32) -> Self {
        let state = [frame as u64, pixel, sample as u64]
            .into_iter()
            .fold(seed, |s, k| mix(s.wrapping_add(GOLDEN)) ^ k.wrapping_mul(GOLDEN));
        Rng { state, strat: None }
    }
    pub fn stratified(seed: u64, frame: u32, pixel: u64, sample: u32) -> Self {
        let key = Self::new(seed ^ 0x5bd1_e995, frame, pixel, 0).next_u64();
        Rng { strat: Some(Strat { key, sample, dim: 0 }), ..Self::new(seed, frame, pixel, sample) }
    }
    /// A fresh generator from `stratified`, turned into the one for another
    /// sample of the same pixel at a tenth of the cost.
    pub fn skip_to(&mut self, sample: u32) {
        if let Some(s) = &mut self.strat {
            self.state ^=
                (s.sample as u64).wrapping_mul(GOLDEN) ^ (sample as u64).wrapping_mul(GOLDEN);
            s.sample = sample;
        }
    }
    /// Always independent, never stratified.
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(GOLDEN);
        mix(self.state)
    }
    /// The shuffled sample index for the next dimension, and its scramble seeds.
    fn next_dim(&mut self) -> Option<(u32, u64)> {
        let s = self.strat.as_mut()?;
        if s.dim >= 64 {
            return None;
        }
        s.dim += 1;
        let h = mix(s.key ^ (s.dim as u64).wrapping_mul(GOLDEN));
        let index = owen_reversed(s.sample.reverse_bits(), h as u32).reverse_bits();
        Some((index, mix(h.wrapping_add(GOLDEN))))
    }
    /// The next numbers of a tape, for a generator that plays one.
    #[inline(never)]
    fn played(&mut self) -> Option<[f64; 2]> {
        let s = self.strat.as_mut()?;
        let at = s.dim.checked_sub(TAPE)?;
        if at as u64 >= s.key {
            self.strat = None;
            return None;
        }
        s.dim += 1;
        Some(PLAYED.with(|p| p.borrow()[at as usize]))
    }
    /// The numbers still to come, so that they can be changed and played.
    pub fn record(&mut self) -> Tape {
        let state = self.state;
        let left = self.strat.map_or(0, |s| 64 - s.dim.min(64));
        Tape {
            left,
            state,
            numbers: std::array::from_fn(
                |i| if (i as u32) < left { self.pair() } else { [0.0; 2] },
            ),
        }
    }
    /// Gives the numbers of a tape. One at a time on each thread: the next tape
    /// takes the place of this one.
    pub fn play(tape: &Tape) -> Rng {
        PLAYED.with(|p| *p.borrow_mut() = tape.numbers);
        Rng {
            state: tape.state,
            strat: Some(Strat { key: tape.left as u64, sample: 0, dim: TAPE }),
        }
    }
    /// Uniform in [0, 1).
    pub fn f64(&mut self) -> f64 {
        match self.next_dim() {
            Some((i, h)) => unit(owen_reversed(i, h as u32).reverse_bits()),
            None => match self.played() {
                Some(v) => v[0],
                None => (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64,
            },
        }
    }
    pub fn pair(&mut self) -> [f64; 2] {
        match self.next_dim() {
            Some((i, h)) => [
                unit(owen_reversed(i, h as u32).reverse_bits()),
                unit(owen_reversed(sobol1_reversed(i), (h >> 32) as u32).reverse_bits()),
            ],
            None => match self.played() {
                Some(v) => v,
                None => [self.f64(), self.f64()],
            },
        }
    }
}

/// `dir` is unit length.
#[derive(Clone, Copy, Debug)]
pub struct Ray {
    pub origin: Vec3,
    pub dir: Vec3,
    pub t_max: f64,
    /** Seconds. */
    pub time: f64,
}
impl Ray {
    pub fn at(&self, t: f64) -> Vec3 {
        self.origin + self.dir * t
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}
impl Aabb {
    pub const EMPTY: Aabb = Aabb {
        min: vec3(f64::INFINITY, f64::INFINITY, f64::INFINITY),
        max: vec3(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY),
    };
    pub fn union(self, o: Aabb) -> Aabb {
        Aabb { min: self.min.min(o.min), max: self.max.max(o.max) }
    }
    pub fn with(self, p: Vec3) -> Aabb {
        Aabb { min: self.min.min(p), max: self.max.max(p) }
    }
    pub fn center(self) -> Vec3 {
        (self.min + self.max) * 0.5
    }
    pub fn half_area(self) -> f64 {
        let d = self.max - self.min;
        if d.x < 0.0 {
            0.0
        } else {
            d.x * d.y + d.y * d.z + d.z * d.x
        }
    }
}

/// `ng` is geometric and `ns` shading; both unit, both pointing out of the solid.
/// `time` in seconds is when: a pattern on a moving thing needs it to find its place.
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub t: f64,
    pub p: Vec3,
    pub ng: Vec3,
    pub ns: Vec3,
    pub uv: [f64; 2],
    pub time: f64,
}

/// Anything a ray can meet. `bounds` covers the whole shutter interval;
/// `None` means unbounded. `hit` returns the nearest t in (0, t_max).
pub trait Shape: Send + Sync {
    fn bounds(&self) -> Option<Aabb>;
    fn hit(&self, ray: &Ray) -> Option<Hit>;
    /// Whether anything lies in (0, t_max). Override when cheaper than `hit`.
    fn occludes(&self, ray: &Ray) -> bool {
        self.hit(ray).is_some()
    }
    /// Whether `sample` works, so the shape can be sampled as a light.
    fn can_sample(&self) -> bool {
        false
    }
    /// A direction from `from` towards the shape, with its solid-angle density.
    fn sample(&self, _from: Vec3, _time: f64, _rng: &mut Rng) -> Option<(Vec3, f64)> {
        None
    }
    /// Density with which `sample` picks `dir`. Zero if it never would.
    fn pdf(&self, _from: Vec3, _dir: Vec3, _time: f64) -> f64 {
        0.0
    }
    /// A point spread over the surface, with its density per square metre.
    /// `t` of the hit means nothing. Lamps that offer it can cast caustics.
    fn sample_point(&self, _time: f64, _rng: &mut Rng) -> Option<(Hit, f64)> {
        None
    }
    /// The shape itself, for a tracer that knows a faster way to meet some
    /// kinds than one at a time through this trait.
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        None
    }
}

/// `weight` is f·|cosθ|/pdf. `pdf` is per steradian, `None` for a delta lobe.
/// `dispersive` means the direction depended on the hero wavelength.
#[derive(Clone, Copy, Debug)]
pub struct Scatter {
    pub dir: Vec3,
    pub weight: Spectrum,
    pub pdf: Option<f64>,
    pub dispersive: bool,
}

/// How a surface scatters. `wo` and `wi` are world space and point away from it.
pub trait Material: Send + Sync {
    fn sample(&self, hit: &Hit, wo: Vec3, l: &Wavelengths, rng: &mut Rng) -> Option<Scatter>;
    /// (f·|cosθ|, pdf) for non-delta lobes; (ZERO, 0) otherwise.
    fn eval(&self, hit: &Hit, wo: Vec3, wi: Vec3, l: &Wavelengths) -> (Spectrum, f64);
    fn emitted(&self, _hit: &Hit, _wo: Vec3, _l: &Wavelengths) -> Spectrum {
        Spectrum::ZERO
    }
    /// True if `emitted` can be non-zero; the shape is then sampled as a light.
    fn emits(&self) -> bool {
        false
    }
    /// False for a glow that paths only happen on: right for the many, dim or
    /// tangled ones that light little. Changes noise and speed, not the light.
    fn aimed(&self) -> bool {
        self.emits()
    }
    /// True if `eval` is always zero (perfect mirror, clear glass), so sampling
    /// lights here would be wasted work.
    fn is_delta(&self) -> bool {
        false
    }
    /// For a perfectly polished surface: what it mirrors straight on, and how
    /// likely `sample` is to do so. Lets lamps be found by way of it.
    fn mirror(&self, _hit: &Hit, _wo: Vec3, _l: &Wavelengths) -> Option<(Spectrum, f64)> {
        None
    }
    /// True for polished or nearly polished glass and metal, which gather light
    /// into caustics. The tracer finds light that comes by way of these by
    /// starting at the lamp instead of the camera.
    fn focuses(&self) -> bool {
        self.is_delta()
    }
    /// Fraction of light left after `dist` metres inside the solid. Called when
    /// a path meets the surface from within.
    fn interior(&self, _dist: f64, _l: &Wavelengths) -> Spectrum {
        Spectrum::ONE
    }
    /// The index squared of the solid. `sample` and `eval` give what a path from
    /// the camera brings: less by this on the way in, more on the way out, as
    /// glass packs light into fewer directions. Power knows nothing of that, so
    /// a path from a lamp has to take it out again.
    fn squeeze(&self, _l: &Wavelengths) -> Spectrum {
        Spectrum::ONE
    }
    /// What fills the solid behind this surface.
    fn fills(&self) -> Option<&dyn Medium> {
        None
    }
    /// The surface itself does nothing to light, and only shows where what it
    /// `fills` begins: loose grains, smoke, fog. A ray goes straight on. The
    /// shape has to be closed, or endless as a plane, and not cross itself.
    fn open(&self) -> bool {
        false
    }
    /// What `eval` gives over the cosine, for an opaque surface where that is the
    /// same in all directions. Saves asking for each of many.
    fn even(&self, _hit: &Hit, _l: &Wavelengths) -> Option<Spectrum> {
        None
    }
    /// The material itself, for a tracer with vector versions of some kinds.
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        None
    }
}

/// What fills a solid or a place, so that light is turned or lost on its way.
/// Per metre, by wavelength, for unpolarised light.
pub trait Medium: Send + Sync {
    /// What is at one place.
    fn at(&self, p: Vec3, time: f64, l: &Wavelengths) -> Stuff;
    /// `Some` where that is the same everywhere: distances then come from a closed form.
    fn even(&self, _l: &Wavelengths) -> Option<Stuff> {
        None
    }
    /// No less than `scatter + absorb`, by wavelength, from the start of the ray to
    /// the distance given with it, which is more than nothing. Asked again from
    /// there, so a grid can answer cell by cell. Above zero wherever there is
    /// `glow`, since that is only met where a ray stops.
    fn most(&self, ray: &Ray, l: &Wavelengths) -> (Spectrum, f64);
    /// What a ray meets up to `to`, added up: how much light no longer goes straight
    /// on, by wavelength, so that e to the minus that is left. Exact, or `None`
    /// where it is not known that well, or where something glows. Saves looking at
    /// places here and there, and all the noise of that.
    fn along(&self, _ray: &Ray, _to: f64, _l: &Wavelengths) -> Option<Spectrum> {
        None
    }
    /// How far a ray gets until that comes to `sum`, taking so much of each
    /// wavelength as `of` says, and `more` per metre on top. `None` if it doesn't
    /// before `to`. Only asked where `along` knows.
    fn reach(
        &self,
        _ray: &Ray,
        _to: f64,
        _of: Spectrum,
        _more: f64,
        _sum: f64,
        _l: &Wavelengths,
    ) -> Option<f64> {
        None
    }
    /// How light turns: (per steradian, density of `turn`). `wo` and `wi` point
    /// away, as in `Material`, so straight on is `wi == -wo`. Integrates to 1
    /// over `wi` at each wavelength.
    fn turned(&self, p: Vec3, wo: Vec3, wi: Vec3, l: &Wavelengths) -> (Spectrum, f64);
    /// Never a delta lobe and never `dispersive`: the density is the same for all
    /// wavelengths, and what differs between them goes into `weight`.
    fn turn(&self, p: Vec3, wo: Vec3, l: &Wavelengths, rng: &mut Rng) -> Scatter;
    /// The medium itself, for vector and GPU versions of some kinds.
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        None
    }
}
/// How much light is turned and lost per metre, and `glow`, what is given off:
/// radiance per metre.
#[derive(Clone, Copy, Debug)]
pub struct Stuff {
    pub scatter: Spectrum,
    pub absorb: Spectrum,
    pub glow: Spectrum,
}
impl Stuff {
    pub const NOTHING: Stuff =
        Stuff { scatter: Spectrum::ZERO, absorb: Spectrum::ZERO, glow: Spectrum::ZERO };
    /// What no longer goes straight on.
    pub fn taken(&self) -> Spectrum {
        self.scatter + self.absorb
    }
}
impl Add for Stuff {
    type Output = Stuff;
    fn add(self, o: Stuff) -> Stuff {
        Stuff {
            scatter: self.scatter + o.scatter,
            absorb: self.absorb + o.absorb,
            glow: self.glow + o.glow,
        }
    }
}

/// Light arriving from beyond all shapes. `sample` returns (direction, pdf).
pub trait Environment: Send + Sync {
    fn radiance(&self, ray: &Ray, l: &Wavelengths) -> Spectrum;
    /// `radiance` for eight rays, or those whose bits are set in `on`, where
    /// that is quicker than one by one. The same bits.
    fn radiances(&self, rays: &[Ray; 8], l: &[Wavelengths; 8], on: u32) -> [Spectrum; 8] {
        std::array::from_fn(|k| {
            if on >> k & 1 == 1 {
                self.radiance(&rays[k], &l[k])
            } else {
                Spectrum::ZERO
            }
        })
    }
    fn sample(&self, from: Vec3, time: f64, rng: &mut Rng) -> Option<(Vec3, f64)>;
    fn pdf(&self, from: Vec3, dir: Vec3, time: f64) -> f64;
    /// False if `sample` never finds anything and `pdf` is always zero.
    fn samples(&self) -> bool {
        true
    }
    /// How bright it is to a ray straight from the camera, for each unit of the
    /// light it casts. Anything but 1 is a lie, told on purpose.
    fn seen(&self) -> f64 {
        1.0
    }
}

/// `film` is in [0,1)², origin top left. `weight` carries lens throughput.
pub trait Camera: Send + Sync {
    fn ray(&self, film: [f64; 2], l: &Wavelengths, rng: &mut Rng) -> Option<(Ray, f64)>;
    /// The reverse of `ray`, for light traced towards the camera: how a point
    /// is seen through one lens point, drawn as `ray` draws it. `None` when the
    /// point is out of view, or always, if the lens cannot be run backwards.
    /// `film` may fall outside the frame.
    fn connect(
        &self,
        _p: Vec3,
        _time: f64,
        _l: &Wavelengths,
        _rng: &mut Rng,
    ) -> Option<Connection> {
        None
    }
    /// Whether `connect` works, so light tracing is worth starting.
    fn connects(&self) -> bool {
        false
    }
    /// Whether `ray` and `connect` depend on the hero wavelength, as through
    /// real glass. Paths then carry that one alone, which costs colour noise.
    fn disperses(&self) -> bool {
        false
    }
    /// The camera itself, for a tracer with vector versions of some kinds.
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        None
    }
    /// When the shutter is open, in seconds.
    fn shutter(&self) -> (f64, f64) {
        (0.0, 0.0)
    }
}

/// `weight` is the weight `ray` would return times the film area (the whole
/// frame has area 1) that one steradian at the lens point covers. For a pinhole
/// with half sizes a, b at unit distance that is 1 / (4·a·b·cos³θ).
#[derive(Clone, Copy, Debug)]
pub struct Connection {
    pub film: [f64; 2],
    pub lens: Vec3,
    pub weight: f64,
}

/// Linear CIE XYZ (scaled as `Wavelengths::to_xyz`), row major, top left first,
/// plus the variance of the mean Y. With another `Sensor`, `xyz` holds its raw channels.
#[derive(Clone, Debug)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub xyz: Vec<[f32; 3]>,
    pub variance_y: Vec<f32>,
    pub samples: u32,
}

/// Noise-free guides for a denoiser, from the first surface that is not a
/// mirror or clear glass. `albedo` is XYZ with white at Y = 1; misses are zero.
#[derive(Clone, Debug, Default)]
pub struct Guides {
    pub albedo: Vec<[f32; 3]>,
    pub normal: Vec<[f32; 3]>,
    /** Path length, metres. */
    pub depth: Vec<f32>,
    /// Light that too few paths brought to be sure of, by pixel: channels and
    /// variance. To be left out before noise is removed, which would smear it.
    pub rare: Vec<(u32, [f32; 4])>,
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Any sample number may come up, the last of all as well.
    #[test]
    fn a_tape_plays_what_was_to_come() {
        for (sample, used) in [(0, 0), (7, 3), (u32::MAX, 0), (u32::MAX - 1, 60), (12, 70)] {
            let mut a = Rng::stratified(1, 2, 3, sample);
            for _ in 0..used {
                a.f64();
            }
            let mut b = Rng::play(&a.clone().record());
            for i in 0..100 {
                if i % 3 == 0 {
                    assert_eq!(a.pair(), b.pair());
                } else {
                    assert_eq!(a.f64(), b.f64());
                }
            }
        }
    }
    #[test]
    fn rng_is_keyed_and_uniform() {
        assert_eq!(Rng::new(1, 2, 3, 4).next_u64(), Rng::new(1, 2, 3, 4).next_u64());
        assert_ne!(Rng::new(1, 2, 3, 4).next_u64(), Rng::new(1, 2, 4, 3).next_u64());
        let n = 100_000;
        let mean = (0..n).map(|p| Rng::new(0, 0, p, 0).f64()).sum::<f64>() / n as f64;
        assert!((mean - 0.5).abs() < 0.005, "{mean}");
    }
    #[test]
    fn skipping_to_a_sample_is_starting_at_it() {
        let mut a = Rng::stratified(5, 6, 7, 8);
        a.skip_to(1234);
        let mut b = Rng::stratified(5, 6, 7, 1234);
        for _ in 0..80 {
            assert_eq!(a.pair(), b.pair());
        }
    }
    #[test]
    fn wavelengths_stay_in_range() {
        for i in 0..1000 {
            assert!(Wavelengths::sample(i as f64 / 1000.0)
                .0
                .iter()
                .all(|&l| (LAMBDA_MIN..LAMBDA_MAX).contains(&l)));
        }
    }
    #[test]
    fn wavelength_density_integrates_to_one() {
        let n = 47_000;
        let sum: f64 =
            (0..n).map(|i| Wavelengths::pdf(LAMBDA_MIN + (i as f64 + 0.5) * 0.01) * 0.01).sum();
        assert!((sum - 1.0).abs() < 1e-3, "{sum}");
    }
    #[test]
    fn flat_unit_radiance_has_unit_luminance() {
        let n = 20_000;
        let mut m = [0.0; 3];
        for i in 0..n {
            let x = Wavelengths::sample((i as f64 + 0.5) / n as f64).to_xyz(Spectrum::ONE);
            for j in 0..3 {
                m[j] += x[j] / n as f64;
            }
        }
        assert!(m.iter().all(|v| (v - 1.0).abs() < 2e-3), "{m:?}");
    }
    #[test]
    fn stratified_points_fill_every_elementary_interval() {
        // 64 samples: each of the 64 cells of every 2^a by 2^b grid holds one.
        for pixel in 0..20 {
            let mut skip = 0;
            while skip < 5 {
                let pts: Vec<[f64; 2]> = (0..64)
                    .map(|s| {
                        let mut r = Rng::stratified(7, 0, pixel, s);
                        for _ in 0..skip {
                            r.f64();
                        }
                        r.pair()
                    })
                    .collect();
                for a in 0..=6 {
                    let (w, h) = (1usize << a, 1usize << (6 - a));
                    let mut seen = [false; 64];
                    for p in &pts {
                        seen[(p[0] * w as f64) as usize * h + (p[1] * h as f64) as usize] = true;
                    }
                    assert!(seen.iter().all(|&x| x), "pixel {pixel} dim {skip} grid {w}x{h}");
                }
                skip += 1;
            }
        }
    }
    #[test]
    fn second_dimension_matches_its_definition() {
        // Column k of the generator is row k of Pascal's triangle mod 2.
        let slow = |mut i: u32| {
            let (mut v, mut col) = (0, 1u32);
            while i != 0 {
                if i & 1 != 0 {
                    v ^= col;
                }
                col ^= col << 1;
                i >>= 1;
            }
            v
        };
        for k in 0..5000u32 {
            let i = k.wrapping_mul(0x9E37_79B9);
            assert_eq!(sobol1_reversed(i), slow(i), "{i:x}");
        }
    }
    #[test]
    fn stratified_dimensions_are_uncorrelated() {
        let n = 4096;
        let c: f64 = (0..n)
            .map(|s| {
                let mut r = Rng::stratified(3, 0, 9, s);
                (r.f64() - 0.5) * (r.f64() - 0.5) * 12.0
            })
            .sum::<f64>()
            / n as f64;
        assert!(c.abs() < 0.05, "{c}");
    }
}
