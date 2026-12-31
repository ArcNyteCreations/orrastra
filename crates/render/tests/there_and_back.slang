// SPDX-License-Identifier: GPL-3.0-or-later
// For the test in src/camera.rs: a point on the ray of each pixel, and where the camera says it is.
import camera;
import light;
import subject;

struct ThereAndBack { View* view; float4* found; uint2 size; float away; };
[[vk::push_constant]] ThereAndBack asks;

[shader("compute")] [numthreads(8, 8, 1)]
void there_and_back(uint2 at : SV_DispatchThreadID)
{
    if (any(at >= asks.size)) return;
    float share;
    Asked a = camera_ray(*asks.view, asks.size, at, float2(0.25, 0.75), 0.5, 0.0, share);
    asks.found[at.y * asks.size.x + at.x] = float4(on_picture(*asks.view, asks.size, a.from + a.way * asks.away), share);
}
