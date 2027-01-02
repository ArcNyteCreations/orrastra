// SPDX-License-Identifier: GPL-3.0-or-later
// Follows Cycles (kernel/integrator/subsurface_random_walk.h). SPDX-FileCopyrightText: 2011-2026 Blender Foundation. Licence of that file:
// Apache-2.0.
// Light under a surface, as in skin, wax, marble and milk: it is scattered from one place to the next until it comes out somewhere else. A
// path that goes in waits in a queue of its own (`UNDER` in paths.slang), and each go of it in `deep` takes it some places further. It asks
// nothing but the thing it is in, so it can't come out of another one, and it goes by the thing's own shape. It comes out as off white chalk.
//
// Two things bring it out sooner than in real wax, and the light stays the same:
// - Most places send it toward where it went in, or to the far side if one is near (Dwivedi; Krivanek and d'Eon, 2014 and 2020).
// - Our own shapes know how far around a place there is no surface. Deep inside a path goes at once to somewhere on a ball around it. How
//   much light gets that far is known: in even stuff light that is scattered to all sides spreads as x / sinh(x), x counted in the lengths
//   over which it dies away. So white marble takes some 15 turns, where plain scattering leaves 2 of 100 paths inside after 3000.
module under;
import recipe;
import values;
import cost;
import random;
import paths;
import records;
import shapes;
import subject;
import plain;
import forms;
import material;
import engine;
import inside;

static const uint TURNS_MOST = 4095;
static const uint EVEN_AFTER = 9;        // from here on it makes no difference where scattered light leans, as long as it gets as far
static const float NEAR = 3.0;           // how far off the surface a ball is worth it, and what it stays off it, in mean ways of light
static const float STAYS_OFF = 1.5;
static const float GUIDED = 0.75;        // so many are sent toward where they get out
static const float LITTLE = 0.05;        // paths with less light end early, and those that go on make up for it

float3 over(float3 a, float3 b) { return a / max(b, 1.0e-30); }
float least_of(float3 a) { return min(a.x, min(a.y, a.z)); }
float most_of(float3 a) { return max(a.x, max(a.y, a.z)); }

// How much is scattered again at each place, for a thing that gives back so much of each color (d'Eon, A Hitchhiker's Guide to Multiple
// Scattering, 53.7).
float3 again_for(float3 color, float leans)
{
    float3 s = 4.20863 * color - sqrt(9.59217 + 41.6808 * color + 17.7126 * color * color) + 4.09712;
    s *= s;
    return clamp((1.0 - s) / (1.0 - leans * s), 0.0, 0.999999);
}

// The length over which light dies away, in mean ways (d'Eon and Krivanek, Zero-Variance Theory, 67).
float3 dies_over(float3 again) { return 1.0 / sqrt(1.0 - pow(again, 2.44294 - 0.0215813 * again + 0.578637 / again)); }

// Of a path that goes `way` under a surface, with the share of its light that does.
public void goes_under(Under* u, inout Path p, Spot spot, Below b, float3 way)
{
    bool3 is_there = p.through > 0.0;
    float3 stopped = 1.0 / max(b.far, 1.0e-16);
    // a color that doesn't go there must not slow the others
    float most = most_of(select(is_there, stopped, 0.0));
    u.stopped = select(is_there, stopped, most);
    u.again = again_for(b.color, b.leans);
    u.from = spot.at;
    u.up = pack_way16(spot.up);
    u.leans = b.leans;
    u.thing = p.thing;
    u.entered = spot.at + spot.up * spot.off;
    p.wide = pack_wide(float2(spot.wide, unpack_wide(p.wide).y));
    begins(u, p, way);
}

// Less than this is scattered as if it was so much, with less light: dark ones would be sent nearly only straight back.
static const float SCATTERED_LEAST = 0.2;

void begins(Under* u, inout Path p, float3 way)
{
    p.through *= min(u.again / SCATTERED_LEAST, 1.0);
    u.across = 0.0;
    u.turns = 0;
    p.from = u.from;
    p.way = pack_way(way);
    p.at = 0;
    p.reached = 0.0;
    p.sum_links |= UNDER;
}

// Light comes out from under the surface at `spot`.
public void came_out(Under* u, inout Path p, Spot spot)
{
    u.from = spot.at;
    u.up = pack_way16(spot.up);
    p.sum_links = (p.sum_links & ~EMERGES) | CAME_OUT;
}

// It came to what touches the thing there, and is sent back.
public void goes_back(Under* u, inout Path p, float2 on)
{
    float3 in_ = -unpack_way16(u.up), x = beside(in_);
    float r = sqrt(on.x);
    p.page = page_of(u.thing);
    p.thing = u.thing;
    begins(u, p, in_ * sqrt(1.0 - on.x) + (x * cos(2.0 * PI * on.y) + cross(in_, x) * sin(2.0 * PI * on.y)) * r);
}

// What touches it there is a part of the same thing and made of the same, so both are one body. Light that is not stopped on its way to where
// they meet goes on just so. `p` begins a hair past that place.
public void goes_into(Under* u, inout Path p)
{
    u.thing = p.thing;
    u.across = 0.0;
    u.turns++;
    p.way = u.went;
    p.at = 0;
    p.reached = 0.0;
    p.sum_links = (p.sum_links & ~(CAME_OUT | TOUCHES)) | UNDER | GOES_ON_IN;
}

// Whether a path that came out of wax into the inside of something else did so because that touches the wax. Else both are in it, as in a
// room: then there is no surface of it from there to where the path came to the wax at first.
bool is_touched(Subject* s, Path p, Under* u, Form* f)
{
    float3 back = u.entered - p.from;
    float far = length(back), time = float(p.time_wave & 0xffff) / 65535.0;
    if (!(far > 0.0)) return false;
    p.at = 0;
    p.reached = 0.0;
    Met met;
    for (uint i = 0; i < 16; i++) if (meets_end(s, p, f, back / far, far, time, met)) return met.thing != NONE;
    return false;
}

// At least as many of a thing's own lengths as a meter has there, whichever way.
float longest(Thing t)
{
    float3 a = t.back[0], b = t.back[1], c = t.back[2];
    float ab = abs(dot(a, b)), bc = abs(dot(b, c)), ca = abs(dot(c, a));
    return sqrt(max(dot(a, a) + ab + ca, max(dot(b, b) + ab + bc, dot(c, c) + bc + ca)));
}

// The surface is not quite where a ray met it, by a part of a pixel. Light goes in right there.
void goes_in(Thing t, Form* f, inout Path p, Under* u)
{
    float3 up = unpack_way16(u.up);
    float in_ = 0.0;
    if (f.kind == RECIPE)
    {
        float off = off_it((Recipe*)f.data, inward(t, p.from - t.at)), most = 0.2 * unpack_wide(p.wide).x * t.least + 2.0e-3;
        in_ = 1.0e-3 + clamp(off, -most, most);
    }
    // one that began a hair outside would be lost
    p.from -= up * (in_ / t.least + 1.0e-3 * unpack_wide(p.wide).x + 4.0e-6 * most_of(abs(p.from)));
    u.from = p.from;
}

float3 on_ball(float2 u) { return bent(float3(0, 0, 1), 0.0, u); }

static const uint GOES_ON = 0, COMES_OUT = 1, IS_LOST = 2, IS_KNOWN = 3;

// What the thing does to a ray that begins inside of it, no farther than `far`. False: it has to be asked again.
bool meets_end(Subject* s, inout Path p, Form* f, float3 way, float far, float time, out Met met)
{
    Asked a = { p.from, way, 0.0, far, 0.0, 0.0, time, false, false, 0 };
    met = nothing(far);
    if (f.kind == RECIPE)
    {
        float reached = p.reached == 0.0 ? -1.0e-20 : p.reached; // below 0: it began inside
        Marched m = meet_thing(&s.shapes, p.thing, a, far, reached, MARCH_LOOKS, MARCH_SOLIDS);
        if (m.how == PAUSED && m.far < far) { p.reached = reached; return false; }
        if (m.how == MET) met = { m.far, p.page, p.thing, 0, m.step };
        return true;
    }
    if (p.at != 0) met = { p.far, p.page, p.step != 0 ? p.thing : NONE, p.box, 0 };
    if (meet_plain(s, p.thing, a, met, p.at, PLAIN_BOXES_UNDER)) return true;
    p.far = met.far;
    p.box = met.box;
    p.step = met.thing != NONE ? 1 : 0;
    return false;
}
static const uint PLAIN_BOXES_UNDER = 256;

// How often light goes the way with this slant to the surface when it is sent toward it.
float sent_out(float dies, float whole, float slant) { return 0.5 / (PI * (dies - slant) * whole); }

// One place further.
uint turn_further(Subject* s, inout Path p, Under* u, Thing t, Form* f, Chance chance)
{
    worked++;
    if (u.turns == 0 && p.at == 0 && p.reached == 0.0) goes_in(t, f, p, u);
    if (u.turns >= TURNS_MOST) return IS_LOST;
    uint turn = turn_under(bounce_of(p.sample_state), u.turns);
    float time = float(p.time_wave & 0xffff) / 65535.0, leans = u.leans;
    float3 stopped = u.stopped, again = max(u.again, SCATTERED_LEAST);
    bool first = u.turns == 0, straight = first || (p.sum_links & GOES_ON_IN) != 0, even = u.turns > EVEN_AFTER || leans == 0.0;
    if (even)
    {
        float3 scattered = stopped * again * (1.0 - leans);
        stopped = stopped * (1.0 - again) + scattered;
        again = scattered / stopped;
        leans = 0.0;
    }
    float least = least_of(stopped), free = 0.0;
    if (f.kind == RECIPE && !straight) free = free_inside((Recipe*)f.data, inward(t, p.from - t.at)) / longest(t);
    if (even && free * least > NEAR)
    {
        float far = free - STAYS_OFF / least;
        float3 x = min(far * stopped / dies_over(again), 80.0);
        p.through *= select(x > 1.0e-3, x / sinh(max(x, 1.0e-3)), 1.0);
        p.from += on_ball(chance.two(turn, WHICH_WAY)) * far;
    }
    else
    {
        float3 up = unpack_way16(u.up), way = unpack_way(p.way);
        // which color says how far it goes: one that matters. All of them count then
        float3 color = p.through * again;
        color /= max(color.x + color.y + color.z, 1.0e-30);
        float2 which = chance.two(turn, WHICH_LAYER);
        float one = which.x < color.x ? stopped.x : which.x < color.x + color.y ? stopped.y : stopped.z;
        float dies = dies_over(most_of(again)).x, whole = log((dies + 1.0) / (dies - 1.0));
        float guided = straight ? 0.0 : even ? GUIDED : 1.0 - max(0.5, pow(abs(leans), 0.125));
        float out_ = 1.0, back = 1.0, far_side = 0.0, out_by = 0.0, back_by = 0.0;
        if (!straight)
        {
            if (u.across > 0.0) far_side = 1.0 / (1.0 + exp(clamp((u.across - 2.0 * clamp(dot(u.from - p.from, up), 0.0, u.across)) * least / dies, -50.0, 50.0)));
            float2 sends = chance.two(turn, WHICH_LAMP), on = chance.two(turn, WHICH_WAY);
            bool is_sent = sends.x < guided, is_back = sends.y < far_side;
            float slant;
            float3 to;
            if (is_sent)
            {
                slant = clamp(dies - (dies + 1.0) * exp(-on.x * whole), -1.0, 1.0);
                to = up * (is_back ? -slant : slant);
                float3 x = beside(up);
                to += (x * cos(2.0 * PI * on.y) + cross(up, x) * sin(2.0 * PI * on.y)) * sqrt(max(1.0 - slant * slant, 0.0));
            }
            else to = bent(way, leans, on);
            float ahead = dot(way, normalize(to));
            way = unpack_way(pack_way(to));
            slant = dot(way, up);
            float q = 1.0 + leans * leans - 2.0 * leans * ahead, plain = (1.0 - leans * leans) / (4.0 * PI * q * sqrt(q));
            out_ = 1.0 - slant / dies;
            back = 1.0 + slant / dies;
            out_by = sent_out(dies, whole, slant) / plain;
            back_by = sent_out(dies, whole, -slant) / plain;
            if (is_sent) one *= is_back ? back : out_;
        }
        float far = -log(1.0 - which.y) / one;
        // the first one also looks whether the far side is near
        Met met = nothing(far);
        if (first || far >= free)
        {
            if (!meets_end(s, p, f, way, first ? max(far, 10.0 / least) : far, time, met)) return GOES_ON;
            p.at = 0;
            p.reached = 0.0;
        }
        if (first && met.thing != NONE) u.across = max(dot(way, -up) * met.far, 0.0);
        bool ends = met.thing != NONE && met.far < far;
        far = ends ? met.far : far;
        float3 left = exp(-stopped * far), chances = ends ? left : stopped * left;
        float3 by_out = exp(-out_ * stopped * far) * (ends ? 1.0 : out_ * stopped), by_back = exp(-back * stopped * far) * (ends ? 1.0 : back * stopped);
        chances = lerp(chances, lerp(by_out * out_by, by_back * back_by, far_side), guided);
        p.through *= (ends ? left : stopped * again * left) / max(dot(color, chances), 1.0e-30);
        if (ends)
        {
            // the next work finds it as if it was seen from outside
            float beyond = far + 1.0e-2 / t.least;
            p.from += way * (far + beyond);
            p.way = pack_way(-way);
            u.went = pack_way(way);
            p.near = 0.0;
            p.far = beyond;
            p.box = met.box;
            p.step = met.step;
            p.sum_links &= ~GOES_ON_IN;
            return any(p.through > 0.0) ? COMES_OUT : IS_LOST;
        }
        p.from += way * far;
        p.way = pack_way(way);
    }
    u.turns++;
    p.sum_links &= ~GOES_ON_IN;
    float stays = min(most_of(p.through) / LITTLE, 1.0);
    if (!(chance.two(turn, ON_LAMP).x < stays)) return IS_LOST;
    p.through /= stays;
    return GOES_ON;
}

// Of one path in one work. As with slow rays, a work is over only when its longest path is.
static const uint COSTS_MOST = MARCH_SOLIDS / 2;

public void one_deep(Told told, uint i)
{
    Engine* e = told.engine;
    if (i >= e.counts.deep_many) return;
    uint path = e.deep[in_ring(e, e.counts.deep_from + i)];
    if (e.counts.deep_spent > told.spent_most / 2) { put_deep(e, path); return; }
    Subject* s = &e.subject;
    Path p = e.paths[path];
    Chance chance = chance_at(e, pixel_of(p.pixel), sample_of(p.sample_state));
    Thing t = thing_at(&s.shapes, p.thing, float(p.time_wave & 0xffff) / 65535.0);
    Form* f = t.form;
    uint how = GOES_ON;
    if ((p.sum_links & ASKS_TOUCH) != 0)
    {
        bool touched = is_touched(s, p, e.unders + path, f);
        p.sum_links &= ~(UNDER | ASKS_TOUCH | (touched ? 0 : CAME_OUT));
        if (touched) p.sum_links |= TOUCHES;
        how = IS_KNOWN;
    }
    while (how == GOES_ON && spent() < COSTS_MOST) how = turn_further(s, p, e.unders + path, t, f, chance);
    InterlockedAdd(e.counts.deep_spent, spent());
    if (how == IS_LOST) { end(e, path, p.pixel); return; }
    if (how == COMES_OUT)
    {
        p.sum_links = (p.sum_links & ~UNDER) | EMERGES;
        p.sample_state |= FOUND;
    }
    e.paths[path] = p;
    put_next(e, path);
}
