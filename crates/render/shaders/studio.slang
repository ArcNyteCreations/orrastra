// SPDX-License-Identifier: GPL-3.0-or-later
// How a plain view looks: each thing in one color by the light of a studio that goes with the eye, the lines on the ground, and how what one
// looks through is laid over another (src/look.rs is the other half).
module studio;
import masked;
import paths;
import shapes;

public static const uint NONE_MADE = 0xffffffff; // in place of an image; every smaller number can be one, 0 as well
// In the last byte of a tint.
public static const uint PICKED = 1, ACTIVE = 2;
// In `Look.grid`.
public static const uint GRID = 1, AXES = 2, BEHIND = 4, STRIPES = 8, SIDES = 16, MATERIALS = 32;
// In `Look.shine`.
public static const uint STUDIO = 0, FLAT = 1, BALL = 2;
// What has no color of its own gets that of the ball as it is.
public static const float GRAY = 0.62;
// In `Look.cavity`.
public static const uint SCREEN = 1, WORLD = 2;
// In `Seen.step`, beside the number of the step: a line or a dot, which is brighter than any side of a surface of the same color, so that it shows on it.
public static const uint WIRE = 0x80000000;
// And from here on which material it is of, as far as there is room for its number.
public static const uint MADE_OF = 16, MADE_OF_MOST = 0x7fff, STEP_MOST = 0xffff;
// Alpha of a picture where there is nothing but the ground.
public static const float NOTHING = 0.9;

public struct Seen { public float far; public uint facing, id, step; };

// Lengths are meters.
public struct Look
{
    public float3 right; public float aspect;
    public float3 up; public float spread;       // half the picture's height at distance 1; without perspective, half of it everywhere
    public float3 back; public uint flat_;
    public float2 size; public float before;     // without perspective, what is seen begins this far behind the eye
    public uint grid;
    public float3 ground; public float major;    // the grid's origin from the eye, and from one strong line to the next
    public float2 shift;                         // the picture is taken so far beside, in pixels
    public float share, hover_share;             // how much of `mean` this picture is, and its line around what a click would pick
    public Seen* seen; public Seen* behind;      // `behind`: what is picked or under the mouse, as if there were nothing else. 0: nothing is
    public uint* tints; public uint tints_many, hover;  // by id and after those by material, and the one that a click would pick
    public float clear;                          // how much comes through what is seen through
    public uint color, mean, into;               // images. `mean`: of all pictures of a view at rest; alpha: how much the line around
    public uint light; public uint2 light_size;  // what a click would pick covers. `light`: what the engine makes of the view
    public uint tones_many;                      // how many of the tints are by material
    public uint cavity; public float ridge, valley, reach;
    public float3 lamps_right; public uint shine;  // where the lights of the studio stand, and which light it is
    public float3 lamps_up; public float flip;
    public float3 lamps_back; public uint ball_side;
    public uint* ball;                           // a picture of a ball, so many dots each way
    public Shapes* shapes; public uint2* faces;  // for lines along edges: which triangle of which thing a pixel sees. NONE: none of a mesh
    public float wires; public uint wires_wide;  // how much these lines cover, and how many pixels wide they are
    public uint2* deep;                          // for `WORLD`: how much lies higher and lower around a pixel, and how far it is
    public float focus, blurs;                   // where a lens is sharp, and by how many pixels it blurs what is a meter from the eye
    public float2 lean;                          // when its focus is there. 0: nothing is marked. `lean`: as in camera.slang
    public Masked masked;
};

public uint tint(Look* v, uint id) { return id < v.tints_many ? v.tints[id] : 0x009f9e9e; }

// What is around it, as the picture's alpha tells `finish`.
public float mark(uint flags)
{
    if ((flags & PICKED) == 0) return 1.0;
    return (flags & ACTIVE) != 0 ? 0.25 : 0.5;
}

float3 dot_of(Look* v, int2 at)
{
    at = clamp(at, int2(0), int2(v.ball_side) - 1);
    uint c = v.ball[at.y * int(v.ball_side) + at.x];
    return float3(c & 255, (c >> 8) & 255, (c >> 16) & 255) / 255.0;
}

// The ball's color where it faces the eye as this surface does.
float3 of_ball(Look* v, float3 up, float3 way)
{
    float3 right = normalize(cross(way, v.up));
    float2 p = float2(dot(up, right) * v.flip, -dot(up, cross(right, way))) * 0.5 + 0.5;
    p = p * v.ball_side - 0.5;
    int2 at = int2(floor(p));
    float2 beside = p - at;
    return lerp(lerp(dot_of(v, at), dot_of(v, at + int2(1, 0)), beside.x), lerp(dot_of(v, at + int2(0, 1)), dot_of(v, at + int2(1, 1)), beside.x), beside.y);
}

// How much of a light gets to a side that faces it so far. It ends softly: a sudden end looks like a crease of the surface.
float soft(float straight) { float x = max(straight + 0.3, 0.0); return straight < 0.3 ? x * x / 1.2 : straight; }

// By the studio: one light from the upper left, a soft one from the right, and sky from above.
float4 lit(Look* v, float3 own, uint flags, float3 up, float3 way)
{
    if (v.shine == FLAT) return float4(sqrt(saturate(own)), mark(flags));
    if (v.shine == BALL) return float4(saturate(of_ball(v, up, way) * sqrt(own / GRAY)), mark(flags));
    float3 n = float3(dot(up, v.lamps_right), dot(up, v.lamps_up), dot(up, v.lamps_back));
    float light = 0.30 + 0.52 * soft(dot(n, normalize(float3(-0.4, 0.75, 0.55)))) + 0.16 * soft(dot(n, normalize(float3(0.8, 0.1, 0.5))))
                + 0.10 * soft(up.z);
    return float4(sqrt(saturate(own * light)), mark(flags));
}

// The color of something at a place from the eye that faces this way. Both sides of a surface are seen, each lit as if it were the front.
public float4 colored(Look* v, uint id, uint step, float3 at, float3 up, float3 way)
{
    uint t = tint(v, id), flags = t >> 24;
    uint made_of = (step >> MADE_OF) & MADE_OF_MOST;
    if ((v.grid & MATERIALS) != 0) t = made_of < v.tones_many ? v.tints[v.tints_many + made_of] : 0x009f9e9e;
    float3 own = float3(t & 255, (t >> 8) & 255, (t >> 16) & 255) / 255;
    if ((step & WIRE) != 0)
    {
        float4 color = lit(v, own, flags, normalize(v.up + v.back), way);
        return float4(lerp(color.rgb, 1.0, 0.6), color.a);
    }
    bool front = dot(up, way) <= 0.0;
    if (!front) up = -up;
    if ((v.grid & SIDES) != 0) own = front ? float3(0.25, 0.42, 0.85) : float3(0.85, 0.2, 0.15);
    if ((v.grid & STRIPES) != 0)
    {
        // As a tunnel of lamps around the camera is mirrored in it: a kink breaks the lines, a bend that jumps gives them a corner.
        float3 away = reflect(way, up);
        float2 beside = float2(dot(away, v.right), dot(away, v.up));
        float stripe = smoothstep(0.35, 0.65, 0.5 + 0.5 * sin(12 * atan2(beside.y, beside.x)));
        own *= lerp(0.5, lerp(0.05, 1.3, stripe), saturate(length(beside) * 8)); // all of them meet in the middle
    }
    return lit(v, darker(&v.masked, id, own, at, front ? up : -up), flags, up, way);
}

// Seen through: thin where it faces the eye, thicker along its outline.
public float4 thin(Look* v, float4 color, float facing)
{
    float much = clamp(1.0 - v.clear * lerp(0.7, 1.5, facing), 0.05, 0.95);
    if (color.a < 0.9) color.rgb = lerp(color.rgb, color.a < 0.4 ? float3(1.0) : float3(1.0, 0.7, 0.24), 0.5);
    return float4(color.rgb * much, much);
}

// Without perspective `cone` is how wide a pixel is, the same everywhere, and rays start at the eye and go back from it too.
public struct Ray { public float3 from, way; public float cone; };

public Ray ray(Look* v, float2 pixel)
{
    float2 p = (pixel / v.size * 2.0 - 1.0) * float2(v.aspect, -1.0) * v.spread;
    float3 side = v.right * p.x + v.up * p.y;
    if (v.flat_ != 0) return { side, -v.back, 2.0 * v.spread / v.size.y };
    return { float3(0.0), normalize(side - v.back), 2.0 * v.spread / v.size.y };
}

// How much of a pixel lines at each whole number cover, for lines one pixel wide. They fade once they get dense.
float lines(float2 p, float2 wide)
{
    float2 near = abs(p - round(p)) / max(wide, 1.0e-6);
    float2 seen = saturate(1.0 - near) * saturate(1.0 - wide * 6.0);
    return max(seen.x, seen.y);
}

// The grid and the axes over a color. These lines are smooth by themselves, so they don't go along with `shift`.
public float3 ground(Look* v, float2 at, float3 color)
{
    if ((v.grid & (GRID | AXES)) == 0) return color;
    Ray r = ray(v, at);
    float3 across = float3(0.62, 0.27, 0.31), along = float3(0.36, 0.52, 0.18), z = float3(0.2, 0.42, 0.7);
    float upright = 0.0;
    if ((v.grid & (AXES | BEHIND)) == AXES && dot(r.way.xy, r.way.xy) > 1.0e-9)
    {
        float2 to = v.ground.xy - r.from.xy;
        float far = dot(to, r.way.xy) / dot(r.way.xy, r.way.xy);
        float beside = abs(to.x * r.way.y - to.y * r.way.x) / length(r.way.xy);
        if (v.flat_ != 0) upright = saturate(1.2 - beside / r.cone);
        else if (far > 0.0) upright = saturate(1.2 - beside / (r.cone * far));
    }
    float2 p, spread;
    float fade = 1.0;
    if ((v.grid & BEHIND) != 0)
    {
        p = float2(dot(r.from - v.ground, v.right), dot(r.from - v.ground, v.up));
        spread = r.cone;
        float3 a = abs(v.right), b = abs(v.up);
        float3 colors[3] = { across, along, z };
        across = colors[a.x > 0.5 ? 0 : a.y > 0.5 ? 1 : 2];
        along = colors[b.x > 0.5 ? 0 : b.y > 0.5 ? 1 : 2];
    }
    else
    {
        float far = (v.ground.z - r.from.z) / r.way.z;
        if (r.way.z == 0.0 || far <= (v.flat_ != 0 ? -v.before : 0.0)) return lerp(color, z, upright);
        p = (r.from + r.way * far - v.ground).xy;
        // how far the next pixels are on the ground
        float wide = max(r.cone * (v.flat_ != 0 ? 1.0 : far), 1.0e-9);
        spread = wide / max(abs(r.way.z), 0.02);
        fade = saturate(1.5 - wide * 0.35 / max(abs(r.way.z), 1.0e-3) / v.major * 10.0);
    }
    if ((v.grid & GRID) != 0)
    {
        color = lerp(color, float3(0x4b) / 255.0, lines(p / v.major * 10.0, spread / v.major * 10.0) * fade);
        color = lerp(color, float3(0x58) / 255.0, lines(p / v.major, spread / v.major) * fade);
    }
    if ((v.grid & AXES) != 0)
    {
        float2 axis = saturate(1.2 - abs(p) / spread) * fade;
        color = lerp(color, across, axis.y);
        color = lerp(color, along, axis.x);
    }
    return lerp(color, z, upright);
}

// What stands behind everything.
public float3 backdrop(Look* v, float2 at) { return ground(v, at, lerp(float3(0x40), float3(0x36), at.y / v.size.y) / 255.0); }

// Where a pixel sees something, from the eye.
public struct Place { public float3 at, up; public bool there; };

public Place place(Look* v, int2 at)
{
    at = clamp(at, int2(0), int2(v.size) - 1);
    Seen s = v.seen[at.y * int(v.size.x) + at.x];
    Ray r = ray(v, float2(at) + 0.5 + v.shift);
    float3 up = unpack_way16(s.facing);
    return { r.from + r.way * s.far, dot(up, r.way) > 0.0 ? -up : up, s.id != NONE && (s.step & WIRE) == 0 };
}
