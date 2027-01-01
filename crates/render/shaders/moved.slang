// SPDX-License-Identifier: GPL-3.0-or-later
// Where the surface that a pixel shows is in another picture, of another moment or from another place: src/moved.rs is the other half.
module moved;
import camera;
import paths;
import shapes;

// How a thing got from where it is in this picture to where it is in the other one. 64 bytes.
public struct Move
{
    public float4 rows[3];       // from this picture's middle to the other one's
    public uint id;              // what it is called there. NONE: nobody knows how it moved
    public uint spare[3];
};

public struct Moved
{
    public Move* all;            // by id. None: nothing moved
    public float3 aside;         // for those: from this picture's middle to the other one's
    public uint many;
};

// A place on a surface.
public struct Place { public float3 at, up; public uint thing; };

// The place that a pixel shows, around the middle of its picture. `inside`: where in the pixel, 0 to 1; `depth`: as `Given` has it.
public float3 place_of(View v, uint2 pixel, float2 inside, float depth)
{
    float share;
    Asked a = camera_ray(v, pixel, inside, 0.5, 0.0, share);
    if (v.kind <= FLAT) depth = (depth + dot(a.from - v.at, v.back)) / -dot(a.way, v.back);
    return a.from + a.way * depth;
}
public Place place_of(View v, uint2 pixel, Given g)
{
    float2 inside = float2((g.rough_shift >> uint2(16, 24)) & 255) / 255.0;
    return { place_of(v, pixel, inside, g.depth), unpack_way16(g.facing), g.thing };
}

// Where that is in the other picture, around its middle. False: nobody knows.
public bool carried(Moved m, inout Place p)
{
    if (m.many == 0) { p.at += m.aside; return true; }
    if (p.thing >= m.many || m.all[p.thing].id == NONE) return false;
    Move one = m.all[p.thing];
    float3 x = one.rows[0].xyz, y = one.rows[1].xyz, z = one.rows[2].xyz, at = p.at;
    p.at = float3(dot(x, at) + one.rows[0].w, dot(y, at) + one.rows[1].w, dot(z, at) + one.rows[2].w);
    // what stands upright on a surface still does when that is stretched
    float3 yz = cross(y, z), up = float3(dot(yz, p.up), dot(cross(z, x), p.up), dot(cross(x, y), p.up));
    p.up = normalize(dot(x, yz) < 0.0 ? -up : up);
    p.thing = one.id;
    return true;
}

// Whether the other picture, of this size, shows this place at `on` or right beside. Something may be in front of it there.
public bool is_seen(View there, uint2 size, Given* given, Place p, float3 on)
{
    if (!(on.z > 0.0) || any(on.xy < 0.0) || any(on.xy >= float2(size))) return false;
    // as far as two pixels reach
    float off = 2.0 * there.grows * (there.kind == FLAT ? 1.0 : on.z);
    for (int y = -1; y <= 1; y++)
        for (int x = -1; x <= 1; x++)
        {
            int2 at = int2(on.xy) + int2(x, y);
            if (any(at < 0) || any(at >= int2(size))) continue;
            Given g = given[at.y * size.x + at.x];
            if (g.thing != p.thing || !(g.depth > 0.0)) continue;
            Place q = place_of(there, at, g);
            if (dot(q.up, p.up) > 0.8 && abs(dot(q.at - p.at, p.up)) < off) return true;
        }
    return false;
}

// For every pixel of a picture its place on another one, in pixels from the upper left corner. NOWHERE: the other one doesn't have it. ---------

struct Finds
{
    View* now; View* then;
    Given* given; Given* given_then;
    float2* into;
    Moved moved;
    uint2 size, size_then;
    uint2 rows;
};
[[vk::push_constant]] Finds finds;

static const float NOWHERE = -1.0e9;
// What a mirror shows moves in its own way. So rough a surface is none, and one that gives back less so than otherwise doesn't count.
static const uint ROUGH = 64;

bool is_mirror(Given g)
{
    uint3 by = uint3(0, 8, 16), color = (g.color >> by) & 255, shine = (g.shine >> by) & 255;
    return (g.rough_shift & 255) < ROUGH && shine.r + shine.g + shine.b > color.r + color.g + color.b;
}

[shader("compute")] [numthreads(8, 8, 1)]
void find(uint2 at : SV_DispatchThreadID)
{
    Finds f = finds;
    at.y += f.rows.x;
    if (any(at >= f.size)) return;
    uint i = at.y * f.size.x + at.x;
    f.into[i] = NOWHERE;
    Given g = f.given[i];
    if (g.thing == NONE || !(g.depth > 0.0)) return;
    Place p = place_of(*f.now, at, g);
    float2 inside = float2((g.rough_shift >> uint2(16, 24)) & 255) / 255.0;
    if (!carried(f.moved, p)) return;
    float3 on = on_picture(*f.then, p.at);
    if (!is_seen(*f.then, f.size_then, f.given_then, p, on)) return;
    // as far as its first sample moved, the pixel's middle did
    float2 to = on.xy - inside + 0.5;
    if (is_mirror(g) && length(to - float2(at) - 0.5) > 0.1) return;
    f.into[i] = to;
}

void sizes() { static_assert(sizeof(Move) == 64, "src/moved.rs counts on it"); }
