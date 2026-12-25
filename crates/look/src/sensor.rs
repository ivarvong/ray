//! Exposure in camera units and the grade from scene light to display.
//!
//! The grade, in order, every step a pure function:
//! 1. white balance (Bradford) from the scene's white to D65
//! 2. exposure: a grey card metered at the set ISO, shutter and f-stop is 0.18
//! 3. linear Rec.2020, where a hot light desaturates towards white as film does
//! 4. the tone curve below, per channel
//! 5. to display primaries, pulling what falls outside towards its own grey
//! 6. for light nearly as pure as one wavelength, `Pure`: a way to white that
//!    keeps the hue, which steps 3 to 5 bend
//! 7. the display's transfer curve
use crate::color::{
    adapt, inverse, luminance_unit, matmul, mul, white, Mat3, Primaries, Rgb, Xyz, D65,
};
use spectra::Frame;

/// The three dials of a camera.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Exposure {
    pub iso: f64,
    /** seconds */
    pub shutter: f64,
    pub f_stop: f64,
    /** extra stops */
    pub stops: f64,
}

impl Exposure {
    pub fn new(iso: f64, shutter: f64, f_stop: f64) -> Self {
        Self { iso, shutter, f_stop, stops: 0.0 }
    }
    /// Luminance (cd/m²) rendered as mid grey. ISO 2720 reflected-light
    /// meters: L = K·N²/(t·S), K = 12.5.
    pub fn grey_luminance(&self) -> f64 {
        12.5 * self.f_stop.powi(2) / (self.shutter * self.iso)
    }
    /// Luminance where a real sensor clips: ISO 12232 saturation speed, lens
    /// transmission and vignetting q = 0.65, so 78/(q·S)·N²/t.
    pub fn clip_luminance(&self) -> f64 {
        78.0 / (0.65 * self.iso) * self.f_stop.powi(2) / self.shutter
    }
    pub fn gain(&self) -> f64 {
        0.18 / self.grey_luminance() * self.stops.exp2()
    }
}

/// y = m·(x/(x + s))^g, then a toe y²/(y + t).
///
/// The first part is the Naka–Rushton response used for film and vision, the
/// second a flare term that settles the blacks; ACES 2.0 uses the same pair.
/// `s` and `m` are solved so that 0.18 lands on `grey` and `white` on 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tone {
    m: f64,
    s: f64,
    contrast: f64,
    toe: f64,
}

impl Tone {
    /// `contrast` 1.0 is soft, 1.5 is punchy. `white` is the scene value that
    /// reaches display white.
    pub fn new(contrast: f64, white: f64, grey: f64, toe: f64) -> Self {
        let before_toe = |y: f64| 0.5 * (y + (y * y + 4.0 * y * toe).sqrt());
        let (g, w) = (before_toe(grey), before_toe(1.0));
        // (0.18/(0.18+s) · (white+s)/white)^c = g/w
        let r = (g / w).powf(1.0 / contrast);
        let s = 0.18 * white * (1.0 - r) / (white * r - 0.18);
        assert!(s > 0.0, "white is too low for this contrast");
        Self { m: w * ((white + s) / white).powf(contrast), s, contrast, toe }
    }
    pub fn at(&self, x: f64) -> f64 {
        let y = self.m * (x.max(0.0) / (x.max(0.0) + self.s)).powf(self.contrast);
        (if y > 0.0 { y * y / (y + self.toe) } else { 0.0 }).min(1.0)
    }
}

impl Default for Tone {
    /// About 6.5 stops above grey before white, a gentle shoulder.
    fn default() -> Self {
        Self::new(1.35, 16.0, 0.11, 0.015)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    /** sRGB, for PNG */
    Srgb,
    /** Rec.709 with BT.1886 gamma 2.4, for video */
    Rec709,
}

impl Display {
    pub fn encode(self, v: f64) -> f64 {
        match self {
            Display::Srgb if v <= 0.003_130_8 => 12.92 * v,
            Display::Srgb => 1.055 * v.powf(1.0 / 2.4) - 0.055,
            Display::Rec709 => v.powf(1.0 / 2.4),
        }
    }
}

/// What becomes of light nearly as pure as one wavelength, such as a prism or
/// a laser throws. All other light comes out the same either way, to the bit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hue {
    /// keeps its hue and drifts to white as it gets brighter
    #[default]
    Kept,
    /// each channel on its own: strong violet turns magenta, and strong green yellow
    Bent,
}

/// Everything between a frame of light and a picture.
#[derive(Clone, Copy, Debug)]
pub struct Grade {
    pub exposure: Exposure,
    /** CIE xy of what should look white */
    pub white: [f64; 2],
    pub tone: Tone,
    pub hue: Hue,
    pub display: Display,
}

impl Grade {
    pub fn new(exposure: Exposure) -> Self {
        Self {
            exposure,
            white: D65,
            tone: Tone::default(),
            hue: Hue::default(),
            display: Display::Srgb,
        }
    }

    /// XYZ of a `Frame` in, display RGB out.
    pub fn developer(&self) -> impl Fn(Xyz) -> Rgb + Sync {
        let balance = adapt(white(self.white), white(D65));
        let to_working: Mat3 = matmul(&Primaries::Rec2020.from_xyz(), &balance);
        let to_display = matmul(&Primaries::Rec709.from_xyz(), &Primaries::Rec2020.to_xyz());
        let (gain, tone, display) =
            (self.exposure.gain() * luminance_unit(), self.tone, self.display);
        let pure = (self.hue == Hue::Kept).then(|| Pure::new(tone, to_display));
        move |xyz| {
            let light = mul(&to_working, xyz).map(|v| v * gain);
            let bent = into_gamut(mul(&to_display, light.map(|v| tone.at(v))));
            pure.as_ref().map_or(bent, |p| p.mend(light, bent)).map(|v| display.encode(v))
        }
    }

    pub fn develop(&self, f: &Frame) -> Picture {
        let dev = self.developer();
        Picture {
            width: f.width,
            height: f.height,
            rgb: f.xyz.iter().map(|p| dev(p.map(f64::from)).map(|v| v as f32)).collect(),
        }
    }
}

/// Slide towards the colour's own luminance until every channel fits.
fn into_gamut(c: Rgb) -> Rgb {
    let y = (0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]).clamp(0.0, 1.0);
    let k = c.iter().fold(1.0f64, |k, &v| {
        if v < 0.0 {
            k.min(y / (y - v))
        } else if v > 1.0 {
            k.min((1.0 - y) / (v - y))
        } else {
            k
        }
    });
    c.map(|v| (y + (v - y) * k).clamp(0.0, 1.0))
}

/// The least purity that `Hue::Kept` touches. Purity is 1 less the smallest
/// Rec.2020 channel over the largest: 0 for grey, about 0.9 for the purest
/// paints, 1 and a little more for one wavelength.
pub const PURE: f64 = 0.75;
pub fn purity(light: Rgb) -> f64 {
    let (low, high) = light.iter().fold((f64::INFINITY, 0.0f64), |(l, h), &v| (l.min(v), h.max(v)));
    if high > 0.0 {
        1.0 - low / high
    } else {
        0.0
    }
}

/// The way of pure light to white.
///
/// Tone taken channel by channel stops the strongest channel first, so the
/// others catch up and the hue moves; a channel with nothing in it never does,
/// so the colour can't get to white either. Here some of the strongest channel
/// goes to the others before the tone, next to nothing at grey and nearly all
/// of it seven stops past white. Then the hue is set back to that of the light
/// in Oklab (Ottosson 2020), whose lines of even hue are nearly straight, and
/// what a display can't show loses chroma, not lightness.
///
/// Warm light is left alone: orange to yellow to white is what fire and lamps
/// do as they get hotter, and what everyone expects to see.
struct Pure {
    tone: Tone,
    to_cones: Mat3,
    from_lab: Mat3,
    display_from_cones: Mat3,
}

const XYZ_TO_CONES: Mat3 = [
    [0.8189330101, 0.3618667424, -0.1288597137],
    [0.0329845436, 0.9293118715, 0.0361456387],
    [0.0482003018, 0.2643662691, 0.6338517070],
];
const CONES_TO_LAB: Mat3 = [
    [0.2104542553, 0.7936177850, -0.0040720468],
    [1.9779984951, -2.4285922050, 0.4505937099],
    [0.0259040371, 0.7827717662, -0.8086757660],
];

impl Pure {
    fn new(tone: Tone, to_display: Mat3) -> Self {
        let to_cones = matmul(&XYZ_TO_CONES, &Primaries::Rec2020.to_xyz());
        Self {
            tone,
            to_cones,
            from_lab: inverse(&CONES_TO_LAB),
            display_from_cones: matmul(&to_display, &inverse(&to_cones)),
        }
    }
    fn lab(&self, working: Rgb) -> [f64; 3] {
        mul(&CONES_TO_LAB, mul(&self.to_cones, working).map(f64::cbrt))
    }

    /// `light` in Rec.2020 with grey at 0.18, `bent` as the display would show it.
    fn mend(&self, light: Rgb, bent: Rgb) -> Rgb {
        let pure = rise(purity(light), PURE, 1.0);
        if pure == 0.0 {
            return bent;
        }
        let [_, a, b] = self.lab(light);
        let hue = b.atan2(a).to_degrees();
        let share = pure * (1.0 - warm(hue));
        let chroma = a.hypot(b);
        if share == 0.0 || !(chroma > 0.0 && chroma.is_finite()) {
            return bent;
        }
        let most = light.iter().copied().fold(0.0, f64::max);
        let spill = {
            let k = 0.002 * most;
            k / (1.0 + k)
        };
        let [l, p, q] =
            self.lab(light.map(|v| self.tone.at(v.max(0.0) + (most - v.max(0.0)) * spill)));
        let mut c = p.hypot(q);
        // Displays have a sharp corner at blue: a sixth more chroma from one
        // tenth of a degree to the next. This makes it a slope.
        if (-96.0..-90.0).contains(&hue) {
            c = c.min(l * (0.583 + 0.012 * (hue + 96.0)));
        }
        c /= chroma;
        let kept = self.fit([l, a * c, b * c]);
        std::array::from_fn(|i| bent[i] + (kept[i] - bent[i]) * share)
    }

    /// As much of the chroma as the display can show at this lightness and hue.
    fn fit(&self, [l, a, b]: [f64; 3]) -> Rgb {
        let at = |k: f64| {
            mul(&self.display_from_cones, mul(&self.from_lab, [l, a * k, b * k]).map(|v| v * v * v))
        };
        let fits = |c: Rgb| c.iter().all(|v| (-1e-6..=1.0 + 1e-6).contains(v));
        let whole = at(1.0);
        if fits(whole) {
            return whole.map(|v| v.clamp(0.0, 1.0));
        }
        let (mut low, mut high) = (0.0, 1.0);
        for _ in 0..20 {
            let mid = 0.5 * (low + high);
            if fits(at(mid)) {
                low = mid
            } else {
                high = mid
            }
        }
        at(low).map(|v| v.clamp(0.0, 1.0))
    }
}

/// 0 at `from`, 1 at `to`, level at both ends.
fn rise(x: f64, from: f64, to: f64) -> f64 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
/// 1 for the hues of glowing things, 1200 K and up; degrees in Oklab.
fn warm(hue: f64) -> f64 {
    rise(hue, 15.0, 40.0) * (1.0 - rise(hue, 95.0, 130.0))
}

/// Display-ready pixels, 0..1, already encoded.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub rgb: Vec<[f32; 3]>,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sunny_sixteen() {
        // Full sun on a grey card is close to 4000 cd/m²; f/16 at 1/ISO exposes it.
        let l = Exposure::new(100.0, 1.0 / 100.0, 16.0).grey_luminance();
        assert!((3000.0..4500.0).contains(&l), "{l}");
        let e = Exposure::new(400.0, 1.0 / 48.0, 2.8);
        assert!((e.clip_luminance() / e.grey_luminance() - 9.6).abs() < 1e-9);
        let brighter = Exposure { stops: 1.0, ..e };
        assert!((brighter.gain() / e.gain() - 2.0).abs() < 1e-12);
    }
    #[test]
    fn tone_hits_its_anchors_and_never_turns_back() {
        let t = Tone::default();
        assert!(
            (t.at(0.18) - 0.11).abs() < 1e-9 && (t.at(16.0) - 1.0).abs() < 1e-9 && t.at(0.0) == 0.0
        );
        assert!((0..4000)
            .map(|i| 1e-4 * 1.005f64.powi(i))
            .map(|x| t.at(x))
            .collect::<Vec<_>>()
            .windows(2)
            .all(|w| w[0] <= w[1]));
    }
    #[test]
    fn greys_stay_grey_and_colours_stay_in_range() {
        let g = Grade::new(Exposure::new(100.0, 0.02, 4.0));
        let dev = g.developer();
        let w = white(D65);
        for i in 0..60 {
            let k = 1e-7 * 1.4f64.powi(i);
            let v = dev(w.map(|c| c * k));
            assert!((v[0] - v[1]).abs() < 1e-6 && (v[1] - v[2]).abs() < 1e-6, "{v:?}");
            for nm in (400..700).step_by(10) {
                let c = crate::color::cmf(nm as f64).map(|c| c * k);
                assert!(dev(c).iter().all(|v| (0.0..=1.0).contains(v) && v.is_finite()));
            }
        }
    }

    /// Rec.2020 light, grey at 0.18, through a grade that adds nothing else.
    fn shown(hue: Hue) -> impl Fn(Rgb) -> Rgb {
        let e = Exposure::new(100.0, 0.02, 4.0);
        let dev = Grade { hue, ..Grade::new(e) }.developer();
        let (m, k) = (Primaries::Rec2020.to_xyz(), 1.0 / (e.gain() * luminance_unit()));
        move |light| dev(mul(&m, light.map(|v| v * k)))
    }
    fn hue_of(xyz: Xyz) -> [f64; 2] {
        let [_, a, b] = mul(&CONES_TO_LAB, mul(&XYZ_TO_CONES, xyz).map(f64::cbrt));
        [b.atan2(a).to_degrees(), a.hypot(b)]
    }
    fn screen(rgb: Rgb) -> Xyz {
        mul(
            &Primaries::Rec709.to_xyz(),
            rgb.map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }),
        )
    }
    fn apart(a: f64, b: f64) -> f64 {
        ((a - b + 540.0) % 360.0 - 180.0).abs()
    }
    fn one_wavelength(nm: f64) -> Rgb {
        let c = mul(&Primaries::Rec2020.from_xyz(), crate::color::cmf(nm));
        let m = c.iter().copied().fold(0.0, f64::max);
        c.map(|v| v / m)
    }

    #[test]
    fn strong_pure_light_keeps_its_hue_on_the_way_to_white() {
        let (kept, bent) = (shown(Hue::Kept), shown(Hue::Bent));
        for nm in (430..=560).step_by(10) {
            let light = one_wavelength(nm as f64);
            let goal = hue_of(mul(&Primaries::Rec2020.to_xyz(), light))[0];
            let off = |f: &dyn Fn(Rgb) -> Rgb, k: f64| {
                let [h, c] = hue_of(screen(f(light.map(|v| v * k))));
                if c > 0.02 {
                    apart(h, goal)
                } else {
                    0.0
                }
            };
            let worst = |f: &dyn Fn(Rgb) -> Rgb| {
                (0..14).map(|i| off(f, 0.18 * 1.6f64.powi(i))).fold(0.0, f64::max)
            };
            println!(
                "{nm} nm: off by {:.1} degrees at most, was {:.1}",
                worst(&kept),
                worst(&bent)
            );
            assert!(worst(&kept) < 2.0, "{nm} nm");
            // All the way: no colour is left ten stops past white.
            assert!(kept(light.map(|v| v * 16.0 * 1024.0)).iter().all(|v| *v > 0.99), "{nm} nm");
        }
        assert!(
            apart(
                hue_of(screen(bent(one_wavelength(450.0).map(|v| v * 16.0))))[0],
                hue_of(mul(&Primaries::Rec2020.to_xyz(), one_wavelength(450.0)))[0]
            ) > 30.0
        );
    }

    #[test]
    fn all_other_light_keeps_every_bit() {
        let (kept, bent) = (shown(Hue::Kept), shown(Hue::Bent));
        let mut r = spectra::Rng::new(3, 1, 4, 1);
        let mut pure = 0;
        for _ in 0..100_000 {
            let k = 1e-3 * 1e6f64.powf(r.f64());
            let light = [r.f64() * k, r.f64() * k, r.f64() * k];
            if purity(light) <= PURE {
                assert_eq!(kept(light), bent(light))
            } else {
                pure += 1
            }
        }
        assert!(pure > 10_000);
        // Fire and lamps, as pure as they are.
        for kelvin in [1200.0, 1500.0, 2000.0, 2700.0] {
            let c = mul(
                &Primaries::Rec2020.from_xyz(),
                crate::color::integrate(&crate::color::Blackbody { kelvin }),
            );
            for i in 0..12 {
                let light = c.map(|v| v / c[0] * 0.05 * 2f64.powi(i));
                let (a, b) = (kept(light), bent(light));
                assert!((0..3).all(|j| (a[j] - b[j]).abs() < 0.004), "{kelvin} K: {a:?} {b:?}");
            }
        }
    }

    /// No edge may show where one way takes over from the other, and more light
    /// never looks darker. Steps are distances in Oklab; the eye needs 0.02.
    #[test]
    fn no_steps_from_pure_to_plain_or_from_dark_to_bright() {
        let (kept, bent) = (shown(Hue::Kept), shown(Hue::Bent));
        let lab = |rgb: Rgb| mul(&CONES_TO_LAB, mul(&XYZ_TO_CONES, screen(rgb)).map(f64::cbrt));
        let near = |a: Rgb, b: Rgb| {
            let (a, b) = (lab(a), lab(b));
            (0..3).map(|j| (a[j] - b[j]).powi(2)).sum::<f64>().sqrt()
        };
        let mut worst = [[0.0f64; 2]; 2];
        for nm in (400..=700).step_by(10) {
            let light = one_wavelength(nm as f64);
            for (f, worst) in [&kept as &dyn Fn(Rgb) -> Rgb, &bent].into_iter().zip(&mut worst) {
                for k in [0.18, 1.0, 4.0, 16.0, 64.0] {
                    let at = |white: f64| f(light.map(|v| (v + (1.0 - v) * white) * k));
                    for i in 0..1000 {
                        let w = i as f64 / 1000.0;
                        worst[0] = worst[0].max(near(at(w), at(w + 0.001)));
                    }
                }
                let at = |i: i32| f(light.map(|v| v * 0.01 * 1.02f64.powi(i)));
                for i in 0..600 {
                    worst[1] = worst[1].max(near(at(i), at(i + 1)));
                }
            }
            let at = |i: i32| screen(kept(light.map(|v| v * 0.01 * 1.02f64.powi(i))))[1];
            for i in 0..600 {
                assert!(at(i + 1) > at(i) - 2e-4, "{nm} nm gets darker at step {i}");
            }
        }
        println!(
            "largest steps: towards white {:.4}, was {:.4}; towards bright {:.4}, was {:.4}",
            worst[0][0], worst[1][0], worst[0][1], worst[1][1]
        );
        assert!(worst[0][0] < 0.02 && worst[0][1] < 0.02, "{worst:?}");
    }
}
