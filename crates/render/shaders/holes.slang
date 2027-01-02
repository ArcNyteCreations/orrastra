// SPDX-License-Identifier: GPL-3.0-or-later
// What a formula cuts out of a surface, where that is known without it: src/holes.rs makes the map.
module holes;
import shapes;
import records;

static const uint SIDE = 1024;               // cells on each side of a map
// What a place is. Where it is UNSURE the formula has to say it.
public static const uint UNSURE = 0, OPEN = 1, CLOSED = 2;

// `corners`: where the numbers of the triangle's corners begin, `many` columns each. `part`: how much each corner counts.
public uint hole_at(Material* m, float* corners, uint many, float3 part)
{
    if (m.holes == nullptr || corners == nullptr) return UNSURE;
    uint which = m.holes[0], column = which & 255;
    // from a triangle that is hardly one, or a form that doesn't have the column
    if (column >= many || !(all(part >= 0.0) && all(part <= 1.0))) return UNSURE;
    uint2 k = uint2((which >> 8) & 15, which >> 12);
    float2 at = 0.0;
    for (uint i = 0; i < 3; i++)
    {
        float* one = corners + 3 * (i * many + column);
        at += part[i] * float2(one[k.x], k.y < 3 ? one[k.y] : 0.0);
    }
    at *= float(SIDE);
    if (!(all(at >= 0.0) && all(at < float(SIDE)))) return UNSURE;
    uint2 cell = uint2(at);
    return (m.holes[1 + (cell.y * SIDE + cell.x) / 16] >> (2 * (cell.x % 16))) & 3;
}
