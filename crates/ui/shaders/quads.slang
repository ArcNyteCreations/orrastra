// SPDX-License-Identifier: GPL-3.0-or-later
// Everything a window shows is one of these, drawn in order: boxes, shadows, letters, pictures and lines (src/draw.rs).
import table;

struct Quad
{
    float4 rect;                // corner and size
    float4 clip;                // seen only between these two corners
    float4 uv;                  // letters: place in the atlas, in pixels. Pictures: the part shown, 0 to 1. Lines: both ends
    uint color, other;          // other: what a box fades to at its bottom
    uint border;
    uint kind;
    float radius, edge;         // edge: a border's width, a shadow's softness, half a line's width
    uint image; uint fixed_;    // fixed: src/draw.rs has seen to it
};
static const uint BOX = 0, SHADOW = 1, LETTER = 2, PICTURE = 3, LINE = 4;

struct Told
{
    Quad* quads;
    float2 whole;
    float2 at; float zoom;      // where the quads' own coordinates lie in the picture
    uint atlas; float2 atlas_size;
};
[[vk::push_constant]] Told told;

struct Corner
{
    float4 at: SV_Position;
    float2 p;
    nointerpolation uint quad;
};

float4 unpack(uint c) { return float4(c & 255, (c >> 8) & 255, (c >> 16) & 255, c >> 24) / 255.0; }

[shader("vertex")]
Corner corner(uint i: SV_VertexID, uint n: SV_InstanceID)
{
    Quad* q = told.quads + n;
    float2 c = float2[](float2(0, 0), float2(1, 0), float2(0, 1), float2(0, 1), float2(1, 0), float2(1, 1))[i];
    float2 p;
    if (q.kind == LINE)
    {
        float2 a = q.uv.xy, b = q.uv.zw, way = b - a;
        float long_ = length(way), out_ = max(q.edge, 0.5 / told.zoom) + 1.0 / told.zoom;
        way = long_ > 1e-4 ? way / long_ : float2(1, 0);
        p = lerp(a - way * out_, b + way * out_, c.x) + float2(-way.y, way.x) * out_ * (c.y * 2 - 1);
    }
    else
    {
        float more = q.kind == SHADOW ? q.edge * 1.5 : 0.0;
        p = clamp(lerp(q.rect.xy - more, q.rect.xy + q.rect.zw + more, c), q.clip.xy, q.clip.zw);
    }
    Corner o;
    o.p = p;
    o.quad = n;
    o.at = float4((p * told.zoom + told.at) / told.whole * 2 - 1, 0, 1);
    return o;
}

// How far p is outside a box with round corners, around the box's middle.
float outside(float2 p, float2 half_, float r)
{
    float2 d = abs(p) - half_ + r;
    return length(max(d, 0)) + min(max(d.x, d.y), 0) - r;
}

[shader("fragment")]
float4 color(Corner i): SV_Target
{
    Quad* q = told.quads + i.quad;
    float4 c = unpack(q.color);
    float seen;
    switch (q.kind)
    {
    case LETTER:
    {
        float2 at = (q.uv.xy + (i.p - q.rect.xy) / q.rect.zw * q.uv.zw) / told.atlas_size;
        seen = look(told.atlas, at).r;
        break;
    }
    case LINE:
    {
        if (any(i.p < q.clip.xy) || any(i.p > q.clip.zw)) discard;
        float2 a = q.uv.xy, way = q.uv.zw - a, p = i.p - a;
        float d = length(p - way * saturate(dot(p, way) / max(dot(way, way), 1e-6)));
        seen = saturate((max(q.edge, 0.5 / told.zoom) - d) * told.zoom + 0.5);
        break;
    }
    case SHADOW:
    {
        float d = outside(i.p - q.rect.xy - q.rect.zw * 0.5, q.rect.zw * 0.5, q.radius);
        seen = pow(saturate(0.5 - d / (3.0 * q.edge)), 2);
        break;
    }
    default:
    {
        float2 p = i.p - q.rect.xy;
        float r = min(q.radius, 0.5 * min(q.rect.z, q.rect.w));
        float d = outside(p - q.rect.zw * 0.5, q.rect.zw * 0.5, r) * told.zoom;
        if (q.kind == PICTURE)
            c *= look(q.image, q.uv.xy + p / q.rect.zw * q.uv.zw);
        else
            c = lerp(c, unpack(q.other), saturate(p.y / q.rect.w));
        seen = r > 0 ? saturate(0.5 - d) : 1.0;
        if (q.edge > 0)
        {
            float4 b = unpack(q.border);
            float in_ = saturate(0.5 - (d + max(q.edge * told.zoom, 1.0)));
            // the border lies over the box, and both fade out together at the rim
            c = float4(c.rgb * c.a, c.a);
            c = lerp(float4(b.rgb * b.a, b.a) + c * (1 - b.a), c, in_);
            return c * seen;
        }
    }
    }
    float a = c.a * seen;
    return float4(c.rgb * a, a);
}
