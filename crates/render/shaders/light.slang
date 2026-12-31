// SPDX-License-Identifier: GPL-3.0-or-later
// What gives light. A path asks one lamp at each surface, and gets the light of the sky and of lamps it runs into where it meets nothing.
// So a lamp is found in two ways, and `weigh` in material.slang sees to it that they come to its light once. Only suns are found in both by
// now: a path goes past the others as if they were not there, and only who asks them gets their light.
//
// Which lamp is asked is in lamp_tree.slang, and how each kind is in lamps.slang.
module light;
import cost;
import shapes;
import material;
import lamps;
import lamp_tree;

public struct Lights
{
    public float3 sun; public float sun_wide;       // the strongest one, for a first look: the way to it; 1 less the cosine of half the angle it is wide, never 0
    public float3 sunlight; public uint lamps_many; // what falls on a surface that faces it; 0: no sun
    public float3 sky; public uint suns_many;       // the same from everywhere
    public Lamp* lamps;                             // suns first
    public Branch* tree;
};

// One lamp, asked.
public struct Asks
{
    public float3 to;
    public float far;            // nothing beyond this is in the way
    public float3 light;         // from there, divided by `chance`. 0: ask nothing
    public float chance;         // that this lamp and this way were taken, for each unit of angle; ONLY_WAY when a path can't run into it
    public uint lamp;            // its place in Subject::lamps
};

// From a place that faces `up`. `which` chooses the lamp, `u` the place on it.
public Asks ask_lamp(Lights* l, float3 at, float3 up, float which, float2 u)
{
    Asks none = { up, 0.0, 0.0, ONLY_WAY, 0 };
    if (l.lamps_many == 0) return none;
    uint i = 0;
    float taken = l.lamps_many == 1 ? 1.0 : choose(l.tree, at, up, which, i);
    if (taken <= 0.0) return none;
    Lamp* lamp = l.lamps + i;
    Sent s = ask_one(lamp, at, u);
    if (!any(s.light > 0.0)) return none;
    // of this lamp alone, also where suns stand in front of each other: each comes to its light by itself
    float chance = s.chance * taken;
    return { s.to, s.far, s.light / chance, i < l.suns_many ? chance : ONLY_WAY, lamp.number };
}

// The light of lamps endlessly far away that a ray runs into which meets nothing, each weighed against asking it: the ray went off with
// `chance` from `at`, a place that faces `up`.
public float3 from_lamps(Lights* l, float3 at, float3 up, float3 way, float chance)
{
    float3 light = 0.0;
    for (uint i = 0; i < l.suns_many; i++)
    {
        worked++;
        Lamp* sun = l.lamps + i;
        if (in_sun(sun, way)) light += sun.light * weigh(chance, sun_chance(sun) * chance_of(l.tree, at, up, sun.trail));
    }
    return light;
}

public float3 from_sky(Lights* l, float3 way) { return l.sky; }
