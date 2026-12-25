//! Functions chips disagree about, written in the language itself, so they are
//! the same everywhere. Polynomials are from Cephes (S. Moshier) unless noted.

use crate::{bundle, call, f, pick, select, u, F, U};
use std::ops::{Add, Mul, Neg, Sub};

pub const PI: f32 = std::f32::consts::PI;
pub const TAU: f32 = std::f32::consts::TAU;

fn poly(x: F, c: &[f32]) -> F {
    c[1..].iter().fold(f(c[0]), |a, &k| a.fma(x, k))
}

/// Sine and cosine of `t` whole turns, for t in 0 to 1.
pub fn sin_cos_turns(t: F) -> (F, F) {
    call(
        "sin_cos_turns",
        |t: F| {
            let q = (t * 4.0 + 0.5).floor();
            // Exact: t and q/4 share their leading bits.
            let x = (t - q * 0.25) * TAU;
            let z = x * x;
            let s = x + x * z * poly(z, &[-1.951_529_6e-4, 8.332_161e-3, -1.666_665_5e-1]);
            let c =
                1.0 - 0.5 * z + z * z * poly(z, &[2.443_315_7e-5, -1.388_731_6e-3, 4.166_664_6e-2]);
            let n = q.to_u() & 3;
            let odd = (n & 1).eq(1);
            let (a, b) = (select(odd, c, s), select(odd, s, c));
            (select(n.ge(2), -a, a), select(n.eq(1) | n.eq(2), -b, b))
        },
        t,
    )
}

/// The direction of (x, y) in whole turns from the x axis towards y, 0 up to
/// but not including 1; 0 for no direction at all.
pub fn turns_of(x: F, y: F) -> F {
    call(
        "turns_of",
        |(x, y): (F, F)| {
            let (a, b) = (x.abs(), y.abs());
            let t = a.min(b) / a.max(b).max(f32::MIN_POSITIVE);
            let steep = t.gt(0.414_213_56);
            let r = select(steep, (t - 1.0) / (t + 1.0), t);
            let z = r * r;
            let angle = (r + r
                * z
                * poly(z, &[8.053_745e-2, -1.387_768_6e-1, 1.997_771_1e-1, -3.333_295e-1]))
                * (1.0 / TAU)
                + select(steep, f(0.125), f(0.0));
            let angle = select(b.gt(a), 0.25 - angle, angle);
            let angle = select(x.lt(0.0), 0.5 - angle, angle);
            let angle = select(y.lt(0.0), 1.0 - angle, angle);
            select(angle.lt(1.0), angle, f(0.0))
        },
        (x, y),
    )
}

/// 2^n for whole n from -126 to 127.
fn two_to(n: F) -> F {
    ((n + 127.0).to_u() << 23).float_bits()
}

/// e^x. Zero below -87.3, where results would be subnormal.
pub fn exp(x: F) -> F {
    call(
        "exp",
        |x: F| {
            let y = x.clamp(-88.0, 89.0);
            let n = (y * std::f32::consts::LOG2_E + 0.5).floor();
            // ln 2 in two parts, the first short enough that n times it is exact.
            let r = (-n).fma(-2.121_944_4e-4, (-n).fma(0.693_359_4, y));
            let p = poly(
                r,
                &[1.987_569_1e-4, 1.398_2e-3, 8.333_452e-3, 4.166_579_6e-2, 1.666_666_5e-1, 0.5],
            );
            let e = (r * r).fma(p, r) + 1.0;
            let half = (n * 0.5).floor();
            select(x.lt(-87.3), f(0.0), e * two_to(half) * two_to(n - half))
        },
        x,
    )
}

/// Natural logarithm of a normal positive number; -∞ at 0.
pub fn ln(x: F) -> F {
    call(
        "ln",
        |x: F| {
            // x = m·2^e with m from √½ to √2.
            let i = x.bits() + (0x3F80_0000 - 0x3F35_04F3);
            let e = (i >> 23).to_f() - 127.0;
            let m = ((i & 0x007F_FFFF) + 0x3F35_04F3).float_bits() - 1.0;
            let z = m * m;
            let p = poly(
                m,
                &[
                    7.037_683_6e-2,
                    -1.151_461e-1,
                    1.167_699_9e-1,
                    -1.242_014_1e-1,
                    1.424_932_3e-1,
                    -1.666_805_8e-1,
                    2.000_071_5e-1,
                    -2.499_999_4e-1,
                    3.333_333e-1,
                ],
            );
            let y = e.fma(-2.121_944_4e-4, m * z * p) - 0.5 * z;
            select(x.le(0.0), f(f32::NEG_INFINITY), e.fma(0.693_359_4, m + y))
        },
        x,
    )
}

bundle! { pub struct V3 { x: F, y: F, z: F } }
pub fn v3(x: impl Into<F>, y: impl Into<F>, z: impl Into<F>) -> V3 {
    V3 { x: x.into(), y: y.into(), z: z.into() }
}
impl Add for V3 {
    type Output = V3;
    fn add(self, o: V3) -> V3 {
        v3(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}
impl Sub for V3 {
    type Output = V3;
    fn sub(self, o: V3) -> V3 {
        v3(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}
impl Neg for V3 {
    type Output = V3;
    fn neg(self) -> V3 {
        v3(-self.x, -self.y, -self.z)
    }
}
impl<T: Into<F>> Mul<T> for V3 {
    type Output = V3;
    fn mul(self, s: T) -> V3 {
        let s = s.into();
        v3(self.x * s, self.y * s, self.z * s)
    }
}
impl V3 {
    pub fn dot(self, o: V3) -> F {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    pub fn cross(self, o: V3) -> V3 {
        v3(self.y * o.z - self.z * o.y, self.z * o.x - self.x * o.z, self.x * o.y - self.y * o.x)
    }
    pub fn length(self) -> F {
        self.dot(self).sqrt()
    }
    pub fn normalized(self) -> V3 {
        self * (1.0 / self.length())
    }
    pub fn largest(self) -> F {
        self.x.abs().max(self.y.abs()).max(self.z.abs())
    }
    /// Two unit vectors that make a right-handed frame with this one as z (Duff et al. 2017).
    pub fn tangents(self) -> (V3, V3) {
        let s = f(1.0).with_sign(self.z);
        let a = -1.0 / (s + self.z);
        let b = self.x * self.y * a;
        (
            v3(1.0 + s * self.x * self.x * a, s * b, -s * self.x),
            v3(b, s + self.y * self.y * a, -self.y),
        )
    }
}

bundle! {
    /// Two floats added together, about 48 bits. Works only because arithmetic
    /// is exactly rounded and nobody reorders it (Dekker 1971, Knuth).
    pub struct Pair { hi: F, lo: F }
}
fn two_sum(a: F, b: F) -> Pair {
    let s = a + b;
    let t = s - a;
    Pair { hi: s, lo: (a - (s - t)) + (b - t) }
}
/// When |a| ≥ |b|.
fn quick_sum(a: F, b: F) -> Pair {
    let s = a + b;
    Pair { hi: s, lo: b - (s - a) }
}
impl Pair {
    pub fn product(a: F, b: F) -> Pair {
        let p = a * b;
        Pair { hi: p, lo: a.fma(b, -p) }
    }
    pub fn round(self) -> F {
        self.hi + self.lo
    }
    pub fn times(self, b: F) -> Pair {
        let p = Pair::product(self.hi, b);
        quick_sum(p.hi, self.lo.fma(b, p.lo))
    }
}
impl From<F> for Pair {
    fn from(a: F) -> Pair {
        Pair { hi: a, lo: f(0.0) }
    }
}
impl Add for Pair {
    type Output = Pair;
    fn add(self, o: Pair) -> Pair {
        let (s, t) = (two_sum(self.hi, o.hi), two_sum(self.lo, o.lo));
        let v = quick_sum(s.hi, s.lo + t.hi);
        quick_sum(v.hi, v.lo + t.lo)
    }
}
impl Neg for Pair {
    type Output = Pair;
    fn neg(self) -> Pair {
        Pair { hi: -self.hi, lo: -self.lo }
    }
}
impl Sub for Pair {
    type Output = Pair;
    fn sub(self, o: Pair) -> Pair {
        self + -o
    }
}

/// The first index in lo..hi for which `test` is false, where it is true
/// before that and false after.
pub fn partition(lo: U, hi: U, test: impl FnOnce(U) -> crate::B) -> U {
    pick(
        lo.lt(hi),
        || {
            crate::again((lo, hi), |(a, b)| {
                let mid = (a + b) >> 1;
                let t = test(mid);
                let (a, b) = (select(t, mid + 1, a), select(t, b, mid));
                (a.lt(b), (a, b))
            })
            .0
        },
        || lo + u(0),
    )
}
