# SPDX-License-Identifier: GPL-3.0-or-later
"""Wrote answers/shapes.json: a made-up scene of moved, drawn and bent shapes, and where rays meet each object in the old
app. Run by the old app's own Python, with its `src` on the path: python shapes.py OUT"""

import json
import sys

import numpy as np
from orrunfx.core import nodegraph

NODES = {
    "arrow": ("field_outline", dict(shape="lasso", size=(0.4, 0.3, 0.06), cap=0.012, cap_end="top", center=(0.1, 0.0, 0.05),
              rotation=(20.0, 35.0, 50.0), points="[[-0.2,-0.05],[0.05,-0.05],[0.05,-0.15],[0.2,0.02],[0.05,0.15],[0.05,0.05],[-0.2,0.05]]")),
    "clockwise": ("field_outline", dict(shape="lasso", size=(0.2, 0.2, 0.1), cap=0.02, cap_end="bottom", cap_style="round",
                  turn=30.0, points="[[-0.1,-0.1],[-0.08,0.1],[0.02,0.0],[0.1,0.1],[0.1,-0.1]]")),
    "six": ("field_outline", dict(shape="ngon", sides=6, size=(0.2, 0.2, 0.05), corner=0.01, turn=10.0, rotation=(90.0, 0.0, 0.0))),
    "plate": ("field_outline", dict(shape="box", size=(0.3, 0.2, 0.05), corner=0.03, corner_style="flat", cap=0.01, turn=25.0)),
    "disk": ("field_outline", dict(shape="circle", size=(0.24, 0.1, 0.05), corner_radius=0.01)),
    "cable": ("field_spline", dict(type="poly", radius=0.02, taper=0.5, points=json.dumps(
              [dict(co=[0.05 * i - 0.3, 0.1 * np.sin(i), 0.03 * i], radius=1.0 + 0.3 * (i % 3)) for i in range(12)]))),
    "loop": ("field_spline", dict(type="poly", radius=0.03, cyclic=True, points="[[0,0,0],[0.3,0,0],[0.3,0.2,0.1],[0,0.2,0]]")),
    "bar": ("field_box", dict(size=(0.6, 0.05, 0.05), corner_radius=0.0)),
    "cut": ("field_boolean", dict(mode="subtract", seam="chamfer", radius=0.01)),
    "wired": ("field_boolean", dict(mode="union", seam="sharp")),
    "there": ("field_move", dict(start=(0.0, 0.0, 0.0), end=(1.0, -2.0, 0.5), turn=(30.0, 40.0, 100.0), pivot=(0.1, 0.0, 0.0),
              start_frame=-1000.0, seconds=0.01, ease="steady")),
    "waits": ("field_move", dict(start=(0.2, 0.1, 0.0), end=(5.0, 0.0, 0.0), turn=(90.0, 0.0, 0.0), start_frame=10.0)),
    "twice": ("field_move", dict(end=(0.0, 1.0, 0.0), turn=(0.0, 0.0, 45.0), start_frame=-1000.0, seconds=0.01)),
    "holed": ("field_boolean", dict(mode="subtract", seam="chamfer", radius=0.01)),
    "both": ("field_boolean", dict(mode="union", seam="sharp")),
    "less": ("field_boolean", dict(mode="subtract", seam="round", radius=0.015)),
    "pair": ("field_boolean", dict(mode="union", seam="sharp")),
    "soft": ("field_boolean", dict(mode="union", seam="round", radius=0.02)),
    "cone": ("field_cone", dict(bottom_radius=0.1, top_radius=0.03, height=0.3, center=(0.05, 0.0, 0.1))),
    "peak": ("field_boolean", dict(mode="union", seam="sharp")),
    "crate": ("field_box", dict(size=(0.2, 0.16, 0.12), corner_radius=0.05, corner_style="flat", center=(0.3, 0.1, 0.0),
              rotation=(15.0, 40.0, 70.0))),
}  # fmt: skip
WIRES = [("arrow", "cut", "a"), ("bar", "cut", "b"), ("cut", "there", "field"), ("plate", "wired", "a"), ("cable", "wired", "b"),
         ("wired", "waits", "field"), ("there", "twice", "field"), ("disk", "holed", "a"), ("bar", "holed", "b"),
         ("cut", "both", "a"), ("holed", "both", "b"), ("both", "less", "a"), ("clockwise", "less", "b"), ("arrow", "pair", "a"), ("plate", "pair", "b"),
         ("pair", "soft", "a"), ("holed", "soft", "b"), ("cone", "peak", "a"), ("cut", "peak", "b")]  # fmt: skip
OBJECTS = ["arrow", "clockwise", "six", "plate", "disk", "cable", "loop", "there", "waits", "twice", "both", "less", "soft", "peak", "crate"]


def main(out):
    g = nodegraph.Graph()
    for name, (kind, settings) in NODES.items():
        g.add_node(kind, name, params=settings)
    for a, b, into in WIRES:
        g.connect(a, "field", b, into)
    rng = np.random.default_rng(3)
    rays = []
    for name in OBJECTS:
        f = g.evaluate(name, frame=0)["field"]
        lo, hi = (np.asarray(x, float) for x in f.bounds())
        for _ in range(60):
            to = rng.uniform(lo, hi)
            way = rng.normal(size=3)
            way /= np.linalg.norm(way)
            start, far = to - 2.0 * way, 0.0
            while far < 4.0 and (d := float(f.distance((start + way * far)[None])[0])) > 1e-6:
                far += max(0.7 * d, 1e-6)
            rays.append([name, [round(float(x), 7) for x in (*start, *way)], round(far, 5) if far < 4.0 else None])
    nodes = [{"id": n, "type": k, "params": {a: list(b) if isinstance(b, tuple) else b for a, b in p.items()}} for n, (k, p) in NODES.items()]
    json.dump({"nodes": nodes, "wires": WIRES, "rays": rays}, open(out, "w"), separators=(",", ":"))


main(sys.argv[1])
