// SPDX-License-Identifier: GPL-3.0-or-later
// From what each pixel sees to a plain view: the colors, then the lines around what is picked, and edges without steps.
import table;
import paths;
import studio;

struct Told { Look* look; };
[[vk::push_constant]] Told told;

// What one sees here. Where what is picked lies in the face of another thing, rounding would choose between them, pixel by pixel: it wins.
Seen shown(Look* v, uint i)
{
    Seen s = v.seen[i];
    if (v.behind == nullptr || s.id == NONE) return s;
    Seen b = v.behind[i];
    if (b.id == NONE || ((tint(v, b.id) >> 24) & PICKED) == 0) return s;
    float pixel = 2.0 * v.spread / v.size.y * (v.flat_ != 0 ? 1.0 : b.far);
    return b.far <= s.far + 3.0 * pixel ? b : s;
}

[shader("compute")] [numthreads(8, 8, 1)]
void paint(uint2 at : SV_DispatchThreadID)
{
    Look* v = told.look;
    if (any(at >= uint2(v.size))) return;
    Seen s = shown(v, at.y * uint(v.size.x) + at.x);
    float4 color = { backdrop(v, float2(at) + 0.5), NOTHING };
    if (s.id != NONE)
    {
        Ray r = ray(v, float2(at) + 0.5 + v.shift);
        color = colored(v, s.id, s.step, r.from + r.way * s.far, unpack_way16(s.facing), r.way);
    }
    pictures[v.color][at] = color;
}

// How much a surface turns from one side of a pixel to the other: above 0 along an edge that stands out, below along a corner. What lies
// behind something else is another surface, however near it is in the picture.
float turning(Look* v, int2 at, float pixel)
{
    int wide = v.size.y > 1500.0 ? 2 : 1;
    float all_ = 0.0;
    for (int far = 1; far <= 2; far++)
        for (int k = 0; k < 2; k++)
        {
            int2 side = (k == 0 ? int2(1, 0) : int2(0, 1)) * far * wide;
            Place a = place(v, at - side), b = place(v, at + side);
            if (!a.there || !b.there) continue;
            float3 from = b.at - a.at;
            float apart = length(from), slant = max(min(abs(dot(a.up, v.back)), abs(dot(b.up, v.back))), 0.1);
            if (apart > 4.0 * far * wide * pixel / slant || apart == 0.0) continue;
            all_ += dot(b.up - a.up, from) / (apart * far);
        }
    return all_ / 3.0;
}

// How wide a pixel is so far away.
float pixel_at(Look* v, float far) { return 2.0 * v.spread / v.size.y * (v.flat_ != 0 ? 1.0 : max(far, 1.0e-6)); }

static const uint PLACES = 16;

// How much lies higher than the surface around a place, and how much lower, within the reach. Of 4 x 4 pixels each asks other places, and
// `blended` takes their mean, so there is no grain. The pictures of a view at rest turn all of it.
float2 around(Look* v, int2 at, Place here, float pixel)
{
    float most = clamp(v.reach / pixel, 3.0, v.size.y / 6.0), reach = most * pixel;
    uint one = (at.x & 3) + 4 * (at.y & 3);
    float2 chance = frac((float2(one, (one * 7 + 3) & 15) + 0.5) / 16.0 + v.shift);
    float2 all_ = 0.0;
    for (uint i = 0; i < PLACES; i++)
    {
        float angle = 6.2831853 * chance.x + i * 2.3999632, far = most * (i + chance.y) / PLACES;
        int2 to = at + int2(round(far * float2(cos(angle), sin(angle))));
        if (all(to == at) || any(to < 0) || any(to >= int2(v.size))) continue;
        Place there = place(v, to);
        if (!there.there) continue;
        float3 way = there.at - here.at;
        float apart = max(length(way), 1.0e-9), up = dot(way, here.up) / apart;
        // beside each other they count within the reach; above and below further, or the floor of a deep pocket had no walls from above
        float beside = 1.0 - up * up, near = saturate(1.0 - apart * apart * max(beside, 1.0 / 16.0) / (reach * reach));
        all_ += saturate(float2(up, -up) - 0.04) * near;
    }
    return all_ * float2(2.5, 1.6) / PLACES;
}

// What `around` finds, for each pixel.
[shader("compute")] [numthreads(8, 8, 1)]
void deepen(uint2 id : SV_DispatchThreadID)
{
    Look* v = told.look;
    if (any(id >= uint2(v.size))) return;
    Place here = place(v, int2(id));
    float far = -dot(here.at, v.back);
    float2 deep = here.there ? around(v, int2(id), here, pixel_at(v, far)) : 0.0;
    uint2 whole = uint2(min(deep, 3.0) * 20000.0);
    v.deep[id.y * uint(v.size.x) + id.x] = uint2(whole.x | whole.y << 16, asuint(here.there ? far : 1.0e30));
}

// The mean of the 4 x 4 pixels around one, as far as they lie on the same surface.
float2 blended(Look* v, int2 at, Place here, float pixel)
{
    float far = -dot(here.at, v.back), most = 8.0 * pixel / max(abs(dot(here.up, v.back)), 0.1);
    float3 all_ = 0.0;
    for (int i = 0; i < 16; i++)
    {
        int2 to = clamp(at + int2(i & 3, i >> 2) - 2, int2(0), int2(v.size) - 1);
        uint2 there = v.deep[to.y * int(v.size.x) + to.x];
        if (abs(asfloat(there.y) - far) <= most) all_ += float3(float2(there.x & 0xffff, there.x >> 16) / 20000.0, 1.0);
    }
    return all_.xy / max(all_.z, 1.0);
}

// Edges that stand out lighter and corners darker, over what `paint` made.
[shader("compute")] [numthreads(8, 8, 1)]
void cavity(uint2 id : SV_DispatchThreadID)
{
    Look* v = told.look;
    if (any(id >= uint2(v.size))) return;
    int2 at = int2(id);
    Place here = place(v, at);
    if (!here.there) return;
    float pixel = pixel_at(v, -dot(here.at, v.back));
    float2 deep = 0.0;                       // corners, edges
    if ((v.cavity & WORLD) != 0) deep = blended(v, at, here, pixel);
    if ((v.cavity & SCREEN) != 0)
    {
        float turns = turning(v, at, pixel);
        deep += saturate(float2(-turns, turns));
    }
    deep = saturate(deep * float2(v.valley, v.ridge));
    Texture2D<float4> from = images[v.color];
    float4 color = from[at];
    color.rgb = (color.rgb + 0.6 * deep.y * (0.35 + 0.65 * color.rgb)) * (1.0 - 0.75 * deep.x);
    pictures[v.color][at] = saturate(color);
}

// What of the things in `behind` is not what one sees here: 0 where there is none.
float marked(Look* v, int2 at)
{
    uint i = at.y * uint(v.size.x) + at.x;
    Seen s = v.behind[i];
    if (s.id == NONE) return 0.0;
    if (s.id == v.hover) return 0.75;
    float m = mark(tint(v, s.id) >> 24), there = v.seen[i].id == NONE ? NOTHING : mark(tint(v, shown(v, i).id) >> 24);
    return abs(m - there) >= 0.1 ? m : 0.0;
}

// What the engine has there. While the view moves its picture has fewer pixels.
float3 light(Look* v, int2 at)
{
    Texture2D<float4> from = images[v.light];
    if (all(v.light_size == uint2(v.size))) return from[at].rgb;
    float2 there = (float2(at) + 0.5) / v.size * float2(v.light_size) - 0.5;
    int2 low = int2(floor(there)), last = int2(v.light_size) - 1;
    float2 part = there - float2(low);
    int2 a = clamp(low, 0, last), b = clamp(low + 1, 0, last);
    return lerp(lerp(from[a].rgb, from[int2(b.x, a.y)].rgb, part.x), lerp(from[int2(a.x, b.y)].rgb, from[b].rgb, part.x), part.y);
}

// Puts a line around what is picked, a white one twice as thick around the active object, a thin blue one around what a click would pick, and a
// faint one where what is picked is behind something. Softens the steps along edges, or adds the picture to the others of a view at rest,
// which leaves no steps.
[shader("compute")] [numthreads(8, 8, 1)]
void finish(uint2 id : SV_DispatchThreadID)
{
    Look* v = told.look;
    int2 size = int2(v.size), at = int2(id), last = size - 1;
    if (any(at >= size)) return;
    Texture2D<float4> from = images[v.color];
    float4 here = from[at];
    static const int2 WAY[4] = { int2(1, 0), int2(0, 1), int2(-1, 0), int2(0, -1) };
    float4 near[4];
    float least = 1.0e9, most = 0.0, picked = 0.0, hover = 0.0, active = 0.0, covered = 0.0;
    int wide = v.size.y > 1500.0 ? 2 : 1;
    bool marks = v.behind != nullptr;
    for (int i = 0; i < 4; i++)
    {
        near[i] = from[clamp(at + WAY[i], int2(0), last)];
        float l = dot(near[i].rgb, float3(0.3, 0.6, 0.1));
        least = min(least, l);
        most = max(most, l);
        for (int k = 0; k < 4; k++)
        {
            int2 side = k % 2 == 0 ? WAY[i] : WAY[i] + WAY[(i + 1) % 4];
            int2 there = clamp(at + side * (k < 2 ? wide : 2 * wide), int2(0), last);
            float a = from[there].a, much = k == 0 ? 1.0 : 0.5;
            if (a < 0.4) active += k == 3 ? 0.5 : 1.0;
            else if (k < 2 && a < 0.6) picked += much;
            if (!marks || k > 1) continue;
            float m = marked(v, there);
            if (m > 0.6) hover += much;
            else if (m > 0.0) covered += much;
        }
    }
    float3 color = here.rgb;
    if (v.light != NONE_MADE)
    {
        color = light(v, at);
        if (abs(here.a - NOTHING) < 0.01) color = ground(v, float2(at) + 0.5, color);
    }
    else if (most - least > 0.06 && (v.mean == NONE_MADE || v.share == 1.0))
    {
        // along the edge, not across it
        float across = abs(dot(near[0].rgb - near[2].rgb, float3(0.33))), up = abs(dot(near[1].rgb - near[3].rgb, float3(0.33)));
        float3 side = across > up ? near[0].rgb + near[2].rgb : near[1].rgb + near[3].rgb;
        color = lerp(color, 0.5 * side, 0.4);
    }
    Seen s = shown(v, at.y * uint(v.size.x) + at.x);
    if (v.blurs > 0.0 && s.id != NONE)
    {
        // what the lens blurs by less than a pixel is sharp
        Ray r = ray(v, float2(at) + 0.5 + v.shift);
        float3 p = r.from + r.way * s.far;
        float ahead = -dot(p, v.back) - (v.flat_ != 0 ? v.before : 0.0), sharp = v.focus + dot(v.lean, float2(dot(p, v.right), dot(p, v.up)));
        float pixels = v.blurs * abs(1.0 - ahead / sharp) / (v.flat_ != 0 ? 1.0 : max(ahead, 1.0e-6));
        color = lerp(color, float3(0.1, 0.95, 0.8), 0.55 * (1.0 - smoothstep(0.7, 1.3, pixels)));
    }
    float around = 0.0;
    float3 amber = float3(0xff, 0xb2, 0x3e) / 255.0;
    if (here.a > 0.6)
    {
        if (active > 0.0) color = lerp(color, 1.0, saturate(active));
        else if (picked > 0.0) color = lerp(color, amber, saturate(picked));
        else if (marks && marked(v, at) > 0.0) {}
        else if (covered > 0.0) color = lerp(color, amber, 0.45 * saturate(covered));
        else around = saturate(hover);
    }
    if (v.mean != NONE_MADE)
    {
        // what is in a new image can be anything, also what is no number
        float4 mean = v.share == 1.0 ? float4(0.0) : images[v.mean][at];
        mean = float4(lerp(mean.rgb, color * color, v.share), lerp(mean.a, around, v.hover_share));
        pictures[v.mean][at] = mean;
        color = sqrt(mean.rgb);
        around = mean.a;
    }
    pictures[v.into][at] = float4(lerp(color, float3(0.45, 0.75, 1.0), around), 1.0);
}
