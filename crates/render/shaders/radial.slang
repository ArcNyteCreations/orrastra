// SPDX-License-Identifier: GPL-3.0-or-later
// From Cycles' kernel/svm/radial_tiling_shared.h, SPDX-FileCopyrightText: 2024-2025 Blender Authors, Apache-2.0.
// Blender's Radial Tiling, as crates/geometry (radial.rs) has it.
module radial;

static const float PI = 3.14159265;

float root(float x) { return sqrt(max(x, 0.0)); }
float over(float a, float b) { return b == 0.0 ? 0.0 : a / b; }

struct Corner
{
    float flat, round, much;

    float soft() { return (1.0 - much) * round; }
    float ending(float out_) { return soft() * (0.5 * out_ + 0.5) + much * round; }
    float end(float out_) { return out_ * tan(flat) + ending(out_); }
    float along(float long_, float near)
    {
        float into = round - abs(near), s = soft(), straight = long_ * cos(flat);
        return long_ * sin(flat) + (into < s ? straight * into + over(0.5 * (1.0 - straight) * into * into, s) : s * (0.5 * straight - 0.5) + into);
    }
    float share(float out_, float long_, float near)
    {
        float last = long_ * sin(flat) + ending(long_ * cos(flat)), first = end(out_);
        return first + (last - first) * over(round - abs(near), round);
    }
};

static bool evens;       // the way along a side goes to 1
static float a;          // the angle in the slice

float side(float half_, float along, float end)
{
    along = a < half_ ? -along : along;
    return evens ? over(along, end) : along;
}

float bevel(float half_, float much) { return half_ - atan((1.0 - much) * tan(half_)); }

float4 at_corner(Corner all_, float half_, float much, float long_, float start)
{
    float near = a - (a > half_ ? 2.0 * half_ : 0.0), c = (1.0 - much) / cos(half_), x = cos(near) * c;
    float out_ = over(long_, x + root(x * x + much * much - c * c));
    return { out_, side(half_, all_.along(long_, near), all_.share(out_, long_, near)), all_.end(1.0), start + half_ };
}

float4 slice(float2 p, float sides, float much)
{
    float long_ = length(p), angle = atan2(p.y, p.x) + (p.y < 0.0 ? 2.0 * PI : 0.0);
    float half_ = PI / sides, step_ = 2.0 * half_, start = floor(angle / step_) * step_;
    a = angle - start;
    float last = PI - floor(sides) * half_, from = 2.0 * PI - 2.0 * last;
    bool even = frac(sides) == 0.0, narrow_one = !even && angle >= from;
    // straight above the side of this slice, or of the narrow last one
    float own = !even && (much == 0.0 ? narrow_one : false) ? last : half_;
    float flat_out = long_ * cos(own - a), flat_along = flat_out * tan(abs(own - a));
    float round = bevel(half_, much);
    Corner all_ = { half_ - round, round, much };

    if (even)
    {
        if (much == 0.0)
        {
            if (sides == 2.0) return { flat_out, a < half_ ? -flat_along : flat_along, 0.0, start + half_ };
            return { flat_out, side(half_, flat_along, flat_out * tan(half_)), tan(half_), start + half_ };
        }
        if (much == 1.0) return { long_, side(half_, abs(half_ - a), half_), half_, start + half_ };
        if (a >= step_ - round || a < round) return at_corner(all_, half_, much, long_, start);
        return { flat_out, side(half_, flat_along, all_.end(flat_out)), all_.end(1.0), start + half_ };
    }

    float ratio = over(cos(half_), cos(last));
    if (much == 0.0)
    {
        if (!narrow_one) return { flat_out, side(half_, flat_along, flat_out * tan(half_)), tan(half_), start + half_ };
        return { ratio * flat_out, side(last, ratio * flat_along, ratio * flat_out * tan(last)), tan(last), start + last };
    }
    float inner = much == 1.0 ? last : bevel(last, much);
    float radius = much * over(tan(last), tan(0.5 * (half_ + last)));
    float2 c = much == 1.0 ? float2(cos(last), sin(last)) : float2(over(cos(inner), cos(last - inner)), over(sin(inner), cos(last - inner)));
    float2 middle = { c.x - radius * cos(last), radius * sin(last) - c.y };
    float outer = atan(over(middle.y + radius * sin(half_), middle.x + radius * cos(half_)));
    Corner beside = { half_ - outer, outer, 1.0 - over(tan(half_ - outer), tan(half_)) }, narrow = { last - inner, inner, much };
    float wide = half_, wide_last = ratio * last;
    if (much != 1.0)
    {
        wide = all_.end(1.0);
        wide_last = tan(narrow.flat) + ratio * (narrow.soft() * (over(0.5, ratio) + 0.5) + much * inner);
    }

    if (angle >= outer && angle < from - outer)
    {
        bool ends = angle >= from - half_ || angle < half_;
        bool straight = much == 1.0 ? ends : (a >= round && a < step_ - round) || angle >= from - round || angle < round;
        if (straight) return { flat_out, side(half_, flat_along, ends ? beside.end(flat_out) : all_.end(flat_out)), wide, start + half_ };
        if (much == 1.0) return { long_, side(half_, abs(half_ - a), half_), half_, start + half_ };
        return at_corner(all_, half_, much, long_, start);
    }
    if (much != 1.0 && angle >= from + inner && angle < 2.0 * PI - inner)
    {
        float out_ = long_ * cos(last - a), along = out_ * tan(abs(last - a));
        return { ratio * out_, side(last, ratio * along, ratio * narrow.end(out_)), wide_last, start + last };
    }
    float near = atan2(p.y, p.x);
    if (angle >= from - outer && angle < 2.0 * PI - last) near = -(near + 2.0 * last);
    float reach = sin(near) * middle.y + cos(near) * middle.x;
    float out_ = over(long_, reach + root(reach * reach + radius * radius - dot(middle, middle)));
    if (near >= 0.0) return { ratio * out_, side(half_, beside.along(long_, near), beside.share(ratio * out_, long_, near)), wide, start + half_ };
    float along = much == 1.0 ? side(last, ratio * (last + near), ratio * last)
                              : side(last, ratio * narrow.along(long_, near), ratio * narrow.share(out_, long_, near));
    return { ratio * out_, along, wide_last, start + last };
}

// How far out in polygons, how far along the side, half the side's width, and the angle of the middle of the slice.
public float4 radial_tiling(float2 p, float sides, float much, bool normalize_)
{
    evens = normalize_;
    float4 o = slice(p, sides, much);
    if (all(p == 0.0)) o.y = 0.0;
    if (normalize_) o.y = 0.5 * o.y + 0.5;
    else o.x -= 1.0;
    return o;
}
