// SPDX-License-Identifier: GPL-3.0-or-later
// The kinds of lamp, and how one is asked from a place (src/lights/mod.rs is the other half). The way to it is chosen evenly over what can be
// seen of it from there, or over its area where that is as good: so a lamp that touches what it lights is no brighter than it is.
module lamps;
import records;
import shapes;

// One entry a line, as in src/lights/mod.rs.
static const uint SUN = 0;
static const uint POINT = 1;
static const uint SPOT = 2;
static const uint AREA = 3;
static const uint DISK = 4;

public struct Lamp
{
    public float3 at; public uint kind;      // its middle; for a sun the way to it
    public float3 x; public float half_x;    // half of how wide it is, or its radius; for a sun 1 less the cosine of half the angle it is wide. x: of a spot the way it shines
    public float3 y; public float half_y;
    public float3 light; public float edge;  // how bright its surface is. edge: of a spot, where its cone ends, as 1 less a cosine; of a sheet the slant that its light gets to, as a tangent
    public float soft;                       // how quickly a spot gets bright inside of its cone
    public uint trail;                       // the way to it down the tree
    public uint number;                      // its place in Subject::lamps
    public uint spare;
};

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
public float3 falls_from(Lamp* sun) { return sun.light * (PI * sun.half_x * (2.0 - sun.half_x)); }

public bool in_sun(float3 sun, float wide, float3 to)
{
    float3 beside = to - sun;
    return 0.5 * dot(beside, beside) <= wide;
}

Sent ask_ball(Lamp* l, float3 at, float2 u)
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
        float s2 = r2 / d2, all_ = s2 / (1.0 + sqrt(1.0 - s2)), less = u.x * all_;
        s.to = around(middle / d, u, less);
        s.far = max(d * (1.0 - less) - sqrt(max(r2 - d2 * less * (2.0 - less), 0.0)), 0.0) * BEFORE;
        s.chance = 1.0 / (2.0 * PI * all_);
    }
    if (l.kind == SPOT)
    {
        // off the middle of its cone, also as 1 less a cosine
        float3 beside = -s.to - l.x;
        float in_ = saturate((l.edge - 0.5 * dot(beside, beside)) * l.soft);
        s.light *= in_ * in_ * (3.0 - 2.0 * in_);
    }
    return s;
}

// Evenly over all ways to a rectangle at z = -h, given by its sides (after Urena, Fajardo and King, An Area-Preserving Parametrization for
// Spherical Rectangles, 2013). `all_`: how much of what is around it covers.
float2 on_rectangle(float2 low, float2 high, float h, float2 u, out float all_)
{
    float4 along = float4(low.x, high.y, high.x, low.y) - float4(high.x, low.y, low.x, high.y);
    float4 n = float4(low.y, high.x, high.y, low.x) * along;
    n /= sqrt(h * h * along * along + n * n);
    float4 corner = acos(clamp(-n * n.yzwx, -1.0, 1.0));
    float k = 2.0 * PI - corner.z - corner.w;
    all_ = max(corner.x + corner.y - k, 0.0);
    float a = u.x * all_ + k, f = (cos(a) * n.x - n.z) / sin(a);
    float c = clamp((f > 0.0 ? 1.0 : -1.0) / sqrt(f * f + n.x * n.x), -1.0, 1.0);
    float x = clamp(c * h / sqrt(max(1.0 - c * c, 1.0e-14)), low.x, high.x), d = sqrt(x * x + h * h);
    float from = low.y / sqrt(d * d + low.y * low.y), to = high.y / sqrt(d * d + high.y * high.y);
    float s = lerp(from, to, u.y);
    return { x, s * s < 1.0 - 1.0e-6 ? clamp(s * d / sqrt(1.0 - s * s), low.y, high.y) : high.y };
}

Sent ask_sheet(Lamp* l, float3 at, float2 u)
{
    Sent s = {};
    float3 way = cross(l.y, l.x), from = at - l.at;
    float h = dot(from, way);
    if (!(h > 0.0)) return s;    // behind it, or in its plane
    float2 half_ = { l.half_x, l.half_y }, foot = { dot(from, l.x), dot(from, l.y) };
    // only the part that shines as far aside as this place is
    float reach = l.edge * h;
    float2 low = max(-half_, foot - reach), high = min(half_, foot + reach), wide = high - low;
    if (any(wide <= 0.0)) return s;
    bool round_ = l.kind == DISK, whole = all(low == -half_) && all(high == half_);
    low -= foot;
    high -= foot;
    float2 near = max(max(low, -high), 0.0), p;
    if (wide.x * wide.y < FLAT * (h * h + dot(near, near)))
    {
        float area = wide.x * wide.y;
        if (round_ && whole)
        {
            float r = sqrt(u.x), turn = 2.0 * PI * u.y;
            p = half_ * r * float2(cos(turn), sin(turn)) - foot;
            area *= PI / 4.0;
        }
        else p = low + wide * u;
        float l2 = h * h + dot(p, p);
        s.chance = l2 * sqrt(l2) / (area * h);
    }
    else
    {
        float all_;
        p = on_rectangle(low, high, h, u, all_);
        if (!(all_ > 0.0)) return s;
        s.chance = 1.0 / all_;
    }
    s.far = sqrt(h * h + dot(p, p));
    s.to = (l.x * p.x + l.y * p.y - way * h) / s.far;
    s.far *= BEFORE;
    float2 on = (p + foot) / half_;
    if (round_ && dot(on, on) > 1.0) return s;
    s.light = l.light * max(l.edge - length(p) / h, 0.0);
    return s;
}

public Sent ask_one(Lamp* l, float3 at, float2 u)
{
    switch (l.kind)
    {
        case SUN: return { around(l.at, u, u.x * l.half_x), ENDLESS, l.light, sun_chance(l.half_x) };
        case AREA:
        case DISK: return ask_sheet(l, at, u);
        default: return ask_ball(l, at, u);
    }
}
