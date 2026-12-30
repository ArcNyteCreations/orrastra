// SPDX-License-Identifier: GPL-3.0-or-later
import table;

struct Box {
    int2 at;
    int2 size;
    float3 color;
};

struct Told {
    Box* boxes;
    float2 whole;
    uint image;
    uint64_t* sum;
};
[[vk::push_constant]] Told told;

struct Corner {
    float4 at : SV_Position;
    nointerpolation float3 color;
};

[shader("vertex")]
Corner corner(uint corner : SV_VertexID, uint which : SV_InstanceID) {
    static const float2 square[6] = { { 0, 0 }, { 1, 0 }, { 0, 1 }, { 0, 1 }, { 1, 0 }, { 1, 1 } };
    Box b = told.boxes[which];
    float2 at = (b.at + square[corner] * b.size) / told.whole * 2 - 1;
    return { float4(at, 0.5, 1), b.color };
}

[shader("fragment")]
float4 color(Corner c) : SV_Target { return float4(c.color, 1); }

/// Turns red into blue, and counts the pixels it saw.
[shader("compute")]
[numthreads(8, 8, 1)]
void swap(uint3 at : SV_DispatchThreadID) {
    if (any(at.xy >= uint2(told.whole)))
        return;
    pictures[told.image][at.xy] = look(told.image, (at.xy + 0.5) / told.whole, EXACT).bgra;
    InterlockedAdd(*(uint*)told.sum, 1);
}
