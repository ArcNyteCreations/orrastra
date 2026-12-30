# SPDX-License-Identifier: GPL-3.0-or-later
"""Writes tables of what the old app's small calculators answer: expressions, Point Code, key curves and random numbers. Run by
the old app's own Python, from this folder:

    python tables.py OUT

Each table is one file with a case a line. README.md says how to read them."""

import random
import sys
from pathlib import Path

import cases
import numpy as np
from export import write
from orrunfx.anim import curve as C
from orrunfx.anim import keys as K
from orrunfx.anim import modifiers as M
from orrunfx.core import animation as A


def full(x: float):
    return float(f"{x:.13g}") if np.isfinite(x) else str(x)


def tried(do) -> dict:
    try:
        return {"result": do()}
    except (ValueError, A.RefError, ZeroDivisionError, OverflowError) as e:
        return {"refused": str(e)[:300]}


# -- expressions: at frames 0, 1, 10.5 and -7, 24 frames a second, with this channel's own value 2.5, in pass 3 of a loop, and
# two other settings to read
FRAMES = (0.0, 1.0, 10.5, -7.0)
OTHERS = {"box.size.x": 0.75, "ball.radius": 1.25}
SOME = {1: ["0.3", "-0.7", "0", "F * 0.1", "1"], 2: ["0.3, 2", "-0.7, 0.5", "F, 7", "2, F"], 3: ["F, 0, 5", "0.3, 5, 0", "0, 2, F * 0.1", "1, 1, 1"], 5: ["F, 0, 10, 2, 4", "F, 5, 5, 2, 4", "F, 10, 0, -1, 1"]}
COUNTS = {"atan2": [2], "pow": [2], "min": [1, 2, 3], "max": [1, 2, 3], "log": [1, 2], "round": [1, 2], "clamp": [3], "lerp": [3], "smoothstep": [3], "fit": [5], "rand": [1, 2], "noise": [1, 2]}
EXPRESSIONS = """
F * 2 + T
FPS
value * 1.5
I
pi * e
1 + 2 * 3 - 4 / 5
-2 ** 2
2 ** -1
2 ** 3 ** 2
(-8) ** (1 / 3)
7 // 2
-7 // 2
7 % 3
-7 % 3
7.5 % -2
F // 4 + F % 4
1e3 + .5 + 5. + 1_000
0x1F + 0b101 + 0o17
+F - -F
not F
not 0
F and 5
F or 5
0 or 0
1 < 2 < 3
1 < F < 5
3 > 2 > 2
F == 1
F != 1
F >= 1
F <= 1
1 if F > 5 else 2
(1 if F > 5 else 2) + 3
1 if F > 5 else 2 if F > 0 else 3
True + True
True
round(0.5) + 10 * round(1.5) + 100 * round(2.5)
round(-0.5)
round(2.675, 2)
round(1234.5, -2)
sin(F * 0.1) * 0.2 + 1
ch("box.size.x") * 2
ch('ball.radius') + F
value + noise(T * 3) * 0.05
fit(F, 0, 48, 0, 2)
rand(F)
rand(F + 0.5, 3)
rand(2, 1.9)
rand(-3) - rand(3)
rand(1e12)
noise(-0.5, 2)
noise(F * 0.37, -4)
abs(-3) + floor(-1.5) + ceil(-1.5)
min(3, 1, 2) + max(3, 1, 2)
(1,)
[1, 2]
x
f
sin
sin()
sin(1, 2)
sin(x=1)
tanh(1)
F.real
F[0]
"text"
"a" * 3
1 +
1 2
)
F = 3
F & 1
F | 1
~1
1 << 2
F is 1
1 in (1, 2)
lambda: 1
__import__("os")
ch(F)
ch()
ch("nobody.size")
ch("box.size.x", 2)
None
1j
1 / 0
1 % 0
F / (F - 1)
sqrt(-1)
log(0)
asin(2)
exp(1000)
10.0 ** 400
2 ** 1001
2 ** 1000
9 ** 999
1e308 * 10
floor(1e300)
rand(1e300)
max()
clamp(5, 3, 1)
# nothing
F # with a note
 F + 1 
F +\t1
(F
+ 1)
F
+ 1
""".strip("\n").split("\n")  # fmt: skip


def expressions() -> list:
    texts = [t for t in EXPRESSIONS if t not in ("(F", "+ 1)", "+ 1")] + ["", "   ", "(F\n+ 1)", "F\n+ 1", "F +\t1", "+".join(["1"] * 1001), "+".join(["1"] * 50), "(" * 59 + "F" + ")" * 59, "-" * 60 + "1", "-" * 61 + "1", "1;2", "F、1", "½", "٣"]
    for name in sorted(A.FUNCTIONS):
        for n in COUNTS.get(name, [1]):
            rows = SOME.get(n) or [*SOME[3]]
            texts += [f"{name}({a})" for a in rows]

    def ch(name: str) -> float:
        if name not in OTHERS:
            raise A.RefError(f"nothing is called {name!r}")
        return OTHERS[name]

    out = []
    for t in dict.fromkeys(texts):
        got = tried(lambda t=t: A.Expression(t))
        if "refused" in got:
            out.append({"text": t, **got})
            continue
        at = [tried(lambda f=f: full(got["result"].evaluate({"F": f, "T": f / 24.0, "FPS": 24.0, "value": 2.5, "I": 3}, ch))) for f in FRAMES]  # noqa: B023
        out.append({"text": t, "at": [a.get("result", {"refused": a.get("refused")}) for a in at]})
    return out


# -- Point Code: run by the Point Code node on `sheet` of sources.json, a, b, c and d being its four settings
ARGS = {1: ["@na", "@ha", "@P", "3"], 2: ["@na, @nb", "@P, @v", "@ha, @hb", "@P, 0.5"], 3: ["@P, 0, 0.3", "@na, @nb, @nc", "@ha, -1, 1"], 4: ["@P, time, 3, 2"], 5: ["@na, 0.2, 0.9, 5, 1", "@ha, 1, -1, 0, 10"]}
ONLY = {"length": ["@P", "@uv", "@Cd"], "normalize": ["@P", "@uv", "@P * 0"], "dot": ["@P, @v", "@uv, @uv"], "distance": ["@P, @v"], "cross": ["@P, @v", "@P, vec(0, 0, 1)"], "vec": ["@na", "@na, @nb", "@na, 2, @nb", "@na, 2, 3, 4", "@P"],
        "rand": ["index", "@na", "@P", "index, 7", "-index, 3"], "rand3": ["index", "@P, 7"], "noise": ["@na * 5", "@uv * 3", "@P * 4", "@P * 4, time", "@P * 4, time, 9"], "noise3": ["@P * 4", "@P * 4, 0.3, 9"],
        "fbm": ["@P * 4", "@P * 4, time", "@P * 4, time, 3", "@P * 4, time, 5, 9"], "curl": ["@P * 4", "@P * 4, time, 2", "@P * 4, 0, 3, 9"], "rotate": ["@P, vec(0, 0, 1), 90", "@v, @P, 33.3", "@v, @P * 0, 40"],
        "where": ["@na > 0.5, 1, 2", "@na > 0.5, @P, @v", "@i == 2, @P, 0", "1, 2, 3"], "temperature": ["@na * 6000", "500", "20000"]}  # fmt: skip
CODES = """@P = @P * $a + vec($b, $c, $d)
@out = time + frame * 10 + dt * 100
@out = index / count
@out = pi + tau * e
@out = @P.x + @P.y * @P.z
@P.z = 0
@P.zz = 0
@out = @P.xy
@Cd.r = 1
@Cd.g += 0.5
@fresh.x = 1
@fresh = 1
@fresh += 1
@fresh = vec(1, 2, 3)|@out = @fresh.y
@life += 1|@v += 1|@age = @life
@Cd = @na
@pscale = @P
@P = 1
@i = @na
@i = 2.7
@out = @i / 2
@out = 7 / 2 + 7 % 3 + -7 % 3
@out = @ha % @hb
@out = @ha / @hb
@out = @ha ** 2 + 2 ** @hb
@out = -@na ** 2
@out = @ha ** 0.5
@out = 1 if @na > 0.5 else 0
@out = @na > 0.5
@out = @na > 0.2 and @na < 0.8 or @i == 3
@out = not @na > 0.5
@out = 0.2 < @na < 0.8
@out = @P > 0
x = 2|x *= 3|x -= 1|x /= 2|@out = x
x = @P|x.y = 5|@out = x
if @na > 0.5:|    @out = 1
if @na > 0.5:|    @Cd = vec(1, 0, 0)|elif @nb > 0.5:|    @Cd = vec(0, 1, 0)|else:|    @Cd = vec(0, 0, 1)
if @P.x > 0:|    if @P.y > 0:|        @P.z = 1
if @P:|    @out = 1
x = 0|if @na > 0.5:|    x = 1|@out = x
if @na > 0.5:|    x = 1|@out = x
# only a note
pass
"words"
@group_left = 1
@text = 3
@out = @text
@out = @nobody
@out = nobody
@out = na
@out = foo(1)
@out = sin()
@out = sin(1, 2)
@out = "text"
@out = [1, 2]
@out = @P[0]
@out = @P.q
@out = 3 // 2
@out = 1 & 2
@out = @P + @uv
@out = dot(@P, @uv)
@out = cross(@uv, @uv)
@out = $nobody
$a = 2
time = 3
sin = 3
@out = @a = 2
@out, @P = 1, 2
for i in 3: @out = 1
while 1: @out = 1
import os
@out = (1
@out == 1
@N = vec(0, 1, 0)
@out = @N
@out = 1 / 0
@out = sqrt(-1)
@out = log(0)
@out = 1e40
@out = exp(100)
A_x = 1
@out = @P is 1
@out = True
@out = rand(@text)
@out = where(@na > 0.5, @P, @uv)""".split("\n")  # fmt: skip


def point_code() -> list:
    from orrunfx.core import pointprog

    codes = [c.replace("|", "\n") for c in CODES] + ["", "\n".join(f"{'    ' * k}if @na > {k / 20}:" for k in range(9)) + "\n" + "    " * 9 + "@out = 1", "@out = 1" + " " * 20000]
    for name, ((lo, hi), _kind) in sorted(pointprog.FUNCS.items()):
        for args in ONLY.get(name) or [a for n in range(lo, hi + 1) for a in ARGS[n]]:
            codes.append(f"@out = {name}({args})")
    out = []
    for code in codes:
        node = {"type": "point_code", "params": {"code": code, "a": 1.5, "b": 0.25, "c": -2.0, "d": 10.0}}
        got = cases.ask({"nodes": {"it": node}, "wires": [["sheet.geometry", "it.geometry"]], "frame": 10})
        if "result" in got:
            g = got["result"]["geometry"]
            got = {"result": {k: g[k] for k in ("attributes", "groups") if k in g}}  # the rest is as it was
        out.append({"code": code if len(code) < 2000 else code[:8] + f" and {len(code) - 8} spaces", **got})
    return out


# -- key curves
TIMES = [-13.7, -5.0, -0.25, 0.0, 0.1, 1.0, 2.5, 3.999, 4.0, 5.3, 7.75, 9.0, 10.0, 11.4, 15.0, 19.9, 20.0, 20.01, 23.3, 27.5, 41.0, 63.2]


def keys() -> list:
    out = [{"name": "the frames of every result", "times": TIMES}]

    def case(name: str, channel) -> None:
        def work():
            ch = C.check_channel(channel)
            return [full(float(C.value_at(ch, t))) for t in TIMES]

        out.append({"name": name, "channel": channel, **tried(work)})

    at = [(0, 1.0), (4, 3.0), (10, 2.0), (20, -1.5)]
    row = lambda i, **more: [K.make(f, v, i, **more) for f, v in at]  # noqa: E731
    for i in K.ALL_INTERPS:
        case(i, row(i))
        for e in K.EASE_MODES if i in K.EASINGS else ():
            case(f"{i}, {e}", row(i, e=e))
    for h in K.HANDLE_TYPES:
        case(f"bezier, {h}", row("bezier", ht=h))
        case(f"bezier, {h}, own handles", row("bezier", ht=h, hl=[-2.0, 0.5], hr=[1.5, -1.0]))
        case(f"bezier, {h}, handles past the next key", row("bezier", ht=h, hl=[-15.0, 2.0], hr=[12.0, 4.0]))
        case(f"bezier, {h}, flat pair", [K.make(f, v, "bezier", ht=h) for f, v in [(0, 1.0), (4, 1.0), (10, 5.0), (20, 6.0)]])
    case("bezier, a handle the wrong way", [{"f": f, "v": v, "i": "bezier", "ht": "free", "hl": [2.0, 0.5], "hr": [-1.5, -1.0]} for f, v in at])
    case("mixed", [K.make(f, v, i) for (f, v), i in zip(at, ("ease", "constant", "bezier", "linear"), strict=True)])
    case("smooth, up all the way", [[0, 0.0, "smooth"], [4, 1.0, "smooth"], [10, 8.0, "smooth"], [20, 9.0, "smooth"]])
    for n in (1, 2, 3):
        for i in ("constant", "linear", "smooth", "ease", "bezier", "elastic"):
            case(f"{i}, {n} keys", row(i)[:n])
    case("in between frames", [[0.5, 1.0, "linear"], [3.75, 2.0, "smooth"], [3.76, -2.0, "smooth"], [9.1, 0.0, "linear"]])
    case("in any order", [[10, 2.0, "linear"], [0, 1.0, "linear"], [4, 3.0, "linear"]])
    for ex in C.EXTRAPOLATIONS:
        for i in ("constant", "linear", "smooth", "ease", "bezier", "back"):
            case(f"{ex}, {i}", {"keys": row(i), "extrapolation": ex})
        case(f"{ex}, one key", {"keys": row("linear")[:1], "extrapolation": ex})
    # every setting of every modifier
    base = {"keys": row("smooth")}
    for kind, fields in M.FIELDS.items():
        own = {"limits": {"min": 0.0, "max": 2.0}, "envelope": {"points": [[0, -0.5, 0.5], [10, -1.0, 2.0], [20, 0.0, 1.0]]}, "generator": {"coefficients": [0.5, -0.2, 0.03]}, "function": {"multiplier": 0.3}, "noise": {"scale": 3.0, "strength": 0.5}}.get(kind, {})
        case(kind, {**base, "modifiers": [{"type": kind}]})
        case(f"{kind}, set", {**base, "modifiers": [{"type": kind, **own}]})
        for name, (what, default, lo, hi) in [*fields.items(), *M.COMMON.items()]:
            if name in own and what in ("points", "numbers"):
                tries = {"points": [[[5, 0.0, 1.0]]], "numbers": [[2.0], [1.0, 0.5, -3.0, 0.25]]}[what]
            elif isinstance(what, tuple):
                tries = [x for x in what if x != default]
            elif what == "yes":
                tries = [not default]
            else:
                near = {"start": [2.0, 6.0], "end": [9.0, 15.5], "min_frame": [3.0, 8.0], "max_frame": [9.0, 18.0], "influence": [0.0, 0.4], "blend_in": [3.0, 8.0], "blend_out": [3.0, 8.0], "damping": [0.05, 1.0], "roughness": [0.2, 1.0], "sigma": [0.7, 5.0]}.get(name, [1, 3] if what == "whole" else [0.6, 2.7])
                tries = [x for x in near if lo <= x <= hi]
            for x in tries:
                more = {"depth": 2} if name in ("lacunarity", "roughness") else {"start": 1.0, "end": 16.0} if name.startswith("blend_") else {}
                case(f"{kind}, {name} = {x}", {**base, "modifiers": [{"type": kind, **own, **more, name: x}]})
        case(f"{kind}, one key", {"keys": row("linear")[:1], "modifiers": [{"type": kind, **own}]})
    for wave in M.WAVES:
        case(f"function, {wave}, added", {**base, "modifiers": [{"type": "function", "function": wave, "multiplier": 0.2, "offset": 0.4, "additive": True}]})
    case("two modifiers", {**base, "modifiers": [{"type": "stepped", "step": 3.0}, {"type": "limits", "max": 1.5}]})
    case("the same two the other way round", {**base, "modifiers": [{"type": "limits", "max": 1.5}, {"type": "stepped", "step": 3.0}]})
    case("cycles, then noise, cycled too", {**base, "extrapolation": "cycle", "modifiers": [{"type": "cycles"}, {"type": "noise", "scale": 4.0}, {"type": "spring"}]})
    case("no keys", {"keys": [], "modifiers": [{"type": "noise"}]})
    for name, bad in {"no keys at all": [], "no such kind": [[0, 1.0, "wobbly"]], "two keys on one frame": [[0, 1.0, "linear"], [0, 2.0, "linear"]], "text for a value": [[0, "one", "linear"]], "a value that is no number": [[0, float("inf"), "linear"]],
                      "no such extrapolation": {"keys": row("linear"), "extrapolation": "forever"}, "no such modifier": {**base, "modifiers": [{"type": "wobble"}]}, "no such setting": {**base, "modifiers": [{"type": "noise", "loud": 1}]},
                      "past its limits": {**base, "modifiers": [{"type": "spring", "damping": 2.0}]}, "no such ease": [{"f": 0, "v": 1.0, "i": "back", "e": "sideways"}], "no such handle": [{"f": 0, "v": 1.0, "i": "bezier", "ht": "loose"}]}.items():  # fmt: skip
        case(f"wrong: {name}", bad if name != "a value that is no number" else [[0, "inf", "linear"]])
    return out


# -- random numbers, as NumPy 2 makes them: a seed is spread by SeedSequence and feeds PCG64
def randoms() -> list:
    out = []
    draws = {
        "random": lambda g: g.random(6), "random, 32 bits": lambda g: g.random(7, dtype=np.float32), "random, 3 columns": lambda g: g.random((3, 3)), "uniform -2 to 5": lambda g: g.uniform(-2.0, 5.0, 6), "uniform, a range for each": lambda g: g.uniform([0.0, 1.0, -1.0], [1.0, 3.0, 1.0], (3, 3)),
        "normal": lambda g: g.normal(size=600)[[0, 1, 2, 3, 4, 100, 200, 300, 400, 500, 598, 599]], "normal, mean 3, spread 0.5": lambda g: g.normal(3.0, 0.5, 6), "whole numbers 0 to 9": lambda g: g.integers(0, 10, 12), "whole numbers 0 to 2^31": lambda g: g.integers(0, 2**31, 6),
        "whole numbers 0 to 2^40": lambda g: g.integers(0, 2**40, 6), "whole numbers 0 to 255 in 64 bits": lambda g: g.integers(0, 256, 9), "permutation of 12": lambda g: g.permutation(12), "shuffled 12": lambda g: shuffled(g, 12), "3 of 12": lambda g: g.choice(12, 3, replace=False), "9 of 12": lambda g: g.choice(12, 9, replace=False),
        "4 of 1000": lambda g: g.choice(1000, 4, replace=False), "6 of 5, again and again": lambda g: g.choice(5, 6), "6 of 4 by weight": lambda g: g.choice(4, 6, p=[0.1, 0.2, 0.3, 0.4]), "random, whole, random": lambda g: [*g.random(2), *g.integers(0, 10, 3), *g.random(2)],
    }  # fmt: skip
    plain = lambda v: [plain(x) for x in v] if isinstance(v, list | np.ndarray) else full(float(v)) if isinstance(v, float | np.floating) else int(v)  # noqa: E731
    for seed in (0, 1, 7, 12345, 2**31 - 1, 2**40 + 3, [0, 7], [3, 7], [5, 0, 2]):
        s = np.random.SeedSequence(seed)
        bits = np.random.PCG64(np.random.SeedSequence(seed))
        out.append({"seed": seed, "draw": "the seed spread to 8 whole numbers of 32 bits", "result": [int(x) for x in s.generate_state(8)]})
        out.append({"seed": seed, "draw": "raw, 64 bits each, as text", "result": [str(int(x)) for x in bits.random_raw(4)]})
        for name, do in draws.items():
            out.append({"seed": seed, "draw": name, "result": plain(do(np.random.default_rng(seed)))})
    for seed in ("0:box", "3:wall_2", 5):
        g = random.Random(seed)
        out.append({"seed": seed, "draw": "Python's own random numbers", "result": [full(g.random()) for _ in range(5)]})
    for seed in (0, 1, -4, 2**31):
        out.append({"seed": seed, "draw": "expressions: number k of 0 1 2 -1 -2 1000003 2^53", "result": [full(A._hash01(k, seed)) for k in (0, 1, 2, -1, -2, 1000003, 2**53)]})
    return out


def shuffled(g, n: int):
    a = np.arange(n)
    g.shuffle(a)
    return a


def main(out: str) -> None:
    for name, make in {"expressions": expressions, "point-code": point_code, "keys": keys, "random": randoms}.items():
        rows = make()
        write(Path(out) / f"{name}.jsonl", rows)
        print(name, len(rows), sum("refused" in r for r in rows))


if __name__ == "__main__":
    main(*sys.argv[1:])
