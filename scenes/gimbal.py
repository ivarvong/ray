"""Writes gimbal.json: a cut gem of dense flint in three turning metal rings.

python3 gimbal.py [frames] > gimbal.json
"""
import json
import math
import sys


def gem(radius, facets=8):
    """A round brilliant cut as the space inside a list of planes."""
    deg = math.radians
    planes = []  # (normal, offset): inside is n.p <= offset

    def through(point, tilt, azimuth):
        n = (math.sin(tilt) * math.cos(azimuth), math.sin(tilt) * math.sin(azimuth), math.cos(tilt))
        planes.append((n, sum(a * b for a, b in zip(n, point))))

    girdle, table, step = 0.035, 0.57, math.tau / facets
    crown, pavilion = deg(34.5), deg(40.75)
    top = girdle + (1 - table) * math.tan(crown)
    at = lambda r, a, z: (r * math.cos(a), r * math.sin(a), z)
    planes.append(((0.0, 0.0, 1.0), top))
    for i in range(facets):
        a = i * step
        through(at(1, a, girdle), crown, a)
        through(at(table / math.cos(step / 2), a + step / 2, top), deg(21), a + step / 2)
        through(at(1, a, -girdle), math.pi - pavilion, a)
        for side in (0.25, 0.75):
            through(at(1, a + side * step, girdle), deg(41.5), a + side * step)
            through(at(1, a + side * step, -girdle), math.pi - deg(42.1), a + side * step)
    for i in range(8 * facets):
        a = i * step / 8
        planes.append(((math.cos(a), math.sin(a), 0.0), 1.0))

    cross = lambda a, b: (a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0])
    dot = lambda a, b: sum(x * y for x, y in zip(a, b))
    positions, triangles = [], []
    for i, (n, d) in enumerate(planes):
        u = cross(n, (1, 0, 0) if abs(n[0]) < 0.9 else (0, 1, 0))
        u = tuple(c / math.sqrt(dot(u, u)) for c in u)
        v = cross(n, u)
        poly = [tuple(d * n[k] + 4 * (s * u[k] + t * v[k]) for k in range(3)) for s, t in ((-1, -1), (1, -1), (1, 1), (-1, 1))]
        for j, (m, e) in enumerate(planes):
            if i == j or not poly:
                continue
            cut = []
            for p, q in zip(poly, poly[1:] + poly[:1]):
                a, b = dot(m, p) - e, dot(m, q) - e
                if a <= 1e-12:
                    cut.append(p)
                if (a < -1e-12 and b > 1e-12) or (a > 1e-12 and b < -1e-12):
                    f = a / (a - b)
                    cut.append(tuple(x + (y - x) * f for x, y in zip(p, q)))
            poly = cut
        if len(poly) >= 3:
            base = len(positions)
            positions += [[round(c * radius, 9) for c in p] for p in poly]
            triangles += [[base, base + k, base + k + 1] for k in range(1, len(poly) - 1)]
    return {"mesh": {"positions": positions, "triangles": triangles}}


def ring(radius, thick, tall):
    """A closed profile with rounded corners, flat outside and in."""
    c = min(thick, tall) * 0.28
    corners = [(1, 1, 0), (-1, 1, 90), (-1, -1, 180), (1, -1, 270)]
    profile = []
    for sx, sz, start in corners:
        for k in range(7):
            a = math.radians(start + 15 * k)
            profile.append([radius + sx * (thick / 2 - c) + c * math.cos(a), sz * (tall / 2 - c) + c * math.sin(a)])
    return {"lathe": {"profile": profile, "closed": True, "smooth": False, "around": 480}}


def pin(axis, inner, outer, r):
    return [{"tube": {"points": [[s * k * a for a in axis] for k in (inner, outer)], "radius": r}} for s in (1, -1)]


def scene(frames):
    X, Y, Z = [1, 0, 0], [0, 1, 0], [0, 0, 1]
    center = [0, 0, 0.118]
    seconds = max(frames / 24, 1)

    def place(*turns):
        """Turns as (axis, start degrees, degrees per second), innermost first."""
        ends = (0, seconds) if frames > 1 else (0,)
        return [{"time": t, "turns": [{"axis": a, "degrees": s + v * t} for a, s, v in turns], "move_to": center} for t in ends]

    tilt = (Y, 24, 0)
    spin, pitch, roll, yaw = (Z, 10, 36), (Y, 40, 20), (X, 34, -15), (Z, 20, 10)
    objects = [
        {"name": "floor", "shape": {"plane": {}}, "material": "floor"},
        {"name": "gem", "shape": gem(0.0425, facets=6), "material": "flint", "ease": "linear", "place": place(spin, tilt, pitch, roll, yaw)},
        {"name": "gold ring", "shape": ring(0.0520, 0.0045, 0.0085), "material": "gold", "ease": "linear", "place": place(pitch, roll, yaw)},
        {"name": "silver ring", "shape": ring(0.0650, 0.0045, 0.0085), "material": "silver", "ease": "linear", "place": place(roll, yaw)},
        {"name": "copper ring", "shape": ring(0.0780, 0.0050, 0.0095), "material": "copper", "ease": "linear", "place": place((X, 90, 0), yaw)},
    ]
    for name, axis, a, b, turns in [
        ("gold pin", Y, 0.0535, 0.0635, (pitch, roll, yaw)),
        ("silver pin", X, 0.0665, 0.0760, (roll, yaw)),
    ]:
        for i, shape in enumerate(pin(axis, a, b, 0.0014)):
            objects.append({"name": f"{name} {i + 1}", "shape": shape, "material": "steel", "ease": "linear", "place": place(*turns)})
    foot = center[2] - 0.078
    objects += [
        {"name": "stem", "shape": {"lathe": {"profile": [[0, 0.004], [0.030, 0.004], [0.0305, 0.006], [0.028, 0.0085], [0.012, 0.011], [0.006, 0.018], [0.0045, 0.028], [0.0055, foot - 0.004], [0.0052, foot - 0.0015], [0, foot - 0.001]], "around": 128}}, "material": "steel"},
        {"name": "base", "shape": {"lathe": {"profile": [[0, 0], [0.043, 0], [0.044, 0.001], [0.044, 0.005], [0.043, 0.006], [0, 0.006]], "smooth": False}}, "material": "dark metal"},
        {"name": "crystal ball", "shape": {"sphere": {"center": [-0.135, 0.075, 0.034], "radius": 0.034}}, "material": "crystal"},
        {"name": "gold ball", "shape": {"sphere": {"center": [0.122, -0.030, 0.016], "radius": 0.016}}, "material": "satin gold"},
        {"name": "copper ball", "shape": {"sphere": {"center": [0.165, 0.055, 0.026], "radius": 0.026}}, "material": "copper"},
        {"name": "key", "shape": {"disk": {"center": [-0.30, 0.34, 0.78], "normal": [0.30, -0.34, -0.66], "radius": 0.016}}, "material": "key"},
        {"name": "softbox", "shape": {"quad": {"corner": [0.75, -0.55, 0.25], "u": [0, 0.0, 0.8], "v": [0.15, 0.9, 0]}}, "material": "softbox"},
        {"name": "strip", "shape": {"quad": {"corner": [-0.9, -0.5, 0.15], "u": [0, 0.35, 0], "v": [0, 0, 0.9]}}, "material": "strip"},
        {"name": "top", "shape": {"quad": {"corner": [-0.3, -0.35, 0.95], "u": [0, 0.7, 0], "v": [0.6, 0, 0]}}, "material": "top"},
    ]
    light = lambda kelvin, nits: {"light": {"light": {"color": {"blackbody": kelvin}, "nits": nits}}}
    views = [{"time": 0, "eye": [-0.20, -0.78, 0.300], "target": [0.020, -0.02, 0.094], "focus": [0, -0.02, 0.118]}]
    if frames > 1:
        views.append({"time": seconds, "eye": [0.22, -0.80, 0.262], "target": [0.020, -0.025, 0.090], "focus": [0, -0.02, 0.118]})
    return {
        "note": "A cut flint gem in three turning rings, lit by one small lamp and three soft ones.",
        "film": {"width": 960, "height": 540, "samples": 64},
        "clock": {"frames": frames},
        "camera": {"focal_mm": 65, "f_number": 5.6, "ease": "smooth", "views": views},
        "exposure": {"iso": 100, "stops": 0.0, "white_kelvin": 5600},
        "sky": {"gradient": {"horizon": {"color": {"blackbody": 7500}, "nits": 60}, "zenith": {"color": {"blackbody": 7500}, "nits": 8}}},
        "materials": {
            "floor": {"matte": {"color": {"points": [[380, 0.17], [450, 0.17], [550, 0.15], [650, 0.135], [780, 0.13]]}}},
            "flint": {"glass": {"kind": "flint"}},
            "crystal": {"glass": {"kind": "crystal"}},
            "gold": {"metal": {"kind": "gold", "roughness": 0.03}},
            "satin gold": {"metal": {"kind": "gold", "roughness": 0.18}},
            "silver": {"metal": {"kind": "silver", "roughness": 0.02}},
            "copper": {"metal": {"kind": "copper", "roughness": 0.04}},
            "steel": {"metal": {"kind": "chromium", "roughness": 0.08}},
            "dark metal": {"metal": {"kind": "titanium", "roughness": 0.22}},
            "key": light(5200, 26000000),
            "softbox": light(3400, 900),
            "strip": light(8500, 1000),
            "top": light(6500, 160),
        },
        "objects": objects,
    }


if __name__ == "__main__":
    print(json.dumps(scene(int(sys.argv[1]) if len(sys.argv) > 1 else 1)))
