"""The mountains of the picture: Apollo 17's valley from NASA's height map, under snow.

The map gives the masses and the heights. Avalanches then cut spurs and chutes into the slopes,
and flutes, ribs, craters and boulders finer than its 5 m are ours. Metres; x right, y ahead."""
import os

import numpy as np
from PIL import Image
from scipy import ndimage as nd

Image.MAX_IMAGE_PIXELS = None  # the map is large

MOON = 1737400.0  # radius
CELL = 5.0  # of the height map
CAMERA_Y, CAMERA_Z = -30.0, 2.0
SITE = 3800.0, 22200.0  # the tree on the map, metres east and north of its south-west corner
HEADING = 90.0  # the camera looks east
CUT_DEEP = 0.8  # how much of the avalanches' work shows


def smooth(lo, hi, x):
    t = np.clip((x - lo) / (hi - lo), 0, 1)
    return t * t * t * (t * (6 * t - 15) + 10)


def blur(a, sigma):
    return nd.gaussian_filter(a, sigma, mode="nearest", truncate=3)


# ---- NASA's map, without its gaps and stereo noise


def fill_gaps(a):
    """Gaps get the average of what lies round them, from coarser and coarser copies."""
    known = (a > -1e4) & (a < 1e4)

    def fill(v, w):
        if w.min() > 0 or min(v.shape) < 4:
            mean = v.sum() / max(w.sum(), 1e-9)
            return np.where(w > 0, v / np.maximum(w, 1e-9), mean).astype("f4")
        h, wide = v.shape
        odd = ((0, h % 2), (0, wide % 2))
        half = lambda m: m[::2, ::2] + m[1::2, ::2] + m[::2, 1::2] + m[1::2, 1::2]
        vv, ww = half(np.pad(v, odd, "edge")), half(np.pad(w, odd, "edge"))
        w2 = np.minimum(ww, 1)
        low = fill(vv / np.maximum(ww, 1e-9) * w2, w2)
        up = nd.zoom(low, 2, order=1, mode="nearest", grid_mode=True)[:h, :wide]
        w1 = np.minimum(w, 1)
        return (v / np.maximum(w, 1e-9) * w1 + up * (1 - w1)).astype("f4")

    return fill(np.where(known, a, 0).astype("f4"), known.astype("f4"))


def clean(heights):
    """Three bands of detail: what is no larger than its band's noise goes, craters and rims stay."""
    rest = fill_gaps(heights)
    total = np.zeros_like(rest)
    for sigma, limit, keep in ((1.2, 1.6, 0.0), (2.4, 1.1, 0.15), (4.8, 0.55, 0.55)):
        low = blur(rest, sigma)
        band = rest - low
        noise = np.sqrt(blur(band * band, sigma * 4))
        limit = limit * np.maximum(noise, 0.02)
        strong = np.maximum(np.abs(band) - limit * 1.6, 0) * np.sign(band)
        total += blur(strong + keep * (band - strong), sigma * 0.45)
        rest = low
    return (rest + total).astype("f4")


# ---- spurs and chutes


def carve(tool, work, h, cell, *settings):
    a, b = f"{work}/carve-in.bin", f"{work}/carve-out.bin"
    h.astype("<f4").tofile(a)
    tool("carve", a, h.shape[1], h.shape[0], cell, b, *settings)
    return np.fromfile(b, "<f4").reshape(h.shape)


def chutes(tool, work, z):
    """What avalanches cut, as a change of height on a 10 m grid: great spurs, then the chutes between."""
    rows, columns = z.shape[0] // 8 * 8, z.shape[1] // 8 * 8
    a = np.array(z[:rows, :columns]).reshape(rows // 2, 2, columns // 2, 2).mean((1, 3)).astype("<f4")
    a = nd.gaussian_filter(a, 3)
    rng = np.random.default_rng(5)

    def noise(shape, sigma):
        n = nd.gaussian_filter(rng.standard_normal(shape).astype("f4"), sigma, mode="wrap")
        return n / n.std()

    h = a.reshape(rows // 8, 4, columns // 8, 4).mean((1, 3))
    g = nd.gaussian_filter(h, 4)
    gy, gx = np.gradient(g, 40.0)
    steep = smooth(0.2, 0.4, np.hypot(gx, gy))
    low = nd.minimum_filter(nd.zoom(g, 0.125, order=1), 21)
    low = nd.zoom(nd.gaussian_filter(low, 6), 8, order=1, grid_mode=True, mode="nearest")
    low = low[: h.shape[0], : h.shape[1]]
    low = np.pad(low, ((0, h.shape[0] - low.shape[0]), (0, h.shape[1] - low.shape[1])), "edge")
    high = smooth(400, 1300, g - low)  # high ground gets summits and saddles
    rough = h + 25 * steep * (noise(h.shape, 5.6) + 0.5 * noise(h.shape, 2.5))
    rough = rough + high * (75 * noise(h.shape, 13) + 35 * noise(h.shape, 6))
    c = carve(tool, work, rough, 40, 80, 3, 0.45, 0.12, 400000)
    d = nd.zoom(nd.gaussian_filter(c - h, 0.45), 4, order=3, mode="nearest", grid_mode=True).astype("f4")
    b = a + d
    e = carve(tool, work, b, 10, 24, 1.6, 0.42, 0.22, 26000) - b
    d += nd.gaussian_filter(e, 0.6)
    return d


# ---- heights as the scene sees them


class Field:
    """Height of the ground, 0 at the foot of the tree."""

    def __init__(self, z, cut):
        self.z, self.cut = z, cut
        self.x, self.y = SITE
        h = np.radians(HEADING)
        self.ahead = np.sin(h), np.cos(h)
        self.right = np.cos(h), -np.sin(h)
        self.fine = None
        # The tree stands in a wide soft hollow, so that the plain beyond shows.
        self.zero = 0.0
        round_tree = np.array([-30.0, 0, 30.0, 0]), np.array([0.0, 30.0, 0, -30.0])
        self.zero = float(np.mean(self.raw(*round_tree))) - 4.5

    def on_map(self, x, y):
        """Row and column of a place."""
        return (
            (self.y + x * self.right[1] + y * self.ahead[1]) / CELL - 0.5,
            (self.x + x * self.right[0] + y * self.ahead[0]) / CELL - 0.5,
        )

    def raw(self, x, y):
        i, j = self.on_map(x, y)
        far2 = x * x + (y - CAMERA_Y) ** 2
        read = lambda a, at: nd.map_coordinates(a, at, order=1, mode="nearest", output="f8")
        v = read(self.z, [i, j])
        v += CUT_DEEP * read(self.cut, [(i + 0.5) / 2 - 0.5, (j + 0.5) / 2 - 0.5])
        if self.fine is not None:
            a, b = i - self.row0, j - self.column0
            inside = (a > 2) & (b > 2) & (a < self.fine.shape[0] - 3) & (b < self.fine.shape[1] - 3)
            v = np.where(inside, read(self.fine, [a, b]), v)
        return v - self.zero - far2 / (2 * MOON)

    def height(self, x, y):
        w = smooth(80.0, 360.0, np.hypot(x, y))  # the snow of ground.rs lies on a flat floor
        return -0.6 * (1 - w) + self.raw(x, y) * w

    def rock(self, x, y):
        """0 under snow to 1 on bare rock."""
        i, j = self.on_map(x, y)
        w = smooth(80.0, 360.0, np.hypot(x, y))
        at = [i - self.row0, j - self.column0]
        return w * nd.map_coordinates(self.bare, at, order=1, mode="constant", output="f8")


# ---- relief that 5 m data cannot hold


def add_detail(tool, work, field):
    """Flutes, ribs, craters, ledges and tracks of boulders, for the ground within 9.5 km of the camera."""
    rng = np.random.default_rng(11)
    reach, fan = 9500.0, np.radians(np.linspace(-29, 29, 15))
    corners = [(0, -600)] + [(reach * np.sin(t), reach * np.cos(t)) for t in fan]
    east = [field.x + a * field.right[0] + b * field.ahead[0] for a, b in corners]
    north = [field.y + a * field.right[1] + b * field.ahead[1] for a, b in corners]
    even = lambda v: int(v // 5) // 2 * 2
    j0, j1 = max(0, even(min(east))), min(field.z.shape[1], even(max(east)))
    i0, i1 = max(0, even(min(north))), min(field.z.shape[0], even(max(north)))
    rows, columns = np.meshgrid(np.arange(i0, i1), np.arange(j0, j1), indexing="ij")
    base = np.array(field.z[i0:i1, j0:j1])
    at = [(rows + 0.5) / 2 - 0.5, (columns + 0.5) / 2 - 0.5]
    base = base + CUT_DEEP * nd.map_coordinates(field.cut, at, order=1, mode="nearest", output="f4")
    base = nd.gaussian_filter(base, 0.9)
    shape = base.shape

    def noise(wide):
        n = nd.gaussian_filter(rng.standard_normal(shape).astype("f4"), wide / CELL / 4, mode="wrap")
        return n / n.std()

    def ridges(wide):
        return 1 - 2 * np.abs(noise(wide)).clip(0, 1.2)

    def slope(h, sigma):
        return np.hypot(*np.gradient(nd.gaussian_filter(h, sigma), CELL))

    s0 = slope(base, 3)
    # Flutes: many small slides, side by side.
    steep = smooth(0.38, 0.62, s0)
    t = base + steep * (1.3 * noise(45) + 0.8 * noise(22))
    flutes = carve(tool, work, t, 5, 16, 1.1, 0.42, 0.16, 2500, 0.40, 0.62, 1.1) - base
    h = base + 0.55 * np.clip(nd.gaussian_filter(flutes, 0.7) * steep, -14, 6)
    # Wind packs small hollows full and leaves the crests sharp.
    for sigma, low in ((5, 2.6), (2.4, 0.8)):
        q = nd.gaussian_filter(h, sigma) - low
        k = low * 1.2
        t = np.clip(0.5 + 0.5 * (q - h) / k, 0, 1)
        h = h + (q - h) * t + k * t * (1 - t)
    # Ribs of rock under thin snow, broken ever finer; long soft swells on the plain.
    where = (0.45 + 0.55 * smooth(-0.4, 0.9, noise(500))) * smooth(0.30, 0.60, s0)
    h += where * (4.6 * ridges(150) + 3.2 * ridges(78) + 2.0 * ridges(40) + 1.1 * ridges(22))
    h += (1 - smooth(0.15, 0.35, s0)) * (0.75 * noise(170) + 0.28 * noise(70))
    h += craters(rng, h) * (1 - smooth(0.22, 0.42, s0))
    # Bare rock where snow cannot lie: the steepest 40% of the slopes, sooner high up.
    top = smooth(np.percentile(base, 40), np.percentile(base, 99), base)
    s = slope(h, 1.0) + 0.16 * top + 0.055 * noise(420) + 0.03 * noise(110)
    cut = np.percentile(s[s0 > 0.35], 100 * (1 - 0.40))
    bare = np.clip(0.5 + (s - cut) / 0.36, 0, 1)
    r = smooth(0.42, 0.75, bare)
    beds = (h + 9 * noise(90) + 4 * noise(35)) / 17.0
    part = beds - np.floor(beds)
    step = (smooth(0.0, 0.45, part) - part) * 17.0  # each bed has a tread and a riser
    ledge = lambda wide: 1 - 2 * np.abs(noise(wide)).clip(0, 1)
    h = h + r * (0.32 * step + 2.6 * ledge(48) + 0.8 * ledge(21))
    h = h * r + nd.gaussian_filter(h, 0.45) * (1 - r)  # snow rounds what rock does not
    h = boulders(field, rng, noise, h, s0, i0, j0, rows, columns)
    edge = np.minimum.reduce([rows - i0, i1 - 1 - rows, columns - j0, j1 - 1 - columns]).clip(0, 80) / 80.0
    field.row0, field.column0 = i0, j0
    field.fine = (base * (1 - edge) + h * edge).astype("f4")
    field.bare = (bare * edge).astype("f4")
    low, high = (round(float(np.percentile(base, q) - field.zero)) for q in (40, 99))
    return {"cut": round(float(cut), 3), "low": low, "high": high}


def craters(rng, h):
    """Bowls softened by snow, 6 to 90 m wide; their number falls with their size to the power 2.2."""
    rows, columns = h.shape
    n = int(rows * columns * CELL * CELL / 1e6 * 130)
    wide = np.minimum(6 * rng.random(n) ** (-1 / 2.2), 90)
    x, y = rng.random(n) * columns, rng.random(n) * rows
    out = np.zeros_like(h)
    for d, px, py in zip(wide, x, y):
        r = d / 2 / CELL
        k = int(3.2 * max(r, 1)) + 1
        i, j = int(py), int(px)
        if i < k or j < k or i >= rows - k or j >= columns - k:
            continue
        yy, xx = np.mgrid[i - k : i + k + 1, j - k : j + k + 1]
        q = np.hypot(yy + 0.5 - py, xx + 0.5 - px) / max(r, 0.9)
        deep = d * (rng.uniform(0.07, 0.19) * min(1, (d / 18) ** 0.6))
        bowl = -1.0 * np.exp(-((q / 0.72) ** 2.6)) + 0.28 * np.exp(-(((q - 1.12) / 0.38) ** 2))
        out[i - k : i + k + 1, j - k : j + k + 1] += deep * bowl
    return out


def boulders(field, rng, noise, h, s0, i0, j0, rows, columns, n=230):
    """Blocks that rolled down and stopped where it gets gentle; the 16 largest left a track."""
    near = nd.gaussian_filter(nd.maximum_filter(smooth(0.55, 0.9, s0), 61), 12)
    w = near * smooth(0.10, 0.16, s0) * (1 - smooth(0.34, 0.50, s0)) * np.exp(1.6 * noise(330))
    north, east = (rows + 0.5) * 5 - field.y, (columns + 0.5) * 5 - field.x
    a = east * field.right[0] + north * field.right[1]
    b = east * field.ahead[0] + north * field.ahead[1]
    seen = (np.abs(a) < 0.47 * (b + 30)) & (b > 500) & (b < 8000)
    w = np.maximum(w * seen * np.minimum(1, 1500 / np.maximum(b, 1)), 0)
    p = (w / w.sum()).ravel().astype("f8")
    places = rng.choice(p.size, n, p=p / p.sum())
    size = np.minimum(4.2 * rng.random(n) ** (-1 / 2.6), 24)
    gy, gx = np.gradient(nd.gaussian_filter(h, 4), 5.0)
    track, wide = np.zeros_like(h), h.shape[1]
    large = np.argsort(-size)[:16]
    field.stones = []
    for q, (place, d) in enumerate(zip(places, size)):
        i, j = divmod(int(place), wide)
        y, x = i + rng.random(), j + rng.random()
        at = (x + j0) * 5 - field.x, (y + i0) * 5 - field.y
        field.stones.append((*at, d, rng.random() * 360, int(rng.integers(6)), rng.uniform(0.8, 1.25)))
        if q in large:
            roll_back(track, gy, gx, y, x, d, rng.uniform(350, 1100))
    return h + nd.gaussian_filter(track, 0.5)


def roll_back(track, gy, gx, y, x, d, long):
    """Presses the track of one boulder, from where it lies straight up the slope it came down."""
    wide = max(d * 0.55, 6.5) / 5
    vy = vx = 0.0
    for t in range(int(long / 2.5)):
        i, j = int(y), int(x)
        if not (6 < i < track.shape[0] - 7 and 6 < j < track.shape[1] - 7):
            break
        sy, sx = gy[i, j], gx[i, j]
        s = np.hypot(sy, sx) + 1e-6
        vy, vx = 0.9 * vy + 0.1 * sy / s, 0.9 * vx + 0.1 * sx / s
        m = np.hypot(vy, vx) + 1e-6
        y += 0.5 * vy / m
        x += 0.5 * vx / m
        yy, xx = np.mgrid[i - 5 : i + 6, j - 5 : j + 6]
        r = np.hypot(yy + 0.5 - y, xx + 0.5 - x) / wide
        hop = 0.75 + 0.25 * np.sin(t * 0.35)
        pressed = -0.16 * d * hop * np.exp(-(r**2) * 1.4) * (1 - t * 2.5 / long) ** 0.5
        here = track[i - 5 : i + 6, j - 5 : j + 6]
        np.minimum(here, pressed, out=here)


# ---- meshes


def write_mesh(tool, work, path, places, normals, uv, corners):
    np.concatenate([places, normals, uv], 1).astype("<f4").tofile(f"{work}/places.bin")
    corners.astype("<u4").tofile(f"{work}/corners.bin")
    tool("obj", f"{work}/places.bin", f"{work}/corners.bin", path)


def two_triangles(rows, columns, z=None):
    """The triangles of a sheet. With heights, each cell is cut where it bends less, so crests stay whole."""
    i = np.arange(rows * columns, dtype="u4").reshape(rows, columns)
    a, b, c, d = i[:-1, :-1], i[:-1, 1:], i[1:, 1:], i[1:, :-1]
    if z is not None:
        e = np.abs(z[:-1, :-1] - z[1:, 1:]) <= np.abs(z[:-1, 1:] - z[1:, :-1]) + 1.0
        a, b, c, d = (np.where(e, p, q) for p, q in ((a, b), (b, c), (c, d), (d, a)))
    halves = [np.stack(t, -1).reshape(-1, 3) for t in ([a, b, c], [a, c, d])]
    return np.concatenate(halves)


def normals_of(field, x, y, e):
    gx = (field.height(x + e, y) - field.height(x - e, y)) / (2 * e)
    gy = (field.height(x, y + e) - field.height(x, y - e)) / (2 * e)
    n = np.stack([-gx, -gy, np.ones_like(gx)], -1)
    return n / np.linalg.norm(n, axis=-1, keepdims=True)


def in_view(tool, work, field, path, columns=1400, rows=2000, half=26.5, near=9.0, far=33000.0):
    """The ground in the camera's view. Rows go where the eye sees most: even steps on the screen, more
    where a crest stands before what is behind it."""
    n, m = 4000, 420
    log_far = np.linspace(np.log(near), np.log(far), n)[:, None]
    d = np.exp(log_far)
    side = np.tan(np.radians(half))
    aside = np.linspace(-side, side, m)
    x = d * aside
    up = (field.height(x, np.broadcast_to(CAMERA_Y + d, x.shape)) - CAMERA_Z) / d
    top = np.maximum.accumulate(up, 0)
    seen = nd.gaussian_filter((up >= top - 0.0015).astype("f8"), (9, 3))
    rise = np.abs(np.gradient(up, axis=0))
    dl = log_far[1, 0] - log_far[0, 0]
    a = seen * rise / 9e-4
    b = seen * d * dl / np.maximum(5.0, 6.5 * d / 3500) * smooth(150, 700, d) + seen * dl / 0.03
    front, behind = (up >= top - 1e-5).astype("f4"), (up < top - 1e-5).astype("f4")
    crest = nd.maximum_filter(front, (41, 5)) * nd.maximum_filter(behind, (41, 5))
    crest = nd.gaussian_filter(crest, (8, 2))
    e = crest * d * dl / np.maximum(5.0, 8.0 * d / 3500) * smooth(100, 300, d)
    e = e + dl * smooth(40, 70, d) * (1 - smooth(900, 1500, d)) / 0.012 + dl / 0.03
    many = nd.gaussian_filter(np.sqrt(a * a + b * b) + e, (7, 4))
    share = np.cumsum(many, 0)
    share = (share - share[0]) / (share[-1] - share[0])
    even = np.linspace(0, 1, rows)
    lines = np.stack([np.interp(even, share[:, k], log_far[:, 0]) for k in range(m)], 1)
    lines = nd.gaussian_filter1d(lines, 4, axis=1)

    u = np.linspace(aside[0], aside[-1], columns)
    at = np.meshgrid(np.arange(rows), (u - aside[0]) / (aside[1] - aside[0]), indexing="ij")
    d = np.exp(nd.map_coordinates(lines, at, order=1))
    x, y = d * u, CAMERA_Y + d
    half_step = np.gradient(d, axis=0) * 0.5 * smooth(250, 600, d)
    p, normals, rock = np.empty((rows, columns, 3)), np.empty((rows, columns, 3)), np.empty((rows, columns))
    for i in range(0, rows, 100):
        # Heights are averaged over half a row's step, so rows between bumps agree with their neighbours.
        s = slice(i, i + 100)
        z = 0.5 * field.height(x[s], y[s])
        z = z + 0.25 * sum_of_two(field, u, d[s], half_step[s])
        p[s] = np.stack([x[s], y[s], z], -1)
        normals[s] = normals_of(field, x[s], y[s], np.maximum(2.5, d[s] * 3e-4))
        rock[s] = field.rock(x[s], y[s])
    uv = np.stack([rock, 0 * rock], -1).reshape(-1, 2)
    corners = two_triangles(rows, columns, p[..., 2])
    write_mesh(tool, work, path, p.reshape(-1, 3), normals.reshape(-1, 3), uv, corners)
    return p


def sum_of_two(field, u, d, half_step):
    both = [field.height(e * u, CAMERA_Y + e) for e in (d + half_step, d - half_step)]
    return both[0] + both[1]


def all_round(tool, work, field, path, cell=60.0, half=26.5):
    """Coarse ground all round, for shadows and light that comes back from it; low where the fine mesh lies."""
    xs, ys = np.arange(-20000, 9001, cell), np.arange(-7000, 33001, cell)
    y, x = np.meshgrid(ys, xs, indexing="ij")
    z = field.height(x, y)
    ahead = y - CAMERA_Y
    away = np.degrees(np.arctan2(np.abs(x), ahead))
    d = np.hypot(x, ahead)
    inside = smooth(half, half - 1.2, away) * smooth(30, 300, d)
    normals, rock = normals_of(field, x, y, cell / 2), field.rock(x, y)
    z -= inside * np.minimum(0.03 * d, 40)
    corners = two_triangles(len(ys), len(xs))
    hidden = ((away < half - 3) & (d > 400)).ravel()
    corners = corners[~hidden[corners].all(1)]
    used = np.zeros(x.size, bool)
    used[corners] = True
    number = np.cumsum(used) - 1
    p = np.stack([x, y, z], -1).reshape(-1, 3)[used]
    uv = np.stack([rock, 0 * rock], -1).reshape(-1, 2)[used]
    write_mesh(tool, work, path, p, normals.reshape(-1, 3)[used], uv, number[corners])


def stone(tool, work, path, k):
    """A lunar block, 10 m across: a ball cut by flat faces, with a little roughness."""
    rng, n = np.random.default_rng(100 + k), 56
    q = np.linspace(-1, 1, n)
    a, b = np.meshgrid(q, q, indexing="ij")
    p, corners = [], []
    for axis in range(3):
        for sign in (1, -1):
            c = [None] * 3
            c[axis], c[(axis + 1) % 3], c[(axis + 2) % 3] = sign * np.ones_like(a), a * sign, b
            corners.append(two_triangles(n, n) + len(p) * n * n)
            p.append(np.stack(c, -1).reshape(-1, 3))
    p, corners = np.concatenate(p), np.concatenate(corners)
    p = p / np.linalg.norm(p, axis=1, keepdims=True)
    cut = rng.normal(size=(13, 3))
    cut /= np.linalg.norm(cut, axis=1, keepdims=True)
    far = rng.uniform(0.62, 1.0, 13)
    faces = -np.log(np.exp(-14 * np.minimum(far / np.maximum(p @ cut.T, 0.05), 3)).sum(1)) / 14
    r = np.minimum(np.full(len(p), 1.25), faces)
    for often, much in ((2.1, 0.05), (4.7, 0.03), (10.0, 0.014)):
        wave = rng.normal(size=(9, 3)) * often
        r = r + much * np.sin(p @ wave.T + rng.uniform(0, 6.3, 9)).mean(1) * 1.7
    v = p * r[:, None] * 5 * np.array([1.15, 1.0, 0.85])
    flat = np.cross(v[corners[:, 1]] - v[corners[:, 0]], v[corners[:, 2]] - v[corners[:, 0]])
    _, same = np.unique(np.round(v * 500).astype(int), axis=0, return_inverse=True)
    same = same.ravel()
    total = np.zeros((same.max() + 1, 3))
    for c in range(3):
        np.add.at(total, same[corners[:, c]], flat)
    normals = total[same]
    normals /= np.linalg.norm(normals, axis=1, keepdims=True)
    if (normals * v).sum(1).mean() < 0:
        corners, normals = corners[:, ::-1], -normals
    write_mesh(tool, work, path, v, normals, np.zeros((len(v), 2)), corners)


def skin(path, p, on_film):
    """A finer sheet over the one slope where the edge of a shadow shows the mesh. It lies 0.7 m higher and
    dips under the slope at its rim."""
    p = np.array([float("%.3f" % v) for v in p.astype("f4").ravel()]).reshape(p.shape)
    x, y, far = on_film(p)
    i, j = np.nonzero((x > 2800) & (x < 2980) & (y > 1485) & (y < 1560) & (far > 3600) & (far < 4500))
    g = p[i.min() - 4 : i.max() + 5, j.min() - 4 : j.max() + 5]
    rows, columns = g.shape[:2]
    finer = lambda n: np.linspace(0, n - 1, (n - 1) * 6 + 1)
    a, b = np.meshgrid(finer(rows), finer(columns), indexing="ij")
    softer = lambda k: nd.gaussian_filter(g[..., k], 0.55) if k == 2 else g[..., k]
    q = np.stack([nd.map_coordinates(softer(k), [a, b], order=3, mode="nearest") for k in range(3)], -1)
    rim = np.minimum.reduce([a, rows - 1 - a, b, columns - 1 - b]).clip(0, 3) / 3
    q[..., 2] += -2.0 + 2.7 * rim
    n = np.cross(np.gradient(q, axis=1), np.gradient(q, axis=0))
    n /= np.linalg.norm(n, axis=-1, keepdims=True)
    n *= np.sign(n[..., 2:3])
    corners = two_triangles(*q.shape[:2])
    if np.cross(q[0, 1] - q[0, 0], q[1, 1] - q[0, 0])[2] < 0:
        corners = corners[:, ::-1]
    with open(path, "w") as f:
        np.savetxt(f, q.reshape(-1, 3), "v %.3f %.3f %.3f")
        np.savetxt(f, n.reshape(-1, 3), "vn %.4f %.4f %.4f")
        np.savetxt(f, corners[:, [0, 0, 1, 1, 2, 2]].astype(int) + 1, "f %d//%d %d//%d %d//%d")


def build(tool, tif, out, on_film):
    """Everything in the folder `out`; the terrain's materials and objects for the scene file. `on_film`
    tells where places fall on the picture."""
    os.makedirs(out, exist_ok=True)
    z = clean(np.asarray(Image.open(tif)).astype("f4")[::-1].copy())
    field = Field(z, chutes(tool, out, z))
    where = add_detail(tool, out, field)
    skin(f"{out}/skin.obj", in_view(tool, out, field, f"{out}/view.obj"), on_film)
    all_round(tool, out, field, f"{out}/rest.obj")
    for k in range(6):
        stone(tool, out, f"{out}/block{k}.obj", k)
    for f in ("places", "corners", "carve-in", "carve-out"):
        os.remove(f"{out}/{f}.bin")
    snow = {**where, "bumps": 2.8, "crags": 1.4, "ragged": 1.7}
    stones = {"cut": 0.75, "low": -900, "high": 900, "ragged": 0.5}
    materials = {
        "terrain-snow": {"shader": {"file": "snowland.wasm", "with": snow}},
        "terrain-stone": {"shader": {"file": "snowland.wasm", "with": stones}},
    }
    objects = [
        {"name": f"terrain-{n}", "shape": {"obj": f"terrain/{n}.obj"}, "material": "terrain-snow"} for n in ("view", "rest")
    ]
    for n, (east, north, d, turn, k, square) in enumerate(field.stones):
        x = east * field.right[0] + north * field.right[1]
        y = east * field.ahead[0] + north * field.ahead[1]
        z = float(field.height(np.array([x]), np.array([y]))[0]) + 0.10 * d
        c = d / 10
        place = {
            "scale": [round(float(v), 3) for v in (c * square, c / square, c * 0.9)],
            "turns": [{"axis": [0, 0, 1], "degrees": round(turn, 1)}],
            "move_to": [round(float(v), 2) for v in (x, y, z)],
        }
        shape = {"obj": f"terrain/block{k}.obj"}
        objects.append({"name": f"terrain-stone{n}", "shape": shape, "material": "terrain-stone", "place": [place]})
    objects.append({"name": "terrain-skin", "shape": {"obj": "terrain/skin.obj"}, "material": "terrain-snow"})
    return materials, objects
