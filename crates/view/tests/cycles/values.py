# SPDX-License-Identifier: GPL-3.0-or-later
"""What Cycles' nodes give at a surface, for `nodes_give_what_cycles_gives` in ../like_cycles.rs: `python values.py`, with Blender's own
`bpy` (5.3).

Each case of values.json is a glowing box of its own, and all of them are in one picture. values.txt gets, for each case, four spots in the
picture (the middle pixel of each) and the mean light of the 9 by 9 pixels around them."""

import array
import json
import math
import os
import sys

import bpy
import numpy as np
from bpy_extras.object_utils import world_to_camera_view
from mathutils import Vector

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from told import make  # noqa: E402

CASES = json.load(open(os.path.join(HERE, "values.json"), encoding="utf-8"))
SIZE = CASES["size"]

bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
scene.render.engine = "CYCLES"
scene.render.resolution_x, scene.render.resolution_y = SIZE
scene.cycles.samples = 64
scene.cycles.use_adaptive_sampling = False
scene.cycles.use_denoising = False
scene.cycles.max_bounces = 0
scene.view_settings.view_transform = "Raw"
scene.render.image_settings.file_format = "OPEN_EXR"
scene.render.image_settings.color_depth = "32"
world = scene.world = bpy.data.worlds.new("world")
world.color = (0, 0, 0)

camera = bpy.data.objects.new("camera", bpy.data.cameras.new("camera"))
camera.data.sensor_fit = "VERTICAL"
camera.data.angle = 2 * math.atan(CASES["half"])
camera.location = CASES["from"]
camera.rotation_euler = (Vector(CASES["to"]) - camera.location).to_track_quat("-Z", "Y").to_euler()
scene.collection.objects.link(camera)
scene.camera = camera


boxes = []
for i, case in enumerate(CASES["cases"]):
    bpy.ops.mesh.primitive_cube_add(size=1)
    box = bpy.context.object
    box.data.transform(((2, 0, 0, 0), (0, 2, 0, 0), (0, 0, 0.2, 0), (0, 0, 0, 1)))
    across = CASES["across"]
    box.location = (2.6 * (i % across), -2.6 * (i // across), 0.1 * (i % 3))
    box.rotation_euler = [math.radians(x) for x in CASES["turn"][i % len(CASES["turn"])]]
    box.scale = [CASES["scale"][i % len(CASES["scale"])]] * 3
    material = bpy.data.materials.new(case["name"])
    material.use_nodes = True
    tree = material.node_tree
    tree.nodes.clear()
    shown = tree.nodes.new("ShaderNodeVectorMath")
    shown.operation = "MULTIPLY_ADD"
    times = case.get("times", 0.25)
    shown.inputs[1].default_value = [times] * 3
    shown.inputs[2].default_value = [0.5] * 3
    tree.links.new(make(tree, case["blender"]), shown.inputs[0])
    glow, out = tree.nodes.new("ShaderNodeEmission"), tree.nodes.new("ShaderNodeOutputMaterial")
    tree.links.new(shown.outputs[0], glow.inputs["Color"])
    tree.links.new(glow.outputs[0], out.inputs["Surface"])
    if "moved" in case:
        tree.links.new(make(tree, case["moved"]["blender"]), out.inputs["Displacement"])
        material.displacement_method = "BUMP"
    box.data.materials.append(material)
    boxes.append(box)

scene.render.filepath = os.path.join(sys.argv[1] if len(sys.argv) > 1 else "/tmp", "values.exr")
bpy.ops.render.render(write_still=True)
image = bpy.data.images.load(scene.render.filepath)
pixels = array.array("f", [0.0]) * (SIZE[0] * SIZE[1] * 4)
image.pixels.foreach_get(pixels)
picture = np.array(pixels).reshape(SIZE[1], SIZE[0], 4)[::-1, :, :3]
bpy.context.view_layer.update()
with open(os.path.join(HERE, "values.txt"), "w", encoding="utf-8", newline="\n") as file:
    for case, box in zip(CASES["cases"], boxes):
        for corner in ((-0.6, -0.6), (0.6, -0.6), (-0.6, 0.6), (0.6, 0.6)):
            x, y, _ = world_to_camera_view(scene, camera, box.matrix_world @ Vector((*corner, 0.1)))
            x, y = int(x * SIZE[0]), int((1 - y) * SIZE[1])
            mean = picture[y - 4 : y + 5, x - 4 : x + 5].mean(axis=(0, 1))
            numbers = " ".join(f"{n:.5g}" for n in mean)
            print(f"{case['name']}\t{x} {y}\t{numbers}", file=file)
