# SPDX-License-Identifier: GPL-3.0-or-later
"""Writes down what the old app's nodes answer with other settings, real and wrong things wired in, and at other frames. Run by
the old app's own Python, from this folder:

    python cases.py OUT TYPES.txt [NAME...]     TYPES.txt names the node types, one a line; NAME picks some of them

Each case is a small graph: the nodes of `sources` (written to OUT/sources.json, with what each holds in OUT/sources.jsonl)
and the node under test, `it`. README.md says how to read them. Which settings are tried is worked out here, not by hand: every
choice, both sides of every switch, two values of each number and the texts of TEXTS. A setting often does nothing until another
one is changed, so when an answer stays the same the other choices are tried until one makes it matter."""

import json
import math
import multiprocessing
import os
import struct
import sys
import time
import zlib
from pathlib import Path

os.environ.setdefault("ORRUNFX_ASSET_DIR", "/tmp/old-app-assets")

import export
import orrunfx_core  # noqa: F401, without it the old app goes on, and every case of Point Code would become a refusal
import numpy as np
from export import answer, number, write
from objects import rays
from orrunfx.core import instances, looks
from orrunfx.core import nodegraph as G
from orrunfx.core import value_use
from orrunfx.core import values as V
from orrunfx.core.commands import Engine
from orrunfx.core.geometry import Geometry
from orrunfx.fields.model import FieldModel

export.SECONDS = 60
FILES = Path(__file__).resolve().parent / "files"
VIEW = {"eye": [2.0, -3.0, 1.5], "target": [0.1, 0.0, 0.3], "up": [0.0, 0.0, 1.0], "fov": 40.0, "width": 1920, "height": 1080}


# -- the small files some nodes read -----------------------------------------------------------------------------------------
def files() -> None:
    FILES.mkdir(exist_ok=True)
    (FILES / "words.txt").write_bytes("Red fox, blue fox\r\nüber line".encode())
    (FILES / "count_0001.txt").write_bytes(b"one")
    (FILES / "count_0024.txt").write_bytes(b"twenty-four")
    chunk = lambda k, d: struct.pack(">I", len(d)) + k + d + struct.pack(">I", zlib.crc32(k + d))  # noqa: E731
    rgba = [[(40 * x, 60 * y, 255 - 50 * x, 255 - 60 * y) for x in range(5)] for y in range(4)]
    (FILES / "picture.png").write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 5, 4, 8, 6, 0, 0, 0))
                                        + chunk(b"IDAT", zlib.compress(b"".join(b"\0" + bytes(v for p in row for v in p) for row in rgba))) + chunk(b"IEND", b""))  # fmt: skip
    t = np.arange(8000) / 8000.0
    left = 0.5 * np.sin(2 * np.pi * 220.0 * t) * t
    right = 0.4 * np.sin(2 * np.pi * 1500.0 * t) * (1.0 - t)
    data = np.round(np.stack([left, right], 1) * 32767).astype("<i2").tobytes()
    (FILES / "tones.wav").write_bytes(b"RIFF" + struct.pack("<I", 36 + len(data)) + b"WAVEfmt " + struct.pack("<IHHIIHH", 16, 1, 2, 8000, 32000, 4, 16) + b"data" + struct.pack("<I", len(data)) + data)
    (FILES / "lamp.ies").write_text("IESNA:LM-63-2002\n[TEST] made for testing\nTILT=NONE\n1 1000 1 5 3 1 2 0 0 0\n1 1 50\n0 22.5 45 67.5 90\n0 45 90\n"
                                    "1000 900 600 200 0\n1000 800 500 100 0\n1000 700 300 50 0\n")  # fmt: skip


# -- what is wired in --------------------------------------------------------------------------------------------------------
def by_number(name: str, values: list) -> str:
    """Point code that gives point k the k-th value."""
    return "\n".join(f"if index == {k}: @{name} = {v}" for k, v in enumerate(values))


TAME = {"na": [0.0, 0.1, 0.25, 0.4, 0.5, 0.6, 0.75, 0.9, 1.0, 1.3, 1.7, 2.0], "nb": [1.0, 0.8, 0.3, 0.65, 0.5, 1.2, 0.05, 0.45, 2.0, 0.7, 1.1, 0.2],
        "nc": [0.5, 0.2, 0.9, 0.35, 1.5, 0.15, 0.6, 1.0, 0.25, 0.8, 0.4, 0.7], "i": [0, 1, 2, 3, 2, 1, 0, 1, 1, 3, 5, 2]}  # fmt: skip
HARD = {"ha": [0.0, -0.5, 0.5, -1.0, 1.0, 1.5, -1.5, 2.5, -2.5, 3.7, -7.25, 12345.678], "hb": [0.0, 1.0, -1.0, 0.5, 3.0, -0.5, 2.0, -2.5, 1.0, -3.0, 2.25, 0.001],
        "hc": [0.0, 2.0, 1.0, 0.25, 0.0, 0.5, -1.0, 0.1, 3.0, 1.0, 0.75, 10.0]}  # fmt: skip
SOURCES: dict[str, tuple[str, dict]] = {
    # geometry: a bent sheet of 12 points and 6 faces with attributes of every kind, on points and on faces
    "flat": ("grid", {"size": [1.2, 0.9, 0.0], "rows": 3, "columns": 4, "center": [0.1, -0.05, 0.2]}),
    "bent": ("point_code", {"code": "\n".join(["@P.z += 0.15 * sin(@P.x * 5) + 0.1 * @P.y", "@Cd = vec(0.2 + 0.06 * index, 0.9 - 0.07 * index, 0.5)",
                                               "@pscale = 0.3 + 0.05 * index", "@v = vec(0.1 * index, 0.5, -0.2)", *(by_number(k, v) for k, v in TAME.items())])}),
    "harder": ("point_code", {"code": "\n".join(by_number(k, v) for k, v in HARD.items())}),
    "faced": ("attribute_randomize", {"element": "prim", "name": "density", "min": [0.0, 0.0, 0.0], "max": [2.0, 1.0, 1.0], "seed": 5}),
    "worded": ("attribute_create", {"element": "point", "name": "text", "type": "string", "text": "fox"}),
    "material": ("attribute_create", {"element": "prim", "name": "material", "type": "string", "text": "steel", "group": "0-3"}),
    "sheet": ("group_create", {"element": "point", "name": "left", "mode": "numbers", "numbers": "0-2 5 9"}),
    "clashing": ("attribute_create", {"element": "point", "name": "pscale", "type": "string", "text": "wide"}), "worded_corners": ("attribute_create", {"element": "vertex", "name": "text", "type": "string", "text": "corner"}),
    "worded_all": ("attribute_create", {"element": "detail", "name": "text", "type": "string", "text": "whole"}),
    "crated": ("scatter", {"count": 6, "seed": 2}), "crate": ("box_mesh", {"size": [0.6, 0.4, 0.3], "center": [0.1, 0.05, 0.2]}),
    "solid": ("transform_geometry", {"rotate": [10.0, 20.0, 30.0]}),
    "ball": ("sphere_mesh", {"radius": 0.3, "rows": 5, "columns": 6, "center": [0.05, 0.0, 0.25]}),
    "moving": ("point_code", {"code": "@P += vec(0.1 * time, 0.02 * frame, 0.3 * sin(time * 3) * @P.x)"}),
    "ring": ("curve_shape", {"shape": "circle", "radius": 0.5, "points": 9, "axis": [0.2, 0.1, 1.0]}),
    "spiral": ("curve_shape", {"shape": "spiral", "radius": 0.4, "inner": 0.1, "height": 0.3, "turns": 1.5, "points": 12, "position": [0.3, 0.2, 0.0]}),
    "stick": ("line", {"origin": [-0.5, -0.2, 0.1], "direction": [1.0, 0.5, 0.2], "length": 0.9, "points": 4}),
    "zigzag": ("point_code", {"code": "@P.y += where(index % 2 == 0, 0.1, -0.1)\n@na = 0.25 * index\n@i = index\n@pscale = 0.5 + 0.1 * index\n@group = floor(index / 2)"}),
    "curves": ("merge_geometry", {}),
    "dots": ("curve_to_points", {}),
    "parts": ("merge_geometry", {}),
    "copies": ("instance_on_points", {"seed": 3, "random_turn": 90.0, "random_size": 0.3, "scale": [0.2, 0.2, 0.2]}),
    "told": ("attribute_create", {"element": "detail", "name": "about", "type": "float", "value": [0.7, 0.0, 0.0]}), "nested": ("instance_on_points", {"scale": [0.5, 0.5, 0.5]}),
    "letters": ("text_shape", {"text": "Ab c", "size": 0.3, "make": "faces", "smooth": 2}),
    "nothing": ("blast", {"element": "point", "group": "0-11"}),
    "fog": ("volume_from_shape", {"make": "both", "voxel": 0.15}),
    "steps": ("value_math", {"operation": "multiply_add", "b": 0.75, "c": 0.1}), "numbers": ("list_make", {"count": 5}),
    # shapes
    "plain": ("field_box", {"size": [0.6, 0.4, 0.3]}),
    "fbox": ("field_box", {"size": [0.6, 0.4, 0.3], "corner_radius": 0.03, "center": [0.05, 0.0, 0.1], "rotation": [0.0, 10.0, 20.0]}),
    "fball": ("field_sphere", {"radius": 0.2, "center": [0.3, 0.1, 0.15]}),
    "fpost": ("field_cylinder", {"radius": 0.1, "height": 0.9, "center": [-0.1, 0.05, 0.1]}),
    "fpart": ("field_material", {}), "notch": ("field_boolean", {"mode": "subtract"}),
    "ppart": ("field_material", {"material": "concrete"}), "fmoving": ("field_move", {"end": [0.5, 0.2, 0.1], "turn": [0.0, 0.0, 90.0], "seconds": 2.0}),
    "fcurve": ("field_spline", {}),
    "frig": ("rig", {}),
    # values
    "pos": ("value_position", {}), "clock": ("value_time", {}),
    **{f"v{k}": ("value_attribute", {"name": k}) for k in (*TAME, *HARD, "v", "Cd", "uv")},
    "whole": ("value_round", {}), "whole2": ("value_round", {}), "yes": ("value_compare", {"operation": "greater_than", "than": 0.45}), "yes2": ("value_compare", {"operation": "less_than", "than": 0.7}),
    "three": ("value_vector_math", {"operation": "add", "b": [0.3, -0.2, 0.5]}), "hard3": ("value_combine", {}), "hard3b": ("value_combine", {}),
    "turn": ("value_rotation", {"from": "euler"}), "turn2": ("value_rotation", {"from": "axis_angle", "axis": [0.3, 1.0, 0.2], "angle": 40.0}),
    "mat": ("value_transform", {"scale": [1.2, 0.8, 1.5]}), "mat2": ("value_transform", {"move": [0.1, 0.2, -0.3], "turn": [20.0, 0.0, 45.0]}),
    "swing": ("value_math", {"operation": "sine"}), "swung": ("value_transform", {"scale": [1.1, 0.9, 1.0]}), "fa": ("function_input", {"name": "a"}), "fb": ("function_input", {"name": "b"}), "func": ("value_math", {"operation": "multiply_add", "c": 0.25}),
    # the rest
    "fox": ("text_text", {"text": "Red fox, blue fox"}), "sheep": ("text_text", {"text": "fox"}), "word": ("text_text", {"text": "Cd"}), "text_path": ("text_text", {"text": "FILES/words.txt"}), "picture_path": ("text_text", {"text": "FILES/picture.png"}), "tick": ("text_from_number", {"decimals": 1}),
    "pack": ("bundle_put", {"name": "wheel_1"}), "pack2": ("bundle_put", {"name": "car/door"}), "paint": ("look_surface", {}), "layer": ("paint_fill", {}), "box": ("rigid_box", {}), "solver": ("rigid_solver", {}), "glassy": ("look_lobe", {"kind": "glass"}), "wavy": ("value_noise", {"scale": 3.0}),
}  # fmt: skip
WIRES = """flat.geometry bent.geometry, bent.geometry harder.geometry, harder.geometry faced.geometry, faced.geometry worded.geometry, worded.geometry material.geometry,
material.geometry sheet.geometry, crate.geometry solid.geometry, crate.geometry crated.geometry, sheet.geometry moving.geometry, stick.geometry zigzag.geometry, ring.geometry curves.geometry, zigzag.geometry curves.geometry,
spiral.geometry curves.geometry, zigzag.geometry dots.geometry, solid.geometry parts.geometry, sheet.geometry parts.geometry, ball.geometry parts.geometry, dots.geometry copies.points, solid.geometry copies.things,
stick.geometry copies.things, flat.geometry told.geometry, flat.geometry clashing.geometry, flat.geometry worded_corners.geometry, flat.geometry worded_all.geometry, dots.geometry nested.points, copies.geometry nested.things, flat.geometry nothing.geometry, ball.geometry fog.geometry, pos.index steps.a, steps.value numbers.value, fbox.field fpart.field, plain.field fmoving.field, fbox.field frig.field, plain.field ppart.field, plain.field notch.a, fpost.field notch.b, vi.number whole.value, vhb.number whole2.value,
vna.number yes.a, vnb.number yes2.a, pos.position three.a, vha.number hard3.x, vhb.number hard3.y, vhc.number hard3.z, vhb.number hard3b.x, vhc.number hard3b.y, vha.number hard3b.z, vv.vector turn.euler, pos.position mat.move, turn.value mat.turn,
clock.seconds swing.a, swing.value swung.move, fa.value func.a, fb.value func.b, clock.frame tick.value, vna.number pack.value, fox.text pack.text, sheet.geometry pack2.geometry, pack.bundle pack2.bundle, box.objects solver.objects"""  # noqa: E501
LINKS = [(a.split(".")[0], a.split(".")[1], b.split(".")[0], b.split(".")[1]) for a, b in (w.split() for w in WIRES.replace("\n", " ").split(", "))]
VALUES = {"number": ["vna.number", "vnb.number", "vnc.number"], "integer": ["whole.value", "whole2.value"], "vector": ["pos.position", "three.value", "vv.vector"], "colour": ["vCd.colour", "vv.colour"],
          "rotation": ["turn.value", "turn2.value"], "yes/no": ["yes.value", "yes2.value"], "matrix": ["mat.matrix", "mat2.matrix"], "any": ["vna.number", "vnb.number", "vnc.number"]}  # fmt: skip
OTHERS = {"geometry": ["sheet.geometry", "solid.geometry"], "field": ["fbox.field", "fball.field"], "text": ["fox.text", "sheep.text"], "bundle": ["pack2.bundle"], "shader": ["paint.shader", "glassy.shader"],
          "layers": ["layer.layers"], "solver": ["solver.state"], "objects": ["box.objects"]}  # fmt: skip
ANY = {"vectors": ["pos.position", "three.value", "vv.vector"], "matrices": ["mat.matrix", "mat2.matrix"], "yes or no": ["yes.value", "yes2.value"], "whole numbers": ["whole.value", "whole2.value"]}

# what goes into an input by its name, when its kind does not say enough: a type's own, then every type's
INTO: dict[str, dict[str, object]] = {
    "*": {"curve:geometry": "stick.geometry", "target": "ball.geometry", "things": ["solid.geometry", "ball.geometry"], "source": "ball.geometry", "sides": None, "group": "whole.value", "steps": None, "shape": "ball.geometry"},
    "blast": {}, "attribute_transfer": {"index": None}, "curve_sample": {"target": "curves.geometry", "curve": "whole.value"}, "curve_tube": {"geometry": "zigzag.geometry", "outline": None},
    **{k: {"geometry": "curves.geometry"} for k in ("curve_resample", "curve_trim", "curve_to_points", "curve_fillet", "curve_reverse", "curve_normal")},
    "curve_from_edges": {"geometry": "solid.geometry", "where": None}, "curve_make": {"geometry": "sheet.geometry", "where": None}, "edge_paths_curves": {"next": None}, "edge_paths_on": {"next": None},
    **{k: {"geometry": "copies.geometry"} for k in ("copies_vary", "instance_realize", "instance_set_transform", "instance_to_points", "instance_transform")},
    "instance_split": {"geometry": "parts.geometry"}, "text_along_curve": {"geometry": "letters.geometry", "curve": "spiral.geometry", "start": "swing.value", "up": None}, "text_from_points": {"geometry": "sheet.geometry", "index": "clock.frame"},
    "instance_on_points": {"points": "dots.geometry", "rotation": "turn.value", "scale": None}, "copies_on_parts": {"shape": "sheet.geometry", "where": None, "scale": None}, "copies_array": {"curve": "curves.geometry"},
    "merge_geometry": {"geometry": ["sheet.geometry", "curves.geometry", "nothing.geometry"]}, "shape_join": {"where": None, "group": None}, "shape_hull": {"geometry": "parts.geometry"}, "shape_bounds": {"geometry": "solid.geometry"},
    "shape_repeat": {"where": None}, "shape_sort": {"where": None}, "hold_frames": {"geometry": "moving.geometry"}, "shading_normals": {"geometry": "ball.geometry", "from": "solid.geometry", "where": None},
    "field_boolean": {"b": ["fball.field", "fpost.field"]}, "field_curve": {"geometry": "zigzag.geometry"}, "field_curve_deform": {"field": "fpost.field", "curve": "fcurve.field"}, "field_profile": {"geometry": "ring.geometry"},
    "field_copy_to_points": {"field": "fball.field", "points": "dots.geometry"}, "field_inside": {"field": "fpart.field"}, "field_filter": {"field": "notch.field"}, "field_mirror": {"across": None}, "field_shrinkwrap": {"field": "fball.field", "target": "fbox.field"},
    "scene_bone": {"field": "frig.field", "bone": None}, "function_use": {"function": "func.value"}, "function_repeat": {"function": "func.value", "start": "vna.number"}, "near_uv": {"target": "sheet.geometry", "uv": "vuv.vector"},
    "near_index": {"target": "sheet.geometry"}, "volume_info": {"target": "fog.geometry"}, "volume_sample": {"target": "fog.geometry", "value": None, "voxel": None}, "volume_slope": {"target": "fog.geometry", "value": None},
    "list_of": {"values": ["clock.frame", "swing.value"], "texts": None, "lists": "numbers.list"}, "list_make": {"value": "steps.value"}, "text_join": {"texts": ["fox.text", "sheep.text"], "list": None},
    "text_format": {"form": None, "a": "clock.frame", "b": "swing.value", "c": None, "d": None, "texts": ["fox.text", "sheep.text"]}, "text_from_number": {"value": "clock.frame"}, "text_number": {"text": None}, "text_file": {"file": None},
    "text_change": {"with": None}, "text_split": {"at": None}, "text_tags": {"filter": None, "tags": None}, "text_shape": {"text": None, "size": None}, "value_image": {"image": None}, "value_image_info": {"image": None}, "value_sound": {"file": None, "seconds": None},
    "value_code": {"code": None}, "value_integer_math": {"a": "hard3.value", "b": "hard3b.value", "c": "whole.value"}, "value_attribute": {"name": None}, "value_store": {"name": None, "value": "vCd.colour"}, "value_group": {"name": None}, "shape_name": {"name": None}, "material_info": {"material": None}, "bundle_take": {}, "bundle_put": {"geometry": "solid.geometry"},
    "bundle_join": {"bundles": ["pack.bundle", "pack2.bundle"]}, "foreach_begin": {"objects": None}, "repeat_begin": {"objects": None}, "sim_begin": {"objects": None}, "text_names": {"geometry": "sheet.geometry"}, "value_rotation": {"start": "turn.value"},
    "value_position_set": {"position": None, "offset": "vv.vector"}, "field_paint": {"layers": "layer.layers"}, "text_warning": {"message": None, "show": None}, "value_choose": {"seventh": None, "eighth": None}, "curve_info": {"step": None},
    "function_input": {"unwired": None}, "value_time": {}, "look_bump": {"height": "three.value", "normal_map": None}, "look_output": {"geometry": "sheet.geometry", "where": None}, "near_blur": {"times": None}, "copy_to_points": {"geometry": "dots.geometry"}, "point_remap": {},
}  # fmt: skip
# settings a type starts from here, so that it has something to do; every case names them
SPLINE = [{"co": [-0.3, 0.0, 0.0], "handle": "vector", "radius": 1.0, "tilt": 0.0}, {"co": [-0.1, 0.15, 0.1], "handle": "auto", "radius": 1.5, "tilt": 30.0, "weight": 2.0},
          {"co": [0.1, -0.1, 0.0], "handle": "auto", "radius": 0.7, "tilt": 0.0}, {"co": [0.3, 0.1, 0.05], "handle": "vector", "radius": 1.0, "tilt": 0.0}]  # fmt: skip
LATTICES = {n: json.dumps([[0.03 * (i % 3 - 1), 0.02 * (i % 2), 0.05 * (i % 4 == 1)] for i in range(n)]) for n in (12, 18, 27, 36)}
MOVED = {"end": [0.5, 0.2, 0.1], "turn": [0.0, 0.0, 90.0], "seconds": 1.5}
BASE: dict[str, dict] = {
    "field_to_mesh": {"resolution": 20}, "field_paint": {"resolution": 32, "detail": 32}, "attribute_promote": {"from": "prim"}, "point_remap": {"source": "na"}, "point_math": {"attribute": "pscale"}, "bundle_take": {"name": "wheel_1"}, "blast": {"group": "0-3"},
    "text_from_points": {"name": "text"}, "field_edge_bevel": {}, "attribute_delete": {"names": "Cd"}, "scatter": {"count": 40}, "copies_array": {"count": 4}, "material_info": {"material": "steel"}, "text_change": {"find": "fox", "with": "hen"},
    "text_number": {"text": "-12.5 kg"}, "text_tags": {"filter": "wood+wet", "tags": "wood,wet"}, "text_split": {"at": ","}, "value_image": {"image": "FILES/picture.png"}, "value_image_info": {"image": "FILES/picture.png"},
    "value_ies": {"file": "FILES/lamp.ies"}, "value_sound": {"file": "FILES/tones.wav", "size": "1024"}, "text_file": {"file": "FILES/words.txt"}, "function_repeat": {"times": 3}, "field_texture_displace": {"amplitude": 0.03}, "text_shape": {"text": "Ab\nc d", "smooth": 2},
    "value_curve": {"curve": "0,0 0.3,0.7 1,1"}, "value_ramp": {"ramp": "0: 0 0.1 0.2, 0.4: 1 0.5 0, 1: 0.2 0.3 1"}, "near_uv": {"map": "uv"}, "text_format": {"form": "{a:.0f} {} {b:.2f} {}"}, "near_cluster": {"distance": 0.45}, "shape_join": {"distance": 0.31},
    "text_names": {}, "field_nurbs_surface": {"thickness": 0.02, "shape": "tube"}, "field_filter": {"cell": 0.03}, "field_morph": {"detail": 32, "amount": 0.4}, "field_simple_deform": {"angle": 40.0}, "value_choose": {}, "attribute_transfer": {"names": "density uv"}, "scene_bone": {},
    "text_warning": {}, "field_parts": {}, "sim_begin": {"start": 0}, "field_lattice_deform": {}, "field_spline": {"points": json.dumps(SPLINE)}, "field_inside": {"spacing": 0.08, "size": 0.02}, "field_move": MOVED, "geometry_move": MOVED,
}  # fmt: skip
NET = {"points": [[0.2 * u, 0.2 * v, 0.1 * ((u * v) % 3), 1.0 + 0.5 * (u == v)] for v in range(4) for u in range(4)], "nu": 4, "nv": 4, "order_u": 3, "order_v": 3, "knots_u": [0, 0, 0, 1, 2, 2, 2], "knots_v": [0, 0, 0, 1, 2, 2, 2]}
LASSO = [[-0.1, -0.1], [0.1, -0.1], [0.12, 0.05], [0.0, 0.02], [-0.05, 0.12]]
GROUPS = ["left", "0-4", "!left", "1 3 5-9:2"]
TEXTS: dict[str, dict[str, list[str]]] = {
    "*": {"group": GROUPS, "name": ["pscale", "own_name"]},
    "attribute_create": {"name": ["pscale", "own_name", "Cd"], "text": ["", "some words"]}, "attribute_delete": {"names": ["Cd", "n* v", "* ^P"]}, "attribute_promote": {"name": ["density", "pscale", "uv"]}, "attribute_transfer": {"names": ["density", "* ^density", "u*"]},
    "bundle_names": {"like": ["wheel*", "nobody"]}, "bundle_put": {"name": ["wheel_1", "car/hood"]}, "bundle_take": {"name": ["wheel_1", "car/door", "car", "nobody"]}, "copy_to_points": {"group": ["0-2"]},
    "field_lattice_deform": {"offsets": ["LATTICE"]}, "field_nurbs_surface": {"net": [json.dumps(NET)]}, "field_outline": {"points": [json.dumps(LASSO), json.dumps(LASSO[::-1])]}, "field_spline": {"points": [json.dumps(SPLINE), json.dumps(SPLINE[:2])],
    "knot_vector": ["[0, 0, 0, 1, 1, 2, 2, 2]"], "shape": ["[[-0.03, -0.01], [0.03, -0.01], [0.0, 0.03]]"]}, "field_texture_displace": {"image": ["FILES/picture.png"]}, "field_edge_bevel": {"edits": ["BEVEL"]}, "field_parts": {"parts": ["PARTS"]}, "field_paint": {"show_layer": ["layer"]},
    "foreach_begin": {"attribute": ["i", "material", "density"]}, "function_input": {"name": ["b"]}, "function_repeat": {"name": ["a", "b"], "count": ["i", "b"]}, "function_use": {"names": ["a b", "b a"]}, "group_create": {"name": ["left", "right"], "numbers": ["3", "0-9:3 11"], "attribute": ["na", "Cd"]},
    "list_make": {"name": ["value", "x"]}, "list_of": {"name": ["value", "x"]}, "material_change": {"old": ["steel", "oak"], "new": ["glass", "oak"]}, "material_info": {"material": ["steel", "glass", "nobody"]}, "near_uv": {"map": ["uv", "Cd"]},
    "point_code": {"code": ["@P = @P * $a + vec($b, $c, $d)", "@new = length(@P)\nif @new > 0.4:\n    @Cd = vec(1, 0, 0)\nelse:\n    @pscale *= 2"]}, "point_math": {"attribute": ["pscale", "Cd", "P"], "other": ["na", "nb"], "result": ["out", "Cd"]}, "point_noise": {"attribute": ["P", "pscale", "fresh"]},
    "point_remap": {"source": ["na", "v"], "result": ["Cd", "pscale", "glow"]}, "scatter": {"group": ["0-2"]}, "scene_bone": {"bone": ["fbox", "nobody"]}, "shape_name": {"name": ["part", "door"]}, "text_change": {"text": ["Red fox, blue fox", "  über  STRASSE  "], "find": ["fox", "x"], "with": ["hen", ""]},
    "text_file": {"file": ["FILES/words.txt", "FILES/count_####.txt"]}, "text_find": {"text": ["Red fox, blue fox", ""], "find": ["fox", "FOX", ""]}, "text_format": {"form": ["{a:04} of {b}", "{} and {}, {{{0}}}", "{a:x}|{0:>4}|{a:+}", "n\\t{b:.3f}", "{b:.1%}", "{a:e}"]},
    "text_from_points": {"name": ["text", "pscale"]}, "text_join": {"between": [", ", "\\n"], "name": ["text", "says"]}, "text_number": {"text": ["-12.5 kg", "ff", "1e3", "0x1F", "", "7,5", "  42"]},
    "text_shape": {"text": ["Hi [b]bo[/b] [i]it[/i]", "AVA To\\nfi", "", "1 2 3 4 5 6 7 8"], "font": ["Cinzel", "Rajdhani", "EB Garamond"], "bold_font": ["Cinzel"], "italic_font": ["Cinzel"], "both_font": ["Cinzel"]}, "text_split": {"text": ["one,two,,four", "abc", ""], "at": [",", "", "\\n", "o"]},
    "text_tags": {"filter": ["wood+wet", "!broken", "a, b*", "", "c, a+!b"], "tags": ["wood,wet", "broken", "a,b/c", ""]}, "text_text": {"text": ["Hello", "two\\nlines\\tand a tab", "ü 字"]}, "text_warning": {"message": ["Check this", ""]}, "transform_geometry": {"group": ["left", "0-4"]},
    "value_attribute": {"name": ["Cd", "pscale", "nobody", "i"]}, "value_choose": {"menu": ["day, night", "a,b,c,d,e,f"], "pick": ["night", "c"]}, "value_code": {"code": ["out = $a + $b * 2 - $c / 3\nout2 = vec($a, $b, 1)\nout3 = $d", "x = @P.x\nout = 0\nif x > 0:\n    out = noise(@P * 4)\nelse:\n    out = -x"]},
    "value_curve": {"curve": ["0,0 1,1", "0,1 0.5,0.2 1,0.9", "0.2,0.1 0.4,0.9 0.6,0.3 0.8,1"], "red": ["0,1 1,0"], "green": ["0,0.5 1,0.5"], "blue": ["0,0 0.5,1 1,0"]}, "value_group": {"name": ["picked", "left"]}, "value_ies": {"file": ["FILES/lamp.ies", ""]}, "value_image": {"image": ["FILES/picture.png", ""]},
    "value_image_info": {"image": ["FILES/picture.png", ""]}, "value_ramp": {"ramp": ["0: 0 0 0, 1: 1 1 1", "0.2: 1 0 0, 0.21: 0 1 0, 0.9: 0 0 1, 0.5: 1 1 0"]}, "value_sound": {"file": ["FILES/tones.wav", ""]}, "value_store": {"name": ["Cd", "pscale", "own_name"]},
    "volume_info": {"channel": ["density", "distance"]}, "volume_sample": {"channel": ["density", "distance"]}, "volume_slope": {"channel": ["density", "distance"]},
}  # fmt: skip
BAD = ["", "1 bad name!", "nobody", "((", "[[1, 2]", "FILES/none.txt", "FILES/words.txt"]
FIXED = {"field_to_mesh.resolution": [16, 28], "scatter.count": [10, 200], "field_paint.resolution": [16, 48], "field_paint.detail": [16, 32], "function_repeat.times": [1, 4], "repeat_begin.iterations": [1, 4], "foreach_begin.copies": [2, 5], "sim_begin.substeps": [2, 3],
         "sim_begin.start": [3, -2], "field_filter.steps": [1, 3], "field_morph.detail": [24, 40], "field_filter.cell": [0.025, 0.04], "copies_array.count": [2, 7], "copies_array.layers": [2, 3], "copies_array.columns": [2, 3], "instance_realize.levels": [1, 2], "list_make.count": [1, 6],
         "text_shape.smooth": [1, 3], "text_shape.width": [0.8, 1.5], "text_shape.height": [0.7, 1.2], "text_shape.size": [0.5, 2.0], "sphere_mesh.rows": [4, 9], "sphere_mesh.columns": [5, 9], "grid.rows": [2, 7], "grid.columns": [3, 6], "field_nurbs_surface.rows": [5, 7], "field_nurbs_surface.columns": [5, 8],
         "field_lattice_deform.counts": [], "field_radial.count": [3, 7], "field_array.count": [2, 5], "copies_on_parts.every": [2, 3], "value_position.x": [], "hold_frames.step": [3, 7], "hold_frames.start": [2, 5], "text_shape.edge_steps": [1, 3], "value_sound.start": [0.2, 0.6], "value_sound.channel": [1, 2],
         "curve_shape.points": [5, 14], "line.points": [2, 6], "value_blackbody.kelvin": [1800.0, 9000.0], "value_wavelength.nm": [450.0, 620.0], "geometry_move.seconds": [0.5, 2.5], "field_move.seconds": [0.5, 2.5], "geometry_move.start_frame": [-10.0, 6.0], "field_move.start_frame": [-10.0, 6.0],
         "text_from_number.base": [2, 16], "text_number.base": [8, 16], "scene_camera.near": [0.5, 2.0], "scene_camera.far": [5.0, 50.0], "near_blur.times": [2, 4]}  # fmt: skip
VARY = {"vary_move": [0.1, 0.2, 0.05], "vary_scale": 0.4, "vary_turn": [30.0, 20.0, 60.0]}
# what else has to be set before some settings do anything; every setting of the type is also tried under these
UNDER: dict[str, list[dict]] = {
    "copies_vary": [VARY, {"flip_x": 0.5, "flip_y": 0.5, "flip_z": 0.5}], "copies_array": [VARY, {"layout": "circle", "sweep": 0.0}, {"layout": "circle", "by": "distance"}, {"layout": "grid"}, {**VARY, "vary_ends": False}],
    "copies_on_parts": [VARY, {"even": True, "every": 0.2}], "instance_on_points": [{"random_turn": 90.0, "random_size": 0.5}, {"wired": {"points": ["ball.geometry"], "things": ["solid.geometry"]}}], "instance_transform": [{"rotation": [30.0, 0.0, 45.0], "scale": [2.0, 1.0, 1.0]}],
    "field_move": [{"seconds": 0.4}, {"bob": 0.1}, {"face": "turn"}], "geometry_move": [{"seconds": 0.4}, {"bob": 0.1}, {"face": "turn"}],
    "field_outline": [{"cap": 0.006}, {"cap": 0.006, "cap_style": "round"}, {"shape": "lasso", "points": json.dumps(LASSO)}, {"corner_radius": 0.02}, {"corner": 0.02}, {"copies": "ring"}, {"copies": "line"}, {"mirror": "x"}],
    "field_spline": [{"type": "nurbs"}, {"type": "nurbs", "order": 3}, {"type": "nurbs", "knots": "custom", "order": 4}], "field_filter": [{"angle": 40.0, "radius": 0.05}, {"radius": 0.05}, {"filter": "gaussian"}],
    "field_inside": [{"kind": k} for k in ("layers", "ribs", "core")] + [{"spacing": 0.12, "size": 0.01, "wall": 0.02, "wired": {"field": ["ppart.field"]}}], "field_texture_displace": [{"source": "image", "image": "FILES/picture.png", "scale": 0.3}],
    "text_shape": [{"marks": True, "text": "[b]Hi[/] [i]it[/] [b][i]yes[/][/]"}, {"text": "AVA To. LT"}, {"text": "one two three four\\nfive six", "width": 1.6}, {"text": "one two three four five six", "width": 1.6, "height": 1.0}, {"marks": True, "text": "[u]Hi[/] [sc]Small[/] [c2]x[/] [k=0.1]no[/]"}, {"edge": 0.02}, {"marks": True}],
    "point_noise": [{"frame": 10}], "text_from_number": [{"whole": True, "frame": 24}], "value_curve": [{"wired": {"value": ["vCd.colour"]}}], "value_clamp": [{"wired": {"value": ["vha.number"]}}], "value_separate": [{"wired": {"value": ["vCd.colour"]}}],
    "value_compare": [{"operation": "equal", "wired": {"a": ["pos.position"], "b": ["three.value"]}}, {"by": "direction", "wired": {"a": ["pos.position"], "b": ["three.value"]}}, {"wired": {"a": ["vv.colour"], "b": ["vCd.colour"]}}, {"wired": {"a": ["vha.number"]}}],
    "value_range": [{"wired": {"value": ["vha.number"]}}, {"wired": {"value": ["vna.number"]}}, {"how": "stepped", "wired": {"value": ["vna.number"]}}], "value_mix": [{"wired": {"a": ["vv.colour"], "b": ["vCd.colour"], "factor": ["vna.number"]}}],
    "value_switch": [{"wired": {"switch": ["yes.value"]}}, {"switch": True, "wired": {}}, {"wired": {"switch": ["yes.value"], "no": ["pos.position"]}}], "value_rotate_vector": [{"angle": 40.0, "wired": {"vector": ["pos.position"]}}],
    "value_brick": [{"scale": 2.0, "wired": {"at": ["pos.position"]}}, {"scale": 6.0, "squash": 0.6, "wired": {"at": ["pos.position"]}}, {"scale": 6.0, "mortar": 0.2, "wired": {"at": ["pos.position"]}}], "value_sound": [{"file": "FILES/tones.wav", "size": "512", "low": 1000.0, "wired": {}}],
    "shape_join": [{"by": "number", "wired": {"geometry": ["sheet.geometry"]}}, {"by": "along edges", "wired": {"geometry": ["sheet.geometry"]}}], "near_cluster": [{"distance": 0.6, "wired": {}}], "group_create": [{"mode": "attribute"}, {"mode": "attribute", "value": 0.2}],
    "text_from_points": [{"wired": {"geometry": ["worded_corners.geometry"]}}, {"wired": {"geometry": ["worded_all.geometry"]}}, {"wired": {"geometry": ["sheet.geometry"]}, "name": "material"}], "attribute_promote": [{"name": "about", "to": "point", "wired": {"geometry": ["told.geometry"]}}], "sim_begin": [{"frame": 8}], "text_file": [{"frame": 24}], "field_copy_to_points": [{"wired": {"field": ["fpost.field"], "points": ["crated.geometry"]}}],
    "function_input": [{"unwired": 1.0}], "text_warning": [{"show": True}], "text_change": [{"change": "trim", "text": "  a b  "}], "field_edge_bevel": [], "instance_realize": [{"wired": {"geometry": ["nested.geometry"]}}],
    "curve_normal": [{"how": "level"}, {"how": "free"}], "value_matrix_apply": [{"wired": {"vector": ["pos.position"], "matrix": ["mat2.matrix"]}}], "function_use": [{"wired": {"function": ["func.value"], "a": ["vna.number"], "b": ["vnb.number"]}}], "edge_paths_curves": [{"wired": {"geometry": ["sheet.geometry"]}}], "attribute_transfer": [{"names": "nobody"}], "field_paint": [], "shape_bounds": [{"wired": {"geometry": ["ball.geometry"]}}],
}  # fmt: skip
SLOW = {"field_nurbs_surface": 10, "field_paint": 25, "field_filter": 40, "field_curve_deform": 40, "field_spline": 60}  # how many of those are tried
FRAME = {"field_move": 17, "geometry_move": 17}  # at frame 0 they have not moved yet
FAMILY = {"text": "texts", "near": "near-and-volumes", "volume": "near-and-volumes", "list": "lists-and-functions", "function": "lists-and-functions", "bundle": "lists-and-functions", "scene": "scene", "field": "shapes",
          "foreach": "zones", "repeat": "zones", "sim": "zones", "output": "zones", "hold": "moves", "look": "materials"}  # fmt: skip


def family(kind: str) -> str:
    if kind in ("geometry_move", "field_move"):
        return "moves"
    if kind in ("value_store", "value_group", "value_position_set"):
        return "points"
    if kind in ("value_sound", "value_image_info"):
        return "scene"
    if kind in ("grid", "box_mesh", "sphere_mesh", "shape_bounds", "shape_hull"):
        return "shapes"
    if kind in ("curve_shape", "curve_quad", "line", "text_shape", "text_along_curve", "field_spline", "field_curve", "field_nurbs_surface", "field_curve_deform"):
        return "curves-and-surfaces"
    if kind.startswith("value_"):
        return "values"
    if kind in ("curve_sample", "curve_info", "curve_point", "edge_paths", "edge_paths_on", "uv_tangent", "material_info", "instance_info"):
        return "near-and-volumes"
    return FAMILY.get(kind.split("_")[0], "points")


# -- one case ----------------------------------------------------------------------------------------------------------------
def real_paths(v):
    return v.replace("FILES/", f"{FILES}/") if isinstance(v, str) else v


def no_paths(s: str) -> str:
    return s.replace(str(FILES), "FILES").replace(str(export.SOURCE), "OLD_APP")


def needed(nodes: dict, wires: list) -> tuple[dict, list]:
    """The sources a case needs, and all its wires."""
    todo, seen, links = [w[0] for w in wires if w[0] not in nodes], set(), list(wires)
    while todo:
        k = todo.pop()
        if k not in seen:
            seen.add(k)
            mine = [w for w in LINKS if w[2] == k]
            links += mine
            todo += [w[0] for w in mine]
    return {k: SOURCES[k] for k in SOURCES if k in seen}, links


CACHE: dict = {}


def built(case: dict) -> G.Graph:
    own = {k: (n["type"], n.get("params", {})) for k, n in case["nodes"].items()}
    used, links = needed(own, [(*a.split("."), *b.split(".")) for a, b in case.get("wires", [])])
    g = G.Graph()
    for k, (kind, settings) in {**used, **own}.items():
        g.add_node(kind, k, {a: real_paths(v) for a, v in settings.items()}, pos=[0.0, 0.0])
    for k, n in case["nodes"].items():
        for channel, keys in n.get("keys", {}).items():
            g.set_keys(k, channel, keys)
        if n.get("muted"):
            g.set_flag(k, "bypass", True)
    for a, out, b, into in links:
        g.connect(a, out, b, into)
    for k in ("view", "final"):
        if k in case:
            g.data[k] = case[k]
    return g


def column(a) -> dict:
    """An attribute in full when it is short, else `export.array`."""
    a = np.asarray(a)
    out = export.array(a)
    if "rows" not in out or len(out.get("at", ())) != len(a):
        return out
    rows = out["rows"]
    return {"type": out["type"], **({"everywhere": rows[0]} if len(rows) > 1 and all(r == rows[0] for r in rows) else {"rows": rows})}


def geometry(v: Geometry, came: dict[str, Geometry]) -> dict:
    """What a geometry holds. What it still has from a source wired straight in is only named, under `same_as`."""
    out: dict = {"is": "geometry", "counts": {c: v.count(c) for c in ("point", "vertex", "prim")}, "same_as": {}, "attributes": {}, "groups": {}}
    same = lambda a, b: a.shape == b.shape and a.dtype == b.dtype and bool((a == b).all())  # noqa: E731

    def put(where: str, what: str, name: str, a, of) -> None:
        for k, g in came.items():
            b = of(g)
            if b is not None and same(a, b):
                out["same_as"].setdefault(k, {}).setdefault(what, []).append(name)
                return
        got = {"count": int(a.sum()), **({"members": np.flatnonzero(a).tolist()} if a.sum() <= 40 else {})} if where == "groups" else column(a)
        (out[where].setdefault(what, {}) if where != "shape" else out)[name] = got

    for c, d in v.attribs.items():
        for n in sorted(k for k in d if k != "look" and not k.startswith("look_")):  # which look it has is told in the old app's own form
            put("attributes", c, n, v.read(c, n), lambda g, c=c, n=n: g.read(c, n) if n in g.attribs.get(c, {}) else None)
    for c, d in v.groups.items():
        for n in sorted(d):
            put("groups", f"{c} groups", n, np.asarray(v._read_group(c, n)), lambda g, c=c, n=n: np.asarray(g._read_group(c, n)) if n in g.groups.get(c, {}) else None)
    for n in ("vertex_point", "prim_start", "prim_closed"):
        put("shape", "shape", n, getattr(v, n), lambda g, n=n: getattr(g, n))
    return {k: x for k, x in out.items() if x or not isinstance(x, dict)}


def held(v, on: Geometry, frame: float, came: dict[str, Geometry] | None = None):
    """An answer in plain data. A value is worked out on the points it is read on."""
    if isinstance(v, V.Value | V.Matrix):
        n = on.count("point")
        got = value_use.Here(on, "point", G.Ctx("it", frame)).read(v)[0]
        flat = np.asarray(got).reshape(n, -1)
        same = n > 1 and bool((flat == flat[:1]).all())
        rows = [[number(x) for x in r] if v.size > 1 or isinstance(v, V.Matrix) else number(r[0]) for r in flat[:1 if same else n]] if isinstance(v, V.Value) else [[number(x) for x in r] for r in flat[:1 if same else n]]
        return {"is": "matrix" if isinstance(v, V.Matrix) else "value", "kind": getattr(v, "kind", ""), **({"everywhere": rows[0]} if same else {"rows": rows})}
    if isinstance(v, str):
        return answer(no_paths(v))
    if isinstance(v, FieldModel):
        return answer(v) | {"rays": rays(v)} | ({"tags": answer(v.tags)} if v.tags else {})  # what each part is made of, and what it is like inside
    if isinstance(v, Geometry):
        out = geometry(v, came or {})
        if v.refs:
            out |= {"copies_of": [{c: r.count(c) for c in ("point", "vertex", "prim")} for r in v.refs]}
            g = instances.real(v)
            out |= {"made_real": {"counts": {c: g.count(c) for c in ("point", "vertex", "prim")}, "P": export.array(g.P)}}
        return out
    if isinstance(v, dict):
        return {str(k): held(x, on, frame, came) for k, x in v.items()}
    return answer(v)


def ask(case: dict) -> dict:
    """A case with its answer at its frame."""
    frame = float(case.get("frame", 0))
    try:
        g = built(case)
    except G.GraphError as e:
        return {"refused": no_paths(str(e))[:300], "when": "set"}
    read, _, out = case.get("read", "it").partition(".")

    def work():
        got = {k: opened(v) for k, v in g.evaluate(read, CACHE, frame, 24.0, workers=1).items()}
        on = g_on(case.get("on", "sheet")) if any(isinstance(v, V.Value | V.Matrix) for v in flat(got)) else None
        starts = dict.fromkeys(a.split(".")[0] for a, b in case.get("wires", []) if a.endswith(".geometry") and a.split(".")[0] in SOURCES)
        came = {k: g.evaluate(k, CACHE, frame, 24.0, workers=1)["geometry"] for k in starts}
        return {k: held(v, on, frame, came) for k, v in got.items() if v is not None and (not out or k == out)}

    got, why = export.limited(work)
    if not why:
        return {"result": got}
    kind, _, words = why.partition(": ")
    return {"refused": no_paths(words)[:300], "when": "broke" if kind in ("AttributeError", "KeyError", "TypeError", "IndexError") else "worked out"}


def opened(v):
    """A look as names and values, so that each is worked out like any other."""
    if not isinstance(v, looks.Shader):
        return v
    parts = {str(i): {"mode": x.mode, "weight": x.weight, "has": x.has} for i, x in enumerate(v.lobes)}
    alone = {k: getattr(v, k) for k in ("emit", "through", "hole", "volume", "outs", "lines", "seen") if getattr(v, k) is not None and getattr(v, k) != {}}
    return {"is": "shader", "parts": parts, **alone}


def flat(v) -> list:
    return [y for x in v.values() for y in flat(x)] if isinstance(v, dict) else [v]


def g_on(name: str) -> Geometry:
    key = ("on", name)
    if key not in CACHE:
        used, links = needed({}, [(name, "geometry", "", "")])
        g = G.Graph()
        for k, (kind, settings) in used.items():
            g.add_node(kind, k, settings, pos=[0.0, 0.0])
        for a, o, b, i in links:
            if b:
                g.connect(a, o, b, i)
        CACHE[key] = next(iter(g.evaluate(name, {}, 0.0, workers=1).values()))
    return CACHE[key]


# -- which cases -------------------------------------------------------------------------------------------------------------
def kinds_of(t) -> dict[str, str]:
    """What kind of value each value input takes, as the old node says it itself."""
    for c in t.cook.__closure__ or ():
        d = c.cell_contents
        if isinstance(d, dict) and d and all(hasattr(x, "kind") and hasattr(x, "spec") for x in d.values()):
            return {k: x.kind for k, x in d.items()}
    return {}


def wired(t, any_: list[str] | None = None) -> dict[str, list[str]]:
    own, all_, kinds, used = INTO.get(t.name, {}), INTO["*"], kinds_of(t), {}
    out = {}
    for s in t.inputs:
        got = own.get(s.name, all_.get(f"{s.name}:{s.type}", all_.get(s.name, 0) if s.name not in own else 0))
        if got == 0:
            kind = kinds.get(s.name, {"where": "yes/no", "show": "yes/no"}.get(s.name, "number")) if s.type == "value" else s.type
            row = any_ if kind == "any" and any_ else VALUES[kind] if s.type == "value" else OTHERS.get(kind, [])
            i = used.get(kind, 0)
            used[kind] = i + 1
            got = row[i % len(row)] if row else None
        elif s.type == "value" and got == "sheet.geometry":
            got = None
        if got:
            out[s.name] = [got] if isinstance(got, str) else list(got)
    return out


class Asker:
    """All cases of one node type."""

    def __init__(self, kind: str):
        self.kind, self.t, self.cases, self.idle = kind, G.NODE_TYPES[kind], [], []
        self.base = dict(BASE.get(kind, {}))
        self.wires = wired(self.t)
        self.on = "curves" if kind in ("curve_info", "curve_point") else "sheet"
        self.known: dict[str, dict] = {}

    def case(self, settings: dict, wires: dict | None = None, frame: float = 0, **more) -> dict:
        wires = self.wires if wires is None else wires
        frame = frame or FRAME.get(self.kind, 0)
        it = {"type": self.kind, **({"params": settings} if settings else {}), **{k: more.pop(k) for k in ("keys", "muted") if k in more}}
        c = {"nodes": {"it": it}, "wires": [[a, f"it.{into}"] for into, many in wires.items() for a in many], **({"frame": frame} if frame else {}), **more}
        if self.kind in ("foreach_begin", "repeat_begin", "sim_begin"):  # a zone answers at its end
            c["nodes"] |= {"body": {"type": "transform_geometry", "params": {"translate": [0.02, 0.0, 0.1], "rotate": [0.0, 0.0, 15.0], "scale": [0.9, 0.9, 0.9]}}, "end": {"type": self.kind.replace("begin", "end")}}
            c["wires"] += [["it.piece" if self.kind == "foreach_begin" else "it.geometry", "body.geometry"], ["body.geometry", "end.piece" if self.kind == "foreach_begin" else "end.geometry"], ["it.zone", "end.zone"]]
            c["read"] = "end.geometry"
        if self.kind in ("foreach_end", "repeat_end", "sim_end"):
            start, piece = self.kind.replace("end", "begin"), "piece" if self.kind == "foreach_end" else "geometry"
            c["nodes"] |= {"start": {"type": start, "params": BASE.get(start, {})}, "body": {"type": "transform_geometry", "params": {"translate": [0.02, 0.0, 0.1], "scale": [0.9, 0.8, 0.9]}}}
            if self.wires is wires or "zone" in wires:
                c["wires"] = [["sheet.geometry", "start.geometry"], [f"start.{piece}", "body.geometry"], ["body.geometry", f"it.{piece}"], ["start.zone", "it.zone"]]
        if self.kind == "scene_camera" and "view" not in c:
            c["view"] = VIEW
        return c

    def ask(self, case: dict) -> dict:
        key = json.dumps(case, sort_keys=True)
        if key not in self.known:
            self.known[key] = ask({**case, "on": self.on})
        return self.known[key]

    def keep(self, why: str, case: dict) -> dict:
        got = self.ask(case)
        values = '"is": "value"' in json.dumps(got) or '"is": "matrix"' in json.dumps(got)
        line = {"type": self.kind, "name": why, **case, **({"on": self.on} if values else {}), **got}
        if not any(json.dumps({**c, "name": 0}) == json.dumps({**line, "name": 0}) for c in self.cases):
            self.cases.append(line)
        return got

    # -- settings
    def tries(self, name: str, spec, default) -> list:
        fixed = FIXED.get(f"{self.kind}.{name}")
        if fixed is not None:
            return fixed
        if spec.choices:
            return list(spec.choices)
        if spec.toggle:
            return [True, False]
        if spec.text:
            return TEXTS.get(self.kind, {}).get(name, TEXTS["*"].get(name, []))
        lo, hi = (float(x) for x in (spec.soft_min, spec.soft_max))
        lo, hi = max(lo, spec.min), min(hi, spec.max)
        out = []
        for part in ((0.7, 0.85, 0.6), (0.2, 0.1, 0.3)):
            v = [float(f"{lo + p * (hi - lo):.4g}") for p in part]
            v = [int(round(x)) for x in v] if spec.integer else v
            v = v if spec.vector else v[0]
            if v == (list(default) if spec.vector else default):
                v = [x + 1 for x in v] if spec.vector else (v + 1 if v + 1 <= spec.max else v - 1)
            out.append(v)
        return out

    def around(self):
        """Other settings under which a setting may begin to matter: nothing, no wires, every other choice, switch, number and text."""
        yield {}, self.wires
        for more in UNDER.get(self.kind, []):
            yield {k: v for k, v in more.items() if k != "wired"}, {**({k: v for k, v in self.wires.items() if self.t.input(k).type != "value"} if "wired" in more else self.wires), **more.get("wired", {})}
        yield {}, {k: v for k, v in self.wires.items() if self.t.input(k).type != "value"}
        singles = []
        for name, spec in sorted(self.t.params.items(), key=lambda x: (not x[1].choices, not x[1].toggle, not x[1].text)):
            for v in self.tries(name, spec, self.t.defaults[name]):
                singles.append({name: v})
                yield {name: v}, self.wires
        choices = [s for s in singles if self.t.params[next(iter(s))].choices or self.t.params[next(iter(s))].toggle]
        for a in choices:
            for b in singles:
                if next(iter(a)) != next(iter(b)):
                    yield {**a, **b}, self.wires

    def setting(self, name: str, spec) -> None:
        default = self.t.defaults[name]
        default = list(default) if isinstance(default, tuple) else default
        start = self.base.get(name, default)
        values = [v for v in self.tries(name, spec, default) if v != start]
        left, tries = list(values), SLOW.get(self.kind, 400)
        if start not in values and spec.choices:
            self.keep(f"{name} = {start}", self.case({**self.base, name: start}))
        for more, wires in self.around():
            tries -= 1
            if not left or not tries:
                break
            if name in more:
                continue
            free = {k: v for k, v in wires.items() if k != name}
            frame = more.get("frame", 0)
            more = {k: v for k, v in more.items() if k != "frame"}
            was = self.ask(self.case({**self.base, **more}, free, frame))
            for v in list(left):
                c = self.case({**self.base, **more, name: v}, free, frame)
                got = self.ask(c)
                if got != was and "result" in got:
                    self.keep(f"{name} = {v}" if len(str(v)) < 40 else name, c)
                    left.remove(v)
        for v in left:  # it changes nothing anywhere we looked, or is always refused
            free = {k: w for k, w in self.wires.items() if k != name}
            got = self.keep(f"{name} = {v}" if len(str(v)) < 40 else name, self.case({**self.base, name: v}, free))
            self.idle.append([name, v if len(str(v)) < 60 else "...", "refused" if "refused" in got else "same"])

    # -- the rest
    def frames(self) -> None:
        """Frames 0, 1 and 24, with a number that moves or something that moves wired in."""
        found = []
        for name, spec in self.t.params.items():
            if not (spec.choices or spec.toggle or spec.text or spec.integer) and name not in [i[0] for i in self.idle]:
                done = next((c for c in self.cases if c["name"].startswith(f"{name} = ") and "result" in c), None)
                if done:
                    v, d = done["nodes"]["it"]["params"][name], self.t.defaults[name]
                    v, d, channel = (v[0], d[0], f"{name}.x") if spec.vector else (v, d, name)
                    if v != d:
                        case = json.loads(json.dumps({k: x for k, x in done.items() if k not in ("type", "name", "on", "result")}))
                        case["nodes"]["it"]["keys"] = {channel: [[0, float(d), "smooth"], [10, float(v), "linear"], [30, float(d), "linear"]]}
                        found.append(case)
        moving = {"geometry": ["moving.geometry"], "field": ["fmoving.field"], "value": ["swing.value", "swung.matrix", "clock.frame"], "text": ["tick.text"]}
        found += [self.case(self.base, {**self.wires, k: [m, *many[1:]]}) for k, many in self.wires.items() for m in moving.get(self.t.input(k).type, [])] + [self.case(self.base)]
        at = lambda c, f: {**{k: v for k, v in c.items() if k != "frame"}, **({"frame": f} if f else {})}  # noqa: E731
        fine = [c for c in found if all("result" in self.ask(at(c, f)) for f in (0, 1, 24))]
        case = next((c for c in fine if self.ask(at(c, 0)) != self.ask(at(c, 24))), (fine or found)[0])
        for f in (0, 1, 24):
            self.keep("frames", at(case, f))

    def wrong(self) -> None:
        """What it refuses: the first of each way."""
        said, t = set(), self.t

        def one(why, case):
            got = self.ask(case)
            text = got.get("refused")
            if text and text not in said and len(said) < 10:
                said.add(text)
                self.keep(f"wrong: {why}", case)

        for name, spec in t.params.items():
            if spec.choices and not any("must be one of" in s for s in said):
                one("no such choice", self.case({**self.base, name: "nobody"}))
            elif not spec.text and not spec.toggle and not spec.choices and not any("outside its limits" in s for s in said):
                for x in (spec.min - 1, spec.max * 2 + 1):
                    if math.isfinite(x):
                        x = int(x) if spec.integer else x
                        one("past its limits", self.case({**self.base, name: [x] * 3 if spec.vector else x}))
                        break
        if self.wires:
            one("nothing wired in", self.case(self.base, {}))
        for s in t.inputs:
            wrongs = {"geometry": ["nothing.geometry", "dots.geometry", "curves.geometry", "sheet.geometry", "fog.geometry"], "field": ["fpost.field"], "text": ["fox.text"],
                      "value": ["mat.matrix", "pos.position", "vha.number", "hard3.value"]}.get(s.type, [])  # fmt: skip
            for w in wrongs:
                one(f"{w} into {s.name}", self.case(self.base, {**self.wires, s.name: [w]}))
            if s.name in self.wires and len(self.wires) > 1:
                one(f"{s.name} left open", self.case(self.base, {k: v for k, v in self.wires.items() if k != s.name}))
        for s in t.inputs[:1]:
            one("a wire of another kind", self.case(self.base, {**self.wires, s.name: ["fox.text" if s.type != "text" else "sheet.geometry"]}))
        for name, spec in t.params.items():
            if spec.text:
                one("a number for a text", self.case({**self.base, name: 5}))
                for bad in BAD:
                    one(f"{name} = {bad!r}", self.case({**self.base, name: bad}, {k: v for k, v in self.wires.items() if k != name}))
            elif spec.toggle:
                one("neither on nor off", self.case({**self.base, name: 2}))
    def everything(self) -> None:
        t = self.t
        self.keep("wired", self.case(self.base))
        if self.wires:
            self.keep("nothing wired in", self.case(self.base, {}))
        elif t.inputs:
            self.keep("something wired in", self.case(self.base, {s.name: [(VALUES["number"] if s.type == "value" else OTHERS[s.type])[0]] for s in t.inputs[:1]}))
        kinds = kinds_of(t)
        if "any" in kinds.values():
            for what, row in ANY.items():
                self.keep(f"wired with {what}", self.case(self.base, wired(t, row)))
        if t.inputs:
            self.keep("muted", self.case(self.base, muted=True))
        if self.kind in HARDER or (self.kind.startswith("value_") and any(k in kinds.values() for k in ("number", "vector", "any"))):
            self.hard(kinds)
        for name, spec in t.params.items():
            self.setting(name, spec)
        for c in EXTRA.get(self.kind, []):
            c = dict(c)
            self.keep(c.pop("name"), self.case({**self.base, **c.pop("settings", {})}, c.pop("wires", None), **c))
        self.frames()
        self.wrong()

    def hard(self, kinds: dict) -> None:
        """Zero, negative and big numbers, for every operation."""
        rows = {"number": ["vha.number", "vhb.number", "vhc.number"], "any": ["vha.number", "vhb.number", "vhc.number"], "vector": ["hard3.value", "hard3b.value", "three.value"]}
        used: dict[str, int] = {}
        wires = dict(self.wires)
        for k, kind in kinds.items():
            if kind in rows and k in wires:
                i = used.get(kind, 0)
                used[kind] = i + 1
                wires[k] = [rows[kind][i % 3]]
        ops = next((s.choices for n, s in self.t.params.items() if n in ("operation", "how", "mode", "kind")), None)
        name = next((n for n, s in self.t.params.items() if n in ("operation", "how", "mode", "kind")), None)
        for op in ops or [None]:
            some = {**self.base, **({name: op} if op else {})}
            got = self.keep(f"hard numbers{f', {op}' if op else ''}", self.case(some, wires))
            if "clamp" in self.t.params and "result" in got:
                self.keep(f"hard numbers, {op}, clamped", self.case({**some, "clamp": True}, wires))


HARDER: set[str] = set()
STEP = {"offset": ["pos.normal"], "position": ["pos.position"]}
EXTRA: dict[str, list[dict]] = {
    "text_file": [{"name": "file wired", "wires": {"file": ["text_path.text"]}}], "value_attribute": [{"name": "name wired", "wires": {"name": ["word.text"]}}], "value_image_info": [{"name": "image wired", "wires": {"image": ["picture_path.text"]}}],
    "value_position_set": [{"name": "its own normal", "wires": {"geometry": [g], **STEP}} for g in ("flat.geometry", "crate.geometry", "ball.geometry")]
    + [{"name": "where", "wires": {"geometry": [g], **STEP, "where": ["yes.value"]}} for g in ("sheet.geometry",)] + [{"name": "position", "wires": {"geometry": ["crate.geometry"], "position": ["three.value"]}}],
    "field_lattice_deform": [{"name": f"counts = {c}", "settings": {"counts": c, "offsets": LATTICES[n]}} for n, c in ((12, [2, 3, 2]), (36, [3, 3, 4]))],
    "merge_geometry": [{"name": "wrong: one attribute of two kinds", "wires": {"geometry": ["sheet.geometry", "clashing.geometry"]}}, {"name": "one input", "wires": {"geometry": ["sheet.geometry"]}}, {"name": "twice the same", "wires": {"geometry": ["crate.geometry", "crate.geometry"]}}, {"name": "copies and a mesh", "wires": {"geometry": ["copies.geometry", "sheet.geometry"]}}, {"name": "empty first", "wires": {"geometry": ["nothing.geometry", "ball.geometry"]}}],
    "shape_sort": [{"name": f"{on}, by {by}, {'down' if down else 'up'}", "settings": {"on": on, "down": down}, "wires": {"geometry": ["sheet.geometry"], "by": [by], **({"group": ["whole.value"]} if g else {})}} for on in ("point", "prim") for by in ("vnb.number", "vi.number") for down in (False, True) for g in (False, True)],
    "output": [{"name": "nothing wired in", "wires": {}}], "scene_final": [{"name": "for the final picture", "final": True}],
    "field_boolean": [{"name": f"{m}, {s}", "settings": {"mode": m, "seam": s, "radius": 0.04}} for m in ("union", "subtract", "intersect") for s in ("sharp", "round", "chamfer", "smooth")],
    "value_store": [{"name": f"on {on}", "settings": {"on": on, "name": "own"}, "wires": {"geometry": ["parts.geometry"], "value": [v]}} for on in ("point", "vertex", "prim", "detail") for v in ("pos.position", "pos.normal", "pos.index", "yes.value", "mat.matrix")],
    "near_ray": [{"name": "from above", "wires": {"target": ["ball.geometry"], "position": ["three.value"]}, "settings": {"direction": [-0.3, 0.2, -1.0], "length": 5.0}}],
}  # fmt: skip


def every_part(round_hull: bool) -> str:
    """Panels, ribs, bolts and hinges of every kind, on a box or on a ball."""
    def on(x, y):
        if not round_hull:
            return [x, y, 0.15]
        far = math.sqrt(x * x + y * y + 0.04)
        return [0.3 + 0.2 * x / far, 0.1 + 0.2 * y / far, 0.15 + 0.2 * 0.2 / far]

    size = 0.6 if round_hull else 1.0
    corners = lambda x0, y0, x1, y1: [on(size * x, size * y) for x, y in ((x0, y0), (x1, y0), (x1, y1), (x0, y1))]
    hinge = {} if round_hull else {"hinge": {"edge": 0, "limit": 90.0, "with": ""}, "open": 25.0}
    panels = [{"id": "p1", "name": "Door", "corners": corners(-0.22, -0.15, -0.02, 0.0), "slope": 20.0, "edge": 0.002, "material": "oak", **hinge},
              {"id": "p2", "corners": corners(-0.02, -0.15, 0.2, 0.0), "style": "flat", "side": "centre", "t": 0.008},
              {"id": "p3", "corners": corners(-0.05, -0.02, 0.1, 0.12), "side": "out", "lift": 0.008, "corner": 0.0, "edge": 0.0},
              {"id": "p4", "corners": corners(-0.22, 0.02, -0.07, 0.14), "off": True}]
    ribs = [{"id": "r1", "a": on(-0.2 * size, -0.07 * size), "b": on(0.18 * size, -0.07 * size)}, {"id": "r2", "a": on(0.1 * size, -0.12 * size), "b": on(0.1 * size, 0.1 * size), "w": 0.02, "depth": 0.03}]
    places = [((0.05, -0.07), "M6", "countersunk", 0.0, 0.0), ((-0.1, -0.07), "M4", "socket", 0.002, 0.0), ((0.1, -0.1), "M8", "socket", 0.0, 0.03), ((0.03, 0.06), "M3", "hex", 0.001, 0.0),
              ((0.15, -0.07), "M6", "countersunk", 0.0, 0.0), ((0.0, -0.01), "M5", "countersunk", 0.0, 0.0), ((-0.15, 0.08), "M10", "hex", 0.0, 0.0)]
    bolts = [{"id": f"b{i + 1}", "at": on(size * x, size * y), "size": m, "head": head, "sink": sink, "length": length} for i, ((x, y), m, head, sink, length) in enumerate(places)]
    return json.dumps({"fit": "free", "gap": 0.003, "panels": panels, "ribs": ribs, "bolts": bolts})


def other_bevels() -> str:
    """A rim, and an edge written down as it was, without its faces' names."""
    s = math.sqrt(0.5)
    faces = [{"kind": "halfspace", "normal": n, "offset": o} for n, o in (([0.0, 0.0, 1.0], 0.15), ([0.0, 1.0, 0.0], 0.2))]
    frozen = {"face0": faces[0], "face1": faces[1], "wedge": {"kind": "intersect", "children": ["face0", "face1"]},
              "soft": {"kind": "intersect", "children": ["face0", "face1"], "blend": "round", "radius": 0.03},
              "sliver": {"kind": "subtract", "children": ["wedge", "soft"]},
              "extent": {"kind": "box", "size": [0.4, 0.12, 0.12], "transform": {"translate": [0.1, 0.2, 0.15], "rotate": [45.0, 0.0, 0.0]}},
              "bevel": {"kind": "intersect", "children": ["sliver", "extent"], "edge": {"point": [0.0, 0.2, 0.15], "direction": [1.0, 0.0, 0.0], "length": 0.4, "s": s}}}
    rim = {"bevel": {"kind": "edge", "faces": [{"shape": "fpost", "face": "wall", "inside": True}, {"shape": "plain", "face": "+z"}], "radius": 0.02, "mode": "round", "convex": True}}
    return json.dumps([{"part": "bevel", "convex": True, "nodes": n} for n in (frozen, rim)])


EXTRA["look_bump"] = [{"name": f"a map, {m}", "settings": {"map_space": m, "strength": s}, "wires": {"normal_map": ["vCd.colour"]}} for m in ("tangent", "object", "world") for s in (1.0, 0.4)] + [
    {"name": "a height by a wave", "wires": {"height": ["wavy.value"]}, "settings": {"distance": 0.1}}, {"name": "a height and a normal", "wires": {"height": ["wavy.value"], "normal": ["vv.vector"]}, "settings": {"distance": 0.1, "strength": 0.6}}]
EXTRA["look_space"] = [{"name": f"{k}, {a} to {b}", "settings": {"kind": k, "from": a, "to": b}} for k in ("point", "vector", "normal") for a in ("world", "object", "camera") for b in ("world", "object", "camera") if a != b]
EXTRA["field_parts"] = [{"name": "every part", "settings": {"parts": every_part(False)}}, {"name": "every part on a ball", "settings": {"parts": every_part(True)}, "wires": {"field": ["fball.field"]}}]
EXTRA["field_edge_bevel"] = [{"name": "a rim, and an edge without names", "settings": {"edits": other_bevels()}, "wires": {"field": ["notch.field"]}}]


def made_settings() -> None:
    """Settings that are data the old app writes itself: single-edge bevels, parts, a lattice."""
    e = Engine()
    e.new_scene()
    e.create_node("field_box", "fbox", SOURCES["fbox"][1])
    e.create_node("field_box", "plain", {"size": [0.6, 0.4, 0.3]})
    b = e.field_bevel_edge("plain", [0.0, -1.0, 1.0], [0.0, 0.795, -0.845], 0.04)["node"]
    e.field_bevel_edge(b, [1.0, 0.0, 1.0], [-0.7, 0.0, -0.85], 0.03, mode="chamfer")
    bevels = [e.scene.graph["nodes"][b]["params"]["edits"]]
    p = e.parts_add("plain")["node"]
    one = e.parts_panel(p, start=[-0.2, -0.1, 0.15], end=[0.0, 0.1, 0.15])["part"]
    e.parts_panel(p, start=[0.02, -0.1, 0.15], end=[0.2, 0.1, 0.15], settings={"corner": 0.02, "side": "out"})
    e.parts_rib(p, [-0.2, 0.0, 0.15], [0.2, 0.0, 0.15]), e.parts_bolt(p, [-0.1, 0.0, 0.15], size="M5", head="hex")
    del one
    for kind, name, got in (("field_edge_bevel", "edits", bevels), ("field_parts", "parts", [e.scene.graph["nodes"][p]["params"]["parts"]]),
                            ("field_lattice_deform", "offsets", [LATTICES[27]])):  # fmt: skip
        TEXTS[kind][name] = got
    for kind in ("field_edge_bevel", "field_parts"):
        INTO[kind] = {"field": "plain.field"}
    BASE["field_edge_bevel"], BASE["field_parts"] = {"edits": bevels[0]}, {"parts": TEXTS["field_parts"]["parts"][0]}


def one_type(kind: str) -> tuple[str, list, list, float]:
    start = time.monotonic()
    a = Asker(kind)
    CACHE.clear()
    a.everything()
    return kind, a.cases, a.idle, time.monotonic() - start


def sources(out: Path) -> None:
    """The sources as a graph, and all that each of them holds, so a test can start from the data instead."""
    out.mkdir(parents=True, exist_ok=True)
    (out / "sources.json").write_text(json.dumps({"nodes": {k: {"type": t, "params": s} for k, (t, s) in SOURCES.items()}, "wires": [[f"{a}.{o}", f"{b}.{i}"] for a, o, b, i in LINKS]}, indent=0, ensure_ascii=False) + "\n", "utf-8")
    export.ROWS, few = 400, export.ROWS
    write(out / "sources.jsonl", [{"source": k, **source(k)} for k in SOURCES])
    still = {k: source(k) for k in SOURCES}
    write(out / "sources-moving.jsonl", [{"source": k, "frame": f, **got} for k in SOURCES for f in (1, 24) if (got := source(k, f)) != still[k]])
    export.ROWS = few


def source(k: str, frame: float = 0.0) -> dict:
    used, links = needed({}, [(k, "", "", "")])
    g = G.Graph()
    for n, (kind, settings) in used.items():
        g.add_node(kind, n, {a: real_paths(v) for a, v in settings.items()}, pos=[0.0, 0.0])
    for a, o, b, i in links:
        if b:
            g.connect(a, o, b, i)

    def work():
        got = g.evaluate(k, {}, frame, 24.0, workers=1)
        return {n: held(v, g_on("sheet") if any(isinstance(x, V.Value | V.Matrix) for x in flat(got)) else None, frame) for n, v in got.items() if v is not None}

    got, why = export.limited(work)
    return {"refused": why} if why else {"result": got}


def main(out: str, types: str, *names: str) -> None:
    files()
    made_settings()
    folder = Path(out)
    kinds = [k for k in Path(types).read_text().split() if not names or k in names]
    if not names:  # in a process of its own: the core's threads would not come along into the others
        multiprocessing.get_context("fork").Pool(1).apply(sources, (folder,))
    done, idle = {}, []
    with multiprocessing.get_context("fork").Pool(4, maxtasksperchild=4) as pool:
        for kind, cases, quiet, took in pool.imap_unordered(one_type, sorted(kinds, key=lambda k: k not in SLOW), chunksize=1):
            done[kind] = cases
            idle += [[kind, *q] for q in quiet]
            print(kind, len(cases), sum("refused" in c for c in cases), f"{took:.1f} s", flush=True)
    for f in sorted({family(k) for k in done}):
        write(folder / f"{f}.jsonl", [c for k in kinds if family(k) == f for c in done[k]])
    write(folder / "no-difference.jsonl", [{"type": k, "setting": n, "value": v} for k, n, v, how in sorted(idle, key=str) if how == "same"])


if __name__ == "__main__":
    main(*sys.argv[1:])
