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
    uint2 pixel;
    uint sample = sample_at(e, c.make_first + i, pixel);
    if (sample == 0)
    {
        // Every pixel begins at nothing here, just before it is needed. Emptying all of them at once is a gigabyte in one go, and a card
        // that has rested would keep the window waiting for it.
        uint place = place_of(e, pixel.x | (pixel.y << 16));
        e.pixels.samples[place] = 0;
        for (uint k = 0; k < SUMS; k++)
            // lamps send light to pixels that are not begun yet, so that sum is emptied before
            if (uint64_t(e.pixels.sums[k]) != 0 && (k != BOUNCED || e.aims_many == 0)) e.pixels.sums[k][place] = {};
        if (uint64_t(e.pixels.kinds) != 0 && e.aims_many == 0) e.pixels.kinds[place] = {};
        // the first pixel of a tile is always begun before its others
        Finish* f = e.finish;
        if (uint64_t(f) != 0 && all(pixel % 8 == 0))
            for (uint k = 0; k < HEAPS; k++) f.missed[tile_of(f, pixel) * HEAPS + k] = 0;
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

// The mean of every pixel whose samples are all in. The others stay as they were until theirs are: half a path's light is a wrong picture.
[shader("compute")] [numthreads(8, 8, 1)]
void show(uint2 at : SV_DispatchThreadID)
{
    Engine* e = told.engine;
    uint2 size = e.pixels.size;
    if (any(at >= size)) return;
    uint many = begun_of(e, at), i = at.y * size.x + at.x;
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

struct Sees { Engine* engine; float3* learned; Grainy* into; uint looks; };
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
    uint some = half_of(many);
    other /= float(max(some, 1));
    float off = many < 2 ? UNKNOWN : dot(other - light, float3(0.212671, 0.715160, 0.072169)) * sqrt(float(some) / float(many - some));
    float3 up = sees.learned[2 * i] / sees.looks, color = sees.learned[2 * i + 1] / sees.looks;
    sees.into[i] = { light, off, { pack_half(up.xy), pack_half(float2(up.z, color.r)), pack_half(color.gb) } };
}

// How far a tile may still be from the picture that endless samples give, after the step to the screen, where 1 is white: 32 bytes, as `Judged` in
// src/finish.rs.
struct Judged
{
    float off;                   // the mean square over its pixels and the three colors
    float hidden;                // what lamps could still add that never got through
    float parts[SUMS];           // as `off`, with one of the sums alone
    uint samples;                // of all its pixels
};

struct Judges
{
    Engine* engine;
    Judged* into;
    float* curve;                // what a screen shows of light, see `shown`
    float room;                  // for so many stops brighter or darker the grain is judged too
    uint spare;
};
[[vk::push_constant]] Judges judges;

// As `Curve` in src/finish.rs: from FIRST_STOP on, 8 numbers a stop.
static const float FIRST_STOP = -14.0;
static const uint STEPS = 8, NUMBERS = 24 * STEPS + 1;
float shown(float light, float stops)
{
    light *= exp2(stops);
    float least = exp2(FIRST_STOP);
    if (light <= least) return judges.curve[0] * max(light, 0.0) / least;
    float at = min((log2(light) - FIRST_STOP) * float(STEPS), float(NUMBERS - 1));
    uint i = min(uint(at), NUMBERS - 2);
    return lerp(judges.curve[i], judges.curve[i + 1], at - float(i));
}

// How different these two look at most, in one color, over all that a person may do to the picture's brightness.
float apart(float a, float b)
{
    float most = abs(shown(a, 0.0) - shown(b, 0.0));
    if (judges.room > 0.0)
    {
        most = max(most, abs(shown(a, judges.room) - shown(b, judges.room)));
        most = max(most, abs(shown(a, -judges.room) - shown(b, -judges.room)));
    }
    return most;
}

// Half of the samples make one picture, and the rest another (`in_half`). Half of how far they are from each other is, on the whole, how far the
// mean of both is from the truth: a little less when one has more samples.
[shader("compute")] [numthreads(64, 1, 1)]
void judge(uint3 group : SV_GroupID, uint at : SV_GroupIndex)
{
    Engine* e = judges.engine;
    Pixels* p = &e.pixels;
    uint2 tiles = (p.size + 7) / 8;
    uint tile = (group.y * 1024 + group.x) * 64 + at;
    if (tile >= tiles.x * tiles.y) return;
    uint2 begin = 8 * uint2(tile % tiles.x, tile / tiles.x), end_ = min(begin + 8, p.size);
    Judged j = {};
    uint pixels = (end_.x - begin.x) * (end_.y - begin.y);
    for (uint y = begin.y; y < end_.y; y++)
        for (uint x = begin.x; x < end_.x; x++) j.samples += p.samples[y * p.size.x + x];
    float add = 0.0;
    if (uint64_t(e.finish) != 0)
    {
        // Tried n times without once getting through, a lamp lights the place, with 95 of 100 sureness, in less than 3 of n: see docs/DESIGN.md.
        for (uint k = 0; k < HEAPS; k++)
        {
            uint says = e.finish.missed[tile * HEAPS + k];
            if (says != FOUND_ONE) add = max(add, asfloat(says));
        }
        add *= 3.0 / float(max(j.samples, 1));
    }
    for (uint y = begin.y; y < end_.y; y++)
        for (uint x = begin.x; x < end_.x; x++)
        {
            uint i = y * p.size.x + x, many = p.samples[i], some = half_of(many);
            float one_many = float(max(some, 1)), other_many = float(max(many - some, 1)), share = sqrt(one_many * other_many) / float(max(many, 2));
            float3 sums_[2] = { 0.0, 0.0 }, off[SUMS];
            for (uint k = 0; k < SUMS; k++)
            {
                off[k] = 0.0;
                if (uint64_t(p.sums[k]) == 0) continue;
                Sum* s = p.sums[k] + i;
                float3 one, other;
                for (uint c = 0; c < 3; c++)
                {
                    uint2 half_ = s.half_[c], all_ = s.all[c];
                    uint2 rest = { all_.x - half_.x, all_.y - half_.y - (all_.x < half_.x ? 1 : 0) };
                    one[c] = number(half_) / one_many;
                    other[c] = number(rest) / other_many;
                }
                if (many < 2) one = other;
                sums_[0] += one;
                sums_[1] += other;
                off[k] = 0.5 * (one - other);
            }
            float3 mean = 0.5 * (sums_[0] + sums_[1]);
            for (uint c = 0; c < 3; c++)
            {
                float whole = share * apart(sums_[0][c], sums_[1][c]);
                j.off += whole * whole;
                for (uint k = 0; k < SUMS; k++)
                {
                    float part = share * apart(mean[c] + off[k][c], max(mean[c] - off[k][c], 0.0));
                    j.parts[k] += part * part;
                }
                if (add > 0.0) j.hidden += apart(mean[c] + add, mean[c]);
            }
        }
    float each = 1.0 / float(3 * pixels);
    j.off *= each;
    j.hidden *= each;
    for (uint k = 0; k < SUMS; k++) j.parts[k] *= each;
    judges.into[tile] = j;
}
