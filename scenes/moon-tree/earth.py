"""The Earth of the picture: a real day, September 7, 2017, from NASA's satellite pictures.

Their colors are turned back into how much light the ground and the clouds return. Sunlight then
goes through air, haze and ozone to the tops of the clouds and back out to us, with shadows,
glints on the sea and the blue rim. Sizes in km; on the disc x is right, y up, z towards us, and
1 is the edge. A brightness of 1 is a white sheet that faces the Sun."""
import struct
import zlib

import numpy as np
from PIL import Image
from scipy import ndimage as nd

DAY = "2017-09-07"
SIZE = 6.0  # degrees across; from the Moon it is really 1.9
RIGHT, HEIGHT = 7.7, 14.0  # where it stands, degrees from straight ahead
SUN_LEFT, SUN_HEIGHT = 75.0, 10.0
FACING = -28.0  # the longitude that looks at us
SEASON = 5.9  # degrees the Sun stands north of the equator on that day
CAMERA = 2.2, 5.8  # where the camera looks, degrees right and up
FAR = 2e6  # metres to the sheet it is painted on
BRIGHT, VIVID = 1.35, 1.7  # choices of looks: brighter and more colorful than life

R, TOP = 6371.0, 80.0  # the Earth, and where its air ends
WAVES = np.array([636.0, 549.0, 470.0])  # nm, what red, green and blue stand for
AIR = 0.00877 * (WAVES / 1000) ** -4.08  # optical depths straight up
OZONE = np.array([0.036, 0.026, 0.003])
HAZE = 0.045 * (WAVES / 550) ** -1.0
AIR_THINS, HAZE_THINS = 8.0, 1.5  # km up to a third as dense
LUMA = np.array([0.2126, 0.7152, 0.0722])


def step(a, b, x):
    t = np.clip((x - a) / (b - a), 0, 1)
    return t * t * (3 - 2 * t)


def unit(v):
    v = np.asarray(v, float)
    return v / np.linalg.norm(v)


# ---- the maps


def maps(data):
    """Light returned, share of cloud and share of sea; 8192 x 4096, north up, from 180 west."""
    tile = lambda i, j: np.asarray(Image.open(f"{data}/viirs-{i}-{j}.png").convert("RGB"))
    v = np.vstack([np.hstack([tile(i, j) for i in range(4)]) for j in (1, 0)])
    void = nd.binary_opening(v.max(2) < 3, iterations=6)
    # The tone curve that NASA's true-color imagery is made with, run backwards.
    curve = np.array([0, 30, 60, 120, 190, 255]) / 255 * 1.05
    light = np.interp(v.astype(np.float32), [0, 110, 160, 210, 240, 255], curve).astype(np.float32)
    # Another NASA picture, without clouds, tells sea from land.
    b = Image.open(f"{data}/blue-marble.jpg").convert("RGB").resize((8192, 4096), Image.LANCZOS)
    b = np.asarray(b, np.float32) / 255
    b = np.where(b <= 0.04045, b / 12.92, ((b + 0.055) / 1.055) ** 2.4).astype(np.float32)
    sea = ((b[..., 2] > 1.25 * b[..., 0]) & (b.max(2) < 0.10)).astype(np.float32)
    sea = nd.gaussian_filter(nd.median_filter(sea, 3), 0.7)
    # The satellite saw the Sun mirrored in the sea as pale streaks, one an orbit: smooth and gray, where
    # cloud is broken. What a darkest-nearby filter leaves of them comes off the sea.
    low = nd.percentile_filter(light[..., 0][::4, ::4], 12, size=15, mode="wrap")
    low = nd.zoom(nd.gaussian_filter(low, 5, mode="wrap"), 4, order=1)[:4096, :8192]
    streaks = np.maximum(low - 0.012, 0) * (1 - step(0.10, 0.30, low)) * sea
    light = fill_poles(np.maximum(light - streaks[..., None], 0.004), void)
    # Cloud is brighter than the ground below ever is, and near white.
    m = light.min(2)
    clear = np.where(sea > 0.5, 0.03, np.minimum(b.min(2) + 0.04, 0.5))
    white = 1 - np.clip((light.max(2) - m) / (light.max(2) + 0.02), 0, 1)
    cloud = step(0, 0.55, (m - clear) / (1 - clear)) * step(0.35, 0.75, white)
    light = np.minimum(light, 0.98).astype(np.float32)
    return [a.astype(np.float16).astype(np.float32) for a in (light, cloud, sea)]


def fill_poles(light, void):
    """Where it was polar night there is no data: the weather at the edge, turned over, fading into ice."""
    rows = np.arange(4096)[:, None] * np.ones((1, 8192), int)
    south = rows > 2048
    bad = nd.binary_dilation(void, iterations=14)
    first = np.where((bad & south).any(0), np.argmax(bad & south, 0), 4096)
    last = np.where((bad & ~south).any(0), 2048 - np.argmax((bad & ~south)[2048::-1], 0), -1)
    first = nd.minimum_filter1d(first, 9, mode="wrap")
    last = nd.maximum_filter1d(last, 9, mode="wrap")
    turned = np.where(rows >= first, 2 * first - rows - 1, np.where(rows <= last, 2 * last - rows + 1, rows))
    turned = np.broadcast_to(turned.clip(0, 4095)[..., None], light.shape)
    full = np.take_along_axis(light, turned, 0)
    far = np.where(rows >= first, rows - first, np.where(rows <= last, last - rows, 0))
    w = 0.85 * step(0, 330, far)
    return (full * (1 - w)[..., None] + (np.where(south, 0.75, 0.5) * w)[..., None]).astype(np.float32)


# ---- the air

HEIGHTS = np.concatenate([[0], np.geomspace(0.3, TOP, 47)])
SLANTS = np.linspace(-0.30, 1, 1301)


def density(h):
    """Of air, haze and ozone."""
    ozone = np.exp(-0.5 * ((h - 22) / 5.5) ** 2) / (5.5 * np.sqrt(2 * np.pi))
    return np.exp(-h / AIR_THINS), np.exp(-h / HAZE_THINS), ozone


def sun_table():
    """How much sunlight gets to each height, by how high the Sun stands there."""
    h, mu = np.meshgrid(HEIGHTS, SLANTS, indexing="ij")
    r0 = R + h
    far = -r0 * mu + np.sqrt(np.maximum((r0 * mu) ** 2 + (R + TOP) ** 2 - r0**2, 0))
    t = np.linspace(0, 1, 161) ** 2
    passed = [0, 0, 0]
    for m, d in zip(0.5 * (t[1:] + t[:-1]), np.diff(t)):
        way = m * far
        up = np.sqrt(r0 * r0 + way * way + 2 * r0 * mu * way) - R
        passed = [a + b * d * far for a, b in zip(passed, density(np.maximum(up, 0)))]
    a, b, c = passed
    depth = [AIR[k] * a / AIR_THINS + HAZE[k] * b / HAZE_THINS + OZONE[k] * c for k in range(3)]
    # The Earth itself is in the way, over the Sun's half a degree and the bending of light.
    horizon = -np.sqrt(np.maximum(1 - (R / r0) ** 2, 0))
    return np.stack([np.exp(-d) for d in depth], -1) * step(-0.012, 0.003, mu - horizon)[..., None]


SUN = []


def sunlight(h, mu):
    if not SUN:
        SUN.append(sun_table())
    i = np.interp(h, HEIGHTS, np.arange(len(HEIGHTS)))
    j = np.clip((mu - SLANTS[0]) / (SLANTS[1] - SLANTS[0]), 0, len(SLANTS) - 1)
    read = lambda k: nd.map_coordinates(SUN[0][..., k], [i, j], order=1, mode="nearest")
    return np.stack([read(k) for k in range(3)], -1)


def air(rho, phi, s, end, n=96):
    """Light that the air scatters to us, and what it lets through from height `end`, by distance
    from the middle of the disc and angle round it."""
    r, p = np.meshgrid(rho * R, phi, indexing="ij")
    x, y = r * np.cos(p), r * np.sin(p)
    top = np.sqrt(np.maximum((R + TOP) ** 2 - r * r, 0))
    hit = r < R + end
    bottom = np.where(hit, np.sqrt(np.maximum((R + end) ** 2 - r * r, 0)), -top)
    c = s[2]
    from_air = 3 / (16 * np.pi) * (1 + c * c)
    g = 0.7
    from_haze = (1 - g * g) / (4 * np.pi * (1 + g * g + 2 * g * c) ** 1.5)
    through = np.ones(r.shape + (3,))
    light = np.zeros_like(through)
    # Steps close together where the air is thick: at the bottom, or halfway when it goes past.
    w = np.linspace(0, 1, n + 1)
    past = 0.5 + 0.5 * np.sign(w - 0.5) * np.abs(2 * w - 1) ** 1.8
    a = np.where(hit[..., None], 1 - (1 - w) ** 2.5, past)
    z = top[..., None] + (bottom - top)[..., None] * a
    for i in range(n):
        middle, dz = 0.5 * (z[..., i] + z[..., i + 1]), z[..., i] - z[..., i + 1]
        q = np.sqrt(r * r + middle * middle)
        h = np.maximum(q - R, 0)
        mu = (x * s[0] + y * s[1] + middle * s[2]) / q
        some_air, some_haze, some_ozone = density(h)
        sa = some_air[..., None] * AIR / AIR_THINS
        sh = some_haze[..., None] * HAZE / HAZE_THINS
        lost = (sa + sh + some_ozone[..., None] * OZONE) * dz[..., None]
        t = np.exp(-lost)
        inside = (1 - t) / np.maximum(lost, 1e-9) * dz[..., None]
        sun = sunlight(h, mu)
        # Scattered once; and what comes round again, about as much as the air below is thick.
        again = AIR * 0.9 * np.maximum(mu + 0.12, 0)[..., None] ** 0.7
        again = again * np.exp(-0.6 * AIR / np.maximum(mu + 0.15, 0.03)[..., None]) * (mu > -0.12)[..., None]
        one = sa * (from_air * sun + again / (4 * np.pi)) + sh * (from_haze * sun + again / (4 * np.pi))
        light += through * inside * np.pi * one
        through *= t
    return light, through


# ---- all together


def shade(x, y, s, data):
    """The disc's light at places x, y, for sunlight from s."""
    light, cloud, sea = maps(data)
    north = pole(s)
    towards_us = np.array([0, 0, 1.0])
    east = unit(np.cross(north, towards_us))
    front = np.cross(east, north)
    r = np.hypot(x, y)
    px = abs(x[0, 1] - x[0, 0])
    layers = [light[..., 0], light[..., 1], light[..., 2], cloud, sea]

    def look(x, y):
        z = np.sqrt(np.maximum(1 - x * x - y * y, 0))
        along = lambda a: x * a[0] + y * a[1] + z * a[2]
        lat = np.arcsin(np.clip(along(north), -1, 1))
        lon = np.deg2rad(FACING) + np.arctan2(along(east), along(front))
        rows, columns = cloud.shape
        at = [(0.5 - lat / np.pi) * rows - 0.5, ((lon / (2 * np.pi) + 0.5) % 1) * columns - 0.5]
        return [nd.map_coordinates(a, at, order=1, mode="grid-wrap") for a in layers]

    got = 0
    for i in range(3):
        for j in range(3):
            xx, yy = x + ((i + 0.5) / 3 - 0.5) * px, y + ((j + 0.5) / 3 - 0.5) * px
            f = np.minimum(1, 0.99999 / np.maximum(np.hypot(xx, yy), 1e-9))
            got = got + np.stack(look(xx * f, yy * f)) / 9
    base, c, sea = np.moveaxis(got[:3], 0, -1), got[3], got[4]
    z = np.sqrt(np.maximum(1 - r * r, 0))
    f = np.where(r < 1, 1, 1 / np.maximum(r, 1e-9))
    nx, ny = x * f, y * f
    mu = nx * s[0] + ny * s[1] + z * s[2]
    # Thick cloud is high cloud, more or less.
    h = 9.0 * nd.gaussian_filter(c, 0.7) ** 1.3
    # Clouds' shadows on each other: walk towards the Sun over the tops.
    lit = np.ones_like(x)
    near = (r < 1) & (mu > -0.06) & (mu < 0.75)
    start = [(1 + h[near] / R) * a[near] for a in (nx, ny, z)]
    block = np.zeros(start[0].shape)
    x0, y0 = x[0, 0], y[0, 0]
    dx, dy = x[0, 1] - x0, y[1, 0] - y0
    for t in np.geomspace(4, 260, 34):  # km
        a, b, d = (p + q * t / R for p, q in zip(start, s))
        up = (np.sqrt(a * a + b * b + d * d) - 1) * R
        there = nd.map_coordinates(h, [(b - y0) / dy, (a - x0) / dx], order=1, mode="nearest")
        block = np.maximum(block, (there - up) / (0.35 + 0.016 * t) * (d > 0))
    lit[near] = 1 - 0.75 * step(0.0, 1.6, block)
    # Slopes of the tops that lean to the Sun catch more of it.
    gy, gx = np.gradient(nd.gaussian_filter(h, 1.0), dy * R, dx * R)
    g = np.minimum(1, 0.25 / np.maximum(np.hypot(gx, gy), 1e-9)) * step(0.02, 0.3, z)
    lean = -(gx * s[0] + gy * s[1]) * g * z * 0.8
    sun = sunlight(h, mu)
    direct = np.maximum(np.maximum(mu, 0) + lean * step(-0.03, 0.10, mu), 0)
    direct = sun * direct[..., None] * lit[..., None]
    direct += sun * (0.012 * step(-0.05, 0.02, mu) * c)[..., None]  # tops that see the Sun over the edge
    sky = AIR * np.array([0.8, 0.85, 0.9]) * np.maximum(mu + 0.10, 0)[..., None] ** 0.8
    sky = sky * np.exp(-0.7 * AIR / np.maximum(mu + 0.12, 0.03)[..., None]) * (mu > -0.10)[..., None]
    water = np.array([0.003, 0.011, 0.032])
    open_sea = (sea * (1 - step(0.0, 0.25, c)))[..., None]
    a = base * (1 - open_sea) + (np.minimum(base, 0.05) * 0.25 + water) * open_sea
    # Cloud sends a little more back along low lines of sight than a flat white sheet.
    a = a * (1 + 0.12 * (c * (1 - z) ** 2))[..., None]
    out = a * (direct + sky)
    # The Sun in the sea, broken by waves in a wind of 6 m/s (Cox and Munk).
    half = unit(s + towards_us)
    ch = np.clip(nx * half[0] + ny * half[1] + z * half[2], 1e-3, 1)
    s2 = 0.003 + 0.00512 * 6.0
    mirror = 0.02 + 0.98 * (1 - np.dot(half, towards_us)) ** 5
    glint = np.pi * mirror * np.exp(-(1 / ch**2 - 1) / s2) / (np.pi * s2) / (4 * np.maximum(z, 0.08) * ch**4)
    glint = glint * (sea * (1 - step(0, 0.35, c))) * step(0, 0.1, mu) * lit * 0.65
    out += sun**0.35 * sun.mean(-1, keepdims=True) ** 0.65 * glint[..., None]
    # The air in front, worked out on a coarse fan, for the ground and for tops 10 km up.
    ends = [(0, 0.9, 60), (0.9, 0.99, 60), (0.99, 1.0, 60), (1.0, 1 + TOP / R, 120)]
    rho = np.concatenate([np.linspace(*e)[i > 0 :] for i, e in enumerate(ends)])
    phi = np.linspace(-np.pi, np.pi, 361)
    ground = air(np.minimum(rho, 1 - 1e-7), phi, s, 0.0)
    tops = air(np.minimum(rho, 1 + 9 / R), phi, s, 10.0)
    past = air(rho, phi, s, 0.0)
    at = [np.interp(r, rho, np.arange(len(rho))), (np.arctan2(y, x) + np.pi) / (2 * np.pi) * 360]
    read = lambda a, k: nd.map_coordinates(a[..., k], at, order=1, mode="nearest")
    take = lambda a: np.stack([read(a, k) for k in range(3)], -1)
    hh = np.clip(h / 10, 0, 1)[..., None]
    haze = take(ground[0]) * (1 - hh) + take(tops[0]) * hh
    through = take(ground[1]) * (1 - hh) + take(tops[1]) * hh
    globe, beyond = out * through + haze, take(past[0])
    edge = np.clip((1 - r) / px + 0.5, 0, 1)[..., None]
    globe, beyond = vivid(globe), vivid(beyond)
    all_of_it = np.where(r[..., None] < 1 + 2 * px, globe * edge + beyond * (1 - edge), beyond)
    return all_of_it * (r < 1 + TOP / R)[..., None]


def vivid(c):
    """More color; grays stay gray."""
    g = (c @ LUMA)[..., None]
    return np.maximum(g + (c - g) * VIVID, 0)


def pole(s):
    """The way of the north pole, so that the Sun stands over SEASON and we over the equator."""
    d = np.deg2rad(SEASON)
    to = np.arctan2(s[1], s[0])
    off = np.arccos(np.clip(np.sin(d) / np.hypot(s[0], s[1]), -1, 1))
    one = max((to - off, to + off), key=np.sin)
    return np.array([np.cos(one), np.sin(one), 0.0])


# ---- as an object in the scene


def towards(right, height):
    r, h = np.deg2rad([right, height])
    return np.array([np.sin(r) * np.cos(h), np.cos(r) * np.cos(h), np.sin(h)])


def write_png(path, rgb):
    """16 bits a channel, sRGB."""
    v = np.clip(rgb, 0, 1)
    v = np.where(v <= 0.0031308, 12.92 * v, 1.055 * v ** (1 / 2.4) - 0.055)
    v = (v * 65535 + np.random.default_rng(1).random(v.shape)).clip(0, 65535).astype(">u2")
    h, w, _ = v.shape
    raw = np.empty((h, 1 + w * 6), np.uint8)
    raw[:, 0] = 0
    raw[:, 1:] = v.reshape(h, w * 3).view(np.uint8).reshape(h, w * 6)
    piece = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
    head = piece(b"IHDR", struct.pack(">IIBBBBB", w, h, 16, 2, 0, 0, 0))
    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + head + piece(b"IDAT", zlib.compress(raw.tobytes(), 6)) + piece(b"IEND", b""))


def build(data, out, w=2048):
    """Writes earth.png and earth.obj: a flat sheet far away with a picture of the globe on it. It leans, to
    face both the Sun and us, and the scene's own Sun lights it."""
    e, sun = towards(RIGHT, HEIGHT), towards(-SUN_LEFT, SUN_HEIGHT)
    right = unit(np.cross(e, [0, 0, 1]))
    up = np.cross(right, e)
    s = np.array([sun @ right, sun @ up, -(sun @ e)])  # the Sun as seen on the disc
    n = unit(sun * 0.75 - e * 0.45)  # the way the sheet faces
    slant = n @ sun
    assert slant > 0.2 and n @ -e > 0.25, "the Earth is nearly new: no sheet can face the Sun and us"
    middle = e * FAR
    onto = lambda d: d * ((middle @ n) / (d @ n))[..., None]  # where a line of sight meets the sheet
    # Round on the film of this camera: true perspective draws a ball off the middle a few percent too long.
    f = towards(*CAMERA)
    r1 = unit(np.cross(f, [0, 0, 1]))
    u1 = np.cross(r1, f)
    size = np.tan(np.deg2rad(SIZE / 2)) * (1 / (e @ f)) ** 1.5
    c = e / (e @ f)
    m = e + up * 1e-4
    m = m / (m @ f) - c
    turn = np.arctan2(m @ r1, m @ u1)

    def disc(d):
        """x and y on the disc from a line of sight, and `line` back."""
        q = (d / (d @ f)[..., None] - c) / size
        p, q = q @ r1, q @ u1
        return p * np.cos(turn) - q * np.sin(turn), p * np.sin(turn) + q * np.cos(turn)

    def line(x, y):
        p, q = x * np.cos(turn) + y * np.sin(turn), y * np.cos(turn) - x * np.sin(turn)
        return c + (r1 * p[..., None] + u1 * q[..., None]) * size

    # No paint is quite black. Where nothing should show, over the night and past the air, the sheet's
    # normals turn away from the Sun instead.
    outside = 1 + TOP / R

    def lit(x, y):
        r = np.hypot(x, y)
        z = np.sqrt(np.maximum(1 - r * r, 0))
        r = np.maximum(r, 1)
        day = step(-0.13, 0.12, (x * s[0] + y * s[1]) / r + z * s[2])
        return day * (1 - step(1 + 30 / R, outside, r))

    rho = np.concatenate([np.linspace(0, 1, 97)[1:], np.linspace(1, outside, 13)[1:]])
    phi = np.arange(480) * 2 * np.pi / 480
    vx = np.concatenate([[0], np.outer(rho, np.cos(phi)).ravel()])
    vy = np.concatenate([[0], np.outer(rho, np.sin(phi)).ravel()])
    p = onto(line(vx, vy))
    u = unit(np.cross(up, n))
    u = u if u @ right > 0 else -u
    v = unit(np.cross(n, u))
    v = v if v @ up > 0 else -v
    pu, pv = (p - middle) @ u, (p - middle) @ v
    ends = [(a.min() - 0.01 * np.ptp(a), a.max() + 0.01 * np.ptp(a)) for a in (pu, pv)]
    (u0, u2), (v0, v2) = ends

    # The globe upright, then laid onto the sheet.
    g = (np.arange(w) + 0.5) / w
    gx, gy = np.meshgrid(g * 2.06 - 1.03, -(g * 2.06 - 1.03))
    upright = shade(gx, gy, s, data)
    fu, fv = np.meshgrid(g, 1 - g)
    x, y = disc(middle + (u0 + fu * (u2 - u0))[..., None] * u + (v0 + fv * (v2 - v0))[..., None] * v)
    at = [(-y + 1.03) / 2.06 * w - 0.5, (x + 1.03) / 2.06 * w - 0.5]
    read = lambda k: nd.map_coordinates(upright[..., k], at, order=1, cval=0)
    picture = np.stack([read(k) for k in range(3)], -1) / slant * BRIGHT
    shown = lit(x, y)
    dark = shown < 1e-3
    picture = np.where(dark[..., None], picture[~dark].min(0), picture / np.maximum(shown, 1e-3)[..., None])
    write_png(f"{out}/earth.png", picture)

    t = (slant * lit(vx, vy))[..., None]
    normals = t * sun + np.sqrt(1 - t * t) * unit(n - slant * sun)
    at = lambda i, j: 2 + i * 480 + j % 480
    corners = [(1, at(0, j), at(0, j + 1)) for j in range(480)]
    for i in range(len(rho) - 1):
        for j in range(480):
            a, b, c, d = at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1)
            corners += [(a, b, c), (a, c, d)]
    with open(f"{out}/earth.obj", "w") as o:
        o.writelines("v %.9g %.9g %.9g\n" % tuple(q) for q in p)
        o.writelines("vt %.7f %.7f\n" % q for q in zip((pu - u0) / (u2 - u0), (pv - v0) / (v2 - v0)))
        o.writelines("vn %.6f %.6f %.6f\n" % tuple(q) for q in normals)
        o.writelines("f %d/%d/%d %d/%d/%d %d/%d/%d\n" % (i, i, i, j, j, j, k, k, k) for i, j, k in corners)
