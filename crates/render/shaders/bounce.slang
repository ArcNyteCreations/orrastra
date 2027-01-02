// SPDX-License-Identifier: GPL-3.0-or-later
// A path from one surface to the next: find what it meets, then see what that does with light. Between the two there is nothing but the
// columns of the hit. The ray to the lamp that a surface asks is not followed here: `shadow.slang` does that right after, for the same
// paths. In one program with the rest a real card followed a quarter fewer paths.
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
import inside;
import values;
import probes;
import light;
import camera;
import engine;
import smoke;
import fog;
import under;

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

public Spot spot_of(Shapes* s, Asked a, Met met, uint bounce, uint history, float pick)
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
    spot.least_alpha = 0.0;
    spot.part = t.part;
    spot.met = met;
    spot.material = material_of(s, met);
    spot.outside = 1.0;
    spot.deep = false;
    return spot;
}

// Whether a ray meets a thing from inside. Not of one that is clear.
bool is_inside(Subject* s, Asked a, Met met)
{
    return dot(touched(&s.shapes, a, met).up, a.way) > 0.0 && rank_of(s, met.thing, material_of(&s.shapes, met)) == AIR;
}

// For a ray without numbers of its own: from where it began and how far it came, so the same ray always gets the same.
float pick_of(Asked a, Met met) { return float(mix(asuint(a.from.x) ^ mix(asuint(a.from.y) ^ asuint(a.from.z), asuint(met.far)))) * 2.3283064e-10; }

// How far a ray comes until it is as far from the surface it starts on as it has to be.
public float clear_after(Spot spot, float3 way) { return spot.off / max(abs(dot(spot.up, way)), 0.1); }

// What the clear thing that a ray starts in takes on that little way, which no ray goes.
float3 left_before(Subject* s, uint2 in_, Spot spot, float3 way) { return exp(-s.materials.clear[top(in_)].lost * clear_after(spot, way)); }

// What a shadow ray keeps on its way through glass: see ShadowRay.
public struct Glassy { public uint2 inside; public float times; };

// A shadow ray met something that lets light through: what is left of it goes on from there. False: nothing is.
public bool goes_through(Subject* s, inout Asked a, Met met, uint bounce, uint history, inout float3 light, inout Glassy glassy)
{
    Spot spot = spot_of(&s.shapes, a, met, bounce, history, pick_of(a, met));
    bool any_straight = THERE_IS_GLASS && s.materials.straight != 0;
    bool straight = any_straight && (s.materials.all[spot.material].flags & STRAIGHT_SHADOWS) != 0;
    if (any_straight)
    {
        light *= left_of(s, glassy.inside, met.far);
        if (straight) light *= straight_through(s, glassy.inside, spot) * glassy.times;
        if (straight) glassy.times = 1.0;
        light *= left_before(s, glassy.inside, spot, a.way);
    }
    if (!straight) light *= lets_through(&s.shapes, s.materials, spot);
    a.from = start_of(spot, a.way);
    a.far -= met.far;
    a.asks = true;
    a.wide = unpack_wide(pack_wide(float2(spot.wide, a.grows))).x;
    return any(light > 0.0);
}

// What is left of a shadow ray's light on the last stretch, to the lamp.
public float3 arrives_by(Subject* s, Glassy glassy, float far) { return THERE_IS_GLASS && s.materials.straight != 0 ? left_of(s, glassy.inside, far) : 1.0; }

public static const uint PASSES_MOST = 1000; // surfaces that a path goes straight through

// The little way from a surface to where the next ray starts: from `near` to `far` along the path's way, counted from `from`.
public struct Little { public float3 from; public float near, far; public uint left; public bool through, there; };
public Little little(Spot spot, float3 from, float near, float3 way, bool through)
{
    return { from, near, near + clear_after(spot, way), spot.met.thing, through, true };
}

// The path starts at the end of `way`, if nothing is met before that.
public void sent(Subject* s, inout Path p, Little way)
{
    Asked a = asked(p);
    a.from = way.from;
    a.near = way.near;
    a.far = way.far;
    a.asks = false;
    Met met;
    if (!meets_at_once(s, a, way.left, way.through, p.inside, met)) return;
    p.from = way.from;
    p.near = way.near;
    p.sample_state |= FOUND;
    found(p, met);
}

// The same ray, from behind the surface on. What it left and with which chance stays true for the lamps it may run into.
public Little goes_straight(Subject* s, inout Path p, Spot spot)
{
    Little way = little(spot, p.from, p.far, spot.eye, true);
    p.near = way.far;
    if (THERE_IS_GLASS) p.through *= left_before(s, p.inside, spot, spot.eye);
    p.history++;
    p.sample_state = sample_of(p.sample_state) | (bounce_of(p.sample_state) << 18) | ASKS;
    return way;
}

// What is told of a pixel beside its light.
void give_out(Engine* e, Given* given, Spot spot, Looks looks_, Chance chance)
{
    given.depth = on_picture(e.view, spot.at).z;
    given.facing = pack_way16(spot.up);
    given.color = pack_color(looks_.color);
    given.shine = pack_color(looks_.shine);
    uint2 shift = uint2(chance.two(0, IN_PIXEL) * 255.0 + 0.5);
    given.rough_shift = uint(looks_.rough * 255.0) | (shift.x << 16) | (shift.y << 24);
    given.moved = 0;
    given.thing = id_of(&e.subject.shapes, spot.met.thing);
    given.material = spot.material;
}

// What becomes of a path in the clear thing that the ray `a` was in. True: light is scattered there, and it goes on from that place.
public bool on_the_way(Subject* s, inout Path p, Asked a, Chance chance, uint turn)
{
    Stretch o = stretch_of(s, p.inside, a, p.through, chance.two(turn + ON_THE_WAY, WHICH_LAYER), chance.two(turn + ON_THE_WAY, WHICH_WAY));
    p.through *= o.share;
    if (!o.is_scattered) return false;
    p.wide = pack_wide(float2(a.wide + a.grows * o.far, a.grows));
    p.from = a.from + a.way * o.far;
    p.way = pack_way(o.to);
    p.near = 0.0;
    p.chance = ONLY_WAY;
    p.left = pack_way16(o.to);
    p.history = after(p.history + 1, WAS_THROUGH);
    p.sample_state = sample_of(p.sample_state) | (bounce_of(p.sample_state) << 18) | ASKS;
    found(p, nothing(ENDLESS));
    return true;
}

// Sends a path off a surface, or through it, as `way` says.
public void goes_off(Subject* s, inout Path p, Spot spot, Sides sides, Way way, Asked a)
{
    p.through *= way.share;
    if (THERE_IS_GLASS && sides.is_clear && (way.straight || dot(spot.up, way.to) < 0.0))
    {
        p.inside = sides.beyond;
        if (!way.straight)
        {
            p.through *= sides.tint * sides.color;
            p.time_wave |= sides.wave << 16;
        }
    }
    if (way.straight) return;
    if (THERE_IS_GLASS) p.through *= left_before(s, p.inside, spot, way.to);
    p.from = start_of(spot, way.to);
    p.way = pack_way(way.to);
    p.near = 0.0;
    p.wide = pack_wide(float2(spot.wide, a.grows));
    p.chance = way.chance;
    p.left = pack_way16(spot.up);
    p.history = after(p.history, way.was);
}

// A number that starts a row of others, for who takes as many as chance says.
uint row_of(Chance chance, uint turn, uint what) { return asuint(chance.two(turn + IN_SMOKE, what).x) * 0x9e3779b1u ^ chance.sample ^ mix(chance.pixel.x | (chance.pixel.y << 16)); }

// What a shadow ray needs, from a place that asked a lamp.
ShadowRay to_lamp(Path p, uint sample, uint bounce, uint sum, bool asks, float3 from, Asks lamp, float3 light, uint wide)
{
    ShadowRay r = {};
    r.pixel = p.pixel;
    r.sample_sum = sample | (bounce << 18) | (sum << 24) | (asks ? ASKS : 0);
    r.from = from;
    r.way = pack_way(lamp.to);
    r.far = lamp.far;
    r.light = light;
    r.lamp = lamp.lamp;
    r.wide = wide;
    r.time_wave = p.time_wave;
    r.history = p.history;
    r.at = START.at;
    r.reached = START.reached;
    return r;
}

// A path met smoke at the end of the ray `a`: it asks a lamp from there and goes on, as from a surface that faces nowhere. That is no bounce, or thick
// white smoke would be black inside. True: `shadow` has to be followed.
bool in_smoke<L : ILamps>(Engine* e, inout Path p, Asked a, uint by, Chance chance, uint turn, out ShadowRay shadow, out bool ends)
{
    Subject* s = &e.subject;
    float3 color = s.air.color(by);
    float leans = s.air.leans(by);
    uint sample = sample_of(p.sample_state), bounce = bounce_of(p.sample_state), passed = p.history & PASSES, sum = bounce == 0 && passed == 0 ? DIRECT : BOUNCED;
    float3 at = a.from + a.way * a.far;
    p.through *= color;
    uint wide = pack_wide(float2(a.wide + a.grows * a.far, a.grows));
    shadow = {};
    Asks lamp = L.ask(s.lights, at, NOWHERE, chance.two(turn + IN_SMOKE, WHICH_LAMP).x, chance.two(turn + IN_SMOKE, ON_LAMP), a.time);
    float likely = scattered(leans, dot(a.way, lamp.to)), weight = lamp.weight(likely);
    float3 light = p.through * lamp.light * lamp.shares.x * likely * weight;
    if (any(light > 0.0) && lamp.far > 0.0) light *= left_by(s.air, at, lamp.to, lamp.far, row_of(chance, turn, IN_LENS));
    if (s.materials.straight == 0) light *= left_of(s, p.inside, lamp.far);
    bool asks_lamp = any(light > 0.0);
    if (asks_lamp && lamp.far == 0.0)
    {
        give(e, p.pixel, sample, bounce, sum, light, asked_most(sample));
        asks_lamp = false;
    }
    if (asks_lamp)
    {
        InterlockedAdd(e.counts.shadows, 1);
        shadow = to_lamp(p, sample, bounce, sum, true, at, lamp, light, wide);
        shadow.inside = p.inside;
        shadow.times = 1.0 / max(weight, 1.0e-6);
    }
    float3 to = bent(a.way, leans, chance.two(turn + IN_SMOKE, WHICH_WAY));
    p.from = at;
    p.chance = scattered(leans, dot(a.way, to));
    p.way = pack_way(to);
    p.near = 0.0;
    p.wide = wide;
    p.left = FACES_NOWHERE;
    p.history = after(p.history + 1, WAS_DIFFUSE);
    p.sum_links = (p.sum_links & ~(SHADED | THREW | CAME_OUT)) | ASKED;
    p.sample_state = sample | (bounce << 18) | ASKS;
    found(p, nothing(ENDLESS));
    float stays = min(max(p.through.x, max(p.through.y, p.through.z)), 1.0);
    ends = passed + 1 >= PASSES_MOST || !(chance.two(turn + IN_SMOKE, WHICH_LAYER).x < stays);
    if (!ends) p.through /= stays;
    return asks_lamp;
}

// What a path does with what it met. After it `p` is the path to the next surface, unless it `ends`, and `way_there` is what `sent` needs. True: `shadow` has to be followed.
bool shade<L : ILamps>(Engine* e, uint path, inout Path p, out ShadowRay shadow, out bool ends, out Little way_there)
{
    shadow = {};
    way_there = {};
    ends = true;
    Shapes* s = &e.subject.shapes;
    Lights* lights = e.subject.lights;
    uint sample = sample_of(p.sample_state), bounce = bounce_of(p.sample_state);
    uint passed = p.history & PASSES;
    // What starts on a surface that was seen from outside of everything is outside as well, unless it goes through. From then on all rays of the
    // path ask, since one can start inside of a thing by less than is told apart. So does one that comes out from under a surface, where
    // something else may touch it
    bool leaves = THERE_IS_GLASS && (p.sum_links & EMERGES) != 0;
    bool first = bounce == 0 && passed == 0 && !leaves, asks = leaves || (p.sample_state & (first ? INSIDE : ASKS)) != 0;
    uint2 pixel = pixel_of(p.pixel);
    Chance chance = chance_at(e, pixel, sample);
    Asked a = asked(p);
    Given* given = e.pixels.given + place_of(e, p.pixel);
    bool gives_out = sample == 0 && first && e.shutter.apart == 0; // else `one_learn` does
    uint turn = turn_at(bounce, passed) + (leaves ? ON_LEAVING : 0);
    // The eye itself may be inside of something. That is a go of its own: what asks is long, and would be in the program twice
    bool places_eye = THERE_IS_GLASS && first && (p.sample_state & INSIDE) != 0 && (p.sum_links & EYE_PLACED) == 0;
    // It came to what touches the wax it was in: what is on the way to that doesn't count
    bool back = THERE_IS_GLASS && (p.sum_links & TOUCHES) != 0;
    float3 through = p.through;
    uint smoke = NONE;
    // nor is there smoke inside of that, and whether it is a room around the wax instead is asked first
    bool no_smoke = THERE_IS_SMOKE && (p.sum_links & CAME_OUT) != 0 && p.thing != NONE && is_inside(&e.subject, a, { p.far, p.page, p.thing, p.box, p.step });
    if (THERE_IS_SMOKE && !places_eye && !leaves && !no_smoke)
    {
        // it may not get to what it met
        Bright bright = { 0.0, 0.0 };
        if (e.subject.air.fogs_many > 0) bright = L.bright_near(lights, e.subject.air, a, chance.two(turn + IN_SMOKE, ON_THE_RAY));
        Drift drift = drifts(e.subject.air, a, chance.two(turn + IN_SMOKE, IN_PIXEL).x, row_of(chance, turn, IN_SHUTTER), first, bright);
        a.far = drift.far;
        p.through *= drift.weight;
        smoke = drift.by;
    }
    if (THERE_IS_GLASS && !places_eye && !leaves && !back && on_the_way(&e.subject, p, a, chance, turn))
    {
        if (gives_out) { *given = {}; given.thing = NONE; given.material = NONE; }
        float most = max(p.through.x, max(p.through.y, p.through.z));
        ends = passed + 1 >= PASSES_MOST || chance.two(turn + ON_THE_WAY, WHICH_LAMP).x >= most;
        p.through /= min(most, 1.0);
        return false;
    }
    bool nothing_there = p.thing == NONE && smoke == NONE, shaded = THERE_IS_GLASS && (p.sum_links & SHADED) != 0;
    bool gathered = THERE_IS_GLASS && (p.sum_links & THREW) != 0;
    float3 lamps = L.met(lights, { p.from, facing_of(p.left), a.way, p.chance, p.history, p.near, a.far, nothing_there, a.time, gathered });
    if (shaded || leaves) lamps = 0.0;
    if (nothing_there)
    {
        if (gives_out) { *given = {}; given.thing = NONE; given.material = NONE; }
        give(e, p.pixel, sample, bounce, bounce < 2 ? DIRECT : BOUNCED, p.through * (from_sky(lights, a.way) + lamps));
        return false;
    }
    if (smoke != NONE)
    {
        if (any(lamps > 0.0)) give(e, p.pixel, sample, bounce, bounce < 2 ? DIRECT : BOUNCED, p.through * lamps);
        InterlockedAdd(e.counts.bounces, 1);
        return in_smoke<L>(e, p, a, smoke, chance, turn, shadow, ends);
    }
    float2 which = chance.two(turn, WHICH_LAMP);
    Spot spot = spot_of(s, a, { p.far, p.page, p.thing, p.box, p.step }, bounce, p.history, which.y);
    bool touches = false, asks_touch = false;
    if (THERE_IS_GLASS && (p.sum_links & CAME_OUT) != 0)
    {
        bool own = p.thing == e.unders[path].thing;
        // water or glass may end inside of what touches: that is found behind it
        bool is_clear = rank_of(&e.subject, p.thing, spot.material) != AIR;
        asks_touch = spot.inside && !is_clear && !own && !back;
        touches = spot.inside && !is_clear && (own || back);
        if (asks_touch)
        {
            p.through = through;
            p.sum_links |= UNDER | ASKS_TOUCH;
        }
        else if (!is_clear) p.sum_links &= ~(CAME_OUT | TOUCHES);
    }
    if (any(lamps > 0.0) && !places_eye && !touches && !asks_touch) give(e, p.pixel, sample, bounce, bounce < 2 ? DIRECT : BOUNCED, p.through * lamps);
    InterlockedAdd(e.counts.bounces, 1);
    if (THERE_IS_GLASS) spot.deep = e.unders != nullptr && !leaves && !spot.inside && kept(s, p.thing).form.hollow == 0;
    Sides sides = {};
    if (THERE_IS_GLASS) sides = sides_of(&e.subject, p.inside, places_eye || leaves, leaves ? spot.at + spot.up * spot.off : a.from + a.way * a.near, spot);
    // One way out for both: with one more before this, Mesa's software driver read through a null pointer
    if (places_eye || asks_touch)
    {
        if (places_eye)
        {
            p.inside = sides.beyond;
            p.sum_links |= EYE_PLACED;
        }
        ends = false;
        return false;
    }
    if (THERE_IS_GLASS) split(&e.subject, sides, spot, p.time_wave, chance.two(turn + ON_THE_WAY, ON_LAMP).x);
    if (((p.history / DIFFUSE_ONE) & 63) != 0) spot.least_alpha = e.least_alpha;
    Surface surface = surface_at<THERE_ARE_PROBES>(s, e.subject.materials, spot);
    if (touches)
    {
        // what stands on it gives back light as it does from its surface, and that goes in again right there
        Under* u = e.unders + path;
        Thing* was_in = kept(s, u.thing);
        Thing* is_in = kept(s, p.thing);
        if (p.thing != u.thing && was_in.object == is_in.object && was_in.material == is_in.material && is_in.form.hollow == 0)
        {
            // no surface is between them, so that was no bounce
            p.history -= DIFFUSE_ONE;
            p.sample_state = sample | ((bounce - 1) << 18) | ASKS;
            goes_into(u, p);
            ends = false;
            return false;
        }
        if (p.thing != u.thing) p.through *= min(surface.color + surface.shining, 1.0);
        float most = max(p.through.x, max(p.through.y, p.through.z));
        ends = bounce + 1 >= e.bounces_most || chance.two(turn, WHICH_LAYER).y >= most;
        p.through /= min(most, 1.0);
        p.sample_state = sample | ((bounce + 1) << 18) | ASKS;
        goes_back(u, p, chance.two(turn, WHICH_WAY));
        return false;
    }
    if (gives_out) give_out(e, given, spot, given_of(surface, spot), chance);
    if (THERE_IS_GLASS)
    {
        if (leaves)
        {
            surface = emerges(surface);
            sides.before = sides.beyond;
            sides.is_clear = false;
            came_out(e.unders + path, p, spot);
        }
        p.inside = sides.same ? sides.beyond : sides.before;
        if (sides.same)
        {
            way_there = goes_straight(&e.subject, p, spot);
            ends = passed + 1 >= PASSES_MOST;
            return false;
        }
        gathered = (p.sum_links & GATHERED) != 0 && kept(s, p.thing).throws != 0;
    }
    bool not_caustic = THERE_IS_GLASS && sides.is_clear && sides.shadow != CAUSTIC;
    uint wide = pack_wide(float2(spot.wide, a.grows)), sum = bounce == 0 ? DIRECT : BOUNCED;

    Asks lamp = L.ask(lights, spot.at, spot.up, which.x, chance.two(turn, ON_LAMP), a.time);
    Light given_on = gives(surface, spot, lamp.to, lamp.shares);
    // after the last bounce no path goes on that could run into a lamp
    float3 light = p.through * given_on.light * lamp.light;
    float weight = bounce + 1 >= e.bounces_most ? 1.0 : lamp.weight(given_on.chance);
    light *= weight;
    if (THERE_IS_GLASS)
    {
        bool behind = dot(spot.up, lamp.to) < 0.0;
        shadow.inside = behind ? sides.beyond : sides.before;
        shadow.times = 1.0 / max(weight, 1.0e-6);
        // where none goes straight through glass, the ray itself doesn't know of it
        if (e.subject.materials.straight == 0) light *= left_of(&e.subject, shadow.inside, lamp.far);
        light *= left_before(&e.subject, shadow.inside, spot, lamp.to);
        if (behind) light *= sides.tint * sides.color;
        if (not_caustic && (shaded || behind && (p.sum_links & ASKED) != 0)) light = 0.0;
        if (gathered && lamp.thrown) light = 0.0;
    }
    float3 glow = p.through * glows(surface, spot);
    if (any(glow > 0.0)) give(e, p.pixel, sample, bounce, sum, glow);
    if (THERE_IS_SMOKE && any(light > 0.0) && lamp.far > 0.0) light *= left_by(e.subject.air, spot.at, lamp.to, lamp.far, row_of(chance, turn, IN_LENS));
    bool asks_lamp = any(light > 0.0);
    if (asks_lamp && lamp.far == 0.0)
    {
        give(e, p.pixel, sample, bounce, sum, light, asked_most(sample)); // nothing can be in its way
        asks_lamp = false;
    }
    if (asks_lamp)
    {
        InterlockedAdd(e.counts.shadows, 1);
        uint2 in_ = shadow.inside;
        float times = shadow.times;
        shadow = to_lamp(p, sample, bounce, sum, asks || dot(spot.up, lamp.to) < 0.0, start_of(spot, lamp.to), lamp, light, wide);
        shadow.inside = in_;
        shadow.times = times;
    }

    float2 layer = chance.two(turn, WHICH_LAYER);
    Way way = goes_on(surface, spot, chance.two(turn, WHICH_WAY), layer.x);
    bool under = THERE_IS_GLASS && way.was == WAS_UNDER;
    if (under) p.through *= way.share;
    else goes_off(&e.subject, p, spot, sides, way, a);
    float most = max(p.through.x, max(p.through.y, p.through.z));
    ends = (way.straight ? passed + 1 >= PASSES_MOST : !under && bounce + 1 >= e.bounces_most) || !(most > 0.0);
    if (THERE_IS_GLASS && !way.straight && !under && bounce + 1 >= e.bounces_most && most > 0.0 && top(p.inside) != 0) InterlockedAdd(e.counts.cut, 1);
    if (!ends && bounce >= 2)
    {
        // a path that carries little ends early, and those that go on make up for it
        float stays = min(most, 0.95);
        ends = layer.y >= stays;
        p.through /= stays;
    }
    if (way.straight)
    {
        way_there = goes_straight(&e.subject, p, spot);
        return asks_lamp;
    }
    if (under)
    {
        if (!ends) goes_under(e.unders + path, p, spot, surface.below, way.to);
        p.sample_state = sample | (bounce << 18) | (asks ? ASKS : 0);
        return asks_lamp;
    }
    if (THERE_IS_GLASS)
    {
        if (not_caustic && (p.sum_links & ASKED) != 0 && dot(spot.up, way.to) < 0.0) p.sum_links |= SHADED;
        if (way.chance < ONLY_WAY) p.sum_links = not_caustic ? p.sum_links | ASKED : (p.sum_links & ~SHADED) | ASKED;
        p.sum_links = gathered ? p.sum_links | THREW : p.sum_links & ~THREW;
        if ((first || leaves && bounce == 0 && passed == 0) && e.aims_many != 0 && way.chance < ONLY_WAY) p.sum_links |= GATHERED;
    }
    p.sample_state = sample | ((bounce + 1) << 18) | (asks || dot(spot.up, way.to) < 0.0 ? ASKS : 0);
    way_there = little(spot, spot.at, 0.0, way.to, dot(spot.up, way.to) < 0.0);
    return asks_lamp;
}

// Brings one path to its next surface.
public void one_bounce<W : IWalk, L : ILamps>(Told told, uint i)
{
    Engine* e = told.engine;
    scene_there = &e.subject;
    seen_by = &e.view;
    if (i >= e.counts.bounce_many) return;
    uint path = e.ready[in_ring(e, e.counts.bounce_from + i)];
    Path p = e.paths[path];
    if ((p.sample_state & SHADOW) != 0) return;      // its shadow ray had to wait, and is followed first
    if (e.counts.spent > told.spent_most) { put_ready(e, path); return; }
    if ((p.sample_state & FOUND) == 0 && !find<W>(e, p))
    {
        InterlockedAdd(e.counts.slowed, 1);
        InterlockedAdd(e.counts.spent, spent());
        e.paths[path] = p;
        put_slow(e, path);
        return;
    }
    ShadowRay shadow;
    Little way;
    bool ends, asks_lamp = shade<L>(e, path, p, shadow, ends, way);
    if (way.there)
    {
        found(p, nothing(ENDLESS));
        if (THERE_IS_GLASS && !ends) sent(&e.subject, p, way);
    }
    InterlockedAdd(e.counts.spent, spent());
    if (THERE_IS_GLASS && crowded != 0) InterlockedAdd(e.counts.crowded, crowded);
    if (ends && !asks_lamp) { end(e, path, p.pixel); return; }
    if (asks_lamp)
    {
        e.shadows[path] = shadow;
        p.sample_state |= SHADOW | (ends ? LAST : 0);
    }
    e.paths[path] = p;
    if (!asks_lamp) put_next(e, path);
}

public struct Learns
{
    public Engine* engine;
    public float3* learned;      // two for each pixel, sums over its looks: which way the surface faces, and what it gives back of white light
    public uint2 rows;
    public uint sample;
    public uint gives;           // 1: nothing is learned, but `Given` is written, as all is at the moment that the picture is of
};

static const uint GIVES_MOST = 32;   // goes of a ray for `Given`: no work may take for ever

// The first surface that one sample of each pixel meets, for whoever takes out the grain: the ways go as those of the picture's paths do, so
// edges, a lens and what moves are as soft as there.
public void one_learn<W : IWalk>(Learns told, uint2 at)
{
    Engine* e = told.engine;
    scene_there = &e.subject;
    seen_by = &e.view;
    at.y += told.rows.x;
    if (any(at >= e.pixels.size)) return;
    Subject* s = &e.subject;
    Chance chance = chance_at(e, at, told.sample);
    float2 inside = chance.two(0, IN_PIXEL);
    float time = told.gives != 0 ? e.shutter.frame : time_of(e.shutter, &e.view, at, inside, chance.two(0, IN_SHUTTER).x), share;
    // what is where is told as through the middle of the lens: what is blurred stays one thing there, and is found again in another picture
    float2 lens = told.gives != 0 ? 0.5 : chance.two(0, IN_LENS);
    Asked a = camera_ray(view_at(&e.view, time), at, inside, lens, time, share);
    Met met;
    Stand stand;
    bool done = W.meet(s, a, met, stand);
    for (uint i = 0; i < GIVES_MOST && told.gives != 0 && !done; i++) done = walk(s, a, met, stand, 512, 2 * MARCH_SOLIDS);
    float3 up = 0.0, color = 0.0;
    Given* given = e.pixels.given + (at.y * e.pixels.size.x + at.x);
    if (told.gives != 0 && met.thing == NONE) { *given = {}; given.thing = NONE; given.material = NONE; }
    if (met.thing != NONE)
    {
        Spot spot = spot_of(&s.shapes, a, met, 0, 0, pick_of(a, met));
        Looks looks_ = given_of(surface_at<false>(&s.shapes, e.subject.materials, spot), spot);
        up = spot.up;
        color = min(looks_.color + looks_.shine, 1.0);
        if (told.gives != 0) give_out(e, given, spot, looks_, chance);
    }
    if (told.gives != 0) return;
    float3* to = told.learned + 2 * (at.y * e.pixels.size.x + at.x);
    to[0] = (told.sample == 0 ? 0.0 : to[0]) + up;
    to[1] = (told.sample == 0 ? 0.0 : to[1]) + color;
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
    Asked a = camera_ray(e.view, at, 0.5, 0.5, e.shutter.frame, share);
    Met met;
    Stand stand;
    W.meet(s, a, met, stand);
    Lights* lights = e.subject.lights;
    float3 light = from_sky(lights, a.way) + lights.around;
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
