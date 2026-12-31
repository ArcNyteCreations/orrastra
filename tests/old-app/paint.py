# SPDX-License-Identifier: GPL-3.0-or-later
"""Writes what the old app's paint nodes come to: masks, textures and layers, as numbers at some places of a surface. Run by the old
app's own Python with NumPy and SciPy, from this folder; it needs neither its compiled core nor a graphics card:

    python paint.py OUT

The old app's reference on the processor does the work (`orrunfx.paint.core`), which its card was held to. README.md says how to read
the file."""

import itertools
import json
import sys
from pathlib import Path
from types import SimpleNamespace

import numpy as np
from orrunfx.core import nodegraph as G
from orrunfx.paint import textures
from orrunfx.paint import filters
from orrunfx.paint.core import layers as L
from orrunfx.paint.generators import expand_masks

MANY = 24
textures.LUMA = np.array([0.2126729, 0.7151522, 0.0721750])  # how bright a color is where red, green and blue are those of Rec.709, as ours are
CHANNELS = {"albedo": 3, "roughness": 1, "metal": 1, "specular": 1, "normal": 3, "height": 1, "emission": 3, "opacity": 1, "coat": 1, "anisotropy": 1, "tangent": 3}
L.CLIP01 = {"roughness", "specular", "metal", "anisotropy", "opacity", "coat"}  # as its card has it


def unit(v):
    return v / np.maximum(np.linalg.norm(v, axis=-1, keepdims=True), 1e-12)


class Places:
    """Some places of a surface that lies in no order, with all that the old app measures of one."""

    def __init__(self):
        draw = np.random.default_rng(7)
        real = lambda v: np.asarray(np.float32(v), np.float64)  # what a file gives back
        self.positions = real(np.round(draw.uniform(-0.6, 0.6, (MANY, 3)), 4))
        self.normals = unit(real(np.round(unit(draw.normal(size=(MANY, 3))), 5)))
        self.radius = np.zeros(MANY)
        self.opacity = np.ones(MANY)
        self.bakes = {"curvature": real(np.round(draw.uniform(-1, 1, MANY), 4)), **{k: real(np.round(draw.uniform(0, 1, MANY), 4)) for k in ("ao", "cavity", "thickness")}}
        n = self.normals
        first = unit(np.cross(np.where(np.abs(n[:, 2:3]) < 0.9, [[0.0, 0.0, 1.0]], [[1.0, 0.0, 0.0]]), n))
        self.frames = np.stack([first, np.cross(n, first), n], 2)
        self.meta, self.layers = {}, []
        self.base = {
            "albedo": np.tile([0.5, 0.25, 0.1], (MANY, 1)), "roughness": np.full(MANY, 0.4), "metal": np.full(MANY, 0.2), "specular": np.full(MANY, 0.5),
            "normal": n.copy(), "height": np.full(MANY, 0.3), "emission": np.tile([0.0, 0.1, 0.7], (MANY, 1)), "opacity": np.full(MANY, 0.9), "coat": np.full(MANY, 0.1),
            "anisotropy": np.zeros(MANY), "tangent": first.copy(),
        }  # fmt: skip

    def __len__(self):
        return MANY


class Calls:
    """What a texture asks of the stack it is in."""

    def run(self, samples, ch, spec):
        return L._fill_values(samples, ch, spec)

    def masks(self, samples, masks):
        return masked(samples, masks)

    def project(self, spec):
        raise NotImplementedError

    fill = project


def source(s, ch, spec):
    if "tex" not in spec:
        v = L._fill_values(s, ch, spec)
    else:
        v = textures.evaluate(s, ch, spec, Calls())[0]
    v = np.asarray(v, np.float64).reshape(MANY, -1)
    width = CHANNELS[ch]
    return v[:, 0] if width == 1 else v if v.shape[1] == 3 else v.repeat(3, 1)


def masked(s, masks):
    """A chain of masks. Its card also knows groups and filters, which the reference has not."""
    outer, m = [], None

    def put(m, v, op):
        if m is None or op == "replace":
            return v
        return {"multiply": lambda: m * v, "add": lambda: np.minimum(m + v, 1), "subtract": lambda: np.maximum(m - v, 0), "max": lambda: np.maximum(m, v), "min": lambda: np.minimum(m, v)}[op]()

    for d in expand_masks(masks):
        k = L.Mask(**{a: b for a, b in d.items() if a != "node"})
        if not k.enabled:
            continue
        group = k.params.get("group") if k.kind == "constant" else None
        if group == "start":
            outer.append(m)
            m = None
            continue
        if group == "end":
            v = 1 - m if k.invert else m
            m = put(outer.pop(), v * k.opacity, k.op)
            continue
        if k.kind == "filter":
            before = np.ones(MANY) if m is None else m
            v = np.clip(filters.point(filters.check(k.params, mask=True), before[:, None])[:, 0], 0, 1)
            v = np.clip((v - k.lo) / max(k.hi - k.lo, 1e-9), 0, 1)
            v = 1 - v if k.invert else v
            m = before + k.opacity * (v - before)
            continue
        if k.kind == "texture":
            v = textures.luma(textures.evaluate(s, "albedo", k.params["source"], Calls())[0])
            k = L.Mask("paint", {}, k.op, k.lo, k.hi, k.contrast, k.invert, k.opacity, True, v)
        m = put(m, k.evaluate(s), k.op)
    return np.ones(MANY) if m is None else m


def painted(s, stack, base):
    """What is seen of a stack of layers over `base`."""
    now = {k: v.copy() for k, v in base.items()}
    for d in stack:
        if not d.get("enabled", True):
            continue
        much = d["opacity"] * masked(s, d["masks"])
        if d["kind"] == "folder":
            for ch, v in painted(s, d["layers"], now).items():
                w = much[:, None] if v.ndim == 2 else much
                o = now[ch] + w * (v - now[ch])
                now[ch] = unit(o) if ch in L.VECTORS else o
        elif d["kind"] == "filter":
            spec = filters.check(d["filter"])
            for ch in spec["channels"]:
                v = filters.settle(ch, filters.point(spec, now[ch].reshape(MANY, -1))).reshape(now[ch].shape)
                now[ch] = L._blend(now[ch], v, much, "normal", ch, s.normals)
        else:
            layer = L.Layer("", "fill", channels={c: {a: b for a, b in v.items() if a != "node"} for c, v in d["channels"].items()}, blend=d.get("blend", {}))
            for ch, spec in layer.channels.items():  # without its rule for old records, by which specular also sets metal
                now[ch] = L._blend(now[ch], source(s, ch, spec), much, layer.blend_mode(ch), ch, s.normals)
    return now


def cook(nodes, wires, name, known):
    if name not in known:
        kind = G.node_type(nodes[name]["type"])
        inputs = {i.name: None for i in kind.inputs}
        for a, b in wires:
            node, socket = b.split(".")
            if node == name:
                other, out = a.split(".")
                inputs[socket] = cook(nodes, wires, other, known)[out]
        known[name] = kind.cook(SimpleNamespace(node_id=name), inputs, {**kind.defaults, **nodes[name]["params"]})
    return known[name]


def other(kind, name, spec):
    """Some other values for a setting."""
    now = kind.defaults[name]
    if spec.choices:
        return [c for c in spec.choices if c != now]
    if spec.toggle:
        return [not now]
    if spec.text:
        return []
    if name in ("axis", "direction", "feed"):
        return [[0.6, -0.4, 0.3]]
    if spec.vector:
        return [[0.3, 0.1, 0.45]] if spec.min >= 0 else [[0.1, -0.2, 0.05]]
    if spec.integer:
        return [2, 7]
    lo, hi = max(spec.min, spec.soft_min), min(spec.max, spec.soft_max)
    return [float(f"{lo + (hi - lo) * part:.3g}") for part in (0.2, 0.7)]


# not one place alone: a named face, what lies beside it, files; and whole records, which came from old commands
SKIP = {"mask_data", "mask_feature", "mask_feature_id", "mask_flood", "tex_data", "tex_image"}


def cases():
    noise = {"type": "tex_noise", "params": {"scale": 0.3}}
    for name in sorted(G.NODE_TYPES):
        if not name.startswith(("mask_", "tex_")) or name in SKIP:
            continue
        kind = G.node_type(name)
        start = {}
        if "pitch" in kind.params:
            start = {"pitch": 0.1, "streak": 0.4, "radius": 0.5}
        elif name == "mask_drips":
            start = {"length": 0.4, "width": 0.08, "amount": 0.9}
        elif name == "mask_dust":
            start = {"amount": 0.9, "spread": 0.9, "scale": 0.2}
        elif name == "mask_filter":
            start = {"filter": "levels", "gamma": 2.0}
        elif name == "mask_region":
            start = {"radius": 0.5, "half": [0.4, 0.5, 0.3], "falloff": 0.2}
        elif "scale" in kind.params:
            start = {"scale": 0.2}
        wires, more = [], {}
        for i in kind.inputs:
            if i.type == "texture":
                more["t" + i.name] = noise if i.name != "b" else {"type": "tex_cells", "params": {"scale": 0.3}}
                wires.append([f"t{i.name}.texture", f"it.{i.name}"])
            elif name in ("tex_mask", "mask_filter"):
                more["m"] = {"type": "mask_noise", "params": {"scale": 0.3}}
                wires.append(["m.mask", f"it.{i.name}"])
        out = kind.outputs[0].name
        tries = [{}]
        for setting, spec in kind.params.items():
            if name == "mask_filter" and setting in ("filter", "size", "amount", "push", "scale", "octaves", "seed"):
                continue  # these look at what lies beside a place
            tries += [{setting: v} for v in other(kind, setting, spec)]
        if name == "tex_grooves":  # each pattern has settings of its own
            tries += [{"pattern": p, "profile": q, "axis": [0.2, 0.3, 0.9], "bands": 0.4} for p, q in itertools.product(("linear", "turned", "milled", "weld"), ("noise", "periodic"))]
        if "auto" in kind.params:  # its own range goes by the box of the shape
            start |= {"auto": False, "start": -0.4, "end": 0.3}
            tries = [t for t in tries if "auto" not in t]
        if name == "mask_region":
            tries.append({"shape": "box"})
            tries.append({"falloff": 0.0})
        for t in tries:
            yield {**more, "it": {"type": name, "params": {**start, **t}}}, wires, f"it.{out}"
        if out == "mask" and name != "mask_filter":  # over another mask, in each way
            before = {"m": {"type": "mask_noise", "params": {"scale": 0.3}}}
            for op in ("multiply", "add", "subtract", "max", "min", "replace") if name in ("mask_noise", "mask_edge_wear") else ("max",):
                yield {**more, **before, "it": {"type": name, "params": {**start, "op": op, "strength": 0.7, "invert": True}}}, [*wires, ["m.mask", "it.mask"]], "it.mask"

    # layers: every way to mix in every channel, over the plain look
    chosen = {"albedo": [0.8, 0.3, 0.6], "roughness": 0.7, "metal": 0.9, "specular": 0.3, "normal": [0.3, 0.2, 0.9], "height": 0.6, "emission": [1.5, 0.2, 0.0], "opacity": 0.4, "coat": 0.8, "anisotropy": 0.6, "tangent": [0.4, 0.8, 0.1]}
    see = lambda c: "see_through" if c == "opacity" else c
    every = {**{f"set_{c}": True for c in chosen}, **{see(c): v for c, v in chosen.items()}}
    mask = {"m": {"type": "mask_noise", "params": {"scale": 0.3}}}
    for mode in ("auto", "normal", "multiply", "add", "subtract", "screen", "overlay", "detail"):
        own = {k: v for k, v in every.items() if not (mode in ("subtract", "detail") and "emission" in k)}  # under 0 on the old processor, not on its card
        yield {**mask, "it": {"type": "paint_fill", "params": {**own, "blend": mode, "opacity": 0.8}}}, [["m.mask", "it.mask"]], "it.layers"
    yield {"it": {"type": "paint_fill", "params": {**every, "blend": "multiply", "blends": '{"albedo": "screen", "coat": "normal"}'}}}, [], "it.layers"
    textures_of = {
        "n": {"type": "tex_noise", "params": {"scale": 0.3, "low": [0.1, 0.2, 0.3], "high": [0.9, 0.5, 0.4]}},
        "b": {"type": "tex_bump", "params": {"scale": 0.2, "strength": 0.6}},
        "g": {"type": "tex_grooves", "params": {"pitch": 0.1, "streak": 0.4, "strength": 0.5}},
        "it": {"type": "paint_fill", "params": {"opacity": 0.6}},
    }
    wires = [["n.texture", "it.albedo"], ["n.texture", "it.roughness"], ["n.texture", "it.specular"], ["b.texture", "it.normal"], ["g.texture", "it.tangent"], ["g.texture", "it.coat"]]
    yield textures_of, wires, "it.layers"
    yield {**textures_of, "it": {"type": "paint_fill", "params": {"blend": "normal"}}}, [["g.texture", "it.normal"]], "it.layers"
    two = {
        **mask,
        "a": {"type": "paint_fill", "params": {**every, "opacity": 0.5}},
        "b": {"type": "paint_fill", "params": {"albedo": [0.1, 0.9, 0.2], "blend": "multiply"}},
    }
    yield {**two, "it": {"type": "paint_folder", "params": {"opacity": 0.6}}}, [["m.mask", "it.mask"], ["a.layers", "b.layers"], ["b.layers", "it.inside"]], "it.layers"
    yield {**two, "it": {"type": "paint_folder", "params": {}}}, [["m.mask", "b.mask"], ["a.layers", "it.layers"], ["b.layers", "it.inside"]], "it.layers"
    yield {**two, "a": {"type": "paint_fill", "params": {**every, "enabled": False}}, "it": {"type": "paint_fill", "params": {}}}, [["a.layers", "it.layers"]], "it.layers"
    for p in ({"filter": "levels", "in_low": 0.1, "in_high": 0.6, "gamma": 2.0, "out_low": 0.2, "out_high": 0.7}, {"filter": "hue", "hue": 70.0, "saturation": 1.4, "brightness": 0.8}):
        yield {**mask, "it": {"type": "paint_filter", "params": {**p, "opacity": 0.7, "on_coat": True}}}, [["m.mask", "it.mask"]], "it.layers"


def short(v):
    v = np.asarray(v, np.float64)
    return [float(f"{x:.7g}") for x in v.ravel()]


def main(out: Path):
    s = Places()
    first = {"places": short(s.positions), "facing": short(s.normals), **{k: short(v) for k, v in s.bakes.items()}, "under": {k: short(v[0]) for k, v in s.base.items() if k not in ("normal", "tangent")}}
    lines = [first]
    for nodes, wires, read in cases():
        name, socket = read.split(".")
        made = cook(nodes, wires, name, {})[socket]
        if socket == "mask":
            result = short(masked(s, list(made)))
        elif socket == "texture":
            result = {}
            for ch in ("albedo", "roughness", "normal", "tangent"):
                if ch == "normal" and nodes[name]["type"] not in ("tex_grooves", "tex_bump") or ch == "tangent" and nodes[name]["type"] != "tex_grooves":
                    continue
                if nodes[name]["type"] == "tex_bump" and ch != "normal":
                    continue
                result[ch] = short(source(s, ch, made))
        else:
            under = s.base
            result = {k: short(v) for k, v in painted(s, list(made), under).items() if np.abs(v - under[k]).max() > 1e-9}
        lines.append({"nodes": nodes, "wires": wires, "read": read, "result": result})
    text = "".join(json.dumps(line, separators=(",", ":")) + "\n" for line in lines)
    (out / "paint.jsonl").write_text(text, "utf-8")
    print(len(lines) - 1, "cases")


if __name__ == "__main__":
    main(Path(sys.argv[1]))
