// SPDX-License-Identifier: GPL-3.0-or-later
// What a bevel takes off along one edge, or fills in where it is an inside one. The same as src/bevel.rs, which says how it works and what
// stands in the rows; tests/card.rs holds the two together.
module bevel;

static const uint HEAD = 14;
static const float PAST_CUT = 0.1, PAST_FILL = 0.02;
static const uint ALL = 1, BALL = 2, OVER = 3, OVER_FIRST = 4, OVER_SECOND = 5, OR_THIRD = 6, ON_SECOND = 7, ON_FIRST = 8;

// How far a place is from something and which way that grows. `v` is as if every wall were flat, `real_` as it is.
struct Seen { float v, real_; float3 g; };

Seen turned_(Seen s, bool yes)
{
    if (yes) { s.v = -s.v; s.real_ = -s.real_; s.g = -s.g; }
    return s;
}

Seen or_more(Seen a, Seen b)
{
    float real_ = max(a.real_, b.real_);
    if (a.v < b.v) a = b;
    a.real_ = real_;
    return a;
}

Seen wall(float4* row, float3 p)
{
    float4 a = row[0], b = row[1];
    float3 off = p - a.xyz;
    float up = dot(off, b.xyz);
    Seen s;
    s.v = up;
    s.g = b.xyz;
    if (b.w != 0.0)
    {
        float3 out_ = off - b.xyz * up;
        float far = max(length(out_), 1.0e-6), rise = sqrt(max(1.0 - b.w * b.w, 0.0));
        s.v = b.w * (far - a.w) + rise * up;
        s.g = out_ * (b.w / far) + b.xyz * rise;
    }
    s.real_ = s.v;
    return s;
}

// What is in both, with a bevel where the two meet that goes so far on each of them. 0: none. Below 0: a flat one.
Seen both_(Seen a, Seen b, float2 on)
{
    Seen sharp = or_more(a, b);
    if (on.x == 0.0) return sharp;
    float c = dot(a.g, b.g), square = max(1.0 - c * c, 1.0e-6);
    if (on.x < 0.0)
    {
        float3 g = -(a.g / on.y + b.g / on.x);
        float much = max(length(g), 1.0e-12);
        Seen cut;
        cut.v = cut.real_ = (sqrt(square) - a.v / on.y - b.v / on.x) / much;
        cut.g = g / much;
        return or_more(sharp, cut);
    }
    float x = a.v + on.x, y = b.v + on.x, l = (x - y * c) / square, m = (y - x * c) / square;
    if (l > 0.0 && m > 0.0)
    {
        float far = max(sqrt(max(x * l + y * m, 0.0)), 1.0e-12);
        sharp.v = sharp.real_ = far - on.x;
        sharp.g = (a.g * l + b.g * m) / far;
    }
    return sharp;
}

float2 between(float a, float b, float more, float over)
{
    return b + (a - b) * saturate(0.5 + 0.5 * more / max(over, 1.0e-12));
}

// The finished corner of three walls.
float corner(uint kind, Seen a, Seen b, Seen c, float2 ab, float2 ac, float2 bc, float4 triangle_, float3 p)
{
    if (kind == BALL)
    {
        float whole = dot(a.g, cross(b.g, c.g));
        if (abs(whole) >= 1.0e-3)
        {
            float r = ab.x;
            float3 u = cross(b.g, c.g) / whole, v = cross(c.g, a.g) / whole, w = cross(a.g, b.g) / whole;
            float3 d = u * (a.v + r) + v * (b.v + r) + w * (c.v + r);
            if (dot(u, d) > 0.0 && dot(v, d) > 0.0 && dot(w, d) > 0.0) return length(d) - r;
        }
    }
    // the walls in another order, so that fewer cases are left
    if (kind == OVER_FIRST)
    {
        Seen s = b; b = c; c = s;
        float2 t = ab; ab = ac; ac = t;
    }
    else if (kind == OVER_SECOND)
    {
        Seen s = a; a = b; b = c; c = s;
        float2 t = ab; ab = bc; bc = ac; ac = t;
    }
    else if (kind == ON_FIRST)
    {
        Seen s = a; a = b; b = s;
        ab = ab.yx;
        float2 t = ac; ac = bc; bc = t;
    }
    bool on = kind >= ON_SECOND, third = kind == OR_THIRD, pairs = kind <= BALL;
    bool rolled = third ? ab.x > 0.0 && ac.x > 0.0 && bc.x > 0.0
        : on ? ab.x > 0.0 && bc.x > 0.0 || ab.x < 0.0 && bc.x < 0.0
        : !pairs;
    // each is two of them, or what came out so far and one more. One call in a loop, so the program stays small
    Seen now = a, before = a;
    for (uint i = 0; i < 3; i++)
    {
        if (rolled && i == 1) continue;
        Seen x = a, y = c;
        float2 size = ac;
        bool air = !pairs && (rolled ? on : third);
        if (pairs || i < 2)
        {
            if (i == 0 && (pairs || (rolled ? !on : on))) { y = b; size = ab; }
            else if (i == 1 && !pairs || i == 2) { x = b; size = bc; }
        }
        else if (rolled)
        {
            air = third;
            x = now;
            if (!on) size = between(ac.x, bc.x, a.v - b.v, ab.x);
            else
            {
                y = b;
                size = ab.x > 0.0 ? between(ab.x, bc.x, c.v - a.v, abs(ac.x)) : c.v >= a.v ? ab : bc.yx;
            }
        }
        else { air = on; x = before; y = now; size = on ? ac : ab; }
        before = now;
        Seen made = turned_(both_(turned_(x, air), turned_(y, air), size), air);
        now = pairs && i > 0 ? or_more(before, made) : made;
    }
    if (pairs && dot(triangle_.xyz, triangle_.xyz) > 0.5) return max(now.real_, dot(triangle_.xyz, p) - triangle_.w);
    if (rolled || pairs) return now.real_;
    return on ? max(now.real_, b.real_) : min(now.real_, c.real_); // nothing is taken off the third wall
}

// How far a place is from what a bevel changes, below 0 inside. Farther away than `deep` it says only how far that is at least.
public float bevel(float4* rows, float3 p, float deep)
{
    float4 first = rows[0], second = rows[1];
    uint stops = uint(first.x);
    bool closed = (uint(first.y) & 1) != 0, outside = first.y >= 2.0;
    float near = 1.0e30, size = 0.0;
    float4 from = rows[HEAD];
    for (uint i = 0; i < (closed ? stops : stops - 1); i++)
    {
        float4 to = rows[HEAD + (i + 1 == stops ? 0 : i + 1)];
        float3 e = to.xyz - from.xyz, w = p - from.xyz;
        float on = saturate(dot(w, e) / max(dot(e, e), 1.0e-12));
        w -= e * on;
        float far = dot(w, w);
        if (far < near) { near = far; size = lerp(from.w, to.w, on); }
        from = to;
    }
    float beside = sqrt(near) - second.x * size - second.y;
    if (size <= 0.0) return max(beside, 1.0e-6);
    if (beside > deep + size) return beside;
    bool round_ = rows[3].w != 0.0 || rows[5].w != 0.0;
    float3 middle = p;
    Seen a, b;
    for (uint i = 0; i < 5; i++)
    {
        a = wall(rows + 2, middle);
        b = wall(rows + 4, middle);
        if (!round_ || i == 4) break;
        float c = dot(a.g, b.g), square = max(1.0 - c * c, 1.0e-3), x = a.v + size, y = b.v + size;
        float3 along = cross(a.g, b.g);
        middle += along * (dot(p - middle, along) / max(dot(along, along), 1.0e-6))
            - a.g * ((x - y * c) / square) - b.g * ((y - x * c) / square);
    }
    float3 off = p - middle;
    a.v += dot(a.g, off);
    b.v += dot(b.g, off);
    a.real_ = wall(rows + 2, p).v;
    b.real_ = wall(rows + 4, p).v;
    float past_ = size * (outside ? PAST_CUT : PAST_FILL), into = outside ? 0.0 : past_, out_ = outside ? past_ : 0.0;
    float x = a.real_ - past_, y = b.real_ - past_;
    float2 own = first.z != 0.0 ? float2(-size, -size * first.w) : float2(size);
    // far away it is enough to know how far it is at least
    float least = beside, most = max(beside, 0.0) + 0.5 * size;
    if (closed) return clamp(max(max(x, y), -both_(a, b, own).real_), least, most);
    // What stands there with sharp edges, and the finished corner of each end. Both ends count everywhere, so nothing jumps between them.
    // Where one end adds to the edge and the other takes away, the third time is the edge alone.
    float past = -1.0e30, done = 0.0;
    bool before = false;
    for (uint i = 0; i < 3; i++)
    {
        float4* at = rows + (i == 1 ? 10 : 6);
        uint kind = i == 2 ? ALL : uint(i == 1 ? second.w : second.z);
        bool in_all = kind <= OVER_SECOND;
        Seen c = wall(at, middle);
        c.v += dot(c.g, off);
        c.real_ = wall(at, p).v;
        if (i == 2) c.v = c.real_ = -1.0e30;
        else if (kind == ON_SECOND) x = min(x, c.real_ - out_);
        else if (kind == ON_FIRST) y = min(y, c.real_ - out_);
        else past = max(past, kind == OR_THIRD ? -c.real_ - into : c.real_ - out_);
        float now = corner(kind, a, b, c, own, i == 2 ? 0.0 : at[2].xy, i == 2 ? 0.0 : at[2].zw, i == 2 ? 0.0 : at[3], p);
        if (i == 0) { done = now; before = in_all; }
        else if (i == 2) done -= now;
        else if (in_all != before) done += now;
        else { done = in_all ? max(done, now) : min(done, now); break; }
    }
    return clamp(max(max(max(x, y), past), -done), least, most);
}
