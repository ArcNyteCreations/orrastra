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
import shadow;
import engine;
import values;
import probes;

[[vk::push_constant]] Told told;

// Of one ray in one work. Little, as a work is over only when its longest ray is, and all others wait for that: with twice as much a
// real card followed a quarter fewer paths in a closed hall.
static const uint BOXES = 32, SOLIDS = MARCH_SOLIDS / 2;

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
        Asked a = asked(r);
        Met met = { p.far, p.page, p.thing, p.box, p.step };
        Stand stand = { r.at, r.reached };
        bool done = walk(s, a, met, stand, BOXES, SOLIDS);
        InterlockedAdd(e.counts.slow_spent, spent());
        bool goes = done && met.thing != NONE && !is_solid(s.materials, material_of(&s.shapes, met));
        if (goes)
        {
            float3 light = r.light;
            goes = goes_through(s, a, met, bounce_of(r.sample_sum), r.history, light);
            keep(r, a, light);
            stand = START;
            met = nothing(a.far);
        }
        if (!done || goes) { wait_slow(e, path, met, stand); return; }
        Path held = *p;
        found(held, nothing(ENDLESS));
        *p = held;
        arrives(e, path, met.thing == NONE ? r.light : 0.0);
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
