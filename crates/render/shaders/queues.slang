// SPDX-License-Identifier: GPL-3.0-or-later
// The steps of a render that ask no ray: what each work does, new paths, and the picture.
import table;
import random;
import paths;
import shapes;
import records;
import material;
import subject;
import camera;
import engine;
import groups;
import grainy;

[[vk::push_constant]] Told told;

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
    c.spent = c.slow_spent = c.shadow_spent = 0;
    c.make_groups = groups(c.make_many);
    c.bounce_groups = groups(c.bounce_many);
    c.slow_groups = groups(c.slow_many);
    c.throw_many = 0;
    if (e.aims_many != 0)
    {
        uint64_t to = thrown_by(e, c.begun);
        c.throw_first = thrown_by(e, c.make_first);
        c.throw_many = uint(to - c.throw_first);
    }
    c.throw_groups = groups(c.throw_many);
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
            // lamps send light to pixels that are not begun yet, so that sum and the layers are emptied before
            if (uint64_t(e.pixels.sums[k]) != 0 && (k != BOUNCED || e.aims_many == 0)) e.pixels.sums[k][place] = {};
        for (uint k = 0; k < e.layers.many && e.aims_many == 0; k++) e.layers.all[k][place] = {};
    }
    Chance chance = chance_at(e, pixel, sample);
    float2 inside = chance.two(0, IN_PIXEL);
    float time = time_of(e.shutter, &e.view, pixel, inside, chance.two(0, IN_SHUTTER).x), share;
    Asked a = camera_ray(view_at(&e.view, time), pixel, inside, chance.two(0, IN_LENS), time, share);
    Path p = {};
    p.pixel = pixel.x | (pixel.y << 16);
    p.sample_state = sample | ASKS;
    p.from = a.from;
    p.way = pack_way(a.way);
    p.near = a.near;
    p.far = a.far;
    p.wide = pack_wide(float2(a.wide, a.grows));
    p.time_wave = uint(time * 65535.0 + 0.5);
    p.through = share;
    p.chance = ONLY_WAY;
    p.thing = NONE;
    p.inside = e.inside;
    uint path = e.free[in_ring(e, c.make_from + i)];
    e.paths[path] = p;
    e.ready[in_ring(e, c.ready.to - c.make_many + i)] = path;
}

float number(uint2 whole) { return float(whole.y) * 4096.0 + float(whole.x) / 1048576.0; }

// `mixes` 0: the groups of lamps stay as they were rendered.
struct Shows { Engine* engine; Mix* mix; uint mixes, newly; };
[[vk::push_constant]] Shows shows;

// The mean of every pixel whose samples are all in. The others stay as they were until theirs are: half a path's light is a wrong picture.
// But when it is `newly` mixed they can't, and show what they have.
[shader("compute")] [numthreads(8, 8, 1)]
void show(uint2 at : SV_DispatchThreadID)
{
    Engine* e = shows.engine;
    uint2 size = e.pixels.size;
    if (any(at >= size)) return;
    uint64_t all_ = uint64_t(size.x) * size.y, begun = e.counts.begun;
    uint many = uint(begun / all_) + (turn_of(size, at) < uint(begun % all_) ? 1 : 0), i = at.y * size.x + at.x;
    if (many == 0 || e.pixels.samples[i] != many && shows.newly == 0) return;
    if (shows.newly != 0) many = max(e.pixels.samples[i], 1);
    float3 light = 0.0;
    if (shows.mixes != 0) light = mixed(&e.pixels, e.layers, shows.mix, i);
    else for (uint k = 0; k < SUMS; k++)
    {
        if (uint64_t(e.pixels.sums[k]) == 0) continue;
        Sum* s = e.pixels.sums[k] + i;
        light += float3(number(s.all[0]), number(s.all[1]), number(s.all[2]));
    }
    pictures[e.picture][at] = float4(min(light / float(many), 65000.0), 1.0); // more does not fit its halves
}

struct Sees { Engine* engine; float3* learned; Grainy* into; Mix* mix; uint looks, mixes; };
[[vk::push_constant]] Sees sees;

// What is to be known of every pixel before its grain is taken out. Of pictures that are finished.
[shader("compute")] [numthreads(64, 1, 1)]
void see(uint3 group : SV_GroupID, uint at : SV_GroupIndex)
{
    Pixels* p = &sees.engine.pixels;
    uint i = (group.y * 1024 + group.x) * 64 + at;
    if (i >= p.size.x * p.size.y) return;
    float3 light = 0.0, other = 0.0;
    for (uint k = 0; k < SUMS; k++)
    {
        if (uint64_t(p.sums[k]) == 0) continue;
        Sum* s = p.sums[k] + i;
        light += float3(number(s.all[0]), number(s.all[1]), number(s.all[2]));
        other += float3(number(s.half_[0]), number(s.half_[1]), number(s.half_[2]));
    }
    uint many = p.samples[i];
    light /= float(max(many, 1));
    other /= float(max(many / 2, 1));
    float3 bright = { 0.212671, 0.715160, 0.072169 };
    float off = many < 2 ? UNKNOWN : dot(other - light, bright);
    if (sees.mixes != 0)
    {
        // layers don't keep the light of every other sample, so the grain counts as much of the light as it did
        float before = dot(light, bright);
        light = mixed(p, sees.engine.layers, sees.mix, i) / float(max(many, 1));
        if (many >= 2 && before > 0.0) off *= dot(light, bright) / before;
    }
    float3 up = sees.learned[2 * i] / sees.looks, color = sees.learned[2 * i + 1] / sees.looks;
    sees.into[i] = { light, off, { pack_half(up.xy), pack_half(float2(up.z, color.r)), pack_half(color.gb) } };
}
