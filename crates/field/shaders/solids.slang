// SPDX-License-Identifier: GPL-3.0-or-later
// How far a place is from simple outlines, and what stands where two surfaces meet: the same as in src/solid.rs and src/outline.rs.
module solids;

public static const float ROOT = 0.70710678;
static const float LIFTED = 1.0e30;

public float both(float a, float b, float r, bool flat_)
{
    if (flat_) return max(max(a, b), (a + b + r) * ROOT);
    return min(max(a, b), -r) + length(max(float2(a, b) + r, 0.0));
}

// `turn` is the cosine of half a side's angle, worked out on the processor: a card's own sine and arc tangent are off by
// enough to see.
public float regular(float2 p, uint n, float r, float turn, float round_)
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

// The same for a side that is part of a circle: `bend` is the tangent of a quarter of its angle, above 0 where it bulges out on the
// right of its way. `between` is whether p lies between it and the straight line from end to end.
float round_side(float2 p, float2 e, float bend, out bool right, out bool between)
{
    // a place on the line counts as a little higher, for all sides alike
    float a = p.x * e.y, b = p.y * e.x;
    right = a < b || (a == b && (e.x > 0.0 || (e.x == 0.0 && e.y < 0.0)));
    float long_ = max(length(e), 1.0e-12), half_ = 0.5 * long_, t = abs(bend);
    float x = abs(dot(p, e) / long_ - half_), y = (b - a) / long_;
    if (bend < 0.0) y = -y;
    // the cosine of half its angle, and one over its radius
    float more = 1.0 + t * t, cos_ = (1.0 - t * t) / more, by = 2.0 * t / (half_ * more), up = y * by + cos_;
    float off = (by * (x * x + y * y - half_ * half_) + 2.0 * y * cos_) / (length(float2(by * x, up)) + 1.0);
    between = (bend > 0.0) == right && off < 0.0;
    return x * cos_ <= up * half_ ? off * off : (x - half_) * (x - half_) + y * y;
}

// The same as below from only the sides that matter near p (src/grid.rs). `grid` is where that begins.
public float drawn_near(float2 p, float4* grid)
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
        bool inside = cell.z < 0.0, bent = cell.w > 0.0;
        float near = 1.0e30;
        float4* sides = grid + uint(cell.x);
        uint many = uint(cell.y);
        for (uint i = 0; i < many; i++)
        {
            float2 to = sides[i].xy, from = sides[i].zw, e = from - to;
            float bend = bent ? sides[many + i / 4][i % 4] : 0.0;
            bool here = left(on - to, e);
            if (bend == 0.0) near = min(near, side(on - to, e));
            else
            {
                bool between;
                near = min(near, round_side(on - to, e, bend, here, between));
                if (between) inside = !inside;
            }
            bool turn = left(float2(middle.x, on.y) - to, e);
            if ((to.y > on.y) != (from.y > on.y) && here != turn) inside = !inside;
            if ((to.x > middle.x) != (from.x > middle.x) && left(middle - to, e) != turn) inside = !inside;
        }
        v = inside ? -sqrt(near) : sqrt(near);
    }
    // outside the grid: at least as far as this, for the grid holds all of the outline
    float out_ = length(p - on);
    return out_ > 0.0 ? length(float2(out_, max(v, 0.0))) : v;
}

// A closed line through these points, or more than one. The last number of a point is how the side from there on is bent. From LIFTED on
// none begins there.
public float drawn(float2 p, float4* points, uint many)
{
    float near = 1.0e30;
    bool inside = false;
    float3 from = points[many - 1].xyw;
    for (uint i = 0; i < many; i++)
    {
        float3 to = points[i].xyw;
        float2 e = from.xy - to.xy, w = p - to.xy;
        float bend = from.z;
        bool is_in = (to.y > p.y) != (from.y > p.y);
        from = to;
        if (bend >= LIFTED) continue;
        bool right, between = false;
        if (bend == 0.0)
        {
            near = min(near, side(w, e));
            right = left(w, e);
        }
        else near = min(near, round_side(w, e, bend, right, between));
        // whether a line straight along x crosses this side
        if ((is_in && right == (e.y > 0.0)) != between) inside = !inside;
    }
    return inside ? -sqrt(near) : sqrt(near);
}

// How far something is from the corner of two edges, from how far it is past each.
public float corner(float x, float y) { return length(max(float2(x, y), 0.0)) + min(max(x, y), 0.0); }

public float wrap(float x, float by) { return x - by * floor(x / by); }

// A card's own sine may be off by 1 in 2000, and its arc tangent by 1 in 4000: a bent beam would miss its end. These are as exact as the
// numbers they are given. `t` is in whole turns. x: the sine, y: the cosine.
public float2 turned(float t)
{
    t -= round(t);
    float quarter = round(4.0 * t), x = (t - 0.25 * quarter) * 6.28318530718, z = x * x;
    float s = x + x * z * (-1.6666654611e-1 + z * (8.3321608736e-3 - z * 1.9515295891e-4));
    float c = 1.0 - 0.5 * z + z * z * (4.166664568298827e-2 + z * (-1.388731625493765e-3 + z * 2.443315711809948e-5));
    int q = int(quarter) & 3;
    return q == 0 ? float2(s, c) : q == 1 ? float2(c, -s) : q == 2 ? float2(-s, -c) : float2(-c, s);
}

// The angle of a place, in radians.
public float angle(float y, float x)
{
    float a = abs(x), b = abs(y), most = max(a, b);
    if (most == 0.0) return 0.0;
    float t = min(a, b) / most;
    // on from an eighth of a turn, where the row of powers below is short
    bool far = t > 0.4142135623730950;
    if (far) t = (t - 1.0) / (t + 1.0);
    float z = t * t;
    float v = (((8.05374449538e-2 * z - 1.38776856032e-1) * z + 1.99777106478e-1) * z - 3.33329491539e-1) * z * t + t;
    if (far) v += 0.785398163397448;
    if (b > a) v = 1.570796326794897 - v;
    if (x < 0.0) v = 3.141592653589793 - v;
    return y < 0.0 ? -v : v;
}
