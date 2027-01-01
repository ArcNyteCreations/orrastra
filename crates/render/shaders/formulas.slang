// SPDX-License-Identifier: GPL-3.0-or-later
// Runs the formulas that nodes make, as crates/geometry's `Evaluator` does, one place at a time. src/material/formulas.rs says how a
// formula becomes the words that are read here, and which operations there are.
module formulas;
import cost;
import textures;
import radial;
import grain;
import coat;

public static const uint REGISTERS = 256;    // the look's numbers first, then those in the making

// Operations, in the order of src/material/formulas.rs.
public static const uint SET = 0;            // a look's number, from a register or a constant
public static const uint KNOWN = 1;          // a number that is known where a ray meets a surface: see `known` in values.slang
public static const uint RELIEF = 2;
static const uint ONE = 3;
static const uint TWO = 4;
static const uint COMPARE = 5;
static const uint CHOOSE = 6;
static const uint RANDOM = 7;
static const uint WHITE = 8;
static const uint NOISE = 9;
static const uint VORONOI = 10;
static const uint GABOR = 11;
static const uint BRICK = 12;
static const uint RADIAL = 13;
static const uint BITS = 14;
static const uint HEAT = 15;
static const uint TABLE = 16;
static const uint PICTURE = 17;
static const uint TILES = 18;
public static const uint RAYS = 19;          // that a material sends: see probes.slang
static const uint GRAIN = 20;           // the chance that paint goes by
static const uint SPOTS = 21;
static const uint DRIPS = 22;
static const uint COAT = 23;             // paint that lies on a surface: see coat.slang

// A picture's points, row after row from the bottom.
public struct Picture
{
    public uint64_t dots;
    public uint wide, high;
    public uint kind;        // of its dots: 0 bytes, 1 bytes as a screen gets them, 2 numbers
    public uint spare;
};

public static float v[REGISTERS] = {};
public static float x[16] = {};                   // what the step at hand gets
public static float4 made = 0.0;                  // and gives

// The operation, what kind of it, how many numbers it gives, how many it gets.
public struct Step { public uint does, kind, gives, gets; };

public Step step_of(uint word) { return { word & 255, (word >> 8) & 0xffff, (word >> 24) & 7, word >> 27 }; }

// Reads what the step gets. Two places to a word: first those it writes to, then those it reads from, where the top bit says that it is one
// of the material's constants.
public void take(uint* words, float* constants, Step s)
{
    for (uint k = 0; k < s.gets; k++)
    {
        uint n = s.gives + k, from = (words[1 + n / 2] >> (16 * (n & 1))) & 0xffff;
        x[k] = (from & 0x8000) != 0 ? constants[from & 0x7fff] : v[from & (REGISTERS - 1)];
    }
}

public void put(uint* words, Step s)
{
    for (uint k = 0; k < s.gives; k++) v[(words[1 + k / 2] >> (16 * (k & 1))) & (REGISTERS - 1)] = made[k];
}

public uint words_of(Step s) { return 1 + (s.gives + s.gets + 1) / 2 + (s.does == BRICK || s.does == HEAT || s.does == TABLE ? 2 : s.does == PICTURE || s.does >= GRAIN ? 1 : s.does == TILES ? s.kind >> 3 : 0); }

// Works out what isn't asked of the surface itself. `more` are the words behind the places.
public void work(Step s, uint* more, float* constants, Picture* pictures)
{
    switch (s.does)
    {
    case ONE: made.x = one(s.kind, x[0]); break;
    case TWO: made.x = two(s.kind, x[0], x[1]); break;
    case COMPARE: made.x = compares(s.kind, x[0], x[1]) ? 1.0 : 0.0; break;
    case CHOOSE: made.x = x[0] != 0.0 ? x[1] : x[2]; break;
    case RANDOM: made.x = random(x[0]); break;
    case WHITE: made.xyz = white(rest(0, s.gets), s.gets, s.gives); break;
    case NOISE: made.xyz = noise(rest(6, s.gets), s.gets - 6, s.kind & 7, (s.kind & 8) != 0, x[0], x[1], x[2], x[3], x[4], x[5], s.gives); break;
    case VORONOI: made = cells(s); break;
    case GABOR: made.xyz = gabor(rest(6, s.gets).xyz, s.gets - 6, x[0], x[1], x[2], float3(x[3], x[4], x[5])); break;
    case BRICK: made.xy = brick(float2(x[7], x[8]), more[0], more[1], x[0], x[1], x[2], x[3], x[4], x[5], x[6]); break;
    case RADIAL: made = radial_tiling(float2(x[2], x[3]), x[0], x[1], s.kind != 0); break;
    case BITS: made.x = bits(s.kind, x[0], x[1]); break;
    case HEAT: made.xyz = heat(constants + more[0], more[1], x[0]); break;
    case TABLE: made.x = between(constants + more[0], more[1], x[0]); break;
    case PICTURE: made = dot_of(pictures[more[0]], float2(x[0], x[1]), s.kind & 3, (s.kind & 4) != 0); break;
    case TILES: made = tiles_of(pictures, more, s.kind >> 3, float2(x[0], x[1]), s.kind & 3, (s.kind & 4) != 0); break;
    case GRAIN: made.x = grain({ x[0], x[1], x[2] }, more[0]); break;
    case SPOTS: made.x = spots({ x[1], x[2], x[3] }, x[0], more[0], s.kind); break;
    case DRIPS: made.x = drips({ x[4], x[5], x[6] }, { x[7], x[8] }, { x[0], x[1], x[2], x[3] }, s.kind != 0, more[0]); break;
    case COAT: made = coat_at((uint*)pictures[more[0]].dots, s.kind, { x[0], x[1], x[2] }, { x[3], x[4], x[5] }); break;
    default: break;
    }
}

// The numbers from `from` on, with 0 behind them.
float4 rest(uint from, uint many)
{
    float4 o = 0.0;
    for (uint k = from; k < min(many, from + 4); k++) o[k - from] = x[k];
    return o;
}

float one(uint how, float a)
{
    switch (how)
    {
    case 0: return -a;
    case 1: return abs(a);
    case 2: return sign(a);
    case 3: return floor(a);
    case 4: return ceil(a);
    case 5: return floor(a + 0.5);
    case 6: return a - floor(a);
    case 7: return sqrt(max(a, 0.0));
    case 8: return exp(min(a, 80.0));
    case 9: return log(max(a, 1.0e-30));
    case 10: return sin(a);
    case 11: return cos(a);
    case 12: return tan(a);
    case 13: return asin(clamp(a, -1.0, 1.0));
    case 14: return acos(clamp(a, -1.0, 1.0));
    default: return atan(a);
    }
}

float divided(float a, float b) { return b == 0.0 ? 0.0 : a / b; }

float two(uint how, float a, float b)
{
    switch (how)
    {
    case 0: return a + b;
    case 1: return a - b;
    case 2: return a * b;
    case 3: return divided(a, b);
    case 4: return min(a, b);
    case 5: return max(a, b);
    case 6: return pow(max(a, 1.0e-30), b);
    case 7: return a - b * floor(divided(a, b));
    default: return a == 0.0 && b == 0.0 ? 0.0 : atan2(a, b);
    }
}

bool compares(uint how, float a, float b)
{
    switch (how)
    {
    case 0: return a < b;
    case 1: return a <= b;
    case 2: return a > b;
    case 3: return a >= b;
    case 4: return a == b;
    case 5: return a != b;
    case 6: return a != 0.0 && b != 0.0;
    default: return a != 0.0 || b != 0.0;
    }
}

float random(float id) { return chance(float4(trunc(id), 0.0, 0.0, 0.0), 1); }

// All kinds of Voronoi texture. They get their numbers in different orders: see `RowMath` in crates/geometry.
float4 cells(Step s)
{
    uint feature = s.kind & 7, from = feature == EDGE ? 4 : feature == RADIUS ? 1 : 7;
    Cells by = { feature, (s.kind >> 3) & 3, x[4], x[5], feature == EDGE ? x[3] : feature == RADIUS ? x[0] : x[6] };
    uint first = feature == EDGE ? 0 : 1, D = s.gets - from;
    float3 color;
    float4 place;
    float d = voronoi(rest(from, s.gets), D, (s.kind & 128) != 0, x[0], x[first], x[first + 1], x[first + 2], by, color, place);
    switch ((s.kind >> 5) & 3)
    {
    case 0: return d;
    case 1: return float4(color, 0.0);
    default: return D == 1 ? float4(0.0, 0.0, 0.0, place.x) : place;
    }
}

uint divisor(int a_, int b_)
{
    uint a = uint(abs(a_)), b = uint(abs(b_));
    for (uint k = 0; k < 48 && b != 0; k++) { uint c = a % b; a = b; b = c; }
    return a;
}

int whole(float a) { return a >= 2147483648.0 ? 0x7fffffff : a <= -2147483648.0 ? int(0x80000000) : int(a); }

float bits(uint how, float a_, float b_)
{
    int a = whole(a_), b = whole(b_);
    switch (how)
    {
    case 0: return float(a & b);
    case 1: return float(a | b);
    case 2: return float(a ^ b);
    case 3: return float(~a);
    case 4: return abs(b) > 31 ? 0.0 : float(b >= 0 ? int(uint(a) << uint(b)) : int(uint(a) >> uint(-b)));
    case 5: { uint by = uint(b) & 31; return float(by == 0 ? a : int((uint(a) << by) | (uint(a) >> (32 - by)))); }
    case 6: return float(divisor(a, b));
    case 7: { int by = int(divisor(a, b)); return by == 0 ? 0.0 : float(abs((a / by) * b)); }
    default:
        if (b < 0) return a == 1 ? 1.0 : a == -1 ? ((b & 1) != 0 ? -1.0 : 1.0) : 0.0;
        int o = 1;
        for (uint n = uint(b); n != 0; n >>= 1) { if ((n & 1) != 0) o *= a; a *= a; }
        return float(o);
    }
}

// Numbers at even steps from 0 to 1, straight lines between them.
float between(float* all_, uint many, float t)
{
    if (many < 2) return all_[0];
    float at = clamp(t, 0.0, 1.0) * float(many - 1);
    uint i = min(uint(at), many - 2);
    return all_[i] + (all_[i + 1] - all_[i]) * (at - float(i));
}

// The color that something glows in, by kelvin: red, green and blue one after the other, each at even steps of 1 / kelvin.
float3 heat(float* all_, uint many, float kelvin)
{
    static const float COLDEST = 1.0 / 800.0, HOTTEST = 1.0 / 20000.0;
    float t = (1.0 / max(kelvin, 1.0) - COLDEST) / (HOTTEST - COLDEST);
    return { between(all_, many, t), between(all_ + many, many, t), between(all_ + 2 * many, many, t) };
}

float light_of(float c) { return c <= 0.04045 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4); }

float4 one_dot(Picture p, int2 at, uint wrap)
{
    int2 size = { int(p.wide), int(p.high) };
    if (wrap == 0) at = ((at % size) + size) % size;
    else if (wrap == 3) { at = ((at % (2 * size)) + 2 * size) % (2 * size); at = min(at, 2 * size - 1 - at); }
    else if (wrap == 2 && (any(at < 0) || any(at >= size))) return 0.0;
    else at = clamp(at, 0, size - 1);
    uint i = uint(at.y) * p.wide + uint(at.x);
    if (p.kind == 2) return ((float4*)p.dots)[i];
    uint d = ((uint*)p.dots)[i];
    float4 o = float4(uint4(d, d >> 8, d >> 16, d >> 24) & 255) / 255.0;
    if (p.kind == 1) o.xyz = { light_of(o.x), light_of(o.y), light_of(o.z) };
    return o;
}

// What a picture has at `at`, 0 to 1 across and up.
float4 dot_of(Picture p, float2 at, uint wrap, bool smooth_)
{
    at = at * float2(float(p.wide), float(p.high)) - (smooth_ ? 0.5 : 0.0);
    at = select((asuint(at) & 0x7fffffff) > 0x7f800000, 0.0, clamp(at, -1.0e9, 1.0e9));
    float2 low = floor(at), t = smooth_ ? at - low : 0.0;
    float4 sum = 0.0;
    for (int k = 0; k < (smooth_ ? 4 : 1); k++)
    {
        int2 on = { k & 1, k >> 1 };
        float2 w = select(on == 1, t, 1.0 - t);
        sum += w.x * w.y * one_dot(p, int2(low) + on, wrap);
    }
    return sum;
}

// The same of pictures side by side, ten in a row. In each word its place and which picture it is.
float4 tiles_of(Picture* pictures, uint* all_, uint many, float2 at, uint wrap, bool smooth_)
{
    float2 low = floor(at);
    if (all(low >= 0.0) && all(low < 10.0))
        for (uint k = 0; k < many; k++)
            if ((all_[k] & 255) == uint(low.x) + 10 * uint(low.y)) return dot_of(pictures[all_[k] >> 8], at - low, wrap, smooth_);
    return float4(1.0, 0.0, 1.0, 1.0); // pink: there is none
}
