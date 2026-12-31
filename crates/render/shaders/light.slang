// SPDX-License-Identifier: GPL-3.0-or-later
// What gives light. A path asks one lamp at each surface, and gets the light of the sky and of lamps it runs into where it meets nothing.
// So a lamp is found in two ways, and `weigh` in material.slang sees to it that they come to its light once.
module light;
import shapes;
import material;

public struct Lights
{
    public float3 sun; public float sun_wide;       // the way to it; 1 less the cosine of half the angle it is wide, never 0
    public float3 sunlight; public uint spare;      // what falls on a surface that faces it; 0: no sun
    public float3 sky; public uint spare2;          // the same from everywhere
};

// One lamp, asked.
public struct Asks
{
    public float3 to;
    public float far;            // nothing beyond this is in the way
    public float3 light;         // from there, divided by `chance`. 0: ask nothing
    public float chance;         // that this lamp and this way were taken, for each unit of angle; ONLY_WAY for a lamp without size
    public uint lamp;
};

// Of a piece of the sun.
float3 sun_glows(Lights* l) { return l.sunlight / (PI * l.sun_wide * (2.0 - l.sun_wide)); }

float sun_chance(Lights* l) { return 1.0 / (2.0 * PI * l.sun_wide); }

// From a place that faces `up`. `which` chooses the lamp, `u` the place on it.
public Asks ask_lamp(Lights* l, float3 at, float3 up, float which, float2 u)
{
    // evenly over the sun
    float less = u.x * l.sun_wide, r = sqrt(less * (2.0 - less)), around = 2.0 * PI * u.y;
    float3 z = l.sun, x = normalize(cross(abs(z.z) < 0.9 ? float3(0, 0, 1) : float3(1, 0, 0), z)), y = cross(z, x);
    float3 to = normalize(x * (r * cos(around)) + y * (r * sin(around)) + z * (1.0 - less));
    return { to, ENDLESS, sun_glows(l) / sun_chance(l), sun_chance(l), 0 };
}

// The chance that `ask_lamp` takes this way from there: `Asks.chance` for a way that was found otherwise.
public float lamp_chance(Lights* l, float3 at, float3 up, float3 to)
{
    float3 beside = to - l.sun;
    return any(l.sunlight > 0.0) && 0.5 * dot(beside, beside) <= l.sun_wide ? sun_chance(l) : 0.0;
}

// The light of lamps endlessly far away that a ray runs into which meets nothing.
public float3 from_lamps(Lights* l, float3 way) { return lamp_chance(l, 0.0, 0.0, way) > 0.0 ? sun_glows(l) : 0.0; }

public float3 from_sky(Lights* l, float3 way) { return l.sky; }
