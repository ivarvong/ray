#!/usr/bin/env python3
"""Writes moon-tree.json and all it needs into this folder, from code and three NASA files.

    python3 scenes/moon-tree/make.py

It needs numpy, scipy and pillow. The files from NASA are 530 MB, the scene 1.3 GB."""
import json
import math
import os
import subprocess
import sys
import urllib.request

import numpy as np
from PIL import Image
from scipy.ndimage import gaussian_filter1d, maximum_filter1d

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(os.path.dirname(HERE))
sys.path.insert(0, HERE)
import cable
import earth
import fir
import terrain

TREK = "https://trek.nasa.gov/moon/TrekWS/rest/cat/data/stream?label=NAC_DTM_APOLLO17"
MARBLE = (
    "https://assets.science.nasa.gov/content/dam/science/esd/eo/images/bmng/bmng-base/september/"
    "world.200409.3x5400x2700.jpg"
)
GIBS = (
    "https://gibs.earthdata.nasa.gov/wms/epsg4326/best/wms.cgi?SERVICE=WMS&REQUEST=GetMap&VERSION=1.3.0"
    "&LAYERS=VIIRS_SNPP_CorrectedReflectance_TrueColor&CRS=EPSG:4326&WIDTH=2048&HEIGHT=2048&FORMAT=image/png"
)

EYE = [3, -29, 2.6]
LOOK = math.radians(2.2), math.radians(5.8)  # to the right, and up
FOCAL = 42.0
ROVER = 11.5, 1.5, 38  # where it stands, and its turn in degrees
rgb = lambda *c: {"rgb": list(c)}
matte = lambda c: {"matte": {"color": c}}
glossy = lambda c, roughness, index=1.5: {"glossy": {"color": c, "index": index, "roughness": roughness}}
metal = lambda kind, roughness: {"metal": {"kind": kind, "roughness": roughness}}
lamp = lambda color, nits: {"light": {"light": {"color": color, "nits": nits}}}
kelvin = lambda k: {"blackbody": k}

# As snow was when the picture was made. Later snow has crumbs, clumps and other flashes.
SNOW = {"snow": {"crystals": 0.2, "crumbs": 0, "clumps": 0, "pellets": 1, "flash_color": 1.0}}


def bulb(k, nits):
    """A bright core in warm, dim glass."""
    light, glass = {"color": kelvin(k), "nits": nits}, {"color": kelvin(1900), "nits": 3500}
    return {"shader": {"file": "globe.wasm", "with": {"core": 0.55, "light": light, "glass": glass}}}


# Red mirror glass: a metal that returns hardly any light below 590 nm.
RUBY = {
    "n": {"points": [[380, 1.35], [570, 1.4], [600, 0.7], [640, 0.25], [780, 0.2]]},
    "k": {"points": [[380, 0.55], [570, 0.5], [600, 1.6], [640, 2.8], [780, 3.2]]},
    "roughness": 0.03,
}
FIR = {
    "needles a": glossy(rgb(0.016, 0.135, 0.018), 0.4, 1.38),
    "needles b": glossy(rgb(0.022, 0.21, 0.026), 0.4, 1.38),
    "needles c": glossy(rgb(0.034, 0.29, 0.036), 0.4, 1.38),
    "bark": matte(rgb(0.06, 0.042, 0.028)),
    "wire": {"glossy": {"color": rgb(0.008, 0.026, 0.014), "roughness": 0.3}},
    "cable": matte(rgb(0.03, 0.03, 0.032)),
    "ruby": {"metal": RUBY},
    "gold": metal("gold", 0.05),
    "cap": metal("gold", 0.2),
    "bulb 1": bulb(2700, 345333),
    "bulb 2": bulb(2900, 460444),
    "bulb 3": bulb(3100, 598577),
    "bulb deep": bulb(4000, 1553998.5),
    "star 1": lamp(kelvin(3300), 9000),
    "star 2": lamp(kelvin(3000), 4600),
    "star gold": metal("gold", 0.18),
}
CLOTH = matte({"image": "astronaut/cloth.png"})
ASTRONAUT = {
    "suit": CLOTH,
    "pack": CLOTH,
    "band": matte(rgb(0.5, 0.06, 0.018)),
    "straps": matte(rgb(0.075, 0.078, 0.085)),
    "glove": matte(rgb(0.15, 0.152, 0.158)),
    "boots": matte(rgb(0.13, 0.132, 0.138)),
    "shell": glossy(rgb(0.74, 0.735, 0.72), 0.16),
    "visor": metal("gold", 0.015),
    "metal": metal("aluminium", 0.28),
    "dark": glossy(rgb(0.035, 0.036, 0.04), 0.35),
    "heaved": SNOW,
    "snow": SNOW,
}
ROVER_WEARS = {
    "panel": glossy({"image": "rover/paint.png"}, 0.45, 1.45),
    "frame": glossy(rgb(0.15, 0.152, 0.16), 0.42),
    "metal": metal("aluminium", 0.38),
    "wheel": metal("titanium", 0.34),
    "seat": matte(rgb(0.115, 0.112, 0.105)),
    "strap": matte(rgb(0.62, 0.17, 0.02)),
    "foil": metal("gold", 0.14),
    "screen": lamp(kelvin(9000), 2500),
    "ready": lamp(rgb(0.08, 1.0, 0.25), 60000),
    "lamp": lamp(kelvin(4300), 900000),
    "reel": matte(rgb(0.03, 0.03, 0.032)),
    "fir": matte(rgb(0.031, 0.112, 0.037)),
    "snow": SNOW,
}
GROUND = {
    "snow": SNOW,
    "rock": matte({"points": [[380, 0.15], [500, 0.17], [600, 0.19], [700, 0.2], [780, 0.21]]}),
    "cable": glossy(rgb(0.72, 0.2, 0.02), 0.5, 1.45),
}


def fetch(url, path):
    if os.path.exists(path):
        return
    print("fetching", os.path.basename(path), flush=True)
    with urllib.request.urlopen(url) as r, open(path + ".part", "wb") as f:
        while block := r.read(1 << 20):
            f.write(block)
    os.replace(path + ".part", path)


def fetch_all():
    os.makedirs("nasa", exist_ok=True)
    fetch(TREK, "nasa/apollo17.tif")
    fetch(MARBLE, "nasa/blue-marble.jpg")
    for i in range(4):
        for j in range(2):
            west, south = -180 + 90 * i, -90 + 90 * j
            box = f"&BBOX={south},{west},{south + 90},{west + 90}&TIME={earth.DAY}"
            fetch(GIBS + box, f"nasa/viirs-{i}-{j}.png")


def tool(*words):
    """The Rust half: crates/render/examples/moon_tree."""
    run = ["cargo", "run", "-q", "--release", "-p", "render", "--example", "moon_tree", "--"]
    words = [os.path.abspath(w) if str(w).endswith((".bin", ".obj")) else str(w) for w in words]
    subprocess.run(run + words, check=True, cwd=ROOT)


def swatch(path, *corners):
    """A picture of dust on paint or cloth: clean to dusty from left to right, and between two cloths
    from bottom to top."""
    a, b, c, d = (np.array(v) for v in corners)
    n = 256 if len({str(v) for v in corners}) == 4 else 16
    u, v = np.linspace(0, 1, 256)[None, :, None], np.linspace(0, 1, n)[:, None, None]
    x = (a * (1 - u) + b * u) * (1 - v) + (c * (1 - u) + d * u) * v
    x = np.where(x <= 0.0031308, 12.92 * x, 1.055 * x ** (1 / 2.4) - 0.055)
    Image.fromarray((x * 255 + 0.5).astype(np.uint8)[::-1]).save(path)


def on_film(p):
    """Where places fall on the picture at 3840 x 2160, and how far off they are."""
    (a, b), q = LOOK, np.asarray(p) - np.array(EYE)
    ahead = np.array([math.sin(a) * math.cos(b), math.cos(a) * math.cos(b), math.sin(b)])
    right = np.cross(ahead, [0, 0, 1])
    right /= np.linalg.norm(right)
    up, f, z = np.cross(right, ahead), FOCAL / 36 * 3840, q @ ahead
    return 1920 + f * (q @ right) / z, 1080 - f * (q @ up) / z, z


def ease_over(p):
    """Lifts the cable over the heaps of the boot prints in one soft line."""
    x, _, _ = on_film(p)
    z = gaussian_filter1d(maximum_filter1d(p[:, 2], 21), 11) + 0.012
    w = np.clip(np.minimum((x - 2385) / 50, (2715 - x) / 40), 0, 1)
    return np.maximum(z - p[:, 2], 0) * w * w * (3 - 2 * w)


def meshes(folder, prefix, names, turn, at, sunk=0.0):
    """One object for each mesh of a thing that stands on the ground."""
    x, y, z = at
    for n in names:
        place = {"turns": [{"axis": [0, 0, 1], "degrees": turn}], "move_to": [x, y, z - (sunk if n == "heaved" else 0)]}
        name, shape = f"near-{prefix} {n}", {"obj": f"{folder}/{n}.obj"}
        yield {"name": name, "material": name, "shape": shape, "place": [place]}


def inside(objects, folder):
    """The Rust half names its meshes @/name.obj."""
    return json.loads(json.dumps(objects).replace('"@/', f'"{folder}/'))


def near_things():
    objects = inside(json.load(open("ground/objects.json")), "ground")
    x, y, z, turn, rover_z = json.load(open("ground/figure.json"))
    objects += meshes("astronaut", "man", ASTRONAUT, turn, (x, y, z), 0.035)
    rx, ry, turn = ROVER
    objects += meshes("rover", "rover", ROVER_WEARS, turn, (rx, ry, rover_z))
    a = math.radians(turn)
    sx, sy, sz = json.load(open("rover/rover.json"))["socket"]
    socket = rx + sx * math.cos(a) - sy * math.sin(a), ry + sx * math.sin(a) + sy * math.cos(a), rover_z + sz
    cable.write("ground/cable.obj", socket, (0.35, -0.25, 0.1), "ground/patch.obj", ease_over)
    return objects + [{"name": "near-cable", "material": "near-cable", "shape": {"obj": "ground/cable.obj"}}]


def far_rise():
    """A hill outside the picture, towards the Sun, whose shade the tree stands in."""
    left, high = math.radians(earth.SUN_LEFT), math.radians(earth.SUN_HEIGHT)
    d, far, first, last, edge = [-math.sin(left), math.cos(left)], 130.0, -3.4, 12.5, 70.0
    side = [-d[1], d[0]]
    top = (far + edge * -d[0]) * math.tan(high)
    corner = [d[0] * far + side[0] * first, d[1] * far + side[1] * first, -20]
    quad = {"corner": corner, "u": [side[0] * (last - first), side[1] * (last - first), 0], "v": [0, 0, top + 20]}
    return {"name": "shade high", "material": "shade", "shape": {"quad": quad}}


def scene():
    materials, objects = json.load(open("terrain/part.json"))
    near = 0.03  # as far as the last hill, the Earth looks the same, and the boxes round everything stay small
    place = {"scale": [near] * 3, "move_to": [e * (1 - near) for e in EYE]}
    disc = {"obj": "earth/earth.obj"}
    skin = objects.pop()
    objects.append({"name": "earth-disc", "shape": disc, "material": "earth-picture", "place": [place]})
    objects += near_things() + inside(fir.shape("fir"), "fir") + [far_rise(), skin]
    materials["earth-picture"] = matte({"image": "earth/earth.png"})
    for prefix, some in (("near", GROUND), ("near-man", ASTRONAUT), ("near-rover", ROVER_WEARS), ("fir", FIR)):
        between = "-" if prefix in ("near", "fir") else " "
        materials.update({prefix + between + k: v for k, v in some.items()})
    materials["shade"] = matte(0.02)
    (a, b), far = LOOK, 1000
    ahead = [math.sin(a) * math.cos(b), math.cos(a) * math.cos(b), math.sin(b)]
    view = {"eye": EYE, "target": [e + far * v for e, v in zip(EYE, ahead)], "focus": [0, 0, 1.4]}
    sky = {
        "sun": {"color": kelvin(5778), "nits": 1.6e8},  # a tenth of the real one
        "sun_left": earth.SUN_LEFT,
        "sun_height": earth.SUN_HEIGHT,
        "sun_wide": 0.53,
        "earthlight": {"color": kelvin(8500), "nits": 3000},  # far more than there is
        "earth_left": -earth.RIGHT,
        "earth_height": earth.HEIGHT,
        "stars": 0,
    }
    return {
        "note": "A lit fir on the Moon. make.py, beside this file, writes it.",
        "film": {"width": 1280, "height": 720, "samples": 64, "light_paths": 0, "keep_relief": True, "bounces": 12},
        "camera": {"focal_mm": FOCAL, "f_number": 11.0, "views": [view]},
        "exposure": {"stops": 2.6, "white_kelvin": 5600.0},
        "sky": {"shader": {"file": "spacesky.wasm", "with": sky}},
        "sky_seen": 0,
        "materials": materials,
        "objects": objects,
    }


def main():
    os.chdir(HERE)
    fetch_all()
    for shader in ("globe", "snowland", "spacesky"):
        with open(f"{ROOT}/crates/shader/shaders/{shader}.wasm", "rb") as a, open(f"{shader}.wasm", "wb") as b:
            b.write(a.read())
    for thing in ("fir", "astronaut", "rover", "ground"):
        print("making the", thing, flush=True)
        os.makedirs(thing, exist_ok=True)
        tool(thing, os.path.abspath(thing))
    white, dusty = (0.66, 0.655, 0.635), (0.40, 0.392, 0.375)
    swatch("astronaut/cloth.png", white, dusty, (0.20, 0.205, 0.215), (0.25, 0.248, 0.245))
    paint, dust = (0.56, 0.555, 0.54), (0.27, 0.262, 0.25)
    swatch("rover/paint.png", paint, dust, paint, dust)
    print("the Earth: a minute", flush=True)
    os.makedirs("earth", exist_ok=True)
    earth.build("nasa", "earth")
    print("the mountains: four minutes", flush=True)
    part = terrain.build(tool, "nasa/apollo17.tif", "terrain", on_film)
    json.dump(part, open("terrain/part.json", "w"))
    s = scene()
    json.dump(s, open("moon-tree.json", "w"))
    print(len(s["objects"]), "objects in moon-tree.json")


if __name__ == "__main__":
    main()
