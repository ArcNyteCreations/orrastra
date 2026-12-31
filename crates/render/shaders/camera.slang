// SPDX-License-Identifier: GPL-3.0-or-later
// Where the rays of a picture start.
module camera;
import paths;
import shapes;
import light;

// The kinds of camera. One entry a line, here and in the two functions below.
public static const uint EYE = 0;            // everything through one point
public static const uint FLAT = 1;           // without perspective

public struct View
{
    public float3 at; public float half_;     // half the picture's height, at distance 1 or, when flat, everywhere
    public float3 right; public uint kind;
    public float3 up; public float before;     // flat: rays start this far before `at`
    public float3 back; public uint spare;
};

// `inside`: where in the pixel, 0 to 1 from its upper left corner. `lens`: where on the lens, two random numbers.
public Asked camera_ray(View v, uint2 size, uint2 pixel, float2 inside, float2 lens, float time)
{
    float2 on = (2.0 * (float2(pixel) + inside) - float2(size)) / float(size.y) * v.half_;
    float3 beside = v.right * on.x - v.up * on.y;
    float wide = 2.0 * v.half_ / float(size.y);
    Asked a;
    a.near = 0.0;
    a.far = ENDLESS;
    a.time = time;
    a.any = false;
    switch (v.kind)
    {
        case FLAT: a.from = v.at + beside + v.back * v.before; a.way = -v.back; a.wide = wide; a.grows = 0.0; break;
        default: a.from = v.at; a.way = normalize(beside - v.back); a.wide = 0.0; a.grows = wide; break;
    }
    return a;
}

// The other way round: where on the picture a place in the world is, in pixels from its upper left corner, and how deep, in meters. 0 deep
// or less: the picture does not show it.
public float3 on_picture(View v, uint2 size, float3 at)
{
    float3 to = at - v.at;
    float deep = -dot(to, v.back);
    float2 on = float2(dot(to, v.right), -dot(to, v.up));
    switch (v.kind)
    {
        case FLAT: deep += v.before; break;
        default: on /= deep; break;
    }
    return float3((on / v.half_ * float(size.y) + float2(size)) * 0.5, deep);
}
