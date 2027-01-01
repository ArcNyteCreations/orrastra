// SPDX-License-Identifier: GPL-3.0-or-later
// A recipe on the graphics card: its value at a point, and where a ray meets it. The same rules as src/lib.rs and
// src/solid.rs, which say what the names mean; tests/card.rs holds the two together.
module field;
import solids;
import bevel;

public struct Step
{
    float3 at; uint bits;        // sides in the low 8, then: cut, which edges are flat, a block, and inside out
    float3 x; float half_x;
    float3 y; float half_y;
    float3 out; float corner;
    float low, high, low_edge, high_edge;
    float wall, seam, spacing, copies;
}

static const uint CUT = 0x100, FLAT_SEAM = 0x200, FLAT_CORNER = 0x400, FLAT_LOW = 0x800, FLAT_HIGH = 0x1000, BLOCK = 0x2000, INSIDE_OUT = 0x4000;
static const uint BEVEL = 253, DRAWN = 254, TUBE = 255;    // `sides` for these; half_x and half_y are then the first point and how many
static const uint WORDS = 4;     // Recipe::MOST / 32
static const float FAR = 1.0e6;
static const float SPILL = 0.2;  // what a cell says holds a little outside it too, up to this share of its side

// The steps that matter in one small cube of space.
public struct Cell
{
    uint steps[WORDS];           // a bit for each; none where the cube holds no surface
    float start;                 // the value before the first of them; with none, how far around its middle there is nothing
    float grows;                 // how much faster than the distance the value grows here, at most
}

public struct Field
{
    public Step* steps;                        // and behind them the points
    public Cell* cells;
    public float3 low; public float size;      // the corner of the first cell, and the side of each
    public uint3 count; public uint many;      // cells each way, and steps
}

// Round, through these points; the last number of each is the radius there.
float tube(float3 p, float4* points, uint many)
{
    float near = 1.0e30;
    for (uint i = 0; i + 1 < many; i++)
    {
        float4 a = points[i], e = points[i + 1] - a;
        float3 w = p - a.xyz;
        float long_ = max(dot(e.xyz, e.xyz), 1.0e-12), on = saturate(dot(w, e.xyz) / long_);
        // where it gets wider the value would grow faster than the distance
        near = min(near, (length(w - e.xyz * on) - a.w - e.w * on) / sqrt(1.0 + e.w * e.w / long_));
    }
    return near;
}

// Everything here is made twice, for recipes with a BEVEL among their steps and for those without: only its being there in the program
// makes each look slower, by a quarter on a quick card.
float solid_as_drawn<let BEVELS: int>(Field f, Step* s, float3 p, float deep = FAR)
{
    float3 d = p - s.at;
    float3 l = float3(dot(d, s.x), dot(d, s.y), dot(d, s.out));
    uint sides = s.bits & 0xFF;
    float4* points = (float4*)(f.steps + f.many) + (sides >= (BEVELS != 0 ? BEVEL : DRAWN) ? uint(s.half_x) : 0);
    float v;
    if (sides == TUBE) v = tube(l, points, uint(s.half_y));
    else if (BEVELS != 0 && sides == BEVEL) v = bevel(points + 2, l, deep);   // the first two are the box around it
    else
    {
        if (s.copies > 1.0) l.x -= s.spacing * clamp(round(l.x / s.spacing), 0.0, s.copies - 1.0);
        if ((s.bits & BLOCK) != 0)
        {
            // every edge bevelled alike: the ends meet the sides as they were before their corners were cut
            float2 sides_ = abs(l.xy) - float2(s.half_x, s.half_y);
            float uncut = max(sides_.x, sides_.y);
            v = both(sides_.x, sides_.y, s.corner, (s.bits & FLAT_CORNER) != 0);
            v = max(v, both(uncut, s.low - l.z, s.low_edge, (s.bits & FLAT_LOW) != 0));
            return max(v, both(uncut, l.z - s.high, s.high_edge, (s.bits & FLAT_HIGH) != 0));
        }
        if (sides == 0) v = both(abs(l.x) - s.half_x, abs(l.y) - s.half_y, s.corner, (s.bits & FLAT_CORNER) != 0);
        else if (sides == 1) v = length(l.xy) - s.half_x;
        else if (sides != DRAWN) v = regular(l.xy, sides, s.half_x, s.half_y, s.corner);
        else if (points[0].z > 0.0) v = drawn_near(l.xy, (float4*)f.steps + uint(points[0].z)) - s.corner;
        else v = drawn(l.xy, points, uint(s.half_y)) - s.corner;
        if (s.wall > 0.0) v = max(v, -v - s.wall);
        v = both(v, s.low - l.z, s.low_edge, (s.bits & FLAT_LOW) != 0);
        v = both(v, l.z - s.high, s.high_edge, (s.bits & FLAT_HIGH) != 0);
    }
    return v;
}

// To keep only what lies in a solid is to cut all that lies around it.
float solid<let BEVELS: int>(Field f, Step* s, float3 p, float deep = FAR)
{
    float v = solid_as_drawn<BEVELS>(f, s, p, deep);
    return (s.bits & INSIDE_OUT) != 0 ? -v : v;
}

// How fast the value of a solid grows with the distance, at most.
float steep_of<let BEVELS: int>(Field f, Step* s)
{
    return BEVELS != 0 && (s.bits & 0xFF) == BEVEL ? ((float4*)(f.steps + f.many))[uint(s.half_x)].w : 1.0;
}

// x: the value. A seam can make it grow faster than the distance, more so where many seams meet.
// y: how far around there is surely nothing, a little too small at seams. Rays go by it.
float2 join(Step* s, float2 v, float c, float steep)
{
    float near = c / steep;
    bool cut = (s.bits & CUT) != 0, flat_ = (s.bits & FLAT_SEAM) != 0;
    float r = s.seam;
    if (cut) return float2(r > 0.0 ? both(v.x, -c, r, flat_) : max(v.x, -c), max(v.y, -near));
    // The foot of what is added lies within r of both surfaces, and at most r / 2 out of the nearer one.
    return float2(r > 0.0 ? -both(-v.x, -c, r, flat_) : min(v.x, c), min(min(v.y, near), max(min(v.y, near) - 0.5 * r, max(v.y, near) - r)));
}

// A solid's value grows as fast as the distance, that of a bevel up to `steep` times as fast. Where two surfaces run side by side a seam
// adds the two up: a round one to the root of the sum of squares, so k of them to root (k + 1); a flat one to 1 / root 2 of the sum, at
// most 2.42.
float grown(Step* s, float v, float steep)
{
    v = max(v, steep);
    if (s.seam <= 0.0) return v;
    return (s.bits & FLAT_SEAM) != 0 ? max(v, (v + 1.0) * ROOT) : sqrt(v * v + 1.0);
}

// What the program that counts reads; the others never do, so there the compiler drops them.
public static uint looks = 0, solids = 0;

// The value at p from the steps kept in a cell, and the step that made the nearest spot.
float2 value<let BEVELS: int>(Field f, Cell* cell, float3 p, out uint owner)
{
    looks++;
    float2 v = cell.start;
    owner = 0;
    for (uint w = 0; w < WORDS; w++)
        for (uint left = cell.steps[w]; left != 0; left &= left - 1)
        {
            solids++;
            uint i = w * 32 + firstbitlow(left);
            Step* s = f.steps + i;
            bool cut = (s.bits & CUT) != 0;
            // farther away than this it changes nothing
            float deep = s.seam > 0.0 ? FAR : cut ? -v.x : v.x, c = solid<BEVELS>(f, s, p, deep);
            if (BEVELS != 0 && c >= deep && cut) continue;
            float2 now = join(s, v, c, steep_of<BEVELS>(f, s));
            if (now.x != v.x) owner = i;
            v = now;
        }
    return v;
}

// Notes which steps matter in cell `at`. Over a cube a step's distance stays within the cube's half diagonal (and what it
// spills) of the distance at its middle, so each step has a least and a most there, and whatever can't reach the surface is left out.
public void sort_cell<let BEVELS: int>(Field f, uint3 at)
{
    Cell* cell = f.cells + (at.z * f.count.y + at.y) * f.count.x + at.x;
    float3 middle = f.low + (float3(at) + 0.5) * f.size;
    float around = (0.8660255 + SPILL) * f.size + 1.0e-3;
    // How far from a surface something can still change it, now or through a later seam. Beyond its size a rounded seam
    // does nothing; a flat one still raises values where both surfaces are up to 1 / (2 - sqrt(2)) sizes away.
    float deep = 0.0;
    for (uint i = 0; i < f.many; i++)
        deep = max(deep, f.steps[i].seam * ((f.steps[i].bits & FLAT_SEAM) != 0 ? 1.7072 : 1.0));
    float least = FAR, most = FAR, start = FAR;
    float2 clear = FAR;
    float grows = 1.0;
    uint steps[WORDS];
    for (uint w = 0; w < WORDS; w++) steps[w] = 0;
    for (uint i = 0; i < f.many; i++)
    {
        Step* s = f.steps + i;
        bool cut = (s.bits & CUT) != 0;
        float c = solid<BEVELS>(f, s, middle), steep = steep_of<BEVELS>(f, s), reach = around * steep;
        clear = join(s, clear, c, steep);
        if (c - reach > deep) continue;             // too far away to do anything here
        bool all = c + reach < -deep;               // the cube lies well inside this solid: only this step counts
        if (all || (cut ? most < -deep : least > deep))
        {
            start = least = most = cut == all ? FAR : -FAR;
            grows = 1.0;
            for (uint w = 0; w < WORDS; w++) steps[w] = 0;
            if (all) continue;
        }
        least = join(s, least, cut ? c + reach : c - reach, steep).x;
        most = join(s, most, cut ? c - reach : c + reach, steep).x;
        steps[i / 32] |= 1u << (i % 32);
        grows = grown(s, grows, steep);
    }
    bool none = least > 0.0 || most < 0.0;
    for (uint w = 0; w < WORDS; w++) cell.steps[w] = none ? 0 : steps[w];
    cell.start = none ? clear.y : start;
    cell.grows = grows;
}

// Which way the surface faces at p, from four values round it. All four in one go over the steps, so the card can read each once.
// Where they are the same, as on a sheet without thickness, it faces the eye.
// Where a bevel begins, what it took off is thinner than a ray is wide. Then `close`, how near to the surface p is, has to lie between the four.
// `solid_`: any of them is inside.
float3 slope<let BEVELS: int>(Field f, Cell* cell, float3 p, float3 way, float close, out bool solid_)
{
    const float H = BEVELS != 0 ? max(0.02, 2.0 * close) : 0.02;
    float2 k = float2(1.0, -1.0);
    looks += 4;
    if (BEVELS != 0) to_sides = 2.0 * H;
    float3 to[4] = { k.xyy, k.yyx, k.yxy, k.xxx };
    float2 start = cell.start, four[4] = { start, start, start, start };
    for (uint w = 0; w < WORDS; w++)
        for (uint left = cell.steps[w]; left != 0; left &= left - 1)
        {
            solids += 4;
            Step* s = f.steps + w * 32 + firstbitlow(left);
            if (BEVELS == 0)
                [ForceUnroll] for (uint i = 0; i < 4; i++) four[i] = join(s, four[i], solid<0>(f, s, p + to[i] * H), 1.0);
            else // four times the code of a bevel would be slower than going round
                for (uint i = 0; i < 4; i++) four[i] = join(s, four[i], solid<1>(f, s, p + to[i] * H), 1.0);
        }
    if (BEVELS != 0) to_sides = 0.0;
    solid_ = BEVELS == 0 || min(min(four[0].x, four[1].x), min(four[2].x, four[3].x)) < 0.0;
    float3 up = to[0] * four[0].x + to[1] * four[1].x + to[2] * four[2].x + to[3] * four[3].x;
    return dot(up, up) > 1.0e-8 ? normalize(up) : -way;
}

public struct Hit
{
    public float far;
    public float3 normal;
    public uint step;            // the one that made this spot
}

// Follows a ray from outside to the surface, no farther than `most`. `cone` is how much wider a pixel gets per
// millimeter of way; a hit is exact to a small part of that. After `tries` looks it gives up and calls it a miss: 400 is
// enough for any ray from the eye, and a shadow can do with fewer. `way` has length 1.
public bool march<let BEVELS: int>(Field f, float3 from, float3 way, float most, float cone, int tries, out Hit hit)
{
    return march_on<BEVELS>(f, from, way, 0.0, most, cone, tries, hit);
}

// How far a bundle of rays round this one surely meets nothing. It gets `wide` wider to each side per millimeter of way.
public float clear_way<let BEVELS: int>(Field f, float3 from, float3 way, float wide)
{
    way = select(abs(way) < 1.0e-9, float3(1.0e-9), way);
    float3 over = 1.0 / way, high = f.low + f.size * float3(f.count), middle = 0.5 * (f.low + high);
    float spill = SPILL * f.size, grown = wide * (length(middle - from) + length(high - middle));
    float3 a = (f.low - grown - from) * over, b = (high + grown - from) * over, n = min(a, b), x = max(a, b);
    float far = max(0.0, max(n.x, max(n.y, n.z))), leave = min(x.x, min(x.y, x.z));
    // wider than what a cell knows about, only the way to the box is sure
    leave = max(far, min(leave, spill / wide));
    for (int i = 0; i < 64 && far < leave; i++)
    {
        float3 p = from + way * far;
        int3 at = clamp(int3(floor((p - f.low) / f.size)), int3(0), int3(f.count) - 1);
        Cell* cell = f.cells + (at.z * f.count.y + at.y) * f.count.x + at.x;
        float3 corner = f.low + f.size * float3(at), to = (select(way > 0.0, corner + f.size, corner) - from) * over;
        float end = max(min(to.x, min(to.y, to.z)), far) + 1.0e-3;
        if (all(uint4(cell.steps[0], cell.steps[1], cell.steps[2], cell.steps[3]) == 0))
        {
            far = max(end, far + (cell.start - length(p - corner - 0.5 * f.size) - wide * far) / (1.0 + wide));
            continue;
        }
        uint owner;
        float2 now = value<BEVELS>(f, cell, p, owner);
        float on = (max(now.y, now.x / cell.grows) - wide * far) / (1.0 + wide);
        if (on < 0.5 * wide * far) return far;
        far = min(far + on, end);
    }
    return min(far, leave);
}

// The same as march, for a ray that is known to meet nothing up to `begin`.
public bool march_on<let BEVELS: int>(Field f, float3 from, float3 way, float begin, float most, float cone, int tries, out Hit hit)
{
    hit = {};
    way = select(abs(way) < 1.0e-9, float3(1.0e-9), way);
    float3 over = 1.0 / way, high = f.low + f.size * float3(f.count);
    float3 a = (f.low - from) * over, b = (high - from) * over, n = min(a, b), x = max(a, b);
    float far = max(begin, max(n.x, max(n.y, n.z))), leave = min(most, min(x.x, min(x.y, x.z)));
    far += 1.0e-3;
    for (int i = 0; i < tries && far < leave; i++)
    {
        float3 p = from + way * far;
        int3 at = clamp(int3(floor((p - f.low) / f.size)), int3(0), int3(f.count) - 1);
        Cell* cell = f.cells + (at.z * f.count.y + at.y) * f.count.x + at.x;
        float3 corner = f.low + f.size * float3(at), to = (select(way > 0.0, corner + f.size, corner) - from) * over;
        float end = max(min(to.x, min(to.y, to.z)), far) + 1.0e-3;
        if (all(uint4(cell.steps[0], cell.steps[1], cell.steps[2], cell.steps[3]) == 0))
        {
            far = max(end, far + cell.start - length(p - corner - 0.5 * f.size));
            continue;
        }
        // Steps reach farther than is surely free, and go back when two of them don't touch: many fewer looks along a
        // wall. What a cell says holds only inside it, so no step leaves it.
        float reach = 1.5, last = 0.0, step = 0.0, old = 0.0;
        for (; i < tries; i++)
        {
            uint owner;
            float2 now = value<BEVELS>(f, cell, from + way * far, owner);
            float v = now.x, free = max(now.y, v / cell.grows), close = max(5.0e-4, 0.1 * cone * far);
            if (reach > 1.0 && last + max(free, 0.0) < step)
            {
                far += last - step;
                step = last;
                reach = 1.0;
                continue;
            }
            // coming in steeply, the last half pixel is nearly a straight line: no need to creep along it
            if (v < close || (BEVELS == 0 && v < 5.0 * close && old - v > 0.3 * step))
            {
                for (int k = 0; k < 3 && abs(v) > close && old > v; k++)
                {
                    float on = clamp(v * step / (old - v), -step, 5.0 * close);
                    uint other;
                    float next = value<BEVELS>(f, cell, from + way * (far + on), other).x;
                    if (abs(next) >= abs(v)) break;
                    far += on;
                    step += on;
                    owner = other;
                    v = next;
                }
                hit.far = far;
                hit.step = owner;
                bool solid_;
                hit.normal = slope<BEVELS>(f, cell, from + way * far, way, close, solid_);
                if (solid_) return far < leave;
                // What fills an inside edge ends in nothing on the walls beside it: a sheet that is no surface. On behind it.
                far += 4.0 * close;
                if (far >= end) { far = end; break; }
                last = step = old = 0.0;
                reach = 1.0;
                continue;
            }
            old = v;
            last = free;
            if (far + free >= end) { far = end; break; }
            step = far + free * reach < end ? free * reach : free;
            far += step;
        }
    }
    return false;
}
