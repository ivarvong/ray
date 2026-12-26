"""The cable from the rover to the tree, as one mesh: down from the socket, and in loose bends over the snow."""
import numpy as np

RADIUS = 0.022
FROM_THE_SIDE = 10  # corners of its cross section


def heights(path, xy):
    """Of the ground's own mesh, at places near the cable."""
    lo, hi = xy.min(0) - 0.3, xy.max(0) + 0.3
    p = []
    for l in open(path):
        if l.startswith("v "):
            q = [float(v) for v in l.split()[1:4]]
            if lo[0] < q[0] < hi[0] and lo[1] < q[1] < hi[1]:
                p.append(q)
        elif l.startswith("f"):
            break
    p = np.array(p)
    out = []
    for q in xy:
        d = ((p[:, :2] - q) ** 2).sum(1)
        i = np.argpartition(d, 6)[:6]
        out.append(np.average(p[i, 2], weights=1 / (d[i] + 1e-5)))
    return np.array(out)


def lay(a, b, ground, slack=1.03, bow=-3.4):
    """Its middle line from a to b, in steps of 2 cm. `bow`: how far it swings to one side, in metres."""
    a, b = np.array(a, float), np.array(b, float)
    way = b[:2] - a[:2]
    far = np.hypot(*way)
    way /= far
    side = np.array([-way[1], way[0]])
    rng = np.random.default_rng(1)
    n = max(200, int(far * 90))
    t = np.linspace(0, 1, n)
    wave = lambda k: rng.uniform(0.5, 1) / k * np.sin(2 * np.pi * k * far / 5.5 * t + rng.uniform(0, 6.28))
    off = sum(wave(k) for k in (1, 1.7, 3.1))
    off *= np.clip(t * far / 1.2, 0, 1) * np.clip((1 - t) * far / 0.8, 0, 1)
    lo, hi = 0.0, 3.0  # as much of the waves as makes it `slack` times as long as the way
    for _ in range(40):
        m = (lo + hi) / 2
        long = np.hypot(np.diff(t * far), np.diff(m * off)).sum()
        lo, hi = (m, hi) if long < far * slack else (lo, m)
    xy = a[:2] + np.outer(t * far, way) + np.outer(lo * off + bow * np.sin(np.pi * t**0.9), side)
    z = heights(ground, xy) + RADIUS * 0.35
    # Out of the socket a little, then down, meeting the ground flat.
    u = np.clip(t * far / 0.55, 0, 1)
    z = np.where(u < 1, z + (a[2] - z) * (1 - u**1.5) ** 3, z)
    u = np.clip((1 - t) * far / 0.25, 0, 1)
    z = np.where(u < 1, np.maximum(z, b[2] + (z - b[2]) * u), z)
    p = np.column_stack([xy, z])
    p[0], p[-1] = a, b
    s = np.r_[0, np.cumsum(np.linalg.norm(np.diff(p, axis=0), axis=1))]
    even = np.linspace(0, s[-1], int(s[-1] / 0.02) + 2)
    p = np.column_stack([np.interp(even, s, p[:, i]) for i in range(3)])
    for _ in range(3):
        p[1:-1] = p[1:-1] * 0.5 + (p[:-2] + p[2:]) * 0.25
    return p


def write(path, a, b, ground, ease_over):
    """`ease_over(places)` lifts the finished rings where the cable crosses boot prints."""
    p = lay(a, b, ground)
    w = np.gradient(p, axis=0)
    w /= np.linalg.norm(w, axis=1, keepdims=True)
    across, v = np.zeros_like(p), np.cross(w[0], [0.3, 0.2, 1.0])
    for i in range(len(p)):
        v = v - w[i] * v.dot(w[i])
        v /= np.linalg.norm(v)
        across[i] = v
    other = np.cross(w, across)
    k = FROM_THE_SIDE
    turn = np.arange(k) * 2 * np.pi / k
    normals = across[:, None] * np.cos(turn)[None, :, None] + other[:, None] * np.sin(turn)[None, :, None]
    rings = np.round(p[:, None] + normals * RADIUS, 5)
    rings[:, :, 2] += ease_over(rings.mean(1))[:, None]
    i = np.arange(len(p) - 1)[:, None] * k + np.arange(k)[None]
    j = np.arange(len(p) - 1)[:, None] * k + (np.arange(k)[None] + 1) % k
    corners = [np.stack(c, -1).reshape(-1, 3) for c in ([i, j, j + k], [i, j + k, i + k])]
    corners = np.concatenate(corners) + 1
    with open(path, "w") as f:
        np.savetxt(f, rings.reshape(-1, 3), "v %.5f %.5f %.5f")
        np.savetxt(f, normals.reshape(-1, 3), "vn %.3f %.3f %.3f")
        np.savetxt(f, corners[:, [0, 0, 1, 1, 2, 2]], "f %d//%d %d//%d %d//%d")
