// SPDX-License-Identifier: GPL-3.0-or-later
// Rays that one go was not enough for: each goes on with our own walk for a while, and then waits for the next work or is done. Here every
// ray is a slow one, so none keeps quick ones waiting.
import random;
import paths;
import cost;
import shapes;
import records;
import material;
import subject;
import forms;
import walk;
import bounce;
import engine;
import values;
import probes;

[[vk::push_constant]] Told told;

static const uint BOXES = 512, SOLIDS = 8 * MARCH_SOLIDS;    // of one ray in one work

[shader("compute")] [numthreads(64, 1, 1)]
void slow(uint i : SV_DispatchThreadID)
{
    Engine* e = told.engine;
    scene_there = &e.subject;
    seen_by = &e.view;
    if (i >= e.counts.slow_many) return;
    Subject* s = &e.subject;
    uint path = e.slow[in_ring(e, e.counts.slow_from + i)];
    if (e.counts.slow_spent > told.spent_most) { put_slow(e, path); return; }
    Path* p = e.paths + path;
    if ((p.sample_state & SHADOW) != 0)
    {
        ShadowRay* r = e.shadows + path;
        float2 wide = unpack_wide(r.wide);
        Asked a = { r.from, unpack_way(r.way), 0.0, r.far, wide.x, wide.y, float(r.time_wave & 0xffff) / 65535.0, true, (r.sample_sum & ASKS) != 0 };
        Met met = { p.far, p.page, p.thing, p.box, p.step };
        Stand stand = { r.at, r.reached };
        bool done = walk(s, a, met, stand, BOXES, SOLIDS);
        InterlockedAdd(e.counts.slow_spent, spent());
        bool goes = done && met.thing != NONE && !is_solid(s.materials, material_of(&s.shapes, met));
        if (goes)
        {
            float3 light = r.light;
            goes = goes_through(s, a, met, bounce_of(r.sample_sum), r.history, light);
            r.light = light;
            r.from = a.from;
            r.far = a.far;
            r.sample_sum |= ASKS;
            r.wide = pack_wide(float2(a.wide, a.grows));
            stand = START;
            met = nothing(a.far);
        }
        if (!done || goes)
        {
            Path held = *p;
            found(held, met);
            *p = held;
            r.at = stand.at;
            r.reached = stand.reached;
            put_slow(e, path);
            return;
        }
        if (met.thing == NONE) give(e, r.pixel, sample_of(r.sample_sum), bounce_of(r.sample_sum), sum_of(r.sample_sum), r.light);
        Path held = *p;
        found(held, nothing(ENDLESS));
        *p = held;
        bool last = (p.sample_state & LAST) != 0;
        p.sample_state &= ~(SHADOW | LAST);
        if (last) end(e, path, p.pixel);
        else put_ready(e, path);
        return;
    }
    Path here = *p;
    Asked a = asked(here);
    a.near = here.near;
    Met met = { here.far, here.page, here.thing, here.box, here.step };
    Stand stand = { here.at, here.reached };
    bool done = walk(s, a, met, stand, BOXES, SOLIDS);
    InterlockedAdd(e.counts.slow_spent, spent());
    if (began_inside) here.sample_state |= INSIDE;
    found(here, met);
    here.at = stand.at;
    here.reached = stand.reached;
    if (done) here.sample_state = (here.sample_state & ~WALKS) | FOUND;
    *p = here;
    if (done) put_ready(e, path);
    else put_slow(e, path);
}
