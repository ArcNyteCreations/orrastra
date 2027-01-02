// SPDX-License-Identifier: GPL-3.0-or-later
// A shape on the graphics card, of any kind and with any number of steps: its value at a place, and where a ray meets it.
// src/written.rs makes the list of steps and says how it works; the answers are those of src/gauge.rs, and render/tests/shapes.rs holds
// the two together. Which steps matter where, cells.slang finds out.
module recipe;
import bevel;
import solids;

public struct Step
{
    public float3 at; public uint bits;     // the kind in the low 8, how it is joined, the seam, and what is flat
    public float3 x; public float a;        // the way to its own space, by rows, for what is counted from `at`
    public float3 y; public float b;
    public float3 z; public float c;
    public float d, e, f, g;
    public float h, seam, cost, deep;       // deep: farther from 0 than this the value that comes out doesn't matter
};

// Which steps matter in one small cube of space: `many` numbers from `first` on in the recipe's lists. Or it is cut into 4 x 4 x 4
// smaller ones, which are block `first`. Without any there is no surface in it, and none nearer to its middle than `clear`, which is below 0
// where all of it is inside.
public struct Cell { public uint first, many; public float clear; };
public static const uint CUT_UP = 0xffffffff;
// Of a list, beside how many: it is solids alone, each joined to what is in hand. Nearly all are, and most of a ray's time goes there.
public static const uint SIMPLE = 1u << 30;

public struct Recipe
{
    public Step* steps;
    public float4* data;
    public Cell* cells;                     // in blocks of 64, for many recipes
    public uint* lists;                     // the same
    public float3 low; public float size;   // where the coarsest cells begin, and the side of each
    public uint3 count; public uint many;   // coarsest cells each way, and steps
    public uint block;                      // the first of theirs
    public uint first;                      // where the list of all steps begins
    public uint blocks_left, lists_left;    // while its cells are made: so much room it has left for them, in blocks and in numbers
    public float deep; public uint spare;   // so far under its surface the value is right everywhere
};

// Whether any shape has steps that read many pieces, one after the other, or bevels. Even where no ray meets one, that code keeps numbers of
// every ray waiting (on an RTX 4080 a hall without pieces was drawn 22 % slower, on an RTX 4090 one without bevels 6 %), so programs come with
// and without it.
#ifdef PIECES
public static const bool THERE_ARE_PIECES = true;
#else
public static const bool THERE_ARE_PIECES = false;
#endif

// The kinds of step: `Kind` in src/written.rs.
public static const uint BOX = 0, CIRCLE = 1, SIDES = 2, DRAWN = 3, CONE = 4, TORUS = 5, HALF_SPACE = 6, REVOLVED = 7, TUBE = 8,
    SWEEP = 9, GYROID = 10, SCHWARZ_P = 11, CUBIC = 12, EDGE = 13, RIM = 14, SHEETS = 15, BEVEL = 16, LEANED = 17, FACET = 18, THREAD = 19,
    ARC = 20, LOFT = 21;
public static const uint JOIN = 32, SHELL = 33, OFFSET = 34, KNURL = 35, RIPPLES = 36, BUMPS = 37, NOISE = 38, PICTURE = 39, TILES = 40;
public static const uint MIRROR = 48, BEND = 49, TWIST = 50, TAPER = 51, WAVE = 52, CAGE = 53, CURVE = 54, FLOW = 55, BACK = 63;
public static const uint BEGINS = 0, UNION = 1, SUBTRACT = 2, INTERSECT = 3, BETWEEN = 4, NEAREST = 5;
public static const uint SHARP = 0, ROUND = 1, CHAMFER = 2, SMOOTH = 3, COLUMNS = 4, STAIRS = 5, PIPE = 6, ENGRAVE = 7, GROOVE = 8,
    TONGUE = 9, SUNK = 10, SUNK_V = 11, SUNK_ROUND = 12;
public static const uint SWAPPED = 1u << 15;
static const uint FLAT_CORNER = 1u << 16, FLAT_LOW = 1u << 17, FLAT_HIGH = 1u << 18, CUT_ENDS = 1u << 19, BLOCK = 1u << 20;

// What a list says of a step besides its number, where the steps before it were left out: it begins a value, or the opposite of it; or
// it is no step, and the value in hand becomes its opposite.
public static const uint NUMBER = 0x3fffffff, AS_WRITTEN = 0, ALONE = 1, OPPOSITE = 2, TURN = 3;

public static const uint ASIDE = 13;        // values put aside at once, one more than src/written.rs allows
public static const uint FOLDS = 4;
public static const float FAR = 1.0e30;

public uint kind_of(Step* s) { return s.bits & 0xff; }
public uint how_of(Step* s) { return (s.bits >> 8) & 7; }
public uint seam_of(Step* s) { return (s.bits >> 11) & 15; }
public uint axis_of(Step* s) { return (s.bits >> 16) & 3; }
uint toward_of(Step* s) { return (s.bits >> 18) & 3; }

// What was looked at so far, for whoever counts and for whoever must stop in time.
public static uint looks = 0, solids = 0;
// No ray starts inside of anything, or it doesn't matter: a program that says so is shorter and quicker.
public static bool outside_only = false;

public float3 own(Step* s, float3 p) { p -= s.at; return float3(dot(p, s.x), dot(p, s.y), dot(p, s.z)); }

// The solids. ---------------------------------------------------------------------------------------------------------------------------

float ended(Step* s, float side, float low, float high)
{
    bool cuts = (s.bits & CUT_ENDS) != 0;
    side = cuts && s.e <= 0.0 ? max(side, low) : both(side, low, s.e, (s.bits & FLAT_LOW) != 0);
    return cuts && s.f <= 0.0 ? max(side, high) : both(side, high, s.f, (s.bits & FLAT_HIGH) != 0);
}

// How far a place is from an outline that has grown by so much. `n`: the first two numbers of the solid. `line`: how far it is from the drawn
// one, for a solid that has one.
float beside(Step* s, uint kind, float2 n, float2 q, float line, float grown)
{
    float side;
    if (kind == BOX)
    {
        float2 sides = abs(q) - n - grown;
        side = both(sides.x, sides.y, s.d, (s.bits & FLAT_CORNER) != 0);
    }
    else if (kind == CIRCLE) side = length(q) - n.x - grown;
    else if (kind == SIDES) side = regular(q, uint(n.y), n.x, s.h, s.d) - grown;
    else side = line - s.d - grown;
    return s.g > 0.0 ? max(side, -side - s.g) : side;
}

// How far a place is from the line of an outline: its first point and how many are `n`.
float to_line(Recipe* r, Step* s, float2 n, float2 q)
{
    return s.h >= 0.0 ? drawn_near(q, r.data + uint(s.h)) : drawn(q, r.data + uint(n.x), uint(n.y));
}

float pulled(Step* s, uint kind, float3 l, float line)
{
    if ((s.bits & BLOCK) != 0)
    {
        float2 sides = abs(l.xy) - float2(s.a, s.b);
        float end = abs(l.z) - s.c;
        if (s.d <= 0.0) return both(both(sides.x, sides.y, 0.0, false), end, 0.0, false);
        float cut = max(max(sides.x + sides.y, sides.y + end), sides.x + end) + s.d;
        return max(max(max(sides.x, sides.y), end), cut * ROOT);
    }
    return ended(s, beside(s, kind, float2(s.a, s.b), l.xy, line, 0.0), -s.c - l.z, l.z - s.c);
}

// The same where the sides lean: at each height they have moved out by so much. Two numbers of the step lie in `data` then, with those of
// the lean.
float leaned(Recipe* r, Step* s, float3 l)
{
    float4 n = r.data[uint(s.a)], more = r.data[uint(s.a) + 1];
    uint kind = uint(more.x);
    float line = kind == DRAWN ? to_line(r, s, n.xy, l.xy) : 0.0;
    // the ends lean too: how much higher the bottom and the top lie with each unit along x and y
    float4 ends = r.data[uint(s.a) + 2];
    float low = (dot(ends.xy, l.xy) - s.c - l.z) / sqrt(1.0 + dot(ends.xy, ends.xy));
    float high = (l.z - s.c - dot(ends.zw, l.xy)) / sqrt(1.0 + dot(ends.zw, ends.zw));
    return ended(s, more.y * beside(s, kind, n.xy, l.xy, line, n.z * (l.z - n.w)), low, high);
}

float cone(Step* s, float3 l)
{
    float2 q = float2(length(l.xy), l.z), k1 = float2(s.b, s.c), k2 = float2(s.b - s.a, 2.0 * s.c);
    float2 ca = float2(q.x - min(q.x, q.y < 0.0 ? s.a : s.b), abs(q.y) - s.c);
    float2 cb = q - k1 + k2 * saturate(dot(k1 - q, k2) / dot(k2, k2));
    return (cb.x < 0.0 && ca.y < 0.0 ? -1.0 : 1.0) * sqrt(min(dot(ca, ca), dot(cb, cb)));
}

// Ridges around a rod: a and b are its radii outside and between them, c from one ridge to the next, d half its height.
float thread(Step* s, float3 l)
{
    float out = length(l.xy), turns = l.z / s.c - (out > 0.0 ? atan2(l.y, l.x) : 0.0) / 6.28318530718;
    float beside = abs(s.c) * (abs(turns - round(turns)) - 0.0625), over = out - s.a;
    float ridge = max(over, 0.5 * over + 0.86602540378 * beside);
    return max(min(ridge, out - s.b) * s.e, abs(l.z) - s.d);
}

float lattice(Step* s, uint kind, float3 l)
{
    float cell = s.a, v;
    if (kind == CUBIC)
    {
        float3 q = l + 0.5 * cell;
        q = abs(q - cell * floor(q / cell) - 0.5 * cell);
        v = min(length(q.yz), min(length(q.xz), length(q.xy)));
    }
    else
    {
        float2 x = turned(l.x / cell), y = turned(l.y / cell), z = turned(l.z / cell);
        float steep = (kind == GYROID ? 1.5 : 1.6) * 6.28318530718 / cell;
        v = abs(kind == GYROID ? x.x * y.y + y.x * z.y + z.x * x.y : x.y + y.y + z.y) / steep;
    }
    return v - 0.5 * s.b;
}

// Between the sharp edge of two faces and what replaces it.
float taken(float a, float b, float size, bool flat_, bool outside)
{
    return outside ? max(max(a, b), -both(a, b, size, flat_)) : max(-both(-a, -b, size, flat_), -min(a, b));
}

float edge(Recipe* r, Step* s, float3 l)
{
    float4* row = r.data + uint(s.a);
    float3 to = l - row[2].xyz, q = abs(l) - float3(s.b, s.c, s.d);
    float body = taken(dot(to, row[0].xyz), dot(to, row[1].xyz), s.e, s.f != 0.0, s.g != 0.0);
    return max(body, length(max(q, 0.0)) + min(max(q.x, max(q.y, q.z)), 0.0));
}

float rim(Step* s, float3 l)
{
    float past = length(l.xy) - s.a;
    float body = taken(l.z, s.c != 0.0 ? -past : past, s.b, s.d != 0.0, s.e != 0.0);
    return max(body, length(float2(l.z, past)) - 2.5 * s.b);
}

float tube(Step* s, float3 l)
{
    float t = l.z, on = clamp(t, s.d != 0.0 ? -FAR : 0.0, s.e != 0.0 ? FAR : s.a);
    float round_ = length(float3(l.xy, t - on)) - lerp(s.b, s.c, saturate(t / s.a));
    float past = max(s.d != 0.0 ? -t : -FAR, s.e != 0.0 ? t - s.a : -FAR);
    return corner(round_, past) * s.f;
}

// A round wire along a part of a circle, seen from its middle: `Bend` in src/sweep.rs says how.
float arc(Step* s, float3 l)
{
    float round_ = s.a, back = s.b, half_ = s.c, sin_ = round_ * half_, cos_ = 1.0 + round_ * back;
    bool2 flat_ = bool2(s.g == 1.0 || s.g == 3.0, s.g >= 2.0);
    float2 past = (float2(-l.y, l.y) - half_) * cos_ - (l.x - back) * sin_;
    bool after = l.y > 0.0;
    float near = after ? past.y : past.x;
    if (near > 0.0)
    {
        float from = length(float2((l.x - back) * cos_ + (abs(l.y) - half_) * sin_, l.z)), radius = after ? s.e : s.d;
        return ((after ? flat_.y : flat_.x) ? corner(from - radius, near) : length(float2(from, near)) - radius) * s.f;
    }
    float2 to = float2(1.0 + round_ * l.x, round_ * l.y);
    float out_ = (2.0 * l.x + round_ * dot(l.xy, l.xy)) / (length(to) + 1.0), radius = s.d;
    if (s.d != s.e) radius = lerp(s.d, s.e, 0.5 + 0.5 * atan2(to.y, to.x) / atan2(sin_, cos_));
    return corner(length(float2(out_, l.z)) - radius, max(flat_.x ? past.x : -FAR, flat_.y ? past.y : -FAR)) * s.f;
}

// An outline carried along a line: src/sweep.rs says what these do.
// Of one that bends `z`, `x` and `y` are so in its middle, `round_` points away from what it bends around and is 1 through the radius long,
// and `high` is how far its middle lies from the straight way.
struct Leg
{
    float3 from; float long_; float3 to; float size; float3 z; float size2; float3 x; float tilt; float3 y; float tilt2; float3 round_; float high;
    bool bends() { return any(round_ != 0.0); }
};
struct Turn { float3 next, hinge, out_, last; bool is_one; };
struct Swept
{
    float4* head;
    int many() { return int(head[0].x); }
    Leg* leg(int i) { return (Leg*)(head + 2) + i; }
    // -1: it ends there
    int neighbor(int i, bool after)
    {
        int n = many(), next = after ? i + 1 : i - 1;
        return head[0].y == 0.0 && (next < 0 || next >= n) ? -1 : (next + n) % n;
    }
};

float past_ends(Swept w, int i, float2 past)
{
    return max(w.neighbor(i, false) < 0 ? past.x : -FAR, w.neighbor(i, true) < 0 ? past.y : -FAR);
}

// Where a leg goes at one of its ends, and there away from what it bends around.
struct Ways { float3 z, out_, across, middle; };

Ways ways_at(Leg* leg, bool after)
{
    Ways w = { leg.z, 0.0, 0.0, 0.0 };
    if (!leg.bends()) return w;
    float round_ = length(leg.round_), sin_ = round_ * 0.5 * length(leg.to - leg.from) * (after ? -1.0 : 1.0), cos_ = 1.0 - round_ * leg.high;
    w.middle = leg.round_ / round_;
    w.z = leg.z * cos_ + w.middle * sin_;
    w.out_ = w.middle * cos_ - leg.z * sin_;
    w.across = cross(w.middle, leg.z);
    return w;
}

// A place as a leg has it: beside its line, as in its middle, how far along it, and how far past the planes at its ends.
struct Seen { float3 off; float t; float2 past; };

Seen seen(Leg* leg, float3 p)
{
    Seen s;
    if (!leg.bends())
    {
        s.off = p - leg.from;
        s.t = dot(s.off, leg.z);
        s.past = float2(-s.t, s.t - leg.long_);
        return s;
    }
    float round_ = length(leg.round_), half_ = 0.5 * length(leg.to - leg.from), back = -leg.high;
    float3 out_ = leg.round_ / round_, across = cross(out_, leg.z), l = p - 0.5 * (leg.from + leg.to) + out_ * back;
    float x = dot(l, out_), y = dot(l, leg.z), sin_ = round_ * half_, cos_ = 1.0 + round_ * back;
    s.past = (float2(-y, y) - half_) * cos_ - (x - back) * sin_;
    bool after = y > 0.0;
    float off;
    if ((after ? s.past.y : s.past.x) > 0.0)
    {
        off = (x - back) * cos_ + (abs(y) - half_) * sin_;
        s.t = after ? leg.long_ : 0.0;
        if (after) s.past.x = min(s.past.x, 0.0); else s.past.y = min(s.past.y, 0.0);
    }
    else
    {
        float2 to = float2(1.0 + round_ * x, round_ * y);
        off = (2.0 * x + round_ * (x * x + y * y)) / (length(to) + 1.0);
        s.t = clamp(0.5 * leg.long_ + atan2(to.y, to.x) / round_, 0.0, leg.long_);
    }
    s.off = out_ * off + across * dot(l, across);
    return s;
}

// A place in a leg that bends, taken round to one of its ends. At least `near` of the way there is as far as it is to that end.
float3 carried(Leg* leg, float3 p, bool after, inout float near)
{
    if (!leg.bends()) return p;
    Seen s = seen(leg, p);
    Ways w = ways_at(leg, after);
    near = max(near * cos(0.5 * length(leg.round_) * (after ? leg.long_ - s.t : s.t)), 0.5);
    return (after ? leg.to : leg.from) + w.out_ * dot(s.off, w.middle) + w.across * dot(s.off, w.across);
}

float profile(Swept w, int i, float3 off, float t)
{
    Leg* leg = w.leg(i);
    float part = saturate(t / leg.long_), size = lerp(leg.size, leg.size2, part);
    float2 turn = turned(lerp(leg.tilt, leg.tilt2, part) * 0.15915494309);
    float a = dot(off, leg.x), b = dot(off, leg.y), u = turn.y * a + turn.x * b, v = turn.y * b - turn.x * a;
    float3 numbers = w.head[1].xyz;
    if (w.head[0].w == 0.0)
        return corner(abs(u) - (numbers.x * size - numbers.z), abs(v) - (numbers.y * size - numbers.z)) - numbers.z;
    float by = max(size, 1.0e-12);
    return drawn(float2(u, v) / by, w.head + 2 + 6 * w.many(), uint(numbers.x)) * size;
}

Turn turn_at(Swept w, int i)
{
    Turn t = {};
    int next = w.neighbor(i, true);
    if (next < 0) return t;
    float3 z = ways_at(w.leg(i), true).z;
    t.next = ways_at(w.leg(next), false).z;
    float on = dot(z, t.next);
    float3 out_ = z * on - t.next, across = cross(z, t.next);
    if (dot(across, across) < 1.0e-12) return t;
    t.is_one = true;
    t.hinge = normalize(across);
    t.out_ = normalize(out_);
    t.last = normalize(z - t.next * on);
    return t;
}

// How far a place is from a leg, or from the corner at its end: from its side, how far past the end of that corner it is, and how far past
// both ends of the leg. All of an outline is worked out here only: it is most of what a sweep makes the card's programs long with.
float4 at_leg(Swept w, int i, float3 p, bool in_corner, Turn turn)
{
    Leg* leg = w.leg(i);
    Seen s;
    float past = 0.0;
    if (in_corner)
    {
        Ways end = ways_at(leg, true);
        float3 from = p - leg.to, along = turn.hinge * dot(from, turn.hinge);
        float high = length(from - along), side = max(max(dot(from, turn.last), dot(from, turn.out_)), 0.0);
        bool inside = dot(from, turn.next) < 0.0 && dot(from, end.z) > 0.0;
        s.off = turn.out_ * (inside ? high : side) + along;
        if (leg.bends()) s.off = end.middle * dot(s.off, end.out_) + end.across * dot(s.off, end.across);
        past = inside ? 0.0 : sqrt(max(high * high - side * side, 0.0));
        s.t = leg.long_;
        s.past = 0.0;
    }
    else s = seen(leg, p);
    float d = profile(w, i, s.off, s.t);
    return in_corner ? float4(d, past, 0.0, 0.0) : float4(corner(d, past_ends(w, i, s.past)), 0.0, s.past);
}

// The nearest place on the far side of two planes through the middle.
float3 into(float3 p, float3 one, float3 two)
{
    float3 a = p - one * min(dot(p, one), 0.0), b = p - two * min(dot(p, two), 0.0);
    if (dot(a, two) >= -1.0e-5 * length(p)) return a;
    if (dot(b, one) >= -1.0e-5 * length(p)) return b;
    float3 hinge = normalize(cross(one, two));
    return hinge * dot(p, hinge);
}

// How deep a place in it is, no deeper than `deep`: along the legs before it and after it, as far as it matters.
float goes_on(Swept w, int begin, float3 p, float deep)
{
    int many = min(w.many(), 64);
    for (int side = 0; side < 2; side++)
    {
        bool after = side == 1;
        float3 at = p;
        float near = 1.0;
        int i = begin;
        for (int k = 0; k < many; k++)
        {
            int next = w.neighbor(i, after);
            if (next < 0) break;
            at = carried(w.leg(i), at, after, near);
            int one = after ? i : next, two = after ? next : i;
            float3 stop = w.leg(one).to, z = ways_at(w.leg(one), true).z, from = at - stop;
            Turn turn = turn_at(w, one);
            float3 start = turn.is_one ? turn.next : z;
            // beside a corner a place may lie beside both legs: the other one is reached only past the end of its own
            float3 first = stop + into(from, -z, after ? -z : -start), second = stop + into(from, after ? z : start, start);
            for (int j = 0; j < (turn.is_one ? 3 : 2); j++)
            {
                if (j == 1 && !after && k == 0) continue; // it begins there, or around the other end
                float3 to = j == 0 ? first : j == 1 ? second : at;
                float4 d = at_leg(w, j == 1 ? two : one, to, j == 2, turn);
                float far = near * length(to - p);
                deep = min(deep, max(j == 2 ? max(d.y - far, far) : far, -d.x));
            }
            at = after ? second : first;
            solids += 4;
            if (near * length(at - p) >= deep) break;
            i = next;
        }
    }
    return deep;
}

float sweep(Recipe* r, Step* s, float3 p)
{
    Swept w = { r.data + uint(s.a) };
    int i = int(s.b);
    Turn turn = turn_at(w, i);
    float d = FAR;
    for (int j = 0; j < (turn.is_one ? 2 : 1); j++)
    {
        float4 a = at_leg(w, i, p, j == 1, turn);
        // right between two legs is past neither
        float hair = 1.0e-6 * w.leg(i).long_;
        if (j == 0 && a.z > hair && w.neighbor(i, false) >= 0) a.y = a.z;
        if (j == 0 && a.w > hair && w.neighbor(i, true) >= 0) a.y = a.w;
        d = min(d, a.y > 0.0 ? corner(a.x, a.y) : a.x);
    }
    if (d < 0.0) d = -goes_on(w, i, p, -d);
    return d * w.head[0].z;
}

// So many times as fast as the distance is a jump.
static const float STEEP = 8.0;

// A solid that goes through outlines one over the other: src/loft.rs says what these do.
struct Form { float kind, first, many, none; float2 half_, none2; };
struct Floor { float z, by, mixes, slope; float4 ways[6], more[6]; float tall, steep, none, none2; Form forms[2]; };

// How far a place is from an outline whose box has this half.
float around(Recipe* r, Form* form, float2 q, float2 half_)
{
    if (form.kind == 1.0) return corner(abs(q.x) - half_.x, abs(q.y) - half_.y);
    float2 by = half_ / form.half_, own_ = q / by;
    return (form.kind == 0.0 ? length(own_) - 1.0 : drawn(own_, r.data + uint(form.first), uint(form.many))) * min(by.x, by.y);
}

// `aside`: how far it looks from its sides at this height.
float loft(Recipe* r, Step* s, float3 l, out float aside)
{
    float4* head = r.data + uint(s.a);
    Floor* floors = (Floor*)(head + 2);
    uint low = 0, high = uint(head[0].x);
    while (high - low > 1)
    {
        uint middle = (low + high) / 2;
        if (floors[middle].z <= l.z) low = middle; else high = middle;
    }
    Floor* f = floors + low;
    float t = saturate((l.z - f.z) * f.by), u = 1.0 - t, t2 = t * t, u2 = u * u;
    float share[6] = { u2 * u2 * u, 5.0 * t * u2 * u2, 10.0 * t2 * u2 * u, 10.0 * t2 * t * u2, 5.0 * t2 * t2 * u, t2 * t2 * t };
    float4 way = 0.0;
    float2 more = 0.0;
    for (uint i = 0; i < 6; i++) { way += share[i] * f.ways[i]; more += share[i] * f.more[i].xy; }
    float2 turn = turned(more.x), p = l.xy - way.xy, q = float2(turn.y * p.x + turn.x * p.y, turn.y * p.y - turn.x * p.x);
    // all of it lies in this circle
    float out_ = length(q), circle = head[0].y * max(way.z, way.w);
    if (out_ > circle) q *= circle / out_;
    float side = 0.0;
    for (uint i = 0; i < (f.mixes != 0.0 ? 2 : 1); i++)
    {
        float one = around(r, &f.forms[i], q, way.zw);
        side = i == 0 ? one : lerp(side, one, more.y);
    }
    if (out_ > circle) side = length(float2(max(side, 0.0), out_ - circle));
    aside = side;
    float on = 5.0 * t, k = min(floor(on), 4.0), nearer = lerp(f.more[uint(k)].z, f.more[uint(k) + 1].z, on - k);
    side = min(side, head[0].z) * nearer + max(side - head[0].z, 0.0) * head[0].w;
    return corner(side, max(head[1].x - l.z, l.z - head[1].y));
}

// A part of a smooth surface, so little bent that the nearest place on it is found from its middle: src/nurbs.rs cuts a surface into such.

// A place on it: from there to `l`, and how it changes along each side, once and twice.
struct OnSheet { float3 to, u, v, uu, uv, vv; };

// How much the next point along a side counts, and how that changes once and twice: a number of ways to choose so many times a power of `t`.
// Each point also takes `1 - t` once from all before it. So nothing is kept in a list, and at both ends a point counts alone, to the last digit.
struct Counts
{
    float3 by;
    uint i, many;

    __init(uint many_) { by = float3(1.0, 0.0, 0.0); i = 0; many = many_; }
    [mutating] void next(float t)
    {
        by = float(many - 1 - i) / float(i + 1) * float3(by.x * t, by.y * t + by.x, by.z * t + 2.0 * by.y);
        i++;
    }
};

OnSheet on_sheet_any(float4* points, uint2 order, float2 t, float3 l)
{
    float2 less = 1.0 - t;
    float4 at = 0.0, u = 0.0, v = 0.0, uu = 0.0, uv = 0.0, vv = 0.0;
    Counts us = Counts(order.x);
    for (uint i = 0; i < order.x; i++)
    {
        float4 row = 0.0, once = 0.0, twice = 0.0;
        Counts vs = Counts(order.y);
        for (uint j = 0; j < order.y; j++)
        {
            float4 p = points[i * order.y + j];
            twice = twice * less.y - 2.0 * once + vs.by.z * p;
            once = once * less.y - row + vs.by.y * p;
            row = row * less.y + vs.by.x * p;
            vs.next(t.y);
        }
        uu = uu * less.x - 2.0 * u + us.by.z * row;
        uv = uv * less.x - v + us.by.y * once;
        u = u * less.x - at + us.by.y * row;
        vv = vv * less.x + us.by.x * twice;
        v = v * less.x + us.by.x * once;
        at = at * less.x + us.by.x * row;
        us.next(t.x);
    }
    // the points come times their weights
    float over = 1.0 / at.w;
    float3 s = at.xyz * over, su = (u.xyz - s * u.w) * over, sv = (v.xyz - s * v.w) * over;
    return { l - s, su, sv, (uu.xyz - 2.0 * su * u.w - s * uu.w) * over, (uv.xyz - su * v.w - sv * u.w - s * uv.w) * over,
        (vv.xyz - 2.0 * sv * v.w - s * vv.w) * over };
}

// The same with as many points along each side as the program knows. All of them are read at once then: a card waits long for each read, but no
// longer for many that don't wait for each other.
OnSheet on_sheet_of<let M : int, let N : int>(float4* points, float2 t, float3 l)
{
    const uint2 order = uint2(M, N);
    float4 all_[M * N];
    [ForceUnroll]
    for (int i = 0; i < M * N; i++) all_[i] = points[i];
    float2 less = 1.0 - t;
    float4 at = 0.0, u = 0.0, v = 0.0, uu = 0.0, uv = 0.0, vv = 0.0;
    Counts us = Counts(order.x);
    [ForceUnroll]
    for (int i = 0; i < M; i++)
    {
        float4 row = 0.0, once = 0.0, twice = 0.0;
        Counts vs = Counts(order.y);
        [ForceUnroll]
        for (int j = 0; j < N; j++)
        {
            float4 p = all_[i * N + j];
            twice = twice * less.y - 2.0 * once + vs.by.z * p;
            once = once * less.y - row + vs.by.y * p;
            row = row * less.y + vs.by.x * p;
            vs.next(t.y);
        }
        uu = uu * less.x - 2.0 * u + us.by.z * row;
        uv = uv * less.x - v + us.by.y * once;
        u = u * less.x - at + us.by.y * row;
        vv = vv * less.x + us.by.x * twice;
        v = v * less.x + us.by.x * once;
        at = at * less.x + us.by.x * row;
        us.next(t.x);
    }
    // the points come times their weights
    float over = 1.0 / at.w;
    float3 s = at.xyz * over, su = (u.xyz - s * u.w) * over, sv = (v.xyz - s * v.w) * over;
    return { l - s, su, sv, (uu.xyz - 2.0 * su * u.w - s * uu.w) * over, (uv.xyz - su * v.w - sv * u.w - s * uv.w) * over,
        (vv.xyz - 2.0 * sv * v.w - s * vv.w) * over };
}

OnSheet on_sheet(float4* points, uint2 order, float2 t, float3 l)
{
    // what is round, and what most other programs write
    if (all(order == 3)) return on_sheet_of<3, 3>(points, t, l);
    if (all(order == 4)) return on_sheet_of<4, 4>(points, t, l);
    return on_sheet_any(points, order, t, l);
}

// A step downhill from there, by Newton's method, no farther than to the next edge: the same as in src/nurbs.rs. `less`: how much less the
// square of the distance is there, if nothing but the slope and its change count.
float2 downhill(OnSheet s, float2 t, out float less)
{
    float uu = dot(s.u, s.u), vv = dot(s.v, s.v), least = 1.0e-7 * (uu + vv) + 1.0e-20;
    float2 slope = -float2(dot(s.to, s.u), dot(s.to, s.v)), one = sqrt(float2(uu, vv) + least);
    float x = (uu - dot(s.to, s.uu)) / (one.x * one.x), z = (vv - dot(s.to, s.vv)) / (one.y * one.y);
    float y = (dot(s.u, s.v) - dot(s.to, s.uv)) / (one.x * one.y);
    float part = 0.5 * (x - z), m = 0.5 * (x + z), h = sqrt(part * part + y * y);
    float high = max(abs(m + h), 1.0e-4), low = max(abs(m - h), 1.0e-4), p = 1.0, q = 0.0;
    if (m - h <= 1.0e-4)
    {
        p = h > 0.0 ? (high - low) / (2.0 * h) : 0.0;
        q = high - p * (m + h);
    }
    x = p * x + q;
    y *= p;
    z = p * z + q;
    float2 first = slope;
    slope /= one;
    float2 way = -float2(z * slope.x - y * slope.y, x * slope.y - y * slope.x) / max(x * z - y * y, 1.0e-12);
    // an edge that the way down leads out of holds it, and it still moves along that. If none does, one that this way leaves through
    bool2 low_ = t <= 1.0e-6, high_ = t >= 1.0 - 1.0e-6, stops = (low_ && slope > 0.0) || (high_ && slope < 0.0);
    if (!any(stops)) stops = (low_ && way < 0.0) || (high_ && way > 0.0);
    if (stops.y) way.x = -slope.x / x;
    if (stops.x) way.y = -slope.y / z;
    way = select(stops, 0.0, way / one);
    // beyond the next edge it may go uphill
    float2 room = select(way == 0.0, FAR, select(way > 0.0, 1.0 - t, t) / max(abs(way), 1.0e-20));
    way *= min(1.0, min(room.x, room.y));
    less = -dot(first, way);
    return way;
}

// Where the last place was the nearest to, so that the next one, close to it, is found from there in a step or two: of which step, which of
// its sheets, and where on that.
static uint near_step = NUMBER, near_sheet = 0;
static float2 near_at = 0.5;
// Which way the surface faces there, in the space of the list. 0: nobody knows from that alone.
static float3 near_up = 0.0;
// Whether the last list that was asked is one smooth surface and nothing else. Then the value is how far that is, to the last digit.
static bool is_smooth = false;
// Whether it is enough to know that the surface is not near. Only for a ray that is outside.
static bool at_least = false;

// How far a place is at least from a sheet that reaches so far from the middle of its ball, and no farther than `slab.w` from the plane
// through that.
float off_sheet(float4 ball, float4 slab, float3 l)
{
    float3 off = l - ball.xyz;
    float up = dot(off, slab.xyz);
    return length(float2(max(abs(up) - slab.w, 0.0), max(length(off - up * slab.xyz) - ball.w, 0.0)));
}

// So many times as far as a sheet is thick, how far its slab is says enough.
static const float ROUGH = 1.0;

// How far a place is from a smooth surface, below 0 where that looks away from it. It is some steps of `list`, or `one` alone, and each of
// those has up to 16 sheets that lie beside each other. First comes where each sheet is and how far it reaches from there: that says which
// can be the nearest, and only on those the place is looked for. All that is one loop, as a card waits for the longest of many.
// `beside`: a place right beside the last one, and what counts is the surface that was the nearest there.
// `rough`: where it is not near, something below how far it is will do.
float to_smooth(Recipe* r, uint* list, uint many, uint one, float3 p, bool beside, bool rough, out uint owner)
{
    static const uint GOES = 12;
    uint step = one, on = 0;
    bool known = false;
    float least = FAR;
    near_up = 0.0;
    owner = one;
    if (rough && near_step != NUMBER)
    {
        // beside the one that was the nearest there is nothing to win
        Step* s = r.steps + near_step;
        float4* balls = r.data + uint(s.a) + near_sheet;
        float4 slab = balls[uint(s.g)];
        rough = off_sheet(balls[0], slab, own(s, p)) - s.d > ROUGH * slab.w;
    }
    if (rough)
    {
        float low = FAR, wide = 0.0;
        for (uint k = 0; k < many; k++)
        {
            Step* s = r.steps + (many == 1 ? one : list[k] & NUMBER);
            float3 l = own(s, p);
            if (length(l) - s.f > low) continue;
            float4* balls = r.data + uint(s.a);
            uint all_ = uint(s.g);
            solids += 1 + all_ / 4;
            for (uint i = 0; i < all_; i += 4)
            {
                float4 far_, wide_;
                [ForceUnroll]
                for (uint j = 0; j < 4; j++)
                {
                    uint at = min(i + j, all_ - 1);
                    float4 slab = balls[all_ + at];
                    far_[j] = off_sheet(balls[at], slab, l) - s.d;
                    wide_[j] = slab.w;
                }
                low = min(low, min(min(far_.x, far_.y), min(far_.z, far_.w)));
                wide = max(wide, max(max(wide_.x, wide_.y), max(wide_.z, wide_.w)));
            }
        }
        if (low > ROUGH * wide) return low;
    }
    for (uint k = 0; k < many && !known; k++)
    {
        uint i = many == 1 ? one : list[k] & NUMBER;
        Step* s = r.steps + i;
        float most = length(own(s, p)) + s.f;
        known = i == near_step;
        if (known || most < least) { least = most; step = i; }
    }
    Step* s = r.steps + step;
    float3 l = own(s, p);
    float4* balls = r.data + uint(s.a);
    const uint2 order = clamp(uint2(uint(s.b), uint(s.c)), 2, 6);
    const float out_ = s.e, half_ = s.d;
    const uint each = order.x * order.y + (out_ != 0.0 ? 4 : 0);
    uint all_ = uint(s.g);
    if (known) on = near_sheet;
    else
    {
        least = FAR;
        for (uint i = 0; i < all_; i++)
        {
            float likely = off_sheet(balls[i], balls[all_ + i], l) + 0.01 * length(l - balls[i].xyz);
            if (likely < least) { least = likely; on = i; }
        }
    }
    solids += many + all_ / 4;
    const uint first_step = step, first_on = on;
    float4* points = balls + 2 * all_ + on * each;
    float2 t = known ? near_at : 0.5, best = t, way = 0.0;
    float v = FAR, far = FAR, part = 1.0, less = 0.0;
    float3 to = 0.0, up = 0.0;
    uint goes = 0, next_k = 0, next = 0;
    bool ends = false;
    owner = step;
    while (true)
    {
        solids += each / 2;
        OnSheet here = on_sheet(points, order, t, l);
        float3 across = cross(here.u, here.v);
        goes++;
        if (ends) up = across;
        else
        {
            float now = dot(here.to, here.to);
            if (now <= far)
            {
                far = now;
                best = t;
                to = here.to;
                up = across;
                way = downhill(here, t, less);
                part = 1.0;
            }
            else { part *= 0.25; less = FAR; }
            t = saturate(best + part * way);
            float2 moves = abs(t - best);
            bool is_there = less <= 1.0e-4 * far + 1.0e-11;
            if (!is_there && max(moves.x, moves.y) >= 1.0e-6 && goes < GOES) continue;
            if (is_there)
            {
                // that little is known without going there
                best = t;
                far = max(far - max(less, 0.0), 0.0);
            }
            // from the hollow side a sheet can have several places that are nearer than all beside them
            float to_corner = FAR;
            float2 corner_ = 0.0;
            for (uint i = 0; i < 4; i++)
            {
                uint2 which = uint2(i & 1, i >> 1);
                float4 c = points[which.x * (order.x - 1) * order.y + which.y * (order.y - 1)];
                float3 off = l - c.xyz / c.w;
                if (dot(off, off) < to_corner) { to_corner = dot(off, off); corner_ = float2(which); }
            }
            if (to_corner < far * (1.0 - 1.0e-5) - 1.0e-10 && goes + 1 < GOES) { t = corner_; continue; }
            // where all of an edge is one point there is no way up: a little beside it there is
            if (length(up) <= 1.0e-3 * (dot(here.u, here.u) + dot(here.v, here.v))) { t = lerp(best, 0.5, 0.01); ends = true; continue; }
        }
        float w = sqrt(far);
        if (out_ != 0.0)
        {
            // in a corner no sheet alone knows the side: which way all that meets there faces comes after the points
            if (all(best <= 1.0e-6 || best >= 1.0 - 1.0e-6))
            {
                float3 meets = points[order.x * order.y + 2 * uint(best.x > 0.5) + uint(best.y > 0.5)].xyz;
                if (any(meets != 0.0)) up = meets;
            }
            // At an edge two sheets are as near. Where they meet at an angle only the one that looks more toward the place knows its side: it
            // has to be the nearer one by a hair.
            float side = dot(to, up) * out_, faces = saturate(abs(side) / max(length(up) * w, 1.0e-30));
            w *= 1.0 + 1.0e-4 * (1.0 - faces);
            if (side < 0.0) w = -w;
        }
        if (abs(w) < abs(v))
        {
            v = w;
            owner = near_step = step;
            near_sheet = on;
            near_at = best;
            float3 faces = out_ != 0.0 ? up * out_ : half_ > 0.0 && w > 0.5 * half_ ? to : 0.0;
            float long_ = length(faces);
            near_up = long_ > 1.0e-12 ? (s.x * faces.x + s.y * faces.y + s.z * faces.z) / long_ : 0.0;
        }
        if (beside && known && all(best > 0.0 && best < 1.0)) break;
        // the next that can be nearer
        bool found = false;
        for (; next_k < many && !found; next_k++)
        {
            step = many == 1 ? one : list[next_k] & NUMBER;
            s = r.steps + step;
            l = own(s, p);
            if (next == 0 && length(l) - s.f > abs(v)) continue;
            balls = r.data + uint(s.a);
            all_ = uint(s.g);
            // four at a time, as a card waits as long for one read as for many
            while (next < all_ && !found)
            {
                float4 far_ = FAR;
                [ForceUnroll]
                for (uint i = 0; i < 4; i++)
                {
                    uint k = min(next + i, all_ - 1);
                    float off = off_sheet(balls[k], balls[all_ + k], l);
                    if (next + i < all_ && (k != first_on || step != first_step)) far_[i] = off;
                }
                bool4 near = far_ <= abs(v);
                found = any(near);
                uint i = near.x ? 0 : near.y ? 1 : near.z ? 2 : 3;
                if (found) on = next + i;
                next = min(next + i + 1, all_);
            }
            if (found) break;
            next = 0;
        }
        if (!found) break;
        points = balls + 2 * all_ + on * each;
        t = best = 0.5;
        far = FAR;
        part = 1.0;
        goes = 0;
        ends = false;
    }
    return v - half_;
}

// How many of a list from `k` on are one smooth surface together.
uint smooth_steps(Recipe* r, uint first, uint many, uint k)
{
    Step* s = r.steps + (r.lists[first + k] & NUMBER);
    uint how = s.d > 0.0 ? UNION : NEAREST, n = 1;
    const float4 same = float4(s.b, s.c, s.d, s.e);    // another one beside it can be thicker, or have other points
    for (; k + n < many; n++)
    {
        uint word = r.lists[first + k + n];
        s = r.steps + (word & NUMBER);
        if (kind_of(s) != SHEETS || word >> 30 != AS_WRITTEN || how_of(s) != how || seam_of(s) != SHARP) break;
        if (any(float4(s.b, s.c, s.d, s.e) != same)) break;
    }
    return n;
}

// Where in a list the tiles are that stand for the smooth surface which begins at `k`: `LAID`. 0: it has none.
uint laid_after(Recipe* r, uint first, uint many, uint k)
{
    while (++k < many)
    {
        uint word = r.lists[first + k];
        Step* s = r.steps + (word & NUMBER);
        if (word >> 30 != AS_WRITTEN) return 0;
        if (kind_of(s) == TILES) return uint(s.d) == LAID ? k : 0;
        if (kind_of(s) != SHEETS || how_of(s) == BEGINS) return 0;
    }
    return 0;
}

// Whether a step is sheets that are farther than `far` from all places at most `d` away. Then it is as if they weren't there, and nobody has to
// look for the nearest place on them.
public bool is_past(Step* s, uint how, float3 p, float d, float far)
{
    return THERE_ARE_PIECES && kind_of(s) == SHEETS && (how == UNION || how == NEAREST) && seam_of(s) == SHARP && length(own(s, p)) - s.f - d > far;
}

static const float APART = 0.02;

// Whether a triangle counts as its whole plane: beside a place on the surface, where it only says which way that faces. Else the line between
// two triangles of one flat face would show.
static bool on_planes = false;
// Whether the last triangle asked was so far from a place past its border that a side or a corner of it is what is near. Then that is round.
static bool is_beside = false;

// A triangle of a cage. Past its border the nearest place is on a side or a corner, and what faces there says which way is out.
float facet(Recipe* r, Step* s, float3 l)
{
    float2 corners[3] = { float2(s.f, s.g), float2(s.b, s.c), float2(s.d, s.e) };
    float3 off = float3(0.0, 0.0, l.z - s.h);
    if (on_planes) return off.z;
    float least = FAR;
    uint out_ = 0;
    bool past = false;
    for (uint i = 0; i < 3; i++)
    {
        uint next = i == 2 ? 0 : i + 1;
        float2 to = corners[next] - corners[i], q = l.xy - corners[i];
        past = past || to.x * q.y < to.y * q.x;
        float on = dot(q, to) / dot(to, to);
        q -= to * saturate(on);
        float far = dot(q, q);
        if (far >= least) continue;
        least = far;
        off.xy = q;
        out_ = on <= 0.0 ? 3 + i : on >= 1.0 ? 3 + next : i;
    }
    is_beside = past && dot(off, off) > 64.0 * APART * APART;
    if (!past) return off.z;
    return dot(off, r.data[uint(s.a) + out_].xyz) < 0.0 ? -length(off) : length(off);
}

// How far a place is from a solid, below 0 inside.
public float solid<let ALL : bool>(Recipe* r, Step* s, float3 p)
{
    solids += uint(s.cost);
    float3 l = own(s, p);
    uint kind = kind_of(s);
    float line = 0.0;
    if (kind == DRAWN || kind == REVOLVED)
    {
        float2 q = kind == DRAWN ? l.xy : float2(length(l.xy), l.z);
        line = to_line(r, s, float2(s.a, s.b), q);
    }
    if (kind <= DRAWN) return pulled(s, kind, l, line);
    switch (kind)
    {
        case CONE: return cone(s, l);
        case TORUS: return length(float2(length(l.xy) - s.a, l.z)) - s.b;
        case HALF_SPACE: return dot(l, float3(s.a, s.b, s.c)) - s.d;
        case REVOLVED: return line;
        case TUBE: return tube(s, l);
        case THREAD: return thread(s, l);
        case ARC: return arc(s, l);
        case SWEEP: if (ALL) return sweep(r, s, l); else return FAR;
        case SHEETS:
            if (!ALL || !THERE_ARE_PIECES) return FAR;
            uint owner;
            return to_smooth(r, r.lists, 1, uint((uint64_t(s) - uint64_t(r.steps)) / sizeof(Step)), p, false, false, owner);
        case EDGE: return edge(r, s, l);
        case RIM: return rim(s, l);
        case FACET: return facet(r, s, l);
        case BEVEL: if (ALL && THERE_ARE_PIECES) return bevel(r.data + uint(s.a), l, s.c); else return FAR;
        case LEANED: if (ALL && THERE_ARE_PIECES) return leaned(r, s, l); else return FAR;
        case LOFT: if (ALL && THERE_ARE_PIECES) { float aside; return loft(r, s, l, aside); } else return FAR;
        default: return lattice(s, kind, l);
    }
}

// How fast the value of a solid grows with the distance, at most.
public float steep(Step* s)
{
    uint kind = kind_of(s);
    if (kind == BEVEL || kind == LEANED || kind == LOFT) return s.b;
    return kind == GYROID ? 1.1548 : kind == SCHWARZ_P ? 1.0826 : kind == EDGE || kind == RIM ? 1.41422 : 1.0;
}

// How fast it does within `d` of a place. Of a loft only the floors count that are that near, and past its ends it is no faster than the
// distance: src/loft.rs.
public float steep_near(Recipe* r, Step* s, float3 p, float d)
{
    if (!THERE_ARE_PIECES || kind_of(s) != LOFT) return steep(s);
    float4* head = r.data + uint(s.a);
    Floor* floors = (Floor*)(head + 2);
    float z = own(s, p).z, most = 1.0;
    for (uint i = 0; i < uint(head[0].x); i++)
        if (max(floors[i].z - z, z - floors[i].z - floors[i].tall) <= d) most = max(most, floors[i].slope);
    return most;
}

// The seams. ----------------------------------------------------------------------------------------------------------------------------

// Whether the second surface only marks a line on the first, or is sunk into it.
public bool marks(uint seam) { return seam >= ENGRAVE; }

public float marked(uint seam, float r, float a, float b)
{
    if (seam == SUNK) return max(a, min(a + r, -b));
    if (seam == SUNK_V) return max(a, (a - b) * 0.5);
    if (seam == SUNK_ROUND) return max(a, r - length(float2(a, r + b)));
    b = abs(b);
    if (seam == ENGRAVE) return max(a, (a + r - b) * 0.5);
    if (seam == GROOVE) return max(a, min(a + r, r - b));
    return min(a, max(a - r, b - r));
}

// Two values joined, the lower one with what stands where they meet. `inner`: it is the opposite of two that both have to hold.
public float seamed(uint seam, float r, uint steps, float a, float b, bool inner)
{
    float sharp = min(a, b);
    switch (seam)
    {
        case ROUND: return -both(-a, -b, r, false);
        case CHAMFER: return -both(-a, -b, r, true);
        case SMOOTH:
        {
            float h = max(r - abs(a - b), 0.0) / r;
            return sharp - h * h * r * 0.25;
        }
        case COLUMNS:
        case STAIRS:
        {
            if (seam == COLUMNS && steps >= 2)
            {
                float cr = r * 1.41421356 / (float(steps - 1) * 2.0 + 1.41421356);
                float x = (a + b) * ROOT - ROOT * r + cr * (inner ? -ROOT : 1.41421356);
                float y = (b - a) * ROOT + ((steps & 1) != 0 ? cr : 0.0) + (inner ? cr : 0.0);
                y = wrap(y + cr, 2.0 * cr) - cr;
                float far = length(float2(x, y));
                return min(sharp, max((inner ? max(cr - far, x) : min(far - cr, x)) * ROOT, max(a, b) - r));
            }
            float s = r / float(seam == STAIRS ? max(steps, 1) : 1), u = b - r;
            return min(sharp, 0.5 * (u + a + abs(wrap(u - a + s, 2.0 * s) - s)));
        }
        case PIPE: return min(sharp, length(float2(a, b)) - r);
        default: return sharp;
    }
}

// What a value is besides its number. `clear`: how far around there is surely no surface, with the sign of the value. `grows`: how much
// faster than the distance it can grow. Only where two ends of something bent meet it doesn't grow but jumps: no nearer than `jump`, and
// to no less than `after`, which gets smaller with the distance as the value does.
public struct Value { public float v, clear, grows, jump, after; };

public Value plain(float v, float grows) { return { v, v / grows, grows, FAR, FAR }; }

// Of one solid of a list. A loft is told much nearer than it looks where it is steep, so what is free there goes by how it looks; and a steep
// floor counts only from where it begins. To all that goes by the value it is a jump.
public Value of_solid(Recipe* r, Step* s, float3 p)
{
    if (!THERE_ARE_PIECES || kind_of(s) != LOFT) return plain(solid<true>(r, s, p), steep(s));
    solids += uint(s.cost);
    float3 l = own(s, p);
    float aside, v = loft(r, s, l, aside), free = abs(aside);
    float4* head = r.data + uint(s.a);
    Floor* floors = (Floor*)(head + 2);
    float grows = 1.0, jump = FAR;
    for (uint i = 0; i < uint(head[0].x); i++)
    {
        Floor* f = floors + i;
        float off = max(f.z - l.z, l.z - f.z - f.tall);
        free = min(free, max(off, abs(aside) / f.steep));
        if (f.slope > STEEP) jump = min(jump, max(off, 0.0)); else grows = max(grows, f.slope);
    }
    float end = max(head[1].x - l.z, l.z - head[1].y);
    // outside it has to come to the sides, or to an end beyond them; inside to the nearer of the two
    if (v > 0.0) free = aside > 0.0 ? max(free, end) : end; else free = min(free, -end);
    return { v, v < 0.0 ? -free : free, grows, jump, jump < FAR ? -FAR : FAR };
}

public Value opposite(Value a) { return { -a.v, -a.clear, a.grows, a.jump, -FAR }; }

// How far around no value is on the other side of 0.
float free_of(float v, float grows, float jump, float after)
{
    return v > 0.0 ? min(v / grows, max(jump, after / grows)) : max(v / grows, -jump);
}

// `clear` is at least what the value itself says.
public Value sure(float v, float clear, float grows, float jump, float after)
{
    float free = free_of(v, grows, jump, after);
    return { v, v > 0.0 ? max(clear, free) : min(clear, free), grows, jump, after };
}

public Value joined(Step* s, uint how, Value a, Value b, out bool takes)
{
    uint seam = seam_of(s);
    float r = s.seam, jump = min(a.jump, b.jump), low_a = min(a.after, a.v), low_b = min(b.after, b.v);
    if (how == BETWEEN)
    {
        takes = s.a > 0.5;
        float v = (1.0 - s.a) * a.v + s.a * b.v - s.b;
        return sure(v, 0.0, max((1.0 - s.a) * a.grows + s.a * b.grows, 1.0), jump, (1.0 - s.a) * low_a + s.a * low_b - s.b);
    }
    if (how == NEAREST)
    {
        takes = abs(b.v) < abs(a.v);
        if (takes) a = b;
        return a;
    }
    if (marks(seam))
    {
        float v = marked(seam, r, a.v, b.v), clear = 0.0;
        float grows = max(a.grows, seam == ENGRAVE || seam == SUNK_V ? 0.5 * (a.grows + b.grows) : b.grows);
        if (seam == SUNK_ROUND) grows = length(float2(a.grows, b.grows));
        // a groove only takes away, a tongue only adds near both
        if (seam != TONGUE) clear = max(a.clear, 0.0);
        else if (v > 0.0)
            clear = max(min(a.clear, max(free_of(a.v - r, a.grows, a.jump, a.after - r), free_of(abs(b.v) - r, b.grows, b.jump, -FAR))), 0.0);
        else clear = min(a.clear, 0.0);
        takes = how == SUBTRACT ? -b.v > a.v : how == UNION ? b.v < a.v : b.v > a.v;
        return sure(v, clear, grows, jump, seam == TONGUE ? low_a - r : low_a);
    }
    bool flips = how != UNION;
    if (flips) a = opposite(a);
    if (how == INTERSECT) b = opposite(b);
    takes = b.v < a.v;
    Value o;
    if (seam == SHARP) o = { min(a.v, b.v), min(a.clear, b.clear), max(a.grows, b.grows), jump, min(a.after, b.after) };
    else
    {
        float v = seamed(seam, r, s.bits >> 24, a.v, b.v, flips), clear = min(a.clear, b.clear);
        Value near = a, other = b;
        if (takes) { near = b; other = a; }
        // what is added lies within `reach` of both surfaces and no farther than `out_` from the nearer one
        float reach = seam == SMOOTH ? 1.25 * r : r, out_ = seam == ROUND ? 0.2929 * r : seam == CHAMFER ? 0.5 * r : seam == SMOOTH ? 0.25 * r : r;
        if (near.v > 0.0)
        {
            float past = max(free_of(near.v - out_, near.grows, near.jump, near.after - out_), free_of(other.v - reach, other.grows, other.jump, other.after - reach));
            clear = max(min(clear, past), 0.0);
        }
        float grows = max(a.grows, b.grows);
        if (seam == CHAMFER) grows = max(grows, (a.grows + b.grows) * ROOT);
        else if (seam != SMOOTH && seam != STAIRS) grows = length(float2(a.grows, b.grows));
        o = sure(v, clear, grows, jump, min(a.after, b.after) - out_);
    }
    if (!flips) return o;
    o = opposite(o);
    // it is no less than either of the two
    o.after = how == SUBTRACT ? low_a : max(low_a, low_b);
    return o;
}

// Folded space. -------------------------------------------------------------------------------------------------------------------------

float sheared(float c) { return 0.5 * (abs(c) + sqrt(c * c + 4.0)); }

public float beside(float3 p, float3 low, float3 high) { return length(max(max(low - p, p - high), 0.0)); }

struct Curved { float far; int leg; float3 q; };

// How far a place is from a part of a curve, and where on the straight shape it comes from.
float on_leg(float4* legs, int many, int i, uint axis, float3 p, out float3 q)
{
    float4* leg = legs + 4 * i;
    float3 to = p - leg[0].xyz;
    float on = clamp(dot(to, leg[1].xyz), i == 0 ? -FAR : 0.0, i + 1 == many ? FAR : leg[0].w);
    float3 off = to - leg[1].xyz * on;
    q = 0.0;
    q[axis] = leg[1].w + on;
    q[(axis + 1) % 3] = dot(off, leg[2].xyz);
    q[(axis + 2) % 3] = dot(off, leg[3].xyz);
    return length(off);
}

int parts_of(float4* data) { return min(int(data[4].x), THERE_ARE_PIECES ? 4096 : 256); }

// Of a curve with more parts than this there is a ball around each few of them, after the parts.
bool is_in_balls(int many) { return THERE_ARE_PIECES && many > 256; }

static const int EACH = 16;

// With part `i` begin some that share a ball: how far that is, at least. 0 for others.
float off_ball(float4* data, int many, int i, float3 p)
{
    // the first and the last part go on beyond their ends
    if (!is_in_balls(many) || i % EACH != 0 || i == 0 || i + EACH >= many) return 0.0;
    float4 ball = data[5 + 4 * many + i / EACH];
    return length(p - ball.xyz) - ball.w;
}

Curved on_curve(float4* data, uint axis, float3 p)
{
    int many = parts_of(data);
    Curved best = { FAR, 0, 0.0 };
    float4* balls = data + 5 + 4 * many;
    float most = FAR;
    if (is_in_balls(many)) for (int i = 0; i * EACH < many; i++) most = min(most, length(p - balls[i].xyz) + balls[i].w);
    for (int i = 0; i < many; i++)
    {
        if (off_ball(data, many, i, p) > most) { i += EACH - 1; continue; }
        float3 q;
        float far = on_leg(data + 5, many, i, axis, p, q);
        // around a corner two parts are as near: always the first
        if (far < best.far * (1.0 - 1.0e-6)) best = { far, i, q };
    }
    return best;
}

float3 caged(float4* data, float3 p)
{
    float3 low = data[4].xyz, high = data[5].xyz, q = p;
    uint3 counts = uint3(data[6].xyz);
    int goes = min(int(data[4].w), 12);
    for (int k = 0; k < goes; k++)
    {
        float3 t = saturate((q - low) / (high - low)), s = 1.0 - t;
        float4 parts[3];
        for (uint i = 0; i < 3; i++)
            parts[i] = counts[i] == 2 ? float4(s[i], t[i], 0, 0) : counts[i] == 3 ? float4(s[i] * s[i], 2.0 * s[i] * t[i], t[i] * t[i], 0)
                : float4(s[i] * s[i] * s[i], 3.0 * s[i] * s[i] * t[i], 3.0 * s[i] * t[i] * t[i], t[i] * t[i] * t[i]);
        float3 all_ = 0.0;
        uint n = 0;
        for (uint z = 0; z < min(counts.z, 4); z++)
            for (uint y = 0; y < min(counts.y, 4); y++)
                for (uint x = 0; x < min(counts.x, 4); x++)
                    all_ += data[7 + n++].xyz * (parts[0][x] * parts[1][y] * parts[2][z]);
        q = p - all_;
    }
    return q;
}

// What flows through sections: src/flow.rs says what these do.
struct FlowFloor { float low, by, tall, least; float4 most, change, aside, ways[6]; float turns[8]; float4 sizes, turned; };
struct Flowing { float2 from, middle, size; float turn; float3 longer; uint at; };

Flowing flowing(float4* data, float height)
{
    FlowFloor* floors = (FlowFloor*)(data + 5);
    uint at = 0, many = uint(data[4].x);
    while (at + 1 < many && floors[at + 1].low <= height) at++;
    FlowFloor* f = floors + at;
    float t = saturate((height - f.low) * f.by), u = 1.0 - t;
    float all_[5] = { u * u * u * u, 4.0 * t * u * u * u, 6.0 * t * t * u * u, 4.0 * t * t * t * u, t * t * t * t };
    // the last two points of the curve hold its place and its slope
    float4 a = 0.0, b = 0.0;
    float2 turn = 0.0;
    for (uint i = 0; i < 5; i++)
    {
        a += all_[i] * f.ways[i];
        b += all_[i] * f.ways[i + 1];
        turn += all_[i] * float2(f.turns[i], f.turns[i + 1]);
    }
    float4 way = lerp(a, b, t), slope = 5.0 * f.by * (b - a);
    float turns = 31.4159265359 * f.by * abs(turn.y - turn.x), longer = 1.0 / min(way.z, way.w);
    float sizes = max(abs(slope.z / way.z), abs(slope.w / way.w)), uneven = max(way.z / way.w, way.w / way.z);
    return { data[4].yz, data[4].yz + way.xy, way.zw, lerp(turn.x, turn.y, t), longer * float3(1.0, length(slope.xy), sizes + turns * uneven), at };
}

// The largest a length can get that is `m` times as long across and goes `v` aside for each step along.
float longest(float m, float v) { return 0.5 * (length(float2(m + 1.0, v)) + length(float2(m - 1.0, v))); }

// The least and the most that distances get longer, for what is at most `d` from a place at this height that is `far` from the middle.
// A floor counts only where it is that near.
float2 flows(float4* data, float height, float far, float d)
{
    FlowFloor* floors = (FlowFloor*)(data + 5);
    Flowing here = flowing(data, height);
    float2 all_ = float2(FAR, 0.0), now = here.middle - here.from;
    for (uint i = 0; i < uint(data[4].x); i++)
    {
        FlowFloor* f = floors + i;
        float off = max(f.low - height, height - f.low - f.tall);
        float2 ends;
        if (i == here.at)
        {
            float goes = d * (1.0 + f.most.w);
            float3 more = min(here.longer + d * f.change.xyz, max(f.most.xyz, here.longer));
            float3 less = max(here.longer - d * f.change.xyz, min(float3(f.least, 0.0, 0.0), here.longer));
            ends = float2(longest(less.x, less.y + less.z * max(far - goes, 0.0)), longest(more.x, more.y + more.z * (far + goes)));
        }
        else if (off <= d)
        {
            float aside = length(max(abs(f.aside.xy - now), abs(f.aside.zw - now)));
            ends = float2(longest(f.least, 0.0), longest(f.most.x, f.most.y + f.most.z * (far + d + aside)));
        }
        else continue;
        all_ = float2(min(all_.x, ends.x), max(all_.y, ends.y));
    }
    return all_;
}

// How far around a place as much is free as `whole` where it comes from. Each floor says for itself how near the surface can be in it: no
// nearer than it begins, and than these allow. From here to any height of it the place comes from so far aside at most (`swing`), and from
// there on it is only as much longer as things are across; or from where the floor begins on all of it counts.
float flow_free(float4* data, float height, float far, float whole)
{
    FlowFloor* floors = (FlowFloor*)(data + 5);
    Flowing here = flowing(data, height);
    float2 now = here.middle - here.from, by = 1.0 / here.size;
    float turn = 6.28318530718 * here.turn, most = whole / max(here.longer.x, 1.0), free = most;
    for (int way = -1; way <= 1; way += 2)
    {
        float before = 0.0;
        for (int i = int(here.at); i >= 0 && i < int(data[4].x); i += way)
        {
            FlowFloor* f = floors + i;
            float off = max(max(f.low - height, height - f.low - f.tall), 0.0);
            if (off >= free) break;
            float aside = length(max(abs(f.aside.xy - now), abs(f.aside.zw - now)));
            float2 sizes = max(abs(f.sizes.xz - by), abs(f.sizes.yw - by));
            float turns = min(max(abs(f.turned.x - turn), abs(f.turned.y - turn)), 2.0);
            float swing = (max(sizes.x, sizes.y) + turns * here.longer.x) * far + f.most.x * aside;
            float begins = (whole - before) / longest(f.most.x, f.most.y + f.most.z * (far + most + aside));
            free = min(free, max(off, max((whole - swing) / max(f.most.x, 1.0), begins)));
            before = swing;
        }
    }
    return free;
}

// How much longer distances get (x) around a place where the value is `v`, and how fast that can change. Two sections close together are as
// a jump to all that goes by the value: `y` is how near one can be.
float2 flow_grows(float4* data, float height, float far, float v, out float turns)
{
    FlowFloor* floors = (FlowFloor*)(data + 5);
    Flowing here = flowing(data, height);
    float2 all_ = float2(floors[here.at].most.x, FAR), now = here.middle - here.from;
    turns = 0.0;
    for (uint i = 0; i < uint(data[4].x); i++)
    {
        FlowFloor* f = floors + i;
        float reach = far + 2.0 * v + length(max(abs(f.aside.xy - now), abs(f.aside.zw - now)));
        float most = longest(f.most.x, f.most.y + f.most.z * reach);
        if (most > STEEP * max(f.most.x, 1.0)) { all_.y = min(all_.y, max(max(f.low - height, height - f.low - f.tall), 0.0)); continue; }
        all_.x = max(all_.x, most);
        turns = max(turns, f.change.x + f.change.y + f.change.z * reach + f.most.z * (1.0 + f.most.w));
    }
    return all_;
}

// Where a place in the folded space comes from. `l` is in the space of the step.
public float3 unfolded(Recipe* r, Step* s, float3 l)
{
    solids += uint(s.cost);
    uint axis = axis_of(s), toward = toward_of(s), u = (axis + 1) % 3, v = (axis + 2) % 3;
    float3 q = l;
    switch (kind_of(s))
    {
        case MIRROR: q[axis] = abs(l[axis]); break;
        case BEND:
        {
            float side = s.b < 0.0 ? -1.0 : 1.0, t = s.b - l[toward];
            q[axis] = angle(l[axis] * side, t * side) * s.b;
            q[toward] = s.b - side * length(float2(l[axis], t));
            break;
        }
        case TWIST:
        {
            float2 turn = turned(-s.b * l[axis] * 0.15915494309);
            q[u] = turn.y * l[u] - turn.x * l[v];
            q[v] = turn.x * l[u] + turn.y * l[v];
            break;
        }
        case TAPER:
        {
            float wide = max(1.0 + s.b * l[axis], 0.05);
            q[u] /= wide;
            q[v] /= wide;
            break;
        }
        case WAVE: q[toward] -= s.b * turned(l[axis] / s.c + s.d * 0.15915494309).x; break;
        case CAGE: q = caged(r.data + uint(s.a), l); break;
        case CURVE: q = on_curve(r.data + uint(s.a), axis, l).q; break;
        case FLOW:
        {
            if (!THERE_ARE_PIECES) break;
            Flowing here = flowing(r.data + uint(s.a), l[axis]);
            float2 p = float2(l[u], l[v]) - here.middle;
            float2 turn = turned(here.turn);
            q[u] = here.from.x + (turn.y * p.x + turn.x * p.y) / here.size.x;
            q[v] = here.from.y + (turn.y * p.y - turn.x * p.x) / here.size.y;
            break;
        }
    }
    return q;
}

// How far a place is from what a fold goes around: from the middle of a bend, from an axis, from a curve.
public float off_fold(Recipe* r, Step* s, float3 l)
{
    uint kind = kind_of(s), axis = axis_of(s);
    if (kind == CURVE) return on_curve(r.data + uint(s.a), axis, l).far;
    if (THERE_ARE_PIECES && kind == FLOW)
        return length(float2(l[(axis + 1) % 3], l[(axis + 2) % 3]) - flowing(r.data + uint(s.a), l[axis]).middle);
    return kind == BEND ? length(float2(l[axis], s.b - l[toward_of(s)])) : length(float2(l[(axis + 1) % 3], l[(axis + 2) % 3]));
}

// The least and the most that distances got longer on the way there, for what is at most `d` away. `far`: `off_fold` of the place.
public float2 stretch(Recipe* r, Step* s, float3 l, float far, float d)
{
    float2 ends = float2(max(far - d, 0.0), far + d);
    float4* data = r.data + uint(s.a);
    switch (kind_of(s))
    {
        case BEND: return max(abs(s.b) / max(float2(far + d, far - d), 1.0e-6 * abs(s.b)), 1.0);
        case TWIST: return float2(sheared(s.b * ends.x), sheared(s.b * ends.y));
        case TAPER:
        {
            float2 size = max(1.0 + s.b * (l[axis_of(s)] + float2(-d, d)), 0.05);
            float wide = max(size.x, size.y), thin = min(size.x, size.y);
            return float2(max(sheared(s.b * ends.x / (wide * wide)) * max(1.0 / wide, 1.0), 1.0 / wide),
                max(sheared(s.b * ends.y / (thin * thin)) * max(1.0 / thin, 1.0), 1.0 / thin));
        }
        case WAVE: return sheared(s.b * 6.28318530718 / s.c);
        case CAGE: return data[5].w;
        case CURVE: return 1.0 / max(1.0 - data[4].y * ends, 0.1);
        case FLOW:
        {
            if (!THERE_ARE_PIECES) return 1.0;
            return flows(data, l[axis_of(s)], far, d);
        }
        default: return 1.0;
    }
}

// How far around a place in the bend its two ends meet: there the straight shape has a second place for it, `q`.
float two_ends(Step* s, float3 l, inout float3 q)
{
    float side = s.b < 0.0 ? -1.0 : 1.0, a = l[axis_of(s)], t = (s.b - l[toward_of(s)]) * side;
    q[axis_of(s)] -= 6.28318530718 * abs(s.b) * (q[axis_of(s)] < 0.0 ? -1.0 : 1.0);
    return t < 0.0 ? abs(a) : length(float2(a, t));
}

// From where the places come that are at most `d` away from `l`: all of them are at most as far from `q` as this says.
public float ball(Recipe* r, Step* s, float3 l, float3 q, float d)
{
    uint kind = kind_of(s);
    float4* data = r.data + uint(s.a);
    if (kind == MIRROR) return d;
    if (kind == CAGE) return d * data[6].w;
    if (kind == CURVE)
    {
        uint axis = axis_of(s);
        Curved near = on_curve(data, axis, l);
        int many = parts_of(data);
        float most = d, far = near.far * (1.0 + 1.0e-5) + 2.0 * d;
        for (int i = 0; i < many; i++)
        {
            float3 other;
            if (off_ball(data, many, i, l) > far) { i += EACH - 1; continue; }
            if (on_leg(data + 5, many, i, axis, l, other) <= far) most = max(most, d + length(other - near.q));
        }
        return most;
    }
    float most = d * stretch(r, s, l, off_fold(r, s, l), d).y;
    if (kind == BEND)
    {
        float3 other = q;
        // however far the shape is from there: what comes after the bend may grow it, or look for what is nearest
        if (two_ends(s, l, other) < d) return most + length(other - q);
    }
    return most;
}

// Something bent has a second place for some of space, and there the value jumps from that of one to that of the other. How near that
// can be (x), and to how little (y).
float2 jump_of(Recipe* r, Step* s, float3 l, float3 q, float most)
{
    uint kind = kind_of(s);
    float4* data = r.data + uint(s.a);
    float2 all_ = FAR;
    if (kind == BEND)
    {
        float3 other = q;
        all_.x = two_ends(s, l, other);
        all_.y = beside(other, data[2].xyz, data[3].xyz) / most;
    }
    else if (kind == CURVE)
    {
        uint axis = axis_of(s);
        int many = parts_of(data);
        Curved near = on_curve(data, axis, l);
        // how far from the curve the shape reaches at most
        float3 wide = max(abs(data[2].xyz), abs(data[3].xyz));
        wide[axis] = 0.0;
        float reach = length(wide);
        for (int i = 0; i < many; i++)
        {
            // parts that are so far that their jump is no nearer than the shape is thick, and to no less
            float off = off_ball(data, many, i, l);
            if (off > near.far + 2.0 * reach)
            {
                all_ = min(all_, float2(0.5 * (off - near.far), (off - reach) / most));
                i += EACH - 1;
                continue;
            }
            if (i == near.leg) continue;
            float3 other;
            float far = on_leg(data + 5, many, i, axis, l, other);
            // beside a corner that both go around alike it is one and the same place
            if (length(other - q) < 1.0e-3) continue;
            // the later one of two is the nearest only from where it begins
            float near_by = 0.5 * (far - near.far), begins = i > 0 ? -dot(l - data[5 + 4 * i].xyz, data[6 + 4 * i].xyz) : 0.0;
            all_ = min(all_, float2(max(near_by, begins), beside(other, data[2].xyz, data[3].xyz) / most));
        }
    }
    return all_;
}

// How far `l` is from the box around all that is folded; inside, below 0, how far from its nearest side.
public float around_all(Recipe* r, Step* s, float3 l)
{
    if (kind_of(s) == MIRROR) return -FAR;
    float4* data = r.data + uint(s.a);
    float far = beside(l, data[0].xyz, data[1].xyz);
    float3 in_ = max(data[0].xyz - l, l - data[1].xyz);
    return far > 0.0 ? far : max(in_.x, max(in_.y, in_.z));
}

// What a value in folded space is outside of it. `l` is the place there, `q` where it came from.
public Value out_of(Recipe* r, Step* s, float3 l, float3 q, Value a)
{
    uint kind = kind_of(s);
    if (kind == MIRROR) return a;
    float off = off_fold(r, s, l), most = stretch(r, s, l, off, 0.0).y, v = a.v / most;
    // so far around a place as here, as long as nothing jumps, it is `free` and `jump` around where it comes from
    float2 around = float2(abs(a.clear), a.jump);
    for (int i = 0; i < 2; i++)
    {
        if (around[i] >= FAR) continue;
        if (THERE_ARE_PIECES && kind == FLOW) around[i] = flow_free(r.data + uint(s.a), l[axis_of(s)], off, around[i]);
        else around[i] /= kind == CAGE ? r.data[uint(s.a) + 6].w : stretch(r, s, l, off, around[i] / most).y;
    }
    float free = around.x, grows = a.grows * stretch(r, s, l, off, free).y / most;
    // what it was divided by changes as well: the farther from the surface, the more that does
    float turns = kind == BEND ? 1.0 / s.b : kind == TWIST ? 0.5 * s.b : kind == TAPER ? 3.5 * s.b : kind == CURVE ? r.data[uint(s.a) + 4].y : 0.0;
    float2 flow = float2(1.0, FAR);
    if (THERE_ARE_PIECES && kind == FLOW)
    {
        flow = flow_grows(r.data + uint(s.a), l[axis_of(s)], off, abs(v), turns);
        grows = a.grows * flow.x / most;
        turns /= most * most;
    }
    grows += abs(a.v * turns);
    if (kind == CAGE) grows = a.grows * r.data[uint(s.a) + 6].w / most;
    grows = max(grows, 1.0);
    float2 jump = jump_of(r, s, l, q, most);
    free = min(free, v > 0.0 ? max(jump.x, jump.y / grows) : jump.x);
    jump = min(jump, float2(around.y, a.after / most));
    if (flow.y < FAR) jump = float2(min(jump.x, flow.y), -FAR);
    // where it stretches without end the value drops to nothing far from the shape. Out there it is what is left to its box
    float far = around_all(r, s, l);
    if (far > 0.0) { v = max(v, far); free = max(free, far); jump.y = max(jump.y, far); }
    return sure(v, v < 0.0 ? -free : free, grows, jump.x, jump.y);
}

// Changes of the value in hand. ---------------------------------------------------------------------------------------------------------

float height_at(Recipe* r, uint first, uint i) { return r.data[first + i / 4][i % 4]; }

float noise(float3 p, int64_t seed)
{
    float3 whole = floor(p), f = p - whole, fade = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    int64_t3 at = int64_t3(int(whole.x), int(whole.y), int(whole.z));
    float all_ = 0.0;
    for (uint i = 0; i < 8; i++)
    {
        uint3 on = uint3((i >> 2) & 1, (i >> 1) & 1, i & 1);
        float3 part = select(on == 1, fade, 1.0 - fade);
        int64_t h = ((at.x + int64_t(on.x)) * 73856093ll) ^ ((at.y + int64_t(on.y)) * 19349663ll) ^ ((at.z + int64_t(on.z)) * 83492791ll) ^ (seed * 2654435761ll);
        h = (h ^ (h >> 13)) * 1274126177ll;
        h ^= h >> 16;
        all_ += part.x * part.y * part.z * (float(uint(h & 0xffffffll)) / 16777215.0 * 2.0 - 1.0);
    }
    return all_;
}

// How high a surface is lifted at a place, and how much that can change with the distance at most. Whatever the height is, it lies between
// `ends`.
public float lifted(Recipe* r, Step* s, float3 l, out float slope, out float2 ends)
{
    uint kind = kind_of(s);
    float h = 0.0;
    ends = float2(-1.0, 1.0);
    if (kind == NOISE)
    {
        uint many = min(uint(s.c), 16);
        int64_t seed = int64_t((uint64_t(asuint(s.e)) << 32) | uint64_t(asuint(s.d)));
        float size = 1.0, all_ = 0.0;
        for (uint o = 0; o < many; o++)
        {
            h += size * noise(l * (float(1u << o) / s.b), seed + int64_t(17 * o));
            all_ += size;
            size *= 0.5;
        }
        h /= all_;
        slope = s.g;
    }
    else if (kind == PICTURE)
    {
        uint axis = axis_of(s), i = axis == 0 ? 1 : 0, k = axis == 2 ? 1 : 2, first = uint(s.c), w = uint(s.d), high = uint(s.e);
        float2 on = saturate(float2(l[i], l[k]) / s.b + 0.5) * float2(w - 1, high - 1);
        uint2 at = min(uint2(on), uint2(w, high) - 2);
        float2 f = on - float2(at);
        uint n = at.y * w + at.x;
        h = lerp(lerp(height_at(r, first, n), height_at(r, first, n + 1), f.x), lerp(height_at(r, first, n + w), height_at(r, first, n + w + 1), f.x), f.y);
        slope = s.g;
        ends = float2(0.0, 1.0);
    }
    else
    {
        l /= s.b;
        slope = 6.28318530718 * abs(s.a) / s.b;
        if (kind == KNURL)
        {
            h = min(abs(turned(0.5 * (l.x + l.z)).x), abs(turned(0.5 * (l.y - l.z)).x)) * 2.0 - 1.0;
            slope *= 1.41422;
        }
        else if (kind == RIPPLES) h = turned(l.z).x;
        else h = turned(l.x).x * turned(l.y).x * turned(l.z).x;
    }
    ends *= s.a;
    ends = float2(min(ends.x, ends.y), max(ends.x, ends.y));
    return h * s.a;
}

// How much smaller a value is made after its surface was lifted.
public float slowed(Step* s)
{
    uint kind = kind_of(s);
    return (kind == NOISE || kind == PICTURE) && s.a != 0.0 ? s.f : 1.0;
}

// Distances in tiles: what a filter or a hand made of a shape, which no formula describes. A tree of boxes says which tile a place lies in
// (src/tiles/on_card.rs writes it). All lengths in here are counted in cells, 7 along the side of a tile.

// The tile of a place, or the box without any that it lies in. `row`: what stands of it, `corner` and `size`: where it is. With `levels` left
// above the tiles it stops at a box so many levels up.
struct Found { float4 row; float3 corner; float size; bool none; };

Found find(float4* tree, float3 g, uint above)
{
    uint levels = uint(tree[0].w);
    uint3 count = uint3(tree[0].xyz);
    Found f = {};
    f.size = 7.0 * float(1u << (2 * levels));
    uint3 in_ = uint3(clamp(int3(floor(g / f.size)), int3(0), int3(count) - 1));
    f.corner = f.size * float3(in_);
    f.row = tree[3 + (in_.z * count.y + in_.y) * count.x + in_.x];
    for (uint i = levels; i > above && f.row.z >= 0.0; i--)
    {
        f.size *= 0.25;
        in_ = uint3(clamp(int3(floor((g - f.corner) / f.size)), int3(0), int3(3)));
        f.corner += f.size * float3(in_);
        f.row = tree[uint(f.row.z) + (in_.z * 4 + in_.y) * 4 + in_.x];
    }
    f.none = f.row.z < 0.0;
    return f;
}

static const uint WEIGHTS = 64;

// How far up between its least and its most a tile is at a place, or with 64 rows skipped its weight there: straight between its corners.
// `g` counts from the first of them.
float in_tile(float4* tree, float4 row, uint skipped, float3 g)
{
    uint4* corners = (uint4*)(tree + uint(row.z) + skipped);
    g = clamp(g, 0.0, 7.0);
    uint3 at = min(uint3(g), 6);
    float3 part = g - float3(at);
    float v = 0.0;
    for (uint i = 0; i < 8; i++)
    {
        uint3 by = uint3(i & 1, i >> 1 & 1, i >> 2), on = at + by;
        uint n = (on.x * 8 + on.y) * 8 + on.z;
        float3 much = select(by == 1, part, 1.0 - part);
        v += much.x * much.y * much.z * float(corners[n / 8][n / 2 % 4] >> (16 * (n & 1)) & 0xffff);
    }
    return v / 65535.0;
}

// `weight`: how much of the shape below the value takes the place of, for BLEND. `steep` and `left`: see `in_cell`.
struct InTiles { float v, weight, jump, next, steep, left; bool none; };

// How far along `way` a box begins, if it ever does, or for one that is `inside` where it ends.
float to_box(float3 g, float3 way, float3 low, float3 high, bool inside)
{
    float3 over = 1.0 / select(abs(way) < 1.0e-9, 1.0e-9, way), a = (low - g) * over, b = (high - g) * over, n = min(a, b), x = max(a, b);
    float enter = max(n.x, max(n.y, n.z)), leave = min(x.x, min(x.y, x.z));
    if (inside) return max(leave, 0.0);
    return leave < 0.0 || enter > leave + 1.0e-3 ? FAR : max(enter, 0.0);
}

// Of BLEND, for a ray that asks: what the tile says holds no farther than to the end of the cell, and for that it says how much the two
// together can change there at most. Each alone can change much quicker: where the weight grows within a cell, the shape below goes and the
// tile comes, both a long way from 0. What is left is how far they are apart. So `steep` is that of the tile less `below` times its weight,
// for each cell, and `left` the most that is left of how the shape below changes.
InTiles in_cell(float4* tree, float4 row, float3 g, float3 way, float below)
{
    const bool weighs = (uint(row.w) & WEIGHTS) != 0;
    uint4* corners = (uint4*)(tree + uint(row.z));
    g = clamp(g, 0.0, 7.0);
    // on the border of two cells it is the one that the ray goes into
    int3 at = clamp(select(way < 0.0, int3(ceil(g)) - 1, int3(floor(g))), 0, 6);
    float3 part = g - float3(at);
    InTiles t = { 0.0, 0.0, FAR, to_box(g, way, float3(at), float3(at + 1), true), 0.0, 0.0, false };
    float both[8];
    for (uint i = 0; i < 8; i++)
    {
        uint3 by = uint3(i & 1, i >> 1 & 1, i >> 2), on = uint3(at) + by;
        uint n = (on.x * 8 + on.y) * 8 + on.z, shift = 16 * (n & 1);
        float3 much = select(by == 1, part, 1.0 - part);
        float share = much.x * much.y * much.z;
        float v = lerp(row.x, row.y, float(corners[n / 8][n / 2 % 4] >> shift & 0xffff) / 65535.0);
        float weight = weighs ? float(corners[64 + n / 8][n / 2 % 4] >> shift & 0xffff) / 65535.0 : 0.0;
        t.v += share * v;
        t.weight += share * weight;
        t.left = max(t.left, 1.0 - weight);
        both[i] = v - below * weight;
    }
    float3 most = 0.0;
    for (uint i = 0; i < 4; i++)
    {
        uint y = (i & 1) | (i & 2) << 1;
        most = max(most, abs(float3(both[2 * i + 1] - both[2 * i], both[y + 2] - both[y], both[i + 4] - both[i])));
    }
    t.steep = length(most);
    return t;
}

// The value at a place, and how far it is from there to where tiles begin or end: `jump` whichever way, `next` at least so far along `way`.
// `mixes`: as `in_cell` says it of a shape whose value is `below` there.
InTiles in_tiles(float4* tree, float3 g, float3 way, bool mixes, float below)
{
    g -= tree[1].xyz;
    float size = 7.0 * float(1u << (2 * uint(tree[0].w))), far = beside(g, 0.0, size * tree[0].xyz);
    if (far > 0.0) return { 0.0, 0.0, far, to_box(g, way, 0.0, size * tree[0].xyz, false), 0.0, 1.0, true };
    Found f = find(tree, g, 0);
    float3 low = g - f.corner, high = f.size - low;
    float next = to_box(g, way, f.corner, f.corner + f.size, true);
    if (f.none)
    {
        float jump = max(min(min(low.x, min(low.y, low.z)), min(high.x, min(high.y, high.z))), 0.0) + f.row.w;
        return { 0.0, 0.0, jump, next + f.row.w / max(length(way), 1.0e-9), 0.0, 1.0, true };
    }
    uint open = uint(f.row.w);
    if (mixes) return in_cell(tree, f.row, low, way, below);
    float jump = FAR;
    for (uint k = 0; k < 3; k++)
    {
        if ((open >> (2 * k) & 1) != 0) jump = min(jump, low[k]);
        if ((open >> (2 * k + 1) & 1) != 0) jump = min(jump, high[k]);
    }
    float v = lerp(f.row.x, f.row.y, in_tile(tree, f.row, 0, low));
    return { v, (open & WEIGHTS) != 0 ? in_tile(tree, f.row, 64, low) : 0.0, max(jump, 0.0), next, 0.0, 1.0, false };
}

// What tiles do to the shape: `Within` in src/tiles.rs.
public static const uint ADD = 0, CUT = 1, INSTEAD = 2, SHIFT = 3, BLEND = 4, LAID = 5;
// What is in a tile that holds nothing: see `Tile::hole`.
public static const float HOLE = 1.0e25;

public float within(uint how, float v, float own)
{
    return how == ADD ? min(v, own) : how == CUT ? max(v, own) : how == INSTEAD ? own : v + own;
}

// The way of a ray that asks for values, or 0. Where tiles begin or end a value can jump. Who only knows how near that is creeps up to
// each such place, but a ray can go right to it: nothing jumps before `to_jump`.
static float3 along = 0.0;
static float to_jump = FAR;

Value tiled(Recipe* r, Step* s, float3 p, Value a)
{
    solids += uint(s.cost);
    const bool is_ray = any(along != 0.0);
    float3 g = own(s, p) * s.b, way = float3(dot(along, s.x), dot(along, s.y), dot(along, s.z)) * s.b;
    uint how = uint(s.d);
    const bool mixes = is_ray && how == BLEND;
    InTiles t = in_tiles(r.data + uint(s.a), g, way, mixes, a.v);
    float jump = is_ray ? a.jump : min(a.jump, t.jump / s.b);
    to_jump = min(to_jump, t.next);
    if (how == LAID)
    {
        bool is_hole = !t.none && t.v > HOLE;
        float grows = s.c;
        if (t.none)
        {
            float4* ends = r.data + uint(s.e);
            InTiles e = in_tiles(ends, g / 7.0, way / 7.0, false, 0.0);
            grows = ends[1].w * s.b / 7.0;
            if (is_ray) to_jump = min(to_jump, e.next);
            else jump = min(jump, 7.0 * e.jump / s.b);
            t.none = e.none;
            t.v = e.v;
        }
        if (t.none || is_hole) return { a.v, a.v > 0.0 ? min(a.clear, jump) : max(a.clear, -jump), a.grows, jump, -FAR };
        return sure(t.v, 0.0, grows, jump, -FAR);
    }
    if (t.none) return { a.v, a.v > 0.0 ? min(a.clear, jump) : max(a.clear, -jump), a.grows, jump, -FAR };
    if (mixes)
    {
        float grows = max(t.left * a.grows + t.steep * s.b, 1.0);
        return sure((1.0 - t.weight) * a.v + t.v, 0.0, grows, jump, -FAR);
    }
    if (s.e >= 0.0)
    {
        // where they stop on their way, as a sharp crease
        InTiles e = in_tiles(r.data + uint(s.e), g, way, false, 0.0);
        if (!e.none) t.v = how == ADD ? max(t.v, e.v) : min(t.v, e.v);
        if (is_ray) to_jump = min(to_jump, e.next);
        else jump = min(jump, e.jump / s.b);
    }
    float grows = how == INSTEAD ? s.c : how >= SHIFT ? a.grows + s.c : max(a.grows, s.c);
    float2 weights = r.data[uint(s.a) + 2].zw;
    if (how == BLEND && weights.y > 0.0)
    {
        // the weights change what is left of a value, and more so of a large one: no farther than this is it known how much
        const float KNOWN = 2.0;
        jump = min(jump, KNOWN / s.b);
        grows += weights.x * (abs(a.v) * s.b + a.grows * KNOWN);
        a.v *= 1.0 - t.weight;
    }
    return sure(within(how, a.v, t.v), 0.0, grows, jump, -FAR);
}

// `weights`: the least and the most of those.
public struct Around { public float low, high; public float2 weights; public bool any_, gap; };

// The least and the most of the tiles that a ball touches, and whether part of it is outside of them all.
Around in_ball(float4* tree, float3 g, float far, float steep)
{
    g -= tree[1].xyz;
    uint levels = uint(tree[0].w), above = 0;
    float size = 7.0;
    while (above < levels && size < 2.0 * far) { size *= 4.0; above++; }
    float3 all_ = 7.0 * float(1u << (2 * levels)) * tree[0].xyz;
    Around a = { FAR, -FAR, float2(1.0, 0.0), false, false };
    if (beside(g, 0.0, all_) > far) { a.gap = true; return a; }
    if (size < 2.0 * far) return { tree[2].x, tree[2].y, float2(0.0, 1.0), true, true };
    for (uint i = 0; i < 8; i++)
    {
        // a box is as large as the ball, so its eight outer corners meet all boxes it touches
        float3 q = g + far * float3((i & 1) != 0 ? 1.0 : -1.0, (i & 2) != 0 ? 1.0 : -1.0, (i & 4) != 0 ? 1.0 : -1.0);
        if (any(q < 0.0 || q > all_)) { a.gap = true; q = clamp(q, 0.0, all_); }
        Found f = find(tree, q, above);
        if (f.none) { a.gap = true; continue; }
        float low = f.row.x, high = f.row.y;
        uint open = uint(f.row.w);
        float2 weights = float2(0.0, (open & WEIGHTS) != 0 ? 1.0 : 0.0);
        if (above == 0)
        {
            // from the nearest place in it, it is no farther to any other
            float v = lerp(low, high, in_tile(tree, f.row, 0, g - f.corner)), by = steep * far;
            low = max(low, v - by);
            high = min(high, v + by);
            if ((open & WEIGHTS) != 0) weights = saturate(in_tile(tree, f.row, 64, g - f.corner) + far * tree[2].z * float2(-1.0, 1.0));
        }
        else a.gap = a.gap || (open & 1) != 0;
        a.weights = float2(min(a.weights.x, weights.x), max(a.weights.y, weights.y));
        a.any_ = true;
        a.low = min(a.low, low);
        a.high = max(a.high, high);
    }
    return a;
}

public Around tiles_around(Recipe* r, Step* s, float3 p, float d)
{
    float3 g = own(s, p) * s.b;
    float far = d * s.b, steep = s.c / s.b;
    Around a = in_ball(r.data + uint(s.a), g, far, steep);
    if (uint(s.d) == LAID)
    {
        // `gap`: the shape itself counts too
        bool is_hole = a.any_ && a.high > HOLE;
        if (a.gap)
        {
            float4* ends = r.data + uint(s.e);
            Around e = in_ball(ends, g / 7.0, far / 7.0, ends[1].w);
            // they fill their box, which the tree around them may not
            float3 into = g / 7.0 - ends[1].xyz;
            a.gap = any(into < far / 7.0 || into + far / 7.0 > float3(s.f, s.g, s.h));
            a.low = min(a.low, e.low);
            if (!is_hole) a.high = max(a.high, e.high);
            a.any_ = a.any_ || e.any_;
        }
        a.gap = a.gap || is_hole;
        return a;
    }
    if (s.e < 0.0 || !a.any_) return a;
    Around e = in_ball(r.data + uint(s.e), g, far, steep);
    if (!e.any_) return a;
    if (uint(s.d) == ADD) return { max(a.low, e.gap ? a.low : e.low), max(a.high, e.high), a.weights, true, a.gap };
    return { min(a.low, e.low), min(a.high, e.gap ? a.high : e.high), a.weights, true, a.gap };
}

// Of tiles at a place: the value and how it changes from there, and the same of their weight. Close to the place that is all there is to know.
struct Slope
{
    float3 up; float v;
    float3 more; float weight;
    bool none;
};

// A number of a tile at a place, and how it changes along each of its sides: see `in_tile`.
float4 in_tile_and_on(float4* tree, float4 row, uint skipped, float3 g)
{
    uint4* corners = (uint4*)(tree + uint(row.z) + skipped);
    g = clamp(g, 0.0, 7.0);
    uint3 at = min(uint3(g), 6);
    float3 part = g - float3(at);
    float4 all_ = 0.0;
    for (uint i = 0; i < 8; i++)
    {
        bool3 by = bool3((i & 1) != 0, (i & 2) != 0, (i & 4) != 0);
        uint3 on = at + uint3(by);
        uint n = (on.x * 8 + on.y) * 8 + on.z;
        float3 much = select(by, part, 1.0 - part), way = select(by, 1.0, -1.0);
        float v = float(corners[n / 8][n / 2 % 4] >> (16 * (n & 1)) & 0xffff);
        all_ += v * float4(way.x * much.y * much.z, much.x * way.y * much.z, much.x * much.y * way.z, much.x * much.y * much.z);
    }
    return all_ / 65535.0;
}

// For which way their surface faces. Straight between corners it would face another way in each cell, and the light would show them all. So
// this goes in a curve past them (a quadratic B-spline), from 8 places that lie so that each stands for the corners around it with the right
// share. `bends`: off, it goes straight.
Slope slope_at(float4* tree, float3 g, bool bends)
{
    Slope s = {};
    g -= tree[1].xyz;
    const float3 end = 7.0 * float(1u << (2 * uint(tree[0].w))) * tree[0].xyz;
    s.none = any(g < 0.0 || g > end);
    if (s.none) return s;
    Found f = find(tree, g, 0);
    s.none = f.none;
    if (s.none) return s;
    if ((uint(f.row.w) & WEIGHTS) != 0)
    {
        float4 weight = in_tile_and_on(tree, f.row, 64, g - f.corner);
        s.more = weight.xyz;
        s.weight = weight.w;
    }
    bool goes = bends;
    if (goes)
    {
        float3 near = floor(g + 0.5), past = g - near, low = 0.5 * (0.5 - past) * (0.5 - past), high = 0.5 * (0.5 + past) * (0.5 + past);
        float3 half_ = 0.5 * (1.0 - low - high), before = low + half_, after = high + half_, from = near - low / before, to = near + high / after;
        float4 all_ = 0.0;
        Found one = f;
        for (uint i = 0; i < 8 && goes; i++)
        {
            bool3 other = bool3((i & 1) != 0, (i & 2) != 0, (i & 4) != 0);
            float3 at = select(other, to, from);
            if (any(at < one.corner || at > one.corner + 7.0)) one = find(tree, at, 0);
            // nothing goes on past their end
            goes = !one.none && one.row.x < HOLE && all(at >= 0.0 && at <= end);
            if (!goes) break;
            float4 here = in_tile_and_on(tree, one.row, 0, at - one.corner) * (one.row.y - one.row.x) + float4(0.0, 0.0, 0.0, one.row.x);
            float3 much = select(other, after, before), on = select(other, 0.5 + past, 0.5 - past);
            all_ += here * float4(on.x * much.y * much.z, much.x * on.y * much.z, much.x * much.y * on.z, much.x * much.y * much.z);
        }
        if (goes) { s.up = all_.xyz; s.v = all_.w; }
    }
    if (!goes)
    {
        float4 here = in_tile_and_on(tree, f.row, 0, g - f.corner) * (f.row.y - f.row.x);
        s.up = here.xyz;
        s.v = here.w + f.row.x;
    }
    return s;
}

// Of a step: what its tiles do together around the place `at`, in the space and the units of the step before.
Slope slope_of(Recipe* r, Step* s, float3 p)
{
    solids += 4 * uint(s.cost);
    float3 g = own(s, p) * s.b;
    uint how = uint(s.d);
    Slope t = slope_at(r.data + uint(s.a), g, true);
    if (how == LAID)
    {
        if (t.none)
        {
            t = slope_at(r.data + uint(s.e), g / 7.0, false);
            t.up /= 7.0;
        }
        t.none = t.none || t.v > HOLE;
        t.up = (t.up.x * s.x + t.up.y * s.y + t.up.z * s.z) * s.b;
        return t;
    }
    if (!t.none && s.e >= 0.0)
    {
        Slope e = slope_at(r.data + uint(s.e), g, false);
        if (!e.none && (how == ADD ? e.v > t.v : e.v < t.v)) { t.v = e.v; t.up = e.up; }
    }
    t.up = (t.up.x * s.x + t.up.y * s.y + t.up.z * s.z) * s.b;
    t.more = (t.more.x * s.x + t.more.y * s.y + t.more.z * s.z) * s.b;
    return t;
}

// What was found of tiles at the place that is asked which way it faces, in the order of their steps. Right beside it the same counts.
static const uint KEEPS = 4;
struct KeptSlope { Slope slope; float3 at; uint k; };
static KeptSlope kept[KEEPS];
static uint kept_many = 0;

// As `tiled`, for which way it faces. `own_`: whether the tiles say what the surface is there. At an edge between them and the shape that
// stays as it was at the place itself, which `notes` says this is. `k`: the place of the step in the list.
float tiled(Recipe* r, Step* s, uint k, float3 p, float v, bool notes, bool asks, inout bool own_)
{
    uint how = uint(s.d), on = KEEPS;
    Slope t;
    float3 off = 0.0;
    for (uint i = 0; !notes && i < min(kept_many, KEEPS); i++)
        if (kept[i].k == k) on = i;
    if (on < KEEPS) { t = kept[on].slope; off = p - kept[on].at; }
    else t = slope_of(r, s, p);
    if (notes)
    {
        if (kept_many < KEEPS) kept[kept_many] = { t, p, k };
        kept_many++;
    }
    if (t.none) return v;
    float here = t.v + dot(t.up, off);
    if (how == LAID) return here;
    if (how > CUT) return within(how, how == BLEND ? v * (1.0 - t.weight - dot(t.more, off)) : v, here);
    if (asks) own_ = how == ADD ? here < v : here > v;
    return own_ ? here : v;
}

float changed(Recipe* r, Step* s, float3 p, float v)
{
    uint kind = kind_of(s);
    if (kind == SHELL) return abs(v) - s.a;
    if (kind == OFFSET) return v - s.a;
    solids += uint(s.cost);
    float slope;
    float2 ends;
    return (v - lifted(r, s, own(s, p), slope, ends)) / slowed(s);
}

public Value changed(Recipe* r, Step* s, float3 p, Value a)
{
    uint kind = kind_of(s);
    if (THERE_ARE_PIECES && kind == TILES) return tiled(r, s, p, a);
    if (kind == SHELL) return sure(abs(a.v) - s.a, 0.0, a.grows, a.jump, max(a.after, 0.0) - s.a);
    if (kind == OFFSET) return sure(a.v - s.a, 0.0, a.grows, a.jump, a.after - s.a);
    solids += uint(s.cost);
    float slope;
    float2 ends;
    float h = lifted(r, s, own(s, p), slope, ends), by = slowed(s);
    return sure((a.v - h) / by, 0.0, (a.grows + slope) / by, a.jump, (a.after - ends.y) / by);
}

// Going through a list. -----------------------------------------------------------------------------------------------------------------

// The value of a list that is SIMPLE. It puts nothing aside, and so needs no memory beside the card's registers.
Value simple(Recipe* r, uint first, uint many, float3 p, out uint owner)
{
    Value now = plain(FAR, 1.0);
    owner = 0;
    for (uint k = 0; k < many; k++)
    {
        uint word = r.lists[first + k], i = word & NUMBER, as_ = word >> 30;
        if (as_ == TURN) { now = opposite(now); continue; }
        Step* s = r.steps + i;
        uint how = as_ == AS_WRITTEN ? how_of(s) : BEGINS;
        Value one = plain(solid<false>(r, s, p), steep(s));
        bool takes = true;
        if (how == BEGINS) now = as_ == OPPOSITE ? opposite(one) : one;
        else if (seam_of(s) != SHARP) now = joined(s, how, now, one, takes);
        else
        {
            if (how == SUBTRACT) one = opposite(one);
            if (how == NEAREST)
            {
                takes = abs(one.v) < abs(now.v);
                if (takes) { now = one; owner = i; }
                continue;
            }
            bool adds = how == UNION;
            takes = adds ? one.v < now.v : one.v > now.v;
            if (takes) now.v = one.v;
            now.clear = adds ? min(now.clear, one.clear) : max(now.clear, one.clear);
            now.grows = max(now.grows, one.grows);
        }
        if (takes) owner = i;
    }
    return now;
}

// The way a ray goes behind a mirror, from a place in its space. Where it meets the mirror it turns around, so nothing is known from there on.
float3 mirrored(Step* s, float3 l, float3 way)
{
    way = float3(dot(way, s.x), dot(way, s.y), dot(way, s.z));
    uint axis = axis_of(s);
    if (l[axis] * way[axis] < 0.0) to_jump = min(to_jump, -l[axis] / way[axis]);
    if (l[axis] < 0.0) way[axis] = -way[axis];
    return way;
}

// The value at `p` from these steps, and the one whose surface is the nearest.
public Value value(Recipe* r, uint first, uint many, float3 p, out uint owner)
{
    looks++;
    is_smooth = false;
    if ((many & SIMPLE) != 0) return simple(r, first, many & ~SIMPLE, p, owner);
    Value now = plain(FAR, 1.0), aside[ASIDE] = {};
    float3 places[FOLDS] = {};
    uint folds[FOLDS] = {}, owners[ASIDE] = {};
    uint up = 0, deep = 0;
    const float3 way = along;                                       // folds lead it elsewhere
    owner = 0;
    for (uint k = 0; k < many; k++)
    {
        uint word = r.lists[first + k], i = word & NUMBER, as_ = word >> 30;
        if (as_ == TURN) { now = opposite(now); continue; }
        Step* s = r.steps + i;
        uint kind = kind_of(s), how = as_ == AS_WRITTEN ? how_of(s) : BEGINS;
        if (kind <= JOIN)
        {
            Value one = now, two;
            uint other = i, steps = 1;
            bool swaps = false;
            if (kind == JOIN)
            {
                up--;
                two = aside[min(up, ASIDE - 1)];
                other = owners[min(up, ASIDE - 1)];
                swaps = (s.bits & SWAPPED) == 0;
            }
            else if (is_past(s, how, p, 0.0, how == UNION ? now.v : abs(now.v))) continue;
            else if (THERE_ARE_PIECES && kind == SHEETS)
            {
                uint tiles = how == BEGINS && as_ != OPPOSITE ? laid_after(r, first, many, k) : 0;
                if (tiles != 0)
                {
                    // most places need none of its steps
                    Value v = tiled(r, r.steps + (r.lists[first + tiles] & NUMBER), p, plain(FAR, 1.0));
                    if (v.v < FAR)
                    {
                        if (k > 0 && up < ASIDE) { aside[up] = now; owners[up] = owner; }
                        up++;
                        now = v;
                        owner = i;
                        k = tiles;
                        continue;
                    }
                }
                if (how == BEGINS && as_ != OPPOSITE) steps = smooth_steps(r, first, many, k);
                is_smooth = steps == many;
                two = plain(to_smooth(r, r.lists + first + k, steps, i, p, false, is_smooth && at_least, other), 1.0);
                k += steps - 1;
            }
            else two = of_solid(r, s, p);
            if (how == BEGINS)
            {
                if (k + 1 > steps && up < ASIDE) { aside[up] = now; owners[up] = owner; }
                up++;
                now = as_ == OPPOSITE ? opposite(two) : two;
                owner = other;
                continue;
            }
            if (swaps) { one = two; two = now; }
            bool takes;
            now = joined(s, how, one, two, takes);
            if (takes != swaps) owner = other;
        }
        else if (kind < MIRROR)
        {
            if (THERE_ARE_PIECES && as_ != AS_WRITTEN)
            {
                // tiles that stand for the shape below, which isn't in the list
                if (k > 0 && up < ASIDE) { aside[up] = now; owners[up] = owner; }
                up++;
                now = plain(FAR, 1.0);
                owner = i;
                is_smooth = many == 1;
            }
            now = changed(r, s, p, now);
        }
        else if (kind != BACK)
        {
            places[min(deep, FOLDS - 1)] = p;
            folds[min(deep, FOLDS - 1)] = i;
            deep++;
            float3 l = own(s, p);
            p = unfolded(r, s, l);
            if (THERE_ARE_PIECES) along = kind == MIRROR ? mirrored(s, l, along) : 0.0;
        }
        else
        {
            deep--;
            Step* fold = r.steps + folds[min(deep, FOLDS - 1)];
            float3 before = places[min(deep, FOLDS - 1)];
            now = out_of(r, fold, own(fold, before), p, now);
            p = before;
            if (THERE_ARE_PIECES) along = deep == 0 ? way : 0.0;
        }
    }
    return now;
}

// The value alone, close to a place where `value` was asked. Of what decides alone, the lower one of two and the side of a wall, it notes
// for the first steps which it is, or goes by what was noted: `picks`, of which there are BITS.
static const uint BITS = 64;

float beside_it<let UP : int, let DEEP : int>(Recipe* r, uint first, uint many, float3 p, bool notes, inout uint64_t picks, inout uint64_t sides)
{
    const bool SOLIDS = DEEP == 1;
    looks++;
    is_smooth = false;
    float now = FAR, aside[UP] = {};
    float3 places[DEEP] = {};
    uint folds[DEEP] = {};
    uint up = 0, deep = 0;
    for (uint k = 0; k < many; k++)
    {
        uint word = r.lists[first + k], i = word & NUMBER, as_ = word >> 30;
        uint64_t bit = 1ull << (k % 64);
        if (as_ == TURN) { now = -now; continue; }
        Step* s = r.steps + i;
        uint kind = kind_of(s), how = as_ == AS_WRITTEN ? how_of(s) : BEGINS, seam = seam_of(s);
        bool second = k < BITS && (picks & bit) != 0, asks = notes || k >= BITS;
        uint steps = 1;
        if (kind <= JOIN)
        {
            float a = now, b;
            if (!SOLIDS && kind == JOIN)
            {
                up--;
                b = aside[min(up, UP - 1)];
                if ((s.bits & SWAPPED) == 0) { a = b; b = now; }
            }
            else if (!SOLIDS && asks && is_past(s, how, p, 0.0, how == UNION ? now : abs(now))) continue;
            else if (!SOLIDS && THERE_ARE_PIECES && kind == SHEETS)
            {
                uint owner, tiles = how == BEGINS && as_ != OPPOSITE ? laid_after(r, first, many, k) : 0;
                if (tiles != 0)
                {
                    float v = tiled(r, r.steps + (r.lists[first + tiles] & NUMBER), tiles, p, FAR, notes, asks, second);
                    if (v < FAR)
                    {
                        if (k > 0 && up < UP) aside[up] = now;
                        up++;
                        now = v;
                        k = tiles;
                        continue;
                    }
                }
                if (how == BEGINS && as_ != OPPOSITE) steps = smooth_steps(r, first, many, k);
                is_smooth = steps == many;
                b = to_smooth(r, r.lists + first + k, steps, i, p, !notes, false, owner);
                k += steps - 1;
            }
            else
            {
                on_planes = !asks && (sides & bit) == 0;
                is_beside = false;
                b = solid<DEEP != 1>(r, s, p);
                on_planes = false;
                if (notes && k < BITS && is_beside) sides |= bit;
            }
            if (how == BEGINS)
            {
                if (!SOLIDS && k + 1 > steps && up < UP) aside[up] = now;
                up++;
                now = as_ == OPPOSITE ? -b : b;
                continue;
            }
            if (how == BETWEEN) { now = (1.0 - s.a) * a + s.a * b - s.b; continue; }
            if (how == NEAREST)
            {
                if (asks) second = abs(b) < abs(a);
                now = second ? b : a;
                if (notes && k < BITS && second) picks |= bit;
                continue;
            }
            if (marks(seam)) { now = marked(seam, s.seam, a, b); continue; }
            bool flips = how != UNION;
            if (flips) a = -a;
            if (how == INTERSECT) b = -b;
            if (asks) second = b < a;
            now = seam == SHARP ? (second ? b : a) : seamed(seam, s.seam, s.bits >> 24, a, b, flips);
            if (flips) now = -now;
        }
        else if (SOLIDS) continue;
        else if (kind < MIRROR)
        {
            if (THERE_ARE_PIECES && as_ != AS_WRITTEN)
            {
                if (k > 0 && up < UP) aside[up] = now;
                up++;
                now = FAR;
            }
            if (asks) second = now < 0.0;
            if (THERE_ARE_PIECES && kind == TILES) now = tiled(r, s, k, p, now, notes, asks, second);
            else now = kind == SHELL ? (second ? -now : now) - s.a : changed(r, s, p, now);
        }
        else if (kind != BACK)
        {
            uint d = min(deep++, DEEP - 1);
            folds[d] = i;
            places[d] = p;
            p = unfolded(r, s, own(s, p));
        }
        else
        {
            uint d = min(--deep, DEEP - 1);
            Step* fold = r.steps + folds[d];
            p = places[d];
            float3 l = own(fold, p);
            now /= stretch(r, fold, l, off_fold(r, fold, l), 0.0).y;
        }
        if (notes && k < BITS && second) picks |= bit;
    }
    return now;
}

// Four places around one, for how a value changes there.
static const uint AROUND = 4;

float3 corner_of(uint i) { return float3(i == 0 || i == 3 ? 1 : -1, i == 2 || i == 3 ? 1 : -1, i == 1 || i == 3 ? 1 : -1); }

// `all_`: the sum of these places, each times the value there.
float3 upward(float3 all_, float3 way)
{
    float long_ = length(all_);
    return long_ > 1.0e-4 && long_ < 1.0e15 ? all_ / long_ : -way;
}

// Which way the surface faces at `p`: that surface which is the nearest at `p` itself, so at an edge it is never something between two.
// Where all is the same, as on a sheet without thickness, it faces the eye.
public float3 facing(Recipe* r, float3 p, float3 way)
{
    Place c = place_at(r, p);
    if (c.many == 0) return -way;
    uint64_t picks = 0, sides = 0;
    float3 all_ = 0.0;
    if (THERE_ARE_PIECES) to_sides = 2.0 * APART;
    near_step = NUMBER;
    kept_many = 0;
    for (uint i = 0; i <= AROUND; i++)
    {
        float3 beside = i == 0 ? 0.0 : corner_of(i - 1);
        float3 at = p + APART * beside;
        float v;
        // a list that is SIMPLE needs next to no memory for it
        if ((c.many & SIMPLE) != 0) v = beside_it<1, 1>(r, c.first, c.many & ~SIMPLE, at, i == 0, picks, sides);
        else v = beside_it<ASIDE, FOLDS>(r, c.first, c.many, at, i == 0, picks, sides);
        if (THERE_ARE_PIECES && is_smooth && any(near_up != 0.0)) return near_up;
        if (THERE_ARE_PIECES && i == 0) { goes_by_one = true; to_sides += 2.0 * abs(v); } // a ray ends a little before what it meets
        all_ += beside * v;
    }
    if (THERE_ARE_PIECES) { to_sides = 0.0; goes_by_one = false; }
    return upward(all_, way);
}

// Rays. ---------------------------------------------------------------------------------------------------------------------------------

public struct Place { public uint first, many; public float clear; public float3 corner; public float size; };

// The smallest cell a place lies in.
public Place place_at(Recipe* r, float3 p)
{
    float size = r.size;
    uint3 at = uint3(clamp(int3(floor((p - r.low) / size)), int3(0), int3(r.count) - 1)), blocks = (r.count + 3) / 4, b = at / 4, in_ = at % 4;
    float3 corner = r.low + size * float3(at);
    Cell cell = r.cells[64 * (r.block + (b.z * blocks.y + b.y) * blocks.x + b.x) + (in_.z * 4 + in_.y) * 4 + in_.x];
    for (uint i = 0; i < 2 && cell.many == CUT_UP; i++)
    {
        size *= 0.25;
        in_ = uint3(clamp(int3(floor((p - corner) / size)), int3(0), int3(3)));
        corner += size * float3(in_);
        cell = r.cells[64 * cell.first + (in_.z * 4 + in_.y) * 4 + in_.x];
    }
    return { cell.first, cell.many, cell.clear, corner, size };
}

// How far a place is from the surface, below 0 inside. Only the side it is on is sure.
public float off_it(Recipe* r, float3 p)
{
    if (any(p < r.low) || any(p > r.low + r.size * float3(r.count))) return FAR;
    Place c = place_at(r, p);
    if (c.many == 0) return c.clear;
    near_step = NUMBER;
    if (THERE_ARE_PIECES) { along = 0.0; to_jump = FAR; at_least = false; }
    uint owner;
    return value(r, c.first, c.many, p, owner).v;
}

// How deep a place lies in it, no deeper than it can tell. 0 outside.
public float depth_in(Recipe* r, float3 p)
{
    if (any(p < r.low) || any(p > r.low + r.size * float3(r.count))) return 0.0;
    Place c = place_at(r, p);
    if (c.many == 0) return c.clear < 0.0 ? r.deep : 0.0;
    near_step = NUMBER;
    if (THERE_ARE_PIECES) { along = 0.0; to_jump = FAR; at_least = false; }
    uint owner;
    return clamp(-value(r, c.first, c.many, p, owner).v, 0.0, r.deep);
}

// How far around a place inside there surely is no surface. 0: nobody knows, or it is not inside.
public float free_inside(Recipe* r, float3 p)
{
    if (any(p < r.low) || any(p > r.low + r.size * float3(r.count))) return 0.0;
    Place c = place_at(r, p);
    float3 off = p - c.corner - 0.5 * c.size;
    if (c.many == 0) return max(-c.clear - length(off), 0.0);
    near_step = NUMBER;
    if (THERE_ARE_PIECES) { along = 0.0; to_jump = FAR; at_least = false; }
    uint owner;
    Value now = value(r, c.first, c.many, p, owner);
    // what a cell says holds only inside it
    float3 left = 0.5 * c.size - abs(off);
    return now.v < 0.0 ? clamp(min(left.x, min(left.y, left.z)), 0.0, max(-now.clear, 0.0)) : 0.0;
}

static const float LEAP = 0.05;
// Less than this is as exact as the numbers are.
public static const float OUTSIDE = 1.0e-4;

public static const uint PASSED = 0, MET = 1, PAUSED = 2;

// How a march went. PASSED: there is nothing. MET: the surface is at `far`. PAUSED: it used up what it was allowed, there is nothing up
// to `far`, and it can go on from there.
public struct Marched { public uint how; public float far; public uint step; };

// Follows a ray from outside to the surface, no farther than `most`: `looks_most` looks at most, and no new one once it worked out so many
// solids. The ray is `wide` wide where it starts, and gets `cone` wider with each unit; a hit is exact to a small part of that. Each look
// brings it on by a least length, so a march that goes on often enough always ends. `way` has length 1.
// `inside`: for a ray that starts inside, to where it comes out. Between two solids that touch, the value says that a surface is there, but
// there is no way out, so this only ends where it is outside. That may be a little behind `most`, the end of what holds it all.
// `asks`, when it is more than 0: nobody knows yet whether it starts inside, and it does when it starts deeper than this.
public Marched march(Recipe* r, float3 from, float3 way, float begin, float most, float wide, float cone, float asks, inout bool inside, uint looks_most, uint solids_most)
{
    if (outside_only) { inside = false; asks = 0.0; }
    way = select(abs(way) < 1.0e-9, float3(1.0e-9), way);
    uint before = solids;
    near_step = NUMBER;
    float3 over = 1.0 / way, high = r.low + r.size * float3(r.count);
    float3 a = (r.low - from) * over, b = (high - from) * over, n = min(a, b), x = max(a, b);
    float far = max(begin, max(n.x, max(n.y, n.z))), leave = min(most, min(x.x, min(x.y, x.z)));
    far += 1.0e-3;
    const float behind = most + 0.01 + 0.1 * (wide + cone * most);
    if (inside)
    {
        far = begin;
        leave = behind;
    }
    // What is worked out is always the value at one place, for one of four reasons, so all of it stands here once: ASKS whether it starts
    // inside; LOOKS for the surface; NEARS it, where it is next to one; and CHECKS it. Whatever is begun is brought to its end.
    const uint LOOKS = 0, NEARS = 1, CHECKS = 2, ASKS = 3;
    uint doing = asks > 0.0 ? ASKS : LOOKS, i = 0, tries = 0, sides = 0, first = 0, many = 0, home = 0, home_many = 0;
    bool enters = true, jumps = false, leapt = false;
    float clear = 0.0, stop = 0.0;                                  // `clear`: of a cell without steps
    // Steps reach farther than is surely free, and go back when two of them don't touch: many fewer looks along a wall. What a cell says
    // holds only inside it, so no step leaves it. `last` of the last `step` was surely free.
    float reach = 1.5, last = 0.0, step = 0.0, old = 0.0, end = 0.0, close = 0.0, free = 0.0, grows = 1.0, on = 0.0, careful = 0.0;
    float3 at = 0.0, up = 0.0;                                      // of the check
    float v = 0.0, begun_far = 0.0, begun_step = 0.0, begun_v = 0.0;
    uint owner = 0, begun_owner = 0;
    while (doing != LOOKS || (i < looks_most && solids - before < solids_most && far + last - step < leave))
    {
        float3 p = doing == CHECKS ? at : doing == ASKS ? from : from + way * far;
        if (enters)
        {
            if (inside && any(p < r.low || p > high)) return { MET, far, 0 };
            Place c = place_at(r, p);
            enters = false;
            first = c.first;
            many = c.many;
            clear = c.clear;
            if (doing == LOOKS)
            {
                float3 to = (select(way > 0.0, c.corner + c.size, c.corner) - from) * over;
                end = max(min(to.x, min(to.y, to.z)), far) + 1.0e-3;
                step = last = old = 0.0;
                leapt = false;
                reach = 1.5;
                home = first;
                home_many = many;
                if (many == 0)
                {
                    if (inside && c.clear >= 0.0) return { MET, far, 0 };
                    far = inside ? end : max(end, far + c.clear - length(p - c.corner - 0.5 * c.size));
                    i++;
                    looks++;
                    enters = true;
                    continue;
                }
            }
        }
        if (doing == ASKS && many == 0)
        {
            inside = clear < 0.0;
            if (inside) { far = begin; leave = behind; }
            doing = LOOKS;
            enters = true;
            continue;
        }
        if (doing == CHECKS && sides < AROUND) p += APART * corner_of(sides);
        uint its;
        if (THERE_ARE_PIECES) { along = doing == LOOKS ? way : 0.0; to_jump = FAR; at_least = doing == LOOKS && !inside; }
        Value now = value(r, first, many, p, its);
        // as with a cell, no step leaves the part within which nothing jumps
        if (doing == LOOKS) stop = THERE_ARE_PIECES ? min(end, far + to_jump + 1.0e-3) : end;
        bool goes_on = false;
        if (doing == ASKS)
        {
            inside = now.v < -asks;
            if (inside) { far = begin; leave = behind; }
            doing = LOOKS;
            enters = true;
            continue;
        }
        if (doing == LOOKS)
        {
            i++;
            v = now.v;
            free = now.clear;
            close = max(5.0e-4, 0.1 * (wide + cone * far));
            if (inside)
            {
                if (v > OUTSIDE)
                {
                    if (!leapt) return { MET, far, its };
                    careful = far;
                    leapt = false;
                    far += last - step;
                    step = last;
                    continue;
                }
                // Where the value jumps next to nothing is surely free, maybe all the way: see below. Not near a way out, nor a hair
                // beyond it (`v` above 0), or a thin gap is missed
                last = max(min(-free, stop - far), 0.5 * close);
                leapt = v < 0.0 && last < LEAP && free > 0.9 * v / now.grows && far >= careful && far + LEAP < stop;
                step = leapt ? LEAP : last;
                far += step;
                enters = far >= end;
                continue;
            }
            if (leapt ? v < close : step > last && last + max(free, 0.0) < step)
            {
                careful = far;
                leapt = false;
                far += last - step;
                step = last;
                reach = 1.0;
                continue;
            }
            // where the value is small beside how far is surely free, the surface isn't near
            v = max(v, free);
            // coming in steeply, the last half pixel is nearly a straight line: no need to creep along it
            jumps = free < 0.9 * v / now.grows;
            goes_on = !(v < close || (v < 5.0 * close && old - v > 0.3 * step));
            if (!goes_on)
            {
                doing = NEARS;
                tries = 0;
                owner = its;
                grows = now.grows;
                begun_far = far; begun_step = step; begun_v = v; begun_owner = owner;
            }
        }
        else if (doing == NEARS)
        {
            // free here and free there, but not all the way between: that may be a thin wall, seen from far away
            if (abs(now.v) >= abs(v) || (now.v > 0.0 && on > (max(v, 0.0) + now.v) / grows)) { far -= on; tries = 3; }
            else { step += on; v = now.v; owner = its; tries++; }
        }
        else if (sides < AROUND)
        {
            up += corner_of(sides) * now.v;
            if (++sides < AROUND) continue;
            // down the slope a real surface comes nearer with every step
            at -= upward(up, way) * v;
            enters = true;
            continue;
        }
        else
        {
            goes_on = many == 0 || now.v > 0.5 * v;
            v = now.v;
            tries++;
            sides = 0;
            up = 0.0;
        }
        if (doing == NEARS)
        {
            if (tries < 3 && abs(v) > 1.0e-3 && old > v)
            {
                on = clamp(v * step / (old - v), -step, 5.0 * close);
                far += on;
                continue;
            }
            if (v > close)
            {
                // back over a place where the value jumps
                far = begun_far; step = begun_step; v = begun_v; owner = begun_owner;
                goes_on = true;
            }
            else
            {
                if (THERE_ARE_PIECES && is_smooth) return { far < leave ? MET : PASSED, far, owner };
                // Whether the surface is as near as the value says. Inside of a cut it may not be: where the cutter ends in the open, the
                // value is how far that end is, and holes seen from far away would close.
                begun_v = v;
                doing = CHECKS;
                at = from + way * far;
                up = 0.0;
                tries = sides = 0;
            }
        }
        if (doing == CHECKS && !goes_on)
        {
            if (v <= 1.0e-3 || tries >= 4) return { far < leave ? MET : PASSED, far, owner };
            continue;
        }
        if (doing != LOOKS)
        {
            // on along it as before
            doing = LOOKS;
            v = begun_v;
            first = home;
            many = home_many;
            free = max(free, 1.0e-3);
        }
        free = max(free, 2.0e-4);
        old = v;
        last = free;
        if (far + free >= stop) { enters = stop == end; far = max(stop, far + 2.0e-4); step = last = old = 0.0; leapt = false; continue; }
        // Beside a place where the value jumps next to nothing is surely free, all along it. There a step is as long as may be missed, and
        // goes back when the surface was in it
        leapt = jumps && free < LEAP && far >= careful && far + LEAP < stop;
        step = leapt ? LEAP : far + free * reach < stop ? free * reach : free;
        far += step;
    }
    // the last step may have reached farther than was free, and nobody looked there yet
    far += last - step;
    return { far < leave ? PAUSED : PASSED, far, 0 };
}

// How far a bundle of rays round this one surely meets nothing: it is `wide` to each side where it starts and gets `grows` wider with each
// unit. By all steps, so for shapes of not too many.
public float clear_way(Recipe* r, float3 from, float3 way, float most, float wide, float grows)
{
    float far = 0.0;
    for (uint i = 0; i < 24 && far < most; i++)
    {
        uint owner;
        float room = wide + grows * far, free = value(r, r.first, r.many, from + way * far, owner).clear - room;
        if (free < 0.3 * room) break;
        far += free / (1.0 + grows);
    }
    return min(far, most);
}
