// SPDX-License-Identifier: GPL-3.0-or-later
// What each pixel sees first, and nothing more: no material is asked, no light followed. All looks of a plain view come of it afterwards.
// Blocks of pixels first go through empty space together, then each pixel follows its own ray by the card's hardware, and the few that this
// is too much for go on in our own walk (src/solid.rs is the other half).
import recipe;
import cost;
import paths;
import shapes;
import subject;
import forms;
import walk;
import rays;
import camera;

static const uint SIDE = 16;                 // pixels of a block each way
static const uint BOXES = 48;                // a block looks at so many at most
static const uint STEPS = 64;                // shapes of more are not looked into for a block: only their box counts
static const uint LEFTS_MOST = 1 << 18;           // rays there is a place for in `left`

struct Seen { float far; uint facing, id, step; };

// A ray that goes on, and how far it is.
struct Left { uint pixel; Stand stand; Met met; };
struct Lefts { uint groups[3]; uint many; Left all[1]; };

struct Told
{
    Subject* subject; View* view;
    Seen* seen; float* begins;
    Lefts* from; Lefts* to;
    uint2 size; float2 shift;
    uint rows, own_walk;
};
[[vk::push_constant]] Told told;

Asked ray_of(uint2 at)
{
    float share;
    Asked a = camera_ray(*told.view, at, 0.5 + told.shift, 0.5, 0.0, share);
    a.asks = false;
    return a;
}

uint2 blocks() { return (told.size + SIDE - 1) / SIDE; }

void keep(uint2 at, Asked a, Met met)
{
    Seen s = { met.far, 0, NONE, 0 };
    if (met.thing != NONE)
        s = { met.far, pack_way16(touched(&told.subject.shapes, a, met).up), told.subject.shapes.things[met.thing].id, met.step };
    told.seen[at.y * told.size.x + at.x] = s;
}

void leave_it(uint pixel, Stand stand, Met met)
{
    uint place;
    InterlockedAdd(told.to.many, 1, place);
    if (place < LEFTS_MOST)
    {
        told.to.all[place] = { pixel, stand, met };
        InterlockedMax(told.to.groups[0], place / 64 + 1);
        return;
    }
    // no room is left: it goes on right here, however long that takes
    uint2 at = uint2(pixel & 0xffff, pixel >> 16);
    Asked a = ray_of(at);
    for (uint i = 0; i < 64; i++) if (walk(told.subject, a, met, stand, 512, 8 * MARCH_SOLIDS)) break;
    keep(at, a, met);
}

[shader("compute")] [numthreads(8, 8, 1)]
void see(uint2 at : SV_DispatchThreadID)
{
    outside_only = true;
    at.y += told.rows;
    if (any(at >= told.size)) return;
    Asked a = ray_of(at);
    a.near = max(a.near, told.begins[at.y / SIDE * blocks().x + at.x / SIDE]);
    Met met = nothing(a.far);
    Stand stand = START;
    bool done = told.own_walk != 0 ? OwnWalk.meet(told.subject, a, met, stand) : Hardware.meet(told.subject, a, met, stand);
    if (done) { keep(at, a, met); return; }
    if (told.own_walk == 0) { met = nothing(a.far); stand = START; }
    leave_it(at.x | at.y << 16, stand, met);
}

[shader("compute")] [numthreads(64, 1, 1)]
void go_on(uint i : SV_DispatchThreadID)
{
    outside_only = true;
    if (i >= min(told.from.many, LEFTS_MOST)) return;
    Left l = told.from.all[i];
    uint2 at = uint2(l.pixel & 0xffff, l.pixel >> 16);
    Asked a = ray_of(at);
    if (walk(told.subject, a, l.met, l.stand, 512, 8 * MARCH_SOLIDS)) keep(at, a, l.met);
    else leave_it(l.pixel, l.stand, l.met);
}

// How far all rays of a block surely meet nothing of a thing: `wide` to each side where they start, and `grows` more with each meter.
float clear_of(Shapes* s, uint n, Asked a, float wide, float grows, float enter)
{
    Thing t = s.things[n];
    Form* f = s.forms + t.form;
    if (f.kind != RECIPE) return enter;
    Recipe* r = (Recipe*)f.data;
    if (r.many > STEPS) return enter;
    float3 from = inward(t, a.from - t.at), way = inward(t, a.way);
    float scale = length(way);
    way /= scale;
    // as long as a width can get in there
    float most = sqrt(dot(t.back[0], t.back[0]) + dot(t.back[1], t.back[1]) + dot(t.back[2], t.back[2]));
    float room = (wide + grows * enter) * most;
    return enter + clear_way(r, from + way * (enter * scale), way, length(f.high - f.low) + 2.0 * room, room, grows * most / scale) / scale;
}

[shader("compute")] [numthreads(8, 8, 1)]
void blocks_begin(uint2 block : SV_DispatchThreadID)
{
    if (any(block >= blocks())) return;
    Shapes* s = &told.subject.shapes;
    float share, far;
    Asked a = camera_ray(*told.view, block * SIDE + SIDE / 2, told.shift, 0.5, 0.0, share);
    far = a.far;
    float wide = 0.75 * SIDE * a.wide, grows = 0.75 * SIDE * a.grows;
    float3 over = 1.0 / select(abs(a.way) < 1.0e-9, float3(1.0e-9), a.way);
    uint n = 0, i = 0;
    for (; n < s.nodes_many && i < BOXES; i++)
    {
        Node* node = s.nodes + n;
        float3 middle = 0.5 * (node.low + node.high) - a.from;
        float room = wide + grows * (length(middle) + 0.5 * length(node.high - node.low));
        float3 one = (node.low - room - a.from) * over, two = (node.high + room - a.from) * over, near = min(one, two), past = max(one, two);
        float enter = max(max(near.x, max(near.y, near.z)), a.near), leave = min(past.x, min(past.y, past.z));
        if (enter > leave || enter >= far) { n = node.past; continue; }
        if (node.thing != NONE) { far = min(far, clear_of(s, node.thing, a, wide, grows, enter)); n = node.past; continue; }
        n++;
    }
    told.begins[block.y * blocks().x + block.x] = n < s.nodes_many ? 0.0 : far * 0.9999;
}
