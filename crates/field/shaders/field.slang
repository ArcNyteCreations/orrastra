// SPDX-License-Identifier: GPL-3.0-or-later
// A recipe on the graphics card: its value at a point, and where a ray meets it. The same rules as src/lib.rs and
// src/solid.rs, which say what the names mean; tests/card.rs holds the two together.
module field;

public struct Step
{
    float3 at; uint bits;        // sides in the low 8, then: cut, which edges are flat, and a block
    float3 x; float half_x;
    float3 y; float half_y;
    float3 out; float corner;
    float low, high, low_edge, high_edge;
    float wall, seam, spacing, copies;
}

static const uint CUT = 0x100, FLAT_SEAM = 0x200, FLAT_CORNER = 0x400, FLAT_LOW = 0x800, FLAT_HIGH = 0x1000, BLOCK = 0x2000;
static const uint DRAWN = 254, TUBE = 255;    // `sides` for these; half_x and half_y are then the first point and how many
static const uint WORDS = 4;     // Recipe::MOST / 32
static const float FAR = 1.0e6;
static const float ROOT = 0.70710678;
static const float SPILL = 0.2;  // what a cell says holds a little outside it too, up to this share of its side

// The steps that matter in one small cube of space.
public struct Cell
{
    uint steps[WORDS];           // a bit for each; none where the cube holds no surface
    float start;                 // the value before the first of them; with none, how far around its middle there is nothing, below 0 inside
    float grows;                 // how much faster than the distance the value grows here, at most
}

public struct Field
{
    public Step* steps;                        // and behind them the points
    public Cell* cells;
    public float3 low; public float size;      // the corner of the first cell, and the side of each
    public uint3 count; public uint many;      // cells each way, and steps
}

float both(float a, float b, float r, bool flat_)
{
    if (flat_) return max(max(a, b), (a + b + r) * ROOT);
    return min(max(a, b), -r) + length(max(float2(a, b) + r, 0.0));
}

// `turn` is the cosine of half a side's angle, worked out on the processor: a card's own sine and arc tangent are off by
// enough to see.
float regular(float2 p, uint n, float r, float turn, float round_)
{
    float2 half_ = float2(sqrt(1.0 - turn * turn), turn), whole = float2(2.0 * half_.x * half_.y, 1.0 - 2.0 * half_.x * half_.x);
    float deep = r * turn;
    round_ = min(round_, deep * 0.999);
    deep -= round_;
    float side = deep * half_.x / half_.y;
    // turned back side by side until the nearest one lies between straight up and the first corner
    p.x = abs(p.x);
    for (uint i = 0; i < n / 2 && p.x * whole.y > p.y * whole.x; i++)
        p = float2(p.x * whole.y - p.y * whole.x, p.x * whole.x + p.y * whole.y);
    float ahead = dot(p, half_) - deep, across = abs(p.x * half_.y - p.y * half_.x) - side;
    return (across <= 0.0 ? ahead : length(float2(ahead, across))) - round_;
}

// From a point to a side of an outline, squared. `e` and `p` are from the side's end.
float side(float2 p, float2 e)
{
    float2 off = p - e * saturate(dot(p, e) / max(dot(e, e), 1.0e-12));
    return dot(off, off);
}

bool left(float2 p, float2 e) { return p.x * e.y < p.y * e.x; }

// The same as below from only the sides that matter near p (src/grid.rs). `grid` is where that begins.
float drawn_near(float2 p, float4* grid)
{
    float2 low = grid.xy, size = grid.zw;
    float n = grid[1].x;
    float2 on = clamp(p, low, low + size * n);
    float2 at = clamp(floor((on - low) / size), 0.0, n - 1.0);
    float4 cell = grid[2 + uint(at.y * n + at.x)];
    float v = cell.w;
    if (cell.y > 0.0)
    {
        // Which side of the line p is on: the same as the cell's middle, changed by every side crossed on the way there, first
        // along x and then along y.
        float2 middle = low + (at + 0.5) * size;
        bool inside = cell.z < 0.0;
        float near = 1.0e30;
        float4* sides = grid + uint(cell.x);
        for (uint i = 0; i < uint(cell.y); i++)
        {
            float2 to = sides[i].xy, from = sides[i].zw, e = from - to;
            near = min(near, side(on - to, e));
            bool turn = left(float2(middle.x, on.y) - to, e);
            if ((to.y > on.y) != (from.y > on.y) && left(on - to, e) != turn) inside = !inside;
            if ((to.x > middle.x) != (from.x > middle.x) && left(middle - to, e) != turn) inside = !inside;
        }
        v = inside ? -sqrt(near) : sqrt(near);
    }
    // outside the grid: at least as far as this, for the grid holds all of the outline
    float out_ = length(p - on);
    return out_ > 0.0 ? length(float2(out_, max(v, 0.0))) : v;
}

// A closed line through these points.
float drawn(float2 p, float4* points, uint many)
{
    float near = 1.0e30;
    bool inside = false;
    float2 from = points[many - 1].xy;
    for (uint i = 0; i < many; i++)
    {
        float2 to = points[i].xy, e = from - to, w = p - to;
        near = min(near, side(w, e));
        // whether a line straight along x crosses this side
        if ((to.y > p.y) != (from.y > p.y) && left(w, e) == (e.y > 0.0)) inside = !inside;
        from = to;
    }
    return inside ? -sqrt(near) : sqrt(near);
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

float solid(Field f, Step* s, float3 p)
{
    float3 d = p - s.at;
    float3 l = float3(dot(d, s.x), dot(d, s.y), dot(d, s.out));
    uint sides = s.bits & 0xFF;
    float4* points = (float4*)(f.steps + f.many) + (sides >= DRAWN ? uint(s.half_x) : 0);
    float v;
    if (sides == TUBE) v = tube(l, points, uint(s.half_y));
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
        else if (points[0].z > 0.0) v = drawn_near(l.xy, (float4*)f.steps + uint(points[0].z));
        else v = drawn(l.xy, points, uint(s.half_y));
        if (s.wall > 0.0) v = abs(v) - 0.5 * s.wall;
        v = both(v, s.low - l.z, s.low_edge, (s.bits & FLAT_LOW) != 0);
        v = both(v, l.z - s.high, s.high_edge, (s.bits & FLAT_HIGH) != 0);
    }
    return v;
}

// x: the value. A seam can make it grow faster than the distance, more so where many seams meet.
// y: how far around there is surely nothing, a little too small at seams. Rays go by it.
float2 join(Step* s, float2 v, float c)
{
    bool cut = (s.bits & CUT) != 0, flat_ = (s.bits & FLAT_SEAM) != 0;
    float r = s.seam;
    if (cut) return float2(r > 0.0 ? both(v.x, -c, r, flat_) : max(v.x, -c), max(v.y, -c));
    // The foot of what is added lies within r of both surfaces, and at most r / 2 out of the nearer one.
    return float2(r > 0.0 ? -both(-v.x, -c, r, flat_) : min(v.x, c), min(min(v.y, c), max(min(v.y, c) - 0.5 * r, max(v.y, c) - r)));
}

// A solid's value grows as fast as the distance. Where two surfaces run side by side a seam adds the two up: a round one
// to the root of the sum of squares, so k of them to root (k + 1); a flat one to 1 / root 2 of the sum, at most 2.42.
float grown(Step* s, float v)
{
    if (s.seam <= 0.0) return v;
    return (s.bits & FLAT_SEAM) != 0 ? max(v, (v + 1.0) * ROOT) : sqrt(v * v + 1.0);
}

// What the program that counts reads; the others never do, so there the compiler drops them.
public static uint looks = 0, solids = 0;

// The value at p from the steps kept in a cell, and the step that made the nearest spot.
float2 value(Field f, Cell* cell, float3 p, out uint owner)
{
    looks++;
    float2 v = cell.start;
    owner = 0;
    for (uint w = 0; w < WORDS; w++)
        for (uint left = cell.steps[w]; left != 0; left &= left - 1)
        {
            solids++;
            uint i = w * 32 + firstbitlow(left);
            float2 now = join(f.steps + i, v, solid(f, f.steps + i, p));
            if (now.x != v.x) owner = i;
            v = now;
        }
    return v;
}

// Notes which steps matter in cell `at`. Over a cube a step's distance stays within the cube's half diagonal (and what it
// spills) of the distance at its middle, so each step has a least and a most there, and whatever can't reach the surface is left out.
public void sort_cell(Field f, uint3 at)
{
    Cell* cell = f.cells + (at.z * f.count.y + at.y) * f.count.x + at.x;
    float3 middle = f.low + (float3(at) + 0.5) * f.size;
    float reach = (0.8660255 + SPILL) * f.size + 1.0e-3;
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
        float c = solid(f, s, middle);
        clear = join(s, clear, c);
        if (c - reach > deep) continue;             // too far away to do anything here
        bool all = c + reach < -deep;               // the cube lies well inside this solid: only this step counts
        if (all || (cut ? most < -deep : least > deep))
        {
            start = least = most = cut == all ? FAR : -FAR;
            grows = 1.0;
            for (uint w = 0; w < WORDS; w++) steps[w] = 0;
            if (all) continue;
        }
        least = join(s, least, cut ? c + reach : c - reach).x;
        most = join(s, most, cut ? c - reach : c + reach).x;
        steps[i / 32] |= 1u << (i % 32);
        grows = grown(s, grows);
    }
    bool none = least > 0.0 || most < 0.0;
    for (uint w = 0; w < WORDS; w++) cell.steps[w] = none ? 0 : steps[w];
    cell.start = !none ? start : most < 0.0 ? min(clear.y, -1.0e-3) : max(clear.y, 0.0);
    cell.grows = grows;
}

// Which way the surface faces at p, from four values round it. All four in one go over the steps, so the card can read each once.
// Where they are the same, as on a sheet without thickness, it faces the eye.
float3 slope(Field f, Cell* cell, float3 p, float3 way)
{
    const float H = 0.02;
    float2 k = float2(1.0, -1.0);
    looks += 4;
    float2 a = cell.start, b = a, c = a, d = a;
    for (uint w = 0; w < WORDS; w++)
        for (uint left = cell.steps[w]; left != 0; left &= left - 1)
        {
            solids += 4;
            Step* s = f.steps + w * 32 + firstbitlow(left);
            a = join(s, a, solid(f, s, p + k.xyy * H));
            b = join(s, b, solid(f, s, p + k.yyx * H));
            c = join(s, c, solid(f, s, p + k.yxy * H));
            d = join(s, d, solid(f, s, p + k.xxx * H));
        }
    float3 up = k.xyy * a.x + k.yyx * b.x + k.yxy * c.x + k.xxx * d.x;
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
public bool march(Field f, float3 from, float3 way, float most, float cone, int tries, out Hit hit)
{
    return march_on(f, from, way, 0.0, most, cone, tries, hit);
}

// How far a bundle of rays round this one surely meets nothing. It gets `wide` wider to each side per millimeter of way.
public float clear_way(Field f, float3 from, float3 way, float wide)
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
        if (!holds_surface(cell))
        {
            far = max(end, far + (cell.start - length(p - corner - 0.5 * f.size) - wide * far) / (1.0 + wide));
            continue;
        }
        uint owner;
        float2 now = value(f, cell, p, owner);
        float on = (max(now.y, now.x / cell.grows) - wide * far) / (1.0 + wide);
        if (on < 0.5 * wide * far) return far;
        far = min(far + on, end);
    }
    return min(far, leave);
}

// The same as march, for a ray that is known to meet nothing up to `begin`.
public bool march_on(Field f, float3 from, float3 way, float begin, float most, float cone, int tries, out Hit hit)
{
    hit = {};
    Marched m = march_some<false>(f, from, way, begin, most, 0.0, cone, uint(tries), 0xffffffff);
    if (m.how != MET) return false;
    hit.far = m.far;
    hit.step = m.step;
    hit.normal = facing(f, from + way * m.far, way);
    return true;
}

// Which way the surface faces at a place on it.
public float3 facing(Field f, float3 p, float3 way) { return slope(f, cell_at(f, p), p, way); }

Cell* cell_at(Field f, float3 p)
{
    int3 at = clamp(int3(floor((p - f.low) / f.size)), int3(0), int3(f.count) - 1);
    return f.cells + (at.z * f.count.y + at.y) * f.count.x + at.x;
}

// Whether the surface is as near as the value says. Inside of a cut it may not be: where the cutter ends in the open, the value is how far
// that end is, and holes seen from far away would close. Down the slope a real surface comes nearer with every step.
bool is_there(Field f, Cell* cell, float3 p, float v, float3 way)
{
    for (int i = 0; i < 4 && v > 1.0e-3; i++)
    {
        p -= slope(f, cell, p, way) * v;
        cell = cell_at(f, p);
        uint owner;
        float next = value(f, cell, p, owner).x;
        if (next > 0.5 * v) return false;
        v = next;
    }
    return true;
}

public static const uint PASSED = 0, MET = 1, PAUSED = 2;

// How a march went. PASSED: there is nothing. MET: the surface is at `far`. PAUSED: it used up what it was allowed, there is nothing up
// to `far`, and it can go on from there.
public struct Marched { public uint how; public float far; public uint step; };

// Follows a ray like march, for a while: `looks` looks at most, and no new one once it worked out so many `solids`. The ray is `wide`
// wide where it starts, and gets `cone` wider with each millimeter. Each look brings it on by a least length, so a march that goes on
// often enough always ends. `SURE`: it looks twice whether the surface is there, and for thin walls. The 3D view goes without that until the picture engine draws
// it: its program would be half as large again.
public Marched march_some<let SURE : bool>(Field f, float3 from, float3 way, float begin, float most, float wide, float cone, uint looks_most, uint solids_most)
{
    way = select(abs(way) < 1.0e-9, float3(1.0e-9), way);
    uint before = solids;
    float3 over = 1.0 / way, high = f.low + f.size * float3(f.count);
    float3 a = (f.low - from) * over, b = (high - from) * over, n = min(a, b), x = max(a, b);
    float far = max(begin, max(n.x, max(n.y, n.z))), leave = min(most, min(x.x, min(x.y, x.z)));
    far += 1.0e-3;
    uint i = 0;
    while (i < looks_most && solids - before < solids_most && far < leave)
    {
        float3 p = from + way * far;
        int3 at = clamp(int3(floor((p - f.low) / f.size)), int3(0), int3(f.count) - 1);
        Cell* cell = f.cells + (at.z * f.count.y + at.y) * f.count.x + at.x;
        float3 corner = f.low + f.size * float3(at), to = (select(way > 0.0, corner + f.size, corner) - from) * over;
        float end = max(min(to.x, min(to.y, to.z)), far) + 1.0e-3;
        if (!holds_surface(cell))
        {
            far = max(end, far + cell.start - length(p - corner - 0.5 * f.size));
            i++;
            looks++;
            continue;
        }
        // Steps reach farther than is surely free, and go back when two of them don't touch: many fewer looks along a
        // wall. What a cell says holds only inside it, so no step leaves it.
        float reach = 1.5, last = 0.0, step = 0.0, old = 0.0;
        for (; i < looks_most && solids - before < solids_most; i++)
        {
            uint owner;
            float2 now = value(f, cell, from + way * far, owner);
            float v = now.x, free = max(now.y, v / cell.grows), close = max(5.0e-4, 0.1 * (wide + cone * far));
            if (reach > 1.0 && last + max(free, 0.0) < step)
            {
                far += last - step;
                step = last;
                reach = 1.0;
                continue;
            }
            // coming in steeply, the last half pixel is nearly a straight line: no need to creep along it
            if (v < close || (v < 5.0 * close && old - v > 0.3 * step))
            {
                for (int k = 0; k < 3 && abs(v) > close && old > v; k++)
                {
                    float on = clamp(v * step / (old - v), -step, 5.0 * close);
                    uint other;
                    float next = value(f, cell, from + way * (far + on), other).x;
                    if (abs(next) >= abs(v)) break;
                    // free here and free there, but not all the way between: that may be a thin wall, seen from far away
                    if (SURE && next > 0.0 && on > (max(v, 0.0) + next) / cell.grows) break;
                    far += on;
                    step += on;
                    owner = other;
                    v = next;
                }
                if (!SURE || (v <= close && is_there(f, cell, from + way * far, v, way))) return { far < leave ? MET : PASSED, far, owner };
                // on along it as before
                free = max(v / cell.grows, 1.0e-3);
            }
            old = v;
            last = free;
            if (far + free >= end) { far = end; step = last = 0.0; break; }
            step = far + free * reach < end ? free * reach : free;
            far += step;
        }
        // the last step may have reached farther than was free, and nobody looked there yet
        if (step > last) far += last - step;
    }
    return { far < leave ? PAUSED : PASSED, far, 0 };
}

public float behind(float most, float wide, float cone) { return most + 0.01 + 0.1 * (wide + cone * most); }

bool holds_surface(Cell* cell) { return any(uint4(cell.steps[0], cell.steps[1], cell.steps[2], cell.steps[3]) != 0); }

// How deep a place lies inside: not more than 0 outside, and endlessly deep where no surface is near.
public float depth_at(Field f, float3 p)
{
    Cell* cell = cell_at(f, p);
    uint owner;
    return holds_surface(cell) ? -value(f, cell, p, owner).x : cell.start < 0.0 ? FAR : 0.0;
}

// The same as march_some for a ray that starts inside: to where it comes out. Between two solids that touch, the value says that a surface
// is there, but there is no way out, so this only ends where it is outside. That may be a little behind `most`, the end of what holds it all.
// No solid reaches the edge of its cells (`Recipe::cells`), so nothing is asked outside them.
public Marched march_out(Field f, float3 from, float3 way, float most, float wide, float cone, uint looks_most, uint solids_most)
{
    way = select(abs(way) < 1.0e-9, float3(1.0e-9), way);
    uint before = solids, owner = 0;
    float3 over = 1.0 / way;
    float far = 0.0;
    most = behind(most, wide, cone);
    for (uint i = 0; i < looks_most && solids - before < solids_most && far < most; i++)
    {
        float3 p = from + way * far;
        int3 at = clamp(int3(floor((p - f.low) / f.size)), int3(0), int3(f.count) - 1);
        Cell* cell = f.cells + (at.z * f.count.y + at.y) * f.count.x + at.x;
        // what a cell says holds only inside it
        float3 corner = f.low + f.size * float3(at), to = (select(way > 0.0, corner + f.size, corner) - from) * over;
        float end = max(min(to.x, min(to.y, to.z)), far) + 1.0e-3;
        if (!holds_surface(cell))
        {
            if (cell.start >= 0.0) return { MET, far, owner };
            looks++;
            far = end;
            continue;
        }
        float v = value(f, cell, p, owner).x;
        if (v > OUTSIDE) return { MET, far, owner };
        far += max(min(-v / cell.grows, end - far), 0.5 * max(5.0e-4, 0.1 * (wide + cone * far)));
    }
    return { far < most ? PAUSED : PASSED, far, owner };
}

// Less than this is as exact as the numbers are.
public static const float OUTSIDE = 1.0e-4;
