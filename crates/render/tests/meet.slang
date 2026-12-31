// SPDX-License-Identifier: GPL-3.0-or-later
// What single rays meet in single recipes, for the tests in src/recipes/tests.rs.
import recipe;

struct Ray { Recipe* recipe; float3 from; float most; float3 way; float wide; };
struct Hit { float far; float3 up; uint step, looks, solids, goes; float value, clear; };
struct Told { Ray* rays; Hit* hits; uint many; uint spare; };
[[vk::push_constant]] Told told;

[shader("compute")] [numthreads(64, 1, 1)]
void meet(uint i : SV_DispatchThreadID)
{
    if (i >= told.many) return;
    Ray r = told.rays[i];
    Hit h = {};
    Marched m = { PAUSED, 0.0, 0 };
    for (; h.goes < 4000 && m.how == PAUSED; h.goes++)
        m = march(r.recipe, r.from, r.way, m.far, r.most, r.wide, 0.0, 96, 512);
    h.far = m.how == MET ? m.far : m.how == PASSED ? -1.0 : -2.0;
    h.step = m.step;
    if (m.how == MET) h.up = facing(r.recipe, r.from + r.way * m.far, r.way);
    h.looks = looks;
    h.solids = solids;
    uint owner;
    Value v = value(r.recipe, r.recipe.first, r.recipe.many, r.from, owner);
    h.value = v.v;
    h.clear = v.clear;
    told.hits[i] = h;
}
