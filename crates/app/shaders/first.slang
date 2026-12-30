// SPDX-License-Identifier: GPL-3.0-or-later
// An amber box in the middle, a quarter of the window's shorter side: proof that the card draws and follows the window.

[[vk::push_constant]] float2 whole;

[shader("vertex")]
float4 corner(uint corner : SV_VertexID) : SV_Position {
    static const float2 square[6] = { { -1, -1 }, { 1, -1 }, { -1, 1 }, { -1, 1 }, { 1, -1 }, { 1, 1 } };
    return float4(square[corner] * min(whole.x, whole.y) / whole / 4, 0.5, 1);
}

[shader("fragment")]
float4 color() : SV_Target { return float4(0xf5, 0xa8, 0x2e, 255) / 255; }
