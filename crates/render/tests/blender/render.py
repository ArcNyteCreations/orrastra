# SPDX-License-Identifier: GPL-3.0-or-later
"""Pictures of a plane in Blender, for `like_blender` in ../pictures_of_blender.rs: `python render.py`, with Blender's own `bpy` (5.3).

It writes pictures.bin: for each line of cases.txt 12 by 8 pixels from the top left, three half floats each."""

import os
import sys

import bpy
import numpy as np

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from plane import camera, shot  # noqa: E402

pictures = []
for line in open(os.path.join(HERE, "cases.txt"), encoding="utf-8"):
    if line.startswith("#") or not line.strip():
        continue
    name, side, sockets = (part.strip() for part in line.split("|"))
    material = bpy.data.materials.new(name)
    material.use_nodes = True
    shader = material.node_tree.nodes["Principled BSDF"]
    for socket in filter(None, sockets.split(";")):
        key, value = socket.strip().split("=")
        numbers = [float(x) for x in value.split(",")]
        socket = shader.inputs[key]
        socket.default_value = bool(numbers[0]) if socket.type == "BOOLEAN" else numbers[0] if len(numbers) == 1 else (*numbers, 1.0)
    pictures.append(shot(material, side))
    if name == "as it comes":
        print([list(row) for row in camera.matrix_world], camera.data.angle, file=sys.stderr)
np.stack(pictures).tofile(os.path.join(HERE, "pictures.bin"))
