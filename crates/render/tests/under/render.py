# SPDX-License-Identifier: GPL-3.0-or-later
"""Wax in Blender, for `wax_is_as_in_cycles`: `python render.py`, with Blender's own `bpy` (5.3).

A block of wax and a thin upright plate of something like a leaf, with the sun low behind them. They stay a little off the floor: what
touches is not the same in both. It writes pictures.bin: 12 by 12 squares from
the top left, three half floats each."""

import math
import os
import sys
import tempfile

import bpy
import numpy as np
from mathutils import Matrix, Vector

SAMPLES = int(sys.argv[1]) if len(sys.argv) > 1 else 4096
SIZE, SQUARES = 48, 12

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
    setattr(scene.cycles, name + "_bounces", 6)
scene.view_settings.view_transform = "Raw"
scene.render.image_settings.file_format = "OPEN_EXR"
scene.render.image_settings.color_depth = "32"
world = scene.world = bpy.data.worlds.new("world")
world.use_nodes = True
world.node_tree.nodes["Background"].inputs["Color"].default_value = (0.2, 0.25, 0.3, 1.0)
sun = bpy.data.objects.new("sun", bpy.data.lights.new("sun", "SUN"))
sun.data.energy, sun.data.angle = 3.0, math.radians(10.0)
sun.rotation_euler = Vector((-0.3, 1.0, 0.6)).to_track_quat("Z", "Y").to_euler()
scene.collection.objects.link(sun)


def block(middle, half, turn, **inputs):
    made = bpy.data.materials.new("m")
    made.use_nodes = True
    shader = made.node_tree.nodes["Principled BSDF"]
    for name, value in inputs.items():
        shader.inputs[name.replace("_", " ")].default_value = value
    bpy.ops.mesh.primitive_cube_add(size=2.0)
    thing = bpy.context.object
    thing.data.materials.append(made)
    thing.matrix_world = Matrix.Translation(middle) @ Matrix.Rotation(turn, 4, "Z") @ Matrix.Diagonal((*half, 1.0))


block((0, 0, -0.5), (20, 20, 0.5), 0.0, Base_Color=(0.5, 0.5, 0.5, 1), Specular_IOR_Level=0.0)
block(
    (-0.45, 0, 0.42), (0.4, 0.4, 0.4), 0.5, Base_Color=(0.9, 0.7, 0.4, 1), Roughness=0.4,
    Subsurface_Weight=1.0, Subsurface_Radius=(1.0, 0.4, 0.15), Subsurface_Scale=0.25,
)  # fmt: skip
block(
    (0.55, 0, 0.52), (0.35, 0.03, 0.5), -0.3, Base_Color=(0.3, 0.7, 0.2, 1), Roughness=0.3,
    Subsurface_Weight=0.8, Subsurface_Radius=(0.6, 1.0, 0.3), Subsurface_Scale=0.05, Subsurface_Anisotropy=0.6,
)  # fmt: skip

camera = bpy.data.objects.new("camera", bpy.data.cameras.new("camera"))
scene.collection.objects.link(camera)
scene.camera = camera
at, to = (0.3, -4.0, 1.4), (0.0, 0.0, 0.45)
camera.location = at
camera.rotation_euler = (Vector(to) - Vector(at)).to_track_quat("-Z", "Y").to_euler()
camera.data.angle = 2 * math.atan(0.25)
path = os.path.join(tempfile.mkdtemp(), "p.exr")
scene.render.filepath = path
bpy.ops.render.render(write_still=True)
image = bpy.data.images.load(path)
image.colorspace_settings.name = "Non-Color"
dots = np.array(image.pixels[:], dtype=np.float32).reshape(SIZE, SIZE, 4)[::-1, :, :3]
each = SIZE // SQUARES
squares = dots.reshape(SQUARES, each, SQUARES, each, 3).mean(axis=(1, 3))
squares.astype(np.float16).tofile(os.path.join(os.path.dirname(os.path.abspath(__file__)), "pictures.bin"))
