//! Eight of everything: vectors in space, random numbers, curves, sines.
//! Each does what its scalar namesake in `spectra` does, to f32's last digits,
//! with nothing but +, -, *, /, square roots and whole-number steps, so every
//! machine gets the same bits.

use spectra::{Rng, SpectralFn, Strat, Vec3, LAMBDA_MIN};
use std::ops::{Add, Mul, Neg, Sub};
pub use trace::wide::{F32, LANES, M32, U32, U64};

#[inline(always)]
pub fn all(v: f32) -> F32 {
    F32::splat(v)
}

#[derive(Clone, Copy)]
pub struct V3 {
    pub x: F32,
    pub y: F32,
    pub z: F32,
}

#[inline(always)]
pub fn v3(x: F32, y: F32, z: F32) -> V3 {
    V3 { x, y, z }
}

impl V3 {
    #[inline(always)]
    pub fn of(f: impl Fn(usize) -> Vec3) -> V3 {
        let v: [[f32; 3]; LANES] = std::array::from_fn(|i| f(i).to_array().map(|c| c as f32));
        v3(F32::of(|i| v[i][0]), F32::of(|i| v[i][1]), F32::of(|i| v[i][2]))
    }
    #[inline(always)]
    pub fn dot(self, o: V3) -> F32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    #[inline(always)]
    pub fn normalized(self) -> V3 {
        self * (all(1.0) / self.dot(self).sqrt())
    }
    #[inline(always)]
    pub fn flip(self, s: F32) -> V3 {
        v3(self.x.flip(s), self.y.flip(s), self.z.flip(s))
    }
    #[inline(always)]
    pub fn pick(m: M32, yes: V3, no: V3) -> V3 {
        v3(m.pick(yes.x, no.x), m.pick(yes.y, no.y), m.pick(yes.z, no.z))
    }
    #[inline(always)]
    pub fn store(self) -> [Vec3; LANES] {
        let (x, y, z) = (self.x.store().0, self.y.store().0, self.z.store().0);
        std::array::from_fn(|i| spectra::vec3(x[i] as f64, y[i] as f64, z[i] as f64))
    }
}
impl Add for V3 {
    type Output = V3;
    #[inline(always)]
    fn add(self, o: V3) -> V3 {
        v3(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}
impl Sub for V3 {
    type Output = V3;
    #[inline(always)]
    fn sub(self, o: V3) -> V3 {
        v3(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}
impl Mul<F32> for V3 {
    type Output = V3;
    #[inline(always)]
    fn mul(self, s: F32) -> V3 {
        v3(self.x * s, self.y * s, self.z * s)
    }
}
impl Neg for V3 {
    type Output = V3;
    #[inline(always)]
    fn neg(self) -> V3 {
        v3(-self.x, -self.y, -self.z)
    }
}

/// Orthonormal frame with `n` as local z.
#[derive(Clone, Copy)]
pub struct Basis {
    s: V3,
    t: V3,
    pub n: V3,
}
impl Basis {
    #[inline(always)]
    pub fn around(n: V3) -> Basis {
        let sign = all(1.0).flip(n.z);
        let a = all(-1.0) / (sign + n.z);
        let b = n.x * n.y * a;
        Basis {
            s: v3(all(1.0) + sign * n.x * n.x * a, sign * b, -(sign * n.x)),
            t: v3(b, sign + n.y * n.y * a, -n.y),
            n,
        }
    }
    #[inline(always)]
    pub fn local(&self, v: V3) -> V3 {
        v3(v.dot(self.s), v.dot(self.t), v.dot(self.n))
    }
    #[inline(always)]
    pub fn world(&self, v: V3) -> V3 {
        self.s * v.x + self.t * v.y + self.n * v.z
    }
}

/// Sine and cosine of a whole turn times `u`, for `u` from 0 to 1.
#[inline(always)]
pub fn turn(u: F32) -> (F32, F32) {
    let x = u * all(4.0);
    let q = (x + all(0.5)).whole();
    // At most an eighth of a turn, in radians.
    let a = (x - q.float()) * all(std::f32::consts::FRAC_PI_2);
    let a2 = a * a;
    let s = a
        * (all(1.0)
            + a2 * (all(-1.0 / 6.0)
                + a2 * (all(1.0 / 120.0) + a2 * (all(-1.0 / 5040.0) + a2 * all(1.0 / 362880.0)))));
    let c = all(1.0)
        + a2 * (all(-0.5)
            + a2 * (all(1.0 / 24.0) + a2 * (all(-1.0 / 720.0) + a2 * all(1.0 / 40320.0))));
    let odd = all(0.5).lt((q & U32::splat(1)).float());
    let (s, c) = (odd.pick(c, s), odd.pick(s, c));
    let sign = |q: U32| all(1.0) - (q & U32::splat(2)).float();
    (s * sign(q), c * sign(q + U32::splat(1)))
}

/// Natural logarithm of positive numbers.
#[inline(always)]
pub fn ln(x: F32) -> F32 {
    // x = m·2ᵉ with m from √½ to √2.
    let half = U32::splat(0x3f35_04f3);
    let up = x.raw() + U32::splat(0x3f80_0000 - 0x3f35_04f3);
    let e = up.shr::<23>().float() - all(127.0);
    let m = ((up & U32::splat(0x007f_ffff)) + half).real();
    let s = (m - all(1.0)) / (m + all(1.0));
    let s2 = s * s;
    let tail =
        s2 * (all(1.0 / 3.0) + s2 * (all(1.0 / 5.0) + s2 * (all(1.0 / 7.0) + s2 * all(1.0 / 9.0))));
    e * all(std::f32::consts::LN_2) + all(2.0) * (s + s * tail)
}

/// Eight generators at once, giving the numbers that `Rng` would.
#[derive(Clone, Copy)]
pub struct Dice {
    key: U64,
    state: U64,
    /** bits in opposite order */
    sample: U32,
    dim: U32,
    plain: M32,
}

const GOLDEN: u64 = 0x9E37_79B9_7F4A_7C15;
#[inline(always)]
fn mix(z: U64) -> U64 {
    let z = (z ^ z.shr::<30>()) * U64::splat(0xBF58_476D_1CE4_E5B9);
    let z = (z ^ z.shr::<27>()) * U64::splat(0x94D0_49BB_1331_11EB);
    z ^ z.shr::<31>()
}
#[inline(always)]
fn owen(x: U32, seed: U32) -> U32 {
    let x = x ^ (x * U32::splat(0x3d20_adea));
    let x = (x + seed) * (seed.shr::<16>() | U32::splat(1));
    let x = x ^ (x * U32::splat(0x0552_6c56));
    x ^ (x * U32::splat(0x53a2_2864))
}
#[inline(always)]
fn sobol1(i: U32) -> U32 {
    let v = i ^ i.shr::<16>();
    let v = v ^ (v & U32::splat(0xFF00_FF00)).shr::<8>();
    let v = v ^ (v & U32::splat(0xF0F0_F0F0)).shr::<4>();
    let v = v ^ (v & U32::splat(0xCCCC_CCCC)).shr::<2>();
    v ^ (v & U32::splat(0xAAAA_AAAA)).shr::<1>()
}

impl Dice {
    #[inline(always)]
    pub fn of(f: impl Fn(usize) -> Throw) -> Dice {
        let t: [Throw; LANES] = std::array::from_fn(f);
        let dim = U32::of(|i| t[i].dim);
        Dice {
            key: U64::of(|i| t[i].key),
            state: U64::of(|i| t[i].state),
            sample: U32::of(|i| t[i].sample),
            dim,
            plain: !dim.float().lt(all(64.0)),
        }
    }
    #[inline(always)]
    pub fn store(self) -> [Throw; LANES] {
        let (key, state, sample, dim) =
            (self.key.store(), self.state.store(), self.sample.store().0, self.dim.store().0);
        std::array::from_fn(|i| Throw {
            key: key[i],
            state: state[i],
            sample: sample[i],
            dim: dim[i],
        })
    }
    /// The next dimension: the shuffled index of the sample, and two seeds.
    #[inline(always)]
    fn next(&mut self) -> (U32, U32, U32) {
        self.dim = self.dim + U32::splat(1);
        let h = mix(self.key ^ (U64::widen(self.dim) * U64::splat(GOLDEN)));
        let (a, b) = mix(h + U64::splat(GOLDEN)).halves();
        (owen(self.sample, h.low()).reverse(), a, b)
    }
    /// Replaces the numbers of lanes whose pattern has run out.
    #[cold]
    #[inline(never)]
    fn beyond<const N: usize>(&mut self, got: [F32; N]) -> [F32; N] {
        let (mut t, mut out) = (self.store(), got.map(|v| v.store()));
        for i in (0..LANES).filter(|i| self.plain.bits() >> i & 1 == 1) {
            t[i].dim -= 1;
            let mut rng = t[i].rng();
            for v in &mut out {
                v.0[i] = (rng.next_u64() >> 40) as f32 / (1u32 << 24) as f32;
            }
            t[i].state = rng.state;
        }
        *self = Dice::of(|i| t[i]);
        out.map(|v| F32::load(&v))
    }
    #[inline(always)]
    fn settle<const N: usize>(&mut self, got: [F32; N]) -> [F32; N] {
        let got = if self.plain.any() { self.beyond(got) } else { got };
        self.plain = !self.dim.float().lt(all(64.0));
        got
    }
    #[inline(always)]
    pub fn one(&mut self) -> F32 {
        let (i, a, _) = self.next();
        self.settle([owen(i, a).reverse().unit()])[0]
    }
    #[inline(always)]
    pub fn pair(&mut self) -> [F32; 2] {
        let (i, a, b) = self.next();
        self.settle([owen(i, a).reverse().unit(), owen(sobol1(i), b).reverse().unit()])
    }
}

/// A generator taken apart. One without a pattern counts as one that ran out.
#[derive(Clone, Copy, Debug, Default)]
pub struct Throw {
    pub key: u64,
    pub state: u64,
    pub sample: u32,
    pub dim: u32,
}
impl Throw {
    pub fn of(r: &Rng) -> Throw {
        match r.strat {
            Some(s) => {
                Throw { key: s.key, state: r.state, sample: s.sample.reverse_bits(), dim: s.dim }
            }
            None => Throw { key: 0, state: r.state, sample: 0, dim: 64 },
        }
    }
    pub fn rng(&self) -> Rng {
        Rng {
            state: self.state,
            strat: Some(Strat { key: self.key, sample: self.sample.reverse_bits(), dim: self.dim }),
        }
    }
}

/// A function of wavelength, read off every nanometre and straight in between.
#[derive(Clone)]
pub struct Curve(Box<[[f32; 2]; Curve::N]>);
impl Curve {
    const N: usize = 471;
    pub fn new(f: impl Fn(f64) -> f64) -> Curve {
        let v: Vec<f32> = (0..=Self::N).map(|i| f(LAMBDA_MIN + i as f64) as f32).collect();
        // Each value beside the step to the next.
        Curve(Box::new(std::array::from_fn(|i| {
            [v[i], if i + 1 < Self::N { v[i + 1] - v[i] } else { 0.0 }]
        })))
    }
    pub fn of(f: &dyn SpectralFn) -> Curve {
        Curve::new(|nm| f.at(nm))
    }
    #[inline(always)]
    pub fn at(&self, w: &Waves) -> F32 {
        w.read(|_| self)
    }
}

/// Eight wavelengths as places in a `Curve`.
#[derive(Clone, Copy)]
pub struct Waves {
    place: U32,
    rest: F32,
}
impl Waves {
    #[inline(always)]
    pub fn of(nm: F32) -> Waves {
        let x = nm - all(LAMBDA_MIN as f32);
        let place = x.whole();
        Waves { place, rest: x - place.float() }
    }
    /// Reads a curve of its own for every lane.
    #[inline(always)]
    pub fn read<'a>(&self, curve: impl Fn(usize) -> &'a Curve) -> F32 {
        let i = self.place.store().0;
        let p: [[f32; 2]; LANES] =
            std::array::from_fn(|k| curve(k).0[(i[k] as usize).min(Curve::N - 1)]);
        F32::of(|k| p[k][0]) + F32::of(|k| p[k][1]) * self.rest
    }
}

/// Knots at mu = (i / last)², as `look::ggx::Loss` keeps them.
#[derive(Clone)]
pub struct Loss {
    knots: Vec<[f32; 2]>,
    pub mean: f32,
}
impl Loss {
    pub fn of(l: &look::ggx::Loss) -> Loss {
        let k = l.knots();
        Loss {
            knots: (0..k.len() - 1).map(|i| [k[i] as f32, (k[i + 1] - k[i]) as f32]).collect(),
            mean: l.mean as f32,
        }
    }
    #[inline(always)]
    pub fn at(&self, mu: F32) -> F32 {
        Loss::read(|_| self, mu)
    }
    /// Reads a table of its own for every lane; all have as many knots.
    #[inline(always)]
    pub fn read<'a>(table: impl Fn(usize) -> &'a Loss, mu: F32) -> F32 {
        let last = table(0).knots.len();
        let x = mu.max(all(0.0)).min(all(1.0)).sqrt() * all(last as f32);
        let i = x.whole().store().0;
        let p: [([f32; 2], f32); LANES] = std::array::from_fn(|k| {
            let i = (i[k] as usize).min(last - 1);
            (table(k).knots[i], i as f32)
        });
        F32::of(|k| p[k].0[0]) + F32::of(|k| p[k].0[1]) * (x - F32::of(|k| p[k].1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dice_fall_as_the_generators_do() {
        let mut one: Vec<Rng> = (0..LANES as u32)
            .map(|i| {
                if i == 5 {
                    Rng::new(3, 1, 9, i)
                } else {
                    Rng::stratified(7, 2, i as u64 * 31, i * 1001)
                }
            })
            .collect();
        for _ in 0..3 {
            one[2].f64();
        }
        let mut many = Dice::of(|i| Throw::of(&one[i]));
        for round in 0..90 {
            let (a, b) = if round % 3 == 0 {
                (many.one().store().0, None)
            } else {
                let [a, b] = many.pair();
                (a.store().0, Some(b.store().0))
            };
            for i in 0..LANES {
                let want = if b.is_none() { [one[i].f64(), 0.0] } else { one[i].pair() };
                let got = [a[i] as f64, b.map_or(0.0, |b| b[i] as f64)];
                assert!(
                    (0..2).all(|k| want[k] - got[k] >= 0.0 && want[k] - got[k] < 6e-8),
                    "round {round} lane {i}: {got:?} for {want:?}"
                );
            }
            if round % 7 == 0 {
                let t = many.store();
                many = Dice::of(|i| Throw::of(&t[i].rng()));
            }
        }
    }
    #[test]
    fn logarithms_are_logarithms() {
        for k in 0..20_000 {
            let x = 1.4f32.powf((k % 200) as f32 - 100.0) * (1.0 + k as f32 * 1e-5);
            let (got, want) = (ln(all(x)).store().0[3] as f64, (x as f64).ln());
            assert!((got - want).abs() < 1.2e-7 * want.abs().max(1.0), "ln {x}: {got} for {want}");
        }
    }
    #[test]
    fn turns_are_sines_and_cosines() {
        for k in 0..4000 {
            let u: [f32; LANES] = std::array::from_fn(|i| (k * LANES + i) as f32 / 32000.0);
            let (s, c) = turn(F32::of(|i| u[i]));
            for i in 0..LANES {
                let (ws, wc) = (u[i] as f64 * std::f64::consts::TAU).sin_cos();
                assert!(
                    (s.store().0[i] as f64 - ws).abs() < 2.5e-7
                        && (c.store().0[i] as f64 - wc).abs() < 2.5e-7,
                    "{}",
                    u[i]
                );
            }
        }
    }
}
