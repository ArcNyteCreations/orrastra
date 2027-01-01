// SPDX-License-Identifier: GPL-3.0-or-later
// The part as the person sees it: rays from the eye straight to the recipe, one lamp with shadows, plain gray material.
import table;
import field;

struct View
{
    Field field;
    float3 eye; float cone;          // how much wider a pixel gets per millimeter of way
    float3 right; uint width;        // right and up are one pixel long, one millimeter from the eye
    float3 up; uint height;
    float3 ahead; uint samples;      // rays for each pixel in this picture
    int chosen; int hover;           // the steps to light up, or -1
    float3 low; uint what;           // the box round what changed since the last picture; the bits below
    float3 high; uint enough;        // rays for each pixel, and then it is finished
}

static const uint AFRESH = 1;        // nothing of the last picture holds
static const uint CHANGED = 2;       // only what the box touches starts again; the other pixels stay
static const uint TILE = 8;

struct Told
{
    View* view;
    float4* sum;                     // the light of each pixel, added up over all its rays
    uint* whose;                     // the steps its first 4 rays hit, a byte each, 255 for none
    float2* seen;                    // the nearest and the farthest spot its rays met; the first below 0 if one met none
    float* clear;                    // how far the rays of each tile meet nothing
    uint* counted;                   // for `count`: values worked out, and solids for them
}
[[vk::push_constant]] Told told;

[shader("compute")] [numthreads(4, 4, 4)]
void sort(uint3 id: SV_DispatchThreadID)
{
    if (all(id < told.view.field.count)) sort_cell<0>(told.view.field, id);
}

static const float3 LAMP = normalize(float3(-0.45, -0.55, 0.85));

static const float ROOM = 40.0;      // nothing farther away than this darkens a spot

float2 spread(uint k) { return frac(0.5 + float(k) * float2(0.75487767, 0.56984029)); }

// What one ray of a pixel found.
struct Found
{
    float far;                       // along the ray; NO_HIT in the open
    float3 normal;                   // which way the surface faces there
    uint step;
    float lamp, open;                // whether the lamp shines there, and how open the spot is
}
static const float NO_HIT = 1.0e9;

float3 way_of(View* view, float2 at)
{
    float2 middle = 0.5 * float2(view.width, view.height);
    return normalize(view.ahead + view.right * (at.x - middle.x) + view.up * (middle.y - at.y));
}

// Where a ray enters and leaves a box.
float2 through(float3 from, float3 way, float3 low, float3 high)
{
    way = select(abs(way) < 1.0e-9, float3(1.0e-9), way);
    float3 a = (low - from) / way, b = (high - from) / way, n = min(a, b), x = max(a, b);
    return float2(max(n.x, max(n.y, n.z)), min(x.x, min(x.y, x.z)));
}

// Whether what changed can be seen in this pixel: straight, by its shadow, or by how open the spots there are. Errs to yes.
// `seen` is as in Told.
bool touched(View* view, float2 at, float2 seen)
{
    float3 way = way_of(view, at);
    float near = abs(seen.x), far = seen.y;
    float2 box = through(view.eye, way, view.low, view.high);
    if (box.x <= box.y && box.y > 0.0 && (seen.x < 0.0 || box.x < far + 0.1)) return true;
    if (near == NO_HIT) return false;
    float3 p = view.eye + way * 0.5 * (near + far);
    float wide = 0.5 * (far - near) + 0.1;
    if (length(max(max(view.low - p, p - view.high), 0.0)) < ROOM + wide) return true;
    box = through(p, LAMP, view.low - wide, view.high + wide);
    return box.x <= box.y && box.y > 0.0;
}

float3 at_of(View* view, float2 at, Found f)
{
    // a little off the surface
    return view.eye + way_of(view, at) * f.far + f.normal * (0.02 + 0.5 * view.cone * f.far);
}

// The ray through `at` on screen.
Found look(View* view, float2 at)
{
    Found f = { NO_HIT, float3(0.0), 255, 0.0, 1.0 };
    Hit hit;
    uint2 tile = uint2(at) / TILE;
    float begin = told.clear[tile.y * ((view.width + TILE - 1) / TILE) + tile.x];
    if (!march_on<0>(view.field, view.eye, way_of(view, at), begin, 1.0e5, view.cone, 400, hit)) return f;
    f.far = hit.far;
    f.normal = hit.normal;
    f.step = hit.step;
    return f;
}

// The rays from the spot that was found: to the lamp, and one for how open it is.
void look_round(View* view, float2 at, uint k, inout Found f)
{
    float3 n = f.normal, p = at_of(view, at, f);
    Hit other;
    f.lamp = dot(n, LAMP) > 0.0 && !march<0>(view.field, p, LAMP, 1.0e4, 4.0 * view.cone, 80, other) ? 1.0 : 0.0;
    // how open the spot is: the first ray looks straight out of the surface, later ones all round
    float2 u = spread(k + 7);
    float3 side = normalize(cross(n, abs(n.x) < 0.8 ? float3(1.0, 0.0, 0.0) : float3(0.0, 1.0, 0.0)));
    float r = k == 0 ? 0.0 : sqrt(u.x), turn = 6.2831853 * u.y;
    float3 out_ = normalize(n * sqrt(1.0 - r * r) + side * (r * cos(turn)) + cross(n, side) * (r * sin(turn)));
    f.open = march<0>(view.field, p, out_, ROOM, 4.0 * view.cone, 80, other) ? other.far / ROOM : 1.0;
}

// The light that comes back from there.
float3 light(View* view, float2 at, Found f)
{
    if (f.far == NO_HIT) return lerp(0.030, 0.055, at.y / view.height);
    float3 way = way_of(view, at), n = f.normal;
    float key = max(dot(n, LAMP), 0.0) * f.lamp;
    float sky = 0.6 + 0.4 * n.z, eye = max(-dot(n, way), 0.0);
    float shine = pow(max(dot(n, normalize(LAMP - way)), 0.0), 60.0) * 0.4 * step(1.0e-6, key);
    return min(0.30 * (1.5 * key + f.open * (0.35 * sky + 0.25 * eye)) + shine, 4.0);
}

// How far all the rays of 8 x 8 pixels surely meet nothing, so none of them has to find out alone.
void clear_tile(uint2 id)
{
    View* view = told.view;
    uint many = (view.width + TILE - 1) / TILE;
    if (id.x >= many || id.y * TILE >= view.height) return;
    float3 way = way_of(view, (float2(id) + 0.5) * TILE);
    told.clear[id.y * many + id.x] = clear_way<0>(view.field, view.eye, way, 0.7072 * TILE * view.cone * 1.01);
}

// Whether a pixel starts again in this picture.
bool again(View* view, uint2 id, uint spot)
{
    return (view.what & AFRESH) != 0 || (view.what & CHANGED) != 0 && touched(view, float2(id) + 0.5, told.seen[spot]);
}

// Adds what ray k found to what the pixel knows.
void note(uint k, Found f, inout uint whose, inout float2 seen)
{
    if (k < 4) whose = (whose & ~(255u << (8 * k))) | (f.step << (8 * k));
    // below 0 once a ray has met nothing
    if (f.far == NO_HIT) seen.x = -abs(seen.x);
    else seen = float2(min(abs(seen.x), f.far) * (seen.x < 0.0 ? -1.0 : 1.0), max(seen.y, f.far));
}

void draw(uint2 id)
{
    View* view = told.view;
    if (id.x >= view.width || id.y >= view.height) return;
    uint spot = id.y * view.width + id.x;
    float4 sum = 0.0;
    float2 seen = float2(NO_HIT, 0.0);
    uint whose = 0xffffffff;
    if (!again(view, id, spot))
    {
        sum = told.sum[spot];
        if ((view.what & CHANGED) != 0 || sum.w >= view.enough) return;
        seen = told.seen[spot];
        whose = told.whose[spot];
    }
    for (uint i = 0; i < view.samples; i++)
    {
        // spread evenly over the pixel, however many there will be
        uint k = uint(sum.w);
        float2 at = float2(id) + spread(k);
        Found f = look(view, at);
        if (f.far != NO_HIT) look_round(view, at, k, f);
        sum += float4(light(view, at, f), 1.0);
        note(k, f, whose, seen);
    }
    told.sum[spot] = sum;
    told.whose[spot] = whose;
    told.seen[spot] = seen;
}

// A quicker picture for while things move, with one ray a pixel. It takes four steps, so the card always has many alike
// things to do: all pixels look (spots), one in four looks round (leaders), their neighbors take that over where they see
// the same face (others), and at last the leaders are lit too. Between the steps `sum` holds what was found, with a w no
// sum has.

static const uint WAITS = 0xffffffff;

void keep(uint spot, Found f)
{
    // the normal as a spot on an unfolded eight-sided die
    float3 n = f.normal / max(abs(f.normal.x) + abs(f.normal.y) + abs(f.normal.z), 1.0e-9);
    float2 o = n.z >= 0.0 ? n.xy : (1.0 - abs(n.yx)) * select(n.xy >= 0.0, 1.0, -1.0);
    uint2 q = uint2(round((o * 0.5 + 0.5) * 65535.0));
    uint rest = f.step | uint(f.lamp) << 8 | uint(round(f.open * 65535.0)) << 16;
    ((uint4*)told.sum)[spot] = uint4(asuint(f.far), q.x | q.y << 16, rest, WAITS);
}

bool kept(uint spot, out Found f)
{
    uint4 v = ((uint4*)told.sum)[spot];
    float2 o = float2(v.y & 0xffff, v.y >> 16) / 65535.0 * 2.0 - 1.0;
    float3 n = float3(o, 1.0 - abs(o.x) - abs(o.y));
    if (n.z < 0.0) n.xy = (1.0 - abs(n.yx)) * select(n.xy >= 0.0, 1.0, -1.0);
    f = { asfloat(v.x), normalize(n), v.z & 255, float(v.z >> 8 & 1), float(v.z >> 16) / 65535.0 };
    return v.w == WAITS;
}

void find(uint2 id)
{
    View* view = told.view;
    if (id.x >= view.width || id.y >= view.height) return;
    uint spot = id.y * view.width + id.x;
    if (!again(view, id, spot)) return;
    Found f = look(view, float2(id) + spread(0));
    float2 seen = float2(NO_HIT, 0.0);
    uint whose = 0xffffffff;
    note(0, f, whose, seen);
    told.whose[spot] = whose;
    told.seen[spot] = seen;
    keep(spot, f);
}

void lead(uint2 id)
{
    View* view = told.view;
    id *= 2;
    if (id.x >= view.width || id.y >= view.height) return;
    uint spot = id.y * view.width + id.x;
    Found f;
    if (!kept(spot, f) || f.far == NO_HIT) return;
    look_round(view, float2(id) + spread(0), 0, f);
    keep(spot, f);
}

void follow(uint2 id)
{
    View* view = told.view;
    if (id.x >= view.width || id.y >= view.height || all((id & 1) == 0)) return;
    uint spot = id.y * view.width + id.x;
    Found f;
    if (!kept(spot, f)) return;
    float2 at = float2(id) + spread(0);
    if (f.far != NO_HIT)
    {
        bool found = false;
        float3 p = at_of(view, at, f);
        for (uint i = 0; i < 4 && !found; i++)
        {
            uint2 to = (id & ~1u) + 2 * uint2(i & 1, i >> 1);
            if (any((id & 1) < uint2(i & 1, i >> 1)) || to.x >= view.width || to.y >= view.height) continue;
            Found o;
            found = kept(to.y * view.width + to.x, o) && o.far != NO_HIT && dot(o.normal, f.normal) > 0.98
                && abs(dot(f.normal, at_of(view, float2(to) + spread(0), o) - p)) < view.cone * f.far
                && (dot(o.normal, LAMP) > 0.0 || dot(f.normal, LAMP) <= 0.0);
            if (found) { f.lamp = o.lamp; f.open = o.open; }
        }
        if (!found) look_round(view, at, 0, f);
    }
    told.sum[spot] = float4(light(view, at, f), 1.0);
}

void lit(uint2 id)
{
    View* view = told.view;
    id *= 2;
    if (id.x >= view.width || id.y >= view.height) return;
    uint spot = id.y * view.width + id.x;
    Found f;
    if (kept(spot, f)) told.sum[spot] = float4(light(view, float2(id) + spread(0), f), 1.0);
}

// Each step as a program, and once more for the measuring run, which counts how often a picture works out the part's value.
void counted()
{
    InterlockedAdd(told.counted[0], looks);
    InterlockedAdd(told.counted[1], solids);
}
[shader("compute")] [numthreads(8, 8, 1)] void clear_tiles(uint3 id: SV_DispatchThreadID) { clear_tile(id.xy); }
[shader("compute")] [numthreads(8, 8, 1)] void trace(uint3 id: SV_DispatchThreadID) { draw(id.xy); }
[shader("compute")] [numthreads(8, 8, 1)] void spots(uint3 id: SV_DispatchThreadID) { find(id.xy); }
[shader("compute")] [numthreads(8, 8, 1)] void leaders(uint3 id: SV_DispatchThreadID) { lead(id.xy); }
[shader("compute")] [numthreads(8, 8, 1)] void others(uint3 id: SV_DispatchThreadID) { follow(id.xy); }
[shader("compute")] [numthreads(8, 8, 1)] void lights(uint3 id: SV_DispatchThreadID) { lit(id.xy); }
[shader("compute")] [numthreads(8, 8, 1)] void count_tiles(uint3 id: SV_DispatchThreadID) { clear_tile(id.xy); counted(); }
[shader("compute")] [numthreads(8, 8, 1)] void count_spots(uint3 id: SV_DispatchThreadID) { find(id.xy); counted(); }
[shader("compute")] [numthreads(8, 8, 1)] void count_leaders(uint3 id: SV_DispatchThreadID) { lead(id.xy); counted(); }
[shader("compute")] [numthreads(8, 8, 1)] void count_others(uint3 id: SV_DispatchThreadID) { follow(id.xy); counted(); }

struct Spot { float4 at: SV_Position; }

[shader("vertex")]
Spot whole(uint i: SV_VertexID)
{
    return { float4(i == 1 ? 3.0 : -1.0, i == 2 ? 3.0 : -1.0, 0.0, 1.0) };
}

[shader("fragment")]
float4 show(Spot spot): SV_Target
{
    uint2 at = uint2(spot.at.xy);
    uint i = at.y * told.view.width + at.x, whose = told.whose[i], known = clamp(uint(told.sum[i].w), 1u, 4u);
    float3 tint = 0.0;
    for (uint k = 0; k < known; k++)
    {
        int hit = int((whose >> (8 * k)) & 255);
        tint += hit == told.view.chosen ? float3(1.55, 1.0, 0.4) : hit == told.view.hover ? float3(1.2, 1.0, 0.73) : 1.0;
    }
    float3 c = told.sum[i].xyz / max(told.sum[i].w, 1.0) * tint / float(known);
    c = c * (1.0 + 0.12 * c) / (1.0 + 0.35 * c);
    return float4(select(c < 0.0031308, 12.92 * c, 1.055 * pow(max(c, 0.0), 1.0 / 2.4) - 0.055), 1.0);
}
