// SPDX-License-Identifier: GPL-3.0-or-later
// The last step to an HDR screen: Windows takes plain light there, of which 1 is 80 cd/m². Everything before it goes by numbers as an
// ordinary screen takes them, 1 for its white, and past that for what is brighter.
import table;

struct Goes { uint from, into; uint2 size; float white; };
[[vk::push_constant]] Goes goes;

[shader("compute")] [numthreads(8, 8, 1)]
void bright(uint2 at : SV_DispatchThreadID)
{
    if (any(at >= goes.size)) return;
    float3 c = images[goes.from][at].rgb, a = abs(c);
    float3 light = select(a <= 0.04045, a / 12.92, pow((a + 0.055) / 1.055, 2.4));
    pictures[goes.into][at] = float4(sign(c) * light * goes.white, 1.0);
}
