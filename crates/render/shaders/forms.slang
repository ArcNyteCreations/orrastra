// SPDX-License-Identifier: GPL-3.0-or-later
// How a ray meets each kind of form, and which way that faces there. The same code for the card's ray hardware and for our own tree: both
// only find the boxes.
module forms;
import paths;
import plain;
import recipe;
import shapes;
import recipes;

// One line a kind that is marched, here and in `form_facing`. The others are in plain.slang. `inside`: the ray starts inside and goes to where
// it comes out. With `asks` more than 0 nobody
// knows that yet: it does when it starts deeper than this, and `inside` says so from then on. That is asked here, as it takes the same
// formulas, and a card's driver takes long for a program that has them twice.
Marched march_form(Form* f, float3 from, float3 way, float most, float wide, float cone, float asks, inout bool inside, uint looks_most, uint solids_most)
{
    switch (f.kind)
    {
        case RECIPE: return march_recipe(f, from, way, most, wide, cone, asks, inside, looks_most, solids_most);
        default: return { PASSED, most, 0 };
    }
}

// `way`: how the ray came that met it. At a crease that picks the side.
float3 form_facing(Form* f, float3 p, float3 way)
{
    switch (f.kind)
    {
        case RECIPE: return recipe_facing(f, p, way);
        default: return -way;
    }
}

// A ray in a form's own space, counted from where it comes into the box: far from 0 a card's numbers are too rough.
struct Inner
{
    float3 from, way;
    float scale;                 // its lengths here to those in the world
    float enter, leave;          // in lengths here, from where the ray starts
};

Inner inner(Thing t, Form* f, Asked a)
{
    Inner i;
    float3 from = inward(t, a.from - t.at), way = inward(t, a.way);
    i.scale = length(way);
    i.way = way / i.scale;
    i.way = select(abs(i.way) < 1.0e-9, float3(1.0e-9), i.way);
    float3 low = (f.low - from) / i.way, high = (f.high - from) / i.way, n = min(low, high), x = max(low, high);
    i.enter = max(max(n.x, max(n.y, n.z)), a.near * i.scale);
    i.leave = min(x.x, min(x.y, x.z));
    i.from = from + i.way * i.enter;
    return i;
}

// Whether this ray started inside of any thing it was asked about.
public static bool began_inside = false;

// Looks for a thing in its box, no farther than `most`, and from `reached` on when it was there before (see Stand), which says how far it came
// when it is PAUSED. All are the ray's own lengths.
// What it finds nearer than `most` depends on the ray and the thing alone.
public Marched meet_thing(Shapes* s, uint thing, Asked a, float most, inout float reached, uint looks_most, uint solids_most)
{
    Thing t = thing_at(s, thing, a.time);
    Form* f = s.forms + t.form;
    bool begins = reached == 0.0, inside = reached < 0.0;
    if (!begins) a.near = abs(reached);
    Inner i = inner(t, f, a);
    float wide = (a.wide + a.grows * i.enter / i.scale) * t.least, grows = a.grows * t.least / i.scale;
    // a ray can only start inside of a thing when it does so inside of its box
    float asks = begins && a.asks && i.enter <= a.near * i.scale ? 0.5 * max(1.0e-3, 0.1 * wide) : 0.0;
    i.leave = min(i.leave, most * i.scale * 1.000001 + 1.0e-3);
    // the way out may be a little behind the end of its box
    if (i.enter >= i.leave && !inside && asks == 0.0) return { PASSED, most, 0 };
    Marched m = march_form(f, i.from, i.way, i.leave - i.enter, wide, grows, asks, inside, looks_most, solids_most);
    if (inside) began_inside = true;
    m.far = (i.enter + m.far) / i.scale;
    // of two at the same place the first is met, so that one is not too far
    if (m.how == MET && m.far > most) m.how = PASSED;
    if (m.how == PAUSED)
    {
        // far away from its start a ray's numbers are too rough to tell the least steps apart
        float far = max(m.far, asfloat(asuint(max(abs(reached), 1.0e-9)) + 1));
        reached = inside ? -far : far;
    }
    return m;
}

// A place where a ray met something.
public struct Touched
{
    public float3 at;            // in the world
    public float3 up;            // which way the surface faces there, toward where the ray came from or not
    public float3 own;           // the place in the form's own space
    public float off;            // how far from it another ray has to start, not to meet the same place again
    public float3 part;          // how much each corner counts there, for what has corners
    public float4 strand;        // which way a strand goes there, in the world, and how wide it is. 0: it is none
};

public Touched touched(Shapes* s, Asked a, Met m)
{
    Thing t = thing_at(s, m.thing, a.time);
    Form* f = s.forms + t.form;
    Touched o;
    if (is_plain(f.kind)) { touch_plain(s, a, m, o.at, o.own, o.up, o.off, o.part, o.strand); return o; }
    o.part = 0.0;
    o.strand = 0.0;
    Inner i = inner(t, f, a);
    o.own = i.from + i.way * (m.far * i.scale - i.enter);
    float3 up = form_facing(f, o.own, i.way);
    up = t.back[0] * up.x + t.back[1] * up.y + t.back[2] * up.z;
    float long_ = length(up);
    // no number that isn't one gets any farther: then it faces the eye
    o.up = long_ > 0.0 && long_ < 1.0e30 ? up / long_ : -a.way;
    o.at = a.from + a.way * m.far;
    // a hit is as far off the surface as a march is exact, and where it is is as exact as the numbers around here
    float exact = max(1.0e-3 / t.least, 0.1 * (a.wide + a.grows * m.far));
    float3 big = abs(o.at);
    o.off = 4.0 * exact + 4.0e-7 * max(big.x, max(big.y, big.z));
    return o;
}
