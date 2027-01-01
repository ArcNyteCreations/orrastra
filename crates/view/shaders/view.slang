// SPDX-License-Identifier: GPL-3.0-or-later
// Many recipes in one picture. Each object's box is drawn, and every pixel of it follows its ray through the recipe. All
// lengths are millimeters from the eye.
import table;
import field;

struct Thing
{
    Field field;                // or, for a cone or a torus, only its one step: see Round; for triangles, see MeshPoint
    float3 at; uint color;
    float3 low; uint flags;     // for triangles: where their points stand before a copy of them is placed
    float3 high; float unit;    // the recipe's own, in millimeters
    float4 turn[3], back[3];    // from the shape's space to the world and back, by rows; turn[0].w: the least that is left of
                                // a length on the way back
};
static const uint PICKED = 1, ROUND = 2, ACTIVE = 4, HOVER = 8;

float3 by(float4 m[3], float3 v) { return float3(dot(m[0].xyz, v), dot(m[1].xyz, v), dot(m[2].xyz, v)); }

struct Round { float4 x, y, z, numbers; };

struct View
{
    float3 right; float aspect;
    float3 up; float spread;    // half the picture's height at distance 1; without perspective, half of it everywhere
    float3 back; uint flat_;
    float2 size; float before;  // without perspective, rays start this far before the eye
    uint grid;                  // 1: the grid, 2: the axes, 4: it stands behind everything; 8: `marks` was drawn;
                                // 16: stripes on the shapes; 32: the two sides of faces in two colors
    float3 ground; float major; // the grid's origin from the eye, and from one strong line to the next
    uint from, to;              // pictures of `finish`
    uint most, rough;           // when the rough picture took more steps of the clock than this, it is all there is
    uint* clock;                // when it began and when it was done, 64 bits each; 0: there is no rough picture
    float clear;                // how much comes through a shape that is seen through
    uint marks;                 // see `color_mark`
    float2 shift;               // the picture is taken so far beside, in pixels: see `mean`
    float share, hover_share;   // how much of `mean` this picture is, and its line around what a click would pick
    uint mean;                  // the light of all pictures of this view at rest, each with another `shift`; alpha: how much
    uint rendered;              // of a pixel that line covers. ALONE: there is only this one picture
    uint2 rendered_size;        // `rendered`: what the picture engine makes of the view, ALONE without one
};
static const uint ALONE = 0xffffffff; // every smaller number can be an image, 0 as well
// The rough picture has this much fewer pixels each way.
static const int ROUGH = 3;

bool too_long(View* v) { return (uint64_t)v.clock != 0 && v.clock[2] - v.clock[0] > v.most; }

struct Told { View* view; Thing* things; Field field; };
[[vk::push_constant]] Told told;

static const float NEAR = 1.0e-3;

// Without perspective `cone` is how wide a pixel is, the same everywhere, and rays start at the eye and go back from it too.
struct Ray { float3 from, way; float cone; };

Ray ray(float2 pixel)
{
    View* v = told.view;
    float2 p = ((pixel + v.shift) / v.size * 2 - 1) * float2(v.aspect, -1) * v.spread;
    float3 side = v.right * p.x + v.up * p.y;
    if (v.flat_ != 0) return { side, -v.back, 2 * v.spread / v.size.y };
    return { float3(0), normalize(side - v.back), 2 * v.spread / v.size.y };
}

// Where two things have a face in the same place, as a piece has with the part it was cut from, what is picked is seen: it counts as so
// many pixels nearer.
static const float WINS = 1;

float nearer(uint flags)
{
    return (flags & PICKED) != 0 ? WINS * 2 * told.view.spread / told.view.size.y : 0;
}

// 1 at the eye, 0 infinitely far.
float depth(float ahead, uint flags)
{
    return NEAR / (told.view.flat_ != 0 ? ahead + told.view.before - nearer(flags) : ahead * (1 - nearer(flags)));
}

[shader("compute")] [numthreads(4, 4, 4)]
void sort(uint3 id: SV_DispatchThreadID)
{
    if (all(id < told.field.count)) sort_cell<0>(told.field, id);
}
// What ends in `_bevel` is for recipes with a bevel in them.
[shader("compute")] [numthreads(4, 4, 4)]
void sort_bevel(uint3 id: SV_DispatchThreadID)
{
    if (all(id < told.field.count)) sort_cell<1>(told.field, id);
}

// Where a point is in the picture.
float4 on_picture(float3 p, uint flags)
{
    View* v = told.view;
    float x = dot(p, v.right), y = dot(p, v.up), ahead = -dot(p, v.back);
    // without perspective a corner can lie behind where the picture begins, and must not take its whole side with it
    float4 at = v.flat_ != 0 ? float4(0, 0, NEAR / max(ahead + v.before - nearer(flags), NEAR), 1)
                             : float4(0, 0, NEAR / (1 - nearer(flags)), ahead);
    at.xy = float2(x / v.aspect, -y) / v.spread - v.shift * 2 / v.size * at.w;
    return at;
}

struct Corner { float4 at: SV_Position; nointerpolation uint thing; };

Corner place(uint i, uint n, bool near)
{
    Thing* t = told.things + n;
    View* v = told.view;
    uint side = i / 6, axis = side % 3;
    float out_ = side < 3 ? -1 : 1;
    float2 c = float2[](float2(0, 0), float2(1, 0), float2(0, 1), float2(0, 1), float2(1, 0), float2(1, 1))[i % 6];
    // half a millimeter around it, whatever its scale is
    float4 m[3] = t.turn;
    float3 slack = 0.5 / float3(length(float3(m[0].x, m[1].x, m[2].x)), length(float3(m[0].y, m[1].y, m[2].y)),
                                length(float3(m[0].z, m[1].z, m[2].z)));
    float3 low = t.low - slack, high = t.high + slack, p;
    p[axis] = side < 3 ? low[axis] : high[axis];
    p[(axis + 1) % 3] = lerp(low[(axis + 1) % 3], high[(axis + 1) % 3], c.x);
    p[(axis + 2) % 3] = lerp(low[(axis + 2) % 3], high[(axis + 2) % 3], c.y);
    // seen from the shape's own space, so a mirrored one needs nothing special
    float3 eye = by(t.back, v.flat_ != 0 ? v.back : -t.at);
    bool faces = (v.flat_ != 0 ? eye[axis] : eye[axis] - p[axis]) * out_ > 0;
    p = t.at + by(t.turn, p);
    return { faces != near || too_long(v) ? float4(0, 0, 0, 1) : on_picture(p, t.flags), n };
}

[shader("vertex")]
Corner corner(uint i: SV_VertexID, uint n: SV_InstanceID) { return place(i, n, true); }
[shader("vertex")]
Corner corner_inside(uint i: SV_VertexID, uint n: SV_InstanceID) { return place(i, n, false); }

float round_value(Round* r, float3 p)
{
    p = float3(dot(p, r.x.xyz), dot(p, r.y.xyz), dot(p, r.z.xyz));
    float2 q = float2(length(p.xy), p.z);
    float a = r.numbers.x, b = r.numbers.y, h = r.numbers.z;
    if (r.numbers.w > 1.5) return length(float2(q.x - a, q.y)) - b;
    float2 k1 = float2(b, h), k2 = float2(b - a, 2 * h);
    float2 ca = float2(q.x - min(q.x, q.y < 0 ? a : b), abs(q.y) - h);
    float2 cb = q - k1 + k2 * saturate(dot(k1 - q, k2) / dot(k2, k2));
    return (cb.x < 0 && ca.y < 0 ? -1 : 1) * sqrt(min(dot(ca, ca), dot(cb, cb)));
}

bool round_hit(Round* r, float3 from, float3 way, float cone, float reach, out Hit hit)
{
    hit = {};
    float far = max(0.0, dot(-from, way) - reach), leave = dot(-from, way) + reach;
    for (int i = 0; i < 200 && far < leave; i++)
    {
        float3 p = from + way * far;
        float d = round_value(r, p);
        if (d < max(1e-3, 0.1 * cone * far))
        {
            float2 k = float2(1, -1) * 0.05;
            hit.far = far;
            hit.normal = normalize(k.xyy * round_value(r, p + k.xyy) + k.yyx * round_value(r, p + k.yyx)
                                   + k.yxy * round_value(r, p + k.yxy) + k.xxx * round_value(r, p + k.xxx));
            return true;
        }
        far += d;
    }
    return false;
}

// What is around it, as the picture's alpha tells `finish`.
float mark(uint flags)
{
    if ((flags & HOVER) != 0) return 0.75;
    if ((flags & PICKED) == 0) return 1.0;
    return (flags & ACTIVE) != 0 ? 0.25 : 0.5;
}

float3 own_color(Thing* t) { return float3(t.color & 255, (t.color >> 8) & 255, (t.color >> 16) & 255) / 255; }

// The color of a thing where its surface faces this way.
float4 lit(Thing* t, float3 normal, float3 own)
{
    View* v = told.view;
    // As a studio in front of the camera: one light from the upper left, a soft one from the right, and sky from above.
    float3 n = float3(dot(normal, v.right), dot(normal, v.up), dot(normal, v.back));
    float light = 0.30 + 0.52 * saturate(dot(n, normalize(float3(-0.4, 0.75, 0.55))))
                + 0.16 * saturate(dot(n, normalize(float3(0.8, 0.1, 0.5)))) + 0.10 * saturate(normal.z);
    return float4(sqrt(saturate(own * light)), mark(t.flags));
}

// The same on a shape that is seen along `way`, with what is to be seen of its surface.
float4 surface(Thing* t, float3 normal, float3 way, bool front)
{
    View* v = told.view;
    float3 own = own_color(t);
    if ((v.grid & 32) != 0) own = front ? float3(0.25, 0.42, 0.85) : float3(0.85, 0.2, 0.15);
    if ((v.grid & 16) == 0) return lit(t, normal, own);
    // As a tunnel of lamps around the camera is mirrored in it: a kink breaks the lines, a bend that jumps gives them a corner.
    float3 away = reflect(way, normal);
    float2 beside = float2(dot(away, v.right), dot(away, v.up));
    float stripe = smoothstep(0.35, 0.65, 0.5 + 0.5 * sin(12 * atan2(beside.y, beside.x)));
    return lit(t, normal, own * lerp(0.5, lerp(0.05, 1.3, stripe), saturate(length(beside) * 8))); // all of them meet in the middle
}

struct Seen { float4 color; float depth; float facing; };

Seen see<let BEVELS: int>(Corner c)
{
    Thing* t = told.things + c.thing;
    Ray r = ray(c.at.xy);
    Hit hit;
    // From where the ray comes into the box, in the recipe's own unit: far from 0 a card's numbers are too rough.
    float3 way = by(t.back, r.way), from = by(t.back, r.from - t.at);
    float scale = length(way); // of lengths along this ray
    way /= scale;
    r.cone *= min(1.0, t.turn[0].w / scale);
    way = select(abs(way) < 1.0e-9, float3(1.0e-9), way);
    float3 a = (t.low - from) / way, b = (t.high - from) / way, n0 = min(a, b);
    bool flat_ = told.view.flat_ != 0;
    float enter = max(flat_ ? -told.view.before * scale : 0.0, max(n0.x, max(n0.y, n0.z)));
    float start = enter / t.unit - 2000.0, cone = r.cone * scale / 2000.0 / t.unit;
    if (!flat_)
    {
        start = max(0.0, start);
        cone = r.cone * enter / max(enter - start * t.unit, 1.0e-3);
    }
    from = from / t.unit + way * start;
    bool met = (t.flags & ROUND) != 0
        ? round_hit((Round*)t.field.steps, from, way, cone, length(t.high) / t.unit, hit)
        : march<BEVELS>(t.field, from, way, 1.0e9, cone, 400, hit);
    if (!met) discard;
    hit.far = (hit.far + start) * t.unit / scale;
    float3 up = hit.normal;
    hit.normal = normalize(t.back[0].xyz * up.x + t.back[1].xyz * up.y + t.back[2].xyz * up.z);
    Seen s;
    s.color = surface(t, hit.normal, r.way, true);
    s.depth = depth(-dot(r.from + r.way * hit.far, told.view.back), t.flags);
    s.facing = abs(dot(hit.normal, r.way));
    return s;
}

[shader("fragment")]
float4 color(Corner c, out float d: SV_DepthLessEqual): SV_Target { Seen s = see<0>(c); d = s.depth; return s.color; }
[shader("fragment")]
float4 color_inside(Corner c, out float d: SV_Depth): SV_Target { Seen s = see<0>(c); d = s.depth; return s.color; }
[shader("fragment")]
float4 color_bevel(Corner c, out float d: SV_DepthLessEqual): SV_Target { Seen s = see<1>(c); d = s.depth; return s.color; }
[shader("fragment")]
float4 color_inside_bevel(Corner c, out float d: SV_Depth): SV_Target { Seen s = see<1>(c); d = s.depth; return s.color; }

// Whether a click would pick it here, or it is picked and something else is in front of it.
bool marks(float2 at, uint thing)
{
    float there = images[told.view.from][int2(at)].a;
    return !too_long(told.view) && abs(there - mark(told.things[thing].flags)) >= 0.1;
}

[shader("fragment")]
float4 color_mark(Corner c): SV_Target
{
    if (!marks(c.at.xy, c.thing)) discard; // it is seen, which costs nothing to find out
    return see<0>(c).color;
}
[shader("fragment")]
float4 color_mark_bevel(Corner c): SV_Target
{
    if (!marks(c.at.xy, c.thing)) discard;
    return see<1>(c).color;
}

// Seen through: thin where it faces the eye, thicker along its outline.
float4 thin(float4 color, float facing)
{
    float much = clamp(1 - told.view.clear * lerp(0.7, 1.5, facing), 0.05, 0.95);
    if (color.a < 0.9) color.rgb = lerp(color.rgb, color.a < 0.4 ? float3(1) : float3(1, 0.7, 0.24), 0.5);
    return float4(color.rgb * much, much);
}

[shader("fragment")]
float4 color_thin(Corner c): SV_Target { Seen s = see<0>(c); return thin(s.color, s.facing); }
[shader("fragment")]
float4 color_thin_bevel(Corner c): SV_Target { Seen s = see<1>(c); return thin(s.color, s.facing); }

// Meshes. `field.steps` are their points, `field.cells` for each corner which point it is.
struct MeshPoint { float3 at; uint normal; }; // the normal on an octahedron, unfolded into a square; 0x80008000: none
struct MeshCorner { float4 at: SV_Position; float3 from; float3 normal; nointerpolation uint thing; nointerpolation bool mirrored; };

// One of a crowd: how it is turned and sized, by rows, and at their ends where it stands from the middle of all.
struct Spot { float4 rows[3]; };

// A mesh is drawn for many things, or for one that has a crowd of it: `told.field.steps`.
bool crowded() { return told.field.steps != nullptr; }
uint thing_of(uint n) { return crowded() ? 0 : n; }

MeshPoint* mesh_point(uint n, uint corner)
{
    Thing* t = told.things + thing_of(n);
    return (MeshPoint*)t.field.steps + ((uint*)t.field.cells)[corner];
}

// Where a point is, from the eye.
float3 mesh_place(uint n, MeshPoint* point)
{
    Thing* t = told.things + thing_of(n);
    float3 p = point.at * t.unit + t.low;
    if (crowded())
    {
        Spot* s = (Spot*)told.field.steps + n;
        p = float3(dot(s.rows[0].xyz, p), dot(s.rows[1].xyz, p), dot(s.rows[2].xyz, p))
          + float3(s.rows[0].w, s.rows[1].w, s.rows[2].w);
    }
    return t.at + by(t.turn, p);
}

[shader("vertex")]
MeshCorner mesh_corner(uint i: SV_VertexID, uint n: SV_InstanceID)
{
    Thing* t = told.things + thing_of(n);
    MeshPoint* p = mesh_point(n, i);
    MeshCorner o;
    o.from = mesh_place(n, p);
    o.at = too_long(told.view) ? float4(0, 0, 0, 1) : on_picture(o.from, t.flags);
    float2 e = float2(int2(p.normal << 16, p.normal) >> 16) / 32767;
    float3 up = float3(e, 1 - abs(e.x) - abs(e.y));
    if (up.z < 0) up.xy = (1 - abs(up.yx)) * select(up.xy >= 0, float2(1), float2(-1));
    bool mirrored = dot(cross(t.turn[0].xyz, t.turn[1].xyz), t.turn[2].xyz) < 0;
    if (crowded())
    {
        Spot* s = (Spot*)told.field.steps + n;
        float3 a = s.rows[0].xyz, b = s.rows[1].xyz, c = s.rows[2].xyz;
        mirrored = mirrored != (dot(cross(a, b), c) < 0);
        up = float3(dot(cross(b, c), up), dot(cross(c, a), up), dot(cross(a, b), up));
        up /= max(max(abs(up.x), max(abs(up.y), abs(up.z))), 1.0e-30);
    }
    o.normal = p.normal == 0x80008000 ? float3(0) : t.back[0].xyz * up.x + t.back[1].xyz * up.y + t.back[2].xyz * up.z;
    o.thing = thing_of(n);
    o.mirrored = mirrored;
    return o;
}

Seen mesh_seen(MeshCorner c, bool front)
{
    View* v = told.view;
    if (v.flat_ != 0 && -dot(c.from, v.back) < -v.before) discard; // before where the picture begins
    float3 side = cross(ddx(c.from), ddy(c.from)), eye = v.flat_ != 0 ? v.back : -c.from;
    float3 normal = all(c.normal == 0) ? side : c.normal; // flat, or smooth
    // both sides are seen, each lit as if it were the front
    if (dot(side, eye) < 0) side = -side;
    if (dot(normal, side) < 0) normal = -normal;
    normal = normalize(normal);
    // Without perspective the card's own depth is too near inside a triangle: it goes straight from corner to corner.
    Thing* t = told.things + c.thing;
    return { surface(t, normal, -normalize(eye), front != c.mirrored), depth(-dot(c.from, v.back), t.flags), abs(dot(normal, normalize(eye))) };
}

[shader("fragment")]
float4 mesh_color(MeshCorner c, bool front: SV_IsFrontFace, out float d: SV_DepthLessEqual): SV_Target { Seen s = mesh_seen(c, front); d = s.depth; return s.color; }

[shader("fragment")]
float4 mesh_thin(MeshCorner c, bool front: SV_IsFrontFace): SV_Target { Seen s = mesh_seen(c, front); return thin(s.color, s.facing); }

[shader("fragment")]
float4 mesh_mark(MeshCorner c, bool front: SV_IsFrontFace): SV_Target
{
    if (!marks(c.at.xy, c.thing)) discard;
    return mesh_seen(c, front).color;
}

// Lines and dots are as wide wherever they are: two triangles each that face the eye.
struct WireCorner { float4 at: SV_Position; float ahead; nointerpolation uint thing; };

// Half as wide, in pixels.
float wire() { return max(1.0, told.view.size.y / 1400); }

// `off` pixels beside a place, and as much nearer, so that a line or a dot on a surface isn't half in it.
WireCorner beside(float3 p, float2 off, uint n)
{
    View* v = told.view;
    float ahead = -dot(p, v.back) + (v.flat_ != 0 ? v.before : 0);
    float wide = length(off) * 2 * v.spread / v.size.y * (v.flat_ != 0 ? 1 : ahead);
    float3 near = p + v.back * min(wide, 0.5 * max(ahead, 0));
    uint flags = told.things[thing_of(n)].flags;
    float4 at = on_picture(near, flags);
    float4 here = on_picture(p, flags);
    // it stands where it stood
    at.xy = here.xy / here.w * at.w + off * float2(2, -2) / v.size * at.w;
    WireCorner o;
    o.at = at;
    o.ahead = -dot(near, v.back);
    o.thing = thing_of(n);
    return o;
}

static const float2 ENDS[6] = { float2(0, 0), float2(1, 0), float2(0, 1), float2(0, 1), float2(1, 0), float2(1, 1) };

[shader("vertex")]
WireCorner line_corner(uint i: SV_VertexID, uint n: SV_InstanceID)
{
    View* v = told.view;
    if (too_long(v)) return { float4(0, 0, 0, 1), 0, 0 };
    float3 a = mesh_place(n, mesh_point(n, i / 6 * 2)), b = mesh_place(n, mesh_point(n, i / 6 * 2 + 1));
    if (v.flat_ == 0)
    {
        // what is behind the eye is cut off
        float x = -dot(a, v.back), y = -dot(b, v.back), least = 2 * NEAR;
        if (x < least && y < least) return { float4(0, 0, 0, 1), 0, 0 };
        if (x < least) a = lerp(a, b, (least - x) / (y - x));
        if (y < least) b = lerp(b, a, (least - y) / (x - y));
    }
    float2 c = ENDS[i % 6];
    float4 from = on_picture(a, 0), to = on_picture(b, 0);
    float2 way = (to.xy / to.w - from.xy / from.w) * v.size * float2(1, -1);
    way = dot(way, way) > 1.0e-12 ? normalize(way) : float2(1, 0);
    // a little over its ends, so there is no gap where a curve bends
    float2 off = way * (c.x * 2 - 1) + float2(-way.y, way.x) * (c.y * 2 - 1);
    return beside(c.x == 0 ? a : b, off * wire(), n);
}

[shader("vertex")]
WireCorner dot_corner(uint i: SV_VertexID, uint n: SV_InstanceID)
{
    float3 p = mesh_place(n, mesh_point(n, i / 6));
    bool behind = told.view.flat_ == 0 && -dot(p, told.view.back) < 2 * NEAR;
    if (behind || too_long(told.view)) return { float4(0, 0, 0, 1), 0, 0 };
    return beside(p, (ENDS[i % 6] * 2 - 1) * 1.5 * wire(), n);
}

float4 wire_lit(WireCorner c)
{
    // brighter than any side of a surface of the same color, so they show on it
    View* v = told.view;
    float4 color = lit(told.things + c.thing, normalize(v.up + v.back), own_color(told.things + c.thing));
    return float4(lerp(color.rgb, float3(1), 0.6), color.a);
}

[shader("fragment")]
float4 wire_color(WireCorner c, out float d: SV_DepthLessEqual): SV_Target { d = depth(c.ahead, told.things[c.thing].flags); return wire_lit(c); }

[shader("fragment")]
float4 wire_thin(WireCorner c): SV_Target { return thin(wire_lit(c), 0); }

[shader("fragment")]
float4 wire_mark(WireCorner c): SV_Target
{
    if (!marks(c.at.xy, c.thing)) discard;
    return wire_lit(c);
}

// Behind everything: the gray of the old view, and the ground's lines.
[shader("vertex")]
float4 whole(uint i: SV_VertexID): SV_Position
{
    if (too_long(told.view)) return float4(0, 0, 0, 1);
    return float4(i == 1 ? 3 : -1, i == 2 ? 3 : -1, 1.0e-30, 1);
}

// How much of a pixel lines at each whole number cover, for lines one pixel wide. They fade once they get dense.
float lines(float2 p, float2 wide)
{
    float2 near = abs(p - round(p)) / max(wide, 1e-6);
    float2 seen = saturate(1.0 - near) * saturate(1.0 - wide * 6.0);
    return max(seen.x, seen.y);
}

// Alpha where there is nothing but these.
static const float NOTHING = 0.9;

// The grid and the axes over a color.
float3 ground(float2 at, float3 color)
{
    View* v = told.view;
    if ((v.grid & 3) == 0) return color;
    Ray r = ray(at - v.shift); // these lines are smooth by themselves
    float3 across = float3(0.62, 0.27, 0.31), along = float3(0.36, 0.52, 0.18), z = float3(0.2, 0.42, 0.7);
    float upright = 0;
    if ((v.grid & 6) == 2 && dot(r.way.xy, r.way.xy) > 1e-9)
    {
        float2 to = v.ground.xy - r.from.xy;
        float far = dot(to, r.way.xy) / dot(r.way.xy, r.way.xy);
        float beside = abs(to.x * r.way.y - to.y * r.way.x) / length(r.way.xy);
        if (v.flat_ != 0) upright = saturate(1.2 - beside / r.cone);
        else if (far > 0) upright = saturate(1.2 - beside / (r.cone * far));
    }
    float2 p, spread;
    float fade;
    if ((v.grid & 4) != 0)
    {
        p = float2(dot(r.from - v.ground, v.right), dot(r.from - v.ground, v.up));
        spread = r.cone;
        fade = 1.0;
        float3 a = abs(v.right), b = abs(v.up);
        float3 colors[3] = { across, along, z };
        across = colors[a.x > 0.5 ? 0 : a.y > 0.5 ? 1 : 2];
        along = colors[b.x > 0.5 ? 0 : b.y > 0.5 ? 1 : 2];
    }
    else
    {
        float far = (v.ground.z - r.from.z) / r.way.z;
        if (r.way.z == 0 || far <= (v.flat_ != 0 ? -v.before : 0)) return lerp(color, z, upright);
        p = (r.from + r.way * far - v.ground).xy;
        // how far the next pixels are on the ground
        float wide = max(r.cone * (v.flat_ != 0 ? 1.0 : far), 1e-6);
        spread = wide / max(abs(r.way.z), 0.02);
        fade = saturate(1.5 - wide * 0.35 / max(abs(r.way.z), 1e-3) / v.major * 10);
    }
    if ((v.grid & 1) != 0)
    {
        color = lerp(color, float3(0x4b) / 255, lines(p / v.major * 10, spread / v.major * 10) * fade);
        color = lerp(color, float3(0x58) / 255, lines(p / v.major, spread / v.major) * fade);
    }
    if ((v.grid & 2) != 0)
    {
        float2 axis = saturate(1.2 - abs(p) / spread) * fade;
        color = lerp(color, across, axis.y);
        color = lerp(color, along, axis.x);
    }
    return lerp(color, z, upright);
}

[shader("fragment")]
float4 behind(float4 at: SV_Position): SV_Target
{
    View* v = told.view;
    // what one looks through goes over this
    return float4(ground(at.xy, lerp(float3(0x40), float3(0x36), at.y / v.size.y) / 255), v.clear > 0 ? 1 : NOTHING);
}

// What the picture engine has there. While the view moves its picture has fewer pixels.
float3 rendered(View* v, int2 at)
{
    Texture2D<float4> from = images[v.rendered];
    if (all(v.rendered_size == uint2(v.size))) return from[at].rgb;
    float2 there = (float2(at) + 0.5) / v.size * float2(v.rendered_size) - 0.5;
    int2 low = int2(floor(there)), last = int2(v.rendered_size) - 1;
    float2 part = there - float2(low);
    int2 a = clamp(low, 0, last), b = clamp(low + 1, 0, last);
    return lerp(lerp(from[a].rgb, from[int2(b.x, a.y)].rgb, part.x), lerp(from[int2(a.x, b.y)].rgb, from[b].rgb, part.x), part.y);
}

// Puts a line around what is picked, a white one twice as thick around the active object, a thin blue one around what a click
// would pick, and a faint one where what is picked is behind something. Softens the steps along edges, or adds the picture to
// the others of a view at rest, which leaves no steps.
[shader("compute")] [numthreads(8, 8, 1)]
void finish(uint3 id: SV_DispatchThreadID)
{
    View* v = told.view;
    int2 size = int2(v.size), at = int2(id.xy);
    if (any(at >= size)) return;
    int by = too_long(v) ? ROUGH : 1;
    Texture2D<float4> from = images[by > 1 ? v.rough : v.from];
    int2 last = size - 1;
    float4 here = from[at / by];
    int2 way[4] = { int2(1, 0), int2(0, 1), int2(-1, 0), int2(0, -1) };
    float4 near[4];
    float least = 1e9, most = 0, picked = 0, hover = 0, active = 0, covered = 0;
    int wide = v.size.y > 1500 ? 2 : 1;
    for (int i = 0; i < 4; i++)
    {
        near[i] = from[clamp(at + way[i], int2(0), last) / by];
        float l = dot(near[i].rgb, float3(0.3, 0.6, 0.1));
        least = min(least, l);
        most = max(most, l);
        for (int k = 0; k < 4; k++)
        {
            int2 side = k % 2 == 0 ? way[i] : way[i] + way[(i + 1) % 4];
            int2 there = clamp(at + side * (k < 2 ? wide : 2 * wide), int2(0), last);
            float a = from[there / by].a, much = k == 0 ? 1.0 : 0.5;
            if (a < 0.4) active += k == 3 ? 0.5 : 1.0;
            else if (k < 2 && a < 0.6) picked += much;
            if ((v.grid & 8) == 0 || k > 1) continue;
            float m = images[v.marks][there].a;
            if (m > 0.6) hover += much;
            else if (m > 0) covered += much;
        }
    }
    float3 color = here.rgb;
    if (v.rendered != ALONE)
    {
        color = rendered(v, at);
        if (abs(here.a - NOTHING) < 0.01) color = ground(float2(at) + 0.5, color);
    }
    else if (most - least > 0.06 && (v.mean == ALONE || v.share == 1))
    {
        // along the edge, not across it
        float across = abs(dot(near[0].rgb - near[2].rgb, float3(0.33))), up = abs(dot(near[1].rgb - near[3].rgb, float3(0.33)));
        float3 side = across > up ? near[0].rgb + near[2].rgb : near[1].rgb + near[3].rgb;
        color = lerp(color, 0.5 * side, 0.4);
    }
    float around = 0;
    float3 amber = float3(0xff, 0xb2, 0x3e) / 255;
    if (here.a > 0.6)
    {
        if (active > 0) color = lerp(color, float3(1), saturate(active));
        else if (picked > 0) color = lerp(color, amber, saturate(picked));
        else if ((v.grid & 8) != 0 && images[v.marks][at].a > 0) {}
        else if (covered > 0) color = lerp(color, amber, 0.45 * saturate(covered));
        else around = saturate(hover);
    }
    if (v.mean != ALONE)
    {
        // what is in a new image can be anything, also what is no number
        float4 mean = v.share == 1 ? float4(0) : images[v.mean][at];
        mean = float4(lerp(mean.rgb, color * color, v.share), lerp(mean.a, around, v.hover_share));
        pictures[v.mean][at] = mean;
        color = sqrt(mean.rgb);
        around = mean.a;
    }
    pictures[v.to][at] = float4(lerp(color, float3(0.45, 0.75, 1), around), 1);
}
