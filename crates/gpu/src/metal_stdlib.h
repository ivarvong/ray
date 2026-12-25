// Just enough of Metal's standard library for generated kernels to compile as
// C++ and run on a CPU. It tests the text we generate, not Apple's compiler.
// Without <cmath>, whose functions Apple also puts where these would clash.
#pragma once
#include <cstdint>
#include <cstring>
typedef uint32_t uint;
#define device
#define kernel static
namespace metal {
template <class T, class S> inline T as_type(S s) { static_assert(sizeof(T) == sizeof(S), "same size"); T t; std::memcpy(&t, &s, sizeof t); return t; }
inline float fma(float a, float b, float c) { return __builtin_fmaf(a, b, c); }
inline float sqrt(float a) { return __builtin_sqrtf(a); }
inline float floor(float a) { return __builtin_floorf(a); }
namespace precise { using metal::sqrt; }
inline uint popcount(uint a) { return __builtin_popcount(a); }
inline uint clz(uint a) { return a ? __builtin_clz(a) : 32; }
inline uint reverse_bits(uint a) { return __builtin_bitreverse32(a); }
inline uint mulhi(uint a, uint b) { return uint((uint64_t(a) * b) >> 32); }
}
