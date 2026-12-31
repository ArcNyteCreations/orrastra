# SPDX-License-Identifier: GPL-3.0-or-later
"""Writes aces-2.0.table, the ACES 2.0 view, with OpenColorIO (pip install opencolorio==2.6.0 numpy). Run by hand; the file is kept.

The config is pinned to the one the old app used. A newer one is a view of its own beside this one, never a change of this file."""

import pathlib

import numpy as np
import PyOpenColorIO as ocio

CONFIG = "cg-config-v5.0.0_aces-v2.1_ocio-v2.6"
SIDE, DARK, MOST = 65, 0.002, 256.0  # as in src/table.rs

config = ocio.Config.CreateFromBuiltinConfig(CONFIG)
view = ocio.DisplayViewTransform(src="Linear Rec.709 (sRGB)", display="sRGB - Display", view="ACES 2.0 - SDR 100 nits (Rec.709)")
light = (DARK * (2.0 ** (np.linspace(0.0, 1.0, SIDE) * np.log2(1.0 + MOST / DARK)) - 1.0)).astype(np.float32)
blue, green, red = np.meshgrid(light, light, light, indexing="ij")
colors = np.ascontiguousarray(np.stack([red, green, blue], -1).reshape(-1, 3))
config.getProcessor(view).getDefaultCPUProcessor().applyRGB(colors)
whole = np.round(np.clip(colors, 0.0, 1.0) * 65535.0).astype("<u2")
pathlib.Path(__file__).with_name("aces-2.0.table").write_bytes(whole.tobytes())
