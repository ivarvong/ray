//! Rays, wavelengths and random numbers.

use super::*;
use kernel::bundle;

bundle! { pub(super) struct Ray { o: V3, d: V3, time: Time } }
bundle! { pub(super) struct Near { t: F, prim: U, u: F, v: F, what: U } }
bundle! { pub(super) struct Hit { t: F, p: V3, ng: V3, ns: V3, material: U, lamp: U, caster: U, /** how far to step off the surface */ step: F } }
pub(super) type S4 = [F; 4];
bundle! {
    /// Four wavelengths, in nanometres from the start of the curves on.
    pub(super) struct Lanes { past: S4 }
}

pub(super) fn vec_u(b: &Input<U>, at: U) -> V3 {
    v3(b.at(at).float_bits(), b.at(at + 1).float_bits(), b.at(at + 2).float_bits())
}
pub(super) fn vec_f(b: &Input<F>, at: impl Into<U>) -> V3 {
    let at = at.into();
    v3(b.at(at), b.at(at + 1), b.at(at + 2))
}
pub(super) fn map(a: S4, g: impl Fn(F) -> F) -> S4 {
    a.map(g)
}
pub(super) fn zip(a: S4, b: S4, g: impl Fn(F, F) -> F) -> S4 {
    std::array::from_fn(|i| g(a[i], b[i]))
}
pub(super) fn all(v: impl Into<F>) -> S4 {
    let v = v.into();
    [v; 4]
}
pub(super) fn mean(a: S4) -> F {
    (a[0] + a[1] + a[2] + a[3]) * 0.25
}
pub(super) fn largest(a: S4) -> F {
    a[0].max(a[1]).max(a[2].max(a[3]))
}

impl Lanes {
    /// The curve that starts at word `start` of `of`, at these.
    pub(super) fn read(self, of: &Input<F>, start: U) -> S4 {
        self.past.map(|x| {
            let i = x.to_u().min(CURVE - 2);
            let a = of.at(start + i);
            a + (of.at(start + i + 1) - a) * (x - i.to_f())
        })
    }
    pub(super) fn curve(self, start: U) -> S4 {
        self.read(&TABLES, start)
    }
    /// One over the density of these wavelengths, 0.00394 / cosh²(0.0072 (nm - 538)), and how many they are.
    fn worth(self) -> S4 {
        self.past.map(|x| {
            let e = exp(0.0072 * (x - (538.0 - 360.0)));
            let cosh = 0.5 * (e + 1.0 / e);
            cosh * cosh * (0.25 / 0.003_939_804_2)
        })
    }
    /// `v` for each nanometre.
    pub(super) fn per_nm(self, v: S4) -> S4 {
        zip(v, self.worth(), |v, w| v * w)
    }
    /// Colours of light at these wavelengths.
    pub(super) fn xyz<const N: usize>(self, light: [S4; N]) -> [[F; 3]; N] {
        let (w, c): (S4, [S4; 3]) =
            (self.worth(), std::array::from_fn(|c| self.curve(u(c as u32 * CURVE))));
        let c = c.map(|c| zip(c, w, |c, w| c * w));
        light.map(|v| c.map(|c| v[0] * c[0] + v[1] * c[1] + v[2] * c[2] + v[3] * c[3]))
    }
    /// The first wavelength four times, once a path has split its colours.
    pub(super) fn hero(self, only: B) -> Lanes {
        Lanes { past: self.past.map(|x| select(only, self.past[0], x)) }
    }
}

// Random numbers: Owen-scrambled Sobol points, as in `spectra::Rng`, but each
// draw is a pure function of the pixel, the sample and the place it is for.

pub(super) fn mix(x: U) -> U {
    call(
        "mix",
        |x: U| {
            let x = (x ^ (x >> 16)) * 0x85EB_CA6B;
            let x = (x ^ (x >> 13)) * 0xC2B2_AE35;
            x ^ (x >> 16)
        },
        x,
    )
}
pub(super) fn owen(x: U, seed: U) -> U {
    call(
        "owen",
        |(x, seed): (U, U)| {
            let x = x ^ (x * 0x3D20_ADEA);
            let x = (x + seed) * ((seed >> 16) | 1);
            let x = x ^ (x * 0x0552_6C56);
            x ^ (x * 0x53A2_2864)
        },
        (x, seed),
    )
}
/// 24 bits, so never 1.
pub(super) fn unit(x: U) -> F {
    (x >> 8).to_f() * (1.0 / 16_777_216.0)
}

bundle! { pub(super) struct Rng { key: U, /** bits reversed */ sample: U, /** first draw of this bounce */ at: U } }
impl Rng {
    pub(super) fn new(seed: U, pixel: U, sample: U) -> Rng {
        Rng {
            key: mix(mix(seed + 0x9E37_79B9) ^ (pixel * 0x9E37_79B1)),
            sample: sample.reverse_bits(),
            at: u(0),
        }
    }
    pub(super) fn pair(self, slot: u32) -> (F, F) {
        let (a, b) = self.raw(slot);
        (unit(a), unit(b))
    }
    fn raw(self, slot: u32) -> (U, U) {
        call(
            "draw",
            |(key, sample, dim): (U, U, U)| {
                let h = mix(key ^ (dim * 0x8DA6_B343));
                let i = owen(sample, h).reverse_bits();
                // The second Sobol dimension by halves (Ahmed 2024).
                let v = i ^ (i & 0xFFFF_0000) >> 16;
                let v = v ^ (v & 0xFF00_FF00) >> 8;
                let v = v ^ (v & 0xF0F0_F0F0) >> 4;
                let v = v ^ (v & 0xCCCC_CCCC) >> 2;
                let v = v ^ (v & 0xAAAA_AAAA) >> 1;
                let g = mix(h + 0x9E37_79B9);
                (owen(i, g).reverse_bits(), owen(v, mix(g + 0x9E37_79B9)).reverse_bits())
            },
            (self.key, self.sample, self.at + slot),
        )
    }
    pub(super) fn one(self, slot: u32) -> F {
        self.pair(slot).0
    }
    /// All 32 bits of `one`.
    pub(super) fn bits(self, slot: u32) -> U {
        self.raw(slot).0
    }
    /// All 32 bits of the other of `pair`.
    pub(super) fn other_bits(self, slot: u32) -> U {
        self.raw(slot).1
    }
}
