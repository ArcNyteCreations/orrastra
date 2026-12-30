# SPDX-License-Identifier: GPL-3.0-or-later
"""Writes down where the old app has every object, and makes the scenes of `scenes/69.zip`. Run by the old app's own Python:

    python objects.py make FOLDER                 the made-up scenes (.orrun files)
    python objects.py write OUT.jsonl SCENE.orrun...   where each object stands at frames 0, 1 and 24

README.md says what the lines mean."""

import json
import os
import sys
from pathlib import Path

os.environ.setdefault("ORRUNFX_ASSET_DIR", "/tmp/old-app-assets")

import numpy as np
from export import answer, limited, number, write
from orrunfx.core import attach, instances
from orrunfx.core import scene_objects as SO
from orrunfx.core import scene_view as SV
from orrunfx.core.commands import CommandError, Engine
from orrunfx.core.geometry import Geometry
from orrunfx.fields.model import FieldModel

FRAMES = (0, 1, 24)


# -- where things are ------------------------------------------------------------------------------------------------------
def rows(m):
    """A 4 x 4 matrix as its upper three rows."""
    return None if m is None else [number(round(float(x), 9) + 0.0) for x in np.asarray(m)[:3].ravel()]


def three(P: np.ndarray) -> list[int]:
    """Three points of a shape that are far from one line."""
    a = 0
    b = int(np.argmax(((P - P[a]) ** 2).sum(1)))
    c = int(np.argmax((np.cross(P - P[a], P[b] - P[a]) ** 2).sum(1)))
    return [a, b, c]


def rays(f: FieldModel) -> list:
    """From three sides toward the middle of a shape's box: where each ray starts, its way, and how far off the surface is."""
    lo, hi = (np.asarray(x, float) for x in f.bounds())
    if not (np.isfinite(lo).all() and np.isfinite(hi).all()) or np.abs([lo, hi]).max() > 1e5:
        return []
    mid, size, out = (lo + hi) / 2, float(np.linalg.norm(hi - lo)), []
    for way in ([1.0, 0.3, -0.2], [-0.2, 1.0, 0.3], [0.25, -0.15, -1.0]):
        way = np.round(np.array(way) / np.linalg.norm(way), 9)
        start, far = np.round(mid - size * way, 9), 0.0
        while far < 2 * size and (d := float(f.distance((start + way * far)[None])[0])) > 1e-7 * max(size, 1.0):
            far += max(0.5 * d, 1e-7 * size)
        out.append([start.tolist(), way.tolist(), number(far) if far < 2 * size else None])
    return out


def outputs(data: dict) -> list[str]:
    """The Effect Output nodes that something is wired into: the old app always draws those."""
    wired = {ln["to"] for ln in data["links"]}
    return [k for k, n in data["nodes"].items() if n["type"] == "effect_output" and k in wired and not n.get("flags", {}).get("bypass")]


def drawn(e: Engine, node: str, frame: float, at: dict) -> dict:
    """The box of what is drawn for a node, in the world, and points on it."""
    from orrunfx.core.nodegraph import type_for

    data = SV.for_picture(e.scene.graph, e.scene, frame, e.motion)
    from orrunfx.core import nodegraph as G

    t = type_for(e.scene.graph["nodes"][node])
    out = next((s.name for s in t.outputs if s.type in G.SHOWN_TYPES), None)
    v, why = limited(lambda: G.Graph(data).evaluate(node, at, float(frame), float(e.scene.settings.fps))[out])
    if why:
        return {"refused": why}
    if isinstance(v, FieldModel):
        lo, hi = v.bounds()
        return {"box": [answer(np.asarray(lo, float).tolist()), answer(np.asarray(hi, float).tolist())], "rays": rays(v)}
    if isinstance(v, Geometry):
        g, why = limited(lambda: instances.real(v))
        if why:
            return {"refused": why}
        P = np.asarray(g.P, float).reshape(-1, 3)
        if not len(P):
            return {"points": []}
        i = three(P)
        return {"box": [answer(P.min(0).tolist()), answer(P.max(0).tolist())], "count": len(P), "points": [[k, [number(float(x)) for x in P[k]]] for k in i]}
    return {}


def where(out: Path, scenes: list[str]) -> None:
    lines = []
    for path in scenes:
        e = Engine()
        e.load_scene(str(path))
        name, data = Path(path).stem, e.scene.graph or {"nodes": {}, "links": []}
        lines.append({"scene": name, "display": data.get("display"), "display_shown": bool(data.get("display")) and SO.display_shown(data),
                      "shown": SO.shown(data), "shown_in_renders": SO.shown(data, "render"), "outputs": outputs(data)})
        objects = e.list_objects()["objects"]
        known = {o["id"] for o in objects} | {o["node"] for o in objects}
        objects += [{"id": n, "name": n, "node": n, "kind": e._kind_of(data, n), "record": False} for n in dict.fromkeys([*SO.shown(data), *outputs(data)]) if n not in known]
        for frame in FRAMES:
            places, cache = attach.Places(data, e.scene, frame), {}
            for o in objects:
                k, props = o["id"], (data.get("props") or {}).get(o["id"]) or {}
                line = {"scene": name, "frame": frame, "object": k, "name": o["name"], "node": o["node"], "kind": o["kind"], "view": o.get("view"), "render": o.get("render"), "inside": o.get("inside")}
                (own, carried, hung), why = limited(lambda k=k: (places.own(k), places.carried(k), places.hung(k)))[0] or (None, None, None), None
                line |= {"own": rows(own), "hung": rows(hung), "carried": rows(carried), "place": None if own is None else rows(carried @ own)}
                if props:
                    line["props"] = props
                if o["node"]:
                    said, why = limited(lambda k=k: e.object_place(k, float(frame)))
                    line["says"] = {"refused": why} if why else {w: answer(said[w]) for w in ("location", "rotation", "scale")}
                    line |= drawn(e, o["node"], frame, cache)
                lines.append(line)
    write(out, lines)


# -- the made-up scenes ----------------------------------------------------------------------------------------------------
def places() -> Engine:
    """One object for every way the old app could place one. The name says what it is."""
    e = Engine()
    e.new_scene()
    at = {}

    def solid(name, i, kind="field_box", **params):
        """A solid whose middle is off zero, in a row of its own."""
        at[name] = [round(0.7 * (i % 8) - 2.4, 3), round(0.8 * (i // 8), 3), 0.3]
        base = {"center": at[name], "rotation": [10.0, 0.0, 25.0], "size": [0.3, 0.2, 0.12], "corner_radius": 0.02} if kind == "field_box" else {"center": at[name]}
        e.create_node(kind, name, {**base, **params})
        return name

    def then(kind, name, before, socket="field", **params):
        e.create_node(kind, name, params)
        e.connect(before, socket, name, socket)
        return name

    def show(name, node):
        e.set_node_flag(node, "display")
        key = SO.of_node(e.scene.graph, node) or node
        e.rename_object(key, name)
        return key

    made = {}
    n = iter(range(100))
    made["lone solid"] = show("lone solid", solid("lone", next(n)))
    made["moved"] = show("moved", then("field_transform", "moved_t", solid("moved", next(n)), translate=[0.1, -0.05, 0.2], rotate=[15.0, 30.0, 45.0], scale=1.4))
    made["pivot off its middle"] = show("pivot off its middle", then("field_transform", "pivot_t", solid("pivot", next(n)), translate=[0.0, 0.1, 0.1], rotate=[0.0, 0.0, 60.0], scale=0.8, pivot=[0.5, 0.2, 0.0]))
    solid("cut_after", next(n)), then("field_transform", "cut_after_t", "cut_after", translate=[0.0, 0.0, 0.15], rotate=[0.0, 20.0, 0.0])
    solid("cutter", next(n), size=[0.1, 0.1, 0.5], center=[round(at["cut_after"][0] + 0.1, 3), at["cut_after"][1], 0.45])
    e.create_node("field_boolean", "cut", {"mode": "subtract"}), e.connect("cut_after_t", "field", "cut", "a"), e.connect("cutter", "field", "cut", "b")
    made["cut after a transform"] = show("cut after a transform", "cut")
    solid("join_a", next(n)), solid("join_b", next(n), size=[0.6, 0.1, 0.1])
    e.create_node("field_boolean", "join", {"mode": "union"}), e.connect("join_a", "field", "join", "a"), e.connect("join_b", "field", "join", "b")
    made["join"] = show("join", then("field_transform", "join_t", "join", rotate=[0.0, 0.0, 30.0]))
    solid("twice", next(n)), then("field_transform", "twice_t", "twice", translate=[0.0, 0.0, 0.4])
    made["shared transform, one"] = show("shared transform, one", then("field_offset", "twice_one", "twice_t", amount=0.01))
    made["shared transform, two"] = show("shared transform, two", then("field_shell", "twice_two", "twice_t", thickness=0.01))
    # a place that changes by the frame, or that something else reads
    made["keyed pivot"] = show("keyed pivot", then("field_transform", "kp", solid("kp_box", next(n)), rotate=[0.0, 0.0, 40.0]))
    e.set_keyframe("kp", "pivot.x", 0, 0.0, "linear"), e.set_keyframe("kp", "pivot.x", 24, 1.0, "linear")
    made["keyed location"] = show("keyed location", then("field_transform", "kl", solid("kl_box", next(n)), rotate=[0.0, 0.0, 40.0]))
    e.set_keyframe("kl", "translate.y", 0, 0.0, "smooth"), e.set_keyframe("kl", "translate.y", 30, 0.6, "smooth")
    made["location by expression"] = show("location by expression", then("field_transform", "ex", solid("ex_box", next(n))))
    e.set_expression("ex", "translate.z", "0.1 * sin(F * 0.5) + 0.2")
    made["named by an expression"] = show("named by an expression", then("field_transform", "na", solid("na_box", next(n)), translate=[0.0, 0.0, 0.25]))
    made["reads another"] = show("reads another", then("field_transform", "re", solid("re_box", next(n))))
    e.set_expression("re", "translate.z", 'ch("na.translate.z") * 2')
    made["field_move"] = show("field_move", then("field_move", "fm", solid("fm_box", next(n)), end=[0.4, 0.2, 0.3], turn=[0.0, 0.0, 90.0], start_frame=0.0, seconds=1.5))
    e.create_node("box_mesh", "mesh", {"size": [0.3, 0.2, 0.1], "center": [-2.4, 3.2, 0.2]})
    made["mesh, uneven scale"] = show("mesh, uneven scale", then("transform_geometry", "mesh_t", "mesh", "geometry", translate=[0.1, 0.0, 0.2], rotate=[20.0, 0.0, 35.0], scale=[1.0, 2.0, 0.5]))
    e.create_node("box_mesh", "mirror", {"size": [0.3, 0.2, 0.1], "center": [-1.4, 3.2, 0.2]})
    made["mesh, mirrored"] = show("mesh, mirrored", then("transform_geometry", "mirror_t", "mirror", "geometry", rotate=[0.0, 25.0, 10.0], scale=[-1.0, 1.0, 1.0], pivot=[-1.4, 3.2, 0.2]))
    # origins the old app set itself
    for i, to in enumerate(("mass", "world", [0.2, 0.1, 0.4], "shape_to_origin")):
        name = f"origin to {to if isinstance(to, str) else 'a point'}"
        made[name] = show(name, then("field_transform", f"o{i}", solid(f"o{i}_box", next(n)), translate=[0.0, 0.05, 0.1], rotate=[0.0, 30.0, 20.0], scale=1.2))
        e.set_origins([made[name]], to)
        e.transform_object(made[name], move=[0.0, 0.0, 0.1], turn=[0.0, 0.0, 15.0])
    for i, what in enumerate(("location", "rotation", "scale", "all")):
        e.create_node("box_mesh", f"a{i}_box", {"size": [0.3, 0.2, 0.1], "center": [round(0.7 * i, 3), 4.0, 0.2]})
        uneven = [1.0, 1.0, 1.0] if what == "rotation" else [1.2, 0.8, 1.5]
        made[f"applied {what}"] = show(f"applied {what}", then("transform_geometry", f"a{i}", f"a{i}_box", "geometry", translate=[0.0, 0.05, 0.1], rotate=[0.0, 30.0, 20.0], scale=uneven))
        e.apply_transforms([made[f"applied {what}"]], what)
        e.transform_object(made[f"applied {what}"], move=[0.05, 0.0, 0.1], turn=[0.0, 0.0, 15.0])
    # what hangs on what: a child of each, some that take only a part
    parents = list(made.items())
    for i, (label, key) in enumerate(parents):
        child = show(f"child of {label}", solid(f"c{i}", 40 + i, size=[0.1, 0.08, 0.06]))
        takes = [[True, True, True], [True, False, False], [False, True, False], [True, True, False]][i % 4]
        e.attach_object([child], key, takes=takes, keep=i % 5 != 4)
        e.transform_object(child, turn=[0.0, 0.0, 20.0])
        made[f"child of {label}"] = child
    grand = show("grandchild", solid("grand", 90, size=[0.05, 0.05, 0.05]))
    e.attach_object([grand], made["child of mesh, uneven scale"])
    e.transform_object(made["mesh, uneven scale"], turn=[0.0, 0.0, 30.0], scale=[1.0, 1.5, 1.0])
    e.transform_object(made["moved"], move=[0.1, 0.0, 0.0], turn=[10.0, 0.0, 0.0], scale=1.1)
    handed = show("handed on at frame 12", solid("handed", 91, size=[0.05, 0.05, 0.05]))
    e.attach_object([handed], made["keyed location"]), e.attach_object([handed], made["field_move"], frame=12.0, from_here=True)
    e.add_light("area", "lamp", position=[0.0, -1.0, 2.0], target=[0.4, -0.4, 0.0])
    e.create_object("rigid_box", name="crate", position=[1.0, -1.0, 0.5])
    for on in ("light:lamp", "crate"):
        k = show(f"child of a {on.split(':')[0]}", solid(f"on_{on[-4:]}", 92 + (on == "crate"), size=[0.05, 0.05, 0.05]))
        e.attach_object([k], on)
    e.add_empty("empty", at=[0.5, -0.5, 0.2])
    # stored by the old app and read by nothing: they must move nothing. Shapes never had them, only simulated boxes
    for i, values in enumerate(({"delta_location": [1.0, 2.0, 3.0], "delta_rotation": [10.0, 20.0, 30.0], "delta_scale": [2.0, 2.0, 2.0]},
                                {"lock_location": [True, True, True], "lock_rotation": [True, False, True], "lock_scale": [False, True, False]},
                                *({"rotation_mode": m} for m in ("XZY", "YXZ", "YZX", "ZXY", "ZYX", "QUATERNION", "AXIS_ANGLE")))):
        e.create_object("rigid_box", name=f"stored_only_{i}", position=[round(0.3 * i - 1.0, 3), -2.0, 0.5], rotation=[15.0, 30.0, 45.0])
        e.set_object_props(f"stored_only_{i}", values)
    # groups in groups, and what they switch off
    e.group_objects([made["moved"]], "outer"), e.group_objects([made["lone solid"]], "inner", inside="outer")
    e.group_objects([made["join"]], "hidden group"), e.set_group("hidden group", view=False)
    e.group_objects([made["field_move"]], "not picked"), e.set_group("not picked", pick=False)
    e.show_object(made["pivot off its middle"], view=False), e.show_object(made["keyed pivot"], render=False)
    return e


def constraints() -> Engine:
    """One object for each constraint, on a target that moves and turns, and some with more than one."""
    e = Engine()
    e.new_scene()

    def thing(name, x, y, size=(0.2, 0.12, 0.08), turn=(0.0, 0.0, 0.0)):
        e.create_node("box_mesh", f"{name}_box", {"size": list(size), "center": [0.0, 0.0, 0.0]})
        e.create_node("transform_geometry", name, {"translate": [round(x, 3), round(y, 3), 0.3], "rotate": list(turn)})
        e.connect(f"{name}_box", "geometry", name, "geometry"), e.set_node_flag(name, "display")
        return SO.of_node(e.scene.graph, name) or name

    target = thing("target", 0.4, -1.0, turn=(10.0, 20.0, 30.0))
    e.set_node_param("target", "scale", [1.5, 1.5, 1.5])
    for ch, a, b in (("translate.x", 0.4, 1.6), ("translate.z", 0.3, 0.9), ("rotate.z", 30.0, 120.0)):
        e.set_keyframe("target", ch, 0, a, "linear"), e.set_keyframe("target", ch, 30, b, "smooth")
    e.create_node("curve_shape", "road", {"shape": "circle", "radius": 1.0, "position": [0.0, 0.5, 0.1]})
    e.set_node_flag("road", "display")
    road = SO.of_node(e.scene.graph, "road") or "road"
    cases = [(t, {}) for t in ("copy_location", "copy_rotation", "copy_scale", "copy_transforms", "limit_distance", "floor", "track_to", "damped_track", "locked_track")]
    cases += [("copy_location", {"use_x": False, "invert_y": True, "add_own": True}), ("copy_location", {"influence": 0.35}), ("copy_rotation", {"use_z": False, "invert_x": True}),
              ("copy_rotation", {"add_own": True, "influence": 0.6}), ("copy_scale", {"power": 2.0, "add_own": True}), ("copy_transforms", {"influence": 0.5}),
              ("limit_distance", {"distance": 0.6, "clamp_region": "on_surface"}), ("limit_distance", {"distance": 3.0, "clamp_region": "outside"}), ("floor", {"side": "-x", "gap": 0.1})]
    cases += [("track_to", {"track_axis": a, "up_axis": u}) for a, u in (("x", "z"), ("-z", "y"), ("z", "x"))] + [("track_to", {"target_z": True, "influence": 0.5})]
    cases += [("damped_track", {"track_axis": "z", "influence": 0.5}), ("locked_track", {"track_axis": "x", "lock_axis": "y"})]
    cases += [("limit_location", {"use_min_x": True, "min_x": 0.5, "use_max_z": True, "max_z": 0.2}), ("limit_rotation", {"use_max_z": True, "max_z": 20.0, "use_min_y": True, "min_y": 15.0}),
              ("limit_scale", {"use_max": True, "most": 0.7}), ("limit_scale", {"use_min": True, "least": 1.7, "influence": 0.5})]
    cases += [("follow_path", v) for v in ({"frames": 48.0}, {"frames": 30.0, "ease": "ease", "offset": 5.0, "follow_curve": False}, {"fixed_position": True, "offset_factor": 0.3, "forward_axis": "x"},
                                           {"frames": 10.0, "clamp": False, "ease": "ease_in"}, {"frames": 40.0, "ease": "ease_out", "place_offset": [0.0, 0.1, 0.2]})]
    cases += [("lag", {"frames": 8.0}), ("lag", {"frames": 4.0, "turn": False}), ("spring", {"frames": 10.0}), ("spring", {"frames": 6.0, "damping": 0.6, "place": False})]
    for i, (kind, values) in enumerate(cases):
        k = thing(f"{kind}_{i}", 0.5 * (i % 9) - 2.0, 1.0 + 0.5 * (i // 9), turn=(5.0 * i % 40, 0.0, 12.0 * i % 90))
        if kind in ("lag", "spring"):
            e.attach_object([k], target)
        e.add_constraint([k], kind, {"follow_path": road}.get(kind, "" if kind.startswith("limit_") and kind != "limit_distance" or kind in ("lag", "spring") else target), values=values)
    for i, moves in enumerate(("hinge", "slider", "piston", "ball")):
        k = thing(f"joint_{moves}", 0.6 * i - 1.0, -2.0, turn=(0.0, 10.0, 0.0))
        got = e.joint_objects(k, target, moves=moves, axis=[0.3, 0.2, 1.0])
        row = e.object_constraints(k)["constraints"][-1]
        del got
        e.set_constraint(k, row["id"], {"value": 25.0 if moves in ("hinge", "ball") else 0.15, **({"value_2": 10.0, "value_3": -20.0} if moves == "ball" else {"value_2": 0.1} if moves == "piston" else {})})
    two = thing("two of them", 1.5, 2.8)
    e.add_constraint([two], "copy_location", target, values={"influence": 0.5}), e.add_constraint([two], "track_to", target)
    other = thing("the other order", 1.5, 3.2)
    e.add_constraint([other], "track_to", target), e.add_constraint([other], "copy_location", target, values={"influence": 0.5})
    muted = thing("muted", 1.0, 2.8)
    e.add_constraint([muted], "copy_location", target, values={"mute": True})
    keyed = thing("influence keyed", 0.5, 2.8)
    e.add_constraint([keyed], "copy_location", target)
    row = e.object_constraints(keyed)["constraints"][-1]["id"]
    e.set_constraint(keyed, row, {"influence": 0.0}, frame=0.0), e.set_constraint(keyed, row, {"influence": 1.0}, frame=30.0)
    chain = thing("follows one that follows", 0.0, 2.8)
    e.add_constraint([chain], "copy_location", keyed, values={"add_own": True})
    return e


def bricks() -> Engine:
    """A shape turned into blocks, cut and sculpted, with a second state from frame 12 on."""
    e = Engine()
    e.new_scene()
    e.create_node("field_box", "box", {"size": [0.4, 0.3, 0.2]})
    e.bricks_from_field("box", "rock", resolution=24)
    first = e.list_bricks()[0]["store"]
    e.brick_edit("rock", {"kind": "sphere", "centre": [0.2, 0.15, 0.1], "radius": 0.12}, "subtract", blend=0.02)
    second = e.brick_stroke("rock", [[-0.15, 0.0, 0.1], [0.05, 0.05, 0.1]], radius=0.05, strength=0.02)["store"]
    e.set_brick_frames("rock", [[0, first], [12, second]])
    return e


def prop() -> Engine:
    """What `references` uses twice."""
    e = Engine()
    e.new_scene()
    e.create_node("field_cylinder", "post", {"radius": 0.05, "height": 0.6, "center": [0.0, 0.0, 0.3]})
    e.set_node_flag("post", "display")
    e.create_object("rigid_box", name="crate", position=[0.3, 0.3, 0.5], density=500.0)
    return e


def references(folder: Path) -> Engine:
    e = Engine()
    e.new_scene()
    e.create_node("box_mesh", "floor", {"size": [3.0, 3.0, 0.1], "center": [0.0, 0.0, -0.05]})
    e.set_node_flag("floor", "display")
    e.save_scene(str(folder / "references.orrun"))
    e.add_reference("left", "prop.orrun", translate=[-1.0, 0.0, 0.0])
    e.add_reference("right", "prop.orrun", payload=True, translate=[[0, [1.0, 0.0, 0.0]], [24, [1.0, 1.0, 0.0]]], scale=1.5)
    e.set_node_param("left:post", "radius", 0.08)
    return e


def asset() -> Engine:
    """Two copies of a node asset with settings of their own, a subnet, and a zone."""
    e = Engine()
    e.new_scene()
    for kind, name, params in (("grid", "ground", {"size": [2.0, 2.0, 0.0], "rows": 3, "columns": 3}), ("scatter", "spread", {"count": 20, "seed": 3}),
                               ("transform_geometry", "lift", {"translate": [0.0, 0.0, 0.5]}), ("point_noise", "shake", {"strength": 0.1})):
        e.create_node(kind, name, params)
    for a, b in (("ground", "spread"), ("spread", "lift"), ("lift", "shake")):
        e.connect(a, "geometry", b, "geometry")
    made = e.create_asset(["spread", "lift"], "Lifted scatter", help="Scatter points and lift them", save=False)
    e.create_node(made["type"], "second", {"count": 7, "translate": [0.0, 0.0, 1.0]})
    e.connect("ground", "geometry", "second", "geometry")
    e.create_node("merge_geometry", "both")
    e.connect("shake", "geometry", "both", "geometry"), e.connect("second", "geometry", "both", "geometry")
    e.create_subnet(["shake"], "Shaken")
    e.set_node_flag("both", "display")
    return e


MADE = {"places": places, "constraints": constraints, "bricks": bricks, "prop": prop, "references": references, "asset": asset}


def main(what: str, to: str, *scenes: str) -> None:
    if what == "make":
        folder = Path(to).resolve()
        folder.mkdir(parents=True, exist_ok=True)
        os.chdir(folder)
        for name, make in MADE.items():
            (make(folder) if name == "references" else make()).save_scene(str(folder / f"{name}.orrun"))
    else:
        where(Path(to), list(scenes))


if __name__ == "__main__":
    main(*sys.argv[1:])
