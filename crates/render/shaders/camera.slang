// SPDX-License-Identifier: GPL-3.0-or-later
// Where the rays of a picture start.
module camera;
import paths;
import subject;
import light;

public struct View
{
    public float3 at; public float half_;     // half the picture's height, at distance 1 or, when flat, everywhere
    public float3 right; public uint flat_;    // without perspective
    public float3 up; public float before;     // then rays start this far before `at`
    public float3 back; public uint spare;
};

// `inside`: where in the pixel, 0 to 1 from its upper left corner.
public Asked camera_ray(View v, uint2 size, uint2 pixel, float2 inside, float time)
{
    float2 on = (2.0 * (float2(pixel) + inside) - float2(size)) / float(size.y) * v.half_;
    float3 beside = v.right * on.x - v.up * on.y;
    float wide = 2.0 * v.half_ / float(size.y);
    Asked a;
    a.near = 0.0;
    a.far = ENDLESS;
    a.time = time;
    a.any = false;
    if (v.flat_ != 0) { a.from = v.at + beside + v.back * v.before; a.way = -v.back; a.wide = wide; a.grows = 0.0; }
    else { a.from = v.at; a.way = normalize(beside - v.back); a.wide = 0.0; a.grows = wide; }
    return a;
}
