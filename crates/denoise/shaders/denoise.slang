// SPDX-License-Identifier: GPL-3.0-or-later
// Runs the network of Open Image Denoise: 3 x 3 convolutions over ever smaller pictures and back (src/network.rs has their list). The
// curve between light and the numbers it was trained on, and the brightness it expects, are worked out as Open Image Denoise does
// (core/color.h and core/autoexposure.h, Copyright Intel Corporation, Apache-2.0).
//
// A grid of numbers holds one row after the other, each pixel with all its channels side by side, two halves in 32 bits. Channels come in
// blocks of 16.
import table;
import paths;
import grainy;

float2 halves(uint two) { return spirv_asm { OpExtInst $$float2 result glsl450 UnpackHalf2x16 $two }; }
// What is too much for a half stays a number.
uint two_halves(float2 v)
{
    v = clamp(v, -65504.0, 65504.0);
    return spirv_asm { OpExtInst $$uint result glsl450 PackHalf2x16 $v };
}

// Of light to numbers that are spread as the eye sees them.
float curve(float y)
{
    return y <= 1.57945760e-06 ? 1.41283765e+03 * y
        : y <= 3.22087631e-02 ? 1.64593172 * pow(y, 4.31384981e-01) - 2.94139609e-03
        : 1.92653254e-01 * log(y + 6.26026094e-03) + 9.98620152e-01;
}
float uncurve(float x)
{
    return x <= 2.23151711e-03 ? x / 1.41283765e+03
        : x <= 3.70974749e-01 ? pow((x + 2.94139609e-03) / 1.64593172, 1.0 / 4.31384981e-01)
        : exp((x - 9.98620152e-01) / 1.92653254e-01) - 6.26026094e-03;
}
float3 curve(float3 c) { return float3(curve(c.r), curve(c.g), curve(c.b)); }
float3 uncurve(float3 c) { return float3(uncurve(c.r), uncurve(c.g), uncurve(c.b)); }
static const float CURVE_MOST = 3.1351190; // curve(65504)

float bright(float3 c) { return dot(c, float3(0.212671, 0.715160, 0.072169)); }

// How bright the picture is: the mean of squares of up to 16 x 16 pixels, each as a logarithm. ----------------------------------------

struct Measures
{
    Grainy* grainy;
    float* lights;               // one for each square
    float2* rows;                // for each row of squares, the sum of their logarithms, and how many are not black
    float* scale;                // what light is taken times, so that the middle of the picture is an ordinary gray
    uint2 size;
    uint2 squares;
};
[[vk::push_constant]] Measures measures;

[shader("compute")] [numthreads(8, 8, 1)]
void measure_squares(uint2 at : SV_DispatchThreadID)
{
    Measures m = measures;
    if (any(at >= m.squares)) return;
    uint2 begin = at * m.size / m.squares, end = (at + 1) * m.size / m.squares;
    float light = 0.0;
    for (uint y = begin.y; y < end.y; y++)
        for (uint x = begin.x; x < end.x; x++) light += bright(max(m.grainy[y * m.size.x + x].light, 0.0));
    m.lights[at.y * m.squares.x + at.x] = light / float((end.x - begin.x) * (end.y - begin.y));
}

[shader("compute")] [numthreads(8, 1, 1)]
void measure_rows(uint at : SV_DispatchThreadID)
{
    Measures m = measures;
    if (at >= m.squares.y) return;
    float2 sum = 0.0;
    for (uint i = 0; i < m.squares.x; i++)
    {
        float light = m.lights[at * m.squares.x + i];
        if (light > 1.0e-8) sum += float2(log2(light), 1.0);
    }
    m.rows[at] = sum;
}

[shader("compute")] [numthreads(1, 1, 1)]
void measure_all()
{
    Measures m = measures;
    float2 sum = 0.0;
    for (uint i = 0; i < m.squares.y; i++) sum += m.rows[i];
    *m.scale = sum.y > 0.0 ? 0.18 / exp2(sum.x / sum.y) : 1.0;
}

// Into the network, and out of it. ----------------------------------------------------------------------------------------------------

struct Passes
{
    Grainy* grainy;
    float* scale;
    uint* known;                 // the grid the network begins with: light, color, facing, and the strength of the grain in channel 9
    uint* made;                  // the one it ends with
    float* into;                 // three numbers for each pixel of the picture
    uint2 size;                  // of the picture
    uint2 from;                  // where in it the tile begins
    uint2 tile;                  // its size: with what was added to fill it
    uint2 first;                 // of the pixels to work out, in the picture
    uint2 end;
};
[[vk::push_constant]] Passes passes;

static const uint GRAIN = 9;

[shader("compute")] [numthreads(8, 8, 1)]
void enter(uint2 group : SV_DispatchThreadID)
{
    Passes p = passes;
    uint2 at = group + p.first;
    if (any(at >= p.end)) return;
    float numbers[16] = {};
    if (all(at < p.size))
    {
        Grainy s = p.grainy[at.y * p.size.x + at.x];
        float scale = *p.scale, light = bright(s.light);
        float3 curved = curve(max(s.light * scale, 0.0)) / CURVE_MOST;
        for (uint i = 0; i < 3; i++)
        {
            numbers[i] = curved[i];
            numbers[3 + i] = float((s.color >> (8 * i)) & 255) / 255.0;
            numbers[6 + i] = s.facing == NO_WAY ? 0.5 : unpack_way16(s.facing)[i] * 0.5 + 0.5;
        }
        numbers[GRAIN] = min(abs(curve(max((light + s.off) * scale, 0.0)) - curve(light * scale)), 1000.0);
    }
    at -= p.from;
    uint* to = p.known + (at.y * p.tile.x + at.x) * 8;
    for (uint i = 0; i < 8; i++) to[i] = two_halves(float2(numbers[2 * i], numbers[2 * i + 1]));
}

// Grain as strong as the first can't be grainy, and all light comes from the plain mean there. From the second on all comes from the network.
static const float SEEN_FROM = 0.001, SEEN_ALL = 0.004;
// The strength at one pixel is a guess from two numbers. So many pixels each way tell it together.
static const int AROUND = 3;

[shader("compute")] [numthreads(8, 8, 1)]
void leave(uint2 group : SV_DispatchThreadID)
{
    Passes p = passes;
    uint2 at = group + p.first;
    if (any(at >= p.end)) return;
    int2 last = int2(min(p.from + p.tile, p.size)) - 1;
    float grain = 0.0;
    for (int y = -AROUND; y <= AROUND; y++)
        for (int x = -AROUND; x <= AROUND; x++)
        {
            uint2 by = uint2(clamp(int2(at) + int2(x, y), int2(p.from), last)) - p.from;
            grain += halves(p.known[(by.y * p.tile.x + by.x) * 8 + GRAIN / 2]).y;
        }
    // the mean of how far chance is off, times this, is its usual measure, the standard deviation
    grain *= 1.2533 / float((2 * AROUND + 1) * (2 * AROUND + 1));
    float part = saturate((grain - SEEN_FROM) / (SEEN_ALL - SEEN_FROM));
    uint2 by = at - p.from;
    uint* of = p.made + (by.y * p.tile.x + by.x) * 8;
    float3 clean = uncurve(max(float3(halves(of[0]), halves(of[1]).x), 0.0) * CURVE_MOST) / *p.scale;
    uint place = at.y * p.size.x + at.x;
    float3 plain = p.grainy[place].light;
    float3 light = part == 0.0 ? plain : lerp(plain, clean, part);
    for (uint i = 0; i < 3; i++) p.into[3 * place + i] = light[i];
}

// One convolution. --------------------------------------------------------------------------------------------------------------------

struct Convolves
{
    uint4* weights;              // halves: for each block that comes out, each that goes in, each of the 9 places: 16 x 16, what goes in first
    float* add;
    uint* one;                   // the grids it reads, one behind the other
    uint* other;
    uint* into;
    uint2 size;                  // of `one` after it was made twice as large, and of `other`
    uint one_blocks, other_blocks, into_blocks;
    uint how;
    uint2 first;                 // the first group of pixels, and the first block
};
[[vk::push_constant]] Convolves convolves;

static const uint GROWS = 1;     // `one` is half as large
static const uint SHRINKS = 2;   // of 2 x 2 pixels only the largest numbers are kept

static const uint SIDE = 8;      // of the pixels that one group works out
static const uint READ = SIDE + 2;

groupshared float4 near[READ * READ * 4]; // one block of channels, with a pixel more all around
groupshared float4 made[SIDE * SIDE * 4];

// Four channels. Around the grid is nothing.
float4 read(Convolves c, uint block, int2 at, uint four)
{
    if (any(at < 0) || any(at >= int2(c.size))) return 0.0;
    uint2 from = uint2(at);
    uint* grid = c.other;
    uint blocks = c.other_blocks, wide = c.size.x;
    if (block < c.one_blocks)
    {
        grid = c.one;
        blocks = c.one_blocks;
        if ((c.how & GROWS) != 0) { from /= 2; wide /= 2; }
    }
    else block -= c.one_blocks;
    uint place = ((from.y * wide + from.x) * blocks + block) * 8 + 2 * four;
    return float4(halves(grid[place]), halves(grid[place + 1]));
}

[shader("compute")] [numthreads(SIDE, SIDE, 1)]
void convolve(uint3 group : SV_GroupID, uint2 own : SV_GroupThreadID, uint number : SV_GroupIndex)
{
    Convolves c = convolves;
    uint into_block = group.z + c.first.y;
    uint2 corner = uint2(group.x, group.y + c.first.x) * SIDE;
    uint blocks = c.one_blocks + c.other_blocks;
    float4 sum[4];
    for (uint k = 0; k < 4; k++)
    {
        float* add = c.add + 16 * into_block + 4 * k;
        sum[k] = float4(add[0], add[1], add[2], add[3]);
    }
    uint4* weights = c.weights + into_block * blocks * (9 * 16 * 2);
    for (uint block = 0; block < blocks; block++)
    {
        GroupMemoryBarrierWithGroupSync();
        for (uint i = number; i < READ * READ * 4; i += SIDE * SIDE)
        {
            uint pixel = i / 4;
            near[i] = read(c, block, int2(corner) + int2(pixel % READ, pixel / READ) - 1, i % 4);
        }
        GroupMemoryBarrierWithGroupSync();
        for (uint by = 0; by < 9; by++)
        {
            uint pixel = (own.y + by / 3) * READ + own.x + by % 3;
            for (uint i = 0; i < 16; i++)
            {
                float x = near[pixel * 4 + i / 4][i % 4];
                uint4 low = weights[0], high = weights[1];
                sum[0] += x * float4(halves(low.x), halves(low.y));
                sum[1] += x * float4(halves(low.z), halves(low.w));
                sum[2] += x * float4(halves(high.x), halves(high.y));
                sum[3] += x * float4(halves(high.z), halves(high.w));
                weights = weights + 2;
            }
        }
    }
    for (uint k = 0; k < 4; k++) sum[k] = max(sum[k], 0.0);
    uint2 at = own, size = c.size;
    if ((c.how & SHRINKS) != 0)
    {
        for (uint k = 0; k < 4; k++) made[4 * number + k] = sum[k];
        GroupMemoryBarrierWithGroupSync();
        if (any(own >= SIDE / 2)) return;
        for (uint k = 0; k < 4; k++)
        {
            uint i = 4 * (2 * own.y * SIDE + 2 * own.x) + k;
            sum[k] = max(max(made[i], made[i + 4]), max(made[i + 4 * SIDE], made[i + 4 * SIDE + 4]));
        }
        corner /= 2;
        size /= 2;
    }
    at += corner;
    if (any(at >= size)) return;
    uint* to = c.into + ((at.y * size.x + at.x) * c.into_blocks + into_block) * 8;
    for (uint k = 0; k < 4; k++)
    {
        to[2 * k] = two_halves(sum[k].xy);
        to[2 * k + 1] = two_halves(sum[k].zw);
    }
}
