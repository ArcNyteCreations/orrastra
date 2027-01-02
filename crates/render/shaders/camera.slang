// SPDX-License-Identifier: GPL-3.0-or-later
// The camera, asked both ways: where the ray of a place on the picture starts, and where on the picture a point is.
// src/camera.rs says the same once more in 64 bits.
module camera;
import paths;
import shapes;

// Kinds, in the order of `Kind` in src/camera.rs.
public static const uint EYE = 0;            // straight lines stay straight, far things are small
public static const uint FLAT = 1;           // without perspective
public static const uint GLOBE = 2;          // all around, as a map of the world
public static const uint CUBE_FACE = 3;      // one of six sides, with even angles
public static const uint MIRROR_BALL = 4;
public static const uint FISHEYE = 5;        // the angle grows evenly with the distance to the middle
public static const uint FISHEYE_LENS = 6;   // a real one: equal areas stay equal
public static const uint FISHEYE_MEASURED = 7;
public static const uint CYLINDER = 8;

public struct View
{
    public float3 at; public uint kind;
    public float3 right; public float high;    // the picture's height over its width, as seen
    public float3 up; public float near;       // rays start there and end at `far`: along the axis, or, for a camera that looks around,
    public float3 back; public float far;      // along the ray
    public float3 round; public float falloff; // how much the lens bends what it shows; 1: corners as dark as a simple lens has them
    public float2 decentre, uneven, aside;     // bends to one side, and more along x or y; how far the picture is moved aside
    public float grows; public uint bends;     // how much wider a pixel gets with each meter
    public float number[8];                    // of its kind
    public float2 iris;                        // half of the opening's width and height. 0: all is sharp
    public float focus; public uint sides;     // where it is sharp, in meters ahead; how many blades the opening has, under 3: it is round
    public float2 lean;                        // how much farther ahead it is sharp for each meter to the right and up
    public float turn, curved;                 // of the blades; 1: they make a circle
    public uint2 whole; public int2 begin;     // the size of the picture, and where in it the part begins that is made
    public View* moments; public uint many;    // where it is while the shutter is open, evenly apart. many: 0 when it stands still
    public uint spare;
};

// The camera at a moment of the shutter.
public View view_at(View* v, float time)
{
    if (v.many == 0) return *v;
    float2 when = between(v.many, time);
    float share = when.y;
    View a = v.moments[uint(when.x)], b = v.moments[uint(when.x) + 1];
    a.at = lerp(a.at, b.at, share);
    a.back = normalize(lerp(a.back, b.back, share));
    a.right = normalize(cross(lerp(a.up, b.up, share), a.back));
    a.up = cross(a.back, a.right);
    a.near = lerp(a.near, b.near, share);
    a.far = lerp(a.far, b.far, share);
    a.round = lerp(a.round, b.round, share);
    a.falloff = lerp(a.falloff, b.falloff, share);
    a.decentre = lerp(a.decentre, b.decentre, share);
    a.uneven = lerp(a.uneven, b.uneven, share);
    a.aside = lerp(a.aside, b.aside, share);
    a.grows = lerp(a.grows, b.grows, share);
    a.iris = lerp(a.iris, b.iris, share);
    a.focus = lerp(a.focus, b.focus, share);
    a.lean = lerp(a.lean, b.lean, share);
    a.turn = lerp(a.turn, b.turn, share);
    a.curved = lerp(a.curved, b.curved, share);
    a.bends |= b.bends;
    for (uint i = 0; i < 8; i++) a.number[i] = lerp(a.number[i], b.number[i], share);
    return a;
}

// How light gets in while the shutter is open.
public struct Shutter
{
    public float* opens;         // by when which part of all light is in, as `OPENS` even parts of it have it. None: it is open alike all the time
    public float frame;          // the moment that the picture is of
    public uint rolling;         // where its lines begin: 1 at the top, 2 at the bottom, 3 left, 4 right. 0: all at once
    public float line;           // and how long each is open, of all the time
    public uint apart;           // 1: paths come at other moments or through other places of the lens than `Given` is of, so they don't write it
};
public static const uint OPENS = 256;

// When the light comes in that a path brings, for a number by chance.
public float time_of(Shutter s, View* v, uint2 pixel, float2 inside, float by)
{
    if (s.opens != nullptr)
    {
        float at = by * float(OPENS);
        uint i = min(uint(at), OPENS - 1);
        by = lerp(s.opens[i], s.opens[i + 1], at - float(i));
    }
    if (s.rolling != 0)
    {
        float2 on = saturate((float2(int2(pixel) + v.begin) + inside) / float2(v.whole));
        float along = s.rolling <= 2 ? on.y : on.x;
        by = ((s.rolling & 1) != 0 ? along : 1.0 - along) * (1.0 - s.line) + by * s.line;
    }
    return float(uint(by * 65535.0)) / 65535.0; // as a path keeps it
}

static const float PI = 3.14159265;

// Places on the frame: x from -1 to 1 over its width, y as long as x.

// Where a lens that bends nothing shows what this one shows here.
float2 bend(View v, float2 p)
{
    if (v.bends == 0) return p;
    float r = dot(p, p);
    float2 o = p * (1.0 + r * (v.round.x + r * (v.round.y + r * v.round.z)));
    o.x += 2.0 * v.decentre.x * p.x * p.y + v.decentre.y * (r + 2.0 * p.x * p.x);
    o.y += v.decentre.x * (r + 2.0 * p.y * p.y) + 2.0 * v.decentre.y * p.x * p.y;
    return o * (1.0 + v.uneven * p * p);
}

// And back, step by step.
float2 bend_back(View v, float2 q)
{
    if (v.bends == 0) return q;
    float2 p = q;
    for (uint i = 0; i < 12; i++)
    {
        static const float E = 1.0 / 256.0;
        float2 off = bend(v, p) - q;
        float2 x = (bend(v, p + float2(E, 0.0)) - bend(v, p - float2(E, 0.0))) / (2.0 * E);
        float2 y = (bend(v, p + float2(0.0, E)) - bend(v, p - float2(0.0, E))) / (2.0 * E);
        float all_ = x.x * y.y - x.y * y.x;
        if (abs(all_) < 1.0e-9) break;
        p -= float2(off.x * y.y - off.y * y.x, x.x * off.y - x.y * off.x) / all_;
    }
    return p;
}

// How far from the middle a fisheye shows this angle from its axis, and back. `n` are the numbers of its kind; n[0] is half of all it sees.
float fisheye_angle(View v, float r)
{
    let n = v.number;
    switch (v.kind)
    {
        case FISHEYE: return r / min(1.0, v.high) * n[0];
        case FISHEYE_LENS: return r < 2.0 * n[1] ? 2.0 * asin(r / (2.0 * n[1])) : 10.0;
        default: return n[1] + r * (n[2] + r * (n[3] + r * (n[4] + r * n[5])));
    }
}
float fisheye_radius(View v, float angle)
{
    let n = v.number;
    switch (v.kind)
    {
        case FISHEYE: return angle / n[0] * min(1.0, v.high);
        case FISHEYE_LENS: return 2.0 * n[1] * sin(0.5 * angle);
        default:
        {
            float low = 0.0, high = n[6]; // up to where the angle grows
            for (uint i = 0; i < 24; i++)
            {
                float middle = 0.5 * (low + high);
                if (fisheye_angle(v, middle) < angle) low = middle; else high = middle;
            }
            return 0.5 * (low + high);
        }
    }
}

// A place in an opening of size 1, all of it as likely.
float2 in_opening(uint sides, float turn, float curved, float2 u)
{
    if (sides < 3 || curved >= 1.0)
    {
        float round = 2.0 * PI * u.x;
        return sqrt(u.y) * float2(cos(round), sin(round));
    }
    float at = u.x * sides, half_ = PI / sides, edge = cos(half_);
    float blade = min(floor(at), sides - 1.0);
    // From the middle to its rim a blade is a straight one and a circle, mixed. The square of that, by which the angle has to be chosen, is
    // three parts, each with a way of its own.
    float straight = (1.0 - curved) * edge;
    float3 part = float3(straight * straight * tan(half_), 2.0 * straight * curved * atanh(sin(half_)), curved * curved * half_);
    float pick = saturate(at - blade) * (part.x + part.y + part.z), angle;
    if (pick < part.x) angle = atan((2.0 * pick / part.x - 1.0) * tan(half_));
    else if (pick < part.x + part.y) angle = asin(tanh((2.0 * (pick - part.x) / part.y - 1.0) * atanh(sin(half_))));
    else angle = (2.0 * saturate((pick - part.x - part.y) / part.z) - 1.0) * half_;
    float round = turn + 2.0 * half_ * blade + angle;
    return sqrt(u.y) * (straight / cos(angle) + curved) * float2(cos(round), sin(round));
}

// `inside`: where in the pixel, 0 to 1 from its upper left corner. `lens`: two numbers by chance for where in the lens's opening, both 0.5: in its middle. `share`: how much
// of the light arrives. Where the picture shows nothing it is 0, and the ray has no length.
public Asked camera_ray(View v, uint2 pixel, float2 inside, float2 lens, float time, out float share)
{
    let n = v.number;
    float2 uv = (float2(int2(pixel) + v.begin) + inside) / float2(v.whole);
    uv.y = 1.0 - uv.y;
    float2 p = bend(v, float2(2.0 * uv.x - 1.0, (2.0 * uv.y - 1.0) * v.high));
    float3 from = 0.0, way = float3(0.0, 0.0, 1.0); // to the right, up, ahead
    float start = 0.0;
    share = 1.0;
    switch (v.kind)
    {
        case EYE:
        {
            way = normalize(float3((p + v.aside) * (n[0] / v.high), 1.0));
            float z = way.z * way.z;
            share = lerp(1.0, z * z, v.falloff);
            break;
        }
        case FLAT:
            from = float3((p + v.aside) * (n[0] / v.high), -n[1]);
            start = n[1];
            break;
        case GLOBE:
        {
            float up = lerp(n[0], n[1], uv.y), round = lerp(n[2], n[3], uv.x);
            way = float3(cos(up) * sin(round), sin(up), cos(up) * cos(round));
            break;
        }
        case CUBE_FACE:
            way = normalize(float3(tan((uv - 0.5) * (0.5 * PI)), 1.0));
            break;
        case MIRROR_BALL:
        {
            float2 q = p / min(1.0, v.high);
            float r = dot(q, q);
            if (r > 1.0) share = 0.0;
            way = float3(2.0 * sqrt(max(1.0 - r, 0.0)) * q, 1.0 - 2.0 * r);
            break;
        }
        case FISHEYE: case FISHEYE_LENS: case FISHEYE_MEASURED:
        {
            float r = length(p), angle = fisheye_angle(v, r);
            if (abs(angle) > n[0] + 1.0e-6) share = 0.0;
            way = float3((r > 1.0e-9 ? p / r : 0.0) * sin(angle), cos(angle));
            break;
        }
        case CYLINDER:
        {
            float round = lerp(n[0], n[1], uv.x);
            way = normalize(float3(sin(round), lerp(n[2], n[3], uv.y), cos(round)));
            break;
        }
    }
    if (any(v.iris > 0.0) && any(lens != 0.5))
    {
        float2 off = v.iris * in_opening(v.sides, v.turn, v.curved, lens);
        if (v.kind <= FLAT)
        {
            // from the plane of the opening to where this ray meets the plane that is sharp
            float2 middle = v.kind == FLAT ? from.xy : 0.0, side = way.xy / way.z;
            float nearer = 1.0 - dot(v.lean, side);
            float far = min((v.focus + dot(v.lean, middle)) / max(nearer, 1.0e-6), 1.0e6);
            if (far > 0.0)
            {
                way = normalize(float3(side - off / far, 1.0));
                from = float3(middle + off, 0.0) - way * (start / way.z);
                start /= way.z;
            }
        }
        else
        {
            // a camera that looks around is sharp on a ball
            float3 x = normalize(abs(way.y) < 0.9 ? cross(float3(0.0, 1.0, 0.0), way) : cross(float3(1.0, 0.0, 0.0), way));
            from = off.x * x + off.y * cross(way, x);
            way = normalize(way * v.focus - from);
        }
    }
    float along = v.kind <= FLAT ? way.z : 1.0;
    Asked a;
    a.from = v.at + v.right * from.x + v.up * from.y - v.back * from.z;
    a.way = normalize(v.right * way.x + v.up * way.y - v.back * way.z);
    a.near = share > 0.0 ? start + v.near / along : 0.0;
    a.far = share > 0.0 ? start + v.far / along : 0.0;
    a.wide = v.kind == FLAT ? v.grows : 0.0;
    a.grows = v.kind == FLAT ? 0.0 : v.grows;
    a.time = time;
    a.any = false;
    a.asks = true;
    a.only = 0;
    return a;
}

// The same, as seen from one place in the opening: `lens` as for `camera_ray`, and only for an `EYE` where it blurs.
public float3 where_on(View v, float3 at, float2 lens)
{
    if (any(v.iris > 0.0) && any(lens != 0.5))
    {
        // the ray of that pixel comes by where this one meets the plane that is sharp
        float3 to = at - v.at, from = float3(v.iris * in_opening(v.sides, v.turn, v.curved, lens), 0.0);
        float3 way = float3(dot(to, v.right), dot(to, v.up), -dot(to, v.back)) - from;
        float far = (v.focus + dot(v.lean, from.xy)) / (way.z - dot(v.lean, way.xy));
        if (!(way.z > 0.0) || !(far > 0.0)) return 0.0;
        float3 p = from + way * far;
        at = v.at + v.right * p.x + v.up * p.y - v.back * p.z;
    }
    return on_picture(v, at);
}

// Where on the picture a point is, in pixels from its upper left corner, and how deep: along the axis, or, for a camera that looks around,
// how far away. 0 or less: it is not shown.
public float3 on_picture(View v, float3 at)
{
    let n = v.number;
    float3 to = at - v.at, c = float3(dot(to, v.right), dot(to, v.up), -dot(to, v.back));
    float depth = v.kind <= FLAT ? c.z : length(c), round = atan2(c.x, c.z);
    float2 uv = 0.0, p = 0.0;
    bool is_uv = false;
    switch (v.kind)
    {
        case EYE: p = c.xy / c.z * (v.high / n[0]) - v.aside; break;
        case FLAT: p = c.xy * (v.high / n[0]) - v.aside; break;
        case GLOBE:
            uv = float2((round - n[2]) / (n[3] - n[2]), (asin(clamp(c.y / depth, -1.0, 1.0)) - n[0]) / (n[1] - n[0]));
            is_uv = true;
            break;
        case CUBE_FACE:
            if (c.z <= 0.0) depth = 0.0;
            uv = atan(c.xy / c.z) / (0.5 * PI) + 0.5;
            is_uv = true;
            break;
        case CYLINDER:
            uv = float2((round - n[0]) / (n[1] - n[0]), (c.y / length(c.xz) - n[2]) / (n[3] - n[2]));
            is_uv = true;
            break;
        default:
        {
            float angle = atan2(length(c.xy), c.z);
            float r = v.kind == MIRROR_BALL ? sin(0.5 * angle) * min(1.0, v.high) : fisheye_radius(v, angle);
            if (v.kind != MIRROR_BALL && angle > n[0] + 1.0e-5) depth = 0.0; // the pixels at its rim still count
            if (v.kind == FISHEYE_MEASURED && angle > fisheye_angle(v, n[6]) + 1.0e-4) depth = 0.0; // it sees no wider
            p = any(c.xy != 0.0) ? normalize(c.xy) * r : 0.0;
            break;
        }
    }
    if (!is_uv)
    {
        p = bend_back(v, p);
        uv = 0.5 * float2(p.x, p.y / v.high) + 0.5;
    }
    return float3(float2(uv.x, 1.0 - uv.y) * float2(v.whole) - float2(v.begin), depth);
}
