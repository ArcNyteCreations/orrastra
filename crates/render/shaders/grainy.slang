// SPDX-License-Identifier: GPL-3.0-or-later
// What is known of each pixel before its grain is taken out: `Tracer::grainy` writes it, and crates/denoise reads it.
module grainy;

// 28 bytes, as `Grainy` in crates/denoise.
public struct Grainy
{
    public float3 light;         // the mean of all samples
    public float off;            // how much brighter the mean of every other sample is: about as much as the grain is strong
    public uint guides[3];       // `pack_half` of two numbers each: which way the surface faces, then what it gives back of white light
};

public static const float UNKNOWN = 1.0e30;   // for `off`, with one sample alone

// Two halves in 32 bits. What is too much for one stays a number. (Slang's own f32tof16 asks for whole programs in 16 bits, which not every card
// has.)
public uint pack_half(float2 v)
{
    v = clamp(v, -65504.0, 65504.0);
    return spirv_asm { OpExtInst $$uint result glsl450 PackHalf2x16 $v };
}
public float2 unpack_half(uint two) { return spirv_asm { OpExtInst $$float2 result glsl450 UnpackHalf2x16 $two }; }

void sizes() { static_assert(sizeof(Grainy) == 28, "crates/denoise counts on it"); }
