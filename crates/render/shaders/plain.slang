// SPDX-License-Identifier: GPL-3.0-or-later
// Forms that are not marched: triangles, lines, dots and balls, as they come (src/plain.rs is the other half). The card's ray hardware finds
// triangles by itself; everything else here goes through boxes of the form's own, which are in an order of their own, each before what is
// in it. A walk goes through the nearer one of two first, and finds its way by the number of the box it is at: so it can stop anywhere too.
//
// A ball is a point with a size of its own. Lines and dots are round, and as thick as so many pixels wherever they are: their radius grows with how far a place is from the
// picture's eye. It has nothing to do with the ray, so whatever ray comes, it meets the same form.
module plain;
import cost;
import recipe;
import records;
import paths;
import shapes;
import subject;
import strands;
import holes;

struct Point { float3 at; uint up; };               // up: see `pack_way16`; NO_UP: its triangles look flat. Of a ball how wide it is, from its middle
// `one`: the line or dot that may stand for all in it, and no part of any other is farther than `apart` from that.
// `outer`: the box it is in, and in the low 2 bits the side along which the two in it lie apart. `items`: which is the first, and in the low 3
// bits how many. None: there are two boxes in it, the next one, which is the lower one along that side, and the one that `items` names.
struct Inside { float3 low; uint outer; float3 high; uint items; uint one; float apart; };
struct Plain { Point* points; uint* corners; Inside* boxes; float* columns; uint boxes_many, columns_many; };
static const uint NO_UP = 0x80008000;

public bool is_plain(uint kind) { return kind >= TRIANGLES && kind <= STRANDS; }

public bool is_wire(uint kind) { return kind == LINES || kind == DOTS; }

// A ray in the form's own space, counted from where it comes into the box around it, which is so much wider each way.
struct Entered
{
    float3 from, way;
    float scale;                 // its lengths here to those in the world
    float enter, leave;          // in lengths here, from where the ray starts
};

Entered entered(Thing t, Form* f, Asked a, float3 wider)
{
    Entered e;
    float3 from = inward(t, a.from - t.at), way = inward(t, a.way);
    e.scale = length(way);
    e.way = way / e.scale;
    e.way = select(abs(e.way) < 1.0e-9, float3(1.0e-9), e.way);
    float3 one = (f.low - wider - from) / e.way, two = (f.high + wider - from) / e.way, n = min(one, two), x = max(one, two);
    e.enter = max(max(n.x, max(n.y, n.z)), a.near * e.scale);
    e.leave = min(x.x, min(x.y, x.z));
    e.from = from + e.way * e.enter;
    return e;
}

// Where a ray meets a triangle, and how much each corner counts there. Rays that go by on a side two triangles share meet one of them at
// least: each side is worked out from its two ends alone, the same but for the sign (Woop, Benthin and Wald, Watertight Ray/Triangle
// Intersection, 2013).
struct Slanted { uint x, y, z; float3 by; };

Slanted slanted(float3 way)
{
    float3 w = abs(way);
    Slanted s;
    s.z = w.x > w.y ? (w.x > w.z ? 0 : 2) : (w.y > w.z ? 1 : 2);
    s.x = (s.z + 1) % 3;
    s.y = (s.x + 1) % 3;
    s.by = float3(way[s.x], way[s.y], 1.0) / way[s.z];
    return s;
}

bool meet_triangle(Plain* m, uint i, float3 from, Slanted s, out float far, out float3 part)
{
    float3 p[3];
    for (uint k = 0; k < 3; k++)
    {
        float3 to = m.points[m.corners[3 * i + k]].at - from;
        p[k] = float3(to[s.x] - s.by.x * to[s.z], to[s.y] - s.by.y * to[s.z], s.by.z * to[s.z]);
    }
    precise float u = p[2].x * p[1].y - p[2].y * p[1].x;
    precise float v = p[0].x * p[2].y - p[0].y * p[2].x;
    precise float w = p[1].x * p[0].y - p[1].y * p[0].x;
    float all_ = u + v + w;
    part = float3(u, v, w) / all_;
    far = part.x * p[0].z + part.y * p[1].z + part.z * p[2].z;
    bool inside = (u >= 0.0 && v >= 0.0 && w >= 0.0) || (u <= 0.0 && v <= 0.0 && w <= 0.0);
    return inside && all_ != 0.0;
}

// Whether that can be right for a ray that met it. It can't for what is hardly a triangle at all, or is seen along its plane.
bool is_sound(float3 part) { return all(part >= -1.0) && all(part <= 2.0); }

// Where a ray meets a ball, in the form's space: where it comes in, or out of one that it starts in.
bool meet_ball(Plain* m, uint i, float3 from, float3 way, out float far)
{
    Point p = m.points[m.corners[i]];
    float r = asfloat(p.up);
    // from beside it on, where numbers are fine
    float first = dot(p.at - from, way);
    float3 off = from + way * first - p.at;
    float left = r * r - dot(off, off), half_ = sqrt(max(left, 0.0));
    far = first - half_ >= 0.0 ? first - half_ : first + half_;
    return left > 0.0 && far >= 0.0;
}

// From the form's space to the world, by rows.
struct Out { float3 rows[3]; };

Out outward(Thing t)
{
    float3 x = cross(t.back[1], t.back[2]), y = cross(t.back[2], t.back[0]), z = cross(t.back[0], t.back[1]);
    float one = 1.0 / dot(t.back[0], x);
    return { { float3(x.x, y.x, z.x) * one, float3(x.y, y.y, z.y) * one, float3(x.z, y.z, z.z) * one } };
}

float3 by(Out o, float3 v) { return float3(dot(o.rows[0], v), dot(o.rows[1], v), dot(o.rows[2], v)); }

// A line between two places in the world, or a dot where both are the same.
struct Wire { float3 a, b; float times; };

float thick(Shapes* s, float times, float far) { return times * (s.wire_wide + s.wire_grows * far); }

Wire wire(Plain* m, uint kind, uint i, Out o, float3 at)
{
    uint a = kind == LINES ? 2 * i : i, b = kind == LINES ? a + 1 : a;
    return { at + by(o, m.points[m.corners[a]].at), at + by(o, m.points[m.corners[b]].at), kind == LINES ? 1.0 : DOT };
}

// Where a ray comes in, and which place of the line is the middle there. A ray that starts inside passes.
bool meet_wire(Shapes* s, Wire w, float3 from, float3 way, out float far, out float3 middle)
{
    far = 0.0;
    middle = w.a;
    // from beside it on, where numbers are fine
    float first = dot(0.5 * (w.a + w.b) - from, way);
    from += way * first;
    float3 along = w.b - w.a, to = from - w.a;
    float long_ = dot(along, along), slant = dot(along, way), across = long_ - slant * slant;
    // all of it going along the ray: only the end it meets first counts
    float share = slant > 0.0 ? -1.0 : 2.0;
    float3 near = w.a;           // the place of the line that the ray comes nearest to
    if (across > 1.0e-6 * long_)
    {
        float t = (slant * dot(along, to) - long_ * dot(way, to)) / across;
        share = (dot(along, to) + slant * t) / long_;
        float3 off = to + way * t - along * share;
        near = w.a + along * saturate(share);
        float r = thick(s, w.times, length(near - s.eye)), left = r * r - dot(off, off);
        if (!(left > 0.0)) return false;
        float in_ = sqrt(left * long_ / across);
        share -= in_ * slant / long_;
        far = first + t - in_;
        middle = w.a + along * share;
        if (share >= 0.0 && share <= 1.0) return far >= 0.0;
    }
    // the ball at its end. A line that goes along the ray is thicker farther back, and shows beside that ball
    for (uint i = 0; i < 2; i++)
    {
        middle = i == 1 ? near : share < 0.0 ? w.a : w.b;
        float t = dot(middle - from, way);
        float3 off = from + way * t - middle;
        float r = thick(s, w.times, length(middle - s.eye)), left = r * r - dot(off, off);
        if (!(left > 0.0)) continue;
        far = first + t - sqrt(left);
        return far >= 0.0;
    }
    return false;
}

// A stretch of a strand as a ray meets it, in the form's space. Its `corners` are four points of the strand, and which part it is of how many
// between the two in the middle.
struct Rest_on { float3 x, y; float first; };      // what lies across the ray, and how far along it the stretch is

Stretch stretch_at(Shapes* s, Thing t, Plain* m, uint i, float3 from, float3 way, out Rest_on on)
{
    uint* c = m.corners + 5 * i;
    Point p[4] = { m.points[c[0]], m.points[c[1]], m.points[c[2]], m.points[c[3]] };
    float side = way.z < 0.0 ? -1.0 : 1.0, one = -1.0 / (side + way.z), two = way.x * way.y * one;
    on.x = { 1.0 + side * way.x * way.x * one, side * two, -side * way.x };
    on.y = { two, side + way.y * way.y * one, -way.y };
    // from beside it on, where numbers are fine
    on.first = dot(0.5 * (p[1].at + p[2].at) - from, way);
    from += way * on.first;
    float4 q[4];
    for (uint k = 0; k < 4; k++)
    {
        float3 to = p[k].at - from;
        q[k] = { dot(to, on.x), dot(to, on.y), dot(to, way), asfloat(p[k].up) };
    }
    float least = 0.0;
    if ((s.strands & NEVER_THIN) != 0) least = t.least * thick(s, 1.0, length(p[1].at - inward(t, s.eye - t.at)) / t.least);
    return stretch(q, bool2(c[0] == c[1], c[2] == c[3]), uint2(c[4] & 0xffff, c[4] >> 16), s.strands, least);
}

bool meet_strand(Shapes* s, Thing t, Plain* m, uint i, Entered e, out On_strand met)
{
    Rest_on on;
    Stretch one = stretch_at(s, t, m, i, e.from, e.way, on);
    bool is_met = meet_stretch(one, -on.first, -on.first - e.enter, met);
    met.far += on.first;
    met.up = on.x * met.up.x + on.y * met.up.y + e.way * met.up.z;
    return is_met;
}

float3 wider_by(Thing t, float r) { return r * float3(length(t.back[0]), length(t.back[1]), length(t.back[2])); }

// In place of a step, for a shadow's ray that met a triangle where its surface is surely CLOSED.
public static const uint STOPS = 0x80000000;

// What is known of the holes in a triangle there. For rays that a whole surface ends anyway, all of it is UNSURE.
public uint hole_in(Subject* subject, uint thing, uint triangle, float3 part)
{
    if (!THERE_ARE_FORMULAS || subject.materials.holes == 0) return UNSURE;
    Shapes* s = &subject.shapes;
    Material* m = subject.materials.all + material_of(s, thing);
    if (m.holes == nullptr) return UNSURE;
    uint many;
    float* corners = columns_at(thing_of(s, thing).form, triangle, many);
    return hole_at(m, corners, many, part);
}

// Whether what a shadow's ray met is the end of it.
public bool ends_at(Subject* subject, Asked a, Met met)
{
    return a.any && met.thing != NONE && (met.step == STOPS || is_solid(subject.materials, material_of(&subject.shapes, met)));
}

// The first box to look into of the two in one, and the other.
uint2 two_in(Inside* box, uint at, float3 way)
{
    uint2 two = uint2(at + 1, box.items >> 3);
    return way[box.outer & 3] < 0.0 ? two.yx : two;
}

// Where a walk goes on that is done with a box and all in it. For the same way it is always the same one. The search ends, because a box
// comes after the one it is in.
uint after(Plain* m, uint at, float3 way)
{
    while (at > 0)
    {
        looks++;
        uint outer = m.boxes[at].outer >> 2;
        uint2 two = two_in(m.boxes + outer, outer, way);
        if (at == two.x) return two.y;
        at = outer;
    }
    return m.boxes_many;
}

// Goes through a form from its box `at` on, past `most` boxes at the most, and puts what is nearer into `met`. True once it is done.
public bool meet_plain(Subject* subject, uint thing, Asked a, inout Met met, inout uint at, uint most)
{
    Shapes* s = &subject.shapes;
    Thing t = thing_at(s, thing, a.time);
    Form* f = t.form;
    Plain* m = (Plain*)f.data;
    uint kind = f.kind;
    bool strand = THERE_ARE_STRANDS && kind == STRANDS, wire_ = is_wire(kind), round_ = wire_ || strand && (s.strands & NEVER_THIN) != 0;
    float times = kind == DOTS ? DOT : 1.0;
    // no place in the form is farther from the eye, in the world
    float3 eye = inward(t, s.eye - t.at);
    float thickest = round_ ? thick(s, times, length(max(abs(f.low - eye), abs(f.high - eye))) / t.least) : 0.0;
    Entered e = entered(t, f, a, wider_by(t, thickest));
    float3 over = 1.0 / e.way, start = a.from + a.way * (e.enter / e.scale);
    Slanted slant = slanted(e.way);
    Out o = outward(t);
    for (uint i = 0; i < most; i++)
    {
        float last = min(e.leave, looks_to(a, met) * e.scale) - e.enter;
        if (at >= m.boxes_many || !(last >= -1.0e-6 * abs(e.enter))) return true;
        looks++;
        Inside* box = m.boxes + at;
        float3 wider = 0.0;
        if (round_)
            wider = wider_by(t, thick(s, times, length(max(abs(box.low - eye), abs(box.high - eye))) / t.least));
        float3 one = (box.low - wider - e.from) * over, two = (box.high + wider - e.from) * over, n = min(one, two), x = max(one, two);
        float enter = max(max(n.x, max(n.y, n.z)), 0.0), leave = min(min(x.x, min(x.y, x.z)), last);
        if (enter > leave + 1.0e-6 * (abs(leave) + e.enter)) { at = after(m, at, e.way); continue; }
        uint many = box.items & 7, first = box.items >> 3;
        if (round_)
        {
            // From far away a great many can be so close that a ray goes through hundreds at once. Where all of a box lie nearer to one of them
            // than that is thick, it stands for all. This too has nothing to do with the ray. As thick as it is where the box is nearest to the
            // eye, in the world: in a thing that is stretched, no other way to count is close.
            float3 middle = by(o, 0.5 * (box.low + box.high) - eye), half_ = 0.5 * (box.high - box.low);
            float3 reach = { dot(abs(o.rows[0]), half_), dot(abs(o.rows[1]), half_), dot(abs(o.rows[2]), half_) };
            if (box.apart <= t.least * thick(s, times, length(max(abs(middle) - reach, 0.0)))) { many = 1; first = box.one; }
        }
        if (many == 0) { at = two_in(box, at, e.way).x; continue; }
        looks += many;
        for (uint k = 0; k < many; k++)
        {
            float far;
            float3 part = 0.0;
            bool is_met;
            if (strand)
            {
                On_strand on;
                is_met = meet_strand(s, t, m, first + k, e, on);
                far = on.far;
            }
            else is_met = wire_ ? meet_wire(s, wire(m, kind, first + k, o, t.at), start, a.way, far, part)
                         : kind == BALLS ? meet_ball(m, first + k, e.from, e.way, far)
                                 : meet_triangle(m, first + k, e.from, slant, far, part);
            if (!is_met || !(far >= 0.0)) continue;
            far = wire_ ? e.enter / e.scale + far : (e.enter + far) / e.scale;
            if (!(far < looks_to(a, met)) && !is_nearer(far, thing, met)) continue;
            uint hole = kind == TRIANGLES ? hole_in(subject, thing, first + k, part) : UNSURE;
            if (hole == OPEN) continue;
            Met now = { far, page_of(thing), thing, first + k, a.any && hole == CLOSED ? STOPS : 0 };
            bool ends = ends_at(subject, a, now);
            if (ends || is_nearer(far, thing, met)) met = now;
            if (ends) return true;
        }
        at = after(m, at, e.way);
    }
    return at >= m.boxes_many;
}

// How far away a triangle is that the ray hardware met: its own number is another one than ours, and for a tiny
// triangle seen from nearby it may be a rough one.
// `part`: how much each corner counts there, or nothing that can be.
public float triangle_far(Shapes* s, uint thing, uint triangle, Asked a, float found, out float3 part)
{
    Thing t = thing_at(s, thing, a.time);
    Form* f = t.form;
    Entered e = entered(t, f, a, 0.0);
    float far;
    meet_triangle((Plain*)f.data, triangle, e.from, slanted(e.way), far, part);
    far = (e.enter + far) / e.scale;
    return is_sound(part) ? far : found;
}

// Where the corners of a triangle are in the world, from the middle of its thing.
public void corners_of(Shapes* s, uint thing, uint triangle, out float3 p[3])
{
    Thing t = thing_of(s, thing);
    Plain* m = (Plain*)t.form.data;
    Out o = outward(t);
    for (uint k = 0; k < 3; k++) p[k] = by(o, m.points[m.corners[3 * triangle + k]].at);
}

// The place where a ray met one of them: what Touched in forms.slang holds.
// `part`: how much each corner counts.
public void touch_plain(Shapes* s, Asked a, Met met, out float3 at, out float3 own, out float3 up, out float off, out float3 part)
{
    Thing t = thing_at(s, met.thing, a.time);
    Form* f = t.form;
    Plain* m = (Plain*)f.data;
    at = a.from + a.way * met.far;
    // where it is is as exact as the numbers around here
    float rough = 8.0e-7 * max(met.far, max(abs(at.x), max(abs(at.y), abs(at.z))));
    if (is_wire(f.kind))
    {
        Wire w = wire(m, f.kind, met.box, outward(t), t.at);
        float far;
        float3 middle;
        // from as near as it was met from: the last digits don't matter here
        float back = max(met.far - 4.0 * thick(s, w.times, length(at - s.eye)), a.near);
        meet_wire(s, w, a.from + a.way * back, a.way, far, middle);
        up = at - middle;
        float r = length(up);
        up = r > 0.0 ? up / r : -a.way;
        own = inward(t, at - t.at);
        float3 along = w.b - w.a;
        float share = saturate(dot(middle - w.a, along) / max(dot(along, along), 1.0e-30));
        part = { 1.0 - share, share, 0.0 };
        off = 0.1 * r + rough;
        return;
    }
    Entered e = entered(t, f, a, 0.0);
    float far;
    if (THERE_ARE_STRANDS && f.kind == STRANDS)
    {
        On_strand on;
        bool is_met = meet_strand(s, t, m, met.box, e, on);
        own = e.from + e.way * on.far;
        up = is_met ? normalize(t.back[0] * on.up.x + t.back[1] * on.up.y + t.back[2] * on.up.z) : -a.way;
        off = min(4.0e-3, 0.05 * on.wide) / t.least + rough;
        part = { 1.0 - on.t, on.t, 0.0 };
        return;
    }
    if (f.kind == BALLS)
    {
        Point ball = m.points[m.corners[met.box]];
        meet_ball(m, met.box, e.from, e.way, far);
        own = e.from + e.way * far;
        float3 out_ = own - ball.at;
        up = normalize(t.back[0] * out_.x + t.back[1] * out_.y + t.back[2] * out_.z);
        off = min(4.0e-3, 0.05 * asfloat(ball.up)) / t.least + rough;
        part = { 1.0, 0.0, 0.0 };
        return;
    }
    meet_triangle(m, met.box, e.from, slanted(e.way), far, part);
    if (!is_sound(part)) part = 1.0 / 3.0;
    Point p[3] = { m.points[m.corners[3 * met.box]], m.points[m.corners[3 * met.box + 1]], m.points[m.corners[3 * met.box + 2]] };
    own = p[0].at * part.x + p[1].at * part.y + p[2].at * part.z;
    // the way back turns facings, too
    float3 flat_ = cross(p[1].at - p[0].at, p[2].at - p[0].at);
    flat_ = t.back[0] * flat_.x + t.back[1] * flat_.y + t.back[2] * flat_.z;
    float long_ = length(flat_);
    flat_ = long_ > 0.0 && long_ < 1.0e30 ? flat_ / long_ : -a.way;
    // from here on the side the ray came from, and at the end the one the shape itself faces
    float outer = dot(flat_, a.way) > 0.0 ? -1.0 : 1.0;
    flat_ *= outer;
    up = flat_;
    float lift = 0.0;
    if (p[0].up != NO_UP && p[1].up != NO_UP && p[2].up != NO_UP)
    {
        float3 sum = 0.0;
        for (uint k = 0; k < 3; k++)
        {
            float3 n = unpack_way16(p[k].up), out_ = t.back[0] * n.x + t.back[1] * n.y + t.back[2] * n.z;
            float one = 1.0 / max(length(out_), 1.0e-30);
            out_ *= one;
            float side = dot(out_, flat_) < 0.0 ? -1.0 : 1.0;
            sum += out_ * part[k];
            // How far the round surface that the facings speak of lies over the flat triangle. Rays start there, or the edges of the
            // triangles would show where light only just reaches (Hanika, Hacking the Shadow Terminator, 2021).
            lift += part[k] * max(0.0, dot(p[k].at - own, n) * one * side);
        }
        if (dot(sum, flat_) < 0.0) sum = -sum;
        long_ = length(sum);
        if (long_ > 1.0e-3)
        {
            up = sum / long_;
            // near its outline a round thing faces away from the eye before its triangles do
            float eye = -dot(up, a.way);
            if (eye < 0.01) up = normalize(up - a.way * (0.01 - eye));
        }
    }
    off = (4.0e-3 / t.least + rough) / max(dot(up, flat_), 0.1) + max(lift, 0.0);
    up *= outer;
}

// What the corners say that a ray met there: `many` columns of three numbers at the first of them, and then at the next.
public float* columns_at(Form* f, uint box, out uint many)
{
    many = 0;
    if (!is_plain(f.kind)) return nullptr;
    Plain* m = (Plain*)f.data;
    many = m.columns_many;
    return m.columns + uint64_t((f.kind == TRIANGLES ? 3 : f.kind == LINES || f.kind == STRANDS ? 2 : 1) * 3 * many) * box;
}
