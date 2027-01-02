// SPDX-License-Identifier: GPL-3.0-or-later
// The kinds of lamp, and how one is asked from a place (src/lights/mod.rs is the other half). The way to it is chosen evenly over what can be
// seen of it from there, or over its area where that is as good: so a lamp that touches what it lights is no brighter than it is. A path that
// runs into one asks `hit` how likely that way was to be chosen here.
module lamps;
import records;
import shapes;
import sky;
import cost;
import smoke;

// One entry a line, as in src/lights/mod.rs.
static const uint SUN = 0;
static const uint POINT = 1;
static const uint SPOT = 2;
static const uint AREA = 3;
static const uint DISK = 4;
static const uint SKY = 5;
public static const uint FIRE = 6;

// One flag a line, as in src/lights/mod.rs.
public static const uint ALONE = 1;      // only who asks it gets its light, but for mirrors and clear things: what it gives depends on the kind of surface, or it has no shadow
public static const uint NO_SHADOW = 2;
public static const uint SEEN = 4;       // by the camera itself
public static const uint THROWN = 16;    // it sends light out through chosen things: see thrown.slang
public static const uint COVERED = 8;    // something stands in front of it

// What stands in front of a lamp, in the lamp's own space: it shines along -z.
public struct Front
{
    public float3 at; public uint has;       // the flags below
    public float3 x; public float before;    // how far before its middle the slide stands
    public float3 y; public float strength;  // of the slide: 0 is as if it was not there
    public float3 z; public float much;      // what the profile is multiplied by
    public float4 on_slide;                  // from a place in the slide's plane to one on its picture: two rows, and what is added
    public float2 shift, half_;              // half_: of the sheet or the ball that the doors hang on
    public float4 aside, ahead;              // how each door goes on from there: left, right, lower, upper
    public float long_; public float focus;  // of the slide: 1 is seen from the middle of the lamp, 0 from the place on it that shines
    public LightPicture* slide;
    public LightPicture* profile;
};

static const uint REPEATS = 1;
static const uint TURNED_ROUND = 2;          // light where its picture is dark

public struct Lamp
{
    public float3 at; public uint kind;      // its middle; for a sun the way to it; for a sky its own x, and x and y are its y and z; for a fire its first corner, and x, y and (half_x, half_y, edge) are its sides
    public float3 x; public float half_x;    // half of how wide it is, or its radius; for a sun 1 less the cosine of half the angle it is wide. x: of a spot the way it shines
    public float3 y; public float half_y;
    public float3 light; public float edge;  // how bright its surface is. edge: of a spot, where its cone ends, as 1 less a cosine; of a sheet the slant that its light gets to, as a tangent
    public float soft;                       // how quickly a spot gets bright inside of its cone
    public uint trail;                       // the way to it down the tree
    public uint number;                      // its place in Subject::lamps. Of a fire which part of its brick it is: 3 bits each for the first cell along x, y and z, then how many it is long
    public uint flags;
    public float3 shares;                    // of its light, for what scatters it, for what shines and for what lets it through
    public uint moves;                       // where among all lamps it stands once more for each moment that it is known at. 0: it stands still. Of the first of those how many they are; of one that was worked out, how far it is to the next, as a float
    public LightPicture* picture;            // of a sky. Of a fire how it glows at the corners of its cells, each as `light_in` reads it
    public Front* front;                     // with COVERED
};

// A lamp at a moment of the shutter: worked out where some move, and else right where it lies.
#ifdef MOVES
public typealias OneLamp = Lamp;
typealias OneFront = Front;
#else
public typealias OneLamp = Lamp*;
typealias OneFront = Front*;
#endif

public Lamp mixed(Lamp* a, Lamp* b, float share)
{
    Lamp l = *a;
    l.at = lerp(a.at, b.at, share);
    if (l.kind == SUN) l.at = normalize(l.at);
    if (l.kind == SPOT || l.kind == AREA || l.kind == DISK) l.x = normalize(lerp(a.x, b.x, share));
    if (l.kind == AREA || l.kind == DISK)
    {
        float3 y = lerp(a.y, b.y, share);
        l.y = normalize(y - l.x * dot(y, l.x));
    }
    l.half_x = lerp(a.half_x, b.half_x, share);
    l.half_y = lerp(a.half_y, b.half_y, share);
    l.light = lerp(a.light, b.light, share);
    l.edge = lerp(a.edge, b.edge, share);
    l.soft = lerp(a.soft, b.soft, share);
    l.moves = asuint(share);
    return l;
}

// What stands in front of a lamp, as it stands at the lamp's moment.
OneFront front_of(OneLamp l)
{
#ifdef MOVES
    Front f = *l.front;
    float share = asfloat(l.moves);
    if (!(share > 0.0)) return f;
    Front* b = l.front + 1;                  // one for each moment
    f.at = lerp(f.at, b.at, share);
    f.z = normalize(lerp(f.z, b.z, share));
    float3 x = lerp(f.x, b.x, share);
    f.x = normalize(x - f.z * dot(x, f.z));
    float3 y = lerp(f.y, b.y, share);
    f.y = normalize(y - f.z * dot(y, f.z) - f.x * dot(y, f.x));
    f.before = lerp(f.before, b.before, share);
    f.strength = lerp(f.strength, b.strength, share);
    f.focus = lerp(f.focus, b.focus, share);
    f.much = lerp(f.much, b.much, share);
    f.on_slide = lerp(f.on_slide, b.on_slide, share);
    f.shift = lerp(f.shift, b.shift, share);
    f.half_ = lerp(f.half_, b.half_, share);
    f.aside = lerp(f.aside, b.aside, share);
    f.ahead = lerp(f.ahead, b.ahead, share);
    f.long_ = lerp(f.long_, b.long_, share);
    return f;
#else
    return l.front;
#endif
}

// The way to a place on a lamp.
public struct Sent
{
    public float3 to;
    public float far;            // up to right before it
    public float3 light;         // from there. 0: it can't be seen that way
    public float chance;         // of this way, for each unit of angle
};

static const float BEFORE = 0.9999;          // of the way to a lamp: what it hangs on, right behind it, is not between
static const float FLAT = 0.01;              // below this part of the distance's square an area looks alike from everywhere on it

// The way that is off `z` by an angle, given as 1 less its cosine.
public float3 around(float3 z, float2 u, float less)
{
    float r = sqrt(max(less * (2.0 - less), 0.0)), turn = 2.0 * PI * u.y;
    float3 x = normalize(cross(abs(z.z) < 0.9 ? float3(0, 0, 1) : float3(1, 0, 0), z)), y = cross(z, x);
    return normalize(x * (r * cos(turn)) + y * (r * sin(turn)) + z * (1.0 - less));
}

public float sun_chance(float wide) { return 1.0 / (2.0 * PI * wide); }

// How much falls on what faces a sun.
public float3 falls_from(OneLamp sun) { return sun.light * (PI * sun.half_x * (2.0 - sun.half_x)); }

public bool in_sun(float3 sun, float wide, float3 to)
{
    float3 beside = to - sun;
    return 0.5 * dot(beside, beside) <= wide;
}

// How much of its light a spot sends this way.
float in_cone(OneLamp l, float3 way)
{
    // off the middle of its cone, also as 1 less a cosine
    float3 beside = way - l.x;
    float in_ = saturate((l.edge - 0.5 * dot(beside, beside)) * l.soft);
    return in_ * in_ * (3.0 - 2.0 * in_);
}

// How wide a ball is from outside, given by the squares of its radius and its distance, as 1 less a cosine.
float wide_of(float s2) { return s2 / (1.0 + sqrt(1.0 - s2)); }

Sent ask_ball(OneLamp l, float3 at, float2 u)
{
    float3 middle = l.at - at;
    float d2 = dot(middle, middle), r2 = l.half_x * l.half_x, d = sqrt(d2);
    Sent s;
    s.light = l.light;
    if (d2 <= r2)
    {
        // in it, it is bright all around
        s.to = around(float3(0, 0, 1), u, 2.0 * u.x);
        float b = dot(middle, s.to);
        s.far = (b + sqrt(max(b * b + r2 - d2, 0.0))) * BEFORE;
        s.chance = 1.0 / (4.0 * PI);
    }
    else
    {
        float all_ = wide_of(r2 / d2), less = u.x * all_;
        s.to = around(middle / d, u, less);
        s.far = max(d * (1.0 - less) - sqrt(max(r2 - d2 * less * (2.0 - less), 0.0)), 0.0) * BEFORE;
        s.chance = 1.0 / (2.0 * PI * all_);
    }
    if (l.kind == SPOT) s.light *= in_cone(l, -s.to);
    return s;
}

// The four corners of a rectangle at z = -h, as angles between the planes through its sides, and how much of what is around it covers.
float4 corners_of(float2 low, float2 high, float h, out float4 n, out float all_)
{
    float4 along = float4(low.x, high.y, high.x, low.y) - float4(high.x, low.y, low.x, high.y);
    n = float4(low.y, high.x, high.y, low.x) * along;
    n /= sqrt(h * h * along * along + n * n);
    float4 corner = acos(clamp(-n * n.yzwx, -1.0, 1.0));
    all_ = max(corner.x + corner.y + corner.z + corner.w - 2.0 * PI, 0.0);
    return corner;
}

// Evenly over all ways to a rectangle at z = -h, given by its sides (after Urena, Fajardo and King, An Area-Preserving Parametrization for
// Spherical Rectangles, 2013). `all_`: how much of what is around it covers.
float2 on_rectangle(float2 low, float2 high, float h, float2 u, out float all_)
{
    float4 n, corner = corners_of(low, high, h, n, all_);
    float k = 2.0 * PI - corner.z - corner.w;
    float a = u.x * all_ + k, f = (cos(a) * n.x - n.z) / sin(a);
    float c = clamp((f > 0.0 ? 1.0 : -1.0) / sqrt(f * f + n.x * n.x), -1.0, 1.0);
    float x = clamp(c * h / sqrt(max(1.0 - c * c, 1.0e-14)), low.x, high.x), d = sqrt(x * x + h * h);
    float from = low.y / sqrt(d * d + low.y * low.y), to = high.y / sqrt(d * d + high.y * high.y);
    float s = lerp(from, to, u.y);
    return { x, s * s < 1.0 - 1.0e-6 ? clamp(s * d / sqrt(1.0 - s * s), low.y, high.y) : high.y };
}

// A sheet as it lies before a place.
struct Before
{
    float3 way;                  // off its bright side
    float h;                     // how far the place is from its plane. 0: nothing of it shines there
    float2 half_, foot;          // the point of the plane that is right before the place, from the middle of the sheet
    float2 low, high;            // the part that shines as far aside as the place is, from `foot`
    float area;                  // of that part, where it is chosen from evenly. 0: by what is seen of it
    bool round_;                 // and then it is an ellipse

    // How bright it is there, `p` from `foot`.
    float3 light(OneLamp l, float2 p)
    {
        float2 on = (p + foot) / half_;
        return l.kind == DISK && dot(on, on) > 1.0 ? 0.0 : l.light * max(l.edge - length(p) / h, 0.0);
    }

    float chance(float2 p)
    {
        float l2 = h * h + dot(p, p);
        return l2 * sqrt(l2) / (area * h);
    }
};

Before before(OneLamp l, float3 at)
{
    Before b = {};
    b.way = cross(l.y, l.x);
    float3 from = at - l.at;
    float h = dot(from, b.way);
    if (!(h > 0.0)) return b;    // behind it, or in its plane
    b.half_ = { l.half_x, l.half_y };
    b.foot = { dot(from, l.x), dot(from, l.y) };
    float reach = l.edge * h;
    b.low = max(-b.half_, b.foot - reach);
    b.high = min(b.half_, b.foot + reach);
    float2 wide = b.high - b.low;
    if (any(wide <= 0.0)) return b;
    b.h = h;
    bool whole = all(b.low == -b.half_) && all(b.high == b.half_);
    b.low -= b.foot;
    b.high -= b.foot;
    float2 near = max(max(b.low, -b.high), 0.0);
    if (wide.x * wide.y < FLAT * (h * h + dot(near, near)))
    {
        b.round_ = l.kind == DISK && whole;
        b.area = wide.x * wide.y * (b.round_ ? PI / 4.0 : 1.0);
    }
    return b;
}

Sent ask_sheet(OneLamp l, float3 at, float2 u)
{
    Sent s = {};
    Before b = before(l, at);
    if (b.h == 0.0) return s;
    float2 p;
    if (b.area > 0.0)
    {
        if (b.round_)
        {
            float r = sqrt(u.x), turn = 2.0 * PI * u.y;
            p = b.half_ * r * float2(cos(turn), sin(turn)) - b.foot;
        }
        else p = b.low + (b.high - b.low) * u;
        s.chance = b.chance(p);
    }
    else
    {
        float all_;
        p = on_rectangle(b.low, b.high, b.h, u, all_);
        if (!(all_ > 0.0)) return s;
        s.chance = 1.0 / all_;
    }
    s.far = sqrt(b.h * b.h + dot(p, p));
    s.to = (l.x * p.x + l.y * p.y - b.way * b.h) / s.far;
    s.far *= BEFORE;
    s.light = b.light(l, p);
    return s;
}

// What comes from a sun or a sky that way, with how likely it is to be asked so.
public Sent comes_from(OneLamp l, float3 to)
{
    Sent s = { to, ENDLESS, 0.0, 0.0 };
    if (l.kind == SKY)
    {
        float3 own = { dot(to, l.at), dot(to, l.x), dot(to, l.y) };
        s.light = l.light * shines_from(l.picture, own);
        s.chance = chance_of_way(l.picture, own);
    }
    else if (in_sun(l.at, l.half_x, to))
    {
        s.light = l.light;
        s.chance = sun_chance(l.half_x);
    }
    return s;
}

Sent ask_sky(OneLamp l, float2 u)
{
    Sent s = { 0.0, ENDLESS, 0.0, 1.0 };
    float3 own = choose_way(l.picture, u, s.chance);
    s.to = normalize(l.at * own.x + l.x * own.y + l.y * own.z);
    if (s.chance > 0.0) s.light = l.light * shines_from(l.picture, own);
    return s;
}

// What a ray that goes `to` this way from `at` finds of a lamp that is neither sun nor sky: the same numbers as from `ask_one`, had it chosen this way.
public Sent hit(OneLamp l, float3 at, float3 to)
{
    Sent s = {};
    s.to = to;
    if (l.kind == AREA || l.kind == DISK)
    {
        Before b = before(l, at);
        float down = -dot(to, b.way);
        if (b.h == 0.0 || !(down > 0.0)) return s;
        float far = b.h / down;
        float2 p = { dot(to, l.x) * far, dot(to, l.y) * far };
        if (any(p < b.low) || any(p > b.high)) return s;
        s.far = far * BEFORE;
        s.light = b.light(l, p);
        if (b.area > 0.0) { s.chance = b.chance(p); return s; }
        float4 n;
        float all_;
        corners_of(b.low, b.high, b.h, n, all_);
        if (!(all_ > 0.0)) { s.light = 0.0; return s; }
        s.chance = 1.0 / all_;
        return s;
    }
    float3 middle = l.at - at;
    float along = dot(middle, to), d2 = dot(middle, middle), r2 = l.half_x * l.half_x;
    float3 aside = middle - to * along;
    float in2 = r2 - dot(aside, aside);
    bool inside = d2 <= r2;
    if (!(in2 > 0.0) || !(inside || along > 0.0)) return s;
    s.far = max(inside ? along + sqrt(in2) : along - sqrt(in2), 0.0) * BEFORE;
    s.chance = 1.0 / (inside ? 4.0 * PI : 2.0 * PI * wide_of(r2 / d2));
    s.light = l.kind == SPOT ? l.light * in_cone(l, -to) : l.light;
    return s;
}

// Whether a door is in the way from `at`, which goes `to` a lamp that is `far`.
bool by_door(OneFront f, float3 at, float3 to, float far)
{
    for (uint i = 0; i < 4; i++)
    {
        uint k = i / 2;
        float side = (i & 1) == 0 ? -1.0 : 1.0, sin_ = f.aside[i], cos_ = f.ahead[i];
        // across the edge it hangs on, from there
        float a = at[k] * side - f.half_[k], da = to[k] * side;
        float t = -(a * cos_ + at.z * sin_) / (da * cos_ + to.z * sin_);
        if (!(t > 0.0 && t < far)) continue;
        float along = (a + da * t) * sin_ - (at.z + to.z * t) * cos_;
        if (along >= 0.0 && along <= f.long_ && abs(at[1 - k] + to[1 - k] * t) <= f.half_[1 - k]) return true;
    }
    return false;
}

// How much of a lamp's light gets to `at` by this way through what stands in front of it. Nothing of that is ever seen itself.
public float3 through(OneLamp l, float3 at, float3 to, float far)
{
    if ((l.flags & COVERED) == 0) return 1.0;
    OneFront f = front_of(l);
    float3 off = at - f.at, q = { dot(off, f.x), dot(off, f.y), dot(off, f.z) }, w = { dot(to, f.x), dot(to, f.y), dot(to, f.z) };
    float3 light = 1.0;
    if (f.profile != nullptr) light = shines_from(f.profile, q / max(length(q), 1.0e-20)) * f.much;
    if (f.slide == nullptr && f.long_ <= 0.0) return light;
    // where the slide is seen from: the place that shines, or the middle of the lamp as far as it is in focus. Not in an `if` of its own that
    // returns: after one, Mesa's driver for no card reads what comes next even when no ray is left, from nowhere
    float3 v = f.focus > 0.0 ? (q + w * far) * (1.0 - f.focus) - q : w;
    if (!(w.z > 0.0 && v.z > 0.0)) return 0.0; // all of it comes out in front
    if (f.slide != nullptr)
    {
        // also for a place before the slide, as if that stood closer: so nothing in between is lit otherwise
        float2 p = q.xy - v.xy * ((f.before + q.z) / v.z);
        float2 on = { dot(f.on_slide.xy, p) + f.shift.x, dot(f.on_slide.zw, p) + f.shift.y };
        float3 passes = 0.0;
        if ((f.has & REPEATS) != 0 || all(on >= 0.0) && all(on <= 1.0))
        {
            passes = on_picture(f.slide, frac(on), (f.has & REPEATS) != 0);
            if ((f.has & TURNED_ROUND) != 0) passes = max(1.0 - passes, 0.0);
        }
        light *= lerp(1.0, passes, f.strength);
    }
    return f.long_ > 0.0 && by_door(f, q, w, far) ? 0.0 : light;
}

#ifdef SMOKES
// A brick of smoke that glows, or a part of one: every place in it gives light to all sides, and a way through it gathers that of all places on it. Who asks takes a
// place in the brick by chance, and with that a way. How likely that way is follows from how much of the brick lies on it. In it or right
// beside it, half of the time any way will do: a short way through a corner would hardly ever be taken, and then count for far too much.
struct Glows
{
    float3 from, way;            // the ray, with the part from 0 to 1
    float2 part;                 // of the ray that is in there
    int3 first;                  // cell of the brick
    int cells;
    float chance;                // that a place by chance lies this way, for each unit of angle
    uint* corners;

    bool none() { return !(part.x < part.y); }
    bool beside() { return all(abs(from - 0.5) < 1.0); }

    float3 corner(int i) { return light_in(corners[i]); }

    float3 at(float far)
    {
        float3 p = (from + way * far) * float(cells);
        int3 c = clamp(int3(floor(p)), 0, cells - 1);
        float3 t = saturate(p - float3(c));
        c += first;
        int i = c.x + CORNERS * (c.y + CORNERS * c.z);
        static const int Y = CORNERS, Z = CORNERS * CORNERS;
        worked++;
        float3 low = lerp(lerp(corner(i), corner(i + 1), t.x), lerp(corner(i + Y), corner(i + Y + 1), t.x), t.y);
        float3 high = lerp(lerp(corner(i + Z), corner(i + Z + 1), t.x), lerp(corner(i + Z + Y), corner(i + Z + Y + 1), t.x), t.y);
        return lerp(low, high, t.z);
    }
};

Glows glows_along(OneLamp l, float3 at, float3 to)
{
    float3 a = l.x, b = l.y, c = { l.half_x, l.half_y, l.edge }, bc = cross(b, c), ca = cross(c, a), ab = cross(a, b), from = at - l.at;
    float large = dot(a, bc);
    Glows g;
    g.from = float3(dot(bc, from), dot(ca, from), dot(ab, from)) / large;
    g.way = float3(dot(bc, to), dot(ca, to), dot(ab, to)) / large;
    g.part = part_in(0.0, 1.0, g.from, g.way, 0.0, ENDLESS);
    float n = g.part.x, f = g.part.y;
    g.chance = (f - n) * (f * f + f * n + n * n) / (3.0 * abs(large));
    if (g.beside()) g.chance = 0.5 * g.chance + 0.5 / (4.0 * PI);
    g.first = { int(l.number & 7), int((l.number >> 3) & 7), int((l.number >> 6) & 7) };
    g.cells = int(l.number >> 9);
    g.corners = (uint*)l.picture;
    return g;
}

Sent ask_fire(OneLamp l, float3 at, float2 u)
{
    Dice dice = { asuint(u.x) * 0x9e3779b1u ^ asuint(u.y) };
    float3 c = { l.half_x, l.half_y, l.edge }, way = l.at + l.x * u.x + l.y * u.y + c * dice.next() - at;
    Sent s = {};
    float d = length(way);
    if (!(d > 0.0)) return s;
    s.to = way / d;
    Glows g = glows_along(l, at, s.to);
    if (g.beside() && dice.next() < 0.5)
    {
        s.to = around(float3(0, 0, 1), u, 2.0 * u.x);
        g = glows_along(l, at, s.to);
    }
    if (g.none() || !(g.chance > 0.0)) return s;
    // of all that glows on this way one place stands for the rest. What is before it takes its share
    s.far = lerp(g.part.x, g.part.y, dice.next());
    s.light = l.light * g.at(s.far) * (g.part.y - g.part.x);
    s.chance = g.chance;
    s.far *= BEFORE;
    return s;
}

// All light of a fire on this stretch of a ray, with how likely it is to be asked this way from where the ray began.
public Sent through_fire(OneLamp l, float3 at, float3 to, float near, float far)
{
    Sent s = {};
    s.to = to;
    Glows g = glows_along(l, at, to);
    float2 part = { max(g.part.x, near), min(g.part.y, far) };
    if (!(part.x < part.y)) return s;
    // a place by chance in every two cells
    uint many = clamp(uint(ceil((part.y - part.x) * length(g.way) * (0.5 * float(g.cells)))), 1u, uint(CELLS));
    Dice dice = { asuint(to.x) ^ asuint(to.y) * 0x9e3779b1u ^ asuint(at.x + at.y) * 0x85ebca6bu ^ l.trail ^ l.number };
    float each = (part.y - part.x) / float(many);
    for (uint i = 0; i < many; i++) s.light += g.at(part.x + (float(i) + dice.next()) * each);
    s.light *= l.light * each;
    s.chance = g.chance;
    return s;
}
#endif

public Sent ask_one(OneLamp l, float3 at, float2 u)
{
    switch (l.kind)
    {
        case SUN: return { around(l.at, u, u.x * l.half_x), ENDLESS, l.light, sun_chance(l.half_x) };
        case SKY: return ask_sky(l, u);
        case AREA:
        case DISK: return ask_sheet(l, at, u);
#ifdef SMOKES
        case FIRE: return ask_fire(l, at, u);
#endif
        default: return ask_ball(l, at, u);
    }
}
