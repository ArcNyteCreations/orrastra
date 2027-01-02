// SPDX-License-Identifier: GPL-3.0-or-later
// Rays that a material itself sends, to know what is around it. Each takes our own walk with a limit of its own, so what it finds depends on
// the ray alone. One that comes to no end met nothing.
// The bevel follows Cycles (kernel/svm/bevel.h). SPDX-FileCopyrightText: 2011-2026 Blender Foundation. Licence of that file: Apache-2.0.
module probes;
import paths;
import shapes;
import records;
import subject;
import light;
import lamps;
import forms;
import camera;
import random;
import walk;
import cost;

// What is rendered, and by which camera: set where a program begins.
public static Subject* scene_there = nullptr;
public static View* seen_by = nullptr;
// The camera at a moment of the shutter.
#ifdef MOVES
public typealias OneView = View;
public OneView seen_at(float time) { return view_at(seen_by, time); }
public View all_of(OneView v) { return v; }
#else
public typealias OneView = View*;
public OneView seen_at(float time) { return seen_by; }
public View all_of(OneView v) { return *v; }
#endif

// The place that is asked.
public struct Here
{
    public float3 place, up, eye;        // along the form's own axes, in meters
    public float wide;
    public float3 at, faces, back;       // the same in the world: the place, off the surface, to the eye
    public float far;                    // how long the ray was
    public bool inside, shadow;
    public uint bounce, history;         // of the path: see paths.slang
    public Object* object;
    public uint number;                  // of that object
    public uint material;
    public float off, time;              // how far from here another ray has to start; when in the shutter
    public float pick;                   // by chance
    public float* columns;               // what the corners around it say: see `columns_at` in plain.slang
    public uint columns_many, thing;
    public float3 part;                  // how much each of them counts
};

// A ray looks into so many boxes at most, `goes` times this: one of many gives up sooner, one alone has to get through a forest.
static const uint GO_BOXES = 256, GOES = 4, GOES_ALONE = 64;

bool probe(Asked a, uint goes, out Met met)
{
    met = nothing(a.far);
    Stand stand = START;
    for (uint k = 0; k < goes; k++)
        if (walk(scene_there, a, met, stand, GO_BOXES, MARCH_SOLIDS)) return met.thing != NONE;
    met = nothing(a.far);
    return false;
}

float3 off_from(Here h, float3 to) { return h.at + h.faces * (dot(h.faces, to) >= 0.0 ? h.off : -h.off); }

// Two numbers by chance for ray `k` of `many`. Over all rays they lie evenly.
float2 chance_for(Here h, uint k, uint many)
{
    uint seed = mix(asuint(h.pick), 0x51ed), own = mix(seed, k + 1);
    float even = frac(float(k) * 0.61803399 + float(seed) * 2.3283064e-10);
    return { (float(k) + min(float(own) * 2.3283064e-10, 0.9999)) / float(many), even };
}

float3 across(float3 z) { return normalize(cross(abs(z.z) < 0.9 ? float3(0, 0, 1) : float3(1, 0, 0), z)); }

float near_enough(float radius, float r) { float left = max(1.0 - r / radius, 0.0); return left * left * left; }

// How far out of a circle of 1 a place lies that is taken by `near_enough`.
float out_at(float u)
{
    float t = 0.25;
    for (uint i = 0; i < 10; i++)
    {
        float t2 = t * t, t3 = t2 * t, off = 10.0 * t2 - 20.0 * t3 + 15.0 * t2 * t2 - 4.0 * t2 * t3 - u, steep = 20.0 * t * (1.0 - t) * (1.0 - t) * (1.0 - t);
        if (abs(off) < 1.0e-6 || steep == 0.0) break;
        t = saturate(t - off / steep);
    }
    return t;
}

// The questions, in the order of src/material/formulas.rs.
static const uint OPEN = 0;      // How much of what is around is open.
static const uint ROUNDED = 1;   // Which way it would face if its edges were round: the mean of how its own surfaces around face.
static const uint AHEAD = 2;     // What a ray meets that starts anywhere: which way that faces, toward where it came from, and how far it is.
static const uint LIT = 3;       // The light of a lamp, or of all (below 0), on a white surface, and how much of it is no shadow. Of suns only by now: lamp 0 is the strongest.
// Whether a drawn line is here, for what the camera sees itself: rays to all sides, as far as the line is wide, say what is beside it
// (Choudhury and Parker, 2009). The width is in pixels of a picture 1080 high.
static const uint LINE = 4;
static const uint SUNS_MOST = 16; // that LIT asks
static const uint HITS = 4;      // that one ray of ROUNDED goes through

// What rays from here say. `x` has the numbers of the question. `yes` and `other` are what it is about: in OPEN the inside, and only its own
// object; in AHEAD only its own object, and whether that is all that is asked; in LIT shine; in LINE outlines.
//
// All questions share one place where a ray is asked: each more would make the program as long again as all the rest of it.
public float4 sent(Here h, uint which, uint many, bool yes, bool other, float x[16])
{
    float3 n = { x[0], x[1], x[2] };
    float4 answer = 0.0;
    float3 axes[3] = { h.faces, across(h.faces), 0.0 }, sum = 0.0, to = 0.0;
    axes[2] = cross(axes[0], axes[1]);
    float radius = x[3], taken = 0.0, near = 0.0;
    uint side = 0, rays = many, free = 0;
    Asked a = { h.at, h.faces, 0.0, 0.0, h.wide, 0.0, h.time, false, true, 0 };
    Lights* l = scene_there.lights;
    Shapes* s = &scene_there.shapes;
    Materials* all = scene_there.materials;
    float2 on = 0.0;
    switch (which)
    {
    case OPEN:
    {
        float long_ = length(n);
        if (!(radius > 0.0) || !(long_ > 0.0)) return 1.0;
        axes[0] = n * ((yes ? -1.0 : 1.0) / long_);
        axes[1] = across(axes[0]);
        axes[2] = cross(axes[0], axes[1]);
        a.any = !other;
        a.only = other ? h.number + 1 : 0;
        a.far = radius;
        break;
    }
    case ROUNDED:
        // nobody sees it in blurred light, and it is dear
        if (!(radius > 0.0) || (h.bounce > 0 && (h.history & WAS_SHARP) == 0)) return float4(n, 0.0);
        rays = HITS * many;
        a.only = h.number + 1;
        break;
    case AHEAD:
    {
        a.way = { x[3], x[4], x[5] };
        float long_ = length(a.way);
        answer = other ? float4(0.0) : float4(0.0, 0.0, 0.0, -1.0);
        if (!(long_ > 0.0) || !(x[6] > 0.0)) return answer;
        a.way /= long_;
        a.from = distance(n, h.at) <= h.off ? off_from(h, a.way) : n;
        a.far = x[6];
        a.only = yes ? h.number + 1 : 0;
        rays = 1;
        break;
    }
    case LIT:
        if (x[0] > 0.5) return 0.0;
        n = { x[1], x[2], x[3] };
        a.far = ENDLESS;
        a.any = true;
        rays = min(l.suns_many - l.skies_many, SUNS_MOST);
        break;
    default:
        if (seen_by == nullptr || h.bounce > 0 || (h.history & PASSES) != 0 || !(x[0] > 0.0)) return 0.0;
        on = on_picture(all_of(seen_at(h.time)), h.at).xy;
        rays = 16;
        break;
    }
    for (uint k = 0; k < rays; k++)
    {
        float share = 1.0;
        if (which == OPEN)
        {
            float2 u = chance_for(h, k, many);
            float r = sqrt(u.x), turn = 2.0 * PI * u.y;
            a.way = normalize(axes[1] * (r * cos(turn)) + axes[2] * (r * sin(turn)) + axes[0] * sqrt(max(1.0 - u.x, 0.0)));
            a.from = off_from(h, a.way);
        }
        else if (which == ROUNDED && k % HITS == 0)
        {
            float2 u = chance_for(h, k / HITS, many);
            side = u.x < 0.5 ? 0 : u.x < 0.75 ? 1 : 2;
            float turn = 2.0 * PI * (side == 0 ? u.x * 2.0 : (u.x - (side == 1 ? 0.5 : 0.75)) * 4.0);
            float3 z = axes[side], e = axes[side == 0 ? 1 : 0], f = axes[side == 2 ? 1 : 2];
            float r = out_at(u.y) * radius, high = sqrt(max(radius * radius - r * r, 0.0));
            taken = near_enough(radius, r);
            a.from = h.at + z * high + e * (r * cos(turn)) + f * (r * sin(turn));
            a.way = -z;
            a.near = 0.0;
            a.far = 2.0 * high;
        }
        else if (which == LIT)
        {
            OneLamp sun = lamp_at(l, k, h.time);
            if (x[0] >= 0.0 && sun.number != l.sun_number) continue;
            float2 u = chance_for(h, k, rays);
            u.x = frac(u.x * float(rays)); // each over the whole of its sun
            a.way = around(sun.at, u, u.x * sun.half_x * saturate(x[5]));
            taken = max(dot(n, a.way), 0.0);
            if (yes && taken > 0.0)
            {
                float a2 = max(x[4] * x[4] * x[4] * x[4], 1.0e-6), nh = max(dot(n, normalize(a.way + h.back)), 0.0), low = nh * nh * (a2 - 1.0) + 1.0;
                taken *= 0.25 * a2 / (low * low);
            }
            if (taken <= 0.0 || dot(a.way, h.faces) <= 0.0) continue;
            to = falls_from(sun) * in_truth(sun.flags) * through(sun, h.at, a.way, ENDLESS) * (taken / PI);
            sum += to;
            a.from = off_from(h, a.way);
        }
        else if (which == LINE)
        {
            // the whole width for its outline, which lies inside of it, and half of it for lines that have both sides
            float wide = x[0] * float(seen_by.whole.y) / 1080.0 * (k < 8 ? 1.0 : 0.5), turn = (float(k) + h.pick) * 0.25 * PI;
            a = camera_ray(all_of(seen_at(h.time)), 0, on + wide * float2(cos(turn), sin(turn)), 0.5, h.time, share);
            if (share <= 0.0) continue;
        }
        Met met;
        bool there = probe(a, rays == 1 || which == LIT ? GOES_ALONE : GOES, met);
        Touched t = {};
        if (there && which != OPEN && which != LIT) t = touched(s, a, met);
        float3 up = dot(t.up, a.way) > 0.0 ? -t.up : t.up;
        uint material = there ? material_of(s, met.thing) : 0;
        bool solid = there && is_solid(all, material);
        switch (which)
        {
        case OPEN: free += !there || (a.any && !solid) ? 1 : 0; break;
        case ROUNDED:
        {
            if (!there) { k |= HITS - 1; break; }
            float3 chances = float3(0.5, 0.25, 0.25) * abs(float3(dot(axes[0], t.up), dot(axes[1], t.up), dot(axes[2], t.up)));
            float w = chances[side] / max(dot(chances, chances), 1.0e-12) * near_enough(radius, distance(t.at, h.at)) / max(taken, 1.0e-12);
            sum += w * t.up;
            a.near = met.far + 2.0 * t.off;
            if (a.near >= a.far) k |= HITS - 1;
            break;
        }
        case AHEAD:
            if (there) answer = other ? float4(object_of(s, met.thing) == h.number ? 1.0 : 0.0) : float4(up, met.far);
            break;
        case LIT: if (!solid) answer.xyz += to; break;
        default:
        {
            bool same = there && (many == 0 ? object_of(s, met.thing) == h.number : many == 1 ? material == h.material : all.all[material].group == all.all[h.material].group);
            if (!same)
            {
                // whatever is nearer has the line, and so has what stands on something: the ground right before it doesn't hide it
                float beside = distance(a.from + a.way * h.far, h.at);
                if (yes && (!there || h.far <= met.far || distance(t.at, h.at) <= 6.0 * beside)) return 1.0;
                break;
            }
            if (k < 8) break;
            float3 step_ = t.at - h.at;
            if (dot(up, h.faces) < x[2] || (x[1] > 0.0 && min(abs(dot(step_, h.faces)), abs(dot(step_, up))) > x[1])) return 1.0;
            break;
        }
        }
    }
    if (which == OPEN) return float(free) / float(many);
    if (which == ROUNDED)
    {
        float long_ = length(sum);
        if (!(long_ > 0.0)) return float4(n, 0.0);
        float3 o = n + sum * ((h.inside ? -1.0 : 1.0) / long_) - h.faces;
        return float4(dot(o, o) > 1.0e-12 ? normalize(o) : n, 0.0);
    }
    if (which == LIT && any(sum > 0.0)) answer.w = dot(answer.xyz, 1.0) / dot(sum, 1.0);
    return answer;
}

// The same where no ray is sent: as if nothing was around.
public float4 unsent(uint which, bool other, float x[16])
{
    switch (which)
    {
    case OPEN: case LIT: return 1.0;
    case ROUNDED: return { x[0], x[1], x[2], 0.0 };
    case AHEAD: return other ? float4(0.0) : float4(0.0, 0.0, 0.0, -1.0);
    default: return 0.0;
    }
}
