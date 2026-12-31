// SPDX-License-Identifier: GPL-3.0-or-later
// How a ray meets each kind of form, and which way that faces there. The same code for the card's ray hardware and for our own tree: both
// only find the boxes.
module forms;
import field;
import paths;
import subject;
import plain;

struct Round { float4 x, y, z, numbers; };

float round_value(Round* r, uint kind, float3 p)
{
    p = float3(dot(p, r.x.xyz), dot(p, r.y.xyz), dot(p, r.z.xyz));
    float2 q = float2(length(p.xy), p.z);
    float a = r.numbers.x, b = r.numbers.y, h = r.numbers.z;
    if (kind == TORUS) return length(float2(q.x - a, q.y)) - b;
    float2 k1 = float2(b, h), k2 = float2(b - a, 2 * h);
    float2 ca = float2(q.x - min(q.x, q.y < 0 ? a : b), abs(q.y) - h);
    float2 cb = q - k1 + k2 * saturate(dot(k1 - q, k2) / dot(k2, k2));
    return (cb.x < 0 && ca.y < 0 ? -1 : 1) * sqrt(min(dot(ca, ca), dot(cb, cb)));
}

// What this path cost by now. All a ray does counts, places where nothing is as well: a work must end in time whatever it meets.
public uint spent() { return solids + looks; }

Marched march_round(Form* f, float3 from, float3 way, float most, float wide, float cone, uint looks_most, uint solids_most)
{
    Round* r = (Round*)f.field.steps;
    uint before = spent();
    float far = 0.0;
    for (uint i = 0; i < looks_most && spent() - before < solids_most; i++)
    {
        looks++;
        float d = round_value(r, f.kind, from + way * far);
        if (d < max(1.0e-3, 0.1 * (wide + cone * far))) return { far < most ? MET : PASSED, far, 0 };
        far += d;
        if (far >= most) return { PASSED, far, 0 };
    }
    return { PAUSED, far, 0 };
}

float3 round_facing(Form* f, float3 p)
{
    Round* r = (Round*)f.field.steps;
    float2 k = float2(1, -1) * 0.05;
    return normalize(k.xyy * round_value(r, f.kind, p + k.xyy) + k.yyx * round_value(r, f.kind, p + k.yyx)
                     + k.yxy * round_value(r, f.kind, p + k.yxy) + k.xxx * round_value(r, f.kind, p + k.xxx));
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

// Looks for a thing in its box, no farther than `most`, and from `reached` on when it was there before. All are the ray's own lengths.
// What it finds nearer than `most` depends on the ray and the thing alone.
public Marched meet_thing(Subject* s, uint thing, Asked a, float most, float reached, uint looks_most, uint solids_most)
{
    Thing t = thing_at(s, thing, a.time);
    Form* f = s.forms + t.form;
    if (reached >= 0.0) a.near = reached;
    Inner i = inner(t, f, a);
    i.leave = min(i.leave, most * i.scale * 1.000001 + 1.0e-3);
    if (i.enter >= i.leave) return { PASSED, most, 0 };
    float wide = (a.wide + a.grows * i.enter / i.scale) * t.least, grows = a.grows * t.least / i.scale;
    Marched m = f.kind == RECIPE
        ? march_some(f.field, i.from, i.way, 0.0, i.leave - i.enter, wide, grows, looks_most, solids_most)
        : march_round(f, i.from, i.way, i.leave - i.enter, wide, grows, looks_most, solids_most);
    m.far = (i.enter + m.far) / i.scale;
    return m;
}

// A place where a ray met something.
public struct Touched
{
    public float3 at;            // in the world
    public float3 up;            // which way the surface faces there, toward where the ray came from or not
    public float3 own;           // the place in the form's own space
    public float off;            // how far from it another ray has to start, not to meet the same place again
};

public Touched touched(Subject* s, Asked a, Met m)
{
    Thing t = thing_at(s, m.thing, a.time);
    Form* f = s.forms + t.form;
    Touched o;
    if (is_plain(f.kind)) { touch_plain(s, a, m, o.at, o.own, o.up, o.off); return o; }
    Inner i = inner(t, f, a);
    o.own = i.from + i.way * (m.far * i.scale - i.enter);
    float3 up = f.kind == RECIPE ? facing(f.field, o.own, i.way) : round_facing(f, o.own);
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
