// SPDX-License-Identifier: GPL-3.0-or-later
// What gives light. A path asks one lamp at each surface, and gets the light of lamps it runs into on its way to the next, and of the sky
// where it meets nothing. So a lamp is found in two ways, and `weigh` in records.slang sees to it that they come to its light once. No lamp
// stands in the way of anything: a path goes on behind it.
//
// Which lamp is asked is in lamp_tree.slang, and how each kind is in lamps.slang.
module light;
import cost;
import paths;
import shapes;
import records;
import lamps;
import lamp_tree;
import smoke;
import fog;

public struct Lights
{
    public float3 sun; public float sun_wide;       // the strongest one, for a first look, for `LoneSun` and for what a material asks of a lamp: the way to it; 1 less the cosine of half the angle it is wide, never 0
    public float3 sunlight; public uint lamps_many; // what falls on a surface that faces it; 0: no sun
    public float3 sky; public uint suns_many;       // the same from everywhere. suns_many: with the skies
    public Lamp* lamps;                             // suns first, then skies
    public Branch* tree;
    public uint sun_number;                         // the place of `sun` in Subject::lamps
    public uint seen;                               // by the camera: 1 the sun above, 2 a lamp that is neither sun nor sky
    public float3 around; public uint skies_many;   // all the light of the skies as if it came from everywhere alike, for a first look
};

// A box around things that bend or mirror the light of a lamp, which that lamp sends light to by itself: see thrown.slang.
public struct Aim
{
    public float3 low; public uint lamp;            // its place in Lights::lamps
    public float3 high; public float upto;          // the shares of this one and all before it
    public float share;                             // of all that is sent
    public uint spare[3];
};

// One lamp, asked.
public struct Asks
{
    public float3 to;
    public float far;            // nothing beyond this is in the way
    public float3 light;         // from there, divided by `chance`. 0: ask nothing
    public float chance;         // that this lamp and this way were taken, for each unit of angle; ONLY_WAY when a path can't run into it
    public uint lamp;            // its place in Subject::lamps
    public float3 shares;        // see `Lamp`
    public bool thrown;          // it sends light out by itself

    // What counts of its light on a surface that sends a path this way with that chance.
    public float weight(float other) { return far < ENDLESS && !worth(other) ? 1.0 : weigh(chance, other); }
};

// Whether a path that went this way, with this chance for each unit of angle, looks for lamps beside suns. Off what scatters to all sides it
// seldom finds one, and who asks them does as well there; so only a way more likely than any of those is worth it.
bool worth(float chance) { return chance > 0.32; }

// A ray as it looks for lamps.
public struct Looks_out
{
    public float3 at, up;        // where it went off, and what that place faces
    public float3 way;
    public float chance;         // of this way, when it went off
    public uint history;         // of its path: see paths.slang
    public float near, far;      // the stretch of it that is asked about
    public bool ends;            // it meets nothing at the end of that
    public float time;           // in the shutter
    public bool gathered;        // the light of lamps that send it out themselves is there already

    public bool from_camera() { return (history >> 28) == 0; }
};

public OneLamp lamp_at(Lights* l, uint i, float time)
{
#ifdef MOVES
    Lamp* lamp = l.lamps + i;
    if (lamp.moves == 0) return *lamp;
    Lamp* all_ = l.lamps + lamp.moves;
    float2 when = between(all_.moves, time);
    Lamp now = mixed(all_ + uint(when.x), all_ + uint(when.x) + 1, when.y);
    now.trail = lamp.trail;
    return now;
#else
    return l.lamps + i;
#endif
}

// What a path asks of the lamps of a picture. There are two ways to go about it, and a program for each: on a real card everything that a
// program has in it slows all its paths, also where none needs it, and all lamps together are a lot more than the sun.
public interface ILamps
{
    // From a place that faces `up`. `which` chooses the lamp, `u` the place on it.
    static Asks ask(Lights* l, float3 at, float3 up, float which, float2 u, float time);
    // The light of the lamps that a ray runs into, each weighed against asking it.
    static float3 met(Lights* l, Looks_out o);
    // A lamp that is near a ray through fog, by chance.
    static Bright bright_near(Lights* l, Air* air, Asked a, float2 u);
};

// For pictures with one sun and no other lamp, or with none at all. The same light as by `AllLamps`.
public struct LoneSun : ILamps
{
    public static Asks ask(Lights* l, float3 at, float3 up, float which, float2 u, float time)
    {
        float chance = sun_chance(l.sun_wide);
        return { around(l.sun, u, u.x * l.sun_wide), ENDLESS, sun_glows(l) / chance, chance, l.sun_number, 1.0, false };
    }

    public static float3 met(Lights* l, Looks_out o)
    {
        if (!o.ends || o.from_camera() && (l.seen & 1) == 0) return 0.0;
        return in_sun(l.sun, l.sun_wide, o.way) ? sun_glows(l) * weigh(o.chance, sun_chance(l.sun_wide)) : 0.0;
    }

    public static Bright bright_near(Lights* l, Air* air, Asked a, float2 u) { return { 0.0, 0.0 }; }

    static float3 sun_glows(Lights* l) { return l.sunlight / (PI * l.sun_wide * (2.0 - l.sun_wide)); }
};

public struct AllLamps : ILamps
{
    public static Bright bright_near(Lights* l, Air* air, Asked a, float2 u)
    {
        Bright none = { 0.0, 0.0 };
        if (l.lamps_many <= l.suns_many) return none;
        // the lamp that somebody would ask who is met by the fog there
        float3 from = a.from + a.way * a.near;
        Fog* fog = air.fogs;
        float gone = u.x * (1.0 - exp(-fog.much(from, a.way, a.far - a.near)));
        float far = min(fog.where_(from, a.way, -log(1.0 - gone)), a.far - a.near);
        uint i = 0;
        if (l.lamps_many > 1 && choose(l.tree, from + a.way * far, NOWHERE, u.y, i) <= 0.0 || i < l.suns_many) return none;
        OneLamp lamp = lamp_at(l, i, a.time);
        float3 z = { lamp.half_x, lamp.half_y, lamp.edge };
        if (lamp.kind == FIRE) return { lamp.at + 0.5 * (lamp.x + lamp.y + z), 0.5 * length(z) };
        return { lamp.at, max(max(lamp.half_x, lamp.half_y), 1.0e-4) };
    }

    public static Asks ask(Lights* l, float3 at, float3 up, float which, float2 u, float time)
    {
        Asks none = { up, 0.0, 0.0, ONLY_WAY, 0, 1.0, false };
        if (l.lamps_many == 0) return none;
        uint i = 0;
        float taken = l.lamps_many == 1 ? 1.0 : choose(l.tree, at, up, which, i);
        if (taken <= 0.0) return none;
        OneLamp lamp = lamp_at(l, i, time);
        Sent s = ask_one(lamp, at, u);
        s.light *= through(lamp, at, s.to, s.far);
        if (!any(s.light > 0.0)) return none;
        // of this lamp alone, also where suns stand in front of each other: each comes to its light by itself
        float chance = s.chance * taken;
        bool alone = (lamp.flags & ALONE) != 0;
        return { s.to, (lamp.flags & NO_SHADOW) != 0 ? 0.0 : s.far, s.light / chance, alone ? ONLY_WAY : chance, lamp.number, lamp.shares, (lamp.flags & THROWN) != 0 };
    }

    public static float3 met(Lights* l, Looks_out o)
    {
        float3 light = 0.0;
        for (uint i = 0; o.ends && i < l.suns_many; i++)
        {
            worked++;
            OneLamp sun = lamp_at(l, i, o.time);
            Sent s = comes_from(sun, o.way);
            if (any(s.light > 0.0)) light += s.light * through(sun, o.at, o.way, s.far) * counts(l, sun, o, s.chance);
        }
        if (l.lamps_many == l.suns_many || (o.from_camera() ? (l.seen & 2) == 0 : !worth(o.chance))) return light;
        Search search = search_in(l.tree);
        uint i;
        while (search.next(l.tree, o.at, o.way, o.far, i))
        {
            OneLamp lamp = lamp_at(l, i, o.time);
#ifdef SMOKES
            if (lamp.kind == FIRE)
            {
                // nobody has to come to its end: what glows on the way counts
                Sent f = through_fire(lamp, o.at, o.way, o.near, o.far);
                if (any(f.light > 0.0)) light += f.light * counts(l, lamp, o, f.chance);
                continue;
            }
#endif
            Sent s = hit(lamp, o.at, o.way);
            if (any(s.light > 0.0) && s.far > o.near && s.far <= o.far) light += s.light * through(lamp, o.at, o.way, s.far) * counts(l, lamp, o, s.chance);
        }
        return light;
    }

    // How much of its light counts for a ray that ran into it. `chance`: that who asks this lamp asks this way.
    static float counts(Lights* l, OneLamp lamp, Looks_out o, float chance)
    {
        if (o.gathered && (lamp.flags & THROWN) != 0) return 0.0;
        if (o.from_camera()) return (lamp.flags & SEEN) != 0 ? 1.0 : 0.0;
        if ((lamp.flags & ALONE) != 0) return o.chance < ONLY_WAY ? 0.0 : (o.history & WAS_THROUGH) != 0 ? lamp.shares.z : lamp.shares.y;
        return o.chance >= ONLY_WAY ? 1.0 : weigh(o.chance, chance * chance_of(l.tree, o.at, o.up, lamp.trail));
    }
};

public float3 from_sky(Lights* l, float3 way) { return l.sky; }
