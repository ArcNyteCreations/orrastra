// SPDX-License-Identifier: GPL-3.0-or-later
// Hair, fur and tubes: what a ray meets of one stretch of a strand (src/strands.rs is the other half). Every place of a strand is the middle
// of a ball as wide as the strand is there, and its surface is the skin around all of those. So it has round ends, a radius that
// changes along it, no gap between two stretches and no flat pieces, however near it is seen. Nothing here goes by the size of a pixel: a
// strand a hundredth as wide as one is met by every hundredth ray.
//
// The ray goes along z here. A ball around (x, y, z) of radius r is where it meets it while `room`, r² - x² - y², is more than 0, and
// then it goes in at z - √room and comes out at z + √room. So what a ray meets first is the least of the one, and its way out the most of the
// other, both over the whole stretch: a search along one number, with no more than a few steps, since between two that are found for a
// straight cone it bends but little.
module strands;
import paths;
import shapes;

// `Shapes.strands`: how they are drawn, and whether none is thinner than a line, as in views without light.
public static const uint STRAIGHT = 1;               // straight from point to point
public static const uint FLAT_ON = 2;                // flat, and always turned to who looks
public static const uint NEVER_THIN = 4;

static const uint GOES = 12;                         // of each search
static const uint PARTS_ALONG = 6;                   // of a stretch that goes along the ray, which may come near it more than once

// Places along a strand are from 0 to 1 between two of its points. In each: where, and how wide.
public struct Stretch
{
    public float4 c[4];          // the curve, by powers
    public float from, to;
    public float least;          // it is no thinner than this
    public float4 before, after; // where the strand goes on past its ends, and how its radius changes there. 0: it doesn't, or it is known from `c`
    public bool flat_on;
};

struct Here_on { float4 at, one, two; };     // the place, and its first and second change

Here_on on(Stretch s, float t)
{
    Here_on h = { s.c[0] + t * (s.c[1] + t * (s.c[2] + t * s.c[3])), s.c[1] + t * (2.0 * s.c[2] + t * 3.0 * s.c[3]), 2.0 * s.c[2] + 6.0 * t * s.c[3] };
    if (h.at.w <= s.least) { h.at.w = s.least; h.one.w = 0.0; h.two.w = 0.0; }
    return h;
}

// How much room a ray has there on its way through the ball, and how that changes.
float3 room(Here_on h)
{
    float2 p = h.at.xy, v = h.one.xy, a = h.two.xy;
    float r = h.at.w;
    return { r * r - dot(p, p), 2.0 * (r * h.one.w - dot(p, v)), 2.0 * (h.one.w * h.one.w + r * h.two.w - dot(v, v) - dot(p, a)) };
}

// Where a ray comes nearest to a strand for how wide it is there.
float widest(Stretch s, float low, float high)
{
    float first = room(on(s, low)).y, last = room(on(s, high)).y;
    if (first <= 0.0 && last <= 0.0) return low;
    if (first >= 0.0 && last >= 0.0) return high;
    if (first < 0.0) return room(on(s, low)).x > room(on(s, high)).x ? low : high;
    float t = lerp(low, high, first / (first - last)), close = 1.0e-6 * (high - low);
    for (uint i = 0; i < GOES; i++)
    {
        float3 r = room(on(s, t));
        if (r.y > 0.0) low = t; else high = t;
        float next = t - r.y / min(r.z, -1.0e-30);
        if (!(next > low && next < high)) next = 0.5 * (low + high);
        bool done = abs(next - t) <= close;
        t = next;
        if (done) break;
    }
    return t;
}

// Where the ray goes into it, with `side` 1, or where it comes out, with -1. There is room at `t`.
float skin(Stretch s, float low, float high, float t, float side)
{
    float close = 1.0e-6 * (high - low);
    for (uint i = 0; i < GOES; i++)
    {
        Here_on h = on(s, t);
        float3 r = room(h);
        float z = side * h.one.z;
        // which way it gets nearer from here
        bool more = r.x > 0.0 ? 2.0 * z * sqrt(r.x) < r.y : r.y > 0.0;
        if (more) low = t; else high = t;
        // as if it was a straight cone from here on
        float a = max(-0.5 * r.z, 1.0e-30), middle = 0.5 * r.y / a, most = r.x + 0.25 * r.y * r.y / a;
        float next = t + middle - z * sqrt(max(most, 0.0) / (a * (a + z * z)));
        if (!(most > 0.0 && next >= low && next <= high))
        {
            // the end that it pulls to, when it is good
            float end = more ? high : low;
            Here_on e = on(s, end);
            float3 q = room(e);
            bool past = q.x > 0.0 && (more ? 2.0 * side * e.one.z * sqrt(q.x) <= q.y : 2.0 * side * e.one.z * sqrt(q.x) >= q.y);
            if (past) return end;
            next = 0.5 * (low + high);
        }
        bool done = abs(next - t) <= close;
        t = next;
        if (done) break;
    }
    return t;
}

// What was met of it.
public struct On_strand
{
    public float far;            // along the ray
    public float t;
    public float3 up;            // off its surface
    public float wide;           // its radius there
    public float3 along;         // which way it goes on there. Any length
};

// Whether the ball at an end of a stretch shows there. Where the strand goes on that is inside of it, and never its surface.
bool shows(Stretch s, float t, float3 up)
{
    bool first = t <= s.from, last = t >= s.to;
    if (!first && !last) return true;
    float4 on_ = first ? s.before : s.after;
    float long_ = length(on_.xyz);
    if (long_ <= 0.0) return true;
    return dot(up, on_.xyz) <= -on_.w + 0.01 * long_;
}

// `first`: nothing nearer than this is met. `began`: where the ray itself did.
public bool meet_stretch(Stretch s, float first, float began, out On_strand met)
{
    met = { ENDLESS, 0.0, 0.0, 0.0, 0.0 };
    float4 a = on(s, s.from).at, b = on(s, s.to).at;
    // the quick way out, for most: no place of it is farther than this from the line between its ends, nor wider than that by more
    float long_ = s.to - s.from;
    float4 bulge = long_ * long_ * (0.25 * abs(s.c[2] + 3.0 * s.from * s.c[3]) + 0.385 * long_ * abs(s.c[3]));
    float2 along = b.xy - a.xy, to = -a.xy;
    float flat_ = dot(along, along);
    float2 off = to - along * saturate(dot(to, along) / max(flat_, 1.0e-30));
    float bent = length(bulge.xy), width = 1.0001 * (max(a.w, b.w) + bulge.w + bent);
    if (dot(off, off) > width * width) return false;
    // seen from the side there is one place that is nearest. Along the ray there may be more, one behind the other
    float deep = b.z - a.z;
    uint parts = flat_ >= 0.5 * deep * deep && 16.0 * bent * bent < flat_ ? 1 : PARTS_ALONG;
    On_strand out_ = { -ENDLESS, 0.0, 0.0, 0.0, 0.0 };
    bool in_shows = false, out_shows = false;
    for (uint i = 0; i < parts; i++)
    {
        float low = lerp(s.from, s.to, float(i) / float(parts)), high = i + 1 == parts ? s.to : lerp(s.from, s.to, float(i + 1) / float(parts));
        float t = widest(s, low, high);
        Here_on h = on(s, t);
        float3 r = room(h);
        if (!(r.x > 0.0)) continue;
        if (s.flat_on)
        {
            // past an end that the strand goes on from, the next stretch is nearer
            bool ends = t <= s.from && length(s.before.xyz) > 0.0 || t >= s.to && length(s.after.xyz) > 0.0;
            if (ends && abs(r.y) > 0.04 * h.at.w * length(h.one.xy)) continue;
            // no ray meets the strand that it began on: that is a tube as wide, when nobody looks
            float3 from = float3(0.0, 0.0, began) - h.at.xyz, way = h.one.xyz / max(length(h.one.xyz), 1.0e-30);
            float3 aside = from - way * dot(from, way);
            if (h.at.z < first || h.at.z >= met.far || dot(aside, aside) < 1.21 * h.at.w * h.at.w) continue;
            float2 across = -h.at.xy / h.at.w;
            met = { h.at.z, t, float3(across, -sqrt(max(1.0 - dot(across, across), 0.0))), h.at.w, h.one.xyz };
            continue;
        }
        float in_ = skin(s, low, high, t, 1.0), back = skin(s, low, high, t, -1.0);
        Here_on p = on(s, in_), q = on(s, back);
        float near = p.at.z - sqrt(max(room(p).x, 0.0)), far = q.at.z + sqrt(max(room(q).x, 0.0));
        if (near < met.far) met = { near, in_, float3(-p.at.xy, near - p.at.z) / p.at.w, p.at.w, p.one.xyz };
        if (far > out_.far) out_ = { far, back, float3(-q.at.xy, far - q.at.z) / q.at.w, q.at.w, q.one.xyz };
    }
    if (s.flat_on) return met.far < ENDLESS;
    if (met.far < ENDLESS && met.far >= first && shows(s, met.t, met.up)) return true;
    met = out_;
    return out_.far >= first && shows(s, out_.t, out_.up);
}

// A stretch as the ray sees it. `p`: four points of the strand around it, as they count from where the ray is, with their radius. `ends`: whether
// it has its first and its last point there. `of`: which part of how many.
public Stretch stretch(float4 p[4], bool2 ends, uint2 of, uint drawn, float least)
{
    Stretch s;
    s.least = max(least, 0.0);
    s.flat_on = (drawn & FLAT_ON) != 0;
    bool straight = (drawn & STRAIGHT) != 0;
    s.c[0] = p[1];
    if (straight) { s.c[1] = p[2] - p[1]; s.c[2] = 0.0; s.c[3] = 0.0; }
    else
    {
        // through all points, each time by the two beside them, as Blender has it (Catmull and Rom)
        s.c[1] = 0.5 * (p[2] - p[0]);
        s.c[2] = p[0] - 2.5 * p[1] + 2.0 * p[2] - 0.5 * p[3];
        s.c[3] = 1.5 * (p[1] - p[2]) + 0.5 * (p[3] - p[0]);
    }
    s.from = float(of.x) / float(of.y);
    s.to = of.x + 1 == of.y ? 1.0 : float(of.x + 1) / float(of.y);
    s.before = of.x > 0 ? -on(s, s.from).one : ends.x ? 0.0 : straight ? p[0] - p[1] : -s.c[1];
    s.after = of.x + 1 < of.y ? on(s, s.to).one : ends.y ? 0.0 : straight ? p[3] - p[2] : on(s, 1.0).one;
    return s;
}
