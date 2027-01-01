// SPDX-License-Identifier: GPL-3.0-or-later
import table;
import field;

struct Ray { float3 from; float3 way; };
struct Met { float far; float3 normal; uint step; };
struct Told { Field field; Ray* rays; Met* met; uint many; float cone; };
[[vk::push_constant]] Told told;

[shader("compute")] [numthreads(4, 4, 4)]
void sort(uint3 id: SV_DispatchThreadID)
{
    if (all(id < told.field.count)) sort_cell<0>(told.field, id);
}

// for recipes with a bevel in them
[shader("compute")] [numthreads(4, 4, 4)]
void sort_bevel(uint3 id: SV_DispatchThreadID)
{
    if (all(id < told.field.count)) sort_cell<1>(told.field, id);
}

void meets<let BEVELS: int>(uint3 id)
{
    if (id.x >= told.many) return;
    Ray r = told.rays[id.x];
    Hit hit;
    // many tries, as a ray here has no width to stop at when it creeps along a wall
    // Every other ray starts where a bundle that it lies at the side of stops being clear: the same has to come out.
    float begin = 0.0;
    if (id.x % 2 == 1)
    {
        float wide = 5.0e-4 * float(1u << (id.x / 2 % 6)), turn = float(id.x);
        float3 side = normalize(cross(r.way, float3(0.36, 0.48, 0.8)));
        side = side * cos(turn) + cross(r.way, side) * sin(turn);
        begin = clear_way<BEVELS>(told.field, r.from, normalize(r.way + 0.99 * wide * side), wide);
    }
    bool met = march_on<BEVELS>(told.field, r.from, r.way, begin, 1.0e5, told.cone, 1000, hit);
    told.met[id.x] = { met ? hit.far : -1.0, hit.normal, hit.step };
}

[shader("compute")] [numthreads(64, 1, 1)]
void meet(uint3 id: SV_DispatchThreadID) { meets<0>(id); }

[shader("compute")] [numthreads(64, 1, 1)]
void meet_bevel(uint3 id: SV_DispatchThreadID) { meets<1>(id); }
