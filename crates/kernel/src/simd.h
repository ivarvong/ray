// What generated SIMD code stands on: W words side by side, one work item in
// each. F, U and M are the language's float, unsigned and truth value. Clang's
// vector types give arithmetic on any chip; the rest is chosen per chip below.
// Items that are not taking part ("off" in a mask) may hold any bits, so
// nothing here may trap or go out of bounds for them.
#if !(W == 4 || W == 8 && defined(__AVX2__) && defined(__FMA__) || W == 16 && defined(__AVX512F__) && defined(__AVX512DQ__))
#error "4 words go anywhere, 8 need AVX2, 16 need AVX-512"
#endif
typedef unsigned uint;
typedef uint U __attribute__((vector_size(W * 4), aligned(W * 4)));
typedef int S __attribute__((vector_size(W * 4), aligned(W * 4)));
typedef float F __attribute__((vector_size(W * 4), aligned(W * 4)));
typedef unsigned long long U2 __attribute__((vector_size(W * 8)));
typedef double D2 __attribute__((vector_size(W * 8)));
typedef unsigned char uchar;
#define FN_ inline __attribute__((always_inline))
#define FN static inline __attribute__((always_inline))
#define EACH for (int k = 0; k < W; k++)

FN U u_(uint x) { return x - U{}; }
FN U bits(F a) { return (U)a; }
FN F floats(U a) { return (F)a; }
FN F f_(uint x) { return (F)u_(x); }
FN U lanes() { U r; EACH r[k] = k; return r; }

#if W == 16 && defined(__AVX512F__)
#include <immintrin.h>
typedef __mmask16 M;
FN M first(uint n) { return n >= 16 ? 0xFFFF : (1u << n) - 1; }
FN M all(bool x) { return x ? 0xFFFF : 0; }
FN bool any(M m) { return m != 0; }
FN uint on(M m) { return m; }
FN M both(M a, M b) { return a & b; }
FN M either(M a, M b) { return a | b; }
FN M flip(M a) { return ~a; }
FN M without(M a, M b) { return a & ~b; }
FN U sel(M m, U a, U b) { return (U)_mm512_mask_mov_epi32((__m512i)b, m, (__m512i)a); }
FN F sel(M m, F a, F b) { return (F)_mm512_mask_mov_ps((__m512)b, m, (__m512)a); }
FN M sel(M m, M a, M b) { return (m & a) | (b & ~m); }
FN M lt(F a, F b) { return _mm512_cmp_ps_mask((__m512)a, (__m512)b, _CMP_LT_OQ); }
FN M le(F a, F b) { return _mm512_cmp_ps_mask((__m512)a, (__m512)b, _CMP_LE_OQ); }
FN M eq(F a, F b) { return _mm512_cmp_ps_mask((__m512)a, (__m512)b, _CMP_EQ_OQ); }
FN M lt(U a, U b) { return _mm512_cmplt_epu32_mask((__m512i)a, (__m512i)b); }
FN M le(U a, U b) { return _mm512_cmple_epu32_mask((__m512i)a, (__m512i)b); }
FN M eq(U a, U b) { return _mm512_cmpeq_epi32_mask((__m512i)a, (__m512i)b); }
FN F fma(F a, F b, F c) { return (F)_mm512_fmadd_ps((__m512)a, (__m512)b, (__m512)c); }
FN F root(F a) { return (F)_mm512_sqrt_ps((__m512)a); }
FN U whole(F a) { return (U)_mm512_cvttps_epu32((__m512)a); }
FN U gather(const uint* b, U i, M m) { return (U)_mm512_mask_i32gather_epi32(_mm512_setzero_si512(), m, (__m512i)i, b, 4); }
FN void scatter(uint* b, U i, U v, M m) { _mm512_mask_i32scatter_epi32(b, m, (__m512i)i, (__m512i)v, 4); }
#else
typedef S M;
FN M first(uint n) { return (M)(lanes() < u_(n)); }
FN M all(bool x) { return (M)u_(x ? ~0u : 0); }
FN M both(M a, M b) { return a & b; }
FN M either(M a, M b) { return a | b; }
FN M flip(M a) { return ~a; }
FN M without(M a, M b) { return a & ~b; }
FN M lt(F a, F b) { return (M)(a < b); }
FN M le(F a, F b) { return (M)(a <= b); }
FN M eq(F a, F b) { return (M)(a == b); }
FN M lt(U a, U b) { return (M)(a < b); }
FN M le(U a, U b) { return (M)(a <= b); }
FN M eq(U a, U b) { return (M)(a == b); }
#if W == 8 && defined(__AVX2__) && defined(__FMA__)
#include <immintrin.h>
FN uint on(M m) { return _mm256_movemask_ps((__m256)m); }
FN bool any(M m) { return !_mm256_testz_si256((__m256i)m, (__m256i)m); }
FN F sel(M m, F a, F b) { return (F)_mm256_blendv_ps((__m256)b, (__m256)a, (__m256)m); }
FN F fma(F a, F b, F c) { return (F)_mm256_fmadd_ps((__m256)a, (__m256)b, (__m256)c); }
FN F root(F a) { return (F)_mm256_sqrt_ps((__m256)a); }
FN S towards_zero(F a) { return (S)_mm256_cvttps_epi32((__m256)a); }
FN U gather(const uint* b, U i, M m) { return (U)_mm256_mask_i32gather_epi32(_mm256_setzero_si256(), (const int*)b, (__m256i)i, (__m256i)m, 4); }
#elif W == 4 && defined(__wasm_simd128__)
#include <wasm_simd128.h>
FN uint on(M m) { return wasm_i32x4_bitmask((v128_t)m); }
FN bool any(M m) { return wasm_v128_any_true((v128_t)m); }
// Truth values are all ones or all zeros, for which the relaxed choice between
// lanes is the plain one, in fewer instructions.
#if defined(__wasm_relaxed_simd__)
FN F sel(M m, F a, F b) { return (F)wasm_i32x4_relaxed_laneselect((v128_t)a, (v128_t)b, (v128_t)m); }
#else
FN F sel(M m, F a, F b) { return (F)wasm_v128_bitselect((v128_t)a, (v128_t)b, (v128_t)m); }
#endif
FN F lesser(F a, F b) { return (F)wasm_f32x4_pmin((v128_t)b, (v128_t)a); }
FN F greater(F a, F b) { return (F)wasm_f32x4_pmax((v128_t)b, (v128_t)a); }
#define HAS_LESSER
FN F root(F a) { return (F)wasm_f32x4_sqrt((v128_t)a); }
FN S towards_zero(F a) { return (S)wasm_i32x4_trunc_sat_f32x4((v128_t)a); }
#if defined(FMA_RELAXED)
FN F fma(F a, F b, F c) { return (F)wasm_f32x4_relaxed_madd((v128_t)a, (v128_t)b, (v128_t)c); }
#elif defined(FMA_TWICE)
FN F fma(F a, F b, F c) { return a * b + c; }
#else
#define NO_FMA
#endif
#define NO_GATHER
#elif W == 4 && defined(__ARM_NEON)
#include <arm_neon.h>
FN bool any(M m) { return vmaxvq_u32((uint32x4_t)m) != 0; }
FN uint on(M m) { return vaddvq_u32((uint32x4_t)((U)m & U{1, 2, 4, 8})); }
FN F sel(M m, F a, F b) { return (F)vbslq_f32((uint32x4_t)m, (float32x4_t)a, (float32x4_t)b); }
FN F fma(F a, F b, F c) { return (F)vfmaq_f32((float32x4_t)c, (float32x4_t)a, (float32x4_t)b); }
FN F root(F a) { return (F)vsqrtq_f32((float32x4_t)a); }
FN S towards_zero(F a) { return (S)vcvtq_s32_f32((float32x4_t)a); }
#define NO_GATHER
#else
FN uint on(M m) { uint r = 0; EACH r |= (m[k] & 1u) << k; return r; }
FN bool any(M m) { return on(m) != 0; }
FN F sel(M m, F a, F b) { return (F)(((S)a & m) | ((S)b & ~m)); }
FN F fma(F a, F b, F c) { F r; EACH r[k] = __builtin_fmaf(a[k], b[k], c[k]); return r; }
FN F root(F a) { F r; EACH r[k] = __builtin_sqrtf(a[k]); return r; }
FN S towards_zero(F a) { S r; EACH r[k] = a[k] > -2147483648.0f && a[k] < 2147483648.0f ? (int)a[k] : 0; return r; }
#define NO_GATHER
#endif
FN U sel(M m, U a, U b) { return bits(sel(m, floats(a), floats(b))); }
FN M sel(M m, M a, M b) { return (m & a) | (b & ~m); }
#ifdef NO_GATHER
FN U gather(const uint* b, U i, M m) { U j = i & (U)m, r; EACH r[k] = b[j[k]]; return r; }
#endif
#ifdef NO_FMA
// Rounded once, by way of 64-bit floats: the product is exact there, and the
// sum is rounded to odd so that the last rounding cannot go wrong (Boldo and
// Melquiond 2008).
FN F fma(F a, F b, F c) {
    D2 p = __builtin_convertvector(a, D2) * __builtin_convertvector(b, D2), z = __builtin_convertvector(c, D2);
    D2 s = p + z, t = s - p, e = (p - (s - t)) + (z - t);
    U2 u = (U2)s;
    U2 fix = (U2)(e != 0) & (U2)(e == e) & (U2)((u & 1) == 0);
    // One step towards e: up in size when the signs agree, else down.
    U2 same = (U2)(((u ^ (U2)e) >> 63) == 0);
    u += fix & ((same & 1) | ~same);
    return __builtin_convertvector((D2)u, F);
}
#endif
// Above 2^31 a signed conversion does not reach.
FN U whole(F a) { M big = le(f_(0x4F000000), a); return sel(big, (U)towards_zero(a - f_(0x4F000000)) ^ 0x80000000u, (U)towards_zero(a)); }
FN void scatter(uint* b, U i, U v, M m) { for (uint left = on(m); left; left &= left - 1) { int k = __builtin_ctz(left); b[i[k]] = v[k]; } }
#endif

#ifndef HAS_LESSER
// Written out, compilers for other chips see their own instruction in these.
FN F lesser(F a, F b) { return sel(lt(a, b), a, b); }
FN F greater(F a, F b) { return sel(lt(b, a), a, b); }
#endif

FN int count(M m) { return __builtin_popcount(on(m)); }

FN F gather(const float* b, U i, M m) { return floats(gather((const uint*)b, i, m)); }
FN void scatter(float* b, U i, F v, M m) { scatter((uint*)b, i, bits(v), m); }
FN F down(F a) { return __builtin_elementwise_floor(a); }
#ifdef __wasm__
/// Whether `fma` rounds once on this machine. Wasm leaves that open for its
/// relaxed instruction, so whoever loads a module asks this first and, on 0,
/// takes the one built without it. Cases: a product's own rounding error, a
/// tie that a second rounding gets wrong, and a sum that cancels.
extern "C" uint fused() {
    static volatile uint in[4][4] = {{0x3F800801, 0x3F800801, 0xBF801002, 0}, {0x3F800001, 0x3F800001, 0x33800000, 0}, {0x3F7FFFFF, 0x3F800001, 0xBF800000, 0}, {0x4B7FFFFF, 0x4B7FFFFF, 0xD67FFFFE, 0}};
    uint good = 1;
    for (int c = 0; c < 4; c++) {
        const float a = __builtin_bit_cast(float, uint(in[c][0])), b = __builtin_bit_cast(float, uint(in[c][1])), d = __builtin_bit_cast(float, uint(in[c][2]));
        const F got = fma(a - F{}, b - F{}, d - F{});
        // The same, exactly: the product fits 64 bits, and here so does the sum.
        const float want = (float)((double)a * b + d);
        EACH good &= __builtin_bit_cast(uint, float(got[k])) == __builtin_bit_cast(uint, want);
    }
    return good;
}
#endif
/// Whole numbers up to 2^24, which signed conversion takes on every chip.
FN F from_whole(U a) { return __builtin_convertvector((S)a, F); }
FN U high(U a, U b) { return __builtin_convertvector((__builtin_convertvector(a, U2) * __builtin_convertvector(b, U2)) >> 32, U); }
// Exact: a/b is never nearer to the next whole number than 2^-32 of itself.
FN U over(U a, U b, M m) {
    b = sel(m, b, u_(1));
    typedef long long L2 __attribute__((vector_size(W * 8)));
    D2 x = __builtin_convertvector((L2)__builtin_convertvector(a, U2), D2), y = __builtin_convertvector((L2)__builtin_convertvector(b, U2), D2);
    return __builtin_convertvector((U2)__builtin_convertvector(x / y, L2), U);
}
FN U rest(U a, U b, M m) { return a - over(a, b, m) * b; }
FN U ones(U v) { v -= (v >> 1) & 0x55555555u; v = (v & 0x33333333u) + ((v >> 2) & 0x33333333u); return (((v + (v >> 4)) & 0x0F0F0F0Fu) * 0x01010101u) >> 24; }
FN U zeros(U v) { v |= v >> 1; v |= v >> 2; v |= v >> 4; v |= v >> 8; v |= v >> 16; return 32 - ones(v); }
FN U mirrored(U v) {
#if W == 16 && defined(__GFNI__)
    return (U)_mm512_shuffle_epi8(_mm512_gf2p8affine_epi64_epi8((__m512i)v, _mm512_set1_epi64(0x8040201008040201ull), 0), _mm512_set4_epi32(0x0C0D0E0F, 0x08090A0B, 0x04050607, 0x00010203));
#elif defined(__wasm_simd128__)
    // Four bits at a time from a table, while the bytes change places.
    const v128_t swap = wasm_i8x16_const(3, 2, 1, 0, 7, 6, 5, 4, 11, 10, 9, 8, 15, 14, 13, 12), x = wasm_i8x16_swizzle((v128_t)v, swap);
    const v128_t high = wasm_i8x16_const(0, -128, 64, -64, 32, -96, 96, -32, 16, -112, 80, -48, 48, -80, 112, -16), low = wasm_i8x16_const(0, 8, 4, 12, 2, 10, 6, 14, 1, 9, 5, 13, 3, 11, 7, 15), four = wasm_i32x4_splat(0x0F0F0F0F);
    return (U)wasm_v128_or(wasm_i8x16_swizzle(high, wasm_v128_and(x, four)), wasm_i8x16_swizzle(low, wasm_v128_and(wasm_u32x4_shr(x, 4), four)));
#else
    v = ((v >> 1) & 0x55555555u) | ((v & 0x55555555u) << 1); v = ((v >> 2) & 0x33333333u) | ((v & 0x33333333u) << 2); v = ((v >> 4) & 0x0F0F0F0Fu) | ((v & 0x0F0F0F0Fu) << 4);
    v = ((v >> 8) & 0x00FF00FFu) | ((v & 0x00FF00FFu) << 8); return v >> 16 | v << 16;
#endif
}

/// Where each lane's record or run of words starts.
struct At {
    alignas(W * 4) uint i[W];
    FN_ At(U at) { __builtin_memcpy(i, &at, sizeof i); }
    FN_ At(U slot, uint size) : At(slot * size) {}
    /// Sends lanes that are off to a place nobody reads.
    FN_ void only(M m, uint nowhere) { U at; __builtin_memcpy(&at, i, sizeof i); at = sel(m, at, u_(nowhere)); __builtin_memcpy(i, &at, sizeof i); }
};
typedef uint Q __attribute__((vector_size(16), aligned(4)));
/// Swaps rows and columns of 4 x 4 blocks: x[k] holds words of lanes k, k+4...
FN void turn(U& a, U& b, U& c, U& d) {
#if W == 16
    __m512i l0 = _mm512_unpacklo_epi32((__m512i)a, (__m512i)b), l1 = _mm512_unpacklo_epi32((__m512i)c, (__m512i)d), h0 = _mm512_unpackhi_epi32((__m512i)a, (__m512i)b), h1 = _mm512_unpackhi_epi32((__m512i)c, (__m512i)d);
    a = (U)_mm512_unpacklo_epi64(l0, l1); b = (U)_mm512_unpackhi_epi64(l0, l1); c = (U)_mm512_unpacklo_epi64(h0, h1); d = (U)_mm512_unpackhi_epi64(h0, h1);
#elif W == 8
    __m256i l0 = _mm256_unpacklo_epi32((__m256i)a, (__m256i)b), l1 = _mm256_unpacklo_epi32((__m256i)c, (__m256i)d), h0 = _mm256_unpackhi_epi32((__m256i)a, (__m256i)b), h1 = _mm256_unpackhi_epi32((__m256i)c, (__m256i)d);
    a = (U)_mm256_unpacklo_epi64(l0, l1); b = (U)_mm256_unpackhi_epi64(l0, l1); c = (U)_mm256_unpacklo_epi64(h0, h1); d = (U)_mm256_unpackhi_epi64(h0, h1);
#else
    U l0 = __builtin_shufflevector(a, b, 0, 4, 1, 5), l1 = __builtin_shufflevector(c, d, 0, 4, 1, 5), h0 = __builtin_shufflevector(a, b, 2, 6, 3, 7), h1 = __builtin_shufflevector(c, d, 2, 6, 3, 7);
    a = __builtin_shufflevector(l0, l1, 0, 1, 4, 5); b = __builtin_shufflevector(l0, l1, 2, 3, 6, 7); c = __builtin_shufflevector(h0, h1, 0, 1, 4, 5); d = __builtin_shufflevector(h0, h1, 2, 3, 6, 7);
#endif
}
FN U fours(const uint* b, const At& at, int k) {
#if W == 16
    __m512i x = _mm512_castsi128_si512(_mm_loadu_si128((const __m128i*)(b + at.i[k])));
    x = _mm512_inserti32x4(x, _mm_loadu_si128((const __m128i*)(b + at.i[k + 4])), 1);
    x = _mm512_inserti32x4(x, _mm_loadu_si128((const __m128i*)(b + at.i[k + 8])), 2);
    return (U)_mm512_inserti32x4(x, _mm_loadu_si128((const __m128i*)(b + at.i[k + 12])), 3);
#elif W == 8
    return __builtin_shufflevector(*(const Q*)(b + at.i[k]), *(const Q*)(b + at.i[k + 4]), 0, 1, 2, 3, 4, 5, 6, 7);
#else
    return *(const Q*)(b + at.i[k]);
#endif
}
/// Four words in a row for every lane: whole 128-bit loads, then a turn, in
/// place of four gathers.
FN void rows(const uint* b, const At& at, U& r0, U& r1, U& r2, U& r3) { r0 = fours(b, at, 0); r1 = fours(b, at, 1); r2 = fours(b, at, 2); r3 = fours(b, at, 3); turn(r0, r1, r2, r3); }
FN void quad(const uint* b, U i, M m, U& r0, U& r1, U& r2, U& r3) { rows(b, At(sel(m, i, U{})), r0, r1, r2, r3); }
FN void keep(uint* b, const At& at, U r0, U r1, U r2, U r3) {
    turn(r0, r1, r2, r3);
    const U r[4] = {r0, r1, r2, r3};
    for (int k = 0; k < 4; k++) for (int j = 0; j < W / 4; j++) { Q q; __builtin_memcpy(&q, (const char*)&r[k] + 16 * j, 16); *(Q*)(b + at.i[k + 4 * j]) = q; }
}
FN U as_word(U a) { return a; }
FN U as_word(F a) { return bits(a); }
FN U as_U(U a) { return a; }
FN F as_F(U a) { return floats(a); }
#if W == 16
FN U as_word(M a) { return sel(a, u_(~0u), U{}); }
FN M as_M(U a) { return _mm512_movepi32_mask((__m512i)a); }
#else
FN U as_word(M a) { return (U)a; }
FN M as_M(U a) { return (M)a; }
#endif

/// Slots of a pool, in line for the stage they need next. The last in goes
/// first, while its record is still in cache.
template <int SLOTS, int LINES> struct Lines {
    alignas(64) uint slot[LINES][SLOTS + W]; int waiting[LINES] = {};
    /// A line that fills all lanes, the earliest such; else the longest.
    int next() const {
        int best = -1, most = 0;
        for (int l = 0; l < LINES; l++) { int n = waiting[l] < W ? waiting[l] : W; if (n > most) { most = n; best = l; } }
        return best;
    }
    int longest_but(int l) const { int n = 0; for (int k = 0; k < LINES; k++) if (k != l && waiting[k] > n) n = waiting[k]; return n; }
    U leave(int l, M& got) {
        int n = waiting[l] < W ? waiting[l] : W;
        waiting[l] -= n;
        got = first(n);
        U r; __builtin_memcpy(&r, slot[l] + waiting[l], sizeof r);
        // Past the end of the line is anything at all.
        return sel(got, r, U{});
    }
    U leave_for(int l, M m, M& got) {
        U r = {}, have = {};
        for (uint left = on(m); left && waiting[l]; left &= left - 1) { int k = __builtin_ctz(left); r[k] = slot[l][--waiting[l]]; have[k] = 1; }
        got = eq(have, u_(1));
        return r;
    }
    void join(const uchar* where, U state, U s, M m) {
#if W == 16
        // Those that go the same way at once: there are few ways to go.
        alignas(64) uint a[W]; __builtin_memcpy(a, &state, sizeof a);
        for (uint left = on(m); left;) {
            const uint to = a[__builtin_ctz(left)], same = on(eq(state, u_(to))) & left;
            const int l = where[to];
            _mm512_storeu_si512(slot[l] + waiting[l], _mm512_maskz_compress_epi32((__mmask16)same, (__m512i)s));
            waiting[l] += __builtin_popcount(same);
            left &= ~same;
        }
#else
        alignas(W * 4) uint a[W], b[W]; __builtin_memcpy(a, &state, sizeof a); __builtin_memcpy(b, &s, sizeof b);
        for (uint left = on(m); left; left &= left - 1) { int k = __builtin_ctz(left), l = where[a[k]]; slot[l][waiting[l]++] = b[k]; }
#endif
    }
};

/// Scratch space: slot i of every item side by side.
FN U get(const uint* a, U i, M m) { return gather(a, i * W + lanes(), m); }
FN F get(const float* a, U i, M m) { return gather(a, i * W + lanes(), m); }
FN void put(uint* a, U i, U v, M m) { scatter(a, i * W + lanes(), v, m); }
FN void put(float* a, U i, F v, M m) { scatter(a, i * W + lanes(), v, m); }

/// Items still to do. Threads share the counter and take a run at a time, so
/// that neighbours stay together.
struct Items {
    uint* next; uint items, at, end;
    /// New items for the lanes in `m`; `got` says which found one.
    U take(M m, M& got) {
        U r = {}, have = {};
        for (uint left = on(m); left; left &= left - 1) {
            if (at == end) {
                uint from = __atomic_fetch_add(next, 64, __ATOMIC_RELAXED);
                if (from >= items) { __atomic_store_n(next, items, __ATOMIC_RELAXED); break; }
                at = from; end = items - from < 64 ? items : from + 64;
            }
            int k = __builtin_ctz(left);
            r[k] = at++; have[k] = 1;
        }
        got = eq(have, u_(1));
        return r;
    }
};

#ifdef TALLY
extern "C" { unsigned long long tally[3 * TALLY]; }
/// Counted per thread and added up when a thread is through: shared counters
/// would cost more than what they count.
struct Tally {
    unsigned long long n[3 * TALLY] = {};
    ~Tally() { for (int i = 0; i < 3 * TALLY; i++) __atomic_fetch_add(&tally[i], n[i], __ATOMIC_RELAXED); }
};
static thread_local Tally mine;
struct Timer { int n; unsigned long long from = __builtin_readcyclecounter(); ~Timer() { mine.n[3 * n + 2] += __builtin_readcyclecounter() - from; } };
#define SEEN(k, m) mine.n[3 * k]++, mine.n[3 * k + 1] += count(m);
#define TIMED(k) Timer timer{k};
#else
#define SEEN(k, m)
#define TIMED(k)
#endif
