# SPDX-License-Identifier: GPL-3.0-or-later
"""Pictures in Blender of what shader nodes make of light, for `shaders_look_as_in_cycles` in ../like_cycles.rs: `python lobes.py`, with
Blender's own `bpy` (5.3). lobes.bin gets one for each case of lobes.json, as crates/render/tests/blender/plane.py takes them."""

import json
import os
import sys

import bpy
import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [HERE, os.path.join(HERE, "../../../render/tests/blender")]
from plane import shot  # noqa: E402
from told import make  # noqa: E402

pictures = []
for case in json.load(open(os.path.join(HERE, "lobes.json"), encoding="utf-8")):
    material = bpy.data.materials.new(case["name"])
    material.use_nodes = True
    tree = material.node_tree
    tree.nodes.clear()
    out = tree.nodes.new("ShaderNodeOutputMaterial")
    tree.links.new(make(tree, case["blender"]), out.inputs["Surface"])
    pictures.append(shot(material, case["side"]))
np.stack(pictures).tofile(os.path.join(HERE, "lobes.bin"))
