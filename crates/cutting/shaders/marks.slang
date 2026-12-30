// SPDX-License-Identifier: GPL-3.0-or-later
// Flat marks over the 3D view (src/marks.rs says what each number is).

import table;

struct Mark { float4 area; float4 color; float4 shape; uint kind; float3 more; }
struct Told
{
    Mark* marks;
    uint* cover;                     // the letters, a byte for each pixel
    float2 size;                     // of the window
}
[[vk::push_constant]] Told told;

struct Spot { float4 at: SV_Position; nointerpolation uint mark: MARK; }

[shader("vertex")]
Spot corner(uint i: SV_VertexID, uint mark: SV_InstanceID)
{
    float4 a = told.marks[mark].area;
    static const uint2 square[6] = { { 0, 0 }, { 1, 0 }, { 0, 1 }, { 0, 1 }, { 1, 0 }, { 1, 1 } };
    float2 p = lerp(a.xy, a.zw, float2(square[i]));
    return { float4(p / told.size * 2.0 - 1.0, 0.0, 1.0), mark };
}

[shader("fragment")]
float4 fill(Spot spot): SV_Target
{
    Mark* m = told.marks + spot.mark;
    float2 p = spot.at.xy;
    float far;                       // from the edge of the mark, negative inside
    if (m.kind == 0)
    {
        float2 half_ = 0.5 * (m.area.zw - m.area.xy), q = abs(p - 0.5 * (m.area.xy + m.area.zw)) - half_ + m.shape.x;
        far = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - m.shape.x;
        if (m.shape.y > 0.0) far = max(far, -far - m.shape.y);
    }
    else if (m.kind == 1)
    {
        float2 d = m.shape.zw - m.shape.xy, q = p - m.shape.xy;
        far = length(q - d * clamp(dot(q, d) / max(dot(d, d), 1.0e-6), 0.0, 1.0)) - 0.5 * m.more.x;
    }
    else if (m.kind == 2)
    {
        float2 q = p - m.shape.xy;
        float r = length(q), off = atan2(q.x, -q.y) - m.more.x;
        off = abs(off - 6.2831853 * round(off / 6.2831853));
        far = max(r - m.shape.w, m.shape.z > 0.0 ? m.shape.z - r : -1.0e3);
        if (m.more.y < 3.14) far = max(far, r * sin(min(off, 1.5) - m.more.y));
    }
    else
    {
        uint2 q = uint2(p - m.area.xy);
        uint i = uint(m.shape.x) + q.y * uint(m.shape.y) + q.x;
        return float4(m.color.xyz, 1.0) * m.color.w * float((told.cover[i / 4] >> (8 * (i % 4))) & 255) / 255.0;
    }
    return float4(m.color.xyz, 1.0) * m.color.w * clamp(0.5 - far, 0.0, 1.0);
}
