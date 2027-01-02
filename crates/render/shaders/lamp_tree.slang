// SPDX-License-Identifier: GPL-3.0-or-later
// Which lamp a path asks: down a tree of all of them (src/lights/tree.rs makes it), at each fork by how much light either side can bring to the
// place. This sets chances and nothing else. A side is left out only where none of its light can get to; all others keep a share.
// `Search` goes through the same tree for the lamps that a ray runs into.
module lamp_tree;
import cost;
import paths;
import smoke;

public struct Branch
{
    public float3 low; public float strong;  // the box around it. strong: how much light falls on what faces it a meter away; for suns, anywhere
    public float3 high; public uint way;
    public float faces, shines;              // all in it face a way in this cone around `way`, and shine no farther than the second one from there: both as cosines
    public uint next;                        // the first of the two it leads to, or which lamp it is
    public uint spare;
};

static const uint LAMP = 1u << 31, SUNS = 1u << 30;
static const uint DEEPEST = 32;
static const float BEHIND = 0.1;     // what a lamp behind a surface or low over it counts at least, against one that it faces: some light goes through, and bumps face elsewhere
static const float NEAR_BOX = 0.02;    // how near the lamps in a box count at the least, as a part of its size, both squared: some may be right here
static const float NEAR_LAMP = 0.3; // the same for a single one, which can't be brighter than its surface
static const float LEAST = 0.05;     // the share that suns and all other lamps leave each other at least

float sine(float cos_) { return sqrt(max(1.0 - cos_ * cos_, 0.0)); }

// The cosine of one angle less another, and 1 once nothing is left; and its sine.
float2 less(float2 a, float2 b) { return a.x > b.x ? float2(1.0, 0.0) : float2(a.x * b.x + a.y * b.y, a.y * b.x - a.x * b.y); }

// `up`: NOWHERE for a place that faces no way, as in smoke: then all ways to it are alike.
float matters(Branch* b, float3 at, float3 up)
{
    bool nowhere = THERE_IS_SMOKE && all(up == NOWHERE);
    float3 way = unpack_way16(b.way);
    float2 faces = { b.faces, sine(b.faces) };
    if ((b.next & SUNS) != 0)
    {
        float c = dot(way, up);
        return nowhere ? b.strong : b.strong * max(less(float2(c, sine(c)), faces).x, BEHIND);
    }
    // How far it is: between its nearest and its farthest place. By the middle alone a few near lamps in a wide box are asked far too seldom,
    // which made the grain under 1,500 lamps more than four times as strong.
    float3 middle = 0.5 * (b.low + b.high) - at, half_ = 0.5 * (b.high - b.low), away = abs(middle), near = max(away - half_, 0.0), far = away + half_;
    float d2 = dot(middle, middle), r2 = dot(half_, half_);
    float strong = b.strong / max(max(length(near) * length(far), r2 * ((b.next & LAMP) != 0 ? NEAR_LAMP : NEAR_BOX)), 1.0e-12);
    if (d2 <= r2) return strong;
    float3 to = middle / sqrt(d2);
    float s2 = r2 / d2;
    float2 box = { sqrt(1.0 - s2), sqrt(s2) };       // the angle that it covers
    float c = -dot(to, way);
    float2 off = less(less(float2(c, sine(c)), faces), box);
    if (off.x <= b.shines) return 0.0;
    if (nowhere) return strong * off.x;
    c = dot(to, up);
    return strong * off.x * max(less(float2(c, sine(c)), box).x, BEHIND);
}

// The chance to take the first of two.
float first_of(Branch* two, float3 at, float3 up)
{
    float a = matters(two, at, up), b = matters(two + 1, at, up);
    if (!(a > 0.0)) return b > 0.0 ? 0.0 : -1.0;
    if (!(b > 0.0)) return 1.0;
    float p = a / (a + b);
    bool beside = ((two[0].next ^ two[1].next) & SUNS) != 0;
    return beside ? clamp(p, LEAST, 1.0 - LEAST) : p;
}

// (Mesa's software driver runs a loop's body once more than it should, with writes off but reads on. So where a lamp is reached, `two` still has
// to be a place that exists: there are more branches than lamps. And a pointer that is kept from turn to turn can be none at all there.)
static const uint WHICH = ~(LAMP | SUNS);

// How likely it was. 0: no light gets there.
public float choose(Branch* tree, float3 at, float3 up, float which, out uint lamp)
{
    float chance = 1.0;
    uint next = tree[0].next;
    for (uint i = 0; i < DEEPEST && (next & LAMP) == 0; i++)
    {
        worked++;
        uint two = next & WHICH;
        float p = first_of(tree + two, at, up);
        if (p < 0.0) { chance = 0.0; break; }
        bool second = which >= p;
        which = min(second ? (which - p) / (1.0 - p) : which / p, 0.99999994);
        chance *= second ? 1.0 - p : p;
        next = tree[two + (second ? 1 : 0)].next;
    }
    lamp = chance > 0.0 ? next & WHICH : 0;
    return chance;
}

// The chance that `choose` takes the lamp at the end of this trail.
public float chance_of(Branch* tree, float3 at, float3 up, uint trail)
{
    float chance = 1.0;
    uint next = tree[0].next;
    for (uint i = 0; i < DEEPEST && (next & LAMP) == 0; i++)
    {
        worked++;
        uint two = next & WHICH, second = (trail >> i) & 1;
        float p = first_of(tree + two, at, up);
        if (p < 0.0) { chance = 0.0; break; }
        chance *= second != 0 ? 1.0 - p : p;
        next = tree[two + second].next;
    }
    return chance;
}

// Whether a ray comes through the box of a branch before `far`. A hair too large, since a flat lamp has a box without any depth.
bool through(Branch* b, float3 at, float3 to, float far)
{
    float3 hair = 1.0e-5 * (abs(at) + max(abs(b.low), abs(b.high))) + 1.0e-6;
    float3 a = (b.low - hair - at) * to, z = (b.high + hair - at) * to, first = min(a, z), last = max(a, z);
    return max(max(first.x, first.y), max(first.z, 0.0)) <= min(min(last.x, last.y), min(last.z, far));
}

// All lamps but suns that a ray may run into, one after the other.
public struct Search
{
    uint kept[DEEPEST + 1];
    uint many;

    // False: there are no more.
    [mutating] public bool next(Branch* tree, float3 at, float3 way, float far, out uint lamp)
    {
        float3 to = 1.0 / select(abs(way) > 1.0e-20, way, 1.0e-20);
        lamp = 0;
        bool found = false;
        // (`kept` is read once more than it should be, as above: then its first is still a branch that exists.)
        while (many > 0 && !found)
        {
            worked++;
            many -= many > 0 ? 1 : 0;
            uint now = kept[many];
            if ((now & SUNS) != 0) continue;
            if ((now & LAMP) != 0) { lamp = now & WHICH; found = true; continue; }
            for (uint k = 0; k < 2; k++)
                if (many <= DEEPEST && through(tree + now + k, at, to, far)) kept[many++] = tree[now + k].next;
        }
        return found;
    }
};

public Search search_in(Branch* tree)
{
    Search s;
    s.kept[0] = tree[0].next;
    s.many = 1;
    return s;
}
