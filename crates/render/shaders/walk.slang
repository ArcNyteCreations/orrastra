// SPDX-License-Identifier: GPL-3.0-or-later
// What a ray meets among all things, by our own tree. Slower than the card's ray hardware, but it can stop anywhere and go on in another
// work: all it has to keep is one number and how far a march came. Both only ever grow, so every ray comes to its end, whatever the scene
// is like. Rays that are too much for one go take this way, and every ray does on a card without ray hardware.
module walk;
import field;
import paths;
import subject;
import forms;
import plain;

// So much of a march is done at once. What a ray meets in a thing depends on the ray and the thing alone only because these are the same
// everywhere: a march that stops starts again a little differently.
public static const uint MARCH_LOOKS = 96;
public static const uint MARCH_SOLIDS = 512;

// Boxes in triangles, lines or dots that are looked at in one go.
public static const uint PLAIN_BOXES = 256;
static const uint LEAST_NUMBER = 0x00800000;

public interface IWalk
{
    // The first go of a ray. True: `met` is what it meets. False: that is not known yet, and it goes on from `met` and `stand` in `walk`.
    public static bool meet(Subject* s, Asked a, out Met met, out Stand stand);
}

// The nearer one is met, and of two at the same place the first: then the order they are found in changes nothing.
public bool is_nearer(float far, uint thing, Met than) { return far < than.far || (far == than.far && thing < than.thing); }

uint page_of(Subject* s, uint thing)
{
    uint page = 0;
    while (page + 1 < s.pages_many && s.pages[page + 1].first_thing <= thing) page++;
    return page;
}

// Goes on with a walk, past so many boxes at most and until it cost so much (`spent`). True once it is done.
public bool walk(Subject* s, Asked a, inout Met met, inout Stand stand, uint boxes_most, uint solids_most)
{
    float3 over = 1.0 / select(abs(a.way) < 1.0e-9, float3(1.0e-9), a.way);
    uint before = spent();
    for (uint i = 0; i < boxes_most && spent() - before < solids_most; i++)
    {
        if (stand.at >= s.nodes_many) return true;
        looks++;
        Node* node = s.nodes + stand.at;
        float3 one = (node.low - a.from) * over, two = (node.high - a.from) * over, n = min(one, two), x = max(one, two);
        float enter = max(max(n.x, max(n.y, n.z)), a.near), leave = min(min(x.x, min(x.y, x.z)), met.far);
        bool outside = enter > leave + 1.0e-6 * abs(leave);
        if (!outside && node.thing == NONE) { stand.at++; continue; }
        if (!outside && is_plain(s.forms[thing_at(s, node.thing, a.time).form].kind))
        {
            // where it stands in there is a number of a box, kept as the bits of a plain number above 0
            uint at = stand.reached < 0.0 ? 0 : asuint(stand.reached) - LEAST_NUMBER;
            bool done = meet_plain(s, page_of(s, node.thing), node.thing, a, met, at, PLAIN_BOXES);
            if (a.any && met.thing != NONE) return true;
            if (!done) { stand.reached = asfloat(at + LEAST_NUMBER); continue; }
        }
        else if (!outside)
        {
            Marched m = meet_thing(s, node.thing, a, met.far, stand.reached, MARCH_LOOKS, MARCH_SOLIDS);
            if (m.how == MET && is_nearer(m.far, node.thing, met))
            {
                met = { m.far, page_of(s, node.thing), node.thing, 0, m.step };
                if (a.any) return true;
            }
            if (m.how == PAUSED && m.far < met.far)
            {
                // far away from its start a ray's numbers are too rough to tell the least steps apart
                stand.reached = max(m.far, asfloat(asuint(max(stand.reached, 1.0e-9)) + 1));
                continue;
            }
        }
        stand = { node.past, -1.0 };
    }
    return stand.at >= s.nodes_many;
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
