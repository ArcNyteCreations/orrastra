// SPDX-License-Identifier: GPL-3.0-or-later
// What a path is inside of: up to four clear materials at once, each by its rank. Where clear things reach into each other the highest rank
// there counts, and the others are as if they were not there: so a drink may reach into its glass, and ice into the drink, and where two
// of them meet there is one surface between them.
//
// src/placed.rs gives the ranks: by what a material says (*Priority*), and then the denser one is above.
module inside;
import recipe;
import paths;
import shapes;
import records;
import subject;
import material;
import plain;
import forms;
import cost;
import walk;
import rainbow;

public static const uint AIR = 0;

uint[4] ranks(uint2 all) { return { all.x & 0xffff, all.x >> 16, all.y & 0xffff, all.y >> 16 }; }
uint2 ranked(uint r[4]) { return { r[0] | (r[1] << 16), r[2] | (r[3] << 16) }; }

// The one that counts.
public uint top(uint2 all)
{
    uint r[4] = ranks(all);
    return max(max(r[0], r[1]), max(r[2], r[3]));
}

public static uint crowded = 0;

// Where there is no room left the lowest goes: all others come to light before it does.
uint2 with(uint2 all, uint rank)
{
    uint r[4] = ranks(all), low = 0;
    for (uint k = 1; k < 4; k++) if (r[k] < r[low]) low = k;
    if (r[low] != AIR) crowded++;
    if (r[low] < rank) r[low] = rank;
    return ranked(r);
}

uint2 without(uint2 all, uint rank)
{
    uint r[4] = ranks(all);
    for (uint k = 0; k < 4; k++) if (r[k] == rank) { r[k] = AIR; break; }
    return ranked(r);
}

bool holds(uint2 all, uint rank)
{
    uint r[4] = ranks(all);
    return any(uint4(r[0], r[1], r[2], r[3]) == rank);
}

static const uint BOXES_MOST = 512;

// The rank that a thing has for whoever is inside of it.
public uint rank_of(Subject* s, uint thing, uint material)
{
    return kept(&s.shapes, thing).form.hollow != 0 ? AIR : s.materials.all[material].rank;
}

// What is around a place. Our own shapes are asked there, so two that only just touch are told apart as well as two that don't, and nothing
// that went wrong on the way stays wrong. Of triangles and balls `known` says it: what the path went into and didn't leave. `but`: not this thing.
public uint2 around(Subject* subject, float3 at, float time, uint but, uint2 known)
{
    Shapes* s = &subject.shapes;
    Materials* all = subject.materials;
    uint r[4] = ranks(known);
    uint2 there = 0;
    for (uint k = 0; k < 4; k++) if (r[k] != AIR && all.clear[r[k]].by_list != 0) there = with(there, r[k]);
    for (uint i = 0, n = 0; n < s.clear_many && i < BOXES_MOST; i++)
    {
        looks++;
        Node* node = s.clear_nodes + n;
        bool outside = any(at < node.low) || any(at > node.high);
        if (!outside && node.thing != NONE && !is_there(s, node.thing, time)) outside = true;
        n = !outside && node.thing == NONE ? n + 1 : node.past;
        if (outside || node.thing == NONE || node.thing == but) continue;
        Thing t = thing_at(s, node.thing, time);
        Form* f = t.form;
        uint rank = all.all[t.material].rank;
        if (f.kind != RECIPE || rank == AIR || all.clear[rank].by_list != 0 || holds(there, rank)) continue;
        if (off_it((Recipe*)f.data, inward(t, at - t.at)) < 0.0) there = with(there, rank);
    }
    return there;
}

// What becomes of a path on the stretch before the next surface.
public struct Stretch
{
    public float far;            // as far as it comes
    public bool is_scattered;    // it doesn't get to the surface, and goes on `to` there
    public float3 share;         // of its light that is left, divided by the chance that it went like this
    public float3 to;
};



// `way` goes on as `leans` says (Henyey and Greenstein, 1941).
public float3 bent(float3 way, float leans, float2 u)
{
    float a = (1.0 - leans * leans) / (1.0 - leans + 2.0 * leans * u.x);
    float c = abs(leans) < 1.0e-3 ? 1.0 - 2.0 * u.x : clamp((1.0 + leans * leans - a * a) / (2.0 * leans), -1.0, 1.0);
    float r = sqrt(max(1.0 - c * c, 0.0)), around = 2.0 * PI * u.y;
    float3 x = normalize(cross(way, abs(way.x) < 0.7 ? float3(1, 0, 0) : float3(0, 1, 0)));
    return normalize(x * (r * cos(around)) + cross(way, x) * (r * sin(around)) + way * c);
}

// Of the ray `a` in what counts there. `through`: what the path carries; a color that carries little is seldom asked where light is scattered.
public Stretch stretch_of(Subject* subject, uint2 in_, Asked a, float3 through, float2 u, float2 on)
{
    Clear* c = subject.materials.clear + top(in_);
    float long_ = a.far - a.near;
    Stretch o = { a.far, false, c.left(long_), a.way };
    if (!c.scatters()) return o;
    float3 all = c.lost + c.scattered, w = through / max(through.x + through.y + through.z, 1.0e-30);
    float one = u.x < w.x ? all.x : u.x < w.x + w.y ? all.y : all.z;
    float far = one > 0.0 ? -log(1.0 - u.y) / one : ENDLESS;
    o.is_scattered = far < long_;
    if (o.is_scattered)
    {
        float3 left = c.left(far);
        o.share = c.scattered * left / max(dot(w, all * left), 1.0e-30);
        o.far = a.near + far;
        o.to = bent(a.way, c.leans, on);
    }
    else o.share /= max(dot(w, o.share), 1.0e-30);
    return o;
}

// What is left of a lamp's light in the clear thing that it and the place are in. What is between them may also end that one, and then it is
// in its way.
public float3 left_of(Subject* subject, uint2 in_, float far) { return subject.materials.clear[top(in_)].left(far); }

// A surface that a path met, by what is on its two sides.
public struct Sides
{
    public uint2 before, beyond;     // what the path is in, and what it comes into when it goes through
    public bool is_clear;            // one can go through
    public bool same;                // and nothing changes there: it is in a clear thing that stands above this one
    public float3 tint;              // for who goes through: of the lower one of the two. That of the other is in its surface
    public uint shadow;              // of the higher one: `Clear::shadow`
    public uint wave;                // of light that is split into its colors here, or came so; 0 where it is not
    public float3 color;             // for who goes through and was white until now
};

// It changes `spot` to what is really there. `only_around`: nothing but what is around the place `from`, as `beyond`.
public Sides sides_of(Subject* subject, uint2 in_, bool only_around, float3 from, inout Spot spot)
{
    Sides o = {};
    Clear* clear = subject.materials.clear;
    uint rank = rank_of(subject, spot.met.thing, spot.material);
    o.before = in_;
    o.tint = o.color = 1.0;
    // whoever comes out was inside
    if (!only_around && rank != AIR && spot.inside && !holds(o.before, rank)) o.before = with(o.before, rank);
    uint here = top(o.before), there = here;
    o.beyond = o.before;
    if (rank != AIR || only_around)
    {
        o.is_clear = true;
        uint2 known = only_around ? in_ : spot.inside ? without(o.before, rank) : with(o.before, rank);
        float3 at = only_around ? from : spot.at - spot.up * spot.off;
        o.beyond = around(subject, at, spot.time, only_around ? NONE : spot.met.thing, known);
        if (only_around) return o;
        if (!spot.inside && clear[rank].by_list == 0 && !holds(o.beyond, rank)) o.beyond = with(o.beyond, rank);
        there = top(o.beyond);
        o.same = here == there;
        // the surface is that of the higher one, also where the two begin at the same place and the path met the other
        uint high = max(here, there);
        if (!o.same && high != rank) spot.material = clear[high].material;
        if (!o.same) spot.inside = here == high;
    }
    uint low = min(here, there);
    o.shadow = clear[max(here, there)].shadow;
    spot.outside = clear[low].ior;
    o.tint = clear[low].tint;
    return o;
}

// Light of each color has an IOR of its own there, if either side says so. `time_wave`: of the path. `u`: for the wave of one that is white.
public void split(Subject* subject, inout Sides o, inout Spot spot, uint time_wave, float u)
{
    uint here = top(o.before), there = top(o.beyond);
    Clear* high = subject.materials.clear + max(here, there);
    Clear* low = subject.materials.clear + min(here, there);
    if (here == there || high.splits == 0.0 && low.splits == 0.0) return;
    o.wave = time_wave >> 16;
    if (o.wave == 0) o.color = one_wave(u, o.wave);
    // what the surface is made of has only one IOR, so all of it is in that of the other side
    spot.outside = (low.ior + more_for(o.wave, low.splits)) / (1.0 + more_for(o.wave, high.splits) / high.ior);
}

// A ray starts a little behind the surface it goes through, or before the one it comes off: by a part of a pixel, as no march is more exact.
// Where a glass stands on a table it would start in the wood, and one that comes off the wood in the glass. So that little way is asked for
// by itself. `a`: from the surface on, as far as where the ray would start. True: it meets `met` there, which is not what it `left`.
// `through`: the ray goes through. One that comes off something looks for what is clear only, since two solid things may well share a face.
public bool meets_at_once(Subject* subject, Asked a, uint left, bool through, uint2 in_, out Met met)
{
    Shapes* s = &subject.shapes;
    met = nothing(a.far);
    float3 from = a.from + a.way * a.near, to = a.from + a.way * a.far;
    float3 more = a.far - a.near, low = min(from, to) - more, high = max(from, to) + more;
    // the clear ones are in one list, and all of them in their pages
    uint pages = through ? s.pages_many : 1;
    for (uint i = 0, n = 0, page = 0; page < pages && i < BOXES_MOST; i++)
    {
        looks++;
        Page* p = s.pages + page;
        uint many = through ? p.nodes_many : s.clear_many;
        if (n >= many) { page++; n = 0; continue; }
        // there may be a thousand pages, so those that are somewhere else don't count against the most it looks at
        if (through && n == 0 && (any(high < p.low) || any(low > p.high))) { page++; i--; continue; }
        Node* node = (through ? p.nodes : s.clear_nodes) + n;
        uint thing = node.thing;
        if (through && thing != NONE) thing |= page << IN_PAGE;
        bool outside = any(high < node.low) || any(low > node.high);
        if (!outside && thing != NONE && !is_there(s, thing, a.time)) outside = true;
        n = !outside && thing == NONE ? n + 1 : node.past;
        if (outside || thing == NONE || thing == left) continue;
        Thing t = thing_at(s, thing, a.time);
        uint rank = rank_of(subject, thing, t.material), at = 0;
        if (rank == AIR ? !through : holds(in_, rank)) continue;
        if (is_plain(t.form.kind))
        {
            meet_plain(subject, thing, a, met, at, PLAIN_BOXES);
            continue;
        }
        float reached = 0.0;
        Marched m = meet_thing(s, thing, a, met.far, reached, MARCH_LOOKS, MARCH_SOLIDS);
        if (m.how == MET && is_nearer(m.far, thing, met)) met = { m.far, page_of(thing), thing, 0, m.step };
    }
    return met.thing != NONE;
}

// What gets through a surface by going straight on, as if it bent nothing: for a shadow ray that came `in_`, and is beyond it then.
public float3 straight_through(Subject* subject, inout uint2 in_, Spot spot)
{
    uint rank = rank_of(subject, spot.met.thing, spot.material);
    Sides sides = sides_of(subject, in_, false, 0.0, spot);
    in_ = sides.beyond;
    // what has an open side has no inside, and is seen as it is from its front
    Clear* one = subject.materials.clear + (rank == AIR ? subject.materials.all[spot.material].rank : max(top(sides.before), top(sides.beyond)));
    if (sides.same) return 1.0;
    float step = one.ior / spot.outside;
    return one.much * one.tint * sides.tint * (1.0 - dielectric(saturate(dot(spot.up, spot.eye)), max(step, 1.0 / step)).x);
}
