// SPDX-License-Identifier: GPL-3.0-or-later
// What gives light. A path asks one lamp at each surface, and gets the light of the sky and of lamps it runs into where it meets nothing.
// So a lamp is found in two ways, and `weigh` in records.slang sees to it that they come to its light once. Only suns are found in both by
// now: a path goes past the others as if they were not there, and only who asks them gets their light.
//
// Which lamp is asked is in lamp_tree.slang, and how each kind is in lamps.slang.
module light;
import cost;
import shapes;
import records;
import lamps;
import lamp_tree;

public struct Lights
{
    public float3 sun; public float sun_wide;       // the strongest one, for a first look, for `LoneSun` and for what a material asks of a lamp: the way to it; 1 less the cosine of half the angle it is wide, never 0
    public float3 sunlight; public uint lamps_many; // what falls on a surface that faces it; 0: no sun
    public float3 sky; public uint suns_many;       // the same from everywhere
    public Lamp* lamps;                             // suns first
    public Branch* tree;
    public uint sun_number; public uint spare;      // the place of `sun` in Subject::lamps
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

// What a path asks of the lamps of a picture. There are two ways to go about it, and a program for each: on a real card everything that a
// program has in it slows all its paths, also where none needs it, and all lamps together are a lot more than the sun.
public interface ILamps
{
    // From a place that faces `up`. `which` chooses the lamp, `u` the place on it.
    static Asks ask(Lights* l, float3 at, float3 up, float which, float2 u);
    // The light of lamps endlessly far away that a ray runs into which meets nothing, each weighed against asking it: the ray went off with
    // `chance` from `at`, a place that faces `up`.
    static float3 met(Lights* l, float3 at, float3 up, float3 way, float chance);
};

// For pictures with one sun and no other lamp, or with none at all. The same light as by `AllLamps`.
public struct LoneSun : ILamps
{
    public static Asks ask(Lights* l, float3 at, float3 up, float which, float2 u)
    {
        float chance = sun_chance(l.sun_wide);
        return { around(l.sun, u, u.x * l.sun_wide), ENDLESS, sun_glows(l) / chance, chance, l.sun_number };
    }

    public static float3 met(Lights* l, float3 at, float3 up, float3 way, float chance)
    {
        return in_sun(l.sun, l.sun_wide, way) ? sun_glows(l) * weigh(chance, sun_chance(l.sun_wide)) : 0.0;
    }

    static float3 sun_glows(Lights* l) { return l.sunlight / (PI * l.sun_wide * (2.0 - l.sun_wide)); }
};

public struct AllLamps : ILamps
{
    public static Asks ask(Lights* l, float3 at, float3 up, float which, float2 u)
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

    public static float3 met(Lights* l, float3 at, float3 up, float3 way, float chance)
    {
        float3 light = 0.0;
        for (uint i = 0; i < l.suns_many; i++)
        {
            worked++;
            Lamp* sun = l.lamps + i;
            if (in_sun(sun.at, sun.half_x, way))
                light += sun.light * weigh(chance, sun_chance(sun.half_x) * chance_of(l.tree, at, up, sun.trail));
        }
        return light;
    }
};

public float3 from_sky(Lights* l, float3 way) { return l.sky; }
