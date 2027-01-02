# SPDX-License-Identifier: GPL-3.0-or-later
"""Strands in Blender, for `hair_is_as_in_cycles`: `python render.py`, with Blender's own `bpy` (5.3).

One strand of each look beside the other, each with a fifth of its band, seen without perspective, by a sun from the side and a gray sky.
Then the same strands a twentieth as thick, and both again with the sun behind them. It writes pictures.bin: for each of the four the light
of each column of pixels, three floats."""

import math
import os
import sys
import tempfile

import bpy
import numpy as np
from mathutils import Vector

SAMPLES = int(sys.argv[1]) if len(sys.argv) > 1 else 4096
BAND, HIGH = 16, 8

bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
scene.render.engine = "CYCLES"
scene.cycles.samples = SAMPLES
scene.cycles.use_adaptive_sampling = False
scene.cycles.use_denoising = False
scene.cycles.pixel_filter_type = "BOX"
scene.cycles.sample_clamp_indirect = 0
scene.cycles.blur_glossy = 0
scene.cycles_curves.shape = "THICK"
scene.view_settings.view_transform = "Raw"
scene.render.image_settings.file_format = "OPEN_EXR"
scene.render.image_settings.color_depth = "32"
world = scene.world = bpy.data.worlds.new("world")
world.use_nodes = True
world.node_tree.nodes["Background"].inputs["Color"].default_value = (0.25, 0.25, 0.25, 1.0)

LOOKS = [
    (dict(model="CHIANG", parametrization="COLOR"), {"Color": (0.5, 0.25, 0.1, 1), "Roughness": 0.3, "Radial Roughness": 0.4, "Coat": 0.2}),
    (dict(model="CHIANG", parametrization="MELANIN"), {"Melanin": 0.5, "Melanin Redness": 0.3, "Roughness": 0.15, "Radial Roughness": 0.3}),
    (dict(model="CHIANG", parametrization="ABSORPTION"), {"Absorption Coefficient": (0, 0, 0), "Roughness": 0.5, "Radial Roughness": 0.5}),
    (dict(model="HUANG", parametrization="ABSORPTION"), {"Absorption Coefficient": (0.1, 0.3, 0.9), "Roughness": 0.3, "Aspect Ratio": 1.0}),
    (dict(model="HUANG", parametrization="MELANIN"), {"Melanin": 0.4, "Melanin Redness": 0.8, "Roughness": 0.4, "Aspect Ratio": 0.7}),
    (dict(component="Reflection"), {"Color": (0.8, 0.5, 0.2, 1), "Offset": 0.05, "RoughnessU": 0.2, "RoughnessV": 0.4}),
    (dict(component="Transmission"), {"Color": (0.8, 0.5, 0.2, 1), "Offset": 0.05, "RoughnessU": 0.2, "RoughnessV": 0.4}),
    (dict(model="HUANG", parametrization="ABSORPTION", half=True), {"Absorption Coefficient": (0.1, 0.3, 0.9), "Roughness": 0.3, "Aspect Ratio": 1.0}),
]


def material(words, values):
    made = bpy.data.materials.new("m")
    made.use_nodes = True
    tree = made.node_tree
    tree.nodes.remove(tree.nodes["Principled BSDF"])
    node = tree.nodes.new("ShaderNodeBsdfHair" if "component" in words else "ShaderNodeBsdfHairPrincipled")
    half = words.pop("half", False)
    for name, value in words.items():
        setattr(node, name, value)
    for name, value in values.items():
        node.inputs[name].default_value = value
    out = node.outputs[0]
    if half:
        mix = tree.nodes.new("ShaderNodeMixShader")
        tree.links.new(tree.nodes.new("ShaderNodeBsdfTransparent").outputs[0], mix.inputs[1])
        tree.links.new(out, mix.inputs[2])
        out = mix.outputs[0]
    tree.links.new(out, tree.nodes["Material Output"].inputs["Surface"])
    return made


strands = []
for i, look in enumerate(LOOKS):
    curves = bpy.data.hair_curves.new("c")
    curves.add_curves([8])
    for k in range(8):
        curves.points[k].position = (i + 0.5, 0.35 * (k - 3.5), k - 3.5)
    curves.materials.append(material(*look))
    made = bpy.data.objects.new("c", curves)
    scene.collection.objects.link(made)
    strands.append(curves)

scene.render.resolution_x, scene.render.resolution_y = BAND * len(LOOKS), HIGH
camera = bpy.data.objects.new("camera", bpy.data.cameras.new("camera"))
scene.collection.objects.link(camera)
scene.camera = camera
camera.data.type = "ORTHO"
camera.data.ortho_scale = len(LOOKS)
camera.location = (0.5 * len(LOOKS), -20, 0)
camera.rotation_euler = (math.pi / 2, 0, 0)
sun = bpy.data.objects.new("sun", bpy.data.lights.new("sun", "SUN"))
sun.data.energy = 3.0
sun.data.angle = math.radians(5)
scene.collection.objects.link(sun)
pictures = []
for to in [(0.8, -0.6, 0.4), (-0.3, 0.9, 0.3)]:
    sun.rotation_euler = Vector(to).to_track_quat("Z", "Y").to_euler()
    for radius in [0.2, 0.01]:
        for curves in strands:
            for point in curves.points:
                point.radius = radius
        path = os.path.join(tempfile.mkdtemp(), "p.exr")
        scene.render.filepath = path
        bpy.ops.render.render(write_still=True)
        image = bpy.data.images.load(path)
        image.colorspace_settings.name = "Non-Color"
        dots = np.array(image.pixels[:], dtype=np.float32).reshape(HIGH, -1, 4)[:, :, :3]
        pictures.append(dots.mean(axis=0))
pictures = np.stack(pictures).astype(np.float32)
pictures.tofile(os.path.join(os.path.dirname(os.path.abspath(__file__)), "pictures.bin"))
for picture in pictures:
    print(picture.reshape(len(LOOKS), BAND, 3).sum(axis=1) - 0.25 * BAND)
