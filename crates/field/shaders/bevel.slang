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

// The face of a flat bevel between two walls.
Seen slant(Seen a, Seen b, float2 on)
{
    float c = dot(a.g, b.g);
    float3 g = -(a.g / on.y + b.g / on.x);
    float much = max(length(g), 1.0e-12);
    Seen s;
    s.v = s.real_ = (sqrt(max(1.0 - c * c, 1.0e-6)) - a.v / on.y - b.v / on.x) / much;
    s.g = g / much;
    return s;
}

// What is in both, with a bevel where the two meet that goes so far on each of them. 0: none. Below 0: a flat one.
Seen both_(Seen a, Seen b, float2 on)
{
    Seen sharp = or_more(a, b);
    if (on.x < 0.0) return or_more(sharp, slant(a, b, on));
    if (on.x == 0.0) return sharp;
    float c = dot(a.g, b.g), square = max(1.0 - c * c, 1.0e-6);
    if (c > 0.9999) return sharp; // they face the same way
    float x = a.v + on.x, y = b.v + on.x, l = (x - y * c) / square, m = (y - x * c) / square;
    if (l > 0.0 && m > 0.0)
    {
        float far = max(sqrt(max(x * l + y * m, 0.0)), 1.0e-12);
        // Which way something grows can change at once. Far beyond both walls the value would jump there, so it grows no quicker than they do.
        float more = sqrt(2.0 / max(1.0 + c, 1.0e-6)) - 1.0;
        sharp.v = sharp.real_ = min(far - on.x, sharp.v + more * (on.x + clamp(sharp.v, 0.0, 2.0 * on.x)));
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
    // in the one wall, and in the first or the third, is the same seen from the air as in the first two or in the third
    bool on = kind >= ON_SECOND;
    if (on)
    {
        if (kind == ON_FIRST)
        {
            Seen s = a; a = b; b = s;
            ab = ab.yx;
            float2 t = ac; ac = bc; bc = t;
        }
        Seen s = turned_(b, true); b = turned_(c, true); c = s; a = turned_(a, true);
        float2 t = ab; ab = ac; ac = t; bc = bc.yx;
    }
    bool pairs = kind <= BALL, third = kind >= OR_THIRD;
    float differ = abs(ac.x - bc.x);
    // a small round between unlike sizes is nearly a crease, and over one the formulas for two walls would jump
    bool rolled = !pairs && (!third || ab.x > 0.0 && differ <= 2.0 * ab.x), flat_ = ab.x < 0.0;
    // One call in a loop, so the program stays small
    Seen now = a, first = a;
    for (uint i = 0; i < 3; i++)
    {
        if (rolled && i == 2) break;
        Seen x = a, y = c;
        float2 size = ac;
        bool air = third;
        if (pairs || rolled)
        {
            if (i == 0) { y = b; size = ab; air = false; }
            else if (rolled) { x = now; size = between(ac.x, bc.x, a.v - b.v, max(ab.x, rolled && third ? 2.0 * differ : 0.0)); }
            else if (i == 2) { x = b; size = bc; }
        }
        else if (i == 1) { x = b; size = bc; }
        else if (i == 2)
        {
            if (flat_) { x = slant(a, b, ab); size = 0.5 * (ac + bc); }
            else { x = first; y = now; size = ab; air = false; }
        }
        Seen made = turned_(both_(turned_(x, air), turned_(y, air), size), air);
        if (i == 0) first = made;
        now = i > 0 && (pairs || !rolled && flat_) ? or_more(now, made) : made;
    }
    if (pairs && dot(triangle_.xyz, triangle_.xyz) > 0.5) return max(now.real_, dot(triangle_.xyz, p) - triangle_.w);
    return on ? -now.real_ : now.real_;
}

// How far below the one wall a bevel between two reaches: it lies there on the other wall, so far from the edge.
float deep_(Seen a, Seen b, float on) { return on < 0.0 ? -on : on * (1.0 - dot(a.g, b.g)); }

// Where an edge turns inward: how far along the next one its bevel has its say. `turn`: the round there.
float on_around(float own, float turn, float next) { return max(max(abs(own), abs(turn)), 2.0 * abs(own - next)); }

// Set by what asks which way a surface faces, from places so far beside it. Where a bevel begins it lies less than that below its walls,
// and past these its value turns around at once. Those places then have to see it go on, or a light or dark line shows there.
public static float to_sides = 0.0;
// It asks the same side at all of those places. Where the bevel lies next to nothing below its wall the two are as near, and it goes on there too.
public static bool goes_by_one = false;

// Past the walls it goes three times as far as the bevel lies below them.
float over_round(float before, float done)
{
    return 4.0 / 3.0 * (before - clamp(goes_by_one ? to_sides : min(to_sides, 30.0 * (done - before)), 0.0, max(before, 0.0))) - done;
}

// Whether a place is so far from an end's wall that the corner there is the edge between the two walls alone. `both_` leaves out a wall that lies
// this far below the other, however they face, and so does a ball in a corner.
bool is_idle(Seen a, Seen b, Seen c, bool in_all, float2 ab, float4 beside)
{
    float4 on = abs(beside);
    float most = max(max(max(on.x, on.y), max(on.z, on.w)), max(abs(ab.x), abs(ab.y)));
    float cross_ = dot(a.g, b.g), steep = 1.0 / sqrt(max(1.0 - cross_ * cross_, 1.0e-6));
    // flat ones may go much farther on one wall than on the other
    if (any(beside < 0.0) || ab.x < 0.0)
    {
        float2 low = float2(min(on.x, on.y), min(on.z, on.w)), high = float2(max(on.x, on.y), max(on.z, on.w));
        float2 share = select(low > 0.0, high / low, 0.0);
        steep = max(steep, 1.0 + 2.0 * max(share.x, share.y));
    }
    float far = steep * (max(abs(a.v), abs(a.real_)) + max(abs(b.v), abs(b.real_)) + 2.0 * most);
    return in_all ? max(c.v, c.real_) < -far : min(c.v, c.real_) > far;
}

// What a bevel is joined to, as `join_to` says it: one that is at least this far away changes nothing, however far it is.
public static float enough = 1.0e30;

// Whether the last one was told by how near its edge is, which costs next to nothing.
public static bool was_quick = false;

// How far a place is from what a bevel changes, below 0 inside. Farther away than `deep` it says only how far that is at least.
public float bevel(float4* rows, float3 p, float deep)
{
    float4 first = rows[0], second = rows[1];
    uint stops = uint(first.x);
    bool closed = (uint(first.y) & 1) != 0, outside = (uint(first.y) & 2) != 0, is_flat = (uint(first.y) & 4) != 0;
    // so much farther past its walls than it has to be
    float over = first.z;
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
    was_quick = true;
    if (size <= 0.0) return max(beside, 1.0e-6);
    // not closer than this, or what is only the reach of it would be taken for a surface
    if (beside > deep + 0.25 * size || beside >= enough) return beside;
    was_quick = false;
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
    Seen here_a = wall(rows + 2, p), here_b = wall(rows + 4, p);
    a.real_ = here_a.v;
    b.real_ = here_b.v;
    float past_ = size * (outside ? PAST_CUT : PAST_FILL) + over, into = outside ? 0.0 : past_, out_ = outside ? past_ : 0.0;
    float x = a.real_ - past_, y = b.real_ - past_;
    float2 own = is_flat ? float2(-size, -size * first.w) : float2(size);
    // far away it is enough to know how far it is at least
    float least = beside, most = max(beside, 0.0) + 0.5 * size;
    // What stands there with sharp edges, and the finished corner of each end. Both ends count everywhere, so nothing jumps between them.
    // Where one end adds to the edge and the other takes away, the edge alone counts too. All round something it is only that.
    float past = -1.0e30;
    bool2 in_all = true;
    // From some way off an end changes nothing, and its corner is the edge alone. Along most of an edge that is so at both.
    bool2 idle = false;
    Seen thirds[2], here[2];
    float2 deepest = float2(deep_(a, b, own.y), deep_(a, b, own.x));
    for (uint i = 0; i < 2 && !closed; i++)
    {
        float4* at = rows + (i == 1 ? 10 : 6);
        uint kind = uint(i == 1 ? second.w : second.z);
        in_all[i] = kind <= OVER_SECOND;
        Seen c = wall(at, middle);
        c.v += dot(c.g, off);
        Seen here_c = wall(at, p);
        c.real_ = here_c.v;
        thirds[i] = c;
        here[i] = here_c;
        deepest = max(deepest, float2(deep_(a, c, at[2].y), deep_(b, c, at[2].w)));
        idle[i] = kind <= OR_THIRD && is_idle(a, b, c, in_all[i], own, at[2]);
    }
    bool mixed = in_all.x != in_all.y;
    float2 done_ = 0.0, sharp_ = 0.0;
    float alone = 0.0, edge_alone = max(a.real_, b.real_);
    Seen none = a;
    none.v = none.real_ = -1.0e30;
    for (uint k = 0; k < (closed ? 1 : 3); k++)
    {
        uint i = k == 0 ? 2 : k - 1;
        if (i == 2 && !closed && !mixed && !any(idle)) continue;
        float4* at = rows + (i == 1 ? 10 : 6);
        uint kind = i == 2 ? ALL : uint(i == 1 ? second.w : second.z);
        Seen c = i == 2 ? none : thirds[i];
        float now = alone, edge = edge_alone;
        bool is_far = i < 2 && idle[i];
        // where the third makes an inside edge with one of them, or with both, a round may lie in it: that is there before this one
        float ac = a.real_, bc = b.real_;
        if (i < 2 && kind >= OR_THIRD && !is_far)
        {
            Seen here_c = here[i];
            ac = -both_(turned_(here_a, true), turned_(here_c, true), at[2].xy).real_;
            bc = -both_(turned_(here_b, true), turned_(here_c, true), at[2].zw).real_;
        }
        if (i < 2)
        {
            // along the edge that goes on there, until the round has the size it has on that
            if (kind == ON_SECOND) x = min(x, max(ac - out_, min(a.v, a.real_) - on_around(own.x, at[2].x, at[2].w)));
            else if (kind == ON_FIRST) y = min(y, max(bc - out_, min(b.v, b.real_) - on_around(own.y, at[2].z, at[2].y)));
            else if (kind == OR_THIRD) { x = min(x, max(ac, bc) - past_); y = min(y, max(ac, bc) - past_); past = max(past, -c.real_ - into); }
            else past = max(past, c.real_ - out_);
        }
        if (!is_far)
        {
            now = corner(kind, a, b, c, own, i == 2 ? 0.0 : at[2].xy, i == 2 ? 0.0 : at[2].zw, i == 2 ? 0.0 : at[3], p);
            edge = kind == ON_SECOND ? max(ac, b.real_) : kind == ON_FIRST ? max(bc, a.real_) : kind == OR_THIRD ? max(ac, bc) : max(edge, c.real_);
        }
        if (i == 2) alone = now;
        else { done_[i] = now; sharp_[i] = edge; }
    }
    float done, sharp;
    if (closed) { done = alone; sharp = edge_alone; }
    else if (mixed) { done = done_.x + done_.y - alone; sharp = sharp_.x + sharp_.y - edge_alone; }
    else if (in_all.x) { done = max(done_.x, done_.y); sharp = max(sharp_.x, sharp_.y); }
    else { done = min(done_.x, done_.y); sharp = min(sharp_.x, sharp_.y); }
    float all = max(max(max(x, y), past), max(-done, over_round(sharp - over, done)));
    // what the others beside it do farther along their own edges is theirs
    if (!closed) all = max(all, max(-max(a.v, a.real_) - deepest.x, -max(b.v, b.real_) - deepest.y) - 0.5 * over - (goes_by_one ? to_sides : 0.0));
    return clamp(all, least, most);
}
