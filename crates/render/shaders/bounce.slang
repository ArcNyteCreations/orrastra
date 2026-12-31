// SPDX-License-Identifier: GPL-3.0-or-later
// A path from one surface to the next: find what it meets, then see what that does with light. Between the two there is nothing but the
// columns of the hit, so they can be two programs with a queue between them whenever that is quicker.
module bounce;
import table;
import field;
import random;
import paths;
import subject;
import forms;
import walk;
import material;
import light;
import camera;
import engine;

public Asked asked(Path p)
{
    float2 wide = unpack_wide(p.wide);
    return { p.from, unpack_way(p.way), p.near, p.far, wide.x, wide.y, float(p.time_wave & 0xffff) / 65535.0, false };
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
    p.sample_state |= done ? FOUND : WALKS;
    return done;
}

public static const uint GOES_ON = 0, ENDS = 1, STOPS = 2;   // STOPS: it is in the queue for slow rays

// What a path does with what it met. When it goes on, it is the path to the next surface.
public uint shade<W : IWalk>(Engine* e, uint path, inout Path p)
{
    Subject* s = &e.subject;
    uint sample = sample_of(p.sample_state), bounce = bounce_of(p.sample_state);
    uint2 pixel = pixel_of(p.pixel);
    Chance chance = chance_of(pixel, sample, e.seed);
    Asked a = asked(p);
    Given* given = e.pixels.given + place_of(e, p.pixel);
    bool gives_out = sample == 0 && bounce == 0;
    if (p.thing == NONE)
    {
        if (gives_out) { *given = {}; given.thing = NONE; given.material = NONE; }
        give(e, p.pixel, sample, bounce, bounce < 2 ? DIRECT : BOUNCED, p.through * from_sky(s, a.way));
        return ENDS;
    }
    InterlockedAdd(e.counts.bounces, 1);
    Touched t = touched(s, a, { p.far, p.page, p.thing, p.box, p.step });
    Spot spot;
    spot.at = t.at;
    spot.own = t.own;
    spot.up = dot(t.up, a.way) > 0.0 ? -t.up : t.up;
    spot.eye = -a.way;
    spot.wide = a.wide + a.grows * p.far;
    spot.material = s.things[p.thing].material;
    spot.thing = p.thing;
    spot.time = a.time;
    spot.inside = dot(t.up, a.way) > 0.0;
    spot.first = bounce == 0;
    Surface surface = surface_at(s, spot);
    if (gives_out)
    {
        given.depth = dot(t.at - e.view.at, -e.view.back);
        given.facing = pack_way16(spot.up);
        given.color = pack_color(looks_like(surface).rgb);
        given.shine = 0;
        uint2 shift = uint2(chance.two(0, IN_PIXEL) * 255.0 + 0.5);
        given.rough_shift = uint(looks_like(surface).w * 255.0) | (shift.x << 16) | (shift.y << 24);
        given.moved = 0;
        given.thing = s.things[p.thing].id;
        given.material = spot.material;
    }
    // where rays start from here, clear of the surface
    float3 from = t.at + spot.up * t.off;
    uint wide = pack_wide(float2(spot.wide, a.grows));

    ShadowRay shadow = {};
    bool asks = false, stops = false;
    Asks lamp = ask_lamp(s, spot, chance.two(bounce, WHICH_LAMP).x, chance.two(bounce, ON_LAMP));
    float3 light = p.through * gives(surface, spot, lamp.to).light * lamp.light;
    if (any(light > 0.0))
    {
        asks = true;
        InterlockedAdd(e.counts.shadows, 1);
        uint sum = bounce == 0 ? DIRECT : BOUNCED;
        Met met;
        Stand stand;
        Asked b = { from, lamp.to, 0.0, lamp.far, spot.wide, a.grows, a.time, true };
        if (!W.meet(s, b, met, stand))
        {
            stops = true;
            shadow.pixel = p.pixel;
            shadow.sample_sum = sample | (bounce << 18) | (sum << 24);
            shadow.from = from;
            shadow.way = pack_way(lamp.to);
            shadow.far = lamp.far;
            shadow.light = light;
            shadow.lamp = lamp.lamp;
            shadow.wide = wide;
            shadow.time_wave = p.time_wave;
            shadow.at = stand.at;
            shadow.reached = stand.reached;
        }
        else if (met.thing == NONE) give(e, p.pixel, sample, bounce, sum, light);
    }

    float2 layer = chance.two(bounce, WHICH_LAYER);
    Way way = goes_on(surface, spot, chance.two(bounce, WHICH_WAY), layer.x);
    p.through *= way.share;
    float most = max(p.through.x, max(p.through.y, p.through.z));
    bool ends = bounce + 1 >= e.bounces_most || !(most > 0.0);
    if (!ends && bounce >= 2)
    {
        // a path that carries little ends early, and those that go on make up for it
        float stays = min(most, 0.95);
        ends = layer.y >= stays;
        p.through /= stays;
    }
    p.sample_state = sample | ((bounce + 1) << 18);
    p.from = from;
    p.way = pack_way(way.to);
    p.near = 0.0;
    p.far = ENDLESS;
    p.wide = wide;
    p.chance = way.chance;
    p.left = pack_way16(spot.up);
    p.thing = NONE;
    if (!stops) return ends ? ENDS : GOES_ON;
    e.shadows[path] = shadow;
    p.sample_state |= SHADOW | (ends ? LAST : 0);
    return STOPS;
}

// Brings one path to its next surface, or the next few.
public void one_bounce<W : IWalk>(Told told, uint i)
{
    Engine* e = told.engine;
    if (i >= e.counts.bounce_many) return;
    uint path = e.ready[in_ring(e, e.counts.bounce_from + i)];
    if (e.counts.spent > told.spent_most) { put_ready(e, path); return; }
    Path p = e.paths[path];
    uint next = GOES_ON;
    for (uint k = 0; k < told.at_once && next == GOES_ON && spent() < 8 * MARCH_SOLIDS; k++)
    {
        if ((p.sample_state & FOUND) == 0 && !find<W>(e, p))
        {
            InterlockedAdd(e.counts.slowed, 1);
            next = STOPS;
            break;
        }
        next = shade<W>(e, path, p);
        if (next == STOPS) InterlockedAdd(e.counts.slowed_shadows, 1);
    }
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
    at.y += told.rows.x;
    if (any(at >= e.pixels.size)) return;
    Subject* s = &e.subject;
    Asked a = camera_ray(e.view, e.pixels.size, at, 0.5, 0.0);
    Met met;
    Stand stand;
    W.meet(s, a, met, stand);
    float3 light = from_sky(s, a.way);
    if (met.thing != NONE)
    {
        Touched t = touched(s, a, met);
        float3 up = dot(t.up, a.way) > 0.0 ? -t.up : t.up;
        Spot spot = { t.at, t.own, up, -a.way, a.wide + a.grows * met.far, s.things[met.thing].material, met.thing, a.time, dot(t.up, a.way) > 0.0, true };
        Surface surface = surface_at(s, spot);
        light = looks_like(surface).rgb * light * (0.4 + 0.2 * up.z) + gives(surface, spot, s.sun).light * s.sunlight;
    }
    pictures[e.picture][at] = float4(light, 1.0);
}
