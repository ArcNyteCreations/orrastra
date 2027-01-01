# SPDX-License-Identifier: GPL-3.0-or-later
"""Nodes in Blender, as values.json, pictures.json and lobes.json tell of them."""

import os

import bpy

HERE = os.path.dirname(os.path.abspath(__file__))


def picture(name, about):
    """A picture that lies here."""
    image = bpy.data.images.load(os.path.join(HERE, name.replace("<UDIM>", "1001")))
    if "<UDIM>" in name:
        image.source = "TILED"
        for number in range(1002, 1101):
            if os.path.exists(os.path.join(HERE, name.replace("<UDIM>", str(number)))):
                image.tiles.new(number)
        image.filepath = os.path.join(HERE, name)
    image.colorspace_settings.name = about.get("colorspace", "sRGB")
    image.alpha_mode = about.get("alpha_mode", "STRAIGHT")
    return image


def make(tree, told):
    """The node of one side of a case, with what is wired into it, and the socket that counts."""
    node = tree.nodes.new("ShaderNode" + told["type"])
    for key, value in told.get("set", {}).items():
        if key == "image":
            node.image = picture(value, told["set"])
        elif key not in ("colorspace", "alpha_mode"):
            setattr(node, key, value)
    for key, value in told.get("in", {}).items():
        socket = node.inputs[int(key)] if key.isdigit() else next(s for s in node.inputs if s.name == key and s.enabled)
        if isinstance(value, dict):
            tree.links.new(make(tree, value), socket)
        elif isinstance(value, list) and len(socket.default_value) == 4:
            socket.default_value = (*value, 1.0)
        else:
            socket.default_value = value
    out = told.get("out", 0)
    return node.outputs[out] if isinstance(out, int) else next(s for s in node.outputs if s.name == out and s.enabled)
