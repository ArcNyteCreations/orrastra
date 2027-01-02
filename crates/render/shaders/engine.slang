// SPDX-License-Identifier: GPL-3.0-or-later
// What all programs of a render share: where everything lies, the queues, and how light is added up (src/tracer.rs is the other half).
module engine;
import paths;
import records;
import random;
import shapes;
import subject;
import camera;
import light;

// A queue is a ring of path numbers. What is put in counts up `to`, what is taken `from`; both only grow. A ring has room for twice all
// paths, so that what one step takes out is not written over by what it puts in.
public struct Ends { public uint from, to; };

// What the programs count. All of it only grows, and the log reads it a few works late.
public struct Counts
{
    public Ends ready, slow, free;
    public uint64_t begun;                       // samples of pixels
    // What this work takes, from where on, and as many groups. `plan` writes it.
    public uint make_many, bounce_many, slow_many;
    public uint make_from, bounce_from, slow_from;
    public uint64_t make_first;
    public uint make_groups[3], bounce_groups[3], slow_groups[3], throw_groups[3];
    public uint64_t throw_first;                 // and the light that lamps send out: see thrown.slang
    public uint throw_many;
    // Since the render began.
    public uint ended;                           // samples
    public uint bounces;                         // surfaces that paths came to
    public uint shadows;
    public uint slowed, slowed_shadows;          // rays that one go was not enough for
    public uint goes;                            // works those took, one ray each
    public uint bad, capped;                     // light that was no number, or more than a sum takes at once
    public uint cut;                             // paths that came to their last surface inside of glass or water: that looks darker than it is
    public uint crowded;                         // times that a path was inside of more clear things than it can keep
    public uint spent, slow_spent, shadow_spent;  // what the bounces, the slow rays and the shadow rays of this work cost: `spent` in cost.slang
};

// A render with a noise limit (src/finish.rs) goes in rounds: in each, the tiles of 8 by 8 pixels that are not clean yet get more samples.
public struct Tile
{
    public uint until;               // samples each of its pixels gets, as far as is settled
    public uint first;               // in the order of this round, where its pixels begin. NONE: it is clean, and not in it
};
// Tiles side by side in that order.
public struct Run { public uint first, turn; };   // the place in the round, and `turn_of` the pixel that is there

// Lamps whose light never came through to a tile, in so many heaps: in each the strongest that one of them would have given a sample, as the
// bits of a number, or FOUND_ONE once a lamp of the heap got through.
public static const uint HEAPS = 64;
public static const uint FOUND_ONE = 0xffffffff;

public struct Finish
{
    public uint64_t before;          // samples of pixels that were begun before this round
    public uint pixels;              // in this round
    public uint from;                // samples that each of them has already
    public uint runs_many;
    public uint tiles_wide;
    public Tile* tiles;
    public uint* missed;             // HEAPS for each tile
    public Run* runs;
};

public struct Engine
{
    public Subject subject;
    public View view;
    public Pixels pixels;
    public Path* paths;
    public ShadowRay* shadows;
    public uint* ready; public uint* slow; public uint* free;
    public Counts* counts;
    public uint paths_most;          // a power of two
    public uint bounces_most;        // surfaces a path comes to
    public uint seed;
    public uint picture;             // light, one image for all of it
    public uint2 inside;             // the clear things among triangles and balls that the eye is in: see inside.slang
    public float most_bounced;       // light that one path finds by chance after its first surface, at once. 0: as much as there is
    public float least_alpha;        // of the facets that a path meets once it came off something dull
    public Shutter shutter;
    public Aim* aims;                // where chosen lamps send their light by themselves: see thrown.slang
    public uint aims_many; public uint spare;
    public Finish* finish;           // 0 without a noise limit: then all pixels get the same
};

public struct Told
{
    public Engine* engine;
    public uint most;                // paths that take a bounce in this work
    public uint most_slow;           // rays that go on
    public uint64_t until;           // no sample begins from this number on
    public uint2 rows;               // `glance`: from here on, so many
    public uint spent_most;          // once its bounces cost so much, the paths left wait for the next work; the slow rays too, and shadow rays at half of it
    public uint spare;
};

public uint in_ring(Engine* e, uint at) { return at & (2 * e.paths_most - 1); }

public uint2 pixel_of(uint packed) { return uint2(packed & 0xffff, packed >> 16); }
public uint place_of(Engine* e, uint packed) { return (packed >> 16) * e.pixels.size.x + (packed & 0xffff); }

// The pixels of a picture in squares of 8 by 8, row after row: rays that start together go nearly the same way.
public uint2 pixel_at(uint2 size, uint i)
{
    uint band = i / (8 * size.x), high = min(8, size.y - 8 * band), left = i - band * 8 * size.x;
    uint square = left / (8 * high), wide = min(8, size.x - 8 * square);
    left -= square * 8 * high;
    return uint2(8 * square + left % wide, 8 * band + left / wide);
}
public uint turn_of(uint2 size, uint2 pixel)
{
    uint2 square = pixel / 8, in_ = pixel % 8;
    return square.y * 8 * size.x + square.x * 8 * min(8, size.y - 8 * square.y) + in_.y * min(8, size.x - 8 * square.x) + in_.x;
}

public uint tile_of(Finish* f, uint2 pixel) { return pixel.y / 8 * f.tiles_wide + pixel.x / 8; }

// The sample of a pixel that is begun as number `number` of all.
public uint sample_at(Engine* e, uint64_t number, out uint2 pixel)
{
    uint2 size = e.pixels.size;
    Finish* f = e.finish;
    if (uint64_t(f) == 0)
    {
        uint64_t all_ = uint64_t(size.x) * size.y;
        pixel = pixel_at(size, uint(number % all_));
        return uint(number / all_);
    }
    number -= f.before;
    uint at = uint(number % f.pixels), low = 0, high = f.runs_many;
    while (high - low > 1)
    {
        uint middle = (low + high) / 2;
        if (f.runs[middle].first <= at) low = middle; else high = middle;
    }
    pixel = pixel_at(size, f.runs[low].turn + at - f.runs[low].first);
    return f.from + uint(number / f.pixels);
}

// How many samples of a pixel are begun.
public uint begun_of(Engine* e, uint2 pixel)
{
    uint2 size = e.pixels.size;
    uint64_t begun = e.counts.begun;
    uint turn = turn_of(size, pixel);
    Finish* f = e.finish;
    if (uint64_t(f) == 0)
    {
        uint64_t all_ = uint64_t(size.x) * size.y;
        return uint(begun / all_) + (turn < uint(begun % all_) ? 1 : 0);
    }
    Tile tile = f.tiles[tile_of(f, pixel)];
    if (tile.first == NONE) return tile.until;
    begun -= f.before;
    uint place = tile.first + turn - turn_of(size, pixel / 8 * 8);
    return f.from + uint(begun / f.pixels) + (place < uint(begun % f.pixels) ? 1 : 0);
}

// Notes for the tile of a pixel whether a lamp got through to it: `light` is what came, `would` what would have with nothing in the way.
public void note_lamp(Engine* e, uint pixel, uint lamp, float3 light, float3 would)
{
    Finish* f = e.finish;
    if (uint64_t(f) == 0) return;
    uint tile = tile_of(f, pixel_of(pixel));
    // The first 64 lamps have a heap each. Of more, others share one in each tile, so that what one misses a tile beside it sees.
    uint heap = (lamp + (lamp >> 6) * (1 + 2 * (tile & 31))) & (HEAPS - 1);
    uint* to = f.missed + tile * HEAPS + heap;
    uint says = any(light > 0.0) ? FOUND_ONE : asuint(min(max(would.x, max(would.y, would.z)), MOST));
    if (*to < says) InterlockedMax(*to, says);
}

// What 1 of light is stands at the top of src/subject.rs.
static const float ONE = 1048576.0;          // 1 of light in a sum
static const float MOST = 16777216.0;        // of light, from one path at once: 256 thousand samples of it still fit

void add_whole(uint2* to, float v)
{
    uint high = uint(v / 4294967296.0), low = uint(v - float(high) * 4294967296.0), old;
    InterlockedAdd((*to).x, low, old);
    high += old + low < old ? 1 : 0;
    if (high != 0) InterlockedAdd((*to).y, high);
}

// By the pixel's place in the whole picture, so a part of it comes out as it does in there.
public Chance chance_at(Engine* e, uint2 pixel, uint sample) { return chance_of(uint2(int2(pixel) + e.view.begin), sample, e.seed); }

// Which of `Kinds` light belongs to that no surface has done anything with: one of the two seen themselves. For all else see `Split`.
public struct Of { public Split split; public uint seen; };

public Of off_first(Split split) { return { split, GLOWING }; }
public Of seen_itself(uint seen) { return { {}, seen }; }

// The most that light from a lamp that was asked may be at once, in limits of what is found by chance. Where glass gathers light it is strong,
// but the picture is the mean of its samples: what is a speck among 64 of them is none among 1024. So the limit rises with the samples, one
// of them never stands out, a quick picture is calm, and a long one keeps the light.
static const float ASKED_MOST = 30.0;
static const float ASKED_RISES = 1.0 / 32.0; // with each sample
public float asked_most(uint sample) { return clamp(float(sample) * ASKED_RISES, 1.0, ASKED_MOST); }
// What a lamp sends out by itself is no speck at all: many small parts make one pattern.
public static const float SENT_MOST = 1.0e30;

// Adds light to a pixel, in whole numbers: they come out the same in any order. What is left below 1 counts as 1 as often as it is large,
// by the path's own random number. `limits`: how many times the limit on bounced light it may be.
public void give(Engine* e, uint pixel, uint sample, uint bounce, uint sum, float3 light, Of of, float limits = 1.0)
{
    if (!all(light >= 0.0) || any(isinf(light))) { InterlockedAdd(e.counts.bad, 1); return; }
    if (all(light == 0.0)) return;
    float much = max(light.x, max(light.y, light.z)), most = e.most_bounced * limits;
    if (sum == BOUNCED && most > 0.0 && much > most) light *= most / much;
    if (any(light > MOST)) { InterlockedAdd(e.counts.capped, 1); light = min(light, MOST); }
    float3 v = floor(light * ONE + chance_at(e, pixel_of(pixel), sample).two(bounce, ROUNDING).x);
    Sum* to = e.pixels.sums[sum] + place_of(e, pixel);
    for (uint i = 0; i < 3; i++)
    {
        if (v[i] == 0.0) continue;
        add_whole(&to.all[i], v[i]);
        if (in_half(sample)) add_whole(&to.half_[i], v[i]);
    }
    if (!THERE_ARE_KINDS || uint64_t(e.pixels.kinds) == 0) return;
    Kinds* kinds = e.pixels.kinds + place_of(e, pixel);
    uint beside = of.split.again ? 1 : 0, rest = of.split.air ? IN_AIR : of.split.through ? PASSED_ON : SHINING;
    for (uint i = 0; i < 3; i++)
    {
        // in steps that `v` can lose without rounding, so the two are `v` again to the last bit
        float step = max(asfloat(asuint(v[i]) & 0x7f800000) / 8388608.0, 1.0);
        float scattered = of.split.known ? floor(v[i] / step * of.split.scattered[i]) * step : 0.0;
        if (scattered > 0.0) add_whole(&kinds.all[SCATTERED + beside][i], scattered);
        if (v[i] > scattered) add_whole(&kinds.all[!of.split.known ? of.seen : rest + beside][i], v[i] - scattered);
    }
}

public void put_ready(Engine* e, uint path) { uint at; InterlockedAdd(e.counts.ready.to, 1, at); e.ready[in_ring(e, at)] = path; }
public void put_slow(Engine* e, uint path) { uint at; InterlockedAdd(e.counts.slow.to, 1, at); e.slow[in_ring(e, at)] = path; }

// The path is over, and its place is free.
public void end(Engine* e, uint path, uint pixel)
{
    InterlockedAdd(e.pixels.samples[place_of(e, pixel)], 1);
    InterlockedAdd(e.counts.ended, 1);
    uint at;
    InterlockedAdd(e.counts.free.to, 1, at);
    e.free[in_ring(e, at)] = path;
}

// How many paths chosen lamps send out for each sample of all pixels, and by when so many samples of pixels are begun.
public uint throws_of(Engine* e) { return max(e.pixels.size.x * e.pixels.size.y / 4, 1); }
public uint64_t thrown_by(Engine* e, uint64_t begun)
{
    uint64_t all_ = uint64_t(e.pixels.size.x) * e.pixels.size.y, many = throws_of(e), from = 0;
    if (uint64_t(e.finish) != 0) { begun -= e.finish.before; all_ = e.finish.pixels; from = uint64_t(e.finish.from) * many; }
    return from + begun / all_ * many + begun % all_ * many / all_;
}
