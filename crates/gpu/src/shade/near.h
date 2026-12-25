
// `near::marks` for one item after another, with the lanes on what landed: a
// dozen or so in most buckets, so one step or a few in place of as many turns
// as the fullest bucket has.
FN F some(const uint* p) { F r; __builtin_memcpy(&r, p, sizeof r); return r; }
FN k_marks_out marks(M m, F px, F py, F pz, F r2, U from, U n, U apart, const uint* close) {
    alignas(64) float x[W], y[W], z[W], r[W]; alignas(64) uint i[W], many[W], out[W] = {};
    __builtin_memcpy(x, &px, sizeof x); __builtin_memcpy(y, &py, sizeof x); __builtin_memcpy(z, &pz, sizeof x); __builtin_memcpy(r, &r2, sizeof x);
    __builtin_memcpy(i, &from, sizeof x); __builtin_memcpy(many, &n, sizeof x);
    for (uint left = on(m); left; left &= left - 1) {
        const int k = __builtin_ctz(left);
        const uint a = apart[k]; const uint* at = close + i[k];
        uint got = 0;
        for (uint j = 0; j < many[k]; j += W) {
            const F dx = some(at + j) - x[k], dy = some(at + a + j) - y[k], dz = some(at + 2 * a + j) - z[k];
            got |= on(lt(fma(dz, dz, fma(dy, dy, dx * dx)), r[k] - F{})) << j;
        }
        out[k] = many[k] < 32 ? got & ((1u << many[k]) - 1) : got;
    }
    U u; __builtin_memcpy(&u, out, sizeof u);
    return { u };
}
