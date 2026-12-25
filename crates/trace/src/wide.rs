//! Eight lanes at once, on whatever vectors the target has: AVX-512, AVX2 with
//! FMA, NEON, Wasm's simd128, or plain arrays. Every operation rounds the same way on all,
//! so a picture does not depend on which one ran. The target is chosen when the
//! crate is compiled (`-C target-cpu=native`), so nothing is looked up per call.

pub const LANES: usize = 8;

/// Memory for eight lanes, laid out so that one load fills them.
#[derive(Clone, Copy, Debug)]
#[repr(C, align(32))]
pub struct A32(pub [f32; LANES]);
#[derive(Clone, Copy, Debug)]
#[repr(C, align(64))]
pub struct A64(pub [f64; LANES]);

#[derive(Clone, Copy, Debug)]
#[repr(C, align(32))]
pub struct AU32(pub [u32; LANES]);

macro_rules! ops {
    ($name:ident, $($trait:ident $f:ident $imp:path),*) => {
        $(impl std::ops::$trait for $name {
            type Output = $name;
            #[inline(always)]
            fn $f(self, o: $name) -> $name { $imp(self, o) }
        })*
    };
}
macro_rules! and {
    ($name:ident, |$a:ident, $b:ident| $e:expr) => {
        impl std::ops::BitAnd for $name {
            type Output = $name;
            #[inline(always)]
            fn bitand(self, o: $name) -> $name {
                let ($a, $b) = (self.0, o.0);
                $name($e)
            }
        }
    };
}

pub use imp::{F32, F64, M32, M64, U32, U64};
ops!(F32, Add add imp::add32, Sub sub imp::sub32, Mul mul imp::mul32, Div div imp::div32);
ops!(U32, Add add imp::addu, Mul mul imp::mulu, BitXor bitxor imp::xoru, BitAnd bitand imp::andu, BitOr bitor imp::oru);
ops!(U64, Add add imp::addw, Mul mul imp::mulw, BitXor bitxor imp::xorw);
ops!(F64, Add add imp::add64, Sub sub imp::sub64, Mul mul imp::mul64, Div div imp::div64);

impl std::ops::Neg for F32 {
    type Output = F32;
    #[inline(always)]
    fn neg(self) -> F32 {
        self.flip(F32::splat(-1.0))
    }
}
impl F32 {
    #[inline(always)]
    pub fn abs(self) -> F32 {
        self.flip(self)
    }
    #[inline(always)]
    pub fn of(f: impl Fn(usize) -> f32) -> F32 {
        F32::load(&A32(std::array::from_fn(f)))
    }
    /// Linear between `a` and `b`.
    #[inline(always)]
    pub fn lerp(a: F32, b: F32, t: F32) -> F32 {
        a + (b - a) * t
    }
}
impl U32 {
    #[inline(always)]
    pub fn of(f: impl Fn(usize) -> u32) -> U32 {
        U32::load(&AU32(std::array::from_fn(f)))
    }
    /// The bits in opposite order.
    #[inline(always)]
    pub fn reverse(self) -> U32 {
        let swap = |x: U32, m: u32| (x & U32::splat(m), x & U32::splat(!m));
        let (a, b) = swap(self, 0x5555_5555);
        let x = a.shl::<1>() | b.shr::<1>();
        let (a, b) = swap(x, 0x3333_3333);
        let x = a.shl::<2>() | b.shr::<2>();
        let (a, b) = swap(x, 0x0f0f_0f0f);
        let x = a.shl::<4>() | b.shr::<4>();
        let (a, b) = swap(x, 0x00ff_00ff);
        let x = a.shl::<8>() | b.shr::<8>();
        x.shl::<16>() | x.shr::<16>()
    }
    /// 0 to just under 1, from the upper 24 bits, so that nothing rounds to 1.
    #[inline(always)]
    pub fn unit(self) -> F32 {
        self.shr::<8>().float() * F32::splat(1.0 / (1u32 << 24) as f32)
    }
}
impl U64 {
    /// The lower and the upper halves.
    #[inline(always)]
    pub fn halves(self) -> (U32, U32) {
        (self.low(), self.shr::<32>().low())
    }
}
impl std::ops::Not for M32 {
    type Output = M32;
    #[inline(always)]
    fn not(self) -> M32 {
        self.invert()
    }
}
impl M32 {
    pub const ALL: u32 = (1 << LANES) - 1;
    #[inline(always)]
    pub fn any(self) -> bool {
        self.bits() != 0
    }
}

/// Name of the vectors in use, for reports.
pub const NAME: &str = imp::NAME;

// SAFETY, for every block below: `cfg` guarantees that the target has the
// instructions, and loads and stores go through references of the right size
// and alignment.

#[cfg(all(
    target_arch = "x86_64",
    target_feature = "avx512f",
    target_feature = "avx512vl",
    target_feature = "avx512dq"
))]
mod imp {
    use super::*;
    use std::arch::x86_64::*;
    pub const NAME: &str = "AVX-512";
    #[derive(Clone, Copy)]
    pub struct F32(__m256);
    #[derive(Clone, Copy)]
    pub struct F64(__m512d);
    #[derive(Clone, Copy)]
    pub struct M32(__mmask8);
    #[derive(Clone, Copy)]
    pub struct U64(__m512i);
    #[derive(Clone, Copy)]
    pub struct U32(__m256i);
    #[inline(always)]
    pub fn div32(a: F32, b: F32) -> F32 {
        F32(unsafe { _mm256_div_ps(a.0, b.0) })
    }
    #[inline(always)]
    pub fn addu(a: U32, b: U32) -> U32 {
        U32(unsafe { _mm256_add_epi32(a.0, b.0) })
    }
    #[inline(always)]
    pub fn mulu(a: U32, b: U32) -> U32 {
        U32(unsafe { _mm256_mullo_epi32(a.0, b.0) })
    }
    #[inline(always)]
    pub fn xoru(a: U32, b: U32) -> U32 {
        U32(unsafe { _mm256_xor_si256(a.0, b.0) })
    }
    #[inline(always)]
    pub fn andu(a: U32, b: U32) -> U32 {
        U32(unsafe { _mm256_and_si256(a.0, b.0) })
    }
    #[inline(always)]
    pub fn oru(a: U32, b: U32) -> U32 {
        U32(unsafe { _mm256_or_si256(a.0, b.0) })
    }
    impl U32 {
        #[inline(always)]
        pub fn splat(v: u32) -> U32 {
            U32(unsafe { _mm256_set1_epi32(v as i32) })
        }
        #[inline(always)]
        pub fn load(v: &AU32) -> U32 {
            U32(unsafe { _mm256_load_si256(v.0.as_ptr().cast()) })
        }
        #[inline(always)]
        pub fn store(self) -> AU32 {
            let mut v = AU32([0; LANES]);
            unsafe { _mm256_store_si256(v.0.as_mut_ptr().cast(), self.0) };
            v
        }
        #[inline(always)]
        pub fn shl<const N: i32>(self) -> U32 {
            U32(unsafe { _mm256_slli_epi32::<N>(self.0) })
        }
        #[inline(always)]
        pub fn shr<const N: i32>(self) -> U32 {
            U32(unsafe { _mm256_srli_epi32::<N>(self.0) })
        }
        /// Only for values below 2³¹.
        #[inline(always)]
        pub fn float(self) -> F32 {
            F32(unsafe { _mm256_cvtepi32_ps(self.0) })
        }
        /// The same bits, read as a number.
        #[inline(always)]
        pub fn real(self) -> F32 {
            F32(unsafe { _mm256_castsi256_ps(self.0) })
        }
    }
    #[inline(always)]
    pub fn addw(a: U64, b: U64) -> U64 {
        U64(unsafe { _mm512_add_epi64(a.0, b.0) })
    }
    #[inline(always)]
    pub fn mulw(a: U64, b: U64) -> U64 {
        U64(unsafe { _mm512_mullo_epi64(a.0, b.0) })
    }
    #[inline(always)]
    pub fn xorw(a: U64, b: U64) -> U64 {
        U64(unsafe { _mm512_xor_si512(a.0, b.0) })
    }
    impl U64 {
        #[inline(always)]
        pub fn splat(v: u64) -> U64 {
            U64(unsafe { _mm512_set1_epi64(v as i64) })
        }
        #[inline(always)]
        pub fn of(f: impl Fn(usize) -> u64) -> U64 {
            let v: [u64; LANES] = std::array::from_fn(f);
            U64(unsafe { _mm512_loadu_si512(v.as_ptr().cast()) })
        }
        #[inline(always)]
        pub fn store(self) -> [u64; LANES] {
            let mut v = [0; LANES];
            unsafe { _mm512_storeu_si512(v.as_mut_ptr().cast(), self.0) };
            v
        }
        #[inline(always)]
        pub fn shr<const N: u32>(self) -> U64 {
            U64(unsafe { _mm512_srli_epi64::<N>(self.0) })
        }
        #[inline(always)]
        pub fn low(self) -> U32 {
            U32(unsafe { _mm512_cvtepi64_epi32(self.0) })
        }
        #[inline(always)]
        pub fn widen(v: U32) -> U64 {
            U64(unsafe { _mm512_cvtepu32_epi64(v.0) })
        }
    }
    #[derive(Clone, Copy)]
    pub struct M64(__mmask8);
    and!(M32, |a, b| a & b);
    and!(M64, |a, b| a & b);
    impl M32 {
        #[inline(always)]
        pub fn bits(self) -> u32 {
            self.0 as u32
        }
        #[inline(always)]
        pub fn invert(self) -> M32 {
            M32(!self.0)
        }
        #[inline(always)]
        pub fn or(self, o: M32) -> M32 {
            M32(self.0 | o.0)
        }
        #[inline(always)]
        pub fn pick(self, yes: F32, no: F32) -> F32 {
            F32(unsafe { _mm256_mask_blend_ps(self.0, no.0, yes.0) })
        }
        #[inline(always)]
        pub fn from_bits(bits: u32) -> M32 {
            M32(bits as u8)
        }
    }
    impl M64 {
        #[inline(always)]
        pub fn bits(self) -> u32 {
            self.0 as u32
        }
    }
    #[inline(always)]
    pub fn add32(a: F32, b: F32) -> F32 {
        F32(unsafe { _mm256_add_ps(a.0, b.0) })
    }
    #[inline(always)]
    pub fn sub32(a: F32, b: F32) -> F32 {
        F32(unsafe { _mm256_sub_ps(a.0, b.0) })
    }
    #[inline(always)]
    pub fn mul32(a: F32, b: F32) -> F32 {
        F32(unsafe { _mm256_mul_ps(a.0, b.0) })
    }
    #[inline(always)]
    pub fn add64(a: F64, b: F64) -> F64 {
        F64(unsafe { _mm512_add_pd(a.0, b.0) })
    }
    #[inline(always)]
    pub fn sub64(a: F64, b: F64) -> F64 {
        F64(unsafe { _mm512_sub_pd(a.0, b.0) })
    }
    #[inline(always)]
    pub fn mul64(a: F64, b: F64) -> F64 {
        F64(unsafe { _mm512_mul_pd(a.0, b.0) })
    }
    #[inline(always)]
    pub fn div64(a: F64, b: F64) -> F64 {
        F64(unsafe { _mm512_div_pd(a.0, b.0) })
    }
    impl F32 {
        #[inline(always)]
        pub fn splat(v: f32) -> F32 {
            F32(unsafe { _mm256_set1_ps(v) })
        }
        #[inline(always)]
        pub fn load(v: &A32) -> F32 {
            F32(unsafe { _mm256_load_ps(v.0.as_ptr()) })
        }
        #[inline(always)]
        pub fn store(self) -> A32 {
            let mut v = A32([0.0; LANES]);
            unsafe { _mm256_store_ps(v.0.as_mut_ptr(), self.0) };
            v
        }
        /// `self`, negated where `o` is negative.
        #[inline(always)]
        pub fn flip(self, o: F32) -> F32 {
            F32(unsafe { _mm256_xor_ps(self.0, _mm256_and_ps(o.0, _mm256_set1_ps(-0.0))) })
        }
        #[inline(always)]
        pub fn min(self, o: F32) -> F32 {
            F32(unsafe { _mm256_min_ps(self.0, o.0) })
        }
        #[inline(always)]
        pub fn max(self, o: F32) -> F32 {
            F32(unsafe { _mm256_max_ps(self.0, o.0) })
        }
        #[inline(always)]
        pub fn sqrt(self) -> F32 {
            F32(unsafe { _mm256_sqrt_ps(self.0) })
        }
        #[inline(always)]
        pub fn raw(self) -> U32 {
            U32(unsafe { _mm256_castps_si256(self.0) })
        }
        /// Rounded towards zero. Only for values that fit.
        #[inline(always)]
        pub fn whole(self) -> U32 {
            U32(unsafe { _mm256_cvttps_epi32(self.0) })
        }
        #[inline(always)]
        pub fn narrow(v: F64) -> F32 {
            F32(unsafe { _mm512_cvtpd_ps(v.0) })
        }
        #[inline(always)]
        pub fn lt(self, o: F32) -> M32 {
            M32(unsafe { _mm256_cmp_ps_mask::<_CMP_LT_OQ>(self.0, o.0) })
        }
        #[inline(always)]
        pub fn le(self, o: F32) -> M32 {
            M32(unsafe { _mm256_cmp_ps_mask::<_CMP_LE_OQ>(self.0, o.0) })
        }
    }
    impl F64 {
        #[inline(always)]
        pub fn splat(v: f64) -> F64 {
            F64(unsafe { _mm512_set1_pd(v) })
        }
        #[inline(always)]
        pub fn load(v: &A64) -> F64 {
            F64(unsafe { _mm512_load_pd(v.0.as_ptr()) })
        }
        #[inline(always)]
        pub fn store(self) -> A64 {
            let mut v = A64([0.0; LANES]);
            unsafe { _mm512_store_pd(v.0.as_mut_ptr(), self.0) };
            v
        }
        #[inline(always)]
        pub fn widen(v: F32) -> F64 {
            F64(unsafe { _mm512_cvtps_pd(v.0) })
        }
        #[inline(always)]
        pub fn le(self, o: F64) -> M64 {
            M64(unsafe { _mm512_cmp_pd_mask::<_CMP_LE_OQ>(self.0, o.0) })
        }
        #[inline(always)]
        pub fn lt(self, o: F64) -> M64 {
            M64(unsafe { _mm512_cmp_pd_mask::<_CMP_LT_OQ>(self.0, o.0) })
        }
    }
}

#[cfg(all(
    target_arch = "x86_64",
    target_feature = "avx2",
    not(all(
        target_feature = "avx512f",
        target_feature = "avx512vl",
        target_feature = "avx512dq"
    ))
))]
mod imp {
    use super::*;
    use std::arch::x86_64::*;
    pub const NAME: &str = "AVX2";
    #[derive(Clone, Copy)]
    pub struct F32(__m256);
    #[derive(Clone, Copy)]
    pub struct F64([__m256d; 2]);
    #[derive(Clone, Copy)]
    pub struct M32(__m256);
    #[derive(Clone, Copy)]
    pub struct U64([__m256i; 2]);
    #[derive(Clone, Copy)]
    pub struct U32(__m256i);
    #[inline(always)]
    pub fn div32(a: F32, b: F32) -> F32 {
        F32(unsafe { _mm256_div_ps(a.0, b.0) })
    }
    #[inline(always)]
    pub fn addu(a: U32, b: U32) -> U32 {
        U32(unsafe { _mm256_add_epi32(a.0, b.0) })
    }
    #[inline(always)]
    pub fn mulu(a: U32, b: U32) -> U32 {
        U32(unsafe { _mm256_mullo_epi32(a.0, b.0) })
    }
    #[inline(always)]
    pub fn xoru(a: U32, b: U32) -> U32 {
        U32(unsafe { _mm256_xor_si256(a.0, b.0) })
    }
    #[inline(always)]
    pub fn andu(a: U32, b: U32) -> U32 {
        U32(unsafe { _mm256_and_si256(a.0, b.0) })
    }
    #[inline(always)]
    pub fn oru(a: U32, b: U32) -> U32 {
        U32(unsafe { _mm256_or_si256(a.0, b.0) })
    }
    impl U32 {
        #[inline(always)]
        pub fn splat(v: u32) -> U32 {
            U32(unsafe { _mm256_set1_epi32(v as i32) })
        }
        #[inline(always)]
        pub fn load(v: &AU32) -> U32 {
            U32(unsafe { _mm256_load_si256(v.0.as_ptr().cast()) })
        }
        #[inline(always)]
        pub fn store(self) -> AU32 {
            let mut v = AU32([0; LANES]);
            unsafe { _mm256_store_si256(v.0.as_mut_ptr().cast(), self.0) };
            v
        }
        #[inline(always)]
        pub fn shl<const N: i32>(self) -> U32 {
            U32(unsafe { _mm256_slli_epi32::<N>(self.0) })
        }
        #[inline(always)]
        pub fn shr<const N: i32>(self) -> U32 {
            U32(unsafe { _mm256_srli_epi32::<N>(self.0) })
        }
        /// Only for values below 2³¹.
        #[inline(always)]
        pub fn float(self) -> F32 {
            F32(unsafe { _mm256_cvtepi32_ps(self.0) })
        }
        /// The same bits, read as a number.
        #[inline(always)]
        pub fn real(self) -> F32 {
            F32(unsafe { _mm256_castsi256_ps(self.0) })
        }
    }
    #[inline(always)]
    pub fn addw(a: U64, b: U64) -> U64 {
        U64(std::array::from_fn(|i| unsafe { _mm256_add_epi64(a.0[i], b.0[i]) }))
    }
    #[inline(always)]
    pub fn mulw(a: U64, b: U64) -> U64 {
        U64(std::array::from_fn(|i| unsafe {
            let (a, b) = (a.0[i], b.0[i]);
            let cross = _mm256_add_epi64(
                _mm256_mul_epu32(_mm256_srli_epi64::<32>(a), b),
                _mm256_mul_epu32(a, _mm256_srli_epi64::<32>(b)),
            );
            _mm256_add_epi64(_mm256_mul_epu32(a, b), _mm256_slli_epi64::<32>(cross))
        }))
    }
    #[inline(always)]
    pub fn xorw(a: U64, b: U64) -> U64 {
        U64(std::array::from_fn(|i| unsafe { _mm256_xor_si256(a.0[i], b.0[i]) }))
    }
    impl U64 {
        #[inline(always)]
        pub fn splat(v: u64) -> U64 {
            U64(unsafe { [_mm256_set1_epi64x(v as i64); 2] })
        }
        #[inline(always)]
        pub fn of(f: impl Fn(usize) -> u64) -> U64 {
            let v: [u64; LANES] = std::array::from_fn(f);
            let (a, b) = v.split_at(4);
            U64(unsafe {
                [_mm256_loadu_si256(a.as_ptr().cast()), _mm256_loadu_si256(b.as_ptr().cast())]
            })
        }
        #[inline(always)]
        pub fn store(self) -> [u64; LANES] {
            let mut v = [0; LANES];
            let (a, b) = v.split_at_mut(4);
            unsafe {
                _mm256_storeu_si256(a.as_mut_ptr().cast(), self.0[0]);
                _mm256_storeu_si256(b.as_mut_ptr().cast(), self.0[1]);
            }
            v
        }
        #[inline(always)]
        pub fn shr<const N: i32>(self) -> U64 {
            U64(std::array::from_fn(|i| unsafe { _mm256_srli_epi64::<N>(self.0[i]) }))
        }
        #[inline(always)]
        pub fn low(self) -> U32 {
            U32(unsafe {
                let both = _mm256_shuffle_ps::<0b10_00_10_00>(
                    _mm256_castsi256_ps(self.0[0]),
                    _mm256_castsi256_ps(self.0[1]),
                );
                _mm256_permute4x64_epi64::<0b11_01_10_00>(_mm256_castps_si256(both))
            })
        }
        #[inline(always)]
        pub fn widen(v: U32) -> U64 {
            U64(unsafe {
                [
                    _mm256_cvtepu32_epi64(_mm256_castsi256_si128(v.0)),
                    _mm256_cvtepu32_epi64(_mm256_extracti128_si256::<1>(v.0)),
                ]
            })
        }
    }
    #[derive(Clone, Copy)]
    pub struct M64([__m256d; 2]);
    and!(M32, |a, b| unsafe { _mm256_and_ps(a, b) });
    and!(M64, |a, b| unsafe { [_mm256_and_pd(a[0], b[0]), _mm256_and_pd(a[1], b[1])] });
    impl M32 {
        #[inline(always)]
        pub fn bits(self) -> u32 {
            unsafe { _mm256_movemask_ps(self.0) as u32 }
        }
        #[inline(always)]
        pub fn invert(self) -> M32 {
            M32(unsafe { _mm256_xor_ps(self.0, _mm256_castsi256_ps(_mm256_set1_epi32(-1))) })
        }
        #[inline(always)]
        pub fn or(self, o: M32) -> M32 {
            M32(unsafe { _mm256_or_ps(self.0, o.0) })
        }
        #[inline(always)]
        pub fn pick(self, yes: F32, no: F32) -> F32 {
            F32(unsafe { _mm256_blendv_ps(no.0, yes.0, self.0) })
        }
        #[inline(always)]
        pub fn from_bits(bits: u32) -> M32 {
            M32(unsafe {
                let each = _mm256_setr_epi32(1, 2, 4, 8, 16, 32, 64, 128);
                _mm256_castsi256_ps(_mm256_cmpeq_epi32(
                    _mm256_and_si256(_mm256_set1_epi32(bits as i32), each),
                    each,
                ))
            })
        }
    }
    impl M64 {
        #[inline(always)]
        pub fn bits(self) -> u32 {
            unsafe { (_mm256_movemask_pd(self.0[0]) | _mm256_movemask_pd(self.0[1]) << 4) as u32 }
        }
    }
    #[inline(always)]
    pub fn add32(a: F32, b: F32) -> F32 {
        F32(unsafe { _mm256_add_ps(a.0, b.0) })
    }
    #[inline(always)]
    pub fn sub32(a: F32, b: F32) -> F32 {
        F32(unsafe { _mm256_sub_ps(a.0, b.0) })
    }
    #[inline(always)]
    pub fn mul32(a: F32, b: F32) -> F32 {
        F32(unsafe { _mm256_mul_ps(a.0, b.0) })
    }
    #[inline(always)]
    pub fn add64(a: F64, b: F64) -> F64 {
        F64(unsafe { [_mm256_add_pd(a.0[0], b.0[0]), _mm256_add_pd(a.0[1], b.0[1])] })
    }
    #[inline(always)]
    pub fn sub64(a: F64, b: F64) -> F64 {
        F64(unsafe { [_mm256_sub_pd(a.0[0], b.0[0]), _mm256_sub_pd(a.0[1], b.0[1])] })
    }
    #[inline(always)]
    pub fn mul64(a: F64, b: F64) -> F64 {
        F64(unsafe { [_mm256_mul_pd(a.0[0], b.0[0]), _mm256_mul_pd(a.0[1], b.0[1])] })
    }
    #[inline(always)]
    pub fn div64(a: F64, b: F64) -> F64 {
        F64(unsafe { [_mm256_div_pd(a.0[0], b.0[0]), _mm256_div_pd(a.0[1], b.0[1])] })
    }
    impl F32 {
        #[inline(always)]
        pub fn splat(v: f32) -> F32 {
            F32(unsafe { _mm256_set1_ps(v) })
        }
        #[inline(always)]
        pub fn load(v: &A32) -> F32 {
            F32(unsafe { _mm256_load_ps(v.0.as_ptr()) })
        }
        #[inline(always)]
        pub fn store(self) -> A32 {
            let mut v = A32([0.0; LANES]);
            unsafe { _mm256_store_ps(v.0.as_mut_ptr(), self.0) };
            v
        }
        /// `self`, negated where `o` is negative.
        #[inline(always)]
        pub fn flip(self, o: F32) -> F32 {
            F32(unsafe { _mm256_xor_ps(self.0, _mm256_and_ps(o.0, _mm256_set1_ps(-0.0))) })
        }
        #[inline(always)]
        pub fn min(self, o: F32) -> F32 {
            F32(unsafe { _mm256_min_ps(self.0, o.0) })
        }
        #[inline(always)]
        pub fn max(self, o: F32) -> F32 {
            F32(unsafe { _mm256_max_ps(self.0, o.0) })
        }
        #[inline(always)]
        pub fn sqrt(self) -> F32 {
            F32(unsafe { _mm256_sqrt_ps(self.0) })
        }
        #[inline(always)]
        pub fn raw(self) -> U32 {
            U32(unsafe { _mm256_castps_si256(self.0) })
        }
        /// Rounded towards zero. Only for values that fit.
        #[inline(always)]
        pub fn whole(self) -> U32 {
            U32(unsafe { _mm256_cvttps_epi32(self.0) })
        }
        #[inline(always)]
        pub fn narrow(v: F64) -> F32 {
            F32(unsafe { _mm256_set_m128(_mm256_cvtpd_ps(v.0[1]), _mm256_cvtpd_ps(v.0[0])) })
        }
        #[inline(always)]
        pub fn lt(self, o: F32) -> M32 {
            M32(unsafe { _mm256_cmp_ps::<_CMP_LT_OQ>(self.0, o.0) })
        }
        #[inline(always)]
        pub fn le(self, o: F32) -> M32 {
            M32(unsafe { _mm256_cmp_ps::<_CMP_LE_OQ>(self.0, o.0) })
        }
    }
    impl F64 {
        #[inline(always)]
        pub fn splat(v: f64) -> F64 {
            F64(unsafe { [_mm256_set1_pd(v); 2] })
        }
        #[inline(always)]
        pub fn load(v: &A64) -> F64 {
            let (a, b) = v.0.split_at(4);
            F64(unsafe { [_mm256_load_pd(a.as_ptr()), _mm256_load_pd(b.as_ptr())] })
        }
        #[inline(always)]
        pub fn store(self) -> A64 {
            let mut v = A64([0.0; LANES]);
            let (a, b) = v.0.split_at_mut(4);
            unsafe {
                _mm256_store_pd(a.as_mut_ptr(), self.0[0]);
                _mm256_store_pd(b.as_mut_ptr(), self.0[1]);
            }
            v
        }
        #[inline(always)]
        pub fn widen(v: F32) -> F64 {
            F64(unsafe {
                [
                    _mm256_cvtps_pd(_mm256_castps256_ps128(v.0)),
                    _mm256_cvtps_pd(_mm256_extractf128_ps::<1>(v.0)),
                ]
            })
        }
        #[inline(always)]
        pub fn le(self, o: F64) -> M64 {
            M64(unsafe {
                [
                    _mm256_cmp_pd::<_CMP_LE_OQ>(self.0[0], o.0[0]),
                    _mm256_cmp_pd::<_CMP_LE_OQ>(self.0[1], o.0[1]),
                ]
            })
        }
        #[inline(always)]
        pub fn lt(self, o: F64) -> M64 {
            M64(unsafe {
                [
                    _mm256_cmp_pd::<_CMP_LT_OQ>(self.0[0], o.0[0]),
                    _mm256_cmp_pd::<_CMP_LT_OQ>(self.0[1], o.0[1]),
                ]
            })
        }
    }
}

#[cfg(target_arch = "aarch64")]
mod imp {
    use super::*;
    use std::arch::aarch64::*;
    use std::array::from_fn;
    pub const NAME: &str = "NEON";
    #[derive(Clone, Copy)]
    pub struct F32([float32x4_t; 2]);
    #[derive(Clone, Copy)]
    pub struct F64([float64x2_t; 4]);
    #[derive(Clone, Copy)]
    pub struct M32([uint32x4_t; 2]);
    #[derive(Clone, Copy)]
    pub struct M64([uint64x2_t; 4]);
    and!(M32, |a, b| from_fn(|i| unsafe { vandq_u32(a[i], b[i]) }));
    and!(M64, |a, b| from_fn(|i| unsafe { vandq_u64(a[i], b[i]) }));
    const BIT: [u16; 8] = [1, 2, 4, 8, 16, 32, 64, 128];
    impl M32 {
        #[inline(always)]
        pub fn invert(self) -> M32 {
            M32(from_fn(|i| unsafe { vmvnq_u32(self.0[i]) }))
        }
        #[inline(always)]
        pub fn or(self, o: M32) -> M32 {
            M32(from_fn(|i| unsafe { vorrq_u32(self.0[i], o.0[i]) }))
        }
        #[inline(always)]
        pub fn pick(self, yes: F32, no: F32) -> F32 {
            F32(from_fn(|i| unsafe { vbslq_f32(self.0[i], yes.0[i], no.0[i]) }))
        }
        #[inline(always)]
        pub fn from_bits(bits: u32) -> M32 {
            M32(from_fn(|i| unsafe {
                let each = vshlq_u32(vld1q_u32([1, 2, 4, 8].as_ptr()), vdupq_n_s32(4 * i as i32));
                vtstq_u32(vdupq_n_u32(bits), each)
            }))
        }
        #[inline(always)]
        pub fn bits(self) -> u32 {
            unsafe {
                vaddvq_u16(vandq_u16(
                    vcombine_u16(vmovn_u32(self.0[0]), vmovn_u32(self.0[1])),
                    vld1q_u16(BIT.as_ptr()),
                )) as u32
            }
        }
    }
    impl M64 {
        #[inline(always)]
        pub fn bits(self) -> u32 {
            let half = |a, b| unsafe { vcombine_u32(vmovn_u64(a), vmovn_u64(b)) };
            M32([half(self.0[0], self.0[1]), half(self.0[2], self.0[3])]).bits()
        }
    }
    #[derive(Clone, Copy)]
    pub struct U32([uint32x4_t; 2]);
    #[derive(Clone, Copy)]
    pub struct U64([uint64x2_t; 4]);
    #[inline(always)]
    pub fn div32(a: F32, b: F32) -> F32 {
        F32(from_fn(|i| unsafe { vdivq_f32(a.0[i], b.0[i]) }))
    }
    #[inline(always)]
    pub fn addu(a: U32, b: U32) -> U32 {
        U32(from_fn(|i| unsafe { vaddq_u32(a.0[i], b.0[i]) }))
    }
    #[inline(always)]
    pub fn mulu(a: U32, b: U32) -> U32 {
        U32(from_fn(|i| unsafe { vmulq_u32(a.0[i], b.0[i]) }))
    }
    #[inline(always)]
    pub fn xoru(a: U32, b: U32) -> U32 {
        U32(from_fn(|i| unsafe { veorq_u32(a.0[i], b.0[i]) }))
    }
    #[inline(always)]
    pub fn andu(a: U32, b: U32) -> U32 {
        U32(from_fn(|i| unsafe { vandq_u32(a.0[i], b.0[i]) }))
    }
    #[inline(always)]
    pub fn oru(a: U32, b: U32) -> U32 {
        U32(from_fn(|i| unsafe { vorrq_u32(a.0[i], b.0[i]) }))
    }
    #[inline(always)]
    pub fn addw(a: U64, b: U64) -> U64 {
        U64(from_fn(|i| unsafe { vaddq_u64(a.0[i], b.0[i]) }))
    }
    #[inline(always)]
    pub fn mulw(a: U64, b: U64) -> U64 {
        U64(from_fn(|i| unsafe {
            let (a, b) = (a.0[i], b.0[i]);
            // Low times low, plus the two mixed products moved up by half.
            let mixed = vmulq_u32(vrev64q_u32(vreinterpretq_u32_u64(a)), vreinterpretq_u32_u64(b));
            vmlal_u32(vshlq_n_u64::<32>(vpaddlq_u32(mixed)), vmovn_u64(a), vmovn_u64(b))
        }))
    }
    #[inline(always)]
    pub fn xorw(a: U64, b: U64) -> U64 {
        U64(from_fn(|i| unsafe { veorq_u64(a.0[i], b.0[i]) }))
    }
    impl U32 {
        #[inline(always)]
        pub fn splat(v: u32) -> U32 {
            U32([unsafe { vdupq_n_u32(v) }; 2])
        }
        #[inline(always)]
        pub fn load(v: &AU32) -> U32 {
            U32(from_fn(|i| {
                let p = v.0[i * 4..i * 4 + 4].as_ptr();
                unsafe { vld1q_u32(p) }
            }))
        }
        #[inline(always)]
        pub fn store(self) -> AU32 {
            let mut v = AU32([0; LANES]);
            for i in 0..2 {
                let p = v.0[i * 4..i * 4 + 4].as_mut_ptr();
                unsafe { vst1q_u32(p, self.0[i]) }
            }
            v
        }
        #[inline(always)]
        pub fn shl<const N: i32>(self) -> U32 {
            U32(from_fn(|i| unsafe { vshlq_u32(self.0[i], vdupq_n_s32(N)) }))
        }
        #[inline(always)]
        pub fn shr<const N: i32>(self) -> U32 {
            U32(from_fn(|i| unsafe { vshlq_u32(self.0[i], vdupq_n_s32(-N)) }))
        }
        /// Only for values below 2³¹.
        #[inline(always)]
        pub fn float(self) -> F32 {
            F32(from_fn(|i| unsafe { vcvtq_f32_s32(vreinterpretq_s32_u32(self.0[i])) }))
        }
        /// The same bits, read as a number.
        #[inline(always)]
        pub fn real(self) -> F32 {
            F32(from_fn(|i| unsafe { vreinterpretq_f32_u32(self.0[i]) }))
        }
    }
    impl U64 {
        #[inline(always)]
        pub fn splat(v: u64) -> U64 {
            U64([unsafe { vdupq_n_u64(v) }; 4])
        }
        #[inline(always)]
        pub fn of(f: impl Fn(usize) -> u64) -> U64 {
            let v: [u64; LANES] = from_fn(f);
            U64(from_fn(|i| {
                let p = v[i * 2..i * 2 + 2].as_ptr();
                unsafe { vld1q_u64(p) }
            }))
        }
        #[inline(always)]
        pub fn store(self) -> [u64; LANES] {
            let mut v = [0; LANES];
            for i in 0..4 {
                let p = v[i * 2..i * 2 + 2].as_mut_ptr();
                unsafe { vst1q_u64(p, self.0[i]) }
            }
            v
        }
        #[inline(always)]
        pub fn shr<const N: i32>(self) -> U64 {
            U64(from_fn(|i| unsafe { vshlq_u64(self.0[i], vdupq_n_s64(-(N as i64))) }))
        }
        #[inline(always)]
        pub fn low(self) -> U32 {
            U32(from_fn(|i| {
                let (a, b) = (self.0[i * 2], self.0[i * 2 + 1]);
                unsafe { vcombine_u32(vmovn_u64(a), vmovn_u64(b)) }
            }))
        }
        #[inline(always)]
        pub fn widen(v: U32) -> U64 {
            U64(from_fn(|i| {
                let v = v.0[i / 2];
                if i % 2 == 0 {
                    unsafe { vmovl_u32(vget_low_u32(v)) }
                } else {
                    unsafe { vmovl_u32(vget_high_u32(v)) }
                }
            }))
        }
    }
    #[inline(always)]
    pub fn add32(a: F32, b: F32) -> F32 {
        F32(from_fn(|i| unsafe { vaddq_f32(a.0[i], b.0[i]) }))
    }
    #[inline(always)]
    pub fn sub32(a: F32, b: F32) -> F32 {
        F32(from_fn(|i| unsafe { vsubq_f32(a.0[i], b.0[i]) }))
    }
    #[inline(always)]
    pub fn mul32(a: F32, b: F32) -> F32 {
        F32(from_fn(|i| unsafe { vmulq_f32(a.0[i], b.0[i]) }))
    }
    #[inline(always)]
    pub fn add64(a: F64, b: F64) -> F64 {
        F64(from_fn(|i| unsafe { vaddq_f64(a.0[i], b.0[i]) }))
    }
    #[inline(always)]
    pub fn sub64(a: F64, b: F64) -> F64 {
        F64(from_fn(|i| unsafe { vsubq_f64(a.0[i], b.0[i]) }))
    }
    #[inline(always)]
    pub fn mul64(a: F64, b: F64) -> F64 {
        F64(from_fn(|i| unsafe { vmulq_f64(a.0[i], b.0[i]) }))
    }
    #[inline(always)]
    pub fn div64(a: F64, b: F64) -> F64 {
        F64(from_fn(|i| unsafe { vdivq_f64(a.0[i], b.0[i]) }))
    }
    impl F32 {
        #[inline(always)]
        pub fn splat(v: f32) -> F32 {
            F32(unsafe { [vdupq_n_f32(v); 2] })
        }
        #[inline(always)]
        pub fn load(v: &A32) -> F32 {
            F32(from_fn(|i| unsafe { vld1q_f32(v.0[i * 4..i * 4 + 4].as_ptr()) }))
        }
        #[inline(always)]
        pub fn store(self) -> A32 {
            let mut v = A32([0.0; LANES]);
            for i in 0..2 {
                unsafe { vst1q_f32(v.0[i * 4..i * 4 + 4].as_mut_ptr(), self.0[i]) }
            }
            v
        }
        #[inline(always)]
        pub fn flip(self, o: F32) -> F32 {
            F32(from_fn(|i| unsafe {
                vreinterpretq_f32_u32(veorq_u32(
                    vreinterpretq_u32_f32(self.0[i]),
                    vandq_u32(vreinterpretq_u32_f32(o.0[i]), vdupq_n_u32(1 << 31)),
                ))
            }))
        }
        #[inline(always)]
        pub fn min(self, o: F32) -> F32 {
            F32(from_fn(|i| unsafe { vminq_f32(self.0[i], o.0[i]) }))
        }
        #[inline(always)]
        pub fn max(self, o: F32) -> F32 {
            F32(from_fn(|i| unsafe { vmaxq_f32(self.0[i], o.0[i]) }))
        }
        #[inline(always)]
        pub fn sqrt(self) -> F32 {
            F32(from_fn(|i| unsafe { vsqrtq_f32(self.0[i]) }))
        }
        #[inline(always)]
        pub fn raw(self) -> U32 {
            U32(from_fn(|i| unsafe { vreinterpretq_u32_f32(self.0[i]) }))
        }
        /// Rounded towards zero. Only for values that fit.
        #[inline(always)]
        pub fn whole(self) -> U32 {
            U32(from_fn(|i| unsafe { vreinterpretq_u32_s32(vcvtq_s32_f32(self.0[i])) }))
        }
        #[inline(always)]
        pub fn narrow(v: F64) -> F32 {
            F32(from_fn(|i| {
                let (a, b) = (v.0[i * 2], v.0[i * 2 + 1]);
                unsafe { vcombine_f32(vcvt_f32_f64(a), vcvt_f32_f64(b)) }
            }))
        }
        #[inline(always)]
        pub fn lt(self, o: F32) -> M32 {
            M32(from_fn(|i| unsafe { vcltq_f32(self.0[i], o.0[i]) }))
        }
        #[inline(always)]
        pub fn le(self, o: F32) -> M32 {
            M32(from_fn(|i| unsafe { vcleq_f32(self.0[i], o.0[i]) }))
        }
    }
    impl F64 {
        #[inline(always)]
        pub fn splat(v: f64) -> F64 {
            F64(unsafe { [vdupq_n_f64(v); 4] })
        }
        #[inline(always)]
        pub fn load(v: &A64) -> F64 {
            F64(from_fn(|i| unsafe { vld1q_f64(v.0[i * 2..i * 2 + 2].as_ptr()) }))
        }
        #[inline(always)]
        pub fn store(self) -> A64 {
            let mut v = A64([0.0; LANES]);
            for i in 0..4 {
                unsafe { vst1q_f64(v.0[i * 2..i * 2 + 2].as_mut_ptr(), self.0[i]) }
            }
            v
        }
        #[inline(always)]
        pub fn widen(v: F32) -> F64 {
            F64(from_fn(|i| {
                let v = v.0[i / 2];
                unsafe {
                    if i % 2 == 0 {
                        vcvt_f64_f32(vget_low_f32(v))
                    } else {
                        vcvt_f64_f32(vget_high_f32(v))
                    }
                }
            }))
        }
        #[inline(always)]
        pub fn le(self, o: F64) -> M64 {
            M64(from_fn(|i| unsafe { vcleq_f64(self.0[i], o.0[i]) }))
        }
        #[inline(always)]
        pub fn lt(self, o: F64) -> M64 {
            M64(from_fn(|i| unsafe { vcltq_f64(self.0[i], o.0[i]) }))
        }
    }
}

#[cfg(all(target_arch = "wasm32", target_feature = "simd128"))]
mod imp {
    use super::*;
    use std::arch::wasm32::*;
    use std::array::from_fn;
    pub const NAME: &str = "Wasm simd128";
    #[derive(Clone, Copy)]
    pub struct F32([v128; 2]);
    #[derive(Clone, Copy)]
    pub struct F64([v128; 4]);
    #[derive(Clone, Copy)]
    pub struct M32([v128; 2]);
    #[derive(Clone, Copy)]
    pub struct M64([v128; 4]);
    and!(M32, |a, b| from_fn(|i| v128_and(a[i], b[i])));
    and!(M64, |a, b| from_fn(|i| v128_and(a[i], b[i])));
    impl M32 {
        #[inline(always)]
        pub fn bits(self) -> u32 {
            (i32x4_bitmask(self.0[0]) | i32x4_bitmask(self.0[1]) << 4) as u32
        }
        #[inline(always)]
        pub fn invert(self) -> M32 {
            M32(from_fn(|i| v128_not(self.0[i])))
        }
        #[inline(always)]
        pub fn or(self, o: M32) -> M32 {
            M32(from_fn(|i| v128_or(self.0[i], o.0[i])))
        }
        #[inline(always)]
        pub fn pick(self, yes: F32, no: F32) -> F32 {
            F32(from_fn(|i| v128_bitselect(yes.0[i], no.0[i], self.0[i])))
        }
        #[inline(always)]
        pub fn from_bits(bits: u32) -> M32 {
            M32(from_fn(|i| {
                let each = i32x4_shl(i32x4(1, 2, 4, 8), 4 * i as u32);
                i32x4_eq(v128_and(u32x4_splat(bits), each), each)
            }))
        }
    }
    impl M64 {
        #[inline(always)]
        pub fn bits(self) -> u32 {
            // The low halves of two masks side by side: one test where there were two.
            let half = |a, b| i32x4_bitmask(i32x4_shuffle::<0, 2, 4, 6>(a, b)) as u32;
            half(self.0[0], self.0[1]) | half(self.0[2], self.0[3]) << 4
        }
    }
    #[derive(Clone, Copy)]
    pub struct U32([v128; 2]);
    #[derive(Clone, Copy)]
    pub struct U64([v128; 4]);
    #[inline(always)]
    pub fn div32(a: F32, b: F32) -> F32 {
        F32(from_fn(|i| f32x4_div(a.0[i], b.0[i])))
    }
    #[inline(always)]
    pub fn addu(a: U32, b: U32) -> U32 {
        U32(from_fn(|i| i32x4_add(a.0[i], b.0[i])))
    }
    #[inline(always)]
    pub fn mulu(a: U32, b: U32) -> U32 {
        U32(from_fn(|i| i32x4_mul(a.0[i], b.0[i])))
    }
    #[inline(always)]
    pub fn xoru(a: U32, b: U32) -> U32 {
        U32(from_fn(|i| v128_xor(a.0[i], b.0[i])))
    }
    #[inline(always)]
    pub fn andu(a: U32, b: U32) -> U32 {
        U32(from_fn(|i| v128_and(a.0[i], b.0[i])))
    }
    #[inline(always)]
    pub fn oru(a: U32, b: U32) -> U32 {
        U32(from_fn(|i| v128_or(a.0[i], b.0[i])))
    }
    #[inline(always)]
    pub fn addw(a: U64, b: U64) -> U64 {
        U64(from_fn(|i| i64x2_add(a.0[i], b.0[i])))
    }
    #[inline(always)]
    pub fn mulw(a: U64, b: U64) -> U64 {
        U64(from_fn(|i| i64x2_mul(a.0[i], b.0[i])))
    }
    #[inline(always)]
    pub fn xorw(a: U64, b: U64) -> U64 {
        U64(from_fn(|i| v128_xor(a.0[i], b.0[i])))
    }
    impl U32 {
        #[inline(always)]
        pub fn splat(v: u32) -> U32 {
            U32([u32x4_splat(v); 2])
        }
        #[inline(always)]
        pub fn load(v: &AU32) -> U32 {
            U32(from_fn(|i| {
                let p = v.0[i * 4..i * 4 + 4].as_ptr();
                unsafe { v128_load(p.cast()) }
            }))
        }
        #[inline(always)]
        pub fn store(self) -> AU32 {
            let mut v = AU32([0; LANES]);
            for i in 0..2 {
                let p = v.0[i * 4..i * 4 + 4].as_mut_ptr();
                unsafe { v128_store(p.cast(), self.0[i]) }
            }
            v
        }
        #[inline(always)]
        pub fn shl<const N: i32>(self) -> U32 {
            U32(from_fn(|i| i32x4_shl(self.0[i], N as u32)))
        }
        #[inline(always)]
        pub fn shr<const N: i32>(self) -> U32 {
            U32(from_fn(|i| u32x4_shr(self.0[i], N as u32)))
        }
        /// Only for values below 2³¹.
        #[inline(always)]
        pub fn float(self) -> F32 {
            F32(from_fn(|i| f32x4_convert_i32x4(self.0[i])))
        }
        /// The same bits, read as a number.
        #[inline(always)]
        pub fn real(self) -> F32 {
            F32(self.0)
        }
    }
    impl U64 {
        #[inline(always)]
        pub fn splat(v: u64) -> U64 {
            U64([u64x2_splat(v); 4])
        }
        #[inline(always)]
        pub fn of(f: impl Fn(usize) -> u64) -> U64 {
            let v: [u64; LANES] = from_fn(f);
            U64(from_fn(|i| {
                let p = v[i * 2..i * 2 + 2].as_ptr();
                unsafe { v128_load(p.cast()) }
            }))
        }
        #[inline(always)]
        pub fn store(self) -> [u64; LANES] {
            let mut v = [0; LANES];
            for i in 0..4 {
                let p = v[i * 2..i * 2 + 2].as_mut_ptr();
                unsafe { v128_store(p.cast(), self.0[i]) }
            }
            v
        }
        #[inline(always)]
        pub fn shr<const N: i32>(self) -> U64 {
            U64(from_fn(|i| u64x2_shr(self.0[i], N as u32)))
        }
        #[inline(always)]
        pub fn low(self) -> U32 {
            U32(from_fn(|i| {
                let (a, b) = (self.0[i * 2], self.0[i * 2 + 1]);
                i32x4_shuffle::<0, 2, 4, 6>(a, b)
            }))
        }
        #[inline(always)]
        pub fn widen(v: U32) -> U64 {
            U64(from_fn(|i| {
                let v = v.0[i / 2];
                if i % 2 == 0 {
                    u64x2_extend_low_u32x4(v)
                } else {
                    u64x2_extend_high_u32x4(v)
                }
            }))
        }
    }
    #[inline(always)]
    pub fn add32(a: F32, b: F32) -> F32 {
        F32(from_fn(|i| f32x4_add(a.0[i], b.0[i])))
    }
    #[inline(always)]
    pub fn sub32(a: F32, b: F32) -> F32 {
        F32(from_fn(|i| f32x4_sub(a.0[i], b.0[i])))
    }
    #[inline(always)]
    pub fn mul32(a: F32, b: F32) -> F32 {
        F32(from_fn(|i| f32x4_mul(a.0[i], b.0[i])))
    }
    #[inline(always)]
    pub fn add64(a: F64, b: F64) -> F64 {
        F64(from_fn(|i| f64x2_add(a.0[i], b.0[i])))
    }
    #[inline(always)]
    pub fn sub64(a: F64, b: F64) -> F64 {
        F64(from_fn(|i| f64x2_sub(a.0[i], b.0[i])))
    }
    #[inline(always)]
    pub fn mul64(a: F64, b: F64) -> F64 {
        F64(from_fn(|i| f64x2_mul(a.0[i], b.0[i])))
    }
    #[inline(always)]
    pub fn div64(a: F64, b: F64) -> F64 {
        F64(from_fn(|i| f64x2_div(a.0[i], b.0[i])))
    }
    impl F32 {
        #[inline(always)]
        pub fn splat(v: f32) -> F32 {
            F32([f32x4_splat(v); 2])
        }
        #[inline(always)]
        pub fn load(v: &A32) -> F32 {
            F32(from_fn(|i| unsafe { v128_load(v.0[i * 4..i * 4 + 4].as_ptr().cast()) }))
        }
        #[inline(always)]
        pub fn store(self) -> A32 {
            let mut v = A32([0.0; LANES]);
            for i in 0..2 {
                unsafe { v128_store(v.0[i * 4..i * 4 + 4].as_mut_ptr().cast(), self.0[i]) }
            }
            v
        }
        #[inline(always)]
        pub fn flip(self, o: F32) -> F32 {
            F32(from_fn(|i| v128_xor(self.0[i], v128_and(o.0[i], f32x4_splat(-0.0)))))
        }
        #[inline(always)]
        pub fn min(self, o: F32) -> F32 {
            F32(from_fn(|i| f32x4_pmin(self.0[i], o.0[i])))
        }
        #[inline(always)]
        pub fn max(self, o: F32) -> F32 {
            F32(from_fn(|i| f32x4_pmax(self.0[i], o.0[i])))
        }
        #[inline(always)]
        pub fn sqrt(self) -> F32 {
            F32(from_fn(|i| f32x4_sqrt(self.0[i])))
        }
        #[inline(always)]
        pub fn raw(self) -> U32 {
            U32(self.0)
        }
        /// Rounded towards zero. Only for values that fit.
        #[inline(always)]
        pub fn whole(self) -> U32 {
            U32(from_fn(|i| i32x4_trunc_sat_f32x4(self.0[i])))
        }
        #[inline(always)]
        pub fn narrow(v: F64) -> F32 {
            F32(from_fn(|i| {
                let (a, b) = (v.0[i * 2], v.0[i * 2 + 1]);
                i64x2_shuffle::<0, 2>(f32x4_demote_f64x2_zero(a), f32x4_demote_f64x2_zero(b))
            }))
        }
        #[inline(always)]
        pub fn lt(self, o: F32) -> M32 {
            M32(from_fn(|i| f32x4_lt(self.0[i], o.0[i])))
        }
        #[inline(always)]
        pub fn le(self, o: F32) -> M32 {
            M32(from_fn(|i| f32x4_le(self.0[i], o.0[i])))
        }
    }
    impl F64 {
        #[inline(always)]
        pub fn splat(v: f64) -> F64 {
            F64([f64x2_splat(v); 4])
        }
        #[inline(always)]
        pub fn load(v: &A64) -> F64 {
            F64(from_fn(|i| unsafe { v128_load(v.0[i * 2..i * 2 + 2].as_ptr().cast()) }))
        }
        #[inline(always)]
        pub fn store(self) -> A64 {
            let mut v = A64([0.0; LANES]);
            for i in 0..4 {
                unsafe { v128_store(v.0[i * 2..i * 2 + 2].as_mut_ptr().cast(), self.0[i]) }
            }
            v
        }
        #[inline(always)]
        pub fn widen(v: F32) -> F64 {
            F64(from_fn(|i| {
                let v = v.0[i / 2];
                if i % 2 == 0 {
                    f64x2_promote_low_f32x4(v)
                } else {
                    f64x2_promote_low_f32x4(i64x2_shuffle::<1, 1>(v, v))
                }
            }))
        }
        #[inline(always)]
        pub fn le(self, o: F64) -> M64 {
            M64(from_fn(|i| f64x2_le(self.0[i], o.0[i])))
        }
        #[inline(always)]
        pub fn lt(self, o: F64) -> M64 {
            M64(from_fn(|i| f64x2_lt(self.0[i], o.0[i])))
        }
    }
}

#[cfg(not(any(
    target_arch = "aarch64",
    all(target_arch = "x86_64", target_feature = "avx2"),
    all(target_arch = "wasm32", target_feature = "simd128")
)))]
mod imp {
    use super::*;
    use std::array::from_fn;
    pub const NAME: &str = "plain arrays";
    #[derive(Clone, Copy)]
    pub struct F32([f32; LANES]);
    #[derive(Clone, Copy)]
    pub struct F64([f64; LANES]);
    #[derive(Clone, Copy)]
    pub struct M32(u32);
    #[derive(Clone, Copy)]
    pub struct M64(u32);
    and!(M32, |a, b| a & b);
    and!(M64, |a, b| a & b);
    impl M32 {
        #[inline(always)]
        pub fn bits(self) -> u32 {
            self.0
        }
        #[inline(always)]
        pub fn invert(self) -> M32 {
            M32(!self.0 & M32::ALL)
        }
        #[inline(always)]
        pub fn or(self, o: M32) -> M32 {
            M32(self.0 | o.0)
        }
        #[inline(always)]
        pub fn pick(self, yes: F32, no: F32) -> F32 {
            F32(from_fn(|i| if self.0 >> i & 1 == 1 { yes.0[i] } else { no.0[i] }))
        }
        #[inline(always)]
        pub fn from_bits(bits: u32) -> M32 {
            M32(bits)
        }
    }
    impl M64 {
        #[inline(always)]
        pub fn bits(self) -> u32 {
            self.0
        }
    }
    #[inline(always)]
    fn bits(f: impl Fn(usize) -> bool) -> u32 {
        (0..LANES).fold(0, |m, i| m | u32::from(f(i)) << i)
    }
    #[derive(Clone, Copy)]
    pub struct U32([u32; LANES]);
    #[derive(Clone, Copy)]
    pub struct U64([u64; LANES]);
    #[inline(always)]
    pub fn div32(a: F32, b: F32) -> F32 {
        F32(from_fn(|i| a.0[i] / b.0[i]))
    }
    #[inline(always)]
    pub fn addu(a: U32, b: U32) -> U32 {
        U32(from_fn(|i| a.0[i].wrapping_add(b.0[i])))
    }
    #[inline(always)]
    pub fn mulu(a: U32, b: U32) -> U32 {
        U32(from_fn(|i| a.0[i].wrapping_mul(b.0[i])))
    }
    #[inline(always)]
    pub fn xoru(a: U32, b: U32) -> U32 {
        U32(from_fn(|i| a.0[i] ^ b.0[i]))
    }
    #[inline(always)]
    pub fn andu(a: U32, b: U32) -> U32 {
        U32(from_fn(|i| a.0[i] & b.0[i]))
    }
    #[inline(always)]
    pub fn oru(a: U32, b: U32) -> U32 {
        U32(from_fn(|i| a.0[i] | b.0[i]))
    }
    #[inline(always)]
    pub fn addw(a: U64, b: U64) -> U64 {
        U64(from_fn(|i| a.0[i].wrapping_add(b.0[i])))
    }
    #[inline(always)]
    pub fn mulw(a: U64, b: U64) -> U64 {
        U64(from_fn(|i| a.0[i].wrapping_mul(b.0[i])))
    }
    #[inline(always)]
    pub fn xorw(a: U64, b: U64) -> U64 {
        U64(from_fn(|i| a.0[i] ^ b.0[i]))
    }
    impl U32 {
        #[inline(always)]
        pub fn splat(v: u32) -> U32 {
            U32([v; LANES])
        }
        #[inline(always)]
        pub fn load(v: &AU32) -> U32 {
            U32(v.0)
        }
        #[inline(always)]
        pub fn store(self) -> AU32 {
            AU32(self.0)
        }
        #[inline(always)]
        pub fn shl<const N: i32>(self) -> U32 {
            U32(self.0.map(|v| v << N))
        }
        #[inline(always)]
        pub fn shr<const N: i32>(self) -> U32 {
            U32(self.0.map(|v| v >> N))
        }
        /// Only for values below 2³¹.
        #[inline(always)]
        pub fn float(self) -> F32 {
            F32(self.0.map(|v| v as i32 as f32))
        }
        /// The same bits, read as a number.
        #[inline(always)]
        pub fn real(self) -> F32 {
            F32(self.0.map(f32::from_bits))
        }
    }
    impl U64 {
        #[inline(always)]
        pub fn splat(v: u64) -> U64 {
            U64([v; LANES])
        }
        #[inline(always)]
        pub fn of(f: impl Fn(usize) -> u64) -> U64 {
            U64(from_fn(f))
        }
        #[inline(always)]
        pub fn store(self) -> [u64; LANES] {
            self.0
        }
        #[inline(always)]
        pub fn shr<const N: i32>(self) -> U64 {
            U64(self.0.map(|v| v >> N))
        }
        #[inline(always)]
        pub fn low(self) -> U32 {
            U32(self.0.map(|v| v as u32))
        }
        #[inline(always)]
        pub fn widen(v: U32) -> U64 {
            U64(v.0.map(|v| v as u64))
        }
    }
    #[inline(always)]
    pub fn add32(a: F32, b: F32) -> F32 {
        F32(from_fn(|i| a.0[i] + b.0[i]))
    }
    #[inline(always)]
    pub fn sub32(a: F32, b: F32) -> F32 {
        F32(from_fn(|i| a.0[i] - b.0[i]))
    }
    #[inline(always)]
    pub fn mul32(a: F32, b: F32) -> F32 {
        F32(from_fn(|i| a.0[i] * b.0[i]))
    }
    #[inline(always)]
    pub fn add64(a: F64, b: F64) -> F64 {
        F64(from_fn(|i| a.0[i] + b.0[i]))
    }
    #[inline(always)]
    pub fn sub64(a: F64, b: F64) -> F64 {
        F64(from_fn(|i| a.0[i] - b.0[i]))
    }
    #[inline(always)]
    pub fn mul64(a: F64, b: F64) -> F64 {
        F64(from_fn(|i| a.0[i] * b.0[i]))
    }
    #[inline(always)]
    pub fn div64(a: F64, b: F64) -> F64 {
        F64(from_fn(|i| a.0[i] / b.0[i]))
    }
    impl F32 {
        #[inline(always)]
        pub fn splat(v: f32) -> F32 {
            F32([v; LANES])
        }
        #[inline(always)]
        pub fn load(v: &A32) -> F32 {
            F32(v.0)
        }
        #[inline(always)]
        pub fn store(self) -> A32 {
            A32(self.0)
        }
        #[inline(always)]
        pub fn flip(self, o: F32) -> F32 {
            F32(from_fn(|i| if o.0[i].is_sign_negative() { -self.0[i] } else { self.0[i] }))
        }
        #[inline(always)]
        pub fn min(self, o: F32) -> F32 {
            F32(from_fn(|i| if self.0[i] < o.0[i] { self.0[i] } else { o.0[i] }))
        }
        #[inline(always)]
        pub fn max(self, o: F32) -> F32 {
            F32(from_fn(|i| if self.0[i] > o.0[i] { self.0[i] } else { o.0[i] }))
        }
        #[inline(always)]
        pub fn sqrt(self) -> F32 {
            F32(self.0.map(f32::sqrt))
        }
        #[inline(always)]
        pub fn raw(self) -> U32 {
            U32(self.0.map(f32::to_bits))
        }
        /// Rounded towards zero. Only for values that fit.
        #[inline(always)]
        pub fn whole(self) -> U32 {
            U32(self.0.map(|v| v as i32 as u32))
        }
        #[inline(always)]
        pub fn narrow(v: F64) -> F32 {
            F32(v.0.map(|v| v as f32))
        }
        #[inline(always)]
        pub fn lt(self, o: F32) -> M32 {
            M32(bits(|i| self.0[i] < o.0[i]))
        }
        #[inline(always)]
        pub fn le(self, o: F32) -> M32 {
            M32(bits(|i| self.0[i] <= o.0[i]))
        }
    }
    impl F64 {
        #[inline(always)]
        pub fn splat(v: f64) -> F64 {
            F64([v; LANES])
        }
        #[inline(always)]
        pub fn load(v: &A64) -> F64 {
            F64(v.0)
        }
        #[inline(always)]
        pub fn store(self) -> A64 {
            A64(self.0)
        }
        #[inline(always)]
        pub fn widen(v: F32) -> F64 {
            F64(v.0.map(|v| v as f64))
        }
        #[inline(always)]
        pub fn le(self, o: F64) -> M64 {
            M64(bits(|i| self.0[i] <= o.0[i]))
        }
        #[inline(always)]
        pub fn lt(self, o: F64) -> M64 {
            M64(bits(|i| self.0[i] < o.0[i]))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lanes_do_what_scalars_do() {
        let (a, b) = (
            [1.5, -2.0, 0.0, 3.25, f64::INFINITY, -1.0, 7.0, 0.1],
            [2.0, -2.0, 1.0, -4.0, 1.0, 0.3, 7.5, 0.2],
        );
        let (x, y) = (F64::load(&A64(a)), F64::load(&A64(b)));
        for i in 0..LANES {
            assert_eq!((x + y).store().0[i], a[i] + b[i]);
            assert_eq!((x - y).store().0[i], a[i] - b[i]);
            assert_eq!((x * y).store().0[i], a[i] * b[i]);
            assert_eq!((x / y).store().0[i], a[i] / b[i]);
            assert_eq!((x.lt(y)).bits() >> i & 1 == 1, a[i] < b[i]);
            assert_eq!((x.le(y)).bits() >> i & 1 == 1, a[i] <= b[i]);
            assert_eq!((x.le(y) & y.le(x)).bits() >> i & 1 == 1, a[i] == b[i]);
        }
        let (c, d) = (a.map(|v| v as f32), b.map(|v| v as f32));
        let (x, y) = (F32::load(&A32(c)), F32::load(&A32(d)));
        for i in 0..LANES {
            assert_eq!((x + y).store().0[i], c[i] + d[i]);
            assert_eq!((x - y).store().0[i], c[i] - d[i]);
            assert_eq!((x * y).store().0[i], c[i] * d[i]);
            assert_eq!(x.flip(y).store().0[i], c[i] * d[i].signum());
            assert_eq!(x.min(y).store().0[i], c[i].min(d[i]));
            assert_eq!(x.max(y).store().0[i], c[i].max(d[i]));
            assert_eq!((x.le(y)).bits() >> i & 1 == 1, c[i] <= d[i]);
        }
        for i in 0..LANES {
            assert_eq!((x / y).store().0[i], c[i] / d[i]);
            assert_eq!(x.abs().sqrt().store().0[i], c[i].abs().sqrt());
            assert_eq!(x.lt(y).bits() >> i & 1 == 1, c[i] < d[i]);
            assert_eq!((!x.lt(y)).pick(x, y).store().0[i], if c[i] < d[i] { d[i] } else { c[i] });
            assert_eq!(x.lt(y).or(y.lt(x)).bits() >> i & 1 == 1, c[i] != d[i]);
            assert_eq!(F32::narrow(F64::widen(x)).store().0[i], c[i]);
            assert_eq!(F64::widen(y).store().0[i], d[i] as f64);
            assert_eq!(
                F32::of(|i| i as f32 * 1.7 - 3.0).whole().store().0[i] as i32,
                (i as f32 * 1.7 - 3.0) as i32
            );
        }
        for bits in [0, 1, 0b1010_0110, 255] {
            assert_eq!(M32::from_bits(bits).bits(), bits);
        }
        assert_eq!(F32::splat(2.0).store().0, [2.0; LANES]);
    }
    #[test]
    fn whole_numbers_wrap_and_shift() {
        let a: [u32; LANES] =
            std::array::from_fn(|i| 0x9E37_79B9u32.wrapping_mul(i as u32 * 7 + 3));
        let b: [u32; LANES] = std::array::from_fn(|i| 0x85EB_CA77u32.wrapping_mul(i as u32 + 11));
        let (x, y) = (U32::of(|i| a[i]), U32::of(|i| b[i]));
        let w = |i: usize| (a[i] as u64) << 32 | b[i] as u64;
        let v = |i: usize| (b[i] as u64) << 32 | a[i] as u64;
        let (p, q) = (U64::of(w), U64::of(v));
        for i in 0..LANES {
            assert_eq!((x + y).store().0[i], a[i].wrapping_add(b[i]));
            assert_eq!((x * y).store().0[i], a[i].wrapping_mul(b[i]));
            assert_eq!(((x ^ y) | (x & y)).store().0[i], a[i] | b[i]);
            assert_eq!(x.shl::<5>().store().0[i], a[i] << 5);
            assert_eq!(x.shr::<9>().store().0[i], a[i] >> 9);
            assert_eq!(x.reverse().store().0[i], a[i].reverse_bits());
            assert_eq!((x & U32::splat(0x3fff_ffff)).real().raw().store().0[i], a[i] & 0x3fff_ffff);
            assert_eq!(x.unit().store().0[i], (a[i] >> 8) as f32 / 16777216.0);
            assert_eq!((p + q).store()[i], w(i).wrapping_add(v(i)));
            assert_eq!((p * q).store()[i], w(i).wrapping_mul(v(i)));
            assert_eq!((p ^ q).store()[i], w(i) ^ v(i));
            assert_eq!(p.shr::<27>().store()[i], w(i) >> 27);
            assert_eq!((p.halves().0.store().0[i], p.halves().1.store().0[i]), (b[i], a[i]));
            assert_eq!(U64::widen(x).store()[i], a[i] as u64);
        }
    }
}
