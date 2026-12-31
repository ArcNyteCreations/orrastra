// SPDX-License-Identifier: GPL-3.0-or-later
// What a surface does with light. A path asks only what is public here, so a new kind of material changes this file alone.
module material;
import subject;

public static const float PI = 3.14159265;

// The place on a surface that is asked.
public struct Spot
{
    public float3 at;            // in the world
    public float3 own;           // in the form's own space
    public float3 up;            // off the surface, on the side the path came from
    public float3 eye;           // back to where the path came from
    public float wide;           // how much of the surface the path sees
    public uint material;
};

// The material there, read once.
public struct Surface { public float3 color; public float rough; };

public Surface surface_at(Subject* s, Spot spot) { return { s.materials[spot.material].color, 1.0 }; }

// How much of the light from `to` goes on to the eye, for a light that covers one unit of angle, slant included.
public float3 gives(Surface m, Spot spot, float3 to) { return m.color * max(dot(spot.up, to), 0.0) / PI; }

// How likely `goes_on` takes this way, for each unit of angle.
public float chance(Surface m, Spot spot, float3 to) { return max(dot(spot.up, to), 0.0) / PI; }

// A way for the path to go on.
public struct Way
{
    public float3 to;
    public float3 share;         // of the light from there that goes on to the eye, divided by the chance of the way
    public float chance;         // as above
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
    return { normalize(x * (r * cos(around)) + y * (r * sin(around)) + up * high), m.color, high / PI };
}
