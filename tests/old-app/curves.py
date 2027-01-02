# SPDX-License-Identifier: GPL-3.0-or-later
"""Writes what the old app's curve commands make of some curves. Run by the old app's own Python with NumPy, from this folder; it needs
neither its compiled core nor a graphics card:

    python curves.py OUT

One case a line: `points`, `cyclic` and `type` of a curve, the `op` with its inputs, and under `result` the points after it, as `curve_edit`
writes them, with the `length` of the curve in meters. A NURBS curve that gets a point has its new `knot_vector` and `order` too."""

import json
import sys

from orrunfx.fields import curves as CV


def start(kind):
    made = []
    for i, co in enumerate([[0, 0, 0], [1, 0.5, 0.2], [2, -0.3, 0.1], [3, 0.4, -0.5], [3.5, 1.5, 0]]):
        made.append({**CV.point(co, 1 + 0.25 * i, 10.0 * i), "handle": ["auto", "aligned", "vector", "free", "auto"][i]})
    made[1].update(left=[0.7, 0.4, 0.2], right=[1.6, 0.7, 0.2])
    made[3].update(left=[2.8, 0.1, -0.4], right=[3.0, 0.9, -0.8])
    if kind == "nurbs":
        for i, p in enumerate(made):
            p["weight"] = [1.0, 2.0, 0.5, 1.0, 3.0][i]
    return made


OPS = [
    ("add", {"co": [4, 2, 1]}, lambda p, c, k: CV.add(p, [4, 2, 1], None, c)),
    ("add", {"co": [0.5, 2, 1], "at": 2}, lambda p, c, k: CV.add(p, [0.5, 2, 1], 2, c)),
    ("extrude", {"co": [4, 2, 1], "end": -1}, lambda p, c, k: CV.extrude(p, -1, [4, 2, 1], c)),
    ("extrude", {"co": [-1, 0, 1], "end": 0}, lambda p, c, k: CV.extrude(p, 0, [-1, 0, 1], c)),
    ("move", {"indices": [1], "co": [1.5, 1, 0]}, lambda p, c, k: CV.move(p, 1, [1.5, 1, 0], None, None, c)),
    ("move", {"indices": [0], "right": [0.1, 0.4, 0]}, lambda p, c, k: CV.move(p, 0, None, None, [0.1, 0.4, 0], c)),
    ("move", {"indices": [1], "left": [0.8, 0.1, 0]}, lambda p, c, k: CV.move(p, 1, None, [0.8, 0.1, 0], None, c)),
    ("move", {"indices": [2], "left": [1.8, 0.1, 0]}, lambda p, c, k: CV.move(p, 2, None, [1.8, 0.1, 0], None, c)),
    ("subdivide", {"indices": [1, 2, 3]}, lambda p, c, k: CV.subdivide(p, [1, 2, 3], c, k)),
    ("subdivide", {"indices": []}, lambda p, c, k: CV.subdivide(p, range(5), c, k)),
    ("delete", {"indices": [1, 3]}, lambda p, c, k: CV.delete(p, [1, 3], c)),
    ("handle", {"indices": [1, 3], "handle": "auto"}, lambda p, c, k: CV.set_handle(p, [1, 3], "auto", c)),
    ("handle", {"indices": [], "handle": "vector"}, lambda p, c, k: CV.set_handle(p, range(5), "vector", c)),
    ("reverse", {}, lambda p, c, k: CV.reverse(p)),
    ("set", {"indices": [2], "radius": 0.5, "tilt": 45.0}, lambda p, c, k: CV.set_values(p, [2], 0.5, 45.0)),
    ("set", {"indices": [], "factor": 2.0}, lambda p, c, k: CV.set_values(p, range(5), None, None, None, 2.0)),
]


def main(out):
    with open(out, "w", encoding="utf-8", newline="\n") as file:
        for kind in CV.KINDS:
            for cyclic in (False, True):
                points = CV.recalc(start(kind), cyclic)
                for op, given, work in OPS:
                    more = {}
                    if kind == "nurbs" and op == "subdivide":
                        if cyclic:
                            continue  # the old app refuses it
                        made, knots, order = CV.subdivide_nurbs(points, given["indices"] or range(5))
                        more = {"knot_vector": knots, "order": order}
                        length = CV.length(made, cyclic, kind, order, knots)
                    else:
                        made = CV.recalc(work(points, cyclic, kind), cyclic)
                        length = CV.length(made, cyclic, kind)
                    case = {"type": kind, "cyclic": cyclic, "points": points, "op": op, **given}
                    case["result"] = {"points": made, "length": length, **more}
                    file.write(json.dumps(json.loads(json.dumps(case), parse_float=lambda x: round(float(x), 12))) + "\n")


main(sys.argv[1])
