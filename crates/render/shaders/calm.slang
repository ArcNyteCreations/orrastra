// SPDX-License-Identifier: GPL-3.0-or-later
// Takes the grain out of a picture with one sample a pixel, for a view that moves (src/calm.rs says in which order): what the pictures before it
// knew of the same places helps first, then the pixels around, as far as they show the same surface. No network: a fiftieth of its time.
//
// It works on the light that falls on things, without their color, so patterns stay as sharp as the sample saw them.
import table;
import paths;
import camera;
import moved;
import shapes;
import grainy;

// Where the surface of a pixel is. Every step looks at those around, so it is as small as it can be: 8 bytes.
struct Near
{
    float depth;                 // of the surface at the pixel's middle, as `Given` counts it. 0: nothing
    uint way;                    // which way it faces, 12 bits twice; `mirror`, 6 bits; in a half picture, which of its four pixels it is
};

struct Calms
{
    View view, was;              // of this picture, and of the one before, each counted from a point of its own
    Moved moved;
    Given* given;
    Near* near; Near* near_before;       // 0 without one before
    uint2* light; uint2* light_before;   // halves: the light without the color, and how many samples it is the mean of
    uint* mark; uint* mark_before;       // `marked`
    uint* color;                 // what the light is taken times at the end: 10 bits each, of 2. `GLOWS`, and 0 where nothing is
    uint2* one; uint2* other;    // halves: light without the color, and how far it may be off. At last `other` holds the half pictures
    uint2 size, size_before;
    uint picture;                // what the samples gave
    uint flat_;                  // the cleaned picture, with the steps along its edges
    uint steady, steady_before;  // the same without them
    uint into;
    float most;                  // samples that what is known counts for at most
    uint changed;                // 1: something else than the eye did, 2: the light did
    float samples;               // of each pixel, whose mean the picture is. At rest it is cleaned again and again, always from the same one before
};

struct Told { Calms* c; uint step; float share; };
[[vk::push_constant]] Told told;

float bright(float3 c) { return dot(c, float3(0.212671, 0.715160, 0.072169)); }

float4 unpacked(uint2 v) { return float4(unpack_half(v.x), unpack_half(v.y)); }
uint2 packed(float4 v) { return { pack_half(v.xy), pack_half(v.zw) }; }

// What a pixel shows, unpacked.
struct Seen
{
    float depth;
    float3 up;
    float mirror;                // from 0 to 1, how much a surface shows as in a mirror. 2: it glows, and its color says nothing
    int2 part;                   // in a half picture: which of its four pixels it is
};

static const uint GLOWS = 1u << 30;

Near near_of(float depth, uint facing, float mirror)
{
    uint how = mirror >= 2.0 ? 63 : uint(saturate(mirror) * 62.0 + 0.5);
    return { depth, ((facing >> 4) & 0xfff) | ((facing >> 20) << 12) | (how << 24) };
}

Seen seen(Near n)
{
    uint how = (n.way >> 24) & 63;
    // the middle of what was cut off
    uint facing = ((n.way & 0xfff) << 4) | (((n.way >> 12) & 0xfff) << 20) | 0x80008;
    return { n.depth, unpack_way16(facing), how == 63 ? 2.0 : float(how) / 62.0, int2(n.way >> 30 & 1, n.way >> 31) };
}

// The id of a thing, and how far its samples are from each other: 22 bits and 10. So small a step of that is 2 in 100.
static const uint THINGS = (1u << 22) - 1;
uint marked(uint thing, float apart)
{
    return min(thing, THINGS) | (uint(clamp((log2(max(apart, 1.0e-9)) + 16.0) * 32.0, 0.0, 1023.0) + 0.5) << 22);
}
float apart_of(uint mark) { uint v = mark >> 22; return v == 0 ? 0.0 : exp2(float(v) / 32.0 - 16.0); }

// Places. -----------------------------------------------------------------------------------------------------------------------------

Asked ray_at(View v, float2 place)
{
    float share;
    int2 pixel = int2(floor(place));
    return camera_ray(v, uint2(pixel), place - float2(pixel), 0.5, 0.0, share);
}

float depth_at(View v, float3 at) { return v.kind <= FLAT ? -dot(at - v.at, v.back) : length(at - v.at); }

float3 point_at(View v, float2 place, float depth)
{
    int2 pixel = int2(floor(place));
    return place_of(v, uint2(pixel), place - float2(pixel), depth);
}

// Over a flat surface this grows evenly from pixel to pixel, which the depth itself doesn't.
float even(View v, float depth) { return v.kind == FLAT ? depth : 1.0 / max(depth, 1.0e-9); }

// The depth of the surface through this point where another place of the picture shows it.
float on_plane(View v, float2 place, float3 at, float3 up, float depth)
{
    Asked a = ray_at(v, place);
    float across = dot(up, a.way);
    if (abs(across) < 1.0e-4) return depth;
    float d = depth_at(v, a.from + a.way * (dot(up, at - a.from) / across));
    return d > 0.25 * depth && d < 4.0 * depth ? d : depth;
}

// What a pixel shows, and how to tell whether another one shows more of it.
struct Here { float3 up; float even_; float2 slope; float mirror; };

Here here(View v, uint2 at, Seen k)
{
    Here h;
    h.up = k.up;
    h.mirror = k.mirror;
    h.even_ = even(v, k.depth);
    float2 middle = float2(at) + 0.5;
    float3 p = point_at(v, middle, k.depth);
    h.slope = float2(even(v, on_plane(v, middle + float2(1.0, 0.0), p, h.up, k.depth)),
        even(v, on_plane(v, middle + float2(0.0, 1.0), p, h.up, k.depth))) - h.even_;
    return h;
}

// From 0 to 1. `off`: how many pixels away the other one is.
float same(Here h, Near other, float2 off)
{
    if (!(other.depth > 0.0)) return 0.0;
    float away = abs(even(told.c.view, other.depth) - h.even_ - dot(h.slope, off));
    float may = 0.01 * abs(h.even_) + 0.3 * dot(abs(h.slope), abs(off));
    if (away > may) return 0.0;
    Seen k = seen(other);
    if (abs(k.mirror - h.mirror) > 0.3) return 0.0;
    float turned = saturate(dot(h.up, k.up));
    turned *= turned; turned *= turned; turned *= turned; turned *= turned;
    return turned * turned;
}

// Light and color. ------------------------------------------------------------------------------------------------------------------------

static const float LEAST = 0.02;     // of white light: what gives back less says little about the light on it

// What the light of a pixel is taken times at the end.
float3 color_of(Given g, float3 light, out bool glows)
{
    float3 color = float3((uint3(g.color) >> uint3(0, 8, 16)) & 255) / 255.0 + float3((uint3(g.shine) >> uint3(0, 8, 16)) & 255) / 255.0;
    float all_ = bright(color);
    glows = all_ < LEAST;
    // light of a color that the surface doesn't give back is its own
    for (uint i = 0; i < 3 && !glows; i++) glows = color[i] < LEAST && light[i] > 4.0 * LEAST * bright(light) / all_;
    return glows ? float3(1.0) : color;
}

float3 without(float3 light, float3 color)
{
    float mean = bright(light) / max(bright(color), LEAST);
    return select(color < LEAST, float3(mean), light / max(color, LEAST));
}

float3 picture_at(uint2 at)
{
    float3 light = images[told.c.picture][at].rgb;
    return select(isfinite(light), clamp(light, 0.0, 65000.0), 0.0);
}

// What is known of each pixel, as the rest needs it.
[shader("compute")] [numthreads(8, 8, 1)]
void gather(uint2 at : SV_DispatchThreadID)
{
    Calms* c = told.c;
    if (any(at >= c.size)) return;
    uint i = at.y * c.size.x + at.x;
    Given g = c.given[i];
    c.one[i] = 0;
    c.color[i] = 0;
    c.mark[i] = 0;
    c.near[i] = {};
    if (g.thing == NONE) return;
    bool glows;
    float3 light = picture_at(at), color = color_of(g, light, glows), shine = float3((uint3(g.shine) >> uint3(0, 8, 16)) & 255) / 255.0;
    float rough = float(g.rough_shift & 255) / 255.0;
    float mirror = glows ? 2.0 : saturate(bright(shine) / max(bright(color), LEAST)) * saturate((0.5 - rough) / 0.4);
    float2 place = float2(at) + float2((g.rough_shift >> 16) & 255, g.rough_shift >> 24) / 255.0;
    float3 up = unpack_way16(g.facing), p = point_at(c.view, place, g.depth);
    c.near[i] = near_of(max(on_plane(c.view, float2(at) + 0.5, p, up, g.depth), 1.0e-9), g.facing, mirror);
    c.mark[i] = marked(g.thing, 0.0);
    uint3 parts = uint3(color * 510.0 + 0.5);
    c.color[i] = parts.x | (parts.y << 10) | (parts.z << 20) | (glows ? GLOWS : 0) | (1u << 31);
    c.one[i] = packed(float4(without(light, color), 0.0));
}

// The pictures before. --------------------------------------------------------------------------------------------------------------------

// Where the picture before showed this place, in its pixels, and how deep. False: nowhere, or nobody knows. Then `p` is the place as it was.
bool before_at(inout Place p, out float3 place)
{
    Calms* c = told.c;
    place = 0.0;
    if (p.thing == NONE) p.at += c.moved.aside;
    else if (!carried(c.moved, p)) return false;
    place = on_picture(c.was, p.at);
    return place.z > 0.0 && all(place.xy > -0.5) && all(place.xy < float2(c.size_before) + 0.5);
}

// The light that was known there: in `a` how many samples it is the mean of, 0 for none.
float4 known(Place p, float mirror, out float apart)
{
    Calms* c = told.c;
    apart = 0.0;
    float3 place;
    if (c.near_before == nullptr || !before_at(p, place)) return 0.0;
    float off = 0.01 * place.z + 0.5 * c.was.grows * (c.was.kind == FLAT ? 1.0 : place.z);
    int2 low = int2(floor(place.xy - 0.5));
    float2 part = place.xy - 0.5 - float2(low);
    float4 sum = 0.0;
    float all_ = 0.0;
    for (int i = 0; i < 4; i++)
    {
        int2 at = low + int2(i & 1, i >> 1);
        if (any(at < 0) || any(at >= int2(c.size_before))) continue;
        uint n = at.y * int(c.size_before.x) + at.x, mark = c.mark_before[n];
        Near b = c.near_before[n];
        if (!(b.depth > 0.0) || (mark & THINGS) != p.thing) continue;
        Seen k = seen(b);
        if (abs(k.mirror - mirror) > 0.3 || dot(k.up, p.up) < 0.8) continue;
        float3 q = point_at(c.was, float2(at) + 0.5, k.depth);
        if (abs(dot(q - p.at, p.up)) > off) continue;
        float4 light = unpacked(c.light_before[n]);
        if (!(light.a > 0.0)) continue;
        float w = ((i & 1) != 0 ? part.x : 1.0 - part.x) * ((i >> 1) != 0 ? part.y : 1.0 - part.y) + 1.0e-4;
        sum += w * light;
        apart += w * apart_of(mark);
        all_ += w;
    }
    if (all_ < 0.01) return 0.0;
    apart /= all_;
    return sum / all_;
}

// Adds the sample of each pixel to what the pictures before knew of the same place.
[shader("compute")] [numthreads(8, 8, 1)]
void reuse(uint2 at : SV_DispatchThreadID)
{
    Calms* c = told.c;
    if (any(at >= c.size)) return;
    uint i = at.y * c.size.x + at.x;
    Near near = c.near[i];
    if (!(near.depth > 0.0)) { c.other[i] = 0; c.light[i] = 0; return; }
    Seen k = seen(near);
    uint thing = c.mark[i] & THINGS;
    float3 light = unpacked(c.one[i]).rgb;
    float apart = 0.0;
    float4 old = 0.0;
    if (thing != THINGS) old = known({ point_at(c.view, float2(at) + 0.5, k.depth), k.up, thing }, k.mirror, apart);
    float own = bright(light), around = bright(old.rgb), spread_ = 0.0, all_ = 0.0;
    float3 mean = old.rgb;
    bool alone = old.a < 4.0;
    // where little is known: what the pixels around say, without this one. Every second one does where something changed
    if (alone || c.changed != 0)
    {
        Here h = here(c.view, at, k);
        float squares = 0.0;
        mean = 0.0;
        for (int n = 0; n < 25; n += alone ? 1 : 2)
        {
            int2 off = int2(n % 5, n / 5) - 2, to = int2(at) + off;
            if (n == 12 || any(to < 0) || any(to >= int2(c.size))) continue;
            uint j = to.y * c.size.x + to.x;
            float w = same(h, c.near[j], float2(off));
            if (w <= 0.0) continue;
            float3 l = unpacked(c.one[j]).rgb;
            float b = bright(l);
            mean += w * l;
            squares += w * b * b;
            all_ += w;
        }
        mean = all_ > 0.0 ? mean / all_ : light;
        around = bright(mean);
        float middle = (around * all_ + own) / (all_ + 1.0);
        spread_ = all_ > 1.0 ? sqrt(max((squares + own * own) / (all_ + 1.0) - middle * middle, 0.0)) : own;
    }
    // one path that found a tiny bright thing would be a spot in many pictures
    float b = bright(light), most = 12.0 * (1.0 + old.a) * c.samples * max(around, bright(old.rgb)) + 1.0e-3;
    if ((all_ > 4.0 || !alone) && b > most) { light *= most / b; b = most; }
    if (old.a > 0.0 && c.changed != 0)
    {
        // light may be another one now: what is known stays near what the samples around say
        bool other = c.changed > 1;
        float wide = other ? 2.0 * spread_ / sqrt(all_ + 1.0) : spread_;
        float was = bright(old.rgb), to = clamp(was, around - wide, around + wide);
        if (all_ > (other ? 1.0 : 4.0) && (other || to != was))
        {
            // another lamp has another color, too
            old.rgb = was > 1.0e-6 && !other ? old.rgb * (to / was) : mean * (to / max(around, 1.0e-6));
            apart *= to / max(was, 1.0e-6);
            old.a = min(old.a, other ? 1.0 : 2.0);
        }
        else if (other) old.a = 0.0;
    }
    float mirrors = k.mirror >= 2.0 ? 0.0 : k.mirror;
    float many = min(old.a, lerp(c.most, 1.0, mirrors)), n = c.samples, part = n / (many + n);
    // how far the samples are from each other: what is known of that, and how far these are from those before
    float away = b - bright(old.rgb), square = lerp(apart * apart, away * away * n * many / (n + many), n > 1.0 ? 0.5 : 1.0 / (many + 1.0));
    light = lerp(old.rgb, light, part);
    if (many < 3.0) square = max(square, spread_ * spread_ * n);
    c.mark[i] = marked(thing, sqrt(square));
    if (many >= 3.0) square *= (many + 1.0) / many;
    c.light[i] = packed(float4(light, many + n));
    c.other[i] = packed(float4(light, sqrt(square / (many + n))));
}

// The pixels around. ------------------------------------------------------------------------------------------------------------------------

static const float AT[3] = { 0.5, 0.25, 0.0 };

uint2 half_size() { return (told.c.size + 1) / 2; }

// One step over a picture of this size, whose pixels lie `grid` of the whole one's apart. What differs by more than the grain explains stays apart.
uint2 spreads(uint2 at, uint2 size, int grid, int apart, Near* near, uint2* from, Seen k, float samples)
{
    uint i = at.y * size.x + at.x;
    float4 own = unpacked(from[i]);
    Here h = here(told.c.view, at * grid + uint2(k.part), k);
    // how far off it may be is a guess itself, and steadier as a mean
    float off = 0.0, all_ = 0.0;
    for (int y = -1; y <= 1; y++)
        for (int x = -1; x <= 1; x++)
        {
            int2 to = clamp(int2(at) + int2(x, y), int2(0), int2(size) - 1);
            float v = unpack_half(from[to.y * size.x + to.x].y).y, w = AT[abs(x)] * AT[abs(y)];
            off += w * v * v;
            all_ += w;
        }
    // of few samples nobody can tell light from grain yet
    float may = (3.0 + 20.0 / (samples * samples)) * sqrt(off / all_) + 1.0e-4, b = bright(own.rgb);
    float whole = AT[0] * AT[0], errors = whole * whole * own.a * own.a;
    float3 sum = whole * own.rgb;
    for (int y = -1; y <= 1; y++)
        for (int x = -1; x <= 1; x++)
        {
            int2 to = int2(at) + int2(x, y) * apart;
            if ((x == 0 && y == 0) || any(to < 0) || any(to >= int2(size))) continue;
            uint n = to.y * size.x + to.x;
            Near other = near[n];
            float2 away = float2((to - int2(at)) * grid + int2(other.way >> 30 & 1, other.way >> 31) - k.part);
            float w = AT[abs(x)] * AT[abs(y)] * same(h, other, away);
            if (w <= 0.0) continue;
            float4 l = unpacked(from[n]);
            w *= exp(-abs(bright(l.rgb) - b) / may);
            sum += w * l.rgb;
            errors += w * w * l.a * l.a;
            whole += w;
        }
    return packed(float4(sum / whole, sqrt(errors) / whole));
}

// A mean over the same surface with the pixels right beside. The next picture goes on from here: so what is known spreads as well.
[shader("compute")] [numthreads(8, 8, 1)]
void spread(uint2 at : SV_DispatchThreadID)
{
    Calms* c = told.c;
    if (any(at >= c.size)) return;
    uint i = at.y * c.size.x + at.x;
    Near near = c.near[i];
    if (!(near.depth > 0.0)) { c.one[i] = 0; return; }
    float samples = unpack_half(c.light[i].y).y;
    uint2 made = spreads(at, c.size, 1, 1, c.near, c.other, seen(near), samples);
    c.one[i] = made;
    c.light[i] = uint2(made.x, pack_half(float2(unpack_half(made.y).x, samples)));
}

// From here on a quarter of the pixels does: light that still has to be spread changes slowly. Each stands for one of its four, in turns the
// nearest and the farthest, so that what is thin stays in, and what is behind it too.
[shader("compute")] [numthreads(8, 8, 1)]
void halve(uint2 at : SV_DispatchThreadID)
{
    Calms* c = told.c;
    uint2 size = half_size();
    if (any(at >= size)) return;
    uint i = at.y * size.x + at.x, all_ = size.x * size.y;
    bool nearest = ((at.x + at.y) & 1) == 0;
    Near best = {};
    uint2 part = 0;
    for (uint n = 0; n < 4; n++)
    {
        uint2 to = 2 * at + uint2(n & 1, n >> 1);
        if (any(to >= c.size)) continue;
        Near k = c.near[to.y * c.size.x + to.x];
        if (k.depth > 0.0 && (!(best.depth > 0.0) || (k.depth < best.depth) == nearest)) { best = k; part = uint2(n & 1, n >> 1); }
    }
    c.other[all_ + i] = 0;
    best.way |= (part.x << 30) | (part.y << 31);
    ((Near*)c.other)[i] = best;
    if (!(best.depth > 0.0)) return;
    Here h = here(c.view, 2 * at + part, seen(best));
    float3 sum = 0.0;
    float errors = 0.0, whole = 0.0;
    for (uint n = 0; n < 4; n++)
    {
        uint2 to = 2 * at + uint2(n & 1, n >> 1);
        if (any(to >= c.size)) continue;
        uint j = to.y * c.size.x + to.x;
        float w = all(to == 2 * at + part) ? 1.0 : same(h, c.near[j], float2(int2(to) - int2(2 * at + part)));
        if (w <= 0.0) continue;
        float4 l = unpacked(c.one[j]);
        sum += w * l.rgb;
        errors += w * w * l.a * l.a;
        whole += w;
    }
    c.other[all_ + i] = packed(float4(sum / whole, sqrt(errors) / whole));
}

// The same mean in the half picture, each time from twice as far.
[shader("compute")] [numthreads(8, 8, 1)]
void spread_half(uint2 at : SV_DispatchThreadID)
{
    Calms* c = told.c;
    uint2 size = half_size();
    if (any(at >= size)) return;
    uint i = at.y * size.x + at.x, all_ = size.x * size.y;
    uint2* from = c.other + all_ * (1 + (told.step & 1));
    uint2* into = c.other + all_ * (2 - (told.step & 1));
    Near* near = (Near*)c.other;
    if (!(near[i].depth > 0.0)) { into[i] = 0; return; }
    Seen k = seen(near[i]);
    // a picture in a mirror has edges that the mirror doesn't
    if (k.mirror < 2.0 && k.mirror > 0.5 && told.step > 0) { into[i] = from[i]; return; }
    uint2 whole = 2 * at + uint2(k.part);
    into[i] = spreads(at, size, 2, 1 << told.step, near, from, k, unpack_half(c.light[whole.y * c.size.x + whole.x].y).y);
}

// Back to a picture. ------------------------------------------------------------------------------------------------------------------------

// How much of a pixel at rest may be the plain mean already: where several surfaces or colors meet in it, as only the samples know how much it has of
// each, and where the grain can't be seen any more.
float plain(uint2 at, uint i, Here h, float3 white, float b)
{
    Calms* c = told.c;
    bool edge = false;
    float apart = apart_of(c.mark[i]);
    for (int n = 0; n < 4; n++)
    {
        int2 off = int2(n < 2 ? 2 * n - 1 : 0, n < 2 ? 0 : 2 * n - 5), to = int2(at) + off;
        if (any(to < 0) || any(to >= int2(c.size))) continue;
        uint j = to.y * c.size.x + to.x, color = c.color[j];
        float3 beside = (color & GLOWS) != 0 ? float3(1.0) : float3((uint3(color) >> uint3(0, 10, 20)) & 1023) / 510.0;
        edge = edge || same(h, c.near[j], float2(off)) < 0.1 || any(abs(beside - white) > 0.1 * white + 0.01);
        apart = max(apart, apart_of(c.mark[j]));
    }
    float grain = apart * bright(white) / sqrt(c.samples) / (b + 0.1), known = c.samples / (c.samples + 3.0 + 100.0 * grain);
    return max(edge ? known : 0.0, saturate(SEEN / max(grain, 1.0e-9)));
}

static const float SEEN = 0.02;  // grain of this part of the light is not

// `share` above 0: nothing for the picture, but what is known becomes as even as the picture was. For when the next one has more pixels: grain of
// this one would be spots in it.
[shader("compute")] [numthreads(8, 8, 1)]
void colors(uint2 at : SV_DispatchThreadID)
{
    Calms* c = told.c;
    if (any(at >= c.size)) return;
    uint i = at.y * c.size.x + at.x, color = c.color[i];
    float3 light;
    if (color == 0 && told.share > 0.0) return;
    if (color == 0) light = picture_at(at);
    else
    {
        // the half pictures around, as far as they show the same surface in the same light
        float4 own = unpacked(c.one[i]);
        Here h = here(c.view, at, seen(c.near[i]));
        uint2 size = half_size();
        uint2* from = c.other + size.x * size.y * (1 + (told.step & 1));
        int2 middle = int2(at / 2), aside = int2(at & 1) * 2 - 1;
        float samples = unpack_half(c.light[i].y).y, b = bright(own.rgb), whole = 0.01;
        float3 sum = whole * own.rgb;
        for (int n = 0; n < 4; n++)
        {
            int2 off = int2(n & 1, n >> 1), to = middle + off * aside;
            if (any(to < 0) || any(to >= int2(size))) continue;
            uint j = to.y * size.x + to.x;
            Near other = ((Near*)c.other)[j];
            float2 away = float2(2 * to + int2(other.way >> 30 & 1, other.way >> 31) - int2(at));
            float w = (off.x != 0 ? 0.25 : 0.75) * (off.y != 0 ? 0.25 : 0.75) * same(h, other, away);
            if (w <= 0.0) continue;
            float4 l = unpacked(from[j]);
            w *= exp(-abs(bright(l.rgb) - b) / ((3.0 + 20.0 / (samples * samples)) * max(own.a, l.a) + 1.0e-4));
            sum += w * l.rgb;
            whole += w;
        }
        if (told.share > 0.0) { c.light[i] = packed(float4(sum / whole, samples)); return; }
        float3 white = ((color & GLOWS) != 0 ? float3(1.0) : float3((uint3(color) >> uint3(0, 10, 20)) & 1023) / 510.0);
        light = sum / whole * white;
        if (c.samples > 1.0) light = lerp(light, picture_at(at), plain(at, i, h, white, bright(light)));
    }
    pictures[c.flat_][at] = float4(light, 1.0);
}

// So that one very bright pixel doesn't weigh more than all around it.
float3 pressed(float3 c) { return c / (1.0 + bright(c)); }
float3 released(float3 c) { return c / max(1.0 - bright(c), 1.0e-4); }

// An image between its pixels, as sharp as it is: blending four of them again and again would blur what moves.
float3 sharp(uint image, float2 at, float2 size)
{
    float2 middle = floor(at - 0.5) + 0.5, f = at - middle;
    float2 a = f * (-0.5 + f * (1.0 - 0.5 * f)), b = 1.0 + f * f * (-2.5 + 1.5 * f), c = f * (0.5 + f * (2.0 - 1.5 * f)), d = f * f * (-0.5 + 0.5 * f);
    float2 two = b + c, between = (middle + c / two) / size, low = (middle - 1.0) / size, high = (middle + 2.0) / size;
    float4 sum = float4(look(image, float2(between.x, low.y)).rgb, 1.0) * two.x * a.y + float4(look(image, float2(low.x, between.y)).rgb, 1.0) * a.x * two.y
        + float4(look(image, between).rgb, 1.0) * two.x * two.y + float4(look(image, float2(high.x, between.y)).rgb, 1.0) * d.x * two.y
        + float4(look(image, float2(between.x, high.y)).rgb, 1.0) * two.x * d.y;
    return max(sum.rgb / sum.a, 0.0);
}

// One sample a pixel leaves steps along edges and in patterns, other ones in each picture. Together with those before they come to rest.
[shader("compute")] [numthreads(8, 8, 1)]
void settle(uint2 at : SV_DispatchThreadID)
{
    Calms* c = told.c;
    if (any(at >= c.size)) return;
    Near k = c.near[at.y * c.size.x + at.x];
    float3 own = pressed(images[c.flat_][at].rgb), mean = own, squares = own * own;
    float nearest = k.depth > 0.0 ? k.depth : 1.0e30, all_ = 1.0;
    int2 of = int2(at);
    for (int i = 0; i < 9; i++)
    {
        int2 to = int2(at) + int2(i % 3, i / 3) - 1;
        if (i == 4 || any(to < 0) || any(to >= int2(c.size))) continue;
        float3 l = pressed(images[c.flat_][to].rgb);
        mean += l;
        squares += l * l;
        all_ += 1.0;
        // an edge moves as what is in front
        float depth = c.near[to.y * c.size.x + to.x].depth;
        if (depth > 0.0 && depth < nearest) { nearest = depth; of = to; }
    }
    float3 result = own;
    if (c.near_before != nullptr)
    {
        uint n = of.y * c.size.x + of.x;
        bool empty = nearest == 1.0e30;
        Place p = { point_at(c.view, float2(of) + 0.5, empty ? 1.0e6 : nearest), empty ? 0.0 : float3(0.0, 0.0, 1.0), empty ? NONE : c.mark[n] & THINGS };
        float3 place;
        if (before_at(p, place))
        {
            float2 from = (place.xy + float2(int2(at) - of) * float2(c.size_before) / float2(c.size));
            float3 old = pressed(sharp(c.steady_before, from, float2(c.size_before)));
            mean /= all_;
            float3 wide = 1.25 * sqrt(max(squares / all_ - mean * mean, 0.0)) + 1.0e-4;
            // one with fewer pixels would blur this one
            float part = c.changed > 1 ? 0.7 : c.size_before.x * 5 < c.size.x * 4 ? 0.5 : 0.15;
            result = lerp(clamp(old, mean - wide, mean + wide), own, 1.0 - (1.0 - part) / (1.0 + (c.samples - 1.0) / 16.0));
        }
    }
    pictures[c.steady][at] = float4(released(result), 1.0);
}

// The cleaned picture and, more of it with each sample, the plain mean.
[shader("compute")] [numthreads(8, 8, 1)]
void mix(uint2 at : SV_DispatchThreadID)
{
    Calms* c = told.c;
    if (any(at >= c.size)) return;
    pictures[c.into][at] = float4(lerp(images[c.steady][at].rgb, images[c.picture][at].rgb, told.share), 1.0);
}
