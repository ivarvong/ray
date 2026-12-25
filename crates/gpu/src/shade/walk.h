// The way of one ray through the tree, for 4 lanes: `Walk::node`, `leaf` and
// `back` again, bit for bit, with the lanes on a node's four boxes and on four
// things of a leaf in place of on four rays. Nobody waits for others here, and
// nothing is turned from rows to columns but what is in a leaf.
struct walk_words { float ox, oy, oz, dx, dy, dz, ix, iy, iz; uint link; float t; uint prim; float u, v; uint what, any; };
FN F four(const uint* p) { return (F)(U)*(const Q*)p; }
FN F splat(float x) { return x - F{}; }
FN uint walk(walk_words& w, const uint* nodes, const uint* prims) {
    const F ox = splat(w.ox), oy = splat(w.oy), oz = splat(w.oz), ix = splat(w.ix), iy = splat(w.iy), iz = splat(w.iz);
    // As many as `STACK`, which `tree::graft` keeps to.
    uint links[40]; float enters[40];
    const F dx = splat(w.dx), dy = splat(w.dy), dz = splat(w.dz);
    uint link = w.link, depth = 0;
    float far = w.t;
    for (;;) {
        while (link < 0x80000000u) {
            const uint* n = nodes + link * 32;
            const F x0 = (four(n) - ox) * ix, y0 = (four(n + 4) - oy) * iy, z0 = (four(n + 8) - oz) * iz;
            const F x1 = (four(n + 12) - ox) * ix, y1 = (four(n + 16) - oy) * iy, z1 = (four(n + 20) - oz) * iz;
            const F enter = greater(lesser(x0, x1), greater(lesser(y0, y1), greater(lesser(z0, z1), F{})));
            const F leave = lesser(greater(x0, x1), lesser(greater(y0, y1), lesser(greater(z0, z1), splat(__builtin_inff())))) * splat(1.0000004f);
            const uint hit = on(without(le(enter, lesser(leave, splat(far))), eq(*(const Q*)(n + 24) + U{}, u_(~0u))));
            uint left = hit;
            if (!left) goto back;
            const int i = __builtin_ctz(left); left &= left - 1;
            if (!left) { link = n[24 + i]; continue; }
            alignas(16) float e[4]; __builtin_memcpy(e, &enter, 16);
            const int j = __builtin_ctz(left); left &= left - 1;
            if (!left) {
                int near = i, away = j;
                if (e[j] < e[i]) { near = j; away = i; }
                links[depth] = n[24 + away]; enters[depth++] = e[away];
                link = n[24 + near];
                continue;
            }
            // More of them in the order that `node` puts them in, ties and all.
            uint l[4];
            for (int k = 0; k < 4; k++) { const bool h = hit >> k & 1; l[k] = h ? n[24 + k] : ~0u; e[k] = h ? e[k] : __builtin_inff(); }
            static const unsigned char PAIRS[5][2] = {{0, 1}, {2, 3}, {0, 2}, {1, 3}, {1, 2}};
            #pragma clang loop unroll(full)
            for (int p = 0; p < 5; p++) {
                const int a = PAIRS[p][0], b = PAIRS[p][1];
                if (e[b] < e[a]) { const float x = e[a]; e[a] = e[b]; e[b] = x; const uint y = l[a]; l[a] = l[b]; l[b] = y; }
            }
            if (l[3] != ~0u) { links[depth] = l[3]; enters[depth++] = e[3]; }
            links[depth] = l[2]; enters[depth++] = e[2];
            links[depth] = l[1]; enters[depth++] = e[1];
            link = l[0];
        }
        if (link == ~0u) break;
        {
            const uint n = ((link >> 28) & 7) + 1, from = link & 0x0FFFFFFF;
            bool found = false;
            for (uint at = 0; at < n; at += 4) {
                const M m = first(n - at < 4 ? n - at : 4);
                const U which = u_(from + at) + lanes();
                const auto h = k_meet(m, which, ox, oy, oz, dx, dy, dz, splat(far), prims);
                for (uint left = on(both(m, lt(h.r0, splat(far)))); left; left &= left - 1) {
                    const int k = __builtin_ctz(left);
                    if (h.r0[k] < far) { far = h.r0[k]; w.prim = which[k]; w.u = h.r2[k]; w.v = h.r3[k]; w.what = h.r4[k]; found = true; }
                }
            }
            if (found && w.any) break;
        }
    back:
        link = ~0u;
        while (depth > 0) { depth--; if (enters[depth] < far) { link = links[depth]; break; } }
    }
    w.t = far;
    // `TURN` for any hit, or the case of what was met.
    return w.any ? 0 : w.what + 3;
}
