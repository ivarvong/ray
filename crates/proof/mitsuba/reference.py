"""Reference images from Mitsuba 3, used only to compare.

usage: python reference.py scene.json out.txt [reps 16] [spp 128] [slices 64] [first rep 0]
Mitsuba runs one wavelength at a time with the glass index of that wavelength,
and one instant at a time with the ball where it is then. Wavelength is
a 64-point midpoint rule and time follows a randomly shifted
lattice, so it is unbiased. The average is a spectral, motion-blurred image that shares no code with ours.
"""
import json, sys, math, os
import multiprocessing as mp
from concurrent.futures import ProcessPoolExecutor
import drjit as dr
import numpy as np
import mitsuba as mi
mi.set_variant("llvm_ad_mono")
T = mi.ScalarTransform4f
LO, HI = 360.0, 830.0

def cmf(nm):
    """Mitsuba's own CIE 1931 table, so ours is under test too."""
    return np.array([float(np.array(c).ravel()[0]) for c in mi.cie1931_xyz(mi.Float(nm))])

def build(s, size, t, nm):
    d = {"type": "scene", "integrator": {"type": "path", "max_depth": -1, "rr_depth": 5},
         "sky": {"type": "constant", "radiance": {"type": "uniform", "value": s["sky"]}},
         "cam": {"type": "perspective", "fov": 2 * math.degrees(math.atan(s["tan_half"])), "near_clip": 1e-3, "far_clip": 1e4,
                 "to_world": T().look_at(s["eye"], s["at"], [0, 1, 0]),
                 "film": {"type": "hdrfilm", "width": size, "height": size, "rfilter": {"type": "box"}, "pixel_format": "luminance", "component_format": "float32"},
                 "sampler": {"type": "independent"}}}
    for i, o in enumerate(s["things"]):
        m = o["mat"]
        grey = lambda v: {"type": "uniform", "value": v}
        if o["shape"] == "ball":
            p = [c + v * t for c, v in zip(o["c"], o["v"])]
            sh = {"type": "sphere", "center": p, "radius": o["r"]}
        else:
            sh = {"type": "rectangle", "to_world": T().translate([0, o["y"], 0]).rotate([1, 0, 0], -90).scale(o["half"])}
        if m["kind"] == "lambert": sh["bsdf"] = {"type": "diffuse", "reflectance": grey(m["rho"])}
        if m["kind"] == "glow":
            sh["bsdf"] = {"type": "diffuse", "reflectance": grey(m["rho"])}
            sh["emitter"] = {"type": "area", "radiance": grey(m["e"])}
        if m["kind"] == "glass":
            sh["bsdf"] = {"type": "dielectric", "int_ior": m["a"] + m["b"] / (nm * nm * 1e-6), "ext_ior": 1.0}
        d[f"o{i}"] = sh
    return mi.load_dict(d)

def rep(a):
    """One independent image. Wavelength is a fixed midpoint rule: errors there
    would be shared by every pixel and look like bias."""
    s, r, spp, k = a
    size, img = s["size"], 0.0
    # Golden-ratio steps with a random start: every run of neighbouring
    # wavelengths sees the whole exposure, so no colour gets its own time.
    ts = (np.random.default_rng([8, r]).random() + np.arange(k) * 0.6180339887498949) % 1.0
    ls = [LO + (HI - LO) * (j + .5) / k for j in range(k)]
    w = [cmf(nm) for nm in ls]
    for j, nm in enumerate(ls):
        L = np.array(mi.render(build(s, size, float(ts[j]), nm), spp=spp, seed=r * k + j)).reshape(size, size)
        img = img + L.astype(np.float64)[..., None] * w[j]
    return img / sum(w)

def one_thread(): dr.set_thread_count(1)

def main():
    s = json.load(open(sys.argv[1]))
    extra = sys.argv[3:]
    reps, spp, k = (int(extra[i]) if i < len(extra) else d for i, d in enumerate((16, 128, 64)))
    first = int(sys.argv[6]) if len(sys.argv) > 6 else 0
    with ProcessPoolExecutor(os.cpu_count(), mp_context=mp.get_context("spawn"), initializer=one_thread) as ex:
        a = np.array(list(ex.map(rep, [(s, r, spp, k) for r in range(first, first + reps)])))
    size = s["size"]
    if sys.argv[2].endswith(".npy"):  # the picture itself, for looking at
        return np.save(sys.argv[2], a.mean(0).astype(np.float32))
    a = a.reshape(reps, size // 4, 4, size // 4, 4, 3).mean((2, 4)).reshape(-1, 3)
    with open(sys.argv[2], "w") as f:
        f.write(f"{size} {reps}\n")
        f.writelines(" ".join(f"{x:.9g}" for x in row) + "\n" for row in a)

if __name__ == "__main__":
    main()
