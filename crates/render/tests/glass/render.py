# SPDX-License-Identifier: GPL-3.0-or-later
"""A glass of water with ice in Blender, for `a_glass_of_water_is_as_in_cycles`: `python render.py`, with Blender's own `bpy` (5.3).

Cycles knows nothing of things that reach into each other, so here every face between two of them is a surface of its own, with the step
from one IOR to the other. It writes pictures.bin: seen from outside, from in the water, and an empty one from outside, 48 by 48 pixels each from the top left,
three half floats a pixel. Lengths are in units of 10 cm."""

import math
import os
import sys
import tempfile

import bpy
import numpy as np
from mathutils import Matrix, Vector

SAMPLES = int(sys.argv[1]) if len(sys.argv) > 1 else 4096
SIZE = 48
GLASS, WATER, ICE = 1.5, 1.33, 1.31

bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
scene.render.engine = "CYCLES"
scene.render.resolution_x = scene.render.resolution_y = SIZE
scene.cycles.samples = SAMPLES
scene.cycles.use_adaptive_sampling = False
scene.cycles.use_denoising = False
scene.cycles.pixel_filter_type = "BOX"
scene.cycles.sample_clamp_indirect = 0
scene.cycles.blur_glossy = 0
for name in ["max", "diffuse", "glossy", "transmission"]:
    setattr(scene.cycles, name + "_bounces", 62)
scene.view_settings.view_transform = "Raw"
scene.render.image_settings.file_format = "OPEN_EXR"
scene.render.image_settings.color_depth = "32"
world = scene.world = bpy.data.worlds.new("world")
world.use_nodes = True
world.node_tree.nodes["Background"].inputs["Color"].default_value = (0.5, 0.7, 1.0, 1.0)


def material(**inputs):
    made = bpy.data.materials.new("m")
    made.use_nodes = True
    shader = made.node_tree.nodes["Principled BSDF"]
    for name, value in inputs.items():
        shader.inputs[name.replace("_", " ")].default_value = value
    return made


def chalk(*color):
    return material(Base_Color=(*color, 1.0), Specular_IOR_Level=0.0)


def clear(ior):
    return material(Base_Color=(1, 1, 1, 1), Roughness=0.0, IOR=ior, Transmission_Weight=1.0)


def thing(points, faces, of, smooth=False):
    mesh = bpy.data.meshes.new("t")
    mesh.from_pydata(points, [], faces)
    mesh.materials.append(of)
    if smooth:
        mesh.shade_smooth()
    made = bpy.data.objects.new("t", mesh)
    scene.collection.objects.link(made)
    return made


def block(low, high, of, turn=Matrix()):
    middle = (Vector(low) + Vector(high)) / 2
    points = [turn @ (Vector((x, y, z)) - middle) + middle for z in (low[2], high[2]) for y in (low[1], high[1]) for x in (low[0], high[0])]
    return thing(points, [(0, 2, 3, 1), (4, 5, 7, 6), (0, 1, 5, 4), (2, 6, 7, 3), (0, 4, 6, 2), (1, 3, 7, 5)], of)


AROUND = 2048


def wall(radius, low, high, of, out):
    at = [(radius * math.cos(math.tau * i / AROUND), radius * math.sin(math.tau * i / AROUND)) for i in range(AROUND)]
    points = [(x, y, z) for z in (low, high) for x, y in at]
    faces = [(i, (i + 1) % AROUND, AROUND + (i + 1) % AROUND, AROUND + i) for i in range(AROUND)]
    return thing(points, faces if out else [f[::-1] for f in faces], of, True)


def disk(height, radius, of, up, inner=0.0):
    at = [(math.cos(math.tau * i / AROUND), math.sin(math.tau * i / AROUND)) for i in range(AROUND)]
    points = [(r * x, r * y, height) for r in (max(inner, 1e-9), radius) for x, y in at]
    faces = [(i, AROUND + i, AROUND + (i + 1) % AROUND, (i + 1) % AROUND) for i in range(AROUND)]
    if inner == 0.0:
        points, faces = points[AROUND:], [tuple(range(AROUND))]
    return thing(points, faces if up else [f[::-1] for f in faces], of)


block((-20, -20, -1), (20, 20, 0), chalk(0.6, 0.6, 0.6))
block((-0.9, 0.9, 0), (-0.1, 1.1, 0.9), chalk(0.8, 0.1, 0.05))
block((0.1, 0.9, 0), (0.9, 1.1, 0.5), chalk(0.05, 0.3, 0.8))
glass, water, ice, between = clear(GLASS), clear(WATER), clear(ICE / WATER), clear(GLASS / WATER)
wall(0.35, 0.01, 1.0, glass, True)
disk(0.01, 0.35, glass, False)
disk(1.0, 0.35, glass, True, 0.31)
wall(0.31, 0.75, 1.0, glass, False)
touching = [
    wall(0.31, 0.11, 0.75, between, False),
    disk(0.11, 0.31, between, True),
]
drink = [
    disk(0.75, 0.31, water, True),
    block((-0.12, -0.2, 0.45), (0.12, 0.04, 0.69), ice, Matrix.Rotation(0.5, 3, "Z")),
]

camera = bpy.data.objects.new("camera", bpy.data.cameras.new("camera"))
scene.collection.objects.link(camera)
scene.camera = camera
pictures = []
OUTSIDE = ((0.3, -2.6, 1.2), (0.0, 0.0, 0.5), 0.27)
for at, to, half in [OUTSIDE, ((0.05, 0.22, 0.3), (-0.02, -0.1, 0.6), 1.2), OUTSIDE]:
    if len(pictures) == 2:
        for made in touching:
            made.data.materials[0] = glass
        for made in drink:
            made.hide_render = True
    camera.location = at
    camera.rotation_euler = (Vector(to) - Vector(at)).to_track_quat("-Z", "Y").to_euler()
    camera.data.angle = 2 * math.atan(half)
    camera.data.clip_start = 0.001
    path = os.path.join(tempfile.mkdtemp(), "p.exr")
    scene.render.filepath = path
    bpy.ops.render.render(write_still=True)
    image = bpy.data.images.load(path)
    image.colorspace_settings.name = "Non-Color"
    dots = np.array(image.pixels[:], dtype=np.float32).reshape(SIZE, SIZE, 4)[::-1, :, :3]
    pictures.append(dots.astype(np.float16))
np.stack(pictures).tofile(os.path.join(os.path.dirname(os.path.abspath(__file__)), "pictures.bin"))
