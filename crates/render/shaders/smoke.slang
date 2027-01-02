// SPDX-License-Identifier: GPL-3.0-or-later
// Smoke: how thick it is at each place, in bricks of 8 by 8 by 8 cells (geometry/src/smoke.rs makes them). Where there is none there is no
// brick. A place between the corners of a cell is mixed from all eight of them.
//
// A path meets smoke by chance, as often as it is thick there. Each smoke is asked by itself, and the nearest of what they answer counts:
// that is the same as if all of them were one, so any number may overlap. Of a shadow ray's light each takes its share.
//
// Two ways go through a brick, and both are exact. Where little can be in it, a few looks at places taken by chance do (Woodcock's: as if it
// were as thick everywhere as at its thickest, and what is too much is given back by chance). Where much is in it that would take more looks
// than there are cells, so there the smoke along the ray is added up cell by cell: between two sides of a cell it is a polynomial of the
// third degree. So a brick costs the same at most however thick it is, and no step has a length that anyone has to choose.
module smoke;
import cost;
import fog;
import paths;
import shapes;
import records;
import random;

// Whether there is any. Programs for pictures without it are made without what asks for it.
#ifdef SMOKES
public static const bool THERE_IS_SMOKE = true;
#else
public static const bool THERE_IS_SMOKE = false;
#endif

public static const int CELLS = 8;          // along each side of a brick
public static const int CORNERS = 9;
static const float FEW = 12.0;       // looks in a brick up to which they are taken by chance
static const float ALL_GONE = 40.0;  // behind so much smoke nothing of a light is left

public struct Smoke
{
    public float3 back[3];       // from the world to its cells, by rows, for what is counted from `at`
    public float3 at;            // its first corner
    public int3 bricks;          // how many it is long
    public float leans;          // what it scatters goes on ahead at 1, to all sides at 0 and back at -1
    public float3 color;         // of the light that it meets this much goes on
    public float thick;          // of 1 in the bricks: how much is met with each meter
    public uint* where_;         // of each brick which of those below it is, and NONE where nothing is
    public float* most;          // the thickest in each
    public uint* corners;        // two to a number, from 0 to the thickest of the brick
};

// What smoke does to a path before the next surface.
public struct Drift
{
    public float far;            // as far as it comes
    public uint by;              // whose smoke it met there, or which fog with FOG; NONE: none
    public float weight;         // what the path counts for from there
};

public static const uint FOG = 1u << 30;

// Numbers for as many looks as it takes, from one that a path has for this.
public struct Dice
{
    public uint state;
    [mutating] public float next() { state = state * 747796405u + 2891336453u; return min(float(mix(state)) * 2.3283064e-10, 0.99999994); }
};

// A ray in the cells of a smoke, and its walk from brick to brick, or in one from cell to cell.
struct Line { float3 from, way; };

struct Steps
{
    int3 at, go;                 // which one, and which way to the next along each side
    float3 next, each;           // how far the ray is when it comes into the next along each side, and how far one is long
    float near;

    // From `near` on, through cubes of this size.
    __init(Line l, float near, float size, int3 low, int3 high)
    {
        float3 over = 1.0 / select(abs(l.way) < 1.0e-20, float3(1.0e-20), l.way);
        at = clamp(int3(floor((l.from + l.way * near) / size)), low, high);
        go = int3(select(over > 0.0, 1.0, -1.0));
        next = (float3(at + max(go, 0)) * size - l.from) * over;
        each = abs(over) * size;
        this.near = near;
    }

    float leaves() { return max(min(next.x, min(next.y, next.z)), near); }

    [mutating] void on()
    {
        near = leaves();
        uint k = next.x <= next.y ? (next.x <= next.z ? 0 : 2) : (next.y <= next.z ? 1 : 2);
        at[k] += go[k];
        next[k] += each[k];
    }
};

Line line_in(Smoke* s, float3 from, float3 way)
{
    float3 p = from - s.at;
    return { { dot(s.back[0], p), dot(s.back[1], p), dot(s.back[2], p) }, { dot(s.back[0], way), dot(s.back[1], way), dot(s.back[2], way) } };
}

// The part of a ray that is in a box.
public float2 part_in(float3 low, float3 high, float3 from, float3 way, float near, float far)
{
    float3 over = 1.0 / select(abs(way) < 1.0e-20, float3(1.0e-20), way), a = (low - from) * over, b = (high - from) * over;
    float3 first = min(a, b), last = max(a, b);
    return { max(near, max(first.x, max(first.y, first.z))), min(far, min(last.x, min(last.y, last.z))) };
}

// One brick, from 0 to 1 of its thickest. `p` from its corner, in cells.
struct Brick
{
    uint* corners;

    float corner(int i) { uint two = corners[i >> 1]; return float((i & 1) != 0 ? two >> 16 : two & 0xffff) / 65535.0; }

    float thick(float3 p)
    {
        int3 c = clamp(int3(floor(p)), 0, CELLS - 1);
        float3 t = saturate(p - float3(c));
        int i = c.x + CORNERS * (c.y + CORNERS * c.z);
        static const int Y = CORNERS, Z = CORNERS * CORNERS;
        worked++;
        float low = lerp(lerp(corner(i), corner(i + 1), t.x), lerp(corner(i + Y), corner(i + Y + 1), t.x), t.y);
        float high = lerp(lerp(corner(i + Z), corner(i + Z + 1), t.x), lerp(corner(i + Z + Y), corner(i + Z + Y + 1), t.x), t.y);
        return lerp(low, high, t.z);
    }
};

// Where between two sides of a cell, 0 to 1, so much is behind. From how thick it is at both, and at a third and two thirds of the way.
float where_gone(float4 d, float much)
{
    // as a polynomial, added up
    float a = d.x, b = (-11.0 * d.x + 18.0 * d.y - 9.0 * d.z + 2.0 * d.w) * 0.5;
    float c = (18.0 * d.x - 45.0 * d.y + 36.0 * d.z - 9.0 * d.w) * 0.5, e = (-9.0 * d.x + 27.0 * d.y - 27.0 * d.z + 9.0 * d.w) * 0.5;
    float low = 0.0, high = 1.0;
    for (uint i = 0; i < 20; i++)
    {
        float t = 0.5 * (low + high);
        if (t * (a + t * (b / 2.0 + t * (c / 3.0 + t * e / 4.0))) < much) low = t;
        else high = t;
    }
    return 0.5 * (low + high);
}

// Goes through the smoke from `near` to `far`. `much`: how much of it a path gets through; it stops where that is used up, and returns how
// far that is, else `far`. `light`: for a shadow ray, which never stops for anything else than that nothing is left: what is left of it.
float through(Smoke* s, float3 from, float3 way, float near, float far, inout float much, bool stops, inout float light, inout Dice dice)
{
    Line l = line_in(s, from, way);
    float2 part = part_in(0.0, float3(s.bricks * CELLS), l.from, l.way, near, far);
    if (!(part.x < part.y)) return far;
    Steps bricks = Steps(l, part.x, float(CELLS), 0, s.bricks - 1);
    uint limit = uint(s.bricks.x + s.bricks.y + s.bricks.z);
    for (uint i = 0; i < limit && bricks.near < part.y; i++)
    {
        worked++;
        uint which = s.where_[bricks.at.x + s.bricks.x * (bricks.at.y + s.bricks.y * bricks.at.z)];
        float here = bricks.near, leaves = min(bricks.leaves(), part.y);
        if (which != NONE && here < leaves)
        {
            float most = s.most[which] * s.thick;
            Brick brick = { s.corners + which * ((CORNERS * CORNERS * CORNERS + 1) / 2) };
            float3 corner = float3(bricks.at * CELLS);
            Line in_ = { l.from - corner, l.way };
            if (most * (leaves - here) <= FEW)
            {
                // (the limit is never met: 12 looks are usual where there are most)
                float left = stops ? much : -log(1.0 - dice.next());
                for (uint k = 0; k < 100; k++)
                {
                    float on = here + left / most;
                    if (!(on < leaves)) { left -= (leaves - here) * most; break; }
                    here = on;
                    float share = brick.thick(in_.from + in_.way * here);
                    if (!stops) light *= 1.0 - share;
                    else if (dice.next() < share) { much = 0.0; return here; }
                    left = -log(1.0 - dice.next());
                }
                if (stops) much = left;
            }
            else
            {
                Steps cells = Steps(in_, here, 1.0, 0, CELLS - 1);
                float before = brick.thick(in_.from + in_.way * here);
                for (uint k = 0; k < 3 * CELLS && cells.near < leaves; k++)
                {
                    float a = cells.near, b = min(cells.leaves(), leaves);
                    float after_ = brick.thick(in_.from + in_.way * b), middle = brick.thick(in_.from + in_.way * (0.5 * (a + b)));
                    float gone = (before + 4.0 * middle + after_) / 6.0 * (b - a) * most;
                    if (gone > much)
                    {
                        if (!stops) { light = 0.0; return far; }
                        float one = brick.thick(in_.from + in_.way * lerp(a, b, 1.0 / 3.0)), two = brick.thick(in_.from + in_.way * lerp(a, b, 2.0 / 3.0));
                        return lerp(a, b, where_gone({ before, one, two, after_ }, much / (most * (b - a))));
                    }
                    much -= gone;
                    if (!stops) light *= exp(-gone);
                    before = after_;
                    cells.on();
                }
            }
            if (!stops && !(light > 0.0)) return far;
        }
        bricks.on();
        if (any(bricks.at < 0) || any(bricks.at >= s.bricks)) break;
    }
    return far;
}

// All smokes that a ray comes through, by the boxes of a tree as in walk.slang.
public struct Air
{
    public Node* nodes;
    public Smoke* all;           // in the order of the tree
    public uint nodes_many;      // 0: no smoke
    public uint fogs_many;
    public Fog* fogs;

    public float3 color(uint by) { return (by & FOG) != 0 ? fogs[by & ~FOG].color : all[by].color; }
    public float leans(uint by) { return (by & FOG) != 0 ? fogs[by & ~FOG].leans : all[by].leans; }
};

// How far a path comes before smoke scatters or takes its light, if it does. `u`: a number of the path, and `more` for all others that it takes.
// `often` and `bright`: see fog.slang.
public Drift drifts(Air* air, Asked a, float u, uint more, bool often, Bright bright)
{
    Drift d = { a.far, NONE, 1.0 };
    Dice dice = { more };
    bool first = true;
    for (uint n = 0; n < air.nodes_many;)
    {
        worked++;
        Node* node = air.nodes + n;
        float2 part = part_in(node.low, node.high, a.from, a.way, a.near, d.far);
        bool outside = !(part.x < part.y);
        n = !outside && node.thing == NONE ? n + 1 : node.past;
        if (outside || node.thing == NONE) continue;
        float much = -log(1.0 - (first ? u : dice.next())), light = 1.0;
        first = false;
        float far = through(air.all + node.thing, a.from, a.way, part.x, part.y, much, true, light, dice);
        if (far < part.y) d = { far, node.thing, 1.0 };
    }
    // the first fog comes last: only then is known that nothing else ends the way before it, and it may be met elsewhere and more often than it is there
    for (uint i = air.fogs_many; i > 0; i--)
    {
        float weight, far = met_in(air.fogs + (i - 1), a, d.far, often && i == 1, { bright.at, i == 1 ? bright.wide : 0.0 }, { dice.next(), dice.next() }, dice.next(), weight);
        if (i == 1) d.weight = weight;
        if (far < d.far) { d.far = far; d.by = FOG | (i - 1); }
    }
    return d;
}

// What all smokes leave of light that goes this way.
public float left_by(Air* air, float3 from, float3 way, float far, uint more)
{
    Dice dice = { more };
    float light = 1.0;
    for (uint i = 0; i < air.fogs_many; i++) { worked++; light *= exp(-air.fogs[i].much(from, way, far)); }
    for (uint n = 0; n < air.nodes_many && light > 0.0;)
    {
        worked++;
        Node* node = air.nodes + n;
        float2 part = part_in(node.low, node.high, from, way, 0.0, far);
        bool outside = !(part.x < part.y);
        n = !outside && node.thing == NONE ? n + 1 : node.past;
        if (outside || node.thing == NONE) continue;
        float much = ALL_GONE;
        through(air.all + node.thing, from, way, part.x, part.y, much, false, light, dice);
    }
    return light;
}

// How likely light that was scattered goes on with this cosine to where it went, for each unit of angle (Henyey and Greenstein, 1941).
public float scattered(float leans, float along)
{
    float d = 1.0 + leans * leans - 2.0 * leans * along;
    return (1.0 - leans * leans) / (4.0 * PI * d * sqrt(d));
}
