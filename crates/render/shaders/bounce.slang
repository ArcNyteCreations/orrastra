// SPDX-License-Identifier: GPL-3.0-or-later
// A path from one surface to the next: find what it meets, then see what that does with light. Between the two there is nothing but the
// columns of the hit, so they can be two programs with a queue between them whenever that is quicker.
module bounce;
import table;
import recipe;
import random;
import cost;
import paths;
import shapes;
import subject;
import forms;
import walk;
import records;
import material;
import values;
import probes;
import light;
import camera;
import engine;

public Asked asked(Path p)
{
    float2 wide = unpack_wide(p.wide);
    return { p.from, unpack_way(p.way), p.near, p.far, wide.x, wide.y, float(p.time_wave & 0xffff) / 65535.0, false, (p.sample_state & ASKS) != 0 };
}

public void found(inout Path p, Met m)
{
    p.far = m.far;
    p.page = m.page; p.thing = m.thing; p.box = m.box; p.step = m.step;
}

// True when it is known what the path meets.
public bool find<W : IWalk>(Engine* e, inout Path p)
{
    Met met;
    Stand stand;
    bool done = W.meet(&e.subject, asked(p), met, stand);
    found(p, met);
    p.at = stand.at;
    p.reached = stand.reached;
    p.sample_state |= (done ? FOUND : WALKS) | (began_inside ? INSIDE : 0);
    return done;
}

public static const uint GOES_ON = 0, ENDS = 1, STOPS = 2;   // STOPS: it is in the queue for slow rays

Spot spot_of(Shapes* s, Asked a, Met met, uint bounce, uint history, float pick)
{
    Touched t = touched(s, a, met);
    Spot spot;
    spot.at = t.at;
    spot.own = t.own;
    spot.inside = dot(t.up, a.way) > 0.0;
    spot.up = spot.inside ? -t.up : t.up;
    spot.eye = -a.way;
    spot.wide = a.wide + a.grows * met.far;
    spot.off = t.off;
    spot.time = a.time;
    spot.seen = bounce == 0 && !a.any;
    spot.shadow = a.any;
    spot.bounce = bounce;
    spot.history = history;
    spot.pick = pick;
    spot.part = t.part;
    spot.met = met;
    spot.material = material_of(s, met);
    return spot;
}

// For a ray without numbers of its own: from where it began and how far it came, so the same ray always gets the same.
float pick_of(Asked a, Met met) { return float(mix(asuint(a.from.x) ^ mix(asuint(a.from.y) ^ asuint(a.from.z), asuint(met.far)))) * 2.3283064e-10; }

// A shadow ray met something that lets light through: what is left of it goes on from there. False: nothing is.
public bool goes_through(Subject* s, inout Asked a, Met met, uint bounce, uint history, inout float3 light)
{
    Spot spot = spot_of(&s.shapes, a, met, bounce, history, pick_of(a, met));
    light *= lets_through(&s.shapes, s.materials, spot);
    a.from = start_of(spot, a.way);
    a.far -= met.far;
    a.asks = true;
    a.wide = unpack_wide(pack_wide(float2(spot.wide, a.grows))).x;
    return any(light > 0.0);
}

static const uint PANES = 4;         // that a shadow ray goes through at once. For more it gets in line with the slow ones
static const uint PASSES_MOST = 1000; // surfaces that a path goes straight through

// What a path does with what it met. When it goes on, it is the path to the next surface.
public uint shade<W : IWalk>(Engine* e, uint path, inout Path p)
{
    Shapes* s = &e.subject.shapes;
    Lights* lights = e.subject.lights;
    uint sample = sample_of(p.sample_state), bounce = bounce_of(p.sample_state);
    uint passed = p.history & PASSES;
    // What starts on a surface that was seen from outside of everything is outside as well, unless it goes through. From then on all rays of the
    // path ask, since one can start inside of a thing by less than is told apart
    bool first = bounce == 0 && passed == 0, asks = (p.sample_state & (first ? INSIDE : ASKS)) != 0;
    uint2 pixel = pixel_of(p.pixel);
    Chance chance = chance_at(e, pixel, sample);
    Asked a = asked(p);
    Given* given = e.pixels.given + place_of(e, p.pixel);
    bool gives_out = sample == 0 && first;
    uint turn = turn_at(bounce, passed);
    if (p.thing == NONE)
    {
        if (gives_out) { *given = {}; given.thing = NONE; given.material = NONE; }
        float3 lamps = from_lamps(lights, a.way) * weigh(p.chance, lamp_chance(lights, p.from, unpack_way16(p.left), a.way));
        give(e, p.pixel, sample, bounce, bounce < 2 ? DIRECT : BOUNCED, p.through * (from_sky(lights, a.way) + lamps));
        return ENDS;
    }
    InterlockedAdd(e.counts.bounces, 1);
    float2 which = chance.two(turn, WHICH_LAMP);
    Spot spot = spot_of(s, a, { p.far, p.page, p.thing, p.box, p.step }, bounce, p.history, which.y);
    Surface surface = surface_at<true>(s, e.subject.materials, spot);
    if (gives_out)
    {
        Looks looks_ = given_of(surface, spot);
        given.depth = on_picture(e.view, spot.at).z;
        given.facing = pack_way16(spot.up);
        given.color = pack_color(looks_.color);
        given.shine = pack_color(looks_.shine);
        uint2 shift = uint2(chance.two(0, IN_PIXEL) * 255.0 + 0.5);
        given.rough_shift = uint(looks_.rough * 255.0) | (shift.x << 16) | (shift.y << 24);
        given.moved = 0;
        given.thing = s.things[p.thing].id;
        given.material = spot.material;
    }
    uint wide = pack_wide(float2(spot.wide, a.grows)), sum = bounce == 0 ? DIRECT : BOUNCED;

    ShadowRay shadow = {};
    Met in_way = nothing(ENDLESS);
    bool stops = false;
    Asks lamp = ask_lamp(lights, spot.at, spot.up, which.x, chance.two(turn, ON_LAMP));
    Light given_on = gives(surface, spot, lamp.to);
    float3 light = p.through * given_on.light * lamp.light * weigh(lamp.chance, given_on.chance);
    float3 glow = p.through * glows(surface, spot);
    if (any(glow > 0.0)) give(e, p.pixel, sample, bounce, sum, glow);
    // The next way is chosen before the lamp is asked: nothing of the surface, which is a lot, has to be kept while that ray is followed. It
    // would take so much of a card's registers that all rays get slower.
    float2 layer = chance.two(turn, WHICH_LAYER);
    Way way = goes_on(surface, spot, chance.two(turn, WHICH_WAY), layer.x);
    if (any(light > 0.0))
    {
        InterlockedAdd(e.counts.shadows, 1);
        Stand stand;
        // rounded as the ray is when it is kept, so it is the same one whether it is done at once or later
        float2 kept = unpack_wide(wide);
        Asked b = { start_of(spot, lamp.to), unpack_way(pack_way(lamp.to)), 0.0, lamp.far, kept.x, kept.y, a.time, true, asks || dot(spot.up, lamp.to) < 0.0 };
        bool known = false;
        for (uint i = 0; i < PANES; i++)
        {
            known = W.meet(&e.subject, b, in_way, stand);
            if (!known || in_way.thing == NONE) break;
            if (!goes_through(&e.subject, b, in_way, bounce, p.history, light)) { light = 0.0; break; }
            known = false;
            in_way = nothing(b.far);
            stand = START;
        }
        if (!known && any(light > 0.0))
        {
            stops = true;
            shadow.pixel = p.pixel;
            shadow.sample_sum = sample | (bounce << 18) | (sum << 24) | (b.asks ? ASKS : 0);
            shadow.from = b.from;
            shadow.way = pack_way(lamp.to);
            shadow.far = b.far;
            shadow.light = light;
            shadow.lamp = lamp.lamp;
            shadow.wide = pack_wide(float2(b.wide, b.grows));
            shadow.time_wave = p.time_wave;
            shadow.history = p.history;
            shadow.at = stand.at;
            shadow.reached = stand.reached;
        }
        else give(e, p.pixel, sample, bounce, sum, light);
    }

    p.through *= way.share;
    float most = max(p.through.x, max(p.through.y, p.through.z));
    bool ends = (way.straight ? passed + 1 >= PASSES_MOST : bounce + 1 >= e.bounces_most) || !(most > 0.0);
    if (!ends && bounce >= 2)
    {
        // a path that carries little ends early, and those that go on make up for it
        float stays = min(most, 0.95);
        ends = layer.y >= stays;
        p.through /= stays;
    }
    if (way.straight)
    {
        // the same ray, from behind the surface on. What it left and with which chance stays true for the lamps it may run into
        p.near = p.far + spot.off / max(abs(dot(spot.up, spot.eye)), 0.1);
        p.history++;
        p.sample_state = sample | (bounce << 18) | ASKS;
    }
    else
    {
        p.sample_state = sample | ((bounce + 1) << 18) | (asks || dot(spot.up, way.to) < 0.0 ? ASKS : 0);
        p.from = start_of(spot, way.to);
        p.way = pack_way(way.to);
        p.near = 0.0;
        p.wide = wide;
        p.chance = way.chance;
        p.left = pack_way16(spot.up);
        p.history = after(p.history, way.was);
    }
    found(p, nothing(ENDLESS));
    if (!stops) return ends ? ENDS : GOES_ON;
    // the hit's columns are free until the path itself is asked again: they keep what the shadow ray found so far
    found(p, in_way);
    e.shadows[path] = shadow;
    p.sample_state |= SHADOW | (ends ? LAST : 0);
    return STOPS;
}

// Brings one path to its next surface.
public void one_bounce<W : IWalk>(Told told, uint i)
{
    Engine* e = told.engine;
    scene_there = &e.subject;
    seen_by = &e.view;
    if (i >= e.counts.bounce_many) return;
    uint path = e.ready[in_ring(e, e.counts.bounce_from + i)];
    if (e.counts.spent > told.spent_most) { put_ready(e, path); return; }
    Path p = e.paths[path];
    uint next = STOPS;
    if ((p.sample_state & FOUND) != 0 || find<W>(e, p))
    {
        next = shade<W>(e, path, p);
        if (next == STOPS) InterlockedAdd(e.counts.slowed_shadows, 1);
    }
    else InterlockedAdd(e.counts.slowed, 1);
    InterlockedAdd(e.counts.spent, spent());
    if (next == ENDS) { end(e, path, p.pixel); return; }
    e.paths[path] = p;
    if (next == STOPS) put_slow(e, path);
    else put_ready(e, path);
}

// A first picture at once: what each pixel sees, by the light of the sky and the sun without shadows.
public void one_glance<W : IWalk>(Told told, uint2 at)
{
    Engine* e = told.engine;
    scene_there = &e.subject;
    seen_by = &e.view;
    at.y += told.rows.x;
    if (any(at >= e.pixels.size)) return;
    Subject* s = &e.subject;
    float share;
    Asked a = camera_ray(e.view, at, 0.5, 0.5, 0.0, share);
    Met met;
    Stand stand;
    W.meet(s, a, met, stand);
    Lights* lights = e.subject.lights;
    float3 light = from_sky(lights, a.way);
    if (met.thing != NONE)
    {
        Spot spot = spot_of(&s.shapes, a, met, 0, 0, pick_of(a, met));
        Surface surface = surface_at<false>(&s.shapes, e.subject.materials, spot);
        Looks looks_ = given_of(surface, spot);
        light = glows(surface, spot) + (looks_.color + looks_.shine) * light * (0.4 + 0.2 * spot.up.z)
            + looks_.color * lights.sunlight * (max(dot(spot.up, lights.sun), 0.0) / PI);
    }
    pictures[e.picture][at] = float4(light * share, 1.0);
}
