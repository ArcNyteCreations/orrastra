# SPDX-License-Identifier: GPL-3.0-or-later
"""Writes down where the old app's cameras are and what they see: `answers/cameras.jsonl`.

    python cameras.py OUT

Run it like export.py. Each line of the answers is one camera:

- `nodes`: its nodes from the body on, each with `type`, `params` and `keys` (`setting` or `setting.x`: [frame, value, kind]).
  A camera_output stands at the end of each and is not written down.
- `mover`: the object "mover" goes evenly between these [frame, place]. `track`: the node wired into the rig.
- `picture`: width, height and the shape of a pixel.
- `at`: by frame, what the old app calls the camera (`camera_at`).
- `points` and `pixels`: places in the world and where its renderer puts them at the last frame, from the left and from the bottom; null where
  the camera can't see them.

A line with `shot` holds the nodes of a ready shot round a box.

A line with `scene` tells of `scenes/cameras.orrun`, which `python cameras.py OUT scene` makes and which is never made again: `cameras`, by frame,
what `list_cameras` says there.

A line with `steps` is a few commands one after the other, `[command, inputs]`, in a scene with a box "crate" from [1, 2, 0] to [2, 2.5, 1.5]. After each of
them `then` has what `list_cameras` says at frame 0 and at frame 48, but for the ids of nodes."""

import json
import sys
from dataclasses import replace
from pathlib import Path

import numpy as np
from orrunfx.camera import motion, shots, solve
from orrunfx.core import scene_objects as SO
from orrunfx.core.commands import Engine
from orrunfx.core.render_camera import camera_at
from orrunfx.render.orrun import ShotCamera, render_camera
from orrunfx.scene.scene import AnimatedBox, Keyframe
from orrunrender import lens

FRAMES = (-1, 0, 7, 23.5, 60, 130)
WALK = [[0, [0.0, 0.0, 1.0]], [24, [2.0, 0.0, 1.0]], [48, [3.0, 2.0, 1.5]], [120, [0.0, 4.0, 1.0]]]
TRACK = {"type": "curve_shape", "params": {"shape": "circle", "radius": 4.0, "points": 41}}
LINE = {"type": "line", "params": {"origin": [-3.0, -5.0, 1.0], "direction": [2.0, 0.3, 0.1], "length": 6.0, "points": 4}}
HD = (1920, 1080, 1.0)


def slides(setting, *keys):
    return {setting: [[f, v, "linear"] for f, v in keys]}


def cases():
    body, focus = ("camera_body", {}), ("camera_focus", {"fstop": 2.8})
    yield "a body alone", [body], {}
    yield "by angles", [("camera_body", {"aim": "by angles", "angles": [30.0, -12.0, 8.0], "position": [1.0, -3.0, 2.0]})], {}
    yield "a keyed body", [("camera_body", {"roll": 5.0}, {**slides("position.x", (0, 0.0), (48, 3.0)), **slides("roll", (0, 0.0), (24, 20.0))})], {}
    for sensor in ("full_frame", "super_35", "imax_15_70", "super_16", "red_vv", "phone"):
        yield f"sensor {sensor}", [("camera_body", {"sensor": sensor})], {}
    for fit in ("auto", "horizontal", "vertical"):
        for name, picture in (("wide", HD), ("tall", (1080, 1920, 1.0)), ("square", (1000, 1000, 1.0)), ("stretched", (1000, 1000, 2.0))):
            yield f"fit {fit} {name}", [("camera_body", {"sensor_fit": fit})], {"picture": picture}
    yield "85 mm", [body, ("camera_lens", {"focal": 85.0})], {}
    yield "by angle", [body, ("camera_lens", {"lens_unit": "angle", "angle": 75.0})], {}
    yield "squeezed", [body, ("camera_lens", {"squeeze": 2.0})], {"picture": (2048, 858, 1.0)}
    yield "breathing", [body, ("camera_lens", {"focal": 85.0, "breathing": 1.0}), ("camera_focus", {"focus": 1.5})], {}
    yield "breathing, pulled", [body, ("camera_lens", {"breathing": 2.0}), ("camera_focus", {"focus": 1.0, "pull": True, "to_on": "distance", "to_distance": 9.0, "start": 4.0})], {}
    yield "shifted", [("camera_body", {"shift_x": 0.2, "shift_y": -0.1})], {}
    yield "bent", [body, ("camera_lens", {"focal": 28.0, "k1": 0.12, "k2": -0.03, "k3": 0.01, "decentre_x": 0.02, "decentre_y": -0.01, "uneven_x": 0.05, "uneven_y": 0.02})], {}
    yield "bent, keyed", [body, ("camera_lens", {"k1": 0.1}, slides("k1", (0, 0.1), (60, 0.3)))], {}
    yield "orthographic", [("camera_body", {"shift_x": 0.1}), ("camera_lens", {"kind": "orthographic", "ortho_scale": 7.0})], {}
    for kind in ("equirectangular", "cube_face", "mirror_ball", "fisheye", "fisheye_equisolid", "fisheye_polynomial", "cylindrical"):
        yield kind, [body, ("camera_lens", {"kind": kind})], {"picture": (1000, 1000, 1.0) if kind == "cube_face" else HD}
    yield "part of a sphere", [body, ("camera_lens", {"kind": "equirectangular", "latitude_min": -30.0, "latitude_max": 60.0, "longitude_min": -90.0, "longitude_max": 100.0})], {}
    yield "part of a cylinder", [body, ("camera_lens", {"kind": "cylindrical", "longitude_min": -90.0, "longitude_max": 100.0, "cylinder_min": -0.7, "cylinder_max": 0.5})], {}
    yield "a fisheye by numbers", [body, ("camera_lens", {"kind": "fisheye_polynomial", "fisheye_poly": "0, -0.05 0 0.0001 0", "fisheye_fov": 150.0})], {}
    yield "a long fisheye", [body, ("camera_lens", {"kind": "fisheye_equisolid", "fisheye_mm": 14.0, "fisheye_fov": 120.0})], {}
    yield "focus at a distance", [body, ("camera_focus", {"focus": 3.0})], {}
    yield "focus on what it looks at", [body, focus], {}
    yield "focus on a point", [body, ("camera_focus", {"on": "point", "point": [1.0, 2.0, 0.5], "nearer": 0.2})], {}
    yield "focus on the mover", [body, ("camera_focus", {"on": "object", "object": "mover", "delay": 0.25})], {}
    yield "focus goes over", [body, ("camera_focus", {"focus": 2.0, "pull": True, "to_object": "mover", "start": 10.0, "length": 20.0, "ease": "ease in"})], {}
    for move, amount in (("push in", 2.0), ("truck", -1.5), ("pedestal", 1.0), ("pan", 40.0), ("tilt", 25.0), ("roll", 15.0), ("orbit", 120.0),
                         ("rise and look down", 3.0), ("dolly zoom", 1.8), ("zoom", 2.5), ("rack focus", 2.0), ("whip pan", 70.0)):
        yield move, [body, focus, ("camera_move", {"move": move, "amount": amount, "start": 5.0, "length": 40.0})], {}
    yield "push past it", [body, ("camera_move", {"amount": 9.0})], {}
    yield "push in by angles", [("camera_body", {"aim": "by angles"}), ("camera_move", {"amount": 9.0})], {}
    for ease in ("smooth", "linear", "ease in", "ease out"):
        yield f"eased {ease}", [body, ("camera_move", {"move": "truck", "ease": ease, "length": 60.0})], {}
    yield "at once", [body, ("camera_move", {"move": "pan", "amount": 30.0, "start": 20.0, "length": 0.0})], {}
    for rig in ("tripod", "dolly", "crane", "steadicam", "car mount", "drone"):
        yield f"{rig} after the mover", [body, ("camera_rig", {"rig": rig, "follow": "mover"})], {}
        yield f"{rig} that turns", [body, ("camera_rig", {"rig": rig, "follow": "mover", "turn": True})], {}
        yield f"{rig} by angles", [("camera_body", {"aim": "by angles", "angles": [10.0, 5.0, 0.0]}), ("camera_rig", {"rig": rig, "follow": "mover"})], {}
    yield "a turning rig by angles", [("camera_body", {"aim": "by angles"}), ("camera_rig", {"rig": "drone", "follow": "mover", "turn": True, "bank": 1.5})], {}
    yield "a dolly on its track", [body, ("camera_rig", {"rig": "dolly"}, slides("along", (0, 0.0), (72, 1.0)))], {"track": TRACK}
    yield "a dolly that looks ahead", [body, ("camera_rig", {"rig": "dolly", "look_ahead": True}, slides("along", (0, 0.1), (72, 0.9)))], {"track": LINE}
    yield "a swinging crane", [body, ("camera_rig", {"rig": "crane", "arm": 3.0}, {**slides("swing", (0, 0.0), (48, 90.0)), **slides("lift", (0, 0.0), (48, 45.0))})], {}
    yield "a loose rig", [body, ("camera_rig", {"rig": "tripod", "follow": "mover", "own_weight": False, "weight": 0.8, "damping": 0.3, "offset": [0.5, 0.0, 0.2]})], {}
    yield "kept in a box", [body, ("camera_rig", {"follow": "mover", "limit": True, "low": [-1.0, -7.0, 0.0], "high": [1.5, -3.0, 1.7]})], {}
    yield "an operator on the mover", [body, ("camera_operator", {"follow": "mover"})], {}
    yield "an operator with room", [body, ("camera_operator", {"follow": "mover", "at_x": -0.33, "at_y": 0.2, "dead": 0.25, "lead": 0.4, "overshoot": 1.0, "height": 0.4})], {}
    yield "an operator on a point", [body, ("camera_operator", {"point": [4.0, 0.0, 2.0], "amount": 0.5})], {}
    yield "an operator who takes over", [body, ("camera_operator", {"follow": "mover", "speed": 0.0}, slides("amount", (10, 0.0), (40, 1.0)))], {}
    yield "an operator with a zoom", [body, ("camera_operator", {"follow": "mover", "at_x": 0.5}), ("camera_move", {"move": "zoom", "amount": 3.0})], {}
    yield "all the way round", [("camera_body", {"position": [1.0, 1.5, 1.2]}), ("camera_operator", {"follow": "mover", "delay": 0.0})], {}
    for shake in ("handheld_still", "handheld_gentle", "handheld_restless", "walking", "running", "searching", "car", "rough_road", "spaceship"):
        yield f"shake {shake}", [body, ("camera_shake", {"shake": shake})], {}
    yield "a long shake", [body, ("camera_shake", {"shake": "running", "speed": 6.0, "seed": 7, "strength": 2.0, "move": 0.5, "turn": 1.5, "scale": 3.0})], {}
    yield "a shake with a long lens", [body, ("camera_lens", {"focal": 200.0}), ("camera_shake", {})], {}
    yield "a shake that minds no lens", [body, ("camera_lens", {"focal": 200.0}), ("camera_shake", {"lens_aware": False})], {}
    yield "blows", [body, ("camera_impact", {"frames": "5 22:2.5, 58:40", "place": [0.0, 20.0, 0.0], "strength": 3.0, "seed": 3})], {}
    yield "one long blow", [body, ("camera_impact", {"frames": "0:0.5", "sound_speed": 0.0, "hold": 3.0, "reach": 3.0, "most": 0.1})], {}
    yield "a pair", [body, ("camera_stereo", {"eye_distance": 60.0, "converge": 3.0})], {}
    yield "its own size", [("camera_body", {"sensor_fit": "vertical"}), ("camera_output", {"width": 1080, "height": 1920})], {}
    yield "all at once", [("camera_body", {"sensor": "super_35", "exposure": 0.5}, slides("position.z", (0, 1.0), (60, 2.5))),
                          ("camera_lens", {"focal": 32.0, "k1": 0.03, "breathing": 0.8}), ("camera_rig", {"follow": "mover"}),
                          ("camera_operator", {"follow": "mover", "at_x": 0.3}), ("camera_move", {"move": "dolly zoom", "amount": 1.5, "start": 30.0}),
                          ("camera_shake", {"shake": "walking"}), ("camera_focus", {"on": "object", "object": "mover"})], {}


def camera(e, nodes, more, name="Camera"):
    """Makes the nodes and gives the camera's own."""
    last, own = None, {}
    for kind, params, *keys in nodes:
        if kind == "camera_output":
            own = params
            continue
        node = e.create_node(kind, params=params)["id"]
        for setting, all_ in (keys[0] if keys else {}).items():
            setting, _, part = setting.partition(".")
            e.set_keyframes(node, setting, all_, part or None)
        if last is not None:
            e.connect(last, "camera", node, "camera")
        if kind == "camera_rig" and "track" in more:
            line = e.create_node(more["track"]["type"], params=more["track"]["params"])["id"]
            e.connect(line, "geometry", node, "track")
        last = node
    out = e.create_node("camera_output", params={"name": name, **own})["id"]
    e.connect(last, "camera", out, "camera")
    return out


def fresh(picture=HD):
    solve.forget()
    motion.use(None)
    e = Engine()
    keys = [Keyframe(f / 24.0, tuple(p), (0.0, 0.0, 0.0, 1.0)) for f, p in WALK]
    e.scene.animated_boxes.append(AnimatedBox("mover", (0.2, 0.2, 0.2), keys))
    e.scene.render = replace(e.scene.render, width=picture[0], height=picture[1], options={**e.scene.render.options, "pixel_aspect": picture[2]})
    return e


def rounded(x):
    if isinstance(x, dict):
        return {k: rounded(v) for k, v in x.items()}
    if isinstance(x, (list, tuple)):
        return [rounded(v) for v in x]
    return float(f"{x:.13g}") if isinstance(x, float) else x


def answer(name, nodes, more):
    picture = more.get("picture", HD)
    e = fresh(picture)
    out = camera(e, nodes, more)
    at = {str(f): camera_at(e.scene, f, out) for f in FRAMES}
    now = at[str(FRAMES[-1])]
    w, h = now.get("size") or picture[:2]
    shot = ShotCamera(tuple(now["eye"]), tuple(now["target"]), tuple(now["up"]), np.radians(now["fov"]), lens=now.get("lens"))
    cam = render_camera(shot, w, h, {"pixel_aspect": picture[2]})
    pos, right, up, ahead = cam.basis()
    way = [[x, y, z] for x in (-1.1, -0.2, 0.7) for y in (-0.5, 0.3) for z in (1.0, 3.0)] + [[2.0, 0.4, 0.3], [0.5, 3.0, -0.2], [-0.4, 0.2, -1.5]]
    points = [[round(float(v), 4) for v in pos + 2.0 * (x * right + y * up + z * ahead)] for x, y, z in way]
    pixels, seen = lens.project(cam, points)
    line = {"case": name, "nodes": [{"type": k, "params": p, **({"keys": keys[0]} if keys else {})} for k, p, *keys in nodes], "picture": picture,
            **({"mover": WALK} if "mover" in json.dumps(nodes) else {}), **({"track": more["track"]} if "track" in more else {}), "at": at,
            "points": points, "pixels": [list(map(float, p)) if s else None for p, s in zip(pixels, seen, strict=True)]}  # fmt: skip
    return rounded(line)


def told(e, frame):
    """What list_cameras says, by names."""
    got = e.list_cameras(frame)
    names = {c["camera"]: c["name"] for c in got["cameras"]}
    return {"in_use": names.get(got["in_use"], ""), "cuts": got["cuts"],
            "cameras": {c["name"]: {"size": c["size"], "at": c.get("at"), **({"error": c["error"]} if "error" in c else {})} for c in got["cameras"]}}  # fmt: skip


def crate(e):
    e.create_node("field_box", "crate", {"center": [1.5, 2.25, 0.75], "size": [1.0, 0.5, 1.5]})
    e.set_node_flag("crate", "display")


STEPS = [
    [["create_camera", {}]],
    [["create_camera", {"name": "Close", "eye": [1.0, -4.0, 2.0], "target": [1.5, 2.0, 1.0], "fov": 30.0}], ["create_camera", {"name": "Close", "use": False}], ["use_camera", {"camera": "Close 2"}], ["use_camera", {}]],
    [["create_camera", {"name": "A", "eye": [0.0, -5.0, 1.0], "target": [0.0, 0.0, 1.0]}], ["aim_camera", {"camera": "A", "eye": [1.0, -5.0, 2.0]}], ["aim_camera", {"camera": "A", "target": [0.0, 2.0, 0.5], "roll": 10.0}], ["aim_camera", {"camera": "A", "fov": 50.0}]],
    [["create_camera", {"name": "B", "eye": [0.0, -5.0, 1.0], "target": [0.0, 0.0, 1.0]}], ["focus_camera", {"camera": "B", "on": 3.5, "fstop": 2.0}], ["focus_camera", {"camera": "B", "on": [0.0, 1.0, 1.0]}], ["focus_camera", {"camera": "B", "on": 2.0, "pull_from": 10.0, "pull_over": 24.0}],
     ["focus_camera", {"camera": "B", "on": [0.0, 4.0, 1.0], "pull_from": 40.0}]],
    [["create_camera", {"name": "C", "eye": [0.0, -5.0, 1.0], "target": [0.0, 0.0, 1.0]}],
     ["direct_camera", {"camera": "C", "shot": [{"do": "move", "move": "push in", "amount": 2.0, "start": 0.0, "length": 40.0}, {"do": "lens", "focal": 85.0}, {"do": "shake", "shake": "walking"}]}],
     ["direct_camera", {"camera": "C", "shot": [{"do": "move", "move": "pan", "amount": 20.0, "start": 10.0, "length": 20.0}, {"do": "body", "sensor": "super_35"}, {"do": "operator", "point": [1.0, 0.0, 1.0]}, {"do": "operator", "amount": 0.5}]}]],
    [["create_camera", {"name": "One", "eye": [0.0, -5.0, 1.0], "target": [0.0, 0.0, 1.0]}], ["create_camera", {"name": "Two", "eye": [3.0, -5.0, 1.0], "target": [0.0, 0.0, 1.0], "use": False}], ["cut_to_camera", {"camera": "Two", "frame": 20}], ["cut_to_camera", {"camera": "One", "frame": 40}],
     ["cut_to_camera", {"camera": "Two", "frame": 40}]],
]  # fmt: skip


def scene():
    """Made-up: a crate that moves, a camera that hangs on it, one that slides by, and a cut from one to the other."""
    e = fresh((2048, 858, 1.0))
    e.scene.animated_boxes.clear()
    e.create_node("field_box", "crate", {"center": [0.0, 0.0, 0.5], "size": [1.0, 0.6, 1.0]})
    e.create_node("field_transform", "crate_moves", {"rotate": [0.0, 0.0, 30.0], "translate": [0.5, 0.0, 0.0]})
    e.connect("crate", "field", "crate_moves", "field")
    e.set_node_flag("crate_moves", "display")
    e.set_keyframe("crate_moves", "translate.x", 0, 0.5, "linear"), e.set_keyframe("crate_moves", "translate.x", 48, 2.5, "linear")
    one = camera(e, [("camera_body", {"position": [1.0, -4.0, 2.0], "sensor": "super_35"}, slides("roll", (0, 0.0), (48, 10.0))), ("camera_lens", {"focal": 32.0, "squeeze": 1.5})], {}, "On the crate")
    e.set_object_props(one, {"parent": SO.of_node(e.scene.graph, "crate_moves") or "crate_moves"})
    camera(e, [("camera_body", {"sensor_fit": "vertical"}), ("camera_move", {"move": "truck", "amount": 1.5, "length": 60.0}), ("camera_output", {"width": 1080, "height": 1350})], {}, "Slides")
    e.use_camera(one)
    e.cut_to_camera("Slides", 30)
    return e


def main(out: Path):
    lines = [answer(*case) for case in cases()]
    e = Engine()
    e.load_scene(str(out / "scenes" / "cameras.orrun"))
    lines.append(rounded({"scene": "cameras.orrun", "cameras": {str(f): told(e, f) for f in FRAMES if f >= 0}}))
    for steps in STEPS:
        e = fresh()
        e.scene.animated_boxes.clear()  # with one there, create_camera breaks
        crate(e)
        then = []
        for command, inputs in steps:
            getattr(e, command)(**inputs)
            then.append({str(f): told(e, float(f)) for f in (0, 48)})
        lines.append(rounded({"steps": steps, "then": then}))
    for name in shots.SHOTS:
        for subject, center, size, aspect in (("mover", [1.0, 2.0, 0.9], [0.6, 0.4, 1.8], 16 / 9), ("", [0.0, 0.0, 3.0], [9.0, 4.0, 2.0], 0.8)):
            nodes, picture = shots.build(name, subject, center, size, aspect)
            nodes = [{"type": k, "params": p} for k, p in nodes]
            lines.append(rounded({"shot": name, "subject": subject, "center": center, "size": size, "aspect": aspect, "nodes": nodes, "picture": picture}))
    text = "\n".join(json.dumps(x, ensure_ascii=False, separators=(",", ":")) for x in lines) + "\n"
    (out / "answers" / "cameras.jsonl").write_text(text, encoding="utf-8")


if __name__ == "__main__":
    if sys.argv[2:] == ["scene"]:
        scene().save_scene(str(Path(sys.argv[1]) / "scenes" / "cameras.orrun"))
    else:
        main(Path(sys.argv[1]))
