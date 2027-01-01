// SPDX-License-Identifier: GPL-3.0-or-later
// Lines along the edges of what a plain view shows: where a surface has a kink, where two steps of a recipe meet, where something ends in
// front of something else, and around the faces of a mesh. A face of more than three corners shows as one, not as the triangles it is made of.
import table;
import paths;
import shapes;
import plain;
import studio;

struct Told { Look* look; };
[[vk::push_constant]] Told told;

// Of two triangles of a mesh that lie beside each other in the picture: 0 to 1, less where they are hardly larger than the line.
float between(Look* v, uint2 a, uint2 b, float pixel)
{
    if (a.x != b.x) return 1.0;
    float3 p[3], q[3];
    corners_of(v.shapes, a.x, a.y, p);
    corners_of(v.shapes, b.x, b.y, q);
    float3 up = cross(p[1] - p[0], p[2] - p[0]), other = cross(q[1] - q[0], q[2] - q[0]);
    float large = sqrt(0.5 * max(length(up), length(other))) / pixel;
    float much = saturate((large - 2.0) / 6.0);
    if (abs(dot(up, other)) < 0.99999 * length(up) * length(other)) return much;
    // one flat face: the line between its two triangles is the longest side of both
    uint free_p = 3, free_q = 3, both = 0;
    for (uint i = 0; i < 3; i++)
    {
        bool shared = false;
        for (uint k = 0; k < 3; k++) shared = shared || all(p[i] == q[k]);
        if (shared) both++; else free_p = i;
    }
    for (uint k = 0; k < 3; k++)
        if (!all(q[k] == p[0]) && !all(q[k] == p[1]) && !all(q[k] == p[2])) free_q = k;
    if (both != 2 || free_p > 2 || free_q > 2) return much;
    float3 one = p[(free_p + 1) % 3], two = p[(free_p + 2) % 3];
    float side = 0.9999 * distance(one, two);
    float beside = max(max(distance(one, p[free_p]), distance(two, p[free_p])), max(distance(one, q[free_q]), distance(two, q[free_q])));
    return side > beside ? 0.0 : much;
}

float edge(Look* v, int2 at, int2 side, Place here, float pixel)
{
    int2 to = at + side;
    if (any(to < 0) || any(to >= int2(v.size))) return 0.0;
    Place there = place(v, to);
    uint i = at.y * uint(v.size.x) + at.x, k = to.y * uint(v.size.x) + to.x;
    Seen a = v.seen[i], b = v.seen[k];
    if (!there.there || a.id != b.id) return 1.0;
    float3 way = there.at - here.at;
    float apart = length(way), turned = dot(here.up, there.up);
    if (apart > 8.0 * pixel && min(abs(dot(way, here.up)), abs(dot(way, there.up))) > 0.5 * apart) return 1.0;
    // a kink turns at once, something small and round with every pixel
    Place before = place(v, at - side), after = place(v, to + side);
    bool goes_on = before.there && after.there && min(dot(before.up, here.up), dot(there.up, after.up)) < 0.5 + 0.5 * turned;
    if (turned < 0.94 && !goes_on) return 1.0;
    uint2 f = v.faces[i], g = v.faces[k];
    if (f.x == NONE) return ((a.step ^ b.step) & STEP_MOST) != 0 ? 1.0 : 0.0;
    return all(f == g) ? 0.0 : between(v, f, g, pixel);
}

[shader("compute")] [numthreads(8, 8, 1)]
void wires(uint2 id : SV_DispatchThreadID)
{
    Look* v = told.look;
    if (any(id >= uint2(v.size))) return;
    int2 at = int2(id);
    Place here = place(v, at);
    if (!here.there) return;
    float pixel = 2.0 * v.spread / v.size.y * (v.flat_ != 0 ? 1.0 : max(-dot(here.at, v.back), 1.0e-6));
    float much = max(edge(v, at, int2(1, 0), here, pixel), edge(v, at, int2(0, 1), here, pixel));
    if (v.wires_wide > 1) much = max(much, max(edge(v, at, int2(-1, 0), here, pixel), edge(v, at, int2(0, -1), here, pixel)));
    Texture2D<float4> from = images[v.color];
    float4 color = from[at];
    color.rgb = lerp(color.rgb, 0.03 * color.a, much * v.wires);
    pictures[v.color][at] = color;
}
