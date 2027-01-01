// SPDX-License-Identifier: GPL-3.0-or-later
// What is known of each pixel before its grain is taken out: `Tracer::grainy` writes it, and crates/denoise reads it.
module grainy;

// 24 bytes.
public struct Grainy
{
    public float3 light;         // the mean of all samples
    public float off;            // how much brighter the mean of every other sample is: about as much as the grain is strong
    public uint facing;          // `pack_way16`, or NO_WAY
    public uint color;           // what the surface gives back of white light, scattered or as a mirror: `pack_color`
};

public static const uint NO_WAY = 0x80008000; // nothing is there. No way is packed like this
public static const float UNKNOWN = 1.0e30;   // for `off`, with one sample alone

void sizes() { static_assert(sizeof(Grainy) == 24, "crates/denoise counts on it"); }
