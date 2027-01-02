// SPDX-License-Identifier: GPL-3.0-or-later
// Light of groups of lamps, each in a layer of its own, so that how strong a group is and what color it has can change once the picture is
// there (src/groups.rs is the other half). Every path's light still goes into the sums. A layer gets the same whole numbers as they do, so
// what is in no group is the sums less all layers, to the last digit.
//
// Only programs with LAYERS fill them. All lists here have one more entry that can be read: Mesa's driver for no card does that.
module groups;
import paths;

// Light of one group in one pixel, as in a `Sum`. 24 bytes.
public struct Layer { public uint2 all[3]; };

public struct Layers
{
    public uint* of_lamp;        // the group of each, by its place in Subject::lamps: see `NO_GROUP` and `DARK`
    public uint* of_object;      // of what glows
    public Layer** all;          // one for each group
    public uint many;
};

// What a group is packed in: its number in the low 8 bits, and then a bit for each color that its lamps give nothing of in truth. They are
// worked out as if they did, and that light goes into the layer alone.
public static const uint NO_GROUP = 255;
public static const uint DARK = 8;

public uint number_of(uint group) { return group & 255; }
public float3 shines_of(uint group) { return select((uint3(group) >> uint3(DARK, DARK + 1, DARK + 2) & 1) != 0, 0.0, 1.0); }

// How a picture is mixed: what the light in each layer counts, and what it counts in the sums.
public struct Mix { public float3 counts, before; };

public uint64_t whole(uint2 number) { return (uint64_t(number.y) << 32) | number.x; }
float one(uint64_t number) { return float(uint(number >> 32)) * 4096.0 + float(uint(number)) / 1048576.0; }

// The light of all samples of a pixel together, mixed.
public float3 mixed(Pixels* p, Layers* layers, Mix* mix, uint pixel)
{
    uint64_t others[3] = { 0, 0, 0 };
    for (uint k = 0; k < SUMS; k++)
    {
        if (uint64_t(p.sums[k]) == 0) continue;
        for (uint c = 0; c < 3; c++) others[c] += whole(p.sums[k][pixel].all[c]);
    }
    float3 light = 0.0;
    for (uint i = 0; i < layers.many; i++)
        for (uint c = 0; c < 3; c++)
        {
            uint64_t own = whole(layers.all[i][pixel].all[c]);
            if (mix[i].before[c] != 0.0) others[c] -= own;
            light[c] += one(own) * mix[i].counts[c];
        }
    return light + float3(one(others[0]), one(others[1]), one(others[2]));
}

void sizes() { static_assert(sizeof(Layer) == 24, "a layer changed its size"); }
