// SPDX-License-Identifier: GPL-3.0-or-later
// From light to what a screen shows, pixel by pixel. `Colors::of` in crates/color is the same in Rust, step for step: a test compares them.
import table;

static const uint SIDE = 65;
static const float DARK = 0.002, MOST = 256.0;
static const uint ZONES = 11;

struct Entry { float3 color; };

struct Colors
{
    float4 red, green, blue;     // exposure and white balance
    Entry* table;
    float4* zones;               // false colors, and from how many stops on
    uint how;                    // 0 the numbers themselves, 1 the plain curve, 2 the table
    uint p3;
    float most;                  // that the screen takes, as it takes it
    float power;
    float dither;
    uint check;                  // 1 false colors, 2 clipping
};

struct Shows { Colors* colors; uint from, into; uint2 size; };
[[vk::push_constant]] Shows shows;

float3 encoded(float3 c) { return select(c <= 0.0031308, 12.92 * c, 1.055 * pow(max(c, 1.0e-9), 1.0 / 2.4) - 0.055); }
float3 decoded(float3 c) { return select(c <= 0.04045, c / 12.92, pow((max(c, 0.0) + 0.055) / 1.055, 2.4)); }

float3 shown(float3 c)
{
    float most = max(c.r, max(c.g, c.b)), least = min(c.r, min(c.g, c.b));
    if (most <= 0.0) return 0.0;
    float part = least < 0.0 ? most / (most - least) : 1.0, scale = most > MOST ? MOST / most : 1.0;
    return max((most - (most - c) * part) * scale, 0.0);
}

float3 from_table(Entry* table, float3 light)
{
    static const uint STEPS[3] = { 1, SIDE, SIDE * SIDE };
    float3 place = log2(1.0 + light / DARK) * (float(SIDE - 1) / log2(1.0 + MOST / DARK));
    uint3 cell = min(uint3(place), SIDE - 2);
    float3 part = saturate(place - float3(cell));
    // the channel that is furthest in its cell goes first
    uint3 order = uint3(0, 1, 2);
    if (part[order.y] > part[order.x]) order = order.yxz;
    if (part[order.z] > part[order.y]) order = order.xzy;
    if (part[order.y] > part[order.x]) order = order.yxz;
    uint at = cell.x + SIDE * (cell.y + SIDE * cell.z);
    float3 last = table[at].color, color = last;
    for (uint i = 0; i < 3; i++)
    {
        at += STEPS[order[i]];
        float3 next = table[at].color;
        color += part[order[i]] * (next - last);
        last = next;
    }
    return color;
}

uint mixed(uint v)
{
    uint s = v * 747796405u + 2891336453u, w = ((s >> ((s >> 28) + 4)) ^ s) * 277803737u;
    return (w >> 22) ^ w;
}

// The nearest of 256 steps after a grain as fine as one of them, which lies still.
float3 grained(float3 color, float strong, uint2 at)
{
    float3 step = saturate(color) * 255.0, fine, even;
    for (uint k = 0; k < 3; k++)
    {
        uint two = mixed(at.x + mixed(at.y + mixed(k)));
        fine[k] = (float(two & 0xffff) - float(two >> 16)) / 65536.0;
        even[k] = (float(two & 0xffff) + 0.5) / 65536.0 - 0.5; // beside pure black and white
    }
    float3 grain = select(min(step, 255.0 - step) < 1.0, even * min(strong, 1.0), fine * strong);
    return clamp(floor(step + grain + 0.5), 0.0, 255.0) / 255.0;
}

float3 false_color(Colors* c, float3 light)
{
    float stops = log2(max(dot(light, float3(0.212639, 0.7151687, 0.07219232)), 0.0) / 0.18);
    float3 color = c.zones[0].rgb;
    for (uint i = 1; i < ZONES; i++) if (stops >= c.zones[i].w) color = c.zones[i].rgb;
    return color;
}

float3 seen(Colors* c, float3 light)
{
    float3 color = c.how == 0 ? light : c.how == 1 ? encoded(shown(light)) : from_table(c.table, shown(light));
    color = pow(max(color, 0.0), c.power);
    if (c.p3 != 0)
    {
        float3 l = decoded(color);
        color = encoded(float3(dot(l, float3(0.82246197, 0.17753804, 0.0)), dot(l, float3(0.0331942, 0.9668058, 0.0)),
            dot(l, float3(0.01708263, 0.07239744, 0.9105199))));
    }
    return clamp(color, 0.0, c.most);
}

[shader("compute")] [numthreads(8, 8, 1)]
void screen(uint2 at : SV_DispatchThreadID)
{
    if (any(at >= shows.size)) return;
    Colors* c = shows.colors;
    float3 light = clamp(images[shows.from][at].rgb, -1.0e6, 1.0e6); // no 0 times endless further on
    light = float3(dot(c.red.rgb, light), dot(c.green.rgb, light), dot(c.blue.rgb, light));
    float3 color;
    float strong = c.dither, most = max(light.r, max(light.g, light.b));
    if (c.check == 1) { color = false_color(c, light); strong = 0.0; }
    else color = seen(c, light);
    if (c.check == 2)
    {
        strong = 0.0;
        if ((at.x + at.y) / 4 % 2 == 0) color = most > 1.0 ? float3(1, 0, 0) : most < 0.00015 ? float3(0, 0.2, 1) : color;
    }
    // a screen that goes on past white gets more than 8 bits and needs no grain
    if (c.most <= 1.0) color = grained(color, strong, at);
    pictures[shows.into][at] = float4(color, 1.0);
}

struct Lays { uint from, into; uint2 size; };
[[vk::push_constant]] Lays lays;

// One image over all of another, larger or smaller, or gray.
[shader("compute")] [numthreads(8, 8, 1)]
void lay(uint2 at : SV_DispatchThreadID)
{
    if (any(at >= lays.size)) return;
    float3 c = lays.from == 0xffffffff ? 0.05 : look(lays.from, (float2(at) + 0.5) / float2(lays.size)).rgb;
    pictures[lays.into][at] = float4(c, 1.0);
}
