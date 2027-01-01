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

// What is kept of each pixel for the next picture. 28 bytes.
struct Kept
{
    uint2 light;                 // halves: the light without the color, and how many samples it is the mean of
    uint facing;
    float depth;                 // of the surface at the pixel's middle; as `Given` counts it
    uint thing;
    float mirror;                // from 0 to 1, how much a surface shows as in a mirror. 2 more: it glows, and its color says nothing
    float square;                // the root of the mean square of how bright the samples were
};

struct Calms
{
    View view, was;              // of this picture, and of the one before, each counted from a point of its own
    Moved moved;
    Given* given;
    Kept* now; Kept* before;     // 0 without one
    uint2* one; uint2* other;    // halves: light without the color, and how far it may be off
    uint2 size, size_before;
    uint picture;                // what the samples gave
    uint flat_;                  // the cleaned picture, with the steps along its edges
    uint steady, steady_before;  // the same without them
    uint into;
    float most;                  // samples that what is known counts for at most
    uint changed;                // 1: something else than the eye did, 2: the light did
    uint samples;
};

struct Told { Calms* c; uint step; float share; };
[[vk::push_constant]] Told told;

float bright(float3 c) { return dot(c, float3(0.212671, 0.715160, 0.072169)); }

float4 unpacked(uint2 v) { return float4(unpack_half(v.x), unpack_half(v.y)); }
uint2 packed(float4 v) { return { pack_half(v.xy), pack_half(v.zw) }; }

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

Here here(View v, uint2 at, Kept k)
{
    Here h;
    h.up = unpack_way16(k.facing);
    h.mirror = k.mirror;
    h.even_ = even(v, k.depth);
    float2 middle = float2(at) + 0.5;
    float3 p = point_at(v, middle, k.depth);
    h.slope = float2(even(v, on_plane(v, middle + float2(1.0, 0.0), p, h.up, k.depth)),
        even(v, on_plane(v, middle + float2(0.0, 1.0), p, h.up, k.depth))) - h.even_;
    return h;
}

float even_of(Kept k) { return even(told.c.view, k.depth); }

// From 0 to 1. `off`: how many pixels away the other one is.
float same(Here h, Kept k, float2 off)
{
    if (k.thing == NONE || abs(k.mirror - h.mirror) > 0.3) return 0.0;
    float away = abs(even_of(k) - h.even_ - dot(h.slope, off));
    float may = 0.01 * abs(h.even_) + 0.3 * dot(abs(h.slope), abs(off));
    if (away > may) return 0.0;
    float turned = saturate(dot(h.up, unpack_way16(k.facing)));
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
    Kept k = {};
    k.thing = g.thing;
    c.one[i] = 0;
    if (g.thing != NONE)
    {
        bool glows;
        float3 light = picture_at(at), color = color_of(g, light, glows), shine = float3((uint3(g.shine) >> uint3(0, 8, 16)) & 255) / 255.0;
        float rough = float(g.rough_shift & 255) / 255.0;
        k.mirror = glows ? 2.0 : saturate(bright(shine) / max(bright(color), LEAST)) * saturate((0.5 - rough) / 0.4);
        k.facing = g.facing;
        float2 place = float2(at) + float2((g.rough_shift >> 16) & 255, g.rough_shift >> 24) / 255.0;
        float3 up = unpack_way16(g.facing), p = point_at(c.view, place, g.depth);
        k.depth = on_plane(c.view, float2(at) + 0.5, p, up, g.depth);
        c.one[i] = packed(float4(without(light, color), 0.0));
    }
    c.now[i] = k;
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
float4 known(Place p, float mirror, out float square)
{
    Calms* c = told.c;
    square = 0.0;
    float3 place;
    if (c.before == nullptr || !before_at(p, place)) return 0.0;
    float off = 0.01 * place.z + 0.5 * c.was.grows * (c.was.kind == FLAT ? 1.0 : place.z);
    int2 low = int2(floor(place.xy - 0.5));
    float2 part = place.xy - 0.5 - float2(low);
    float4 sum = 0.0;
    float all_ = 0.0;
    for (int i = 0; i < 4; i++)
    {
        int2 at = low + int2(i & 1, i >> 1);
        if (any(at < 0) || any(at >= int2(c.size_before))) continue;
        Kept k = c.before[at.y * int(c.size_before.x) + at.x];
        if (k.thing != p.thing || abs(k.mirror - mirror) > 0.3 || dot(unpack_way16(k.facing), p.up) < 0.8) continue;
        float3 q = point_at(c.was, float2(at) + 0.5, k.depth);
        if (abs(dot(q - p.at, p.up)) > off) continue;
        float4 light = unpacked(k.light);
        if (!(light.a > 0.0)) continue;
        float w = ((i & 1) != 0 ? part.x : 1.0 - part.x) * ((i >> 1) != 0 ? part.y : 1.0 - part.y) + 1.0e-4;
        sum += w * light;
        square += w * k.square * k.square;
        all_ += w;
    }
    if (all_ < 0.01) return 0.0;
    square /= all_;
    return sum / all_;
}

// Adds the sample of each pixel to what the pictures before knew of the same place.
[shader("compute")] [numthreads(8, 8, 1)]
void reuse(uint2 at : SV_DispatchThreadID)
{
    Calms* c = told.c;
    if (any(at >= c.size)) return;
    uint i = at.y * c.size.x + at.x;
    Kept k = c.now[i];
    if (k.thing == NONE) { c.other[i] = 0; return; }
    Here h = here(c.view, at, k);
    float3 light = unpacked(c.one[i]).rgb;
    // what the pixels around say, without this one
    float3 mean = 0.0;
    float squares = 0.0, all_ = 0.0;
    for (int y = -2; y <= 2; y++)
        for (int x = -2; x <= 2; x++)
        {
            int2 to = int2(at) + int2(x, y);
            if ((x == 0 && y == 0) || any(to < 0) || any(to >= int2(c.size))) continue;
            uint n = to.y * c.size.x + to.x;
            float w = same(h, c.now[n], float2(x, y));
            if (w <= 0.0) continue;
            float3 l = unpacked(c.one[n]).rgb;
            float b = bright(l);
            mean += w * l;
            squares += w * b * b;
            all_ += w;
        }
    mean = all_ > 0.0 ? mean / all_ : light;
    float around = bright(mean), own = bright(light), middle_ = (around * all_ + own) / (all_ + 1.0);
    float spread_ = all_ > 1.0 ? sqrt(max((squares + own * own) / (all_ + 1.0) - middle_ * middle_, 0.0)) : own;
    float square;
    float4 old = known({ point_at(c.view, float2(at) + 0.5, k.depth), h.up, k.thing }, k.mirror, square);
    // one path that found a tiny bright thing would be a spot in many pictures
    float b = bright(light), most = 12.0 * max(around, bright(old.rgb)) + 1.0e-3;
    if (all_ > 4.0 && b > most) { light *= most / b; b = most; }
    if (old.a > 0.0 && c.changed != 0)
    {
        // light may be another one now: what is known stays near what the samples around say
        bool other = c.changed > 1;
        float wide = other ? 2.0 * spread_ / sqrt(all_ + 1.0) : spread_;
        float was = bright(old.rgb), to = clamp(was, around - wide, around + wide);
        if (all_ > (other ? 1.0 : 8.0) && (other || to != was))
        {
            // another lamp has another color, too
            old.rgb = was > 1.0e-6 && !other ? old.rgb * (to / was) : mean * (to / max(around, 1.0e-6));
            square = square * (to * to) / max(was * was, 1.0e-12);
            old.a = min(old.a, other ? 1.0 : 2.0);
        }
        else if (other) old.a = 0.0;
    }
    float mirrors = k.mirror >= 2.0 ? 0.0 : k.mirror;
    float many = min(old.a, lerp(c.most, 1.0, mirrors)), part = 1.0 / (many + 1.0);
    light = lerp(old.rgb, light, part);
    square = lerp(square, b * b, part);
    many += 1.0;
    float middle = bright(light), off = max(square - middle * middle, 0.0);
    off = many < 4.0 ? max(off, spread_ * spread_) : off * many / (many - 1.0);
    c.now[i].light = packed(float4(light, many));
    c.now[i].square = sqrt(square);
    c.other[i] = packed(float4(light, sqrt(off / many)));
}

// The pixels around. ------------------------------------------------------------------------------------------------------------------------

static const float AT[3] = { 0.5, 0.25, 0.0 };

// A mean over the same surface, each time from twice as far. What differs by more than the grain explains stays apart.
[shader("compute")] [numthreads(8, 8, 1)]
void spread(uint2 at : SV_DispatchThreadID)
{
    Calms* c = told.c;
    if (any(at >= c.size)) return;
    uint i = at.y * c.size.x + at.x;
    uint2* from = (told.step & 1) != 0 ? c.one : c.other;
    uint2* into = (told.step & 1) != 0 ? c.other : c.one;
    Kept k = c.now[i];
    if (k.thing == NONE) { into[i] = 0; return; }
    Here h = here(c.view, at, k);
    int apart = 1 << told.step;
    float4 own = unpacked(from[i]);
    if (k.mirror < 2.0 && k.mirror > 0.5 && told.step > 1) { into[i] = from[i]; return; }
    // how far off it may be is a guess itself, and steadier as a mean
    float off = 0.0, all_ = 0.0;
    for (int y = -1; y <= 1; y++)
        for (int x = -1; x <= 1; x++)
        {
            int2 to = clamp(int2(at) + int2(x, y), int2(0), int2(c.size) - 1);
            float v = unpack_half(from[to.y * c.size.x + to.x].y).y, w = AT[abs(x)] * AT[abs(y)];
            off += w * v * v;
            all_ += w;
        }
    // of few samples nobody can tell light from grain yet
    float samples = unpacked(k.light).a, may = (3.0 + 20.0 / (samples * samples)) * sqrt(off / all_) + 1.0e-4, b = bright(own.rgb);
    float whole = AT[0] * AT[0], errors = whole * whole * own.a * own.a;
    float3 sum = whole * own.rgb;
    for (int y = -1; y <= 1; y++)
        for (int x = -1; x <= 1; x++)
        {
            int2 to = int2(at) + int2(x, y) * apart;
            if ((x == 0 && y == 0) || any(to < 0) || any(to >= int2(c.size))) continue;
            uint n = to.y * c.size.x + to.x;
            float w = AT[abs(x)] * AT[abs(y)] * same(h, c.now[n], float2(x, y) * apart);
            if (w <= 0.0) continue;
            float4 l = unpacked(from[n]);
            w *= exp(-abs(bright(l.rgb) - b) / may);
            sum += w * l.rgb;
            errors += w * w * l.a * l.a;
            whole += w;
        }
    sum /= whole;
    into[i] = packed(float4(sum, sqrt(errors) / whole));
    // the next picture goes on from here: so what is known spreads as well
    if (told.step == 0) c.now[i].light = packed(float4(sum, unpacked(k.light).a));
}

// Back to a picture. ------------------------------------------------------------------------------------------------------------------------

[shader("compute")] [numthreads(8, 8, 1)]
void colors(uint2 at : SV_DispatchThreadID)
{
    Calms* c = told.c;
    if (any(at >= c.size)) return;
    uint i = at.y * c.size.x + at.x;
    Given g = c.given[i];
    float3 light = picture_at(at);
    if (g.thing != NONE)
    {
        bool glows;
        float3 color = color_of(g, light, glows);
        light = unpacked(((told.step & 1) != 0 ? c.one : c.other)[i]).rgb * color;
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
    Kept k = c.now[at.y * c.size.x + at.x];
    float3 own = pressed(images[c.flat_][at].rgb), mean = own, squares = own * own;
    float nearest = k.thing == NONE ? 1.0e30 : k.depth, all_ = 1.0;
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
        Kept n = c.now[to.y * c.size.x + to.x];
        if (n.thing != NONE && n.depth < nearest) { nearest = n.depth; of = to; }
    }
    float3 result = own;
    if (c.before != nullptr)
    {
        Kept n = c.now[of.y * c.size.x + of.x];
        bool empty = n.thing == NONE;
        Place p = { point_at(c.view, float2(of) + 0.5, empty ? 1.0e6 : n.depth), empty ? 0.0 : unpack_way16(n.facing), n.thing };
        float3 place;
        if (before_at(p, place))
        {
            float2 from = (place.xy + float2(int2(at) - of) * float2(c.size_before) / float2(c.size));
            float3 old = pressed(sharp(c.steady_before, from, float2(c.size_before)));
            mean /= all_;
            float3 wide = 1.25 * sqrt(max(squares / all_ - mean * mean, 0.0)) + 1.0e-4;
            result = lerp(clamp(old, mean - wide, mean + wide), own, c.changed > 1 ? 0.7 : 0.15);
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

// What many samples of a picture at rest say is what the next one knows. Where the color changes within a pixel nobody can tell the light from
// it, and what was there stays.
[shader("compute")] [numthreads(8, 8, 1)]
void keep(uint2 at : SV_DispatchThreadID)
{
    Calms* c = told.c;
    if (any(at >= c.size)) return;
    uint i = at.y * c.size.x + at.x;
    pictures[c.steady][at] = float4(picture_at(at), 1.0);
    Given g = c.given[i];
    Kept k = c.now[i];
    if (g.thing == NONE || k.thing != g.thing) return;
    float3 light = picture_at(at);
    bool glows;
    float3 color = color_of(g, light, glows);
    if (glows != (k.mirror >= 2.0)) return;
    Here h = here(c.view, at, k);
    for (int n = 0; n < 9; n++)
    {
        int2 to = clamp(int2(at) + int2(n % 3, n / 3) - 1, int2(0), int2(c.size) - 1);
        uint by = to.y * c.size.x + to.x;
        bool other;
        float3 beside = color_of(c.given[by], 0.0, other);
        if (same(h, c.now[by], float2(to - int2(at))) < 0.1 || (!glows && any(abs(beside - color) > 0.1 * color + 0.01))) return;
    }
    float3 alone = without(light, color);
    float was = bright(unpacked(k.light).rgb), now = bright(alone), many = float(c.samples);
    c.now[i].light = packed(float4(alone, many));
    // how much the samples differ among each other is known from before
    c.now[i].square = sqrt(max(k.square * k.square - was * was, 0.0) + now * now);
}
