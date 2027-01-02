// SPDX-License-Identifier: GPL-3.0-or-later
// What brushes may not touch, darker in a plain view (src/masked.rs is the other half).
module masked;
import coat;

public struct Masked
{
    public uint* words;             // see coat.slang. 0: nothing is masked
    public uint channel, inverted, id, spare;
    public float4 back[3], rows[3]; // by rows, from the eye to the object in meters, and how the object is turned and sized
};

// The color of something this far from the eye that faces this way.
public float3 darker(Masked* m, uint id, float3 own, float3 at, float3 up)
{
    if (m.words == nullptr || id != m.id) return own;
    float3 there = float3(dot(m.back[0], float4(at, 1.0)), dot(m.back[1], float4(at, 1.0)), dot(m.back[2], float4(at, 1.0)));
    float4 lies = coat_at(m.words, m.channel, there, m.rows[0].xyz * up.x + m.rows[1].xyz * up.y + m.rows[2].xyz * up.z);
    float much = saturate(lies.x * lies.w);
    return own * lerp(1.0, 0.3, m.inverted != 0 ? 1.0 - much : much);
}
