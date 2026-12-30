// SPDX-License-Identifier: GPL-3.0-or-later
// What every program on the card can reach (src/table.rs is the other half). Buffers are not here: a program is told
// their addresses and uses them as pointers.

[[vk::binding(0, 0)]] public Texture2D<float4> images[];
[[vk::binding(1, 0)]] public SamplerState samplers[3];
[[vk::binding(2, 0)]] public RWTexture2D<float4> pictures[]; // the same images, to write from a compute program

public static const uint SMOOTH = 0;  // blends neighbors, stops at the edge
public static const uint EXACT = 1;   // one pixel as it is, stops at the edge
public static const uint AGAIN = 2;   // blends neighbors, starts again at the edge

public float4 look(uint image, float2 at, uint how = SMOOTH) {
    return images[NonUniformResourceIndex(image)].SampleLevel(samplers[how], at, 0);
}
