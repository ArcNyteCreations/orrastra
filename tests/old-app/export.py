# SPDX-License-Identifier: GPL-3.0-or-later
"""Writes down what the old app (github.com/ArcNyteCreations/orrun-fx) answers, for the new one to be checked against.

Run it with the old app's Python, from any folder:

    python export.py nodes OUT [PART/PARTS]     every node type, and its result on standard inputs
    python export.py commands OUT               every command with its inputs
    python export.py scenes OUT SCENE.orrun...  what the old app reads from a scene, and every node's result in it
    python export.py picture OUT SCENE.orrun    the final render of a scene (Vulkan; works on Mesa's lavapipe)
    python export.py grain OUT SCENE.orrun      the same with other random numbers: how far two of them are apart is grain

README.md beside this file says how the answers were made and what they mean. Never point this at private scenes and
commit the result: this repo is public.
"""

import dataclasses
import inspect
import json
import os
import signal
import sys
import time
from pathlib import Path

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

import numpy as np  # noqa: E402
from orrunfx.core import looks  # noqa: E402
from orrunfx.core import nodegraph as G  # noqa: E402
from orrunfx.core import values as V  # noqa: E402
from orrunfx.core.commands import COMMANDS, CommandError, Engine  # noqa: E402  (registers every node)
from orrunfx.core.geometry import Geometry  # noqa: E402
from orrunfx.fields.model import FieldModel  # noqa: E402
from orrunfx.terrain.core import Terrain  # noqa: E402

SOURCE = Path(G.__file__).parents[1]  # src/orrunfx; written as OLD_APP, so no answer names a folder of one machine
ROWS = 12  # how many rows of a long array are written down
SECONDS = 300  # the longest one node may take
PLACES = np.array([[x, y, z] for x in (-0.7, 0.4) for y in (-0.3, 0.9) for z in (-0.5, 0.6)])  # where formulas are read


def text(s: str) -> str:
    """Long text in a result is a program the old app wrote for itself: only its start is kept."""
    s = s.replace(str(SOURCE), "OLD_APP")
    return s if len(s) <= 200 else f"{s[:60]}... ({len(s)} characters)"


def number(x):
    x = x.item() if isinstance(x, np.generic) else x
    if isinstance(x, str):
        return text(x)
    if isinstance(x, float):
        return float(f"{x:.7g}") if np.isfinite(x) else str(x)
    return x


def array(a) -> dict:
    """An array's shape, its range and evenly spread rows of it (the first and last always among them)."""
    a = np.asarray(a)
    out = {"shape": list(a.shape), "type": "text" if a.dtype.kind in "OUS" else a.dtype.name}
    if a.size == 0:
        return out
    if a.dtype.kind in "iuf":
        flat = a.reshape(len(a), -1) if a.ndim else a.reshape(1, 1)
        out |= {k: [number(x) for x in getattr(np, k)(flat, axis=0)] for k in ("min", "max", "mean")} if flat.shape[1] <= 16 else {}
    if a.ndim == 0:
        return out | {"rows": [number(a[()])]}
    at = np.unique(np.linspace(0, len(a) - 1, ROWS).astype(int))
    return out | {"at": at.tolist(), "rows": [[number(x) for x in np.ravel(r)[:16]] if np.ndim(r) else number(r) for r in a[at]]}


def formula(v) -> dict:
    env = {"P": PLACES, "N": np.tile([0.0, 0.0, 1.0], (len(PLACES), 1)), "uv": PLACES[:, :2] * 0.5 + 0.5}
    try:
        return {"is": "formula", "kind": v.kind, "at_places": [[number(float(x)) for x in np.atleast_1d(r)] for r in V.evaluate([v], len(PLACES), env)[0]]}
    except Exception as e:  # noqa: BLE001 - it reads something only a surface or a scene has
        return {"is": "formula", "kind": v.kind, "needs": f"{type(e).__name__}: {e}"[:160]}


def answer(v, deep: int = 0):
    """A node's result in plain data. What has no meaning outside the old app's code is only named."""
    if isinstance(v, str):
        return text(v)
    if v is None or isinstance(v, bool | int):
        return v
    if isinstance(v, float | np.generic):
        return number(v)
    if isinstance(v, np.ndarray):
        return array(v)
    if isinstance(v, V.Value):
        return formula(v)
    if isinstance(v, V.Matrix):
        return {"is": "matrix", "rows": [formula(r) for r in v.rows]}
    if isinstance(v, Geometry):
        out = {"is": "geometry", "counts": {c: v.count(c) for c in ("point", "vertex", "prim")}}
        out["attributes"] = {c: {n: array(v.read(c, n)) for n in sorted(d)} for c, d in v.attribs.items() if d}
        out["groups"] = {c: {n: int(np.count_nonzero(v._read_group(c, n))) for n in sorted(d)} for c, d in v.groups.items() if d}
        return out | {k: array(getattr(v, k)) for k in ("vertex_point", "prim_start", "prim_closed")}
    if isinstance(v, FieldModel):
        lo, hi = (np.asarray(x, float) for x in v.bounds())
        out = {"is": "field", "shapes": len(v.shapes()), "bounds": [[number(float(x)) for x in lo], [number(float(x)) for x in hi]]}
        if np.isfinite(lo).all() and np.isfinite(hi).all():
            mid, half = (lo + hi) / 2, (hi - lo) / 2 * 1.2  # a 4 x 4 x 4 lattice, x slowest, reaching 20% outside the bounds
            t = np.linspace(-1, 1, 4)
            p = mid + half * np.array([[x, y, z] for x in t for y in t for z in t])
            out["distance"] = [number(float(d)) for d in v.distance(p)]
        return out
    if isinstance(v, Terrain):
        x0, y0, x1, y1 = v.extent()
        t = np.linspace(0.05, 0.95, 6)
        x, y = np.meshgrid(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t, indexing="ij")
        return {"is": "terrain", "extent": [number(float(c)) for c in (x0, y0, x1, y1)], "height": [number(float(h)) for h in np.ravel(v.height(x.ravel(), y.ravel()))]}
    if deep > 6:
        return {"is": type(v).__name__}
    if isinstance(v, dict):
        return {str(k): answer(x, deep + 1) for k, x in v.items()}
    if isinstance(v, list | tuple):
        return [answer(x, deep + 1) for x in v[:50]] + ([f"and {len(v) - 50} more"] if len(v) > 50 else [])
    if isinstance(v, looks.Shader | looks.Lobe | G.Bundle) or (dataclasses.is_dataclass(v) and type(v).__module__.startswith("orrunfx.scene")):
        got = {f.name: getattr(v, f.name) for f in dataclasses.fields(v)}
        return {"is": type(v).__name__} | {k: answer(x, deep + 1) for k, x in got.items() if x is not None and not (isinstance(x, tuple | list | dict) and not x)}
    return {"is": type(v).__name__}


class TooLong(Exception):
    pass


def ring(*_):
    raise TooLong(f"took over {SECONDS} s")


def limited(do):
    signal.signal(signal.SIGALRM, ring)
    signal.alarm(SECONDS)
    try:
        return do(), None
    except Exception as e:  # noqa: BLE001 - what it refuses is an answer too
        return None, f"{type(e).__name__}: {e}"[:200]
    finally:
        signal.alarm(0)


def write(path: Path, rows: list) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("".join(json.dumps(r, separators=(",", ":"), ensure_ascii=False) + "\n" for r in rows), "utf-8")


# what goes into an input of each kind, when a node will not work with nothing wired in
FIRST = {"geometry": "box_mesh", "field": "field_box", "terrain": "terrain_start", "objects": "rigid_box", "camera": "camera_body"}


NOT_TRIED = {"grow_plant": "takes minutes on its defaults, and the old app crashes when it is stopped"}


def types():
    return {k: t for k, t in sorted(G.NODE_TYPES.items()) if not k.startswith(("asset:", "test_"))}


OTHER_GEOMETRY = ("line", "gas_volume")  # tried in turn by nodes that refuse faces


def cook(t, wired: dict, name: str = "it"):
    given = {s.name: [] if s.multi else None for s in t.inputs}
    for s in t.inputs:
        if s.type in wired and s.type != "value":
            given[s.name] = [wired[s.type][1]] if s.multi else wired[s.type][1]
    return t.cook(G.Ctx(name, 0.0), given, dict(t.defaults))


def sources() -> dict:
    """{kind of wire: (node type, output)}: a node that gives it with nothing wired in."""
    out: dict = {}
    for kind in sorted({s.type for t in types().values() for s in t.inputs} - {"value"}):
        makers = [k for k, t in types().items() if any(s.type == kind for s in t.outputs)]
        for k in sorted(makers, key=lambda k: (k != FIRST.get(kind), k)):
            t = types()[k]
            got, _ = limited(lambda t=t: cook(t, {}, "before"))
            name = next(s.name for s in t.outputs if s.type == kind)
            v = (got or {}).get(name)
            if v is not None and not (isinstance(v, Geometry) and not v.count("prim")):
                out[kind] = (k, v)
                break
    return out


def nodes(out: Path, part: str = "1/1") -> None:
    i, n = (int(x) for x in part.split("/"))
    wires = sources()
    table, results, took = [], [], {}
    for k, t in list(types().items())[i - 1 :: n]:
        table.append({"type": k, "label": t.label, "category": t.category, "version": t.version,
                      "inputs": [{"name": s.name, "type": s.type, "multi": bool(s.multi)} for s in t.inputs],
                      "outputs": [{"name": s.name, "type": s.type} for s in t.outputs],
                      "settings": {p: {k: v for k, v in dataclasses.asdict(s).items() if v is not False and v not in ("", ()) and v == v and v not in (float("inf"), float("-inf"))}
                                   | {"default": t.defaults.get(p)} for p, s in t.params.items()}})  # fmt: skip
        if k in NOT_TRIED:
            results.append({"type": k, "not_tried": NOT_TRIED[k]})
            continue
        start = time.perf_counter()
        got, why = limited(lambda t=t: cook(t, {}))
        row = {"type": k}
        if why and any(s.type in wires for s in t.inputs):
            start = time.perf_counter()
            got, why = limited(lambda t=t: cook(t, wires))
            wires_used = wires
            for other in OTHER_GEOMETRY if why and any(s.type == "geometry" for s in t.inputs) else ():
                made = next(iter(cook(types()[other], wires, "before").values()))
                again = {**wires, "geometry": (other, made)}
                start = time.perf_counter()
                got, still = limited(lambda t=t, again=again: cook(t, again))
                if not still:
                    wires_used, why = again, None
                    break
            row["wired"] = {s.name: wires_used[s.type][0] for s in t.inputs if s.type in wires and s.type != "value"}
        took[k] = round(time.perf_counter() - start, 4)
        if not why:
            got, why = limited(lambda got=got: answer(got))
        results.append(row | ({"refused": why} if why else {"result": got}))
    tag = "" if n == 1 else f".{i}"
    write(out / f"node-types{tag}.jsonl", table)
    write(out / f"node-results{tag}.jsonl", results)
    write(out / f"node-seconds{tag}.jsonl", [{"type": k, "seconds": v} for k, v in took.items()])


def scene(out: Path, path: Path) -> None:
    e = Engine()
    start = time.perf_counter()
    e.load_scene(str(path))
    opened = time.perf_counter() - start
    d = json.loads(json.dumps(e.scene.to_dict()))
    write(out / f"{path.stem}.scene.json", [d])
    g, cache, rows, took = G.Graph(e.scene.graph or {"nodes": {}, "links": []}), {}, [], {}
    for n in (e.scene.graph or {}).get("nodes", {}):
        start = time.perf_counter()
        got, why = limited(lambda n=n: g.evaluate(n, cache, 0.0))
        took[n] = round(time.perf_counter() - start, 4)
        if not why:
            got, why = limited(lambda got=got: answer(got))
        rows.append({"node": n} | ({"refused": why} if why else {"result": got}))
    write(out / f"{path.stem}.nodes.jsonl", rows)
    write(out / f"{path.stem}.seconds.json", [{"open": round(opened, 4), "nodes": took}])


def picture(out: Path, path: Path, seed: int = 0) -> None:
    e = Engine()
    e.load_scene(str(path))
    e.scene.render.seed = seed
    out.mkdir(parents=True, exist_ok=True)
    shown = ""
    render = lambda: e.render_final(output=str(out.resolve() / f"{path.stem}.png"), width=320, height=180, spp=256)  # noqa: E731
    try:
        render()
    except CommandError as err:
        shapes = [k for k, n in e.scene.graph["nodes"].items() if G.node_type(n["type"]).outputs[0].type in ("field", "geometry")]
        if "the scene is empty" not in str(err) or not shapes:
            raise
        shown = shapes[-1]  # saved with nothing shown: show its last shape
        e.set_node_flag(shown, "display", True)
        render()
    print(json.dumps({"scene": path.stem, "shown": shown}, separators=(",", ":")))


def commands(out: Path) -> None:
    rows = []
    for k in sorted(COMMANDS):
        given = list(inspect.signature(getattr(Engine, k)).parameters.values())[1:]
        rows.append({"command": k, "inputs": [{"name": p.name, "type": str(p.annotation), **({} if p.default is p.empty else {"default": answer(p.default)})} for p in given]})
    write(out / "commands.jsonl", rows)


if __name__ == "__main__":
    what, folder, *rest = sys.argv[1:]
    if what == "nodes":
        nodes(Path(folder), *rest)
    if what == "commands":
        commands(Path(folder))
    for p in rest if what in ("scenes", "picture") else ():
        (scene if what == "scenes" else picture)(Path(folder), Path(p))
    for p in rest if what == "grain" else ():
        picture(Path(folder), Path(p), seed=1)
