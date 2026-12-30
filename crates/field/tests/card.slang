// SPDX-License-Identifier: GPL-3.0-or-later
import table;
import field;

struct Ray { float3 from; float3 way; };
struct Met { float far; float3 normal; uint step; };
struct Told { Field field; Ray* rays; Met* met; uint many; };
[[vk::push_constant]] Told told;

[shader("compute")] [numthreads(4, 4, 4)]
void sort(uint3 id: SV_DispatchThreadID)
{
    if (all(id < told.field.count)) sort_cell(told.field, id);
}

[shader("compute")] [numthreads(64, 1, 1)]
void meet(uint3 id: SV_DispatchThreadID)
{
    if (id.x >= told.many) return;
    Ray r = told.rays[id.x];
    Hit hit;
    // many tries, as a ray here has no width to stop at when it creeps along a wall
    bool met = march(told.field, r.from, r.way, 1.0e5, 0.0, 1000, hit);
    told.met[id.x] = { met ? hit.far : -1.0, hit.normal, hit.step };
}
