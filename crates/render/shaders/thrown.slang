// SPDX-License-Identifier: GPL-3.0-or-later
// The bright patterns that glass and mirrors throw. A path from the eye would have to run into a lamp behind the glass by chance, and a
// small lamp is hardly ever met. So chosen lamps send light out themselves, through chosen things, and where it falls on something that the
// camera sees at once, it goes to that pixel, and so does what that place throws on. Paths from the eye leave just this light out (`GATHERED` in bounce.slang), so it counts once,
// and all else is theirs: what is seen of a pattern in a mirror or through glass.
module thrown;
import random;
import cost;
import paths;
import shapes;
import records;
import subject;
import forms;
import walk;
import material;
import inside;
import values;
import probes;
import lamps;
import light;
import camera;
import engine;
import bounce;
import smoke;

// A line through a box, from the lamp on. `at`: where it comes in, or out where the lamp stands inside. Returns how likely a place there is
// taken, for each square meter across the line; 0 where it misses.
float on_box(Aim* aim, float3 lamp, float3 way, bool is_sun, out float3 at)
{
    float3 over = 1.0 / select(abs(way) < 1.0e-9, float3(1.0e-9), way), one = (aim.low - lamp) * over, two = (aim.high - lamp) * over;
    float3 n = min(one, two), x = max(one, two), size = aim.high - aim.low;
    float enter = max(n.x, max(n.y, n.z)), leave = min(x.x, min(x.y, x.z));
    bool from_in = !is_sun && enter <= 0.0;
    at = lamp + way * (from_in ? leave : enter);
    if (enter > leave || leave <= 0.0 && !is_sun) return 0.0;
    float3 side = from_in ? x : n;
    float end = from_in ? leave : enter;
    float slant = abs(side.x == end ? way.x : side.y == end ? way.y : way.z);
    return 1.0 / (2.0 * (size.x * size.y + size.y * size.z + size.z * size.x) * max(slant, 1.0e-6));
}

// A place anywhere on a box.
float3 somewhere_on(Aim* aim, float which, float2 u)
{
    float3 size = aim.high - aim.low, sides = { size.y * size.z, size.z * size.x, size.x * size.y };
    which *= 2.0 * (sides.x + sides.y + sides.z);
    bool high = which >= sides.x + sides.y + sides.z;
    if (high) which -= sides.x + sides.y + sides.z;
    uint k = which < sides.x ? 0 : which < sides.x + sides.y ? 1 : 2;
    float3 p = 0.0;
    p[k] = high ? 1.0 : 0.0;
    p[(k + 1) % 3] = u.x;
    p[(k + 2) % 3] = u.y;
    return aim.low + p * size;
}

static const uint GOES = 256; // as many works as a path may take, until a ray is given up that nothing ends

Met met_by<W : IWalk>(Subject* s, Asked a)
{
    Met met;
    Stand stand;
    bool done = W.meet(s, a, met, stand);
    // in one walk: asked for again and again, Mesa's driver for no card reads from nowhere once no ray is left
    if (!done) done = walk(s, a, met, stand, 512 * GOES, 2 * MARCH_SOLIDS * GOES);
    return done ? met : nothing(a.far);
}

// Where the light fell last, until the ray from the eye to that place is asked.
struct Fell { bool waits; float3 light, color, way; Spot spot; uint2 on_top, below; float takes; uint2 pixel; uint bounce; };

// The ray of the eye to where light fell. It has no length where no pixel shows that place.
Asked fell_to(Engine* e, inout Fell fell, View view, float2 lens, float time, out float share)
{
    share = 0.0;
    Asked a = {};
    float3 at = fell.spot.at, p = where_on(view, at, lens);
    if (!(p.z > 0.0) || any(p.xy < 0.0) || any(p.xy >= float2(e.pixels.size))) return a;
    fell.pixel = uint2(p.xy);
    a = camera_ray(view, fell.pixel, p.xy - float2(fell.pixel), lens, time, share);
    // how much of the picture a piece of what faces the camera there takes up
    float h = 1.0e-3 * length(at - a.from);
    float3 x = normalize(cross(a.way, abs(a.way.x) < 0.7 ? float3(1, 0, 0) : float3(0, 1, 0))) * h, y = cross(a.way, x);
    float2 by_x = where_on(view, at + x, lens).xy - where_on(view, at - x, lens).xy;
    float2 by_y = where_on(view, at + y, lens).xy - where_on(view, at - y, lens).xy;
    fell.takes = abs(by_x.x * by_y.y - by_x.y * by_y.x) / (4.0 * h * h);
    return a;
}

public void one_throw<W : IWalk>(Told told, uint i)
{
    Engine* e = told.engine;
    scene_there = &e.subject;
    seen_by = &e.view;
    if (i >= e.counts.throw_many) return;
    Subject* s = &e.subject;
    Lights* lights = s.lights;
    uint many = throws_of(e);
    uint64_t number = e.counts.throw_first + i;
    uint sample = uint(number / many), place = uint(number % many);
    // beside the numbers of all pixels
    Chance chance = chance_of(uint2(place & 0xffff, 0xffff - (place >> 16)), sample, e.seed + 1);
    float time = time_of(e.shutter, &e.view, 0, 0.0, chance.two(0, IN_SHUTTER).x);
    View view = view_at(&e.view, time);
    float2 lens = chance.two(0, IN_LENS);

    float2 which = chance.two(0, WHICH_LAMP);
    uint n = 0;
    while (n + 1 < e.aims_many && which.x >= e.aims[n].upto) n++;
    Aim* aim = e.aims + n;
    OneLamp lamp = lamp_at(lights, aim.lamp, time);
    float3 at = somewhere_on(aim, which.y, chance.two(0, IN_PIXEL));
    Sent from = ask_one(lamp, at, chance.two(0, ON_LAMP));
    from.light *= through(lamp, at, from.to, from.far);
    if (!any(from.light > 0.0)) return;
    bool is_sun = aim.lamp < lights.suns_many;
    float3 way = -from.to;
    // the light of a sun starts before everything
    float3 low = ENDLESS, high = -ENDLESS;
    for (uint k = 0; is_sun && k < s.shapes.pages_many; k++)
    {
        low = min(low, s.shapes.pages[k].low);
        high = max(high, s.shapes.pages[k].high);
    }
    float far = is_sun ? distance(at, 0.5 * (low + high)) + length(high - low) : from.far;
    float3 start = at + from.to * far;
    // this line may have been chosen by every box that the lamp is sent through
    float likely = 0.0;
    for (uint k = 0; k < e.aims_many; k++)
    {
        Aim* one = e.aims + k;
        if (one.lamp != aim.lamp) continue;
        float3 there;
        float chance_there = on_box(one, start, way, is_sun, there);
        if (k == n && distance(there, at) > 1.0e-3 * length(aim.high - aim.low)) return; // the line comes in somewhere else
        if (chance_there > 0.0) likely += one.share * chance_there * (is_sun ? from.chance : hit(lamp, there, from.to).chance);
    }
    if (!(likely > 0.0)) return;

    Path p = {};
    p.through = from.light / (likely * float(many));
    p.from = start;
    p.way = pack_way(way);
    p.near = 1.0e-4 * far;
    p.far = ENDLESS;
    // finer than a pixel, as a pattern shows when a ray is a little off
    p.wide = pack_wide(float2(max(0.25 * view.grows * (view.kind == FLAT ? 1.0 : distance(view.at, at)), 1.0e-5), 0.0));
    p.time_wave = uint(time * 65535.0);
    p.sample_state = ASKS;
    p.thing = NONE;
    uint bounce = 0, passed = 0;
    float full = max(p.through.x, max(p.through.y, p.through.z));
    Fell fell = {};
    bool ends = false;
    float dense = 0.0; // the IOR of what the lamp is in
    // Paths and looks from the eye take turns, so what follows a ray and what works a surface out are in here once: both are long
    for (uint k = 0; k < 2 * PASSES_MOST && (fell.waits || !ends); k++)
    {
        bool looks_ = fell.waits;
        uint turn = turn_at(bounce, passed);
        float share = 1.0;
        Asked a;
        if (looks_) a = fell_to(e, fell, view, lens, time, share);
        else a = asked(p);
        fell.waits = false;
        if (looks_ && !(share > 0.0)) continue;
        Met met = { p.far, p.page, p.thing, p.box, p.step };
        if (looks_ || (p.sample_state & FOUND) == 0) met = met_by<W>(s, a);
        if (!looks_)
        {
            found(p, met);
            a.far = met.far;
            ends = !any(p.through > 0.0);
            if (ends) continue;
            // (light that smoke scatters on its way is not sent on)
            if (THERE_IS_SMOKE) p.through *= left_by(s.air, a.from + a.way * a.near, a.way, a.far - a.near, mix(i, k) ^ mix(sample));
            if (on_the_way(s, p, a, chance, turn)) { passed++; continue; }
        }
        // the camera has to see the same thing
        if (met.thing == NONE || looks_ && met.thing != fell.spot.met.thing) { ends |= !looks_; continue; }
        Chance mine = looks_ ? chance_at(e, fell.pixel, sample) : chance;
        Spot spot = spot_of(&s.shapes, a, met, looks_ ? 0 : bounce, 0, mine.two(looks_ ? fell.bounce : turn, WHICH_LAMP).y);
        Sides sides = {};
        if (looks_)
        {
            // and the same place of it, and sees it as its own paths do
            Spot there = fell.spot;
            if (distance(spot.at, there.at) > 4.0 * (spot.off + there.off) / max(abs(dot(spot.up, a.way)), 0.1)) continue;
            spot.material = there.material;
            spot.outside = there.outside;
            spot.inside = dot(spot.up, there.up) > 0.0 ? there.inside : !there.inside;
        }
        else
        {
            sides = sides_of(s, p.inside, false, 0.0, spot);
            p.inside = sides.same ? sides.beyond : sides.before;
            if (dense == 0.0) dense = s.materials.clear[top(sides.before)].ior;
        }
        Little way_there = {};
        if (sides.same)
        {
            way_there = goes_straight(s, p, spot);
            passed++;
        }
        else
        {
            if (!looks_) split(s, sides, spot, p.time_wave, chance.two(turn + ON_THE_WAY, ON_LAMP).x);
            Surface surface = surface_at<THERE_ARE_PROBES>(&s.shapes, s.materials, spot);
            if (looks_)
            {
                float comes = abs(dot(spot.up, fell.way));
                if (comes < 1.0e-4) continue;
                float3 seen = gives(surface, spot, -fell.way, 1.0).light;
                bool behind = dot(spot.up, fell.way) > 0.0; // the light comes from the other side
                seen *= left_of(s, behind ? fell.below : fell.on_top, met.far - a.near);
                if (THERE_IS_SMOKE) seen *= left_by(s.air, a.from, a.way, met.far, mix(i, k) ^ mix(sample));
                if (behind) seen *= fell.color * s.materials.clear[min(top(fell.on_top), top(fell.below))].tint;
                // a tile that is clean has all its samples, and light that belongs to later ones would be too much
                if (uint64_t(e.finish) != 0 && sample >= e.finish.tiles[tile_of(e.finish, fell.pixel)].until) continue;
                Of of = {};
                if (THERE_ARE_KINDS) of = off_first(split_of(surface, spot, -fell.way, 1.0, gives(surface, spot, -fell.way, 1.0).light));
                of.split.again = true;
                give(e, fell.pixel.x | (fell.pixel.y << 16), sample, fell.bounce, BOUNCED,
                    fell.light * seen * (abs(dot(spot.up, a.way)) / comes * fell.takes * share), of, SENT_MOST);
                continue;
            }
            // Light is bundled closer in what is denser. Paths from the eye leave that out, as Cycles does, so a lake is as bright as the air
            // above it, and what is sent has to be as bright as what they find
            float closer = dense / s.materials.clear[top(sides.before)].ior;
            if (bounce > 0) fell = { true, p.through * (closer * closer), sides.color, a.way, spot, sides.before, sides.beyond, 0.0, 0, bounce };
            bool scatters = kept(&s.shapes, met.thing).throws == 0;
            ends = bounce + 1 >= e.bounces_most;
            if (ends) continue;
            float2 layer = chance.two(turn, WHICH_LAYER);
            Way goes = goes_on(surface, spot, chance.two(turn, WHICH_WAY), layer.x);
            goes_off(s, p, spot, sides, goes, a);
            // behind the pattern a path that carries little ends early, and those that go on make up for it
            float stays = scatters ? min(max(p.through.x, max(p.through.y, p.through.z)) / full, 0.95) : 1.0;
            ends = !(layer.y < stays) || scatters && bounce == 0 && !goes.straight;
            if (ends) continue;
            p.through /= stays;
            if (goes.straight)
            {
                way_there = goes_straight(s, p, spot);
                passed++;
            }
            else
            {
                bounce++;
                p.sample_state = (bounce << 18) | ASKS;
                way_there = little(spot, spot.at, 0.0, goes.to, dot(spot.up, goes.to) < 0.0);
            }
        }
        found(p, nothing(ENDLESS));
        sent(s, p, way_there);
    }
    InterlockedAdd(e.counts.spent, spent());
}
