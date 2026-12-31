# SPDX-License-Identifier: GPL-3.0-or-later
"""Pictures of a plane in Blender, for `like_blender` in ../pictures_of_blender.rs: `python render.py`, with Blender's own `bpy` (5.3).

It writes pictures.bin: for each line of cases.txt 12 by 8 pixels from the top left, three half floats each."""

import array
import os
import sys

import bpy
import numpy as np
from mathutils import Vector

HERE = os.path.dirname(os.path.abspath(__file__))
SIZE = (12, 8)
SAMPLES = int(sys.argv[1]) if len(sys.argv) > 1 else 16384

bpy.ops.wm.read_factory_settings(use_empty=True)
scene = bpy.context.scene
scene.render.engine = "CYCLES"
scene.render.resolution_x, scene.render.resolution_y = SIZE
scene.render.film_transparent = False
scene.cycles.samples = SAMPLES
scene.cycles.use_adaptive_sampling = False
scene.cycles.use_denoising = False
scene.cycles.pixel_filter_type = "GAUSSIAN"  # a box is always a whole pixel wide
scene.cycles.filter_width = 0.01
scene.cycles.sample_clamp_indirect = 0
scene.cycles.blur_glossy = 0
scene.cycles.max_bounces = 4
scene.view_settings.view_transform = "Raw"
scene.display_settings.display_device = "sRGB"
scene.render.image_settings.file_format = "OPEN_EXR"
scene.render.image_settings.color_depth = "32"

# light that is different from everywhere: the same as `world` in the test
world = scene.world = bpy.data.worlds.new("world")
world.use_nodes = True
nodes, links = world.node_tree.nodes, world.node_tree.links
way = nodes.new("ShaderNodeTexCoord").outputs["Generated"]


def dot(v):
    n = nodes.new("ShaderNodeVectorMath")
    n.operation = "DOT_PRODUCT"
    n.inputs[1].default_value = v
    links.new(way, n.inputs[0])
    return n.outputs["Value"]


def math(kind, a, b):
    n = nodes.new("ShaderNodeMath")
    n.operation = kind
    links.new(a, n.inputs[0])
    n.inputs[1].default_value = b
    return n.outputs[0]


def lit(value, color):
    n = nodes.new("ShaderNodeVectorMath")
    n.operation = "SCALE"
    n.inputs[0].default_value = color
    links.new(value, n.inputs["Scale"])
    return n.outputs[0]


def plus(a, b):
    n = nodes.new("ShaderNodeVectorMath")
    links.new(a, n.inputs[0])
    links.new(b, n.inputs[1])
    return n.outputs[0]


slope = lit(math("ADD", math("MULTIPLY", dot((0.4, -0.2, 0.3)), 1.0), 0.6), (0.4, 0.5, 0.7))
above = lit(math("POWER", math("MAXIMUM", dot(Vector((0.3, 0.6, 0.74)).normalized()), 0.0), 40.0), (8.0, 7.0, 5.0))
below = lit(math("POWER", math("MAXIMUM", dot(Vector((-0.2, 0.5, -0.84)).normalized()), 0.0), 20.0), (2.0, 4.0, 5.0))
links.new(plus(plus(slope, above), below), nodes["Background"].inputs["Color"])

bpy.ops.mesh.primitive_plane_add(size=40)
plane = bpy.context.object
camera = bpy.data.objects.new("camera", bpy.data.cameras.new("camera"))
camera.data.angle = 1.0
scene.collection.objects.link(camera)
scene.camera = camera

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
    plane.data.materials.clear()
    plane.data.materials.append(material)
    up = 1.0 if side == "front" else -1.0
    camera.location = (0.4, -1.0, 0.8 * up)
    camera.rotation_euler = (Vector((0.3, 0.2, 0.0)) - camera.location).to_track_quat("-Z", "Y").to_euler()
    scene.render.filepath = os.path.join(sys.argv[2] if len(sys.argv) > 2 else "/tmp", "picture.exr")
    bpy.ops.render.render(write_still=True)
    image = bpy.data.images.load(scene.render.filepath, check_existing=False)
    pixels = array.array("f", [0.0]) * (SIZE[0] * SIZE[1] * 4)
    image.pixels.foreach_get(pixels)
    picture = np.array(pixels).reshape(SIZE[1], SIZE[0], 4)[::-1, :, :3]
    pictures.append(picture.astype("<f2"))
    print(name, picture.mean(axis=(0, 1)), file=sys.stderr)
    bpy.data.images.remove(image)
    if name == "as it comes":
        print([list(row) for row in camera.matrix_world], camera.data.angle, file=sys.stderr)
np.stack(pictures).tofile(os.path.join(HERE, "pictures.bin"))
