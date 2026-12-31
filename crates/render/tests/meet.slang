// SPDX-License-Identifier: GPL-3.0-or-later
// What single rays meet in single recipes, for the tests in src/recipes/tests.rs.
import recipe;

struct Ray { Recipe* recipe; float3 from; float most; float3 way; float wide; };
struct Hit { float far; float3 up; uint step, looks, solids, goes; float value, clear, out_; };
struct Told { Ray* rays; Hit* hits; uint many; uint spare; };
[[vk::push_constant]] Told told;
static const float DEEPER = 0.02;

[shader("compute")] [numthreads(64, 1, 1)]
void meet(uint i : SV_DispatchThreadID)
{
    if (i >= told.many) return;
    Ray r = told.rays[i];
    Hit h = {};
    bool inside = false;
    Marched m = { PAUSED, 0.0, 0 };
    for (; h.goes < 4000 && m.how == PAUSED; h.goes++)
        m = march(r.recipe, r.from, r.way, m.far, r.most, r.wide, 0.0, 0.0, inside, 96, 512);
    h.far = m.how == MET ? m.far : m.how == PASSED ? -1.0 : -2.0;
    h.step = m.step;
    h.out_ = -1.0;
    if (m.how == MET)
    {
        h.up = facing(r.recipe, r.from + r.way * m.far, r.way);
        // and from a little deeper on out again
        float3 deeper = r.from + r.way * (m.far + DEEPER);
        m = { PAUSED, 0.0, 0 };
        for (uint i = 0; i < 4000 && m.how == PAUSED && (i == 0 || inside); i++)
            m = march(r.recipe, deeper, r.way, m.far, r.most, r.wide, 0.0, i == 0 ? 0.5 * DEEPER : 0.0, inside, 96, 512);
        if (inside) h.out_ = m.how == MET ? h.far + DEEPER + m.far : m.how == PASSED ? -2.0 : -3.0;
    }
    h.looks = looks;
    h.solids = solids;
    uint owner;
    Value v = value(r.recipe, r.recipe.first, r.recipe.many, r.from, owner);
    h.value = v.v;
    h.clear = v.clear;
    told.hits[i] = h;
}
