// SPDX-License-Identifier: GPL-3.0-or-later
// What paint lies on a surface, read as crates/geometry (coat.rs) has it: the words are described there.
module coat;

static const uint TILES = 1u << 31;
static const uint CELLS = 8;
static const uint SIDE = CELLS + 1;
static const uint MASKS = (SIDE * SIDE * SIDE + 15) / 16;

// Halves a corner has for these channels.
uint halves_of(uint has, uint wide)
{
    return 2 * countbits(has) + 2 * countbits(has & wide);
}

// Slang's own way asks for whole programs in 16 bits, which not every card has.
float2 numbers_of(uint halves)
{
    return spirv_asm { OpExtInst $$float2 result glsl450 UnpackHalf2x16 $halves };
}

// What lies of a channel at a place that faces this way: its numbers, and last how much of it.
public float4 coat_at(uint* words, uint channel, float3 at, float3 out_)
{
    float3 inside = (at - asfloat(uint3(words[0], words[1], words[2]))) / asfloat(words[3]);
    if (!(all(inside >= 0.0) && all(inside <= 1.0)))
        return 0.0;
    uint wide = words[4];
    uint node = words[5];
    // no number of a shape has more digits than this
    for (uint i = 0; i < 32 && node != 0 && (node & TILES) == 0; i++)
    {
        inside *= 2.0;
        bool3 upper = inside >= 1.0;
        inside -= select(upper, float3(1.0), float3(0.0));
        node = words[node + (upper.x ? 1 : 0) + (upper.y ? 2 : 0) + (upper.z ? 4 : 0)];
    }
    if ((node & TILES) == 0)
        return 0.0;
    uint tiles = node & ~TILES;

    // the side it faces the most, or the next where nothing lies on that one
    float3 facing = abs(out_);
    uint first = facing.x >= facing.y && facing.x >= facing.z ? 0 : facing.y >= facing.z ? 1 : 2;
    uint a = (first + 1) % 3, b = (first + 2) % 3;
    uint3 order = facing[a] >= facing[b] ? uint3(first, a, b) : uint3(first, b, a);
    uint tile = 0;
    for (uint i = 0; i < 3 && tile == 0; i++)
    {
        float x = out_[order[i]];
        if (x != 0.0)
            tile = words[tiles + 2 * order[i] + (x > 0.0 ? 0 : 1)];
    }
    uint has = tile == 0 ? 0 : words[tile];
    uint bit = 1u << channel;
    if ((has & bit) == 0)
        return 0.0;

    uint each = halves_of(has, wide);
    uint from = halves_of(has & (bit - 1), wide);
    uint many = (wide & bit) != 0 ? 3 : 1;
    float3 cells = inside * float(CELLS);
    uint3 low = min(uint3(cells), CELLS - 1);
    float3 t = cells - float3(low);
    float4 sum = 0.0;
    for (uint i = 0; i < 8; i++)
    {
        uint3 on = uint3(i & 1, i >> 1 & 1, i >> 2);
        uint3 c = low + on;
        uint corner = (c.z * SIDE + c.y) * SIDE + c.x;
        uint mask = words[tiles + 6 + corner / 16];
        uint place = corner % 16;
        if ((mask >> place & 1) == 0)
            continue; // off the surface
        uint half_ = ((mask >> 16) + countbits(mask & ((1u << place) - 1))) * each + from;
        float3 shares = select(on == 1, t, 1.0 - t);
        float share = shares.x * shares.y * shares.z;
        for (uint k = 0; k <= many; k++)
        {
            float2 pair = numbers_of(words[tile + 1 + (half_ + k) / 2]);
            sum[k == many ? 3 : k] += share * pair[(half_ + k) % 2];
        }
    }
    if (sum.w > 0.0)
        sum.xyz /= sum.w;
    return sum;
}
