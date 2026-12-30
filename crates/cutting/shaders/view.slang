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
static const uint QUARTER = 4;       // one pixel in four looks for shadows

struct Told
{
    View* view;
    float4* sum;                     // the light of each pixel, added up over all its rays
    uint* whose;                     // the steps its first 4 rays hit, a byte each, 255 for none
    float2* seen;                    // the nearest and the farthest spot its rays met; the first below 0 if one met none
    uint* counted;                   // for `count`: values worked out, and solids for them
}
[[vk::push_constant]] Told told;

[shader("compute")] [numthreads(4, 4, 4)]
void sort(uint3 id: SV_DispatchThreadID)
{
    if (all(id < told.view.field.count)) sort_cell(told.view.field, id);
}

static const float3 LAMP = normalize(float3(-0.45, -0.55, 0.85));

static const float ROOM = 40.0;      // nothing farther away than this darkens a spot

float2 spread(uint k) { return frac(0.5 + float(k) * float2(0.75487767, 0.56984029)); }

// What one ray of a pixel found.
struct Found
{
    float3 at, normal;               // a little off the surface, and which way that faces
    float far;                       // along the ray; no_hit in the open
    uint step;
    float lamp, open;                // whether the lamp shines there (below 0: not looked), and how open the spot is
    bool now;                        // found in this picture
}
static const float NO_HIT = 1.0e9;
groupshared Found found[64];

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

void look(View* view, float2 at, uint k, inout Found f)
{
    float3 way = way_of(view, at);
    Hit hit;
    f.now = true;
    f.far = NO_HIT;
    f.step = 255;
    if (!march(view.field, view.eye, way, 1.0e5, view.cone, 400, hit)) return;
    f.far = hit.far;
    f.step = hit.step;
    f.normal = hit.normal;
    f.at = view.eye + way * hit.far + hit.normal * (0.02 + 0.5 * view.cone * hit.far);
}

// The rays from the spot that was found: to the lamp, and one for how open it is.
void look_round(View* view, uint k, inout Found f)
{
    float3 n = f.normal;
    Hit other;
    f.lamp = dot(n, LAMP) <= 0.0 ? -1.0 : march(view.field, f.at, LAMP, 1.0e4, 4.0 * view.cone, 80, other) ? 0.0 : 1.0;
    // how open the spot is: the first ray looks straight out of the surface, later ones all round
    float2 u = spread(k + 7);
    float3 side = normalize(cross(n, abs(n.x) < 0.8 ? float3(1.0, 0.0, 0.0) : float3(0.0, 1.0, 0.0)));
    float r = k == 0 ? 0.0 : sqrt(u.x), turn = 6.2831853 * u.y;
    float3 out_ = normalize(n * sqrt(1.0 - r * r) + side * (r * cos(turn)) + cross(n, side) * (r * sin(turn)));
    f.open = march(view.field, f.at, out_, ROOM, 4.0 * view.cone, 80, other) ? other.far / ROOM : 1.0;
}

// The light that comes back from there.
float3 light(View* view, float2 at, Found f)
{
    if (f.far == NO_HIT) return lerp(0.030, 0.055, at.y / view.height);
    float3 way = way_of(view, at), n = f.normal;
    float key = max(dot(n, LAMP), 0.0) * max(f.lamp, 0.0);
    float sky = 0.6 + 0.4 * n.z, eye = max(-dot(n, way), 0.0);
    float shine = pow(max(dot(n, normalize(LAMP - way)), 0.0), 60.0) * 0.4 * step(1.0e-6, key);
    return 0.30 * (1.5 * key + f.open * (0.35 * sky + 0.25 * eye)) + shine;
}

void draw(uint2 id, uint me)
{
    View* view = told.view;
    bool inside = id.x < view.width && id.y < view.height;
    uint spot = id.y * view.width + id.x;
    float4 sum = 0.0;
    float2 seen = float2(NO_HIT, 0.0);
    uint whose = 0xffffffff;
    bool mine = inside;
    if (inside && (view.what & AFRESH) == 0)
    {
        bool again = (view.what & CHANGED) != 0 && touched(view, float2(id) + 0.5, told.seen[spot]);
        mine = again || (view.what & CHANGED) == 0 && told.sum[spot].w < view.enough;
        if (mine && !again) { sum = told.sum[spot]; seen = told.seen[spot]; whose = told.whose[spot]; }
    }
    uint first = uint(sum.w);
    for (uint i = 0; i < view.samples; i++)
    {
        // spread evenly over the pixel, however many there will be
        uint k = first + i;
        float2 at = float2(id) + spread(k);
        Found f = {};
        if (mine) look(view, at, k, f);
        // One pixel in four looks round, and its neighbors take that over where they see the same face.
        bool leads = (view.what & QUARTER) == 0 || ((id.x | id.y) & 1) == 0;
        bool hit = mine && f.far != NO_HIT;
        if (hit && leads) look_round(view, k, f);
        if ((view.what & QUARTER) != 0)
        {
            found[me] = f;
            GroupMemoryBarrierWithGroupSync();
            if (hit && !leads)
            {
                Found o = found[me & ~9u];
                bool same = o.now && o.far != NO_HIT && dot(o.normal, f.normal) > 0.98
                    && abs(dot(f.normal, o.at - f.at)) < view.cone * f.far && (o.lamp >= 0.0 || dot(f.normal, LAMP) <= 0.0);
                if (same) { f.lamp = o.lamp; f.open = o.open; }
                else look_round(view, k, f);
            }
            GroupMemoryBarrierWithGroupSync();
        }
        if (!mine) continue;
        sum += float4(min(light(view, at, f), 4.0), 1.0);
        if (k < 4) whose = (whose & ~(255u << (8 * k))) | (f.step << (8 * k));
        // below 0 once a ray has met nothing
        if (f.far == NO_HIT) seen.x = -abs(seen.x);
        else seen = float2(min(abs(seen.x), f.far) * (seen.x < 0.0 ? -1.0 : 1.0), max(seen.y, f.far));
    }
    if (!mine) return;
    told.sum[spot] = sum;
    told.whose[spot] = whose;
    told.seen[spot] = seen;
}

[shader("compute")] [numthreads(8, 8, 1)]
void trace(uint3 id: SV_DispatchThreadID, uint me: SV_GroupIndex) { draw(id.xy, me); }

// The same for the measuring run, which counts how often one picture works out the part's value.
[shader("compute")] [numthreads(8, 8, 1)]
void count(uint3 id: SV_DispatchThreadID, uint me: SV_GroupIndex)
{
    draw(id.xy, me);
    InterlockedAdd(told.counted[0], looks);
    InterlockedAdd(told.counted[1], solids);
}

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
