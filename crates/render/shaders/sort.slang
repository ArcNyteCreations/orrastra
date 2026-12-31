// SPDX-License-Identifier: GPL-3.0-or-later
// Makes new recipes ready: which of their steps matter where. See cells.slang.
import cells;

struct Told { Waiting* waiting; uint work; uint spare; };
[[vk::push_constant]] Told told;

[shader("compute")] [numthreads(1, 1, 1)]
void take_blocks() { take(told.waiting, told.work); }

[shader("compute")] [numthreads(64, 1, 1)]
void cut_up(uint3 group : SV_GroupID, uint cell : SV_GroupIndex) { refine(told.waiting, group.x, cell); }
