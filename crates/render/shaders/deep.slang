// SPDX-License-Identifier: GPL-3.0-or-later
// Takes paths further that are under a surface. They ask no material and only one thing, so this is the same for every kind of picture.
import under;
import engine;

[[vk::push_constant]] Told told;

[shader("compute")] [numthreads(64, 1, 1)]
void deep(uint i : SV_DispatchThreadID) { one_deep(told, i); }
