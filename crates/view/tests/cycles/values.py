# SPDX-License-Identifier: GPL-3.0-or-later
"""What Cycles' nodes give at a surface, for ../like_cycles.rs: `python values.py values`, and the same with `pictures` and `rays`, with
Blender's own `bpy` (5.3).

Each case of values.json is a glowing box or ball of its own, and all of them are in one picture. values.txt gets, for each case, four spots in the
picture (the middle pixel of each) and the mean light of the 9 by 9 pixels around them, or as many as `around` says to each side."""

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

WHICH = sys.argv[1]
CASES = json.load(open(os.path.join(HERE, WHICH + ".json"), encoding="utf-8"))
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


def prism(profile):
    """Two meters along y, of this outline."""
    many = len(profile)
    corners = [(x, y, z) for y in (-1, 1) for x, z in profile]
    sides = [(k + many, (k + 1) % many + many, (k + 1) % many, k) for k in range(many)]
    mesh = bpy.data.meshes.new("prism")
    mesh.from_pydata(corners, [], [*sides, tuple(range(many)), tuple(reversed(range(many, 2 * many)))])
    made = bpy.data.objects.new("prism", mesh)
    scene.collection.objects.link(made)
    return made


def mapped():
    """Four faces that lie flat, with a map that is mirrored on two of them, and what each point says."""
    all_ = [(x, y, 0.1) for y in (-1, 0, 1) for x in (-1, 0, 1)]
    mesh = bpy.data.meshes.new("mapped")
    mesh.from_pydata(all_, [], [(i, i + 1, i + 4, i + 3) for i in (0, 1, 3, 4)])
    for corner, to in zip(mesh.loops, mesh.uv_layers.new(name="uv").data):
        x, y, _ = all_[corner.vertex_index]
        to.uv = (abs(0.45 * x), abs(0.3 * y))
    for point, to in zip(all_, mesh.attributes.new("wear", "FLOAT_VECTOR", "POINT").data):
        to.vector = point
    made = bpy.data.objects.new("mapped", mesh)
    scene.collection.objects.link(made)
    return made


STEP = ((-1, -0.1), (1, -0.1), (1, 0.5), (0, 0.5), (0, 0.1), (-1, 0.1))
SLAB = ((-1, -0.1), (1, -0.1), (1, 0.1), (-1, 0.1))
ABOVE = ((0, 0.15), (1, 0.15), (1, 0.55), (0, 0.55))
AROUND = CASES.get("around", 4)
boxes = []
for i, case in enumerate(CASES["cases"]):
    if case.get("shape") == "ball":
        bpy.ops.mesh.primitive_uv_sphere_add(radius=1, segments=512, ring_count=256)
        bpy.ops.object.shade_smooth()
        box = bpy.context.object
    elif case.get("shape") in ("step", "apart"):
        box = prism(STEP if case["shape"] == "step" else SLAB)
    elif case.get("shape") == "mapped":
        box = mapped()
    else:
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
    if "ray" not in case["blender"]:
        tree.links.new(make(tree, case["blender"]), shown.inputs[0])
    glow, out = tree.nodes.new("ShaderNodeEmission"), tree.nodes.new("ShaderNodeOutputMaterial")
    tree.links.new(shown.outputs[0], glow.inputs["Color"])
    tree.links.new(glow.outputs[0], out.inputs["Surface"])
    if "moved" in case:
        tree.links.new(make(tree, case["moved"]["blender"]), out.inputs["Displacement"])
        material.displacement_method = "BUMP"
    box.data.materials.append(material)
    boxes.append(box)
    if case.get("shape") == "apart":
        other = prism(ABOVE)
        other.location, other.rotation_euler, other.scale = box.location, box.rotation_euler, box.scale

def ray(told, box, spot):
    """What a ray meets that starts beside this spot. Asked of Blender's geometry: the Raycast node of 5.3.1 misses what lies plainly ahead."""
    start, way = spot + Vector(told["over"]), Vector(told["way"]).normalized()
    start += way * 1e-4
    if told["own"]:
        back = box.matrix_world.inverted()
        is_hit, place, normal, _ = box.ray_cast(back @ start, back.to_3x3() @ way, distance=told["length"])
        place, normal, met = box.matrix_world @ place, box.matrix_world.to_3x3() @ normal, box
    else:
        graph = bpy.context.evaluated_depsgraph_get()
        is_hit, place, normal, _, met, _ = scene.ray_cast(graph, start, way, distance=told["length"])
    far = (place - start).length if is_hit else told["length"]
    if not is_hit:
        place, normal = start + way * far, Vector()
    itself = is_hit and met.name == box.name
    return {"distance": [far] * 3, "place": place, "normal": normal, "hit": [is_hit] * 3, "own": [itself] * 3}[told["ray"]]


scene.render.filepath = os.path.join(sys.argv[2] if len(sys.argv) > 2 else "/tmp", WHICH + ".exr")
bpy.ops.render.render(write_still=True)
image = bpy.data.images.load(scene.render.filepath)
pixels = array.array("f", [0.0]) * (SIZE[0] * SIZE[1] * 4)
image.pixels.foreach_get(pixels)
picture = np.array(pixels).reshape(SIZE[1], SIZE[0], 4)[::-1, :, :3]
bpy.context.view_layer.update()
with open(os.path.join(HERE, WHICH + ".txt"), "w", encoding="utf-8", newline="\n") as file:
    for case, box in zip(CASES["cases"], boxes):
        box_spots = ((-0.6, -0.6), (0.6, -0.6), (-0.6, 0.6), (0.6, 0.6))
        ball_spots = ((-0.5, -0.6), (0.5, -0.6), (-0.4, 0.0), (0.4, 0.0))
        step_spots = ((-0.15, 0.1, 0.1), (-0.6, -0.4, 0.1), (0.1, 0.3, 0.5), (0.5, -0.9, 0.5))
        apart_spots = ((-0.15, 0.1, 0.1), (-0.6, -0.4, 0.1), (-0.4, 0.7, 0.1), (-0.8, 0.0, 0.1))
        ball = [(x, y, math.sqrt(1 - x * x - y * y)) for x, y in ball_spots]
        box_own = [(x, y, 0.1) for x, y in box_spots]
        for corner in {"ball": ball, "step": step_spots, "apart": apart_spots}.get(case.get("shape"), box_own):
            spot = Vector(corner)
            x, y, _ = world_to_camera_view(scene, camera, box.matrix_world @ spot)
            x, y = int(x * SIZE[0]), int((1 - y) * SIZE[1])
            if "ray" in case["blender"]:
                mean = [0.5 + case["times"] * n for n in ray(case["blender"], box, box.matrix_world @ spot)]
            else:
                mean = picture[y - AROUND : y + AROUND + 1, x - AROUND : x + AROUND + 1].mean(axis=(0, 1))
            numbers = " ".join(f"{n:.5g}" for n in mean)
            print(f"{case['name']}\t{x} {y}\t{numbers}", file=file)
