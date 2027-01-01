// SPDX-License-Identifier: GPL-3.0-or-later
// The chance that paint goes by, as crates/geometry (grain.rs) has it: smooth grain, spots and drips.
module grain;

static const float TAU = 6.28318531;

// 0 up to 1, always the same for the same whole numbers.
float chance_of(int3 p, uint seed)
{
    uint h = uint(p.x) * 0x8da6b343u ^ uint(p.y) * 0xd8163841u ^ uint(p.z) * 0xcb1ab31fu ^ seed * 0x9e3779b1u;
    h ^= h >> 15;
    h *= 0x2c1b3c6du;
    h ^= h >> 12;
    h *= 0x297a2d39u;
    h ^= h >> 15;
    return float(h & 0xffffffu) / 16777216.0;
}

int3 cell_of(float3 p) { return int3(clamp(floor(p), -2.0e9, 2.0e9)); }

public float grain(float3 p, uint seed)
{
    int3 low = cell_of(p);
    float3 f = p - floor(p), part = f * f * (3.0 - 2.0 * f);
    float sum = 0.0;
    for (int corner = 0; corner < 8; corner++)
    {
        int3 up = { (corner >> 2) & 1, (corner >> 1) & 1, corner & 1 };
        float3 much = select(up == 1, part, 1.0 - part);
        sum += much.x * much.y * much.z * chance_of(low + up, seed);
    }
    return sum;
}

// `gives`: how far the middle of the nearest is, how far the next is behind that, or a chance of its own.
public float spots(float3 p, float random, uint seed, uint gives)
{
    int3 cell = cell_of(p), of = cell;
    float near = 9.0, next = 9.0;
    for (int i = 0; i < 27; i++)
    {
        int3 q = cell + int3(i / 9, (i / 3) % 3, i % 3) - 1;
        float3 off = { chance_of(q, seed), chance_of(q, seed + 7), chance_of(q, seed + 14) };
        float d = length(float3(q) + 0.5 + random * (off - 0.5) - p);
        if (d < near) { next = near; near = d; of = q; }
        else next = min(next, d);
    }
    return gives == 0 ? saturate(near) : gives == 1 ? saturate(next - near) : chance_of(of, seed + 91);
}

// `runs`: how many there are, how far they sway, length and width. `p` is across, across and down, `wall` which way it faces.
public float drips(float3 p, float2 wall, float4 runs, bool from_edges, uint seed)
{
    float amount = runs.x, wander = runs.y, long_ = runs.z, wide = runs.w;
    wall /= max(length(wall), 1.0e-9);
    float cell = 3.0 * wide, pitch = 1.6 * long_, down = p.z, most = 0.0;
    int2 first = cell_of(float3(p.xy / cell, 0.0)).xy;
    for (int i = 0; i < 9; i++)
    {
        int3 k = int3(first + int2(i / 3, i % 3) - 1, 0);
        float s = down / pitch + (from_edges ? 0.0 : chance_of(k, seed + 34)), run = floor(s);
        int3 one = int3(k.xy, cell_of(float3(run)).x);
        if (chance_of(one, seed + 101) >= amount || (from_edges && run > 0.0)) continue;
        float reaches = long_ * (0.35 + 0.65 * chance_of(one, seed + 118));
        float x = (s - run) * pitch / reaches; // 0 where it starts, 1 where it ends
        float2 own = { chance_of(k, seed), chance_of(k, seed + 17) };
        float2 sway = { sin(down / (6.0 * wide) + TAU * chance_of(k, seed + 51)), cos(down / (7.3 * wide) + TAU * chance_of(k, seed + 34)) };
        float2 off = p.xy - ((float2(k.xy) + 0.2 + 0.6 * own) * cell + wander * wide * sway);
        // a line well in front of the wall or behind it isn't on it
        float away = abs(dot(off, wall)) / cell, side = off.y * wall.x - off.x * wall.y, along = saturate(x);
        float half_ = 0.5 * wide * (0.6 + 0.8 * chance_of(one, seed + 135)) * (1.0 - 0.45 * along), past = max(x - 1.0, 0.0) * reaches;
        float edge = (half_ - length(float2(side, past))) / (0.35 * wide) + 0.5;
        most = max(most, saturate(3.0 - 4.0 * away) * saturate(edge) * (1.0 - 0.6 * along));
    }
    return most;
}
