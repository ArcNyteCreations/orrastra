// SPDX-License-Identifier: GPL-3.0-or-later
// What single rays meet of the first thing of a subject, which is strands, for the tests in src/strands/tests.rs.
import paths;
import shapes;
import subject;
import plain;

struct Ray { float3 from, way; };
struct Hit { float far; float3 up; float along; uint box; };
struct Told { Subject* subject; Ray* rays; Hit* hits; uint many; uint spare; };
[[vk::push_constant]] Told told;

[shader("compute")] [numthreads(64, 1, 1)]
void meet_strands(uint i : SV_DispatchThreadID)
{
    if (i >= told.many) return;
    Asked a = {};
    a.from = told.rays[i].from;
    a.way = told.rays[i].way;
    a.far = ENDLESS;
    Met met = nothing(a.far);
    uint at = 0;
    for (uint k = 0; k < 1000 && !meet_plain(told.subject, 0, 0, a, met, at, 256); k++) {}
    Hit h = { -1.0, 0.0, 0.0, 0 };
    if (met.thing != NONE)
    {
        float3 place, own, up, part;
        float off;
        float4 strand;
        touch_plain(&told.subject.shapes, a, met, place, own, up, off, part, strand);
        h = { met.far, up, part.y, met.box };
    }
    told.hits[i] = h;
}
