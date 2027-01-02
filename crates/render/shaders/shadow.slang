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
import probes;
import engine;

public Asked asked(ShadowRay* r)
{
    float2 wide = unpack_wide(r.wide);
    return { r.from, unpack_way(r.way), 0.0, r.far, wide.x, wide.y, float(r.time_wave & 0xffff) / 65535.0, true, (r.sample_sum & ASKS) != 0 };
}

// Keeps what is left of a ray that got through a surface: `a`, with so much light.
public void keep(ShadowRay* r, Asked a, float3 light, Glassy glassy)
{
    r.inside = glassy.inside;
    r.times = glassy.times;
    r.light = light;
    r.from = a.from;
    r.far = a.far;
    r.sample_sum |= a.asks ? ASKS : 0;
    r.wide = pack_wide(float2(a.wide, a.grows));
}

// The ray has to wait for the next go of the slow ones.
public void wait_slow(Engine* e, uint path, Met met, Stand stand)
{
    ShadowRay* r = e.shadows + path;
    r.met = met;
    r.at = stand.at;
    r.reached = stand.reached;
    put_slow(e, path);
}

// The ray is over, and so much light arrives.
public void arrives(Engine* e, uint path, float3 light)
{
    ShadowRay* r = e.shadows + path;
    Path* p = e.paths + path;
    uint sample = sample_of(r.sample_sum);
    note_lamp(e, r.pixel, p.swatch, light, r.light);
    give(e, r.pixel, sample, bounce_of(r.sample_sum), sum_of(r.sample_sum), light, off_first(unpack_split(r.lamp)), asked_most(sample));
    bool last = (p.sample_state & LAST) != 0;
    p.sample_state &= ~(SHADOW | LAST);
    if (last) end(e, path, p.pixel);
    else put_ready(e, path);
}

static const uint PANES = 4;         // that a shadow ray goes through at once. For more it gets in line with the slow ones

public void one_shadow<W : IWalk>(Told told, uint i)
{
    Engine* e = told.engine;
    scene_there = &e.subject;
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
    Glassy glassy = { r.inside, r.times };
    Met met;
    Stand stand;
    bool waits = true;
    for (uint k = 0; k < PANES && waits; k++)
    {
        if (!W.meet(s, a, met, stand)) break;
        if (met.thing == NONE) { light *= arrives_by(s, glassy, a.far); waits = false; break; }
        waits = goes_through(s, a, met, bounce_of(r.sample_sum), r.history, light, glassy);
        met = nothing(a.far);
        stand = START;
    }
    InterlockedAdd(e.counts.shadow_spent, spent());
    if (!waits) { arrives(e, path, light); return; }
    InterlockedAdd(e.counts.slowed_shadows, 1);
    keep(r, a, light, glassy);
    wait_slow(e, path, met, stand);
}
