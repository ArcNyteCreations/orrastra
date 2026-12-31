// SPDX-License-Identifier: GPL-3.0-or-later
// What a surface does with light. A path asks only what is public here, so a new kind of material changes this file alone.
module material;
import shapes;

public static const float PI = 3.14159265;

public struct Material { public float3 color; public uint spare; };

public struct Materials
{
    public Material* all;
};

// The place on a surface that is asked.
public struct Spot
{
    public float3 at;            // in the world
    public float3 own;           // in the form's own space
    public float3 up;            // off the surface, on the side the ray came from
    public bool inside;          // that side is the inside: what the shape itself faces is then -up
    public float3 eye;           // back to where the ray came from
    public float wide;           // how much of the surface the ray sees
    public float off;            // how far from it a ray has to start, not to meet the same place again
    public float time;           // in the shutter, 0 to 1
    public bool seen;            // by the camera itself, not by way of another surface
    public Met met;              // which thing, box or triangle, and step it is
    public uint material;
};

// The one place that knows whose material a hit has.
public uint material_of(Shapes* s, Met met) { return s.things[met.thing].material; }

// Where a ray starts that leaves this way: on the side it leaves on.
public float3 start_of(Spot spot, float3 to) { return spot.at + spot.up * (dot(spot.up, to) >= 0.0 ? spot.off : -spot.off); }

// The material there, read once. What is in it is nobody's business but this file's.
public struct Surface { public float3 color; };

public Surface surface_at(Shapes* s, Materials* m, Spot spot) { return { m.all[spot.material].color }; }

// What is given out for the pixel: of white light, what comes back by scattering and as in a mirror, and how rough it is, 0 to 1.
public struct Looks { public float3 color, shine; public float rough; };

public Looks given_of(Surface m, Spot spot) { return { m.color, 0.0, 1.0 }; }

// The light it gives by itself toward the eye. The path counts it whole, which is right as long as no lamp that is asked is a thing: the first
// that is one has to be weighed here as the sun is, and `lamp_chance` then needs to know what was met and how far.
public float3 glows(Surface m, Spot spot) { return 0.0; }

// The chance of a way that is the only one, as in a mirror or through clear glass, or toward a lamp without size. `gives` and `chance_to`
// answer nothing for a way that only `goes_on` can find: no lamp that is asked shines along it, and what the path meets there counts whole.
public static const float ONLY_WAY = 1.0e30;

// Two ways to find the same light, one that took it with this chance and another that would have with that: the part that is counted here.
public float weigh(float chance, float other) { return chance >= ONLY_WAY ? 1.0 : chance / max(chance + other, 1.0e-30); }

// How much of the light from `to` goes on to the eye, for a light that covers one unit of angle, slant included.
public float3 gives(Surface m, Spot spot, float3 to) { return m.color * max(dot(spot.up, to), 0.0) / PI; }

// How likely `goes_on` takes this way, for each unit of angle.
public float chance_to(Surface m, Spot spot, float3 to) { return max(dot(spot.up, to), 0.0) / PI; }

// A way for the path to go on.
public struct Way
{
    public float3 to;
    public float3 share;         // of the light from there that goes on to the eye, divided by the chance of the way
    public float chance;         // as `chance_to`, or ONLY_WAY
    public bool straight;        // on through a hole or a thin pane, as if no surface were there. Nothing but `share` counts then
};

// `which` chooses among the parts of a material.
public Way goes_on(Surface m, Spot spot, float2 u, float which)
{
    // evenly on a disk, put up onto the half ball over it: more often where it counts more
    float r = sqrt(u.x), around = 2.0 * PI * u.y;
    float3 up = spot.up;
    float turn = up.z >= 0.0 ? 1.0 : -1.0, k = -1.0 / (turn + up.z), xy = up.x * up.y * k;
    float3 x = float3(1.0 + turn * up.x * up.x * k, turn * xy, -turn * up.x), y = float3(xy, turn + up.y * up.y * k, -up.y);
    float high = sqrt(max(1.0 - u.x, 1.0e-7));
    return { normalize(x * (r * cos(around)) + y * (r * sin(around)) + up * high), m.color, high / PI, false };
}

// Shadows go through what is cut out or thin and clear, and take on its color. A walk asks the first of these at each thing in a shadow's
// way, so it must cost no more than a look at the material. When it says no, `lets_through` is asked at one surface after the other: what
// part of the light goes on.
public bool is_solid(Materials* m, uint material) { return true; }

public float3 lets_through(Surface m, Spot spot) { return 0.0; }
