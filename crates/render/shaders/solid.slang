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
import plain;
import walk;
import rays;
import camera;
import studio;
import table;

static const uint SIDE = 16;                 // pixels of a block each way
static const uint BOXES = 48;                // a block looks at so many at most
static const uint STEPS = 64;                // shapes of more are not looked into for a block: only their box counts
static const uint LEFTS_MOST = 1 << 19;           // rays there is a place for in `left`
static const uint FIRST_SOLIDS = 256;        // what a ray may cost until it goes on among its like

// A ray that goes on, and how far it is.
struct Left { uint pixel; Stand stand; Met met; };
struct Lefts { uint groups[3]; uint many; Left all[1]; };

struct Told
{
    Subject* subject; View* view;
    Seen* seen; float* begins;
    Lefts* from; Lefts* to;
    uint2 size; float2 shift;
    uint rows, again;                        // `again`: only the pixels that the list had no room for
    Look* look;
    uint2* faces;                            // see `Look.faces`. 0: nobody wants them
    uint most;                               // what a ray that goes on may cost until it has to wait for the others again
};
[[vk::push_constant]] Told told;

Asked ray_of(uint2 at)
{
    float share;
    Asked a = camera_ray(*told.view, at, 0.5 + told.shift, 0.5, 0.0, share);
    a.asks = false;
    return a;
}

uint step_of(Met met)
{
    Shapes* s = &told.subject.shapes;
    uint kind = kept(s, met.thing).form.kind, made_of = min(material_of(s, met.thing), MADE_OF_MOST) << MADE_OF;
    return made_of | (is_wire(kind) ? WIRE : min(met.step, STEP_MOST));
}

uint2 blocks() { return (told.size + SIDE - 1) / SIDE; }

void keep(uint2 at, Asked a, Met met)
{
    Seen s = { met.far, 0, NONE, 0 };
    if (met.thing != NONE)
        s = { met.far, pack_way16(touched(&told.subject.shapes, a, met).up), id_of(&told.subject.shapes, met.thing), step_of(met) };
    told.seen[at.y * told.size.x + at.x] = s;
    if (told.faces == nullptr) return;
    Shapes* all_ = &told.subject.shapes;
    bool has = met.thing != NONE && kept(all_, met.thing).form.kind == TRIANGLES;
    told.faces[at.y * told.size.x + at.x] = has ? uint2(met.thing, met.box) : uint2(NONE);
}

// In place of a thing: no room was left in the list, and this pixel is asked once more after it. Or only a program with bevels can go on.
static const uint NO_ROOM = 0xfffffffe, BEVELS_COME = 0xfffffffd;

// `near`: nothing is nearer. It waits where the pixel's answer will stand.
void leave_it(uint pixel, Stand stand, Met met, float near)
{
    told.seen[(pixel >> 16) * told.size.x + (pixel & 0xffff)].far = near;
    uint place;
    InterlockedAdd(told.to.many, 1, place);
    if (place >= LEFTS_MOST) { told.seen[(pixel >> 16) * told.size.x + (pixel & 0xffff)].id = NO_ROOM; return; }
    told.to.all[place] = { pixel, stand, met };
    InterlockedMax(told.to.groups[0], place / 64 + 1);
}

// Whether there is a pixel to ask for, and its ray.
bool asks(inout uint2 at, out Asked a)
{
    outside_only = true;
    at.y += told.rows;
    a = {};
    if (any(at >= told.size) || told.again != 0 && told.seen[at.y * told.size.x + at.x].id != NO_ROOM) return false;
    a = ray_of(at);
    a.near = max(a.near, told.begins[at.y / SIDE * blocks().x + at.x / SIDE]);
    return true;
}

// By the card's hardware, or in our own walk: two programs, as each takes long to make.
[shader("compute")] [numthreads(8, 8, 1)]
void see(uint2 at : SV_DispatchThreadID)
{
    Asked a;
    if (!asks(at, a)) return;
    Met met = nothing(a.far);
    Stand stand = START;
    first_solids = FIRST_SOLIDS;
    bool done = Hardware.meet(told.subject, a, met, stand);
    if (!THERE_ARE_BEVELS)
    {
        met_bevel = false;
        if (done) keep(at, a, met);
        // which way a surface faces may take a bevel beside it
        if (done ? met_bevel : needs_bevels) { told.seen[at.y * told.size.x + at.x] = { done ? a.near : max(a.near, free_to), 0, BEVELS_COME, 0 }; return; }
        if (done) return;
    }
    else if (done) { keep(at, a, met); return; }
    leave_it(at.x | at.y << 16, START, nothing(a.far), max(a.near, free_to));
}

// After `see` of the program without bevels, in the one with them: the rays that came to one go on.
[shader("compute")] [numthreads(8, 8, 1)]
void see_bevels(uint2 at : SV_DispatchThreadID)
{
    outside_only = true;
    at.y += told.rows;
    if (any(at >= told.size)) return;
    Seen s = told.seen[at.y * told.size.x + at.x];
    if (s.id != BEVELS_COME) return;
    Asked a = ray_of(at);
    a.near = max(a.near, s.far);
    Met met = nothing(a.far);
    Stand stand = START;
    first_solids = FIRST_SOLIDS;
    if (Hardware.meet(told.subject, a, met, stand)) keep(at, a, met);
    else leave_it(at.x | at.y << 16, START, nothing(a.far), max(a.near, free_to));
}

[shader("compute")] [numthreads(8, 8, 1)]
void see_own(uint2 at : SV_DispatchThreadID)
{
    Asked a;
    if (!asks(at, a)) return;
    Met met = nothing(a.far);
    Stand stand = START;
    if (OwnWalk.meet(told.subject, a, met, stand)) keep(at, a, met);
    else leave_it(at.x | at.y << 16, stand, met, a.near);
}

[shader("compute")] [numthreads(64, 1, 1)]
void go_on(uint i : SV_DispatchThreadID)
{
    outside_only = true;
    if (i >= min(told.from.many, LEFTS_MOST)) return;
    Left l = told.from.all[i];
    uint2 at = uint2(l.pixel & 0xffff, l.pixel >> 16);
    Asked a = ray_of(at);
    a.near = max(a.near, told.seen[at.y * told.size.x + at.x].far);
    if (walk(told.subject, a, l.met, l.stand, 512, told.most)) keep(at, a, l.met);
    else leave_it(l.pixel, l.stand, l.met, a.near);
}

// How far all rays of a block surely meet nothing of a thing: `wide` to each side where they start, and `grows` more with each meter.
float clear_of(Shapes* s, uint n, Asked a, float wide, float grows, float enter)
{
    Thing t = thing_of(s, n);
    Form* f = t.form;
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
    a.near = min(a.near, 0.0);               // where the near plane is, each pixel knows: along their rays it is not equally far
    float wide = 0.75 * SIDE * a.wide, grows = 0.75 * SIDE * a.grows;
    Asked own = a;
    float3 by = 0.0;
    float longer = 1.0;                      // as long as a width can get in a page
    uint page = 0, n = 0, i = 0;
    for (; page < s.pages_many && i < BOXES; i++)
    {
        Page* p = s.pages + page;
        if (n == 0)
        {
            own = within(p, a);
            by = over(own.way);
            if (p.turned != 0) longer = sqrt(dot(p.back[0], p.back[0]) + dot(p.back[1], p.back[1]) + dot(p.back[2], p.back[2]));
            else longer = 1.0;
        }
        Node* node = p.nodes + n;
        float3 middle = 0.5 * (node.low + node.high) - own.from;
        float room = (wide + grows * (length(middle) + 0.5 * length(node.high - node.low)) / p.least) * longer;
        float3 one = (node.low - room - own.from) * by, two = (node.high + room - own.from) * by, near = min(one, two), past = max(one, two);
        float enter = max(max(near.x, max(near.y, near.z)), a.near), leave = min(past.x, min(past.y, past.z));
        bool outside = enter > leave || enter >= far;
        if (!outside && node.thing == NONE) { n++; continue; }
        if (!outside) far = min(far, clear_of(s, page << IN_PAGE | node.thing, a, wide, grows, enter));
        n = node.past;
        if (n >= p.nodes_many) { n = 0; page++; }
    }
    told.begins[block.y * blocks().x + block.x] = page < s.pages_many ? 0.0 : far * 0.9999;
}

static const uint LAYERS = 24;               // of things one looks through, the nearest ones
static const uint FACES = 8;                 // of one geometry

// For a view one looks through: all things along the ray, each in its own thin color over what is behind it.
[shader("compute")] [numthreads(8, 8, 1)]
void through(uint2 at : SV_DispatchThreadID)
{
    outside_only = true;
    at.y += told.rows;
    if (any(at >= told.size)) return;
    Look* v = told.look;
    Shapes* s = &told.subject.shapes;
    Asked a = ray_of(at);
    float fars[LAYERS] = {};
    float4 colors[LAYERS] = {};
    uint many = 0;
    Asked own = a;
    float3 by = 0.0;
    for (uint page = 0, n = 0; page < s.pages_many;)
    {
        Page* p = s.pages + page;
        if (n == 0) { own = within(p, a); by = over(own.way); }
        Node* node = p.nodes + n;
        uint thing = page << IN_PAGE | node.thing;
        float3 one = (node.low - own.from) * by, two = (node.high - own.from) * by, near = min(one, two), past = max(one, two);
        float enter = max(max(near.x, max(near.y, near.z)), a.near), leave = min(min(past.x, min(past.y, past.z)), a.far);
        bool outside = enter > leave + 1.0e-6 * abs(leave) || (many == LAYERS && enter > fars[LAYERS - 1]);
        if (!outside && node.thing == NONE) { n++; continue; }
        bool is_marched = !outside && p.things[node.thing].form.kind == RECIPE;
        n = node.past;
        if (n >= p.nodes_many) { n = 0; page++; }
        if (outside) continue;
        Asked b = a;
        for (uint side = 0; side < (is_marched ? 1 : FACES); side++)
        {
            Met met = nothing(a.far);
            if (is_marched)
            {
                float reached = 0.0;
                Marched m = { PAUSED, 0.0, 0 };
                for (uint i = 0; i < 64 && m.how == PAUSED; i++) m = meet_thing(s, thing, b, a.far, reached, MARCH_LOOKS, 8 * MARCH_SOLIDS);
                if (m.how == MET) met = { m.far, page_of(thing), thing, 0, m.step };
            }
            else
            {
                uint from = 0;
                for (uint i = 0; i < 64; i++) if (meet_plain(told.subject, thing, b, met, from, PLAIN_BOXES)) break;
            }
            if (met.thing == NONE) break;
            Touched t = touched(s, b, met);
            float4 color = colored(v, id_of(s, met.thing), step_of(met), a.from + a.way * met.far, t.up, a.way);
            color = thin(v, color, (step_of(met) & WIRE) != 0 ? 0.0 : abs(dot(t.up, a.way)));
            // the nearest first, and the farthest falls out
            if (many == LAYERS && met.far >= fars[LAYERS - 1]) break;
            uint to = many < LAYERS ? many++ : LAYERS - 1;
            for (; to > 0 && fars[to - 1] > met.far; to--) { fars[to] = fars[to - 1]; colors[to] = colors[to - 1]; }
            fars[to] = met.far;
            colors[to] = color;
            b.near = met.far + max(t.off, 1.0e-6 * met.far);
        }
    }
    float4 all_ = { backdrop(v, float2(at) + 0.5), 1.0 };
    for (uint i = many; i > 0; i--) all_ = colors[i - 1] + all_ * (1.0 - colors[i - 1].a);
    pictures[v.color][at] = all_;
    told.seen[at.y * told.size.x + at.x] = { a.far, 0, NONE, 0 };
}
