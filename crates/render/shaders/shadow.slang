// SPDX-License-Identifier: GPL-3.0-or-later
// The rays to the lamps that a bounce asked, for the same stretch of the ready queue: each path there whose state says SHADOW has one. Once
// it is over, its path gets in line for the next bounce.
module shadow;
import cost;
import paths;
import shapes;
import material;
import subject;
import forms;
import walk;
import bounce;
import values;
import engine;

public Asked asked(ShadowRay* r)
{
    float2 wide = unpack_wide(r.wide);
    return { r.from, unpack_way(r.way), 0.0, r.far, wide.x, wide.y, float(r.time_wave & 0xffff) / 65535.0, true, (r.sample_sum & ASKS) != 0 };
}

// Keeps what is left of a ray that got through a surface: `a`, with so much light.
public void keep(ShadowRay* r, Asked a, float3 light)
{
    r.light = light;
    r.from = a.from;
    r.far = a.far;
    r.sample_sum |= a.asks ? ASKS : 0;
    r.wide = pack_wide(float2(a.wide, a.grows));
}

// The ray has to wait for the next go of the slow ones. The hit's columns are free until the path itself is asked again: they keep what it
// found so far.
public void wait_slow(Engine* e, uint path, Met met, Stand stand)
{
    Path held = e.paths[path];
    found(held, met);
    e.paths[path] = held;
    ShadowRay* r = e.shadows + path;
    r.at = stand.at;
    r.reached = stand.reached;
    put_slow(e, path);
}

// The ray is over, and so much light arrives.
public void arrives(Engine* e, uint path, float3 light)
{
    ShadowRay* r = e.shadows + path;
    Path* p = e.paths + path;
    give(e, r.pixel, sample_of(r.sample_sum), bounce_of(r.sample_sum), sum_of(r.sample_sum), light);
    bool last = (p.sample_state & LAST) != 0;
    p.sample_state &= ~(SHADOW | LAST);
    if (last) end(e, path, p.pixel);
    else put_ready(e, path);
}

static const uint PANES = 4;         // that a shadow ray goes through at once. For more it gets in line with the slow ones

public void one_shadow<W : IWalk>(Told told, uint i)
{
    Engine* e = told.engine;
    seen_by = &e.view;
    if (i >= e.counts.bounce_many) return;
    uint path = e.ready[in_ring(e, e.counts.bounce_from + i)];
    if ((e.paths[path].sample_state & SHADOW) == 0) return;
    // it waits for the next work, and for this same program: in another one its numbers may round differently, and when a work is full is
    // up to the clock
    if (e.counts.shadow_spent > told.spent_most / 2) { put_ready(e, path); return; }
    Subject* s = &e.subject;
    ShadowRay* r = e.shadows + path;
    Asked a = asked(r);
    float3 light = r.light;
    Met met;
    Stand stand;
    bool waits = true;
    for (uint k = 0; k < PANES && waits; k++)
    {
        if (!W.meet(s, a, met, stand)) break;
        if (met.thing == NONE) { waits = false; break; }
        uint material = material_of(&s.shapes, met);
        // clear thin glass takes all of a material's code to answer, which is what is kept out of here
        bool all_of_it = takes_all(s.materials, material);
        if (!all_of_it) waits = goes_through(s, a, met, bounce_of(r.sample_sum), r.history, light);
        met = nothing(a.far);
        stand = START;
        if (all_of_it) break;
    }
    InterlockedAdd(e.counts.shadow_spent, spent());
    if (!waits) { arrives(e, path, light); return; }
    InterlockedAdd(e.counts.slowed_shadows, 1);
    keep(r, a, light);
    wait_slow(e, path, met, stand);
}
