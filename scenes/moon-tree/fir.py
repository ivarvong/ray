"""What a hand did to the fir that `moon_tree fir` grew: it hung a bough out of the snow, made no two
boughs as long, and spread the lamps deep inside."""
import copy
import json
import re

import numpy as np
from scipy.spatial import cKDTree

LAST = 71  # the twigs up to this one are on the bough that hung into the snow
FLOATING = 10, 14, 25, 51, 60  # glass balls that would hang from nothing


def spot(o):
    if o.get("place"):
        return o["place"][0].get("move_to")
    return o["shape"].get("sphere", {}).get("center")


def number(o):
    return int(re.sub(r"\D", "", o["name"]) or -1)


class Obj:
    """A mesh file whose places can be moved."""

    def __init__(self, path):
        self.lines = open(path).read().split("\n")
        self.at = [i for i, l in enumerate(self.lines) if l.startswith("v ")]
        self.p = np.array([[float(x) for x in self.lines[i].split()[1:4]] for i in self.at])

    def save(self, path):
        for i, p in zip(self.at, self.p):
            self.lines[i] = "v %.5f %.5f %.5f" % tuple(p)
        open(path, "w").write("\n".join(self.lines))


GREEN, HUNG = ("fir-twig", "fir-green"), ("fir-bulb", "fir-socket", "fir-ball", "fir-cap")


def lift(objects, wood, wires):
    """Bends the lowest bough up, by half a metre at its tip."""
    twigs = [(number(o), spot(o)) for o in objects if o["name"].startswith("fir-twig")]
    bough = cKDTree(np.array([p for n, p in twigs if n <= LAST]))
    others = cKDTree(np.array([p for n, p in twigs if n > LAST]))
    up = lambda p: 0.55 * (np.hypot(p[..., 0], p[..., 1]) / 3.2) ** 1.5
    for o in objects:
        p = spot(o)
        on_it = o["name"].startswith(GREEN) and number(o) <= LAST
        if o["name"].startswith(HUNG) and p:
            on_it = bough.query(p)[0] < min(0.45, others.query(p)[0])
        if on_it:
            p[2] = float(p[2] + up(np.array(p)))
    for mesh, near in ((wood, 0.09), (wires, 0.2)):
        v = mesh.p
        a, b = bough.query(v)[0], others.query(v)[0]
        on_it = (a < near) & (a < b) & (np.hypot(v[:, 0], v[:, 1]) > 0.3)
        v[on_it, 2] += up(v[on_it])
        mesh.p = np.round(v, 6)


def uneven(objects, wood, wires):
    """No two boughs of a real fir are as long: each gets longer or shorter along its own way, and tips a
    little, with its wood, twigs, bulbs, wire and glass."""
    rng = np.random.default_rng(23)
    twigs = sorted([(number(o), spot(o)) for o in objects if o["name"].startswith("fir-twig")], key=lambda t: t[0])
    p = np.array([q for _, q in twigs])
    # A bough's twigs come one after the other, a few centimetres apart.
    jump = np.linalg.norm(np.diff(p, axis=0), axis=1) > 0.22
    bough = np.concatenate([[0], np.cumsum(jump)])
    n = bough[-1] + 1
    out = np.hypot(p[:, 0], p[:, 1])
    root = np.array([p[bough == b][out[bough == b].argmin()] for b in range(n)])
    main = np.flatnonzero((np.hypot(root[:, 0], root[:, 1]) < 0.75) & (np.bincount(bough) >= 8))
    # Small side runs follow the main bough nearest to their root.
    leader, on_main = np.arange(n), np.isin(bough, main)
    nearest = cKDTree(p[on_main])
    for b in set(range(n)) - set(main):
        leader[b] = bough[on_main][nearest.query(root[b])[1]]
    luck = rng.random(len(main))
    f = 1 + rng.normal(0, 0.075, len(main))
    f[luck < 0.09] = rng.uniform(1.17, 1.30, (luck < 0.09).sum())
    f[luck > 0.88] = rng.uniform(0.68, 0.82, (luck > 0.88).sum())
    low, top = root[main, 2] < 1.0, root[main, 2] > 9.0
    f[low] = np.clip(f[low], 0.8, 1.10)  # the lowest ring keeps clear of the snow and the prints
    f[top] = np.clip(f[top], 0.85, 1.12)
    longer, tipped = np.ones(n), np.zeros(n)
    longer[main] = f
    tipped[main] = np.where(low, np.abs(rng.normal(0, 0.05, len(main))), rng.normal(0, 0.07, len(main)))

    def move(q, b):
        m = leader[b]
        c = root[m]
        d = q - c
        o = c + d * longer[m][..., None]
        o[..., 2] += tipped[m] * np.hypot(d[..., 0], d[..., 1])
        return o

    moved = {i: q for (i, _), q in zip(twigs, move(p, bough))}
    near = cKDTree(p)
    for o in objects:
        q = spot(o)
        if o["name"].startswith(GREEN):
            to = moved.get(number(o))
        elif o["name"].startswith(HUNG) and q:
            to = move(np.array(q)[None], np.array([bough[near.query(q)[1]]]))[0]
        else:
            continue
        if to is not None:
            q[:] = [round(float(x), 5) for x in to]
    for mesh in (wood, wires):
        v = mesh.p
        far, j = near.query(v, k=6)
        b = bough[j]
        if mesh is wires:  # a wire between two boughs takes some of both
            g = 1 / (far + 0.01) ** 2
            g /= g.sum(1, keepdims=True)
            to = sum(g[:, [a]] * move(v, b[:, a]) for a in range(6))
        else:
            to = move(v, b[:, 0])
        free = np.clip((np.hypot(v[:, 0], v[:, 1]) - 0.16) / 0.12, 0, 1)[:, None]  # wood at the stem stays
        mesh.p = v + (to - v) * free


def spread_lamps(objects):
    """Four weak lamps for each one deep inside, nearer to the stem, so that the boughs glow without burnt
    patches. Those close to the snow are left out, for a pool of light that fades."""
    rng, out, n = np.random.default_rng(9), [], 0
    for o in objects:
        if o["material"] != "fir-bulb deep":
            out.append(o)
            continue
        x, y, z = o["shape"]["sphere"]["center"]
        for _ in range(4):
            f = rng.uniform(0.72, 0.92)
            q = np.array([x * f, y * f, z + (1 - f) * 0.10 * np.hypot(x, y)]) + rng.normal(0, 0.13, 3)
            if q[2] < 1.35 and rng.random() > (0.3 if q[2] < 0.8 else 0.6):
                continue
            if q[2] > 7.2 and rng.random() < 0.5:  # the slim top has light enough
                continue
            r, stem = np.hypot(q[0], q[1]), 0.10 * (1 - q[2] / 11) + 0.05
            if r < stem:
                q[:2] *= stem / max(r, 1e-3)
            c = copy.deepcopy(o)
            c["name"] = f"fir-bulb in {n}"
            c["shape"]["sphere"]["center"] = [round(float(v), 4) for v in q]
            out.append(c)
            n += 1
    return out


def shape(folder):
    """The fir's objects for the scene file, from what `moon_tree fir` wrote into the folder."""
    objects = json.load(open(f"{folder}/objects.json"))
    wood, wires = Obj(f"{folder}/wood.obj"), Obj(f"{folder}/wires.obj")
    lift(objects, wood, wires)
    uneven(objects, wood, wires)
    wood.save(f"{folder}/wood.obj")
    wires.save(f"{folder}/wires.obj")
    objects = spread_lamps(objects)
    gone = {f"fir-{what} {n}" for what in ("ball", "cap") for n in FLOATING}
    # The Sun does not reach the tree, so its loads of snow would only be dark.
    return [o for o in objects if o["name"] not in gone and o["material"] != "fir-snow"]
