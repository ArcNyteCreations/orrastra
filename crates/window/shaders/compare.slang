// SPDX-License-Identifier: GPL-3.0-or-later
// One finished picture or two as a render window shows them: zoomed, moved, and with what differs.
import table;

static const uint NONE = 0xffffffff;
static const float3 GROUND = 0.05;

// A picture as it looks on the screen. It is a part of a whole one: from `begin` on, `size` pixels.
struct Sheet { uint image; uint2 size; int2 begin; float scale; }; // pixels of its whole for each of the first one's

struct Compares
{
    Sheet a, b;
    uint into;
    uint how;        // 0 the first, 1 wiped at a line, 2 beside each other, 3 what differs
    uint2 size;
    float2 at;       // where the first's whole begins, in pixels of the screen
    float2 zoom;     // pixels of the screen for each of its own
    float3 line;     // the second is where dot(line.xy, p) > line.z
    uint channel;    // 0 all colors, 1 red, 2 green, 3 blue
    float gain;      // of what differs
};
struct Told { Compares* all; };
[[vk::push_constant]] Told told;

// `p` in pixels of the first one's whole. The fourth is 0 where there is nothing.
float4 seen(Sheet s, float2 p, float2 zoom)
{
    if (s.image == NONE) return 0.0;
    float2 at = p * s.scale - float2(s.begin), each = s.scale / zoom;
    if (any(at < 0.0) || any(at >= float2(s.size))) return 0.0;
    float fine = max(each.x, each.y);
    // a pixel that covers less than one of the picture shows that one as it is
    if (fine <= 0.51) return float4(look(s.image, (floor(at) + 0.5) / float2(s.size), EXACT).rgb, 1.0);
    // one that covers many shows the mean of all, each look taking four
    int2 many = clamp(int2(ceil(each * 0.5 - 0.01)), 1, 16);
    float3 all = 0.0;
    for (int y = 0; y < many.y; y++)
        for (int x = 0; x < many.x; x++)
        {
            float2 off = ((float2(x, y) + 0.5) / float2(many) - 0.5) * each;
            all += look(s.image, (at + off) / float2(s.size)).rgb;
        }
    return float4(all / float(many.x * many.y), 1.0);
}

[shader("compute")] [numthreads(8, 8, 1)]
void compare(uint2 at : SV_DispatchThreadID)
{
    Compares c = *told.all;
    if (any(at >= c.size)) return;
    float2 screen = float2(at) + 0.5;
    bool second = false;
    if (c.how == 1) second = dot(c.line.xy, screen) > c.line.z;
    if (c.how == 2 && at.x >= c.size.x / 2) { second = true; screen.x -= float(c.size.x / 2); }
    float2 p = (screen - c.at) / c.zoom;
    float4 color;
    if (c.how == 3)
    {
        float4 a = seen(c.a, p, c.zoom), b = seen(c.b, p, c.zoom);
        color = float4(saturate(abs(a.rgb - b.rgb) * c.gain), min(a.a, b.a));
    }
    else color = seen(second ? c.b : c.a, p, c.zoom);
    if (color.a == 0.0) color.rgb = GROUND;
    else if (c.channel > 0) color.rgb = color[c.channel - 1];
    pictures[c.into][at] = float4(color.rgb, 1.0);
}
