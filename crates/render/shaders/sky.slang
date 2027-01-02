// SPDX-License-Identifier: GPL-3.0-or-later
// A picture of the light from everywhere, and the choice of a way to where it is bright. crates/geometry/src/light_picture.rs makes it.
module sky;
import cost;
import records;

public struct LightPicture
{
    uint* dots;                  // row after row from the bottom: three numbers of 9 bits over an exponent of 5
    float* chances;              // how likely a way goes below each row of cells, then the same along each row
    uint2 size, cells;
    uint fine;                   // its rows lie closer together near the level
    uint spare;
};

static const float ROUND = 2.0 * PI;

float height_of(float v, bool fine)
{
    float l = 2.0 * v - 1.0;
    return 0.5 * PI * (fine ? l * abs(l) : l);
}

// Where on the picture a way is, from 0 to 1.
float2 place_of(LightPicture* p, float3 way)
{
    float l = atan2(way.z, length(way.xy)) * (2.0 / PI);
    if (p.fine != 0) l = (l < 0.0 ? -1.0 : 1.0) * sqrt(abs(l));
    return saturate(float2(0.5 - atan2(way.y, way.x) / ROUND, 0.5 + 0.5 * l));
}

// Three numbers of 9 bits over an exponent of 5.
public float3 light_in(uint d) { return float3(d & 511, (d >> 9) & 511, (d >> 18) & 511) * asfloat(((d >> 27) + 103) << 23); }

float3 dot_of(LightPicture* p, int x, int y)
{
    int2 size = int2(p.size);
    uint at = uint(clamp(y, 0, size.y - 1)) * p.size.x + uint(x < 0 ? x + size.x : x >= size.x ? x - size.x : x);
    return light_in(p.dots[at]);
}

// Of 1 for its unit.
public float3 shines_from(LightPicture* p, float3 way)
{
    float2 at = place_of(p, way) * float2(p.size) - 0.5, low = floor(at), t = at - low;
    int2 i = int2(low);
    return lerp(lerp(dot_of(p, i.x, i.y), dot_of(p, i.x + 1, i.y), t.x), lerp(dot_of(p, i.x, i.y + 1), dot_of(p, i.x + 1, i.y + 1), t.x), t.y);
}

// The same of a flat picture, by a place on it from 0 to 1.
public float3 on_picture(LightPicture* p, float2 on, bool repeats)
{
    int2 size = int2(p.size);
    float2 at = on * float2(size) - 0.5, low = floor(at), t = at - low;
    int2 a = int2(low), b = a + 1;
    if (repeats) { a = (a + size) % size; b = b % size; }
    else { a = clamp(a, 0, size - 1); b = clamp(b, 0, size - 1); }
    return lerp(lerp(dot_of(p, a.x, a.y), dot_of(p, b.x, a.y), t.x), lerp(dot_of(p, a.x, b.y), dot_of(p, b.x, b.y), t.x), t.y);
}

// How likely this way is chosen, for each unit of angle, given its cell.
float chance_in(LightPicture* p, uint2 cell, out float2 heights)
{
    heights = { sin(height_of(float(cell.y) / float(p.cells.y), p.fine != 0)), sin(height_of(float(cell.y + 1) / float(p.cells.y), p.fine != 0)) };
    float* row = p.chances + p.cells.y + 1 + cell.y * (p.cells.x + 1);
    float all_ = (p.chances[cell.y + 1] - p.chances[cell.y]) * (row[cell.x + 1] - row[cell.x]);
    return all_ * float(p.cells.x) / (ROUND * max(heights.y - heights.x, 1.0e-12));
}

public float chance_of_way(LightPicture* p, float3 way)
{
    float2 heights;
    return chance_in(p, min(uint2(place_of(p, way) * float2(p.cells)), p.cells - 1), heights);
}

// In which part `u` lies, and how far along it. `sums` has one more than there are parts, and goes from 0 to 1.
uint part_of(float* sums, uint many, inout float u)
{
    uint low = 0, high = many;
    while (high - low > 1)
    {
        worked++;
        uint mid = (low + high) / 2;
        if (sums[mid] <= u) low = mid;
        else high = mid;
    }
    float from = sums[low];
    u = saturate((u - from) / max(sums[low + 1] - from, 1.0e-20));
    return low;
}

public float3 choose_way(LightPicture* p, float2 u, out float chance)
{
    uint y = part_of(p.chances, p.cells.y, u.y);
    uint x = part_of(p.chances + p.cells.y + 1 + y * (p.cells.x + 1), p.cells.x, u.x);
    float2 heights;
    chance = chance_in(p, { x, y }, heights);
    float up = lerp(heights.x, heights.y, u.y), level = sqrt(max(1.0 - up * up, 0.0)), turn = (0.5 - (float(x) + u.x) / float(p.cells.x)) * ROUND;
    return { level * cos(turn), level * sin(turn), up };
}
