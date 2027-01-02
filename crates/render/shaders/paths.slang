// SPDX-License-Identifier: GPL-3.0-or-later
// What a path, a waiting shadow ray and a pixel hold (src/paths.rs is the other half, and a test holds the two together). Every column
// the engine will need is here, used or not: a later part of it fills one, and never changes the format.
module paths;
import table;

public static const uint NONE = 0xffffffff;

// 112 bytes.
public struct Path
{
    public uint pixel;           // column in the low half, row in the high one
    public uint sample_state;    // the sample in the low 18 bits, then 6 of the bounce, then the flags below
    public float3 from;          // in meters around the subject's middle
    public float2 way;           // see `pack_way`
    public float near, far;      // asked from here to there. A path that goes straight on through a surface keeps `from`, and `near` grows. `far` is where the hit is, once there is one
    public uint wide;            // how wide it is where it starts, and how much wider it gets with each meter: see `pack_wide`
    public uint time_wave;       // when in the shutter, 16 bits; its wavelength, 0 for none
    public float3 through;       // what it still lets through
    public float chance;         // of the way it took at the last bounce, for each unit of angle; ONLY_WAY when it was the only one
    public uint left;            // which way the surface faces that it left
    public uint page, thing, box, step; // the hit: thing NONE is nothing. box: of the thing's boxes, or the triangle. step: who owns it
    public uint2 inside;         // what it is in: four materials with their ranks
    public uint at; public float reached; // where a walk stopped that goes on in another work: see walk.slang
    public uint sum_links;       // which sum its light goes to; the links of the surface it left; the last flags below
    public uint swatch;          // the one it waits for
    public uint record;          // of learned directions
    public uint history;         // what it did on its way: see below
};

// Flags of a path, in the top 8 bits of `sample_state`.
public static const uint FOUND = 1u << 24;       // the columns of the hit say what it meets
public static const uint WALKS = 1u << 25;       // it stopped in the middle of its walk
public static const uint SHADOW = 1u << 26;      // its shadow ray did, and has to end before the path goes on
public static const uint LAST = 1u << 27;        // it ends with that shadow ray
public static const uint COARSE = 1u << 28;      // it met something coarser than it asked for
public static const uint WAITS = 1u << 29;       // a swatch is missing
public static const uint ASKS = 1u << 30;        // it may start inside of something: it comes from the eye, or the path went through a surface or began inside
public static const uint INSIDE = 1u << 31;      // it does start inside of something. Looked at for the ray from the eye alone
// ASKS is also for a shadow ray, in `sample_sum`.

// Of a path, in `sum_links`. It came off something that asked lamps itself; and after that through something clear that lets none of their
// light through, or only to shadow rays: then lamps it runs into don't count.
public static const uint ASKED = 1u << 8, SHADED = 1u << 9;
// And it went off the first thing the eye sees, so light that chosen lamps send out themselves gets there (thrown.slang); and last off
// something that they send it through: what it then meets of their light is there already.
public static const uint GATHERED = 1u << 10, THREW = 1u << 12;
public static const uint EYE_PLACED = 1u << 11;  // `inside` has what the eye is in
// It is on its way under the surface of `thing`, and waits for the next go of that: see deep.slang. And it came out again: the hit is where,
// with `way` turned around, as if it was seen from there.
public static const uint UNDER = 1u << 16, EMERGES = 1u << 17;
// After that its ray may begin inside of what touches the surface there. `deep` finds out (ASKS_TOUCH), and then that sends light back (TOUCHES).
public static const uint CAME_OUT = 1u << 18, ASKS_TOUCH = 1u << 19, TOUCHES = 1u << 20;
// It came out of one part of a thing right into the next, and goes on as it went, as if nothing was between them.
public static const uint GOES_ON_IN = 1u << 21;

// The history of a path, for materials that ask: how many surfaces it went straight through, how many it came off scattered, came off as
// from a mirror and went through, and what the last of them was.
public static const uint PASSES = 1023;
public static const uint DIFFUSE_ONE = 1u << 10;
public static const uint GLOSSY_ONE = 1u << 16;
public static const uint THROUGH_ONE = 1u << 22;
public static const uint WAS_DIFFUSE = 1u << 28;
public static const uint WAS_GLOSSY = 1u << 29;  // sharp as well
public static const uint WAS_SHARP = 1u << 30;
public static const uint WAS_THROUGH = 1u << 31;
// Not a bounce by itself: it went under the surface.
public static const uint WAS_UNDER = 1;
static const uint COUNTS = WAS_DIFFUSE - 1;

// The same after a bounce of this kind, one of the four above or several. Counted as Cycles does: light that goes through counts there alone.
public uint after(uint history, uint was)
{
    uint one = (was & WAS_THROUGH) != 0 ? THROUGH_ONE : (was & WAS_DIFFUSE) != 0 ? DIFFUSE_ONE : GLOSSY_ONE;
    // in thick smoke a path may take hundreds of turns, and a count stays at its last number
    if ((history & 63 * one) == 63 * one) one = 0;
    return (history & COUNTS) + one | was;
}

// What a ray met. `far` is as far as it was asked when it met nothing.
public struct Met { public float far; public uint page, thing, box, step; };

// 100 bytes.
public struct ShadowRay
{
    public uint pixel;
    public uint sample_sum;      // the sample in the low 18 bits, then 6 of the bounce, then the sum its light goes to, then ASKS
    public float3 from;
    public float2 way;
    public float far;
    public float3 light;         // what arrives if nothing is in the way
    public uint lamp;
    public uint wide;
    public uint time_wave;
    public uint at; public float reached;
    public Met met;              // what it found so far, while it waits for the next go of the slow ones
    public uint history;         // of its path
    public uint2 inside;         // as that of a path
    public float times;          // what its light has to be taken times when it comes through glass: then no path finds the lamp as well
};

// What a path that goes under a surface needs there. 68 bytes.
public struct Under
{
    public float3 from;          // where it went in; once it is out again, where that was
    public uint up;              // what that place faces
    public float3 stopped;       // how much of the light is stopped on each meter, by color
    public float leans;          // what is scattered goes on ahead at 1, to all sides at 0 and back at -1
    public float3 again;         // and how much of what is stopped goes on another way
    public float across;         // how deep the far side is below where it went in. 0: none is near
    public uint turns;           // places where it was scattered
    public uint thing;           // what it is in, or was
    public float3 entered;       // where the path came to that at first
    public float2 went;           // which way it went when it came out
};

// The five sums of a pixel. One entry a line.
public static const uint DIRECT = 0;     // from a lamp or the sky, off one surface, or seen itself
public static const uint BOUNCED = 1;
public static const uint CLEAR = 2;      // through glass
public static const uint DEEP = 3;       // from under a surface
public static const uint SMOKE = 4;
public static const uint SUMS = 5;

// One sum: whole numbers of 64 bits, low half first. 48 bytes.
public struct Sum { public uint2 all[3]; public uint2 half_[3]; }; // half_: of every other sample, to tell how noisy the pixel is

// What is given out for a pixel beside its light, from the first hit of its first sample. 32 bytes.
public struct Given
{
    public float depth;          // meters along the camera's axis; 0: nothing there
    public uint facing;          // see `pack_way16`
    public uint color, shine;    // what the surface gives back of white light, by scattering and as a mirror
    public uint rough_shift;     // roughness; how far beside the pixel's middle, 8 bits each way
    public uint moved;           // since the picture before, two halves
    public uint thing, material; // ids
};

public struct Pixels
{
    public uint2 size;
    public uint spare[2];
    public Sum* sums[SUMS];      // 0 where nothing gives such light yet
    public uint* samples;        // finished ones
    public uint* coarse;         // hits that were too coarse, two pixels in one number
    public Given* given;
};

public uint sample_of(uint state) { return state & 0x3ffff; }
public uint bounce_of(uint state) { return (state >> 18) & 63; }
public uint sum_of(uint state) { return (state >> 24) & 7; }

// A way as two numbers: a ball pressed flat onto a square.
public float2 pack_way(float3 w)
{
    float2 p = w.xy / (abs(w.x) + abs(w.y) + abs(w.z));
    return w.z >= 0.0 ? p : (1.0 - abs(p.yx)) * select(p >= 0.0, 1.0, -1.0);
}
public float3 unpack_way(float2 p)
{
    float3 w = float3(p, 1.0 - abs(p.x) - abs(p.y));
    if (w.z < 0.0) w.xy = (1.0 - abs(w.yx)) * select(w.xy >= 0.0, 1.0, -1.0);
    return normalize(w);
}
// The same in 32 bits.
public uint pack_way16(float3 w)
{
    uint2 p = uint2(int2(round(pack_way(w) * 32767.0))) & 0xffff;
    return p.x | (p.y << 16);
}
public float3 unpack_way16(uint p) { return unpack_way(max(float2(int2(p << 16, p) >> 16) / 32767.0, -1.0)); }

// The same for what faces nowhere, as smoke. No way is packed like this.
public static const uint FACES_NOWHERE = 0x80008000u;
public static const float3 NOWHERE = 0.0;
public float3 facing_of(uint p) { return p == FACES_NOWHERE ? NOWHERE : unpack_way16(p); }

// Two small numbers in halves. A width goes in as thousandths, so that a screw seen from near still has one.
// (Slang's own f32tof16 asks for whole programs in 16 bits, which not every card has.)
public uint pack_wide(float2 wide_grows)
{
    float2 w = min(wide_grows * 1024.0, 65000.0);
    return spirv_asm { OpExtInst $$uint result glsl450 PackHalf2x16 $w };
}
public float2 unpack_wide(uint w) { return spirv_asm { OpExtInst $$float2 result glsl450 UnpackHalf2x16 $w } / 1024.0; }

public uint pack_color(float3 c) { uint3 u = uint3(round(saturate(c) * 255.0)); return u.x | (u.y << 8) | (u.z << 16); }

// What src/paths.rs counts on, and docs/DESIGN.md says.
void sizes()
{
    static_assert(sizeof(Path) == 112, "a path changed its size");
    static_assert(sizeof(ShadowRay) == 72, "a shadow ray changed its size");
    static_assert(sizeof(Under) == 68, "what a path needs under a surface changed its size");
    static_assert(sizeof(Sum) == 48, "a sum changed its size");
    static_assert(sizeof(Given) == 32, "what is given out changed its size");
}
