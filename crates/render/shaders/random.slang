// SPDX-License-Identifier: GPL-3.0-or-later
// The random numbers of a path. Each comes from the pixel, the sample, the seed, the bounce and what it is for, and never from the order
// things happen in, so a picture made twice is the same one.
//
// They are Sobol's points, shuffled and scrambled by hashing (Burley, Practical Hash-based Owen Scrambling, 2020), two numbers at a time:
// the samples of a pixel lie evenly in each square, and any two squares have nothing to do with each other. In the first sample
// neighboring pixels share one such row of points along a curve through the picture, so what is left of the grain is fine and even (Ahmed
// and Wonka, Screen-Space Blue-Noise Diffusion of Monte Carlo Sampling Error, 2020).
module random;

// What a number is for. One entry a line. A new one gets a new number at the end, so the others stay as they are.
public static const uint IN_PIXEL = 0;       // where in the pixel
public static const uint IN_LENS = 1;        // where on the lens
public static const uint IN_SHUTTER = 2;     // when
public static const uint WHICH_LAMP = 3;     // x: which lamp. y: which part of a mixed material
public static const uint ON_LAMP = 4;        // where on it
public static const uint WHICH_WAY = 5;      // where a path goes on
public static const uint WHICH_LAYER = 6;    // x: which part of a material it takes. y: whether it goes on at all
public static const uint ON_THE_RAY = 7;      // where fog is looked for
public static const uint ROUNDING = 7;       // how light is rounded to whole numbers
public static const uint FOR_BOUNCES = 8;    // so many for each bounce

public uint mix(uint x)
{
    x ^= x >> 16; x *= 0x7feb352d; x ^= x >> 15; x *= 0x846ca68b; x ^= x >> 16;
    return x;
}
public uint mix(uint a, uint b) { return mix(a ^ (b * 0x9e3779b9u + 0x7f4a7c15u)); }

// Turns each bit around by a chance that depends on the bits above it, from the lowest up.
uint scramble_upward(uint x, uint seed)
{
    x ^= x * 0x3d20adeau; x += seed; x *= (seed >> 16) | 1; x ^= x * 0x05526c56u; x ^= x * 0x53a22864u;
    return x;
}
uint scramble(uint x, uint seed) { return reversebits(scramble_upward(reversebits(x), seed)); }

// The bits of a pixel's column and row in turn: its place on a curve that goes through all pixels of a small square before the next.
uint on_curve(uint2 p)
{
    p &= 0xffff;
    p = (p | (p << 8)) & 0x00ff00ff; p = (p | (p << 4)) & 0x0f0f0f0f;
    p = (p | (p << 2)) & 0x33333333; p = (p | (p << 1)) & 0x55555555;
    return p.x | (p.y << 1);
}

// The point of this number, as two numbers of 32 bits.
uint2 sobol(uint i)
{
    uint x = reversebits(i), y = x;
    y ^= y << 16; y ^= (y & 0x00ff00ff) << 8; y ^= (y & 0x0f0f0f0f) << 4; y ^= (y & 0x33333333) << 2; y ^= (y & 0x55555555) << 1;
    return uint2(x, y);
}

public struct Chance
{
    public uint2 pixel;
    public uint sample;
    public uint seed;       // of the whole picture

    // Two numbers from 0 up to, but never quite, 1. `bounce`: or `turn_at`.
    public float2 two(uint bounce, uint what)
    {
        uint purpose = mix(seed, bounce * FOR_BOUNCES + what), i, own;
        if (sample == 0) { i = scramble(on_curve(pixel), purpose); own = purpose; }
        else { own = mix(purpose, (pixel.y << 16) ^ pixel.x); i = scramble(sample, own); }
        uint2 p = sobol(i);
        p = uint2(scramble(p.x, mix(own, 1)), scramble(p.y, mix(own, 2)));
        return min(float2(p) * 2.3283064365386963e-10, 0.99999994);
    }
};

// A path that goes straight on through a surface doesn't count that as a bounce, but every surface needs numbers of its own.
public uint turn_at(uint bounce, uint passed) { return bounce + 64 * passed; }

// And so does the stretch before it. No path gets to a turn as high as this.
public static const uint ON_THE_WAY = 1u << 17, IN_SMOKE = 1u << 18;

// Where a path comes out from under a surface, and each turn it takes there, up to 4096 of them.
public static const uint ON_LEAVING = 1u << 20;
public uint turn_under(uint bounce, uint turn) { return (1u << 19) + 4096 * bounce + turn; }

public Chance chance_of(uint2 pixel, uint sample, uint seed) { return { pixel, sample, seed }; }
