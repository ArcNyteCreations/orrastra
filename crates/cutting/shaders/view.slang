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
    uint before;                     // rays already in `sum`, from pictures of the same thing
    uint pad;
}

struct Told
{
    View* view;
    float4* sum;                     // the light of each pixel, added up over all its rays
    uint* whose;                     // the steps its first 4 rays hit, a byte each, 255 for none
    uint* counted;                   // for `count`: rays, values worked out, and solids for them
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

// The light that ray k of a pixel brings back, through `at` on screen, and the step it hit.
float3 light(View* view, float2 at, uint k, out uint step_)
{
    step_ = 255;
    float2 middle = 0.5 * float2(view.width, view.height);
    float3 way = normalize(view.ahead + view.right * (at.x - middle.x) + view.up * (middle.y - at.y));
    Hit hit;
    if (!march(view.field, view.eye, way, 1.0e5, view.cone, 400, hit)) return lerp(0.030, 0.055, at.y / view.height);
    step_ = hit.step;
    float3 n = hit.normal, p = view.eye + way * hit.far + n * (0.02 + 0.5 * view.cone * hit.far);
    float key = max(dot(n, LAMP), 0.0);
    Hit other;
    if (key > 0.0 && march(view.field, p, LAMP, 1.0e4, 4.0 * view.cone, 80, other)) key = 0.0;
    // how open the spot is: the first ray looks straight out of the surface, later ones all round
    float2 u = spread(k + 7);
    float3 side = normalize(cross(n, abs(n.x) < 0.8 ? float3(1.0, 0.0, 0.0) : float3(0.0, 1.0, 0.0)));
    float r = k == 0 ? 0.0 : sqrt(u.x), turn = 6.2831853 * u.y;
    float3 out_ = normalize(n * sqrt(1.0 - r * r) + side * (r * cos(turn)) + cross(n, side) * (r * sin(turn)));
    float open = march(view.field, p, out_, ROOM, 4.0 * view.cone, 80, other) ? other.far / ROOM : 1.0;
    float sky = 0.6 + 0.4 * n.z, eye = max(-dot(n, way), 0.0);
    float shine = pow(max(dot(n, normalize(LAMP - way)), 0.0), 60.0) * 0.4 * step(1.0e-6, key);
    return 0.30 * (1.5 * key + open * (0.35 * sky + 0.25 * eye)) + shine;
}

[shader("compute")] [numthreads(8, 8, 1)]
void trace(uint3 id: SV_DispatchThreadID)
{
    View* view = told.view;
    if (id.x >= view.width || id.y >= view.height) return;
    uint spot = id.y * view.width + id.x;
    float3 all_ = 0.0;
    uint whose = view.before == 0 ? 0xffffffff : told.whose[spot];
    for (uint i = 0; i < view.samples; i++)
    {
        // spread evenly over the pixel, however many there will be
        uint k = view.before + i;
        uint hit;
        all_ += min(light(view, float2(id.xy) + spread(k), k, hit), 4.0);
        if (k < 4) whose = (whose & ~(255u << (8 * k))) | (hit << (8 * k));
    }
    told.whose[spot] = whose;
    float4* sum = told.sum + spot;
    float4 old = view.before == 0 ? float4(0.0) : *sum;
    *sum = old + float4(all_, float(view.samples));
}

// For the measuring run: how often one picture works out the part's value.
[shader("compute")] [numthreads(8, 8, 1)]
void count(uint3 id: SV_DispatchThreadID)
{
    View* view = told.view;
    if (id.x >= view.width || id.y >= view.height) return;
    uint hit;
    float3 seen = light(view, float2(id.xy) + spread(0), 0, hit);
    if (seen.x < 0.0) return;        // never, but it keeps the light worked out
    InterlockedAdd(told.counted[0], rays);
    InterlockedAdd(told.counted[1], looks);
    InterlockedAdd(told.counted[2], solids);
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
