"""One of our scene files, read afresh and rendered by Mitsuba 3, for comparison only.

usage: python scene.py scene.json gold.csv out.txt [reps 16] [spp 256] [slices 64]
The lens, the light units and the glass formula are written here from the
textbook, so a wrong reading of the scene file on our side shows up. Handles
what scenes/table.json, gem.json and pictures.json use and refuses the rest. Radiance is in W/m2/sr/nm.
"""
import atexit, hashlib, json, math, os, sys, tempfile
import multiprocessing as mp
from concurrent.futures import ProcessPoolExecutor
import numpy as np
import drjit as dr
import mitsuba as mi
mi.set_variant("llvm_ad_mono")
LO, HI, KM = 360.0, 830.0, 683.002
SF11 = ([1.73759695, 0.313747346, 1.89878101], [0.013188707, 0.0623068142, 155.23629])  # Schott

def cie(nm):
    return np.array([float(np.array(c).ravel()[0]) for c in mi.cie1931_xyz(mi.Float(nm))])
def planck(nm, t):
    l = nm * 1e-9
    return 2 * 6.62607015e-34 * 299792458.0**2 / (l**5 * math.expm1(6.62607015e-34 * 299792458.0 / (l * 1.380649e-23 * t))) * 1e-9
YBAR = None
HERE = os.environ.get("SCENE_FOLDER", ".")
def light(d, nm):
    """nits is luminance: K_m times the integral of radiance and ybar."""
    global YBAR
    if YBAR is None: YBAR = np.array([cie(n)[1] for n in range(360, 831)])
    t = d.get("color", {"blackbody": 6504})["blackbody"]
    return d["nits"] * planck(nm, t) / (KM * sum(y * planck(n, t) for y, n in zip(YBAR, range(360, 831))))
def curve(c, nm):
    return c if isinstance(c, (int, float)) else float(np.interp(nm, *zip(*c["points"])))

PICTURES = {}
def picture(file):
    """Linear values by the sRGB standard, and for each colour the reflectance
    of Jakob and Hanika 2019 that shows it under D65."""
    if file not in PICTURES:
        im = np.array(mi.Bitmap(os.path.join(HERE, file)), float) / 65535
        lin = np.where(im <= 0.04045, im / 12.92, ((im + 0.055) / 1.055) ** 2.4)
        colors, which = np.unique(lin.reshape(-1, 3), axis=0, return_inverse=True)
        PICTURES[file] = ([sigmoid(c) for c in colors], which.reshape(im.shape[:2]))
    return PICTURES[file]
def smooth(c, nm):
    x = np.polyval(c, (nm - LO) / (HI - LO)); return 0.5 + x / (2 * np.sqrt(1 + x * x))
def sigmoid(rgb):
    nm = np.arange(LO, HI + 1)
    if "light" not in PICTURES:
        # CIE's own table of D65.
        d = np.loadtxt(os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../look/data/d65.csv"), delimiter=",", comments="#")
        PICTURES["light"] = np.array([cie(n) for n in nm]) * np.interp(nm, d[:, 0], d[:, 1])[:, None]
    xyz = PICTURES["light"] / PICTURES["light"][:, 1].sum()
    # IEC 61966-2-1, from its primaries and this table's own white.
    prim = np.array([[0.64, 0.33], [0.30, 0.60], [0.15, 0.06]])
    m = np.stack([prim[:, 0] / prim[:, 1], np.ones(3), (1 - prim.sum(1)) / prim[:, 1]])
    m = m * np.linalg.solve(m, xyz.sum(0))
    show = lambda c: np.linalg.solve(m, smooth(c, nm) @ xyz)
    c = np.zeros(3)
    for _ in range(200):
        e = show(c) - rgb
        if abs(e).max() < 1e-10: break
        jac = np.stack([(show(c + d) - rgb - e) / 1e-6 for d in np.eye(3) * 1e-6], 1)
        step, k = np.linalg.solve(jac, e), 1.0
        while abs(show(c - k * step) - rgb).max() >= abs(e).max() and k > 1e-6: k /= 2
        c = c - k * step
    assert abs(show(c) - rgb).max() < 1e-6, rgb
    return c

def color(c, nm, lay):
    """`lay` says for a picture's width and height in pixels what its corner and
    size are in the uvs of the shape, u and then v, both going right and up."""
    if not (isinstance(c, dict) and "image" in c): return {"type": "uniform", "value": curve(c, nm)}
    spectra, which = picture(c["image"])
    img = smooth(np.array(spectra).T[:, :, None], nm)[:, 0][which].astype(np.float32)
    h, w = img.shape
    (u0, v0), (du, dv), down = lay(c.get("size"), w, h)
    if "size" not in c:
        # Past an edge the last texel goes on, where Mitsuba would start again:
        # a frame of one more texel. A ball has edges only above and below.
        k = 0 if down else 1
        img = np.pad(img, ((1, 1), (k, k)), "edge")
        u0, du, v0, dv = u0 - k / w, du * (w + 2 * k) / w, v0 - 1 / h, dv * (h + 2) / h
    # Row 0 of the data is v = 0.
    t = mi.ScalarTransform3f().scale([1 / du, 1 / dv]).translate([-u0, -v0])
    return {"type": "bitmap", "data": mi.TensorXf((img if down else img[::-1])[:, :, None].copy()), "raw": True, "filter_type": "bilinear", "wrap_mode": "repeat", "to_uv": t}

def material(m, nm, gold, lay=None):
    (kind, p), = m.items()
    if kind == "glossy":
        assert set(p) == {"color"}
        # A card has a back, which Mitsuba would leave black.
        return {"type": "twosided", "bsdf": {"type": "plastic", "int_ior": 1.5, "ext_ior": 1.0, "nonlinear": True, "diffuse_reflectance": color(p["color"], nm, lay)}}
    if kind == "matte": return {"type": "diffuse", "reflectance": color(p["color"], nm, lay)}
    if kind == "glass":
        assert p == {"kind": "flint"}
        u = (nm * 1e-3) ** 2
        return {"type": "dielectric", "ext_ior": 1.0, "int_ior": math.sqrt(1 + sum(b * u / (u - c) for b, c in zip(*SF11)))}
    if kind == "metal":
        assert p["kind"] == "gold"
        v = lambda i: {"type": "uniform", "value": float(np.interp(nm, gold[:, 0], gold[:, i]))}
        if p.get("roughness", 0) == 0: return {"type": "conductor", "eta": v(1), "k": v(2)}
        return {"type": "roughconductor", "distribution": "ggx", "alpha": p["roughness"], "eta": v(1), "k": v(2)}
    assert kind == "light"
    return {"type": "diffuse", "reflectance": {"type": "uniform", "value": 0.0}}

def ply(p):
    """The triangles as a file, the one way to hand them over that no version of Mitsuba changed."""
    pos, tri = np.array(p["positions"], "<f4"), np.array(p["triangles"], "<i4")
    rows = np.zeros(len(tri), [("n", "u1"), ("t", "<i4", 3)]); rows["n"] = 3; rows["t"] = tri
    head = f"ply\nformat binary_little_endian 1.0\nelement vertex {len(pos)}\nproperty float x\nproperty float y\nproperty float z\nelement face {len(tri)}\nproperty list uchar int vertex_indices\nend_header\n"
    data = head.encode() + pos.tobytes() + rows.tobytes()
    file = os.path.join(tempfile.gettempdir(), f"mesh-{hashlib.sha256(data).hexdigest()[:16]}-{os.getpid()}.ply")
    if not os.path.exists(file):
        with open(file, "wb") as f: f.write(data)
        atexit.register(os.remove, file)
    return file

def build(s, nm, gold):
    # Sky: horizon to zenith in the height of the direction, dark below.
    g = s["sky"]["gradient"]
    h, z = light(g["horizon"], nm), light(g["zenith"], nm)
    # Mitsuba stretches the map so that its first and last rows are the poles.
    H = 4097
    up = np.cos(np.arange(H) / (H - 1) * math.pi)
    row = np.where(up > 0, h * (1 - up) + z * up, 0).astype(np.float32)
    img = np.repeat(row[:, None, None], 8, 1)
    d = {"type": "scene", "sky": {"type": "envmap", "bitmap": mi.Bitmap(np.ascontiguousarray(img), mi.Bitmap.PixelFormat.Y),
                                  "to_world": mi.ScalarTransform4f().rotate([1, 0, 0], 90)}}
    for i, o in enumerate(s["objects"]):
        (kind, p), = o["shape"].items()
        m = s["materials"][o["material"]]
        # A picture once over everything, unless the shape says otherwise.
        lay = lambda size, w, h: ((0, 0), (1, 1), False)
        if kind == "sphere":
            sh = {"type": "sphere", "center": p["center"], "radius": p["radius"]}
            # Its uvs start at +x and at the top; the middle of the picture faces +x.
            lay = lambda size, w, h: ((0.5, 0), (1, 1), True)
        elif kind == "plane":
            assert p == {}
            # Not larger: single precision places a picture to 6 micrometres on 200 m, and on
            # 4 km of floor Mitsuba 3.10 loses what stands near it.
            sh = {"type": "rectangle", "to_world": mi.ScalarTransform4f().scale(100)}
            lay = lambda size, w, h: ((0.5 - size / 400, 0.5 - size * h / w / 400), (size / 200, size * h / w / 200), False)
        elif kind == "box":
            assert set(p) == {"size"}
            at, = o["place"]; turn, = at["turns"]; assert turn["axis"] == [0, 0, 1]
            T = mi.ScalarTransform4f().translate(at["move_to"]).rotate([0, 0, 1], turn["degrees"])
            half, e = np.array(p["size"]) / 2, np.eye(3)
            # Normal, right and up of each side as seen from outside.
            for k, (n, r, t) in enumerate([(e[0], e[1], e[2]), (-e[0], -e[1], e[2]), (e[1], -e[0], e[2]), (-e[1], e[0], e[2]), (e[2], e[0], e[1]), (-e[2], e[0], -e[1])]):
                a, b = abs(r) @ half, abs(t) @ half
                M = np.eye(4); M[:3, 0], M[:3, 1], M[:3, 2], M[:3, 3] = r * a, t * b, n, n * half
                side = lambda size, w, h: ((0.5 - size / a / 4, 0.5 - size * h / w / b / 4), (size / a / 2, size * h / w / b / 2), False)
                d[f"o{i}_{k}"] = {"type": "rectangle", "to_world": T @ mi.ScalarTransform4f(M), "bsdf": material(m, nm, gold, side)}
            continue
        elif kind == "mesh":
            sh = {"type": "ply", "filename": ply(p), "face_normals": True}
        else:
            c, u, v = (np.array(p[k], float) for k in ("corner", "u", "v"))
            n = np.cross(u, v); n /= np.linalg.norm(n)
            t = np.eye(4); t[:3, 0], t[:3, 1], t[:3, 2], t[:3, 3] = u / 2, v / 2, n, c + (u + v) / 2
            sh = {"type": "rectangle", "to_world": mi.ScalarTransform4f(t)}
        sh["bsdf"] = material(m, nm, gold, lay)
        if "light" in m: sh["emitter"] = {"type": "area", "radiance": {"type": "uniform", "value": light(m["light"]["light"], nm)}}
        d[f"o{i}"] = sh
    return mi.load_dict(d)

def rep(a):
    s, gold, r, spp, k = a
    W, H = s["film"]["width"], s["film"]["height"]
    cam = s["camera"]; view, = cam["views"]
    eye, at, focus = (np.array(view[x], float) for x in ("eye", "target", "focus"))
    fwd = (at - eye) / np.linalg.norm(at - eye)
    right = np.cross(fwd, [0, 0, 1]); right /= np.linalg.norm(right); up = np.cross(right, fwd)
    f = cam["focal_mm"] * 1e-3
    u = float((focus - eye) @ fwd)
    back = 1 / (1 / f - 1 / u)
    R = f / (2 * cam["f_number"])
    sw = 0.036; sh = sw * H / W
    integ = mi.load_dict({"type": "path", "max_depth": 17, "rr_depth": 6})
    out, w = np.zeros((H, W, 3)), np.zeros(3)
    V = lambda a: mi.Vector3f(*map(float, a))
    for j in range(k):
        nm = LO + (HI - LO) * (j + .5) / k
        scene = build(s, nm, gold)
        n = W * H * spp
        sam = mi.load_dict({"type": "independent"}); sam.seed(100000 * r + j, n)
        i = dr.arange(mi.UInt32, n) // spp
        q = sam.next_2d(); l = mi.warp.square_to_uniform_disk_concentric(sam.next_2d()) * R
        # Where this film point is in focus, seen from the lens centre.
        x = (mi.Float(i % W) + q.x) / W * sw - sw / 2
        y = sh / 2 - (mi.Float(i // W) + q.y) / H * sh
        sharp = V(eye) + (V(right) * x + V(up) * y + V(fwd) * back) * (u / back)
        o = V(eye) + V(right) * l.x + V(up) * l.y
        ray = mi.RayDifferential3f(mi.Point3f(o), dr.normalize(sharp - o))
        # The film sits `back` behind the lens at (-x, -y): E = L A cos^4 / back^2,
        # against L pi / (4 N^2) for an ideal lens focused far away.
        cos2 = back**2 / (back**2 + (x + l.x) ** 2 + (y + l.y) ** 2)
        L = integ.sample(scene, sam, ray)[0]
        got = dr.scatter_reduce(dr.ReduceOp.Add, acc := dr.zeros(mi.Float, W * H), L[0] * cos2 * cos2 * (f / back) ** 2, i)
        img = np.array(acc).reshape(H, W) / spp
        c = cie(nm); w += c
        out += img[..., None].astype(float) * c
    # Radiance 1 at every wavelength is Y = 1; X and Z keep the table's own size.
    return out / w[1]

def one_thread(): dr.set_thread_count(1)
if __name__ == "__main__":
    HERE = os.path.dirname(os.path.abspath(sys.argv[1])); os.environ["SCENE_FOLDER"] = HERE
    s = json.load(open(sys.argv[1])); gold = np.loadtxt(sys.argv[2], delimiter=",", comments="#")
    x = sys.argv[4:]
    reps, spp, k = (int(x[i]) if i < len(x) else d for i, d in enumerate((16, 256, 64)))
    with ProcessPoolExecutor(os.cpu_count(), mp_context=mp.get_context("spawn"), initializer=one_thread) as ex:
        a = np.array(list(ex.map(rep, [(s, gold, r, spp, k) for r in range(reps)])))
    W, H = s["film"]["width"], s["film"]["height"]
    if sys.argv[3].endswith(".npy"): np.save(sys.argv[3], a.mean(0).astype(np.float32)); sys.exit()
    a = a.reshape(reps, H // 4, 4, W // 4, 4, 3).mean((2, 4)).reshape(-1, 3)
    with open(sys.argv[3], "w") as f:
        f.write(f"{W} {H} {reps}\n"); f.writelines(" ".join(f"{v:.9g}" for v in row) + "\n" for row in a)
