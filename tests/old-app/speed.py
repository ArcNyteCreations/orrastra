# SPDX-License-Identifier: GPL-3.0-or-later
"""How long the old app takes for Point Code over 10 million points, to hold against `crates/nodes/tests/speed.rs`, which does the
same. Run by the old app's own Python. With a graphics card it uses that, as the app does; the time ends when the numbers are back
in memory, where the next node or a save needs them."""

import time

import numpy as np
from orrunfx.core import gpupoints
from orrunfx.core.geometry import Geometry

MANY = 10_000_000
CODES = [
    "@P = @P * 1.1 + vec(0, 0.1, 0)",
    "@out = sin(@P.x * 3) * cos(@P.y) + sqrt(abs(@P.z))",
    "if @P.x > 0:\n    @P.y += 0.5 * @P.x ** 2\nelse:\n    @P.z = mix(@P.z, 1, 0.3)",
    "@P += noise3(@P * 3) * 0.1",
]

P = ((np.arange(3 * MANY, dtype=np.int64) * 7919 % 10_007) / 5000.0 - 1.0).astype(np.float32).reshape(-1, 3)
print("graphics card:", bool(gpupoints.gpu()))
for code in CODES:
    took, left = [], []
    for _ in range(3):
        g = Geometry()
        g.attribs["point"]["P"] = P.copy()
        start = time.perf_counter()
        made = gpupoints.apply(g, code)
        for name in ("P", "out"):
            column = gpupoints.raw(made, name)
            if isinstance(column, gpupoints.Column):
                if column._job:
                    column._job.run()
                if not left:
                    left.append(time.perf_counter() - start)
                column.host()
        took.append(time.perf_counter() - start)
    print(f"{min(took) * 1000:.0f} ms ({left[0] * 1000 if left else 0:.0f} ms the first time until it is on the card) {code!r}")
