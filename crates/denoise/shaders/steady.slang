// SPDX-License-Identifier: GPL-3.0-or-later
// One picture of an animation from itself and those beside it, each without its grain already: src/steady.rs.
import table;
import grainy;

struct Other
{
    Cleaned* all;
    float2* places;              // for each pixel of ours, where this one shows the same place
    uint2 size;
};
struct Steadies
{
    Cleaned* own;
    float4* sums;                // light times how much it counts, and that
    float* into;                 // three numbers for each pixel
    Other before, after;         // as many frames away, one of them or both
    uint2 size;
    uint2 rows;
    uint how;
};
[[vk::push_constant]] Steadies steadies;

static const uint FIRST = 1;     // nothing is in the sums yet
static const uint RAW = 2;       // the picture still has its grain

// Light that is off by less than this part of what grain could do counts whole, and by more than twice that not at all: there a shadow went
// by, or a mirror shows something else.
static const float ALONE = 0.5;
// One before and one after together may differ from each other by more: where light comes or goes evenly, their mean is just ours.
static const float MEAN = 0.5, APART = 1.5;
// Of white light, so that what is black can be divided by.
static const float LEAST = 0.02;

float3 color_of(Cleaned c) { return max(float3(unpack_half(c.loose_red).y, unpack_half(c.green_blue)), 0.0) + LEAST; }

// The light that another picture has for our pixel `i`, which is of this color.
bool finds(Other o, uint i, float3 color, out float3 light)
{
    light = 0.0;
    if (uint64_t(o.all) == 0) return false;
    float2 to = o.places[i] - 0.5;
    if (to.x < -1.0) return false;
    // The light that falls on a surface changes little from pixel to pixel, and its color much: only the first is taken from there.
    int2 corner = int2(floor(to)), last = int2(o.size) - 1;
    float2 part = to - floor(to);
    for (uint k = 0; k < 4; k++)
    {
        int2 by = clamp(corner + int2(k & 1, k >> 1), 0, last);
        Cleaned c = o.all[by.y * o.size.x + by.x];
        float2 share = lerp(1.0 - part, part, float2(k & 1, k >> 1));
        light += share.x * share.y * c.light * clamp(color / color_of(c), 0.25, 4.0);
    }
    return true;
}

// From 1 to 0 as light gets farther from our own than `most`.
float fits(float3 light, float3 own, float most)
{
    float3 off = abs(light - own);
    return saturate(2.0 - max(off.r, max(off.g, off.b)) / most);
}

// Adds what other pictures have.
[shader("compute")] [numthreads(8, 8, 1)]
void borrow(uint2 at : SV_DispatchThreadID)
{
    Steadies s = steadies;
    at.y += s.rows.x;
    if (any(at >= s.size) || at.y >= s.rows.x + s.rows.y) return;
    uint i = at.y * s.size.x + at.x;
    bool raw = (s.how & RAW) != 0;
    Cleaned own = s.own[i];
    float loose = unpack_half(own.loose_red).x;
    float4 sum = (s.how & FIRST) != 0 ? 0.0 : s.sums[i];
    if (raw || loose > 0.0)
    {
        float3 color = color_of(own), a, b;
        bool has_a = finds(s.before, i, color, a), has_b = finds(s.after, i, color, b);
        float both = has_a && has_b ? raw ? 1.0 : fits(0.5 * (a + b), own.light, MEAN * loose) * fits(a, b, APART * loose) : 0.0;
        sum += float4(a + b, 2.0) * both;
        if (has_a) sum += float4(a, 1.0) * (1.0 - both) * (raw ? 1.0 : fits(a, own.light, ALONE * loose));
        if (has_b) sum += float4(b, 1.0) * (1.0 - both) * (raw ? 1.0 : fits(b, own.light, ALONE * loose));
    }
    s.sums[i] = sum;
}

[shader("compute")] [numthreads(8, 8, 1)]
void settle(uint2 at : SV_DispatchThreadID)
{
    Steadies s = steadies;
    at.y += s.rows.x;
    if (any(at >= s.size) || at.y >= s.rows.x + s.rows.y) return;
    uint i = at.y * s.size.x + at.x;
    float4 sum = s.sums[i];
    float3 light = s.own[i].light;
    // its own counts once too, but for one with grain
    if (sum.w > 0.0) light = (s.how & RAW) != 0 ? sum.rgb / sum.w : (light + sum.rgb) / (1.0 + sum.w);
    for (uint k = 0; k < 3; k++) s.into[3 * i + k] = light[k];
}
