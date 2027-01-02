// SPDX-License-Identifier: GPL-3.0-or-later
// A page whose things are counted from elsewhere, because the eye went on: src/recount.rs is the other half.
module recount;
import shapes;

// Where a thing stands in the world, as a number of two halves: one alone is not fine enough far from the world's origin. 32 bytes.
struct Origin
{
    float3 at; uint is_box;      // 1: the ray hardware has a box around it. 0: its triangles
    float3 rest; uint spare;
};
// What the ray hardware reads. 64 bytes.
struct Placed { float4 rows[3]; uint number_mask, offset_flags; uint64_t tree; };

struct Recount
{
    Thing* things; Origin* stands;
    Placed* was; Placed* becomes;        // the first with boxes as they lie around where the thing stands
    Node* nodes;
    float3 middle; uint things_many;     // from where they are counted now
    float3 went; uint nodes_many;        // to there from where the nodes were counted until now
};
[[vk::push_constant]] Recount told;

// at + rest - middle with one rounding, as `off` in src/recount.rs to the last bit: a picture must not depend on the way the eye came.
float3 off(float3 at, float3 rest, float3 middle)
{
    precise float3 sum = at - middle;
    precise float3 back = sum - at;
    precise float3 kept = sum - back;
    precise float3 lost = (at - kept) - (middle + back);
    precise float3 more = lost + rest;
    precise float3 all = sum + more;
    return all;
}

[shader("compute")] [numthreads(64, 1, 1)]
void things(uint3 group : SV_GroupID, uint in_group : SV_GroupIndex)
{
    Recount r = told;
    uint i = (group.y * 1024 + group.x) * 64 + in_group;
    if (i >= r.things_many) return;
    Origin stand = r.stands[i];
    float3 at = off(stand.at, stand.rest, r.middle);
    r.things[i].at = at;
    Placed p = r.was[i];
    if (stand.is_box != 0)
    {
        // as `box_of` in src/placed.rs: the card rounds by how far away it is
        float away = max(64.0, max(abs(at.x), max(abs(at.y), abs(at.z)))) * 2.0e-6;
        float3 first = at + float3(p.rows[0].w, p.rows[1].w, p.rows[2].w);
        for (uint k = 0; k < 3; k++)
        {
            float3 side = float3(p.rows[0][k], p.rows[1][k], p.rows[2][k]);
            float more = away / max(length(side), 1.0e-30);
            first -= side * more;
            side *= 1.0 + 2.0 * more;
            p.rows[0][k] = side.x; p.rows[1][k] = side.y; p.rows[2][k] = side.z;
        }
        at = first;
    }
    p.rows[0].w = at.x; p.rows[1].w = at.y; p.rows[2].w = at.z;
    r.becomes[i] = p;
}

// Each a hair larger, as all of this is rounded.
[shader("compute")] [numthreads(64, 1, 1)]
void nodes(uint3 group : SV_GroupID, uint in_group : SV_GroupIndex)
{
    Recount r = told;
    uint i = (group.y * 1024 + group.x) * 64 + in_group;
    if (i >= r.nodes_many) return;
    float3 low = r.nodes[i].low - r.went, high = r.nodes[i].high - r.went;
    r.nodes[i].low = low - abs(low) * 1.2e-7;
    r.nodes[i].high = high + abs(high) * 1.2e-7;
}

void sizes()
{
    static_assert(sizeof(Origin) == 32 && sizeof(Placed) == 64, "src/recount.rs counts on it");
}
