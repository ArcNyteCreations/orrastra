// SPDX-License-Identifier: GPL-3.0-or-later
// Follows the texture code of Cycles (kernel/svm: noise.h, fractal_noise.h, noisetex.h, voronoi.h, gabor.h, brick.h,
// white_noise.h; util/hash.h). SPDX-FileCopyrightText: 2009-2010 Sony Pictures Imageworks Inc., et al.; 2011-2026 Blender
// Foundation; 2013 Inigo Quilez. Licences of those files: BSD-3-Clause (noise.h), MIT (parts of voronoi.h), Apache-2.0.
// The textures of crates/geometry (textures.rs) once more, for the card. A test asks both the same.
//
// The driver puts a function's text in at each place that calls it, so what is long is called from one place, and dimensions are
// numbers, not kinds of function: a program that said each texture once for each dimension would take the driver minutes to make.
module textures;
import cost;

static const float PI = 3.14159265;
static const float LARGEST = 3.40282347e38;
static const float TO_ONE = 1.0 / 4294967295.0;

// Kinds, in the order of geometry's.
static const uint FBM = 0;
static const uint MULTIFRACTAL = 1;
static const uint HYBRID = 2;
static const uint RIDGED = 3;
static const uint HETERO = 4;

static const uint F1 = 0;
static const uint F2 = 1;
static const uint SMOOTH_F1 = 2;
public static const uint EDGE = 3;
public static const uint RADIUS = 4;

static const uint EUCLIDEAN = 0;
static const uint MANHATTAN = 1;
static const uint CHEBYCHEV = 2;
static const uint MINKOWSKI = 3;

uint turned(uint x, uint by) { return (x << by) | (x >> (32 - by)); }
uint less(uint x, uint y, uint by) { return (x ^ y) - turned(y, by); }

// Bob Jenkins' lookup3 of 1 to 4 whole numbers; those behind `many` have to be 0.
public uint jenkins(uint4 k, uint many)
{
    uint start = 0xdeadbeefu + (many << 2) + 13, a = start + k.x, b = start + k.y, c = start + k.z;
    if (many == 4)
    {
        a = (a - c) ^ turned(c, 4); c += b;
        b = (b - a) ^ turned(a, 6); a += c;
        c = (c - b) ^ turned(b, 8); b += a;
        a = (a - c) ^ turned(c, 16); c += b;
        b = (b - a) ^ turned(a, 19); a += c;
        c = (c - b) ^ turned(b, 4); b += a;
        a += k.w;
    }
    c = less(c, b, 14); a = less(a, c, 11); b = less(b, a, 25); c = less(c, b, 16);
    a = less(a, c, 4); b = less(b, a, 14); c = less(c, b, 24);
    return c;
}

// 0 to 1 from 1 to 4 numbers, by their bits.
public float chance(float4 x, uint many)
{
    uint4 k = asuint(x);
    for (uint i = many; i < 4; i++) k[i] = 0;
    return float(jenkins(k, many)) * TO_ONE;
}

public float3 white(float4 p, uint many, uint answers)
{
    float3 o = 0.0;
    for (uint i = 0; i < answers; i++)
    {
        float4 q = p;
        if (many == 4) q = i == 0 ? p : i == 1 ? p.zxwy : p.wzyx;
        else if (i > 0) q[many] = float(i);
        o[i] = chance(q, many == 4 || i == 0 ? many : many + 1);
    }
    return o;
}

// PCG of whole numbers, as 0 to 1.
float4 pcg(int4 v, uint many)
{
    uint4 x = uint4(v) * 1664525u + 1013904223u;
    for (uint turn = 0; turn < 2; turn++)
    {
        if (many == 2) { x.x += x.y * 1664525u; x.y += x.x * 1664525u; }
        else if (many == 3) { x.x += x.y * x.z; x.y += x.z * x.x; x.z += x.x * x.y; }
        else { x.x += x.y * x.w; x.y += x.z * x.x; x.z += x.x * x.y; x.w += x.y * x.z; }
        if (turn == 0) x ^= uint4(int4(x) >> 16);
    }
    return float4(x & 0x7fffffffu) * (1.0 / float(0x7fffffff));
}

float minus(float v, uint on) { return on != 0 ? -v : v; }

float slope(uint h, float4 x, uint D)
{
    if (D == 1) return minus(float(1 + (h & 7)), h & 8) * x.x;
    if (D == 2) return minus((h & 7) < 4 ? x.x : x.y, h & 1) + minus(2.0 * ((h & 7) < 4 ? x.y : x.x), h & 2);
    if (D == 3)
    {
        h &= 15;
        return minus(h < 8 ? x.x : x.y, h & 1) + minus(h < 4 ? x.y : (h == 12 || h == 14) ? x.x : x.z, h & 2);
    }
    h &= 31;
    return minus(h < 24 ? x.x : x.y, h & 1) + minus(h < 16 ? x.y : x.z, h & 2) + minus(h < 8 ? x.z : x.w, h & 4);
}

// Smooth noise, about -1 to 1. What is behind the dimensions in `p` has to be 0.
float smooth(float4 p, uint D)
{
    worked += 1u << (D - 1);
    p = fmod(p, 100000.0) + select(abs(p) >= 1000000.0, 0.5, 0.0);
    float4 low = floor(p), f = p - low, t = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    uint4 cell = uint4(int4(low));
    float sum = 0.0;
    for (uint k = 0; k < (1u << D); k++)
    {
        uint4 on = (uint4(k) >> uint4(0, 1, 2, 3)) & 1, at = cell + on;
        float4 w = select(on == 1, t, 1.0 - t);
        float much = w.x * (D > 1 ? w.y : 1.0) * (D > 2 ? w.z : 1.0) * (D > 3 ? w.w : 1.0);
        sum += much * slope(jenkins(at, D), f - float4(on), D);
    }
    return sum * (D == 1 ? 0.25 : D == 2 ? 0.6616 : D == 3 ? 0.9820 : 0.8344);
}

// Blender's Noise Texture: its value, and with three answers its color. The layers of the bend, of the value and of the color's other two
// numbers run through one loop.
public float3 noise(float4 p, uint D, uint kind, bool normalize_, float detail, float rough, float lacunarity, float offset, float gain, float much, uint answers)
{
    detail = clamp(detail, 0.0, 15.0);
    rough = max(rough, 0.0);
    float whole = floor(detail), rest = detail - whole;
    uint last = uint(whole), bends = much != 0.0 ? D : 0;
    float4 pushed = p;
    float3 o = 0.0;
    for (uint pass = 0; pass < bends + answers; pass++)
    {
        bool bend = pass < bends;
        uint answer = pass - bends, seed = bend ? pass : D + answer - 1;
        float4 q = bend ? p : pushed;
        if (bend || answer > 0)
            for (uint k = 0; k < D; k++) q[k] += 100.0 + chance(float4(float(seed), D == 1 ? 0.0 : float(k), 0.0, 0.0), D == 1 ? 1 : 2) * 100.0;
        uint layers = bend ? 1 : last + 1 + (rest != 0.0 && kind != RIDGED ? 1 : 0);
        float value = kind == MULTIFRACTAL ? 1.0 : 0.0, strong = kind == RIDGED || kind == HETERO ? rough : 1.0;
        float scale = 1.0, most = 0.0, weight = 1.0, before = 0.0;
        for (uint l = 0; l < layers; l++)
        {
            float n = smooth(kind == FBM ? q * scale : q, D);
            if (bend) { pushed[pass] = p[pass] + n * much; break; }
            float part = l > last ? rest : 1.0;          // the last layer may count only in part
            switch (kind)
            {
            case FBM:
                if (l > last)
                {
                    float full = normalize_ ? 0.5 * value / most + 0.5 : value;
                    value += n * strong;
                    most += strong;
                    value = lerp(full, normalize_ ? 0.5 * value / most + 0.5 : value, rest);
                    break;
                }
                value += n * strong;
                most += strong;
                if (l + 1 == layers && normalize_) value = 0.5 * value / most + 0.5;
                strong *= rough;
                scale *= lacunarity;
                break;
            case MULTIFRACTAL:
                value *= part * strong * n + 1.0;
                strong *= rough;
                break;
            case HETERO:
                if (l == 0) { value = offset + n; break; }
                value += part * (n + offset) * strong * value;
                strong *= rough;
                break;
            case HYBRID:
            {
                if (weight <= 0.001) { l = layers; break; }
                weight = min(weight, 1.0);
                float here = (n + offset) * strong;
                value += part * weight * here;
                weight *= gain * here;
                strong *= rough;
                break;
            }
            default:
            {
                float here = offset - abs(n);
                here *= here;
                if (l == 0) { before = here; value = here; break; }
                before = here * clamp(before * gain, 0.0, 1.0);
                value += before * strong;
                strong *= rough;
                break;
            }
            }
            q *= kind == FBM ? 1.0 : lacunarity;
        }
        if (!bend) o[answer] = value;
    }
    return o;
}

float far(float4 a, uint D, uint metric, float exponent)
{
    a = abs(a);
    if (D == 1) return a.x;
    switch (metric)
    {
    case EUCLIDEAN: return sqrt(dot(a, a));
    case MANHATTAN: return a.x + a.y + a.z + a.w;
    case CHEBYCHEV: return max(max(a.x, a.y), max(a.z, a.w));
    default:
        float sum = 0.0;
        for (uint k = 0; k < D; k++) sum += a[k] > 0.0 ? pow(a[k], exponent) : (exponent == 0.0 ? 1.0 : 0.0);
        return sum > 0.0 ? pow(sum, 1.0 / exponent) : 0.0;
    }
}

int4 around(uint i, uint D, int reach)
{
    int wide = 2 * reach + 1;
    int4 o = 0;
    for (uint k = 0; k < D; k++) { o[k] = int(i) % wide - reach; i /= uint(wide); }
    return o;
}

float3 color_of(int4 cell, uint D)
{
    if (D == 1) return white(float4(float(cell.x), 0.0, 0.0, 0.0), 1, 3);
    if (D == 2) cell.z = 0;
    return pcg(cell, max(D, 3)).xyz;
}

// The settings of a Voronoi texture.
public struct Cells { public uint feature, metric; public float smooth, exponent, random; };

// One layer: distance, color, place.
float layer_of(float4 x, uint D, Cells by, out float3 color, out float4 place)
{
    float4 low = floor(x), at = x - low;
    int4 cell = int4(low);
    bool soft = by.feature == SMOOTH_F1 && by.smooth != 0.0, twice = by.feature == EDGE || by.feature == RADIUS;
    int reach = soft ? 2 : 1;
    uint many = 1;
    for (uint k = 0; k < D; k++) many *= uint(2 * reach + 1);
    worked += many * (twice ? 2 : 1);
    float dist = soft ? 0.0 : LARGEST, second = LARGEST;
    int4 home = 0, other = 0;
    float4 close = 0.0, next = 0.0;
    float3 line = 0.0;
    color = 0.0;
    place = 0.0;
    for (uint pass = 0; pass < (twice ? 2 : 1); pass++)
    {
        for (uint i = 0; i < many; i++)
        {
            int4 o = around(i, D, reach);
            if (pass == 1 && by.feature == RADIUS)
            {
                if (all(o == 0)) continue;
                o += home;
            }
            float4 point = 0.0;
            if (D == 1) point.x = chance(float4(float(cell.x + o.x), 0.0, 0.0, 0.0), 1);
            else point = pcg(cell + o, D);
            for (uint k = D; k < 4; k++) point[k] = 0.0;
            point = float4(o) + point * by.random;
            float4 v = point - at;
            if (soft)
            {
                float d = far(v, D, by.metric, by.exponent);
                float t = clamp(0.5 + 0.5 * (dist - d) / by.smooth, 0.0, 1.0), h = i == 0 ? 1.0 : (3.0 - 2.0 * t) * (t * t);
                float fix = by.smooth * h * (1.0 - h);
                dist = lerp(dist, d, h) - fix;
                fix /= 1.0 + 3.0 * by.smooth;
                color = lerp(color, color_of(cell + o, D), h) - fix;
                place = lerp(place, point, h) - fix;
                continue;
            }
            if (pass == 0)
            {
                if (D == 1) line[i] = point.x;
                float d = twice ? dot(v, v) : far(v, D, by.metric, by.exponent);
                if (d < dist) { second = dist; next = close; other = home; dist = d; close = twice && by.feature == EDGE ? v : point; home = o; }
                else if (d < second) { second = d; next = point; other = o; }
                continue;
            }
            if (by.feature == RADIUS) { float4 e = close - point; second = min(second, dot(e, e)); continue; }
            float4 e = v - close;
            float long_ = dot(e, e);
            if (long_ > 0.0001) second = min(second, dot((close + v) * 0.5, e / sqrt(long_)));
        }
        if (twice && pass == 0) second = LARGEST;
    }
    if (by.feature == RADIUS) return sqrt(second) * 0.5;
    if (by.feature == EDGE) return D == 1 ? min(abs((line.y + line.x) * 0.5 - at.x), abs((line.y + line.z) * 0.5 - at.x)) : second;
    if (!soft)
    {
        if (by.feature == F2) { dist = second; home = other; close = next; }
        color = color_of(cell + home, D);
        place = close;
    }
    for (uint k = 0; k < 4; k++) place[k] = k < D ? place[k] + low[k] : 0.0;
    return dist;
}

// Blender's Voronoi Texture at `p`, which was multiplied by `scale` already.
public float voronoi(float4 p, uint D, bool normalize_, float scale, float detail, float rough, float lacunarity, Cells by, out float3 color, out float4 place)
{
    detail = clamp(detail, 0.0, 15.0);
    rough = clamp(rough, 0.0, 1.0);
    by.random = clamp(by.random, 0.0, 1.0);
    by.smooth = clamp(by.smooth * 0.5, 0.0, 0.5);
    float reach = 0.5 + 0.5 * by.random;
    bool edge = by.feature == EDGE;
    if (D > 1 && !edge)
    {
        float4 half_ = 0.0;
        for (uint k = 0; k < D; k++) half_[k] = reach;
        reach = far(half_, D, by.metric, by.exponent);
    }
    if (by.feature == F2) reach *= 2.0;
    bool single = by.feature == RADIUS || detail == 0.0 || rough == 0.0;
    float strong = 1.0, size = 1.0, most = edge ? reach : 0.0, dist = edge ? 8.0 : 0.0;
    color = 0.0;
    place = 0.0;
    uint last = single ? 0 : uint(ceil(detail));
    for (uint l = 0; l <= last; l++)
    {
        float3 c;
        float4 q;
        float d = layer_of(p * size, D, by, c, q);
        if (single) { dist = d; color = c; place = q; most = edge ? most : 1.0; break; }
        float much = float(l) > detail ? detail - floor(detail) : 1.0;
        if (edge)
        {
            float near = lerp(dist, min(dist, d / size), strong), high = lerp(most, reach / size, strong);
            dist = much < 1.0 ? lerp(dist, min(dist, near), much) : near;
            most = lerp(most, high, much);
        }
        else
        {
            dist += d * strong * much;
            color += c * (strong * much);
            place = lerp(place, lerp(place, q / size, strong), much);
            most += strong * much;
        }
        size *= lacunarity;
        strong *= rough;
    }
    if (normalize_ && by.feature != RADIUS)
    {
        dist /= edge ? most : most * reach;
        color /= most;
    }
    place = scale != 0.0 ? place / scale : 0.0;
    return dist;
}

float arccosine(float x) { return acos(clamp(x, -1.0, 1.0)); }

// Blender's Gabor Texture in 2 or 3 dimensions: value, phase and intensity.
public float3 gabor(float3 p, uint D, float frequency, float anisotropy, float turn, float3 axis)
{
    frequency = max(frequency, 0.001);
    float loose = 1.0 - clamp(anisotropy, 0.0, 1.0);
    float3 low = floor(p), at = p - low;
    float long_ = length(axis);
    axis = long_ == 0.0 ? axis : axis / long_;
    float flat = length(axis.xy), up = arccosine(axis.z), side = arccosine(axis.x / (flat == 0.0 ? 1.0 : flat));
    side = axis.y < 0.0 ? -side : side;
    float2 sum = 0.0;
    uint many = D == 2 ? 9 : 27;
    worked += many * 8;
    for (uint i = 0; i < many * 8; i++)
    {
        float3 o = float3(around(i / 8, D, 1).xyz), c = low + o, q = at - o;
        float seed = float((i % 8) * 3);
        // six numbers by chance, each from the cell and the seed in an order of its own
        float n[6];
        for (uint k = 0; k < 6; k++)
        {
            float s = seed + (k == 0 || k == 5 ? 0.0 : k == 4 ? 2.0 : 1.0);
            float4 of;
            if (D == 2) of = k == 2 ? float4(s, c.x, c.y, 0.0) : float4(c.x, c.y, s, 0.0);
            else of = k == 2 || k == 5 ? float4(c.z, c.x, s, c.y) : k == 3 ? float4(s, c.z, c.y, c.x) : float4(c, s);
            n[k] = chance(of, D + 1);
        }
        float3 d = q - float3(n[1], n[2], D == 2 ? 0.0 : n[3]);
        float near = dot(d, d);
        if (near >= 1.0) continue;
        float along;
        if (D == 2)
        {
            float a = turn + (n[0] - 0.5) * PI * loose;
            along = d.x * cos(a) + d.y * sin(a);
        }
        else
        {
            float a = up + n[0] * PI * loose, b = side + n[5] * PI * loose;
            along = dot(d, loose == 0.0 ? axis : float3(sin(a) * cos(b), sin(a) * sin(b), cos(a)));
        }
        float e = exp(-PI * near) * (0.5 + 0.5 * cos(PI * near)) * (n[4] < 0.5 ? -1.0 : 1.0), t = 2.0 * PI * along * frequency;
        sum += e * float2(cos(t), sin(t));
    }
    float most = 6.0 * sqrt(4.0 * (D == 2 ? 0.25 : 1.0 / (4.0 * sqrt(2.0))));
    return { sum.y / most * 0.5 + 0.5, (atan2(sum.y, sum.x) + PI) / (2.0 * PI), length(sum) / most };
}

// Blender's Brick Texture: how far a brick is towards the second color, and how much is mortar.
public float2 brick(float2 p, uint offset_every, uint squash_every, float mortar, float smooth_, float bias, float width, float height, float offset, float squash)
{
    int row = int(floor(p.y / height));
    float shift = 0.0;
    if (offset_every != 0 && squash_every != 0)
    {
        if (row % int(squash_every) == 0) width *= squash;
        if (row % int(offset_every) == 0) shift = width * offset;
    }
    int number = int(floor((p.x + shift) / width));
    float x = p.x + shift - width * float(number), y = p.y - height * float(row);
    uint n = ((uint(row) << 16) + (uint(number) & 0xffff) + 1013) & 0x7fffffff;
    n = (n >> 13) ^ n;
    n = (n * (n * n * 60493u + 19990303u) + 1376312589u) & 0x7fffffff;
    float tint = clamp(0.5 * (float(n) / 1073741824.0) + bias, 0.0, 1.0);
    float near = min(min(x, y), min(width - x, height - y));
    if (near >= mortar) return { tint, 0.0 };
    if (smooth_ == 0.0) return { tint, 1.0 };
    float t = clamp((1.0 - near / (mortar == 0.0 ? 1.0 : mortar)) / smooth_, 0.0, 1.0);
    return { tint, t * t * (3.0 - 2.0 * t) };
}
