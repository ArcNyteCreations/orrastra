// SPDX-License-Identifier: GPL-3.0-or-later
// The steps of a render that ask no ray: what each work does, new paths, and the picture.
import table;
import field;
import random;
import paths;
import shapes;
import material;
import subject;
import camera;
import engine;

[[vk::push_constant]] Told told;

// Which steps of a recipe matter in each of its cells.
struct Sorts { Field field; };
[[vk::push_constant]] Sorts sorts;

[shader("compute")] [numthreads(4, 4, 4)]
void sort(uint3 at : SV_DispatchThreadID) { if (all(at < sorts.field.count)) sort_cell(sorts.field, at); }

uint[3] groups(uint many) { return { (many + 63) / 64, 1, 1 }; }

// Settles what this work does: a bounce for those that wait longest, and new paths where there are too few.
[shader("compute")] [numthreads(1, 1, 1)]
void plan()
{
    Engine* e = told.engine;
    Counts c = *e.counts;
    uint waits = c.ready.to - c.ready.from;
    uint left = told.until > c.begun ? uint(min(told.until - c.begun, 0x7fffffffull)) : 0;
    c.make_many = min(left, min(told.most - min(waits, told.most), c.free.to - c.free.from));
    c.make_from = c.free.from;
    c.make_first = c.begun;
    c.free.from += c.make_many;
    c.begun += c.make_many;
    c.ready.to += c.make_many;
    c.bounce_many = min(waits + c.make_many, told.most);
    c.bounce_from = c.ready.from;
    c.ready.from += c.bounce_many;
    c.slow_many = min(c.slow.to - c.slow.from, told.most_slow);
    c.slow_from = c.slow.from;
    c.slow.from += c.slow_many;
    c.goes += c.slow_many;
    c.spent = c.slow_spent = 0;
    c.make_groups = groups(c.make_many);
    c.bounce_groups = groups(c.bounce_many);
    c.slow_groups = groups(c.slow_many);
    *e.counts = c;
}

[shader("compute")] [numthreads(64, 1, 1)]
void make(uint i : SV_DispatchThreadID)
{
    Engine* e = told.engine;
    Counts* c = e.counts;
    if (i >= c.make_many) return;
    uint64_t number = c.make_first + i, all_ = uint64_t(e.pixels.size.x) * e.pixels.size.y;
    uint sample = uint(number / all_);
    uint2 pixel = pixel_at(e.pixels.size, uint(number % all_));
    if (sample == 0)
    {
        // Every pixel begins at nothing here, just before it is needed. Emptying all of them at once is a gigabyte in one go, and a card
        // that has rested would keep the window waiting for it.
        uint place = place_of(e, pixel.x | (pixel.y << 16));
        e.pixels.samples[place] = 0;
        for (uint k = 0; k < SUMS; k++)
            if (uint64_t(e.pixels.sums[k]) != 0) e.pixels.sums[k][place] = {};
    }
    Chance chance = chance_of(pixel, sample, e.seed);
    float time = chance.two(0, IN_SHUTTER).x;
    float share;
    Asked a = camera_ray(e.view, e.pixels.size, pixel, chance.two(0, IN_PIXEL), chance.two(0, IN_LENS), time, share);
    Path p = {};
    p.pixel = pixel.x | (pixel.y << 16);
    p.sample_state = sample;
    p.from = a.from;
    p.way = pack_way(a.way);
    p.near = a.near;
    p.far = a.far;
    p.wide = pack_wide(float2(a.wide, a.grows));
    p.time_wave = uint(time * 65535.0);
    p.through = share;
    p.chance = ONLY_WAY;
    p.thing = NONE;
    uint path = e.free[in_ring(e, c.make_from + i)];
    e.paths[path] = p;
    e.ready[in_ring(e, c.ready.to - c.make_many + i)] = path;
}

float number(uint2 whole) { return float(whole.y) * 4096.0 + float(whole.x) / 1048576.0; }

// The mean of every pixel whose samples are all in. The others stay as they were until theirs are: half a path's light is a wrong picture.
[shader("compute")] [numthreads(8, 8, 1)]
void show(uint2 at : SV_DispatchThreadID)
{
    Engine* e = told.engine;
    uint2 size = e.pixels.size;
    if (any(at >= size)) return;
    uint64_t all_ = uint64_t(size.x) * size.y, begun = e.counts.begun;
    uint many = uint(begun / all_) + (turn_of(size, at) < uint(begun % all_) ? 1 : 0), i = at.y * size.x + at.x;
    if (many == 0 || e.pixels.samples[i] != many) return;
    float3 light = 0.0;
    for (uint k = 0; k < SUMS; k++)
    {
        if (uint64_t(e.pixels.sums[k]) == 0) continue;
        Sum* s = e.pixels.sums[k] + i;
        light += float3(number(s.all[0]), number(s.all[1]), number(s.all[2]));
    }
    pictures[e.picture][at] = float4(min(light / float(many), 65000.0), 1.0); // more does not fit its halves
}

// From light to a screen, so that all of it fits: the brightest gets closer and closer to white.
[shader("compute")] [numthreads(8, 8, 1)]
void screen(uint2 at : SV_DispatchThreadID)
{
    uint2 size = told.engine.pixels.size;
    if (any(at >= size)) return;
    float3 c = images[told.engine.picture][at].rgb * told.bright;
    c = c / (1.0 + max(c.r, max(c.g, c.b)));
    c = select(c < 0.0031308, 12.92 * c, 1.055 * pow(max(c, 1.0e-6), 1.0 / 2.4) - 0.055);
    pictures[told.into][at] = float4(c, 1.0);
}

struct Lays { uint from, into; uint2 size; };
[[vk::push_constant]] Lays lays;

// One image over all of another, larger or smaller, or gray.
[shader("compute")] [numthreads(8, 8, 1)]
void lay(uint2 at : SV_DispatchThreadID)
{
    if (any(at >= lays.size)) return;
    float3 c = lays.from == NONE ? 0.05 : look(lays.from, (float2(at) + 0.5) / float2(lays.size)).rgb;
    pictures[lays.into][at] = float4(c, 1.0);
}
