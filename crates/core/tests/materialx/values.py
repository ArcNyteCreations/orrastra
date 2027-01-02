# SPDX-License-Identifier: GPL-3.0-or-later
"""What MaterialX's own shaders give for values.mtlx, into values.txt: `python values.py`, with `materialx` (1.39.6), `moderngl`, `numpy` and
`pillow` from pypi, and a driver for OpenGL without a screen. Each case is a flat square of one meter, seen at six places."""

import os

import MaterialX as mx
import MaterialX.PyMaterialXGenGlsl as gen
import MaterialX.PyMaterialXGenShader as shader
import moderngl
import numpy as np
from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
SIZE = 64
SPOTS = [(9, 5), (20, 50), (33, 30), (45, 12), (58, 41), (50, 60)]

document = mx.createDocument()
library = mx.createDocument()
search = mx.getDefaultDataSearchPath()
mx.loadLibraries(mx.getDefaultDataLibraryFolders(), search, library)
mx.readFromXmlFile(document, os.path.join(HERE, "values.mtlx"))
document.setDataLibrary(library)
generator = gen.GlslShaderGenerator.create()
colors = shader.DefaultColorManagementSystem.create(generator.getTarget())
colors.loadLibrary(library)
generator.setColorManagementSystem(colors)
context = shader.GenContext(generator)
context.registerSourceCodeSearchPath(search)
context.getOptions().targetColorSpaceOverride = "lin_rec709"
gl = moderngl.create_standalone_context(backend="egl", require=400)
corners = np.array([[0, 0, 0], [1, 0, 0], [0, 1, 0], [1, 1, 0]], "f4")
target = gl.framebuffer([gl.texture((SIZE, SIZE), 4, dtype="f4")])
picture = Image.open(os.path.join(HERE, "dots.png")).convert("RGB").transpose(Image.FLIP_TOP_BOTTOM)
dots = gl.texture(picture.size, 3, picture.tobytes())
lines = []
for material in document.getMaterialNodes():
    graph = document.getNodeGraph("g" + material.getInput("surfaceshader").getNodeName()[1:])
    made = generator.generate("case", graph.getOutput("out"), context)
    program = gl.program(made.getSourceCode("vertex"), made.getSourceCode("pixel"))
    # what stands in the shader as its usual numbers holds, but for where things are
    place = np.array([[2, 0, 0, 0], [0, 2, 0, 0], [0, 0, 1, 0], [-1, -1, 0, 1]], "f4")
    for name, matrix in (("u_worldMatrix", np.eye(4, dtype="f4")), ("u_viewProjectionMatrix", place)):
        if name in program:
            program[name].write(matrix.tobytes())
    closest = any(node.getInputValue("filtertype") == "closest" for node in graph.getNodes())
    dots.filter = (moderngl.NEAREST,) * 2 if closest else (moderngl.LINEAR,) * 2
    dots.use(0)
    inputs = [name for name in program if isinstance(program[name], moderngl.Attribute) and not name.startswith("gl_")]
    buffers = []
    for name in inputs:
        wide = program[name].dimension
        buffers.append((gl.buffer(corners[:, :wide].copy().tobytes()), f"{wide}f", name))
    target.use()
    gl.clear()
    gl.vertex_array(program, buffers).render(moderngl.TRIANGLE_STRIP)
    light = np.frombuffer(target.read(components=4, dtype="f4"), "f4").reshape(SIZE, SIZE, 4)
    for x, y in SPOTS:
        lines.append(f"{material.getName()}\t{x} {y}\t" + " ".join(f"{v:.5g}" for v in light[y, x, :3]))
open(os.path.join(HERE, "values.txt"), "w", encoding="utf-8").write("\n".join(lines) + "\n")
