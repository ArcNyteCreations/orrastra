// SPDX-License-Identifier: GPL-3.0-or-later
// What a ray meets among all things, by our own tree. Slower than the card's ray hardware, but it can stop anywhere and go on in another
// work: all it has to keep is one number and how far a march came. Both only ever grow, so every ray comes to its end, whatever the scene
// is like. Rays that are too much for one go take this way, and every ray does on a card without ray hardware.
module walk;
import recipe;
import cost;
import paths;
import shapes;
import records;
import subject;
import forms;
import plain;

// Boxes in triangles, lines or dots that are looked at in one go.
public static const uint PLAIN_BOXES = 256;
static const uint LEAST_NUMBER = 0x00800000;

public interface IWalk
{
    // The first go of a ray. True: `met` is what it meets. False: that is not known yet, and it goes on from `met` and `stand` in `walk`.
    public static bool meet(Subject* s, Asked a, out Met met, out Stand stand);
}

// After a node and all in it, which may be the last of its page.
Stand past(Page* p, uint page, uint node) { return { node < p.nodes_many ? page << IN_PAGE | node : (page + 1) << IN_PAGE, 0.0 }; }

// A ray that runs beside a wall for long would take thousands of looks to find out by which tenth of a pixel it misses it, and the whole
// picture waits. In a plain view it ends within a pixel of that wall, once it cost `MARCH_SOLIDS` so many times in one thing. Long ones
// of cheap looks are quick enough.
public static bool hurries = false;
static const uint PATIENT = 2;
static const float HURRIED = 10.0;

// Goes on with a walk, past so many boxes at most and until it cost so much (`spent`). True once it is done.
public bool walk(Subject* subject, Asked a, inout Met met, inout Stand stand, uint boxes_most, uint solids_most)
{
    Shapes* s = &subject.shapes;
    // read once and here: after the loop Mesa's driver for no card reads it even when no ray is left, from nowhere
    uint pages_many = s.pages_many;
    Asked own = a;
    float3 by = 0.0;
    uint before = spent(), here = NONE, pauses = 0, last = NONE;
    if (THERE_ARE_PROBES && a.only != 0)
    {
        // straight to where its things are: in a scene of thousands nearly all boxes on the way would be those of others
        Object* object = subject.materials.objects + (a.only - 1);
        if (stand.at < object.first) stand = { object.first, 0.0 };
        last = object.last;
    }
    for (uint i = 0; i < boxes_most && spent() - before < solids_most; i++)
    {
        uint page = stand.at >> IN_PAGE;
        if (page >= pages_many || stand.at > last) return true;
        Page* p = s.pages + page;
        if (page != here) { here = page; own = within(p, a); by = over(own.way); }
        looks++;
        Node* node = p.nodes + (stand.at & IN_PAGE_MOST);
        uint thing = page << IN_PAGE | node.thing;
        float3 one = (node.low - own.from) * by, two = (node.high - own.from) * by, n = min(one, two), x = max(one, two);
        float enter = max(max(n.x, max(n.y, n.z)), a.near), leave = min(min(x.x, min(x.y, x.z)), looks_to(a, met));
        bool outside = enter > leave + 1.0e-6 * abs(leave);
        if (THERE_ARE_PROBES && a.only != 0 && node.thing != NONE && object_of(s, thing) + 1 != a.only) outside = true;
        if (!outside && node.thing == NONE) { stand.at++; continue; }
        if (!outside && !is_there(s, thing, a.time)) outside = true;
        if (!outside && is_plain(p.things[node.thing].form.kind))
        {
            // where it stands in there is a number of a box, kept as the bits of a plain number above 0
            uint at = stand.reached == 0.0 ? 0 : asuint(stand.reached) - LEAST_NUMBER;
            bool done = meet_plain(subject, thing, a, met, at, PLAIN_BOXES);
            if (ends_at(subject, a, met)) return true;
            if (!done) { stand.reached = asfloat(at + LEAST_NUMBER); continue; }
        }
        else if (!outside)
        {
            loose = hurries && pauses >= PATIENT ? HURRIED : 1.0;
            uint cost = solids;
            Marched m = meet_thing(s, thing, a, looks_to(a, met), stand.reached, MARCH_LOOKS, MARCH_SOLIDS);
            if (m.how == MET)
            {
                Met now = { m.far, page, thing, 0, m.step };
                bool ends = a.any && is_solid(subject.materials, material_of(s, now));
                if (ends || is_nearer(m.far, thing, met)) met = now;
                if (ends) return true;
            }
            if (m.how == PAUSED && m.far < looks_to(a, met)) { pauses += uint(solids - cost >= MARCH_SOLIDS); continue; }
        }
        pauses = 0;
        stand = past(p, page, node.past);
    }
    return stand.at >> IN_PAGE >= pages_many || stand.at > last;
}

// One go is enough for most rays, if not for all.
public struct OwnWalk : IWalk
{
    public static bool meet(Subject* s, Asked a, out Met met, out Stand stand)
    {
        met = nothing(a.far);
        stand = START;
        return walk(s, a, met, stand, 512, 2 * MARCH_SOLIDS);
    }
};
