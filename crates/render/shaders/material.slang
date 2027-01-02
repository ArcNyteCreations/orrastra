// SPDX-License-Identifier: GPL-3.0-or-later
// Follows the closures of Cycles (kernel/closure: bsdf_microfacet.h, bsdf_util.h, bsdf_sheen.h, bsdf_oren_nayar.h; svm: the Principled
// node, noise.h). SPDX-FileCopyrightText: 2009-2010 Sony Pictures Imageworks Inc., et al.; 2011-2026 Blender Foundation. Licences of those
// files: BSD-3-Clause (bsdf_microfacet.h, bsdf_util.h, noise.h), Apache-2.0.
// What a surface does with light. A path asks only what is public here, so a new kind of material changes this file alone.
//
// src/surface.rs does the same on the processor, says which layers there are and where the formulas come from, and a test holds the two to
// each other. Whoever changes one changes both.
module material;
__include hair;
import paths;
import shapes;
import records;
import values;
import probes;
import plain;

// The place on a surface that is asked.
public struct Spot
{
    public float3 at;            // in the world
    public float3 own;           // in the form's own space
    public float3 up;            // off the surface, on the side the ray came from
    public bool inside;          // that side is the inside: what the shape itself faces is then -up
    public float3 eye;           // back to where the ray came from
    public float wide;           // how much of the surface the ray sees
    public float off;            // how far from it a ray has to start, not to meet the same place again
    public float time;           // in the shutter, 0 to 1
    public bool seen;            // by the camera itself, not by way of another surface
    public bool shadow;          // by a shadow ray
    public uint bounce, history; // of the path: see paths.slang
    public float least_alpha;    // of its facets, however smooth it is
    public float pick;           // which part of a mixed material answers, 0 to 1
    public float3 part;          // how much each corner counts, for what has corners
    public Met met;              // which thing, box or triangle, and step it is
    public uint material;
    public float4 strand;        // which way the strand goes, in the world, and how wide it is. 0: it is none
    public float outside;        // the IOR of what is around it there: air, or the drink that a glass holds
    public bool deep;            // light may go on under it (deep.slang). Else what would comes out where it went in
};

// Where a ray starts that leaves this way: on the side it leaves on.
public float3 start_of(Spot spot, float3 to) { return spot.at + spot.up * (dot(spot.up, to) >= 0.0 ? spot.off : -spot.off); }

static const float SHARP = 3.0e-4;
static const float MOST_LIGHT = 1.0e12;

// Shine by the small facets of a surface, in a frame of its own.
public struct Facets
{
    public float3 x, z;
    public float2 alpha;

    public bool sharp() { return max(alpha.x, alpha.y) < SHARP; }
    public float3 inward(float3 w) { return { dot(x, w), dot(cross(z, x), w), dot(z, w) }; }
    float3 outward(float3 w) { return x * w.x + cross(z, x) * w.y + z * w.z; }
};

Facets frame_of(float3 z, float3 tangent, float2 alpha)
{
    float3 x = tangent - z * dot(tangent, z);
    float long_ = dot(x, x);
    return { long_ > 1.0e-12 ? x / sqrt(long_) : beside(z), z, alpha };
}

float hides(float2 alpha, float3 w)
{
    float2 a = alpha * w.xy;
    return 0.5 * (sqrt(1.0 + dot(a, a) / (w.z * w.z)) - 1.0);
}

float facing(float2 alpha, float3 h)
{
    float2 a = h.xy / alpha;
    float d = dot(a, a) + h.z * h.z;
    return 1.0 / (PI * alpha.x * alpha.y * d * d);
}

// A facet, as often as the eye sees it.
float3 facet(float2 alpha, float3 eye, float2 u)
{
    float3 o = normalize(float3(eye.xy * alpha, eye.z));
    float around = 2.0 * PI * u.x, z = (1.0 - u.y) * (1.0 + o.z) - o.z, r = sqrt(max(1.0 - z * z, 0.0));
    float3 h = float3(r * cos(around), r * sin(around), z) + o;
    return normalize(float3(h.xy * alpha, max(h.z, 1.0e-9)));
}

// How much light, for each part of it that the facet gives back, and the chance of the way.
float2 off_facets(float2 alpha, float3 eye, float3 to)
{
    float d = facing(alpha, normalize(eye + to)) / (4.0 * eye.z), a = hides(alpha, eye), b = hides(alpha, to);
    return { d / (1.0 + a + b), d / (1.0 + a) };
}

// The same through one, and how far aslant it was met. 0: no facet does that.
float3 through_facets(float2 alpha, float3 eye, float3 to, float ior)
{
    float3 h = normalize(eye + to * ior);
    h = dot(h, eye) < 0.0 ? -h : h;
    float o = dot(h, eye), i = dot(h, to);
    if (h.z <= 0.0 || o <= 0.0 || i >= 0.0) return 0.0;
    float below = o + ior * i;
    float much = facing(alpha, h) * o * -i * ior * ior / (below * below * eye.z), a = hides(alpha, eye), b = hides(alpha, to);
    return { much / (1.0 + a + b), much / (1.0 + a), o };
}

// How much a clear thing reflects, and the cosine of the way below, 0 when nothing gets through.
public float2 dielectric(float cos_, float ior)
{
    float below = ior * ior - (1.0 - cos_ * cos_);
    if (below <= 0.0) return { 1.0, 0.0 };
    float t = sqrt(below) / ior, s = (cos_ - ior * t) / (cos_ + ior * t), p = (ior * cos_ - t) / (ior * cos_ + t);
    return { 0.5 * (s * s + p * p), t };
}

float f0_of(float ior) { float r = (ior - 1.0) / (ior + 1.0); return r * r; }

// The IOR of a thing that reflects so many times as much, seen straight on.
float scaled_ior(float ior, float much)
{
    float s = sqrt(clamp(f0_of(ior) * much, 0.0, 0.99)), new_ = (1.0 + s) / (1.0 - s);
    return ior < 1.0 ? 1.0 / new_ : new_;
}

float dielectric_mean(float ior)
{
    return ior < 1.0 ? 0.997118 + ior * (0.1014 - ior * (0.965241 + ior * 0.130607)) : (ior - 1.0) / (4.08567 + 1.00071 * ior);
}

static const float SIX_SEVENTHS_5 = 7776.0 / 16807.0;

float power5(float x) { float y = x * x; return y * y * x; }

float3 metal(float cos_, float3 f0, float3 bend)
{
    float s = saturate(1.0 - cos_), s5 = power5(s);
    return saturate(lerp(f0, 1.0, s5) - bend * (cos_ * s5 * s));
}

float mean(float3 c) { return (c.x + c.y + c.z) / 3.0; }
float largest(float3 c) { return max(c.x, max(c.y, c.z)); }

// The tables: src/tables.rs.
static const uint STEPS = 32, IORS = 16, FILMS = 512, SQUARE = STEPS * STEPS;
static const uint KEPT_MEAN = SQUARE, SHINES = KEPT_MEAN + STEPS, GLASSES = SHINES + IORS * SQUARE;
static const uint GLASSES_INSIDE = GLASSES + IORS * SQUARE, FILM = GLASSES_INSIDE + IORS * SQUARE;

float in_line(float* t, uint many, float x)
{
    x = saturate(x) * float(many - 1);
    uint k = min(uint(x), many - 2);
    return lerp(t[k], t[k + 1], x - float(k));
}

float in_square(float* t, float rough, float slant)
{
    float y = saturate(slant) * float(STEPS - 1);
    uint k = min(uint(y), STEPS - 2);
    return lerp(in_line(t + k * STEPS, STEPS, rough), in_line(t + (k + 1) * STEPS, STEPS, rough), y - float(k));
}

float in_cube(float* t, float rough, float slant, float ior)
{
    float z = min(sqrt(abs((ior - 1.0) / (ior + 1.0))) / 0.99, 1.0) * float(IORS - 1);
    uint k = min(uint(z), IORS - 2);
    return lerp(in_square(t + k * SQUARE, rough, slant), in_square(t + (k + 1) * SQUARE, rough, slant), z - float(k));
}

float rough_of(float2 alpha) { return min(sqrt(sqrt(alpha.x * alpha.y)), 1.0); }

// How much brighter the lobe of a rough surface has to be, for facets that give back `gives` on the mean over all ways.
float3 made_up(float* t, float2 alpha, float cos_, float3 gives)
{
    float rough = rough_of(alpha), kept = in_square(t, rough, sqrt(cos_)), all = in_line(t + KEPT_MEAN, STEPS, rough);
    return 1.0 + gives * all / max(1.0 - gives * (1.0 - all), 1.0e-6) * ((1.0 - kept) / kept);
}

public struct Film
{
    public float weight, thick, ior;

    public bool is_there() { return weight > 0.0 && thick > 0.1; }
    public float thin() { return lerp(1.0, ior, smoothstep(0.0, 1.0, thick)); }
};

// How the light of the three colors swings after so far.
void swings(float* t, float3 far, out float3 along, out float3 across)
{
    float3 x = saturate(2.0 * PI * far / 60000.0) * float(FILMS - 1);
    uint3 k = min(uint3(x), FILMS - 2);
    x -= float3(k);
    float* a = t + FILM;
    float* b = a + 3 * FILMS;
    uint3 at = k + uint3(0, FILMS, 2 * FILMS);
    along = lerp(float3(a[at.x], a[at.y], a[at.z]), float3(a[at.x + 1], a[at.y + 1], a[at.z + 1]), x);
    across = lerp(float3(b[at.x], b[at.y], b[at.z]), float3(b[at.x + 1], b[at.y + 1], b[at.z + 1]), x);
}

// All three colors at once. `turn_x`, `turn_y`: how light turns on the way there and back.
float3 there_and_back(float* t, float top, float3 bottom, float3 far, float3 turn_x, float3 turn_y)
{
    float3 all = top * bottom, rs = (1.0 - top) * (1.0 - top) * bottom / max(1.0 - all, 1.0e-6);
    float3 sum = rs + top, c = rs - (1.0 - top), x = turn_x, y = turn_y, along, across;
    for (uint m = 1; m < 4; m++)
    {
        c *= sqrt(all);
        swings(t, float(m) * far, along, across);
        sum += c * 2.0 * (x * along + y * across);
        float3 next = x * turn_x - y * turn_y;
        y = x * turn_y + y * turn_x;
        x = next;
    }
    return sum;
}

// The parts of light that swing along and across, and whether each turns over there. `down` 0: nothing gets through.
void split(float cos_, float ior, out float2 parts, out float2 turn, out float down)
{
    parts = 1.0; turn = 1.0; down = 0.0;
    float below = ior * ior - (1.0 - cos_ * cos_);
    if (below <= 0.0) return;
    down = sqrt(below) / ior;
    float2 r = { (cos_ - ior * down) / (cos_ + ior * down), (ior * cos_ - down) / (ior * cos_ + down) };
    parts = r * r;
    turn = select(r >= 0.0, 1.0, -1.0);
}

float3 film_on_clear(float* t, Film f, float cos_, float ior)
{
    float film = f.thin(), down, below;
    float2 top, turn, bottom, back;
    split(cos_, film, top, turn, down);
    if (down == 0.0) return 1.0;
    split(down, ior / film, bottom, back, below);
    if (below == 0.0) return 1.0;
    float far = 2.0 * film * f.thick * down;
    float3 sum = 0.0;
    for (uint k = 0; k < 2; k++) sum += there_and_back(t, top[k], bottom[k], far, -back[k] * turn[k], 0.0);
    return saturate(0.5 * sum);
}

float3 film_on_metal(float* t, Film f, float cos_, float3 f0, float3 bend)
{
    float3 r = min(f0, 0.999), g = metal(1.0 / 7.0, f0, bend), root = sqrt(r);
    float3 n = lerp((1.0 + root) / (1.0 - root), (1.0 - r) / (1.0 + r), g);
    float3 k2 = max((r * (n + 1.0) * (n + 1.0) - (n - 1.0) * (n - 1.0)) / (1.0 - r), 0.0), k = sqrt(k2);
    float e = f.thin(), down;
    float2 top, turn;
    split(cos_, e, top, turn, down);
    if (down == 0.0) return 1.0;
    float e2 = e * e;
    float3 n2 = n * n, t1 = n2 - k2 - e2 * (1.0 - down * down), t2 = sqrt(t1 * t1 + 4.0 * n2 * k2);
    float3 u2 = max(0.5 * (t2 + t1), 0.0), v2 = max(0.5 * (t2 - t1), 0.0), u = sqrt(u2), w = sqrt(v2);
    float3 m = n / e, q = k2 / e2, under = ((m - 1.0) * (m - 1.0) + q) / ((m + 1.0) * (m + 1.0) + q);
    float3 bottom = metal(down, under, (lerp(under, 1.0, SIX_SEVENTHS_5) - g) * (7.0 / (SIX_SEVENTHS_5 * 6.0 / 7.0)));
    float3 nk = (n2 + k2) * down, sum = 0.0;
    float far = 2.0 * e * f.thick * down;
    for (uint i = 0; i < 2; i++)
    {
        float3 re = i == 0 ? e2 * down * down - u2 - v2 : nk * nk - e2 * (u2 + v2);
        float3 im = i == 0 ? -2.0 * e * down * w : 2.0 * e * down * (2.0 * n * k * u - (n2 - k2) * w);
        float3 long_ = sqrt(re * re + im * im);
        re = select(long_ > 0.0, re / max(long_, 1.0e-30), 1.0);
        im = select(long_ > 0.0, im / max(long_, 1.0e-30), 0.0);
        sum += there_and_back(t, top[i], bottom, far, -re * turn[i], -im * turn[i]);
    }
    return saturate(0.5 * sum);
}

// What a clear thing gives back. `f0` is what it does seen straight on, by color: as typed, not only as the IOR has it.
float3 clear(float* t, Film film, float cos_, float ior, float3 f0)
{
    float real = f0_of(ior), left = max(1.0 - real, 1.0e-6);
    float3 bare = lerp(f0, 1.0, saturate((dielectric(cos_, ior).x - real) / left));
    if (!film.is_there()) return bare;
    float3 with = film_on_clear(t, film, cos_, ior);
    if (real > 1.0e-5) with *= lerp(1.0, f0 / real, saturate((1.0 - with) / left));
    return lerp(bare, min(with, 1.0), film.weight);
}

float3 metals(float* t, Film film, float cos_, float3 f0, float3 bend)
{
    float3 bare = metal(cos_, f0, bend);
    if (!film.is_there()) return bare;
    return lerp(bare, film_on_metal(t, film, cos_, f0, bend), film.weight);
}

// Velvet and dust: what it gives back of all light, and the two numbers of its lobe.
float3 sheen_of(float x, float y)
{
    float s = y * (0.0206607 + 1.58491 * y) / (0.0379424 + y * (1.32227 + y));
    float m = y * (-0.193854 + y * (-1.14885 + y * (1.7932 - 0.95943 * y * y))) / (0.046391 + y);
    float o = y * (0.000654023 + (-0.0207818 + 0.119681 * y) * y) / (1.26264 + y * (-1.92021 + y));
    float q = (x - m) / s, all = exp(-0.5 * q * q) / (s * sqrt(2.0 * PI)) + o;
    float a = (2.58126 * x + 0.813703 * y) * y / (1.0 + 0.310327 * x * x + 2.60994 * x * y);
    float b = sqrt(max(1.0 - x, 0.0)) * (y - 1.0) * y * y * y / (0.0000254053 + 1.71228 * x - 1.71506 * x * y + 1.34174 * y * y);
    return { saturate(all), a, b };
}

// Chalk and clay.
public struct Grain { public float a, b; public float3 more; };

float grain_g(float cos_)
{
    if (cos_ < 1.0e-6) return PI / 2.0 - 2.0 / 3.0 - cos_;
    float sin_ = sqrt(max(1.0 - cos_ * cos_, 0.0));
    return sin_ * (acos(min(cos_, 1.0)) - 2.0 / 3.0 - sin_ * cos_) + 2.0 / 3.0 * (sin_ / cos_) * (1.0 - sin_ * sin_ * sin_);
}

Grain grain_of(float rough, float3 color, float cos_)
{
    float a = 1.0 / (PI + rough * (PI / 2.0 - 2.0 / 3.0)), b = rough * a;
    float all = a * PI + (2.0 * PI - 5.6) / 3.0 * b, eye = a * PI + b * grain_g(max(cos_, 0.0));
    color = min(color, 1.0);
    float3 more = color * (all / max(1.0 - all, 1.0e-6)) / (1.0 - color * (1.0 - all)) / PI * (1.0 - eye);
    return { a, b, rough > 0.0 ? more : 0.0 };
}

float3 grain_gives(Grain g, float3 n, float3 eye, float3 to)
{
    float l = max(dot(n, to), 0.0), v_ = max(dot(n, eye), 0.0), t = dot(to, eye) - l * v_;
    t = t > 0.0 ? t / max(max(l, v_), 1.0e-9) : t;
    return l * (g.a + g.b * t + g.more * (1.0 - (g.a * PI + g.b * grain_g(l))));
}

// The parts of a surface that a path can take.
static const uint SHEEN_PART = 0;
static const uint COAT_PART = 1;
static const uint SHINE_PART = 2;
static const uint GLASS_PART = 3;
static const uint PANE_PART = 4;
static const uint FLAT_PART = 5;
static const uint FLAT_BEHIND_PART = 6;
static const uint OPEN_PART = 7;
#ifdef GLASS
static const uint DEEP_PART = 8;    // under it
public static const uint PARTS = 9;
#else
public static const uint PARTS = 8;
#endif

// Light in steps: Blender's Toon.
public struct Steps
{
    public float whole, soft;    // the angle up to which all light comes, and how much further some does. Both 0: there are no steps
    public float3 around;

    public bool are_there() { return whole + soft > 0.0; }
    float widest() { return min(whole + soft, 0.5 * PI); }
    public float chance() { return 1.0 / (2.0 * PI * max(1.0 - cos(widest()), 1.0e-6)); }
    // of the light that comes with `chance`
    public float gives(float3 to)
    {
        float angle = acos(clamp(dot(around, to), -1.0, 1.0));
        return angle <= whole ? 1.0 : angle < widest() ? 1.0 - (angle - whole) / soft : 0.0;
    }
    public float3 way(float3 beside_, float2 u)
    {
        float z = 1.0 - u.x * (1.0 - cos(widest())), r = sqrt(max(1.0 - z * z, 0.0)), turn = 2.0 * PI * u.y;
        return frame_of(around, beside_, 1.0).outward(float3(r * cos(turn), r * sin(turn), z));
    }
};

// What light finds that goes under a surface.
public struct Below
{
    public float3 share;         // of the light goes there. Its color is not in that: it comes with the way down there
    public float3 color;
    public float3 far;           // light of each color comes, on the mean, before it is scattered. In meters
    public float leans;
    public float ior, alpha;     // how it comes in
};

// The material there, worked out once, with all that does not depend on where light comes from. Its fields are those in src/surface.rs, and
// nobody's business but this file's.
public struct Surface
{
    public float* tables;
    public float3 n;
    public float3 open, glow;
    public float3 bend;          // added to the way of what goes straight on
    public float3 color, shining; public float rough;   // for `given_of`
    public float3 sheen; public Facets sheen_frame; public float2 sheen_bend;
    public float3 coat; public Facets coat_facets; public float coat_ior;
    public Facets facets;
    public Film film;
    public float3 metal, metal_f0, metal_bend;
    public float3 glass_off, glass_through, glass_f0; public float glass_ior; public Film glass_film;
    public float3 shine, shine_f0; public float shine_ior;
    public float3 pane;
    public float3 behind; public float behind_alpha;
    public float3 flat_, flat_behind; public Grain grain; public Steps steps;
    public float parts[PARTS];
    public Fiber hair;           // where it is one, only this and `open` count
    public Below below;

    public bool whole;           // glass that reflects nothing
    public bool as_they_are;     // its bumps: see BUMPS_AS_THEY_ARE
    public bool glass_sharp() { return facets.sharp() || abs(glass_ior - 1.0) < 1.0e-3; }
};

// Where a place is along the form's own axes, in meters, and those axes in the world.
struct Axes
{
    float3 x, y, z, longs;

    float3 outward(float3 w) { return x * w.x + y * w.y + z * w.z; }
    float3 inward(float3 w) { return { dot(x, w), dot(y, w), dot(z, w) }; }
};

Axes axes_of(Thing t)
{
    float3 longs = { length(t.back[0]), length(t.back[1]), length(t.back[2]) };
    return { t.back[0] / longs.x, t.back[1] / longs.y, t.back[2] / longs.z, longs };
}

Here here_of(Shapes* s, Thing thing, Axes a, Spot spot, Materials* all)
{
    uint number = thing.object, many = 0;
    float* columns = nullptr;
    if (THERE_ARE_FORMULAS) columns = columns_at(thing.form, spot.met.box, many);
    return { spot.own / a.longs, a.inward(spot.up), a.inward(spot.eye), spot.wide, spot.at, spot.up, spot.eye, spot.met.far, spot.inside, spot.shadow, spot.bounce, spot.history, all.objects + number, number, spot.material, spot.off, spot.time, spot.pick, columns, many, spot.met.thing, spot.part };
}

float2 brushed_alpha(float rough, float much, bool open_pbr)
{
    float a = rough * rough;
    if (much <= 0.0 || a < SHARP) return a;
    if (open_pbr)
    {
        float along = a * sqrt(2.0 / (1.0 + (1.0 - much) * (1.0 - much)));
        return { min(along, 1.0), max((1.0 - much) * along, SHARP) };
    }
    float longer = sqrt(1.0 - 0.9 * much);
    return { min(a / longer, 1.0), a * longer };
}

float coat_mean(float ior) { return saturate(log((10893.0 * ior - 1438.2) / max(-774.4 * ior * ior + 10212.0 * ior + 1.0, 1.0))); }

float3 lifted(float3 up, float3 eye, float3 n)
{
    float iz = dot(eye, up), least = min(0.9 * iz, 0.01), back = 2.0 * dot(n, eye) * dot(n, up) - iz;
    if (back >= least) return n;
    float3 x = n - up * dot(n, up);
    float long_ = length(x);
    if (long_ < 1.0e-6) return up;
    x /= long_;
    float ix = dot(eye, x), a = ix * ix + iz * iz, b = 2.0 * (a + iz * least), c = (least + iz) * (least + iz);
    float root = sqrt(max(b * b - 4.0 * a * c, 0.0)), z2 = saturate(0.25 * (ix < 0.0 ? b + root : b - root) / max(a, 1.0e-12));
    return normalize(x * sqrt(1.0 - z2) + up * sqrt(z2));
}

// `given`: which way it faces, where something says that; on the side of the eye. `slope` is told of the shape's own outside.
float3 bumped(Spot spot, float3 given, float3 slope)
{
    float3 n = dot(given, given) > 1.0e-12 ? normalize(given) : spot.up;
    slope = spot.inside ? -slope : slope;
    return lifted(spot.up, spot.eye, normalize(n - (slope - spot.up * dot(slope, spot.up))));
}

// Which part of a mixed material answers: each as often as it brings light. `much` is what all it does counts then.
uint part_of(Material* m, float pick, out float3 much)
{
    much = 0.0;
    float sum = 0.0;
    uint many = m.parts(), part = 0;
    for (uint k = 0; k < many; k++) sum += mean(three(m, 3 * k, 0.0, MOST_LIGHT));
    if (sum <= 0.0) return 0;
    float left = pick * sum;
    for (uint k = 0; k < many; k++)
    {
        float3 w = three(m, 3 * k, 0.0, MOST_LIGHT);
        float share = mean(w);
        if (share <= 0.0) continue;
        part = k;
        much = w * (sum / share);
        if (left < share) break;
        left -= share;
    }
    return part;
}

public Surface surface_at<let SENDS : bool>(Shapes* s, Materials* all, Spot spot)
{
    Material* m = all.all + spot.material;
    Thing thing = thing_at(s, spot.met.thing, spot.time);
    Axes axes = axes_of(thing);
    Here here = here_of(s, thing, axes, spot, all);
    bool hidden = (m.flags & HIDDEN_BACK) != 0 && spot.inside && spot.seen;
    float3 much = 1.0, more_glow = 0.0, more_open = 0.0, bend = 0.0;
    for (uint round = 0; round < 2; round++)
    {
        work_out<SENDS>(m, here, false);
        if (!THERE_ARE_FORMULAS || (m.flags & MIXED) == 0) break;
        more_glow = three(m, MIXED_GLOW, 0.0, MOST_LIGHT);
        more_open = three(m, MIXED_OPEN, 0.0, MOST_LIGHT);
        bend = three(m, MIXED_BEND, -1.0e3, 1.0e3);
        uint part = part_of(m, spot.pick, much);
        if (m.parts() == 0) break;
        m = all.all + m.first + part;
    }
    float* t = all.tables;
    bool open_pbr = (m.flags & OPEN_PBR) != 0, thin = (m.flags & THIN) != 0;
    Surface o = {};
    o.as_they_are = (m.flags & BUMPS_AS_THEY_ARE) != 0;
    o.tables = t;
    o.bend = bend;
    if (THERE_ARE_STRANDS && m.hair() != 0 && (m.flags & MIXED) == 0)
    {
        hair_at(o, m, spot, axes.outward(float3(-here.place.y, here.place.x, 0.0)), much);
        o.open += more_open;
        o.glow = more_glow;
        float open = mean(o.open), all = open + mean(o.shining);
        o.parts[OPEN_PART] = all > 0.0 ? open / all : 1.0;
        o.shining += o.open;
        return o;
    }
    float3 up = spot.up, eye = spot.eye;

    // which way it faces with its bumps
    o.n = bumped(spot, three(m, NORMAL, -1.0e3, 1.0e3), axes.outward(three(m, SLOPE, -1.0e3, 1.0e3)));
    float3 coat_n = bumped(spot, three(m, COAT_NORMAL, -1.0e3, 1.0e3), axes.outward(three(m, COAT_SLOPE, -1.0e3, 1.0e3)));
    float3 brushed = three(m, TANGENT, -1.0e3, 1.0e3);
    float3 tangent = dot(brushed, brushed) > 0.0 ? brushed : axes.outward(float3(-here.place.y, here.place.x, 0.0));
    tangent -= o.n * dot(tangent, o.n);
    tangent = dot(tangent, tangent) > 1.0e-18 ? normalize(tangent) : beside(o.n);
    float turned = 2.0 * PI * number(m, ANISOTROPIC_ROTATION, -1.0e3, 1.0e3);
    tangent = tangent * cos(turned) + cross(o.n, tangent) * sin(turned);

    // the top layers. `left` is the light that gets below them
    float alpha_ = share(m, ALPHA);
    float3 left = hidden ? 0.0 : much * alpha_;
    o.open = hidden ? 1.0 : much * (1.0 - alpha_) + more_open;
    float coat = share(m, COAT), fuzz = share(m, SHEEN);
    if (fuzz > 0.0)
    {
        float3 n = normalize(lerp(o.n, coat_n, coat));
        float c = clamp(dot(n, eye), 1.0e-4, 1.0);
        float3 lobe = sheen_of(c, number(m, SHEEN_ROUGHNESS, 0.01, 1.0));
        o.sheen = three(m, SHEEN_TINT, 0.0, 1.0) * left * (fuzz * lobe.x);
        o.sheen_frame = frame_of(n, eye - n * c, 1.0);
        o.sheen_bend = lobe.yz;
        left *= 1.0 - fuzz * lobe.x;
    }
    float coat_rough = share(m, COAT_ROUGHNESS), coat_ior = number(m, COAT_IOR, 1.0, 100.0), coat_cos = clamp(dot(coat_n, eye), 1.0e-4, 1.0);
    if (coat > 0.0)
    {
        float2 alpha = brushed_alpha(coat_rough, share(m, COAT_ANISOTROPIC), true);
        alpha = max(alpha, spot.least_alpha);
        o.coat_facets = frame_of(coat_n, tangent, alpha);
        o.coat_ior = coat_ior;
        float3 all, lobe = shine_of(t, alpha, coat_cos, coat_ior, f0_of(coat_ior), dielectric_mean(coat_ior), all);
        o.coat = lobe * coat * left;
        float deep = coat_ior / sqrt(max(coat_ior * coat_ior - (1.0 - coat_cos * coat_cos), 1.0e-6));
        left *= lerp(1.0, power(three(m, COAT_TINT, 0.0, 1.0), deep) * (1.0 - all), coat);
    }
    o.glow = three(m, EMISSION, 0.0, MOST_LIGHT) * left + (hidden ? 0.0 : more_glow);

    // what all of the rest shares
    float3 base = three(m, BASE_COLOR, 0.0, MOST_LIGHT) * share(m, BASE_WEIGHT);
    base = open_pbr ? min(base, 1.0) : base;
    float3 color = min(base, 1.0);
    float metallic = share(m, METALLIC), through = share(m, TRANSMISSION), under = share(m, SUBSURFACE);
    float3 under_color = open_pbr ? three(m, SUBSURFACE_COLOR, 0.0, 1.0) : color;
    float3 clear_color = (m.flags & DEEP_COLOR) != 0 ? 1.0 : open_pbr ? three(m, TRANSMISSION_COLOR, 0.0, 1.0) : color;
    float3 tint = three(m, SPECULAR_TINT, 0.0, MOST_LIGHT), edge = min(tint, 1.0);
    float told = number(m, IOR, 1.0e-3, 100.0), outside = THERE_IS_GLASS ? spot.outside : 1.0;
    // what nothing gets through shines less in water. In something denser than itself it has no shine, and never turns all light back
    float ior = max(told / outside, min(told, 1.0)), level = number(m, SPECULAR, 0.0, 1.0e3), rough = share(m, ROUGHNESS);
    float glass_ior = told / outside, shine_ior;
    float3 shine_f0;
    o.rough = rough;
    if (open_pbr)
    {
        glass_ior = scaled_ior(told, level) / outside; // what goes through both bends as if there was no coat
        if (coat > 0.0)
        {
            // what light meets below a coat is the step from one to the other
            ior = lerp(ior, max(coat_ior / told, told / coat_ior), coat);
            float r2 = rough * rough, c2 = coat_rough * coat_rough;
            rough = lerp(rough, min(sqrt(sqrt(r2 * r2 + 2.0 * c2 * c2)), 1.0), coat);
        }
        shine_ior = scaled_ior(ior, level);
        shine_f0 = f0_of(shine_ior);
    }
    else
    {
        shine_ior = level == 0.5 ? ior : scaled_ior(ior, 2.0 * level);
        shine_f0 = min(tint * (f0_of(ior) * 2.0 * level), 1.0);
    }
    // OpenPBR's color of the shine is that of all of it, Principled's only of what comes back straight on
    float3 off = open_pbr ? edge : 1.0;
    if (open_pbr && coat > 0.0)
    {
        float f0 = f0_of(shine_ior);
        float3 glossy = edge * f0;
        float3 solid = lerp(glossy + (1.0 - glossy) * color, under_color, under);
        float3 glass = glossy + (1.0 - f0) * clear_color;
        float3 all = lerp(lerp(solid, glass, through), color, metallic);
        float back = 1.0 - (1.0 - coat_mean(coat_ior)) / (coat_ior * coat_ior), straight = dielectric(coat_cos, coat_ior).x;
        float k = lerp(straight, back, lerp(lerp(1.0, o.rough, f0), o.rough, metallic)), dark = coat * share(m, COAT_DARKENING);
        left *= lerp(1.0, (1.0 - k) / max(1.0 - all * k, 1.0e-6), dark);
    }
    float3 lost = three(m, LOST, 0.0, 1.0), along = axes.inward(tangent), across = axes.inward(cross(o.n, tangent));
    float2 alpha = brushed_alpha(rough, share(m, ANISOTROPIC), open_pbr);
    alpha = min(sqrt(alpha * alpha + 2.0 * float2(dot(lost, along * along), dot(lost, across * across))), 1.0);
    float2 own_alpha = alpha;                        // a pane is not blurred: shadow rays go straight through it
    alpha = max(alpha, spot.least_alpha);
    o.facets = frame_of(o.n, tangent, alpha);
    float c = clamp(dot(o.n, eye), 1.0e-4, 1.0);
    o.film = { share(m, THIN_FILM), number(m, THIN_FILM_THICKNESS, 0.0, 1.0e5), number(m, THIN_FILM_IOR, 1.0e-3, 100.0) / outside };

    if (metallic > 0.0)
    {
        o.metal_f0 = color;
        o.metal_bend = lerp(color, 1.0, SIX_SEVENTHS_5) * (7.0 / (SIX_SEVENTHS_5 * 6.0 / 7.0)) * (1.0 - edge);
        float3 gives = saturate(lerp(color, 1.0, 1.0 / 21.0) - o.metal_bend / 126.0);
        o.metal = made_up(t, alpha, c, gives) * left * (metallic * (open_pbr ? min(level, 1.0) : 1.0));
        left *= 1.0 - metallic;
    }
    if (through > 0.0)
    {
        float3 much = left * through, tints = clear_color;
        float3 f0 = open_pbr ? (coat > 0.0 ? shine_f0 : f0_of(glass_ior)) : min(tint * f0_of(glass_ior), 1.0);
        if (thin)
        {
            float3 on, back = pane_of(t, o.film, c, glass_ior, f0, off, tints, on);
            o.pane = back * much * made_up(t, alpha, c, edge);
            float e = max(glass_ior, 1.0 / glass_ior), less = 3.4 * (e - 1.0) * (e - 0.5) * (e - 0.5) / (e * e * e);
            o.behind_alpha = min(sqrt(own_alpha.x * own_alpha.y) * less, 1.0);
            if (o.behind_alpha < SHARP) o.open += on * much;
            else o.behind = on * much * made_up(t, o.behind_alpha, c, 1.0);
        }
        else
        {
            o.glass_ior = spot.inside ? 1.0 / glass_ior : glass_ior;
            o.glass_f0 = f0;
            o.glass_film = o.film;
            if (spot.inside) o.glass_film.ior *= o.glass_ior;
            // what goes straight on loses nothing between the facets
            float3 more = much;
            if (!o.glass_sharp()) more /= in_cube(t + (o.glass_ior < 1.0 ? GLASSES_INSIDE : GLASSES), rough_of(alpha), sqrt(c), o.glass_ior);
            o.whole = (m.flags & NO_REFLECTION) != 0;
            o.glass_off = o.whole ? 0.0 : more * (spot.inside ? 1.0 : off);
            o.glass_through = more * (open_pbr ? tints : sqrt(tints));
        }
        left *= 1.0 - through;
    }
    float3 shine_now = 0.0;
    if (abs(shine_ior - 1.0) > 1.0e-6 || o.film.is_there())
    {
        float real = f0_of(shine_ior), s_ = saturate((dielectric_mean(shine_ior) - real) / max(1.0 - real, 1.0e-6));
        float3 all, lobe = shine_of(t, alpha, c, shine_ior, shine_f0, off * lerp(shine_f0, 1.0, s_), all);
        shine_now = clear(t, o.film, c, shine_ior, shine_f0);
        if (o.film.is_there()) all = lobe * in_square(t, rough_of(alpha), sqrt(c)) * shine_now;
        o.shine = lobe * off * left;
        o.shine_ior = shine_ior;
        o.shine_f0 = shine_f0;
        left *= 1.0 - min(largest(all * off), 1.0);
    }
    // what is scattered below
    float3 scattered = under_color * left * under;
    o.flat_ = base * left * (1.0 - under);
    if (thin)
    {
        float on = 0.5 * (1.0 + number(m, SUBSURFACE_ANISOTROPY, -1.0, 1.0));
        o.flat_ += scattered * (1.0 - on);
        o.flat_behind = scattered * on;
    }
    else
    {
#ifdef GLASS
        if (spot.deep && under > 0.0)
        {
            // as deep as a ray starts below the surface nobody can tell where light comes out
            o.below.far = three(m, SUBSURFACE_RADIUS, 0.0, 1.0e6) * number(m, SUBSURFACE_SCALE, 0.0, 1.0e6);
            float3 is_deep = select(o.below.far > 0.5 * spot.off, 1.0, 0.0);
            o.below.share = left * under * is_deep;
            o.below.color = under_color;
            o.below.leans = number(m, SUBSURFACE_ANISOTROPY, -0.99, 0.99);
            o.below.ior = clamp(told / outside, 1.01, 3.8);
            o.below.alpha = o.rough * o.rough;
            o.parts[DEEP_PART] = mean(scattered * is_deep);
            scattered *= 1.0 - is_deep;
        }
#endif
        o.flat_ += scattered;
    }
    if ((m.flags & (TOON | TOON_SHINE)) != 0)
    {
        float3 around = (m.flags & TOON) != 0 ? o.n : 2.0 * dot(o.n, eye) * o.n - eye;
        o.steps = { max(0.5 * PI * o.rough, 1.0e-3), 0.5 * PI * coat_rough, around };
    }
    o.grain = grain_of(share(m, DIFFUSE_ROUGHNESS), lerp(color, under_color, under), c);

    // how often a path goes each way: by how much light it is likely to bring
    float3 f = o.whole ? 0.0 : clear(t, o.glass_film, c, or_one(o.glass_ior), o.glass_f0), f_on = 1.0 - f;
    if (!o.facets.sharp()) { f = clamp(f, 0.1, 0.9); f_on = clamp(f_on, 0.1, 0.9); }
    float3 fuzzy = o.sheen, coated = o.coat * dielectric(coat_cos, or_one(o.coat_ior)).x, glassy = o.glass_through * f_on;
    float3 shining = o.metal * metals(t, o.film, c, o.metal_f0, o.metal_bend) + o.glass_off * f + o.pane
        + o.shine * shine_now;
    o.parts[SHEEN_PART] = mean(fuzzy);
    o.parts[COAT_PART] = mean(coated);
    o.parts[SHINE_PART] = mean(shining);
    o.parts[GLASS_PART] = mean(glassy);
    o.parts[PANE_PART] = mean(o.behind);
    o.parts[FLAT_PART] = mean(o.flat_);
    o.parts[FLAT_BEHIND_PART] = mean(o.flat_behind);
    o.parts[OPEN_PART] = mean(o.open);
    o.color = fuzzy + o.flat_ + o.flat_behind + o.below.share * o.below.color;
    o.shining = coated + shining + glassy + o.behind + o.open;
    float sum = 0.0;
    for (uint k = 0; k < PARTS; k++) sum += o.parts[k];
    for (uint k = 0; k < PARTS; k++) o.parts[k] = sum > 0.0 ? o.parts[k] / sum : 0.0;
    return o;
}

// The place where light comes out again: white chalk with the bumps of what lies there, for all that it lost is counted by then.
public Surface emerges(Surface m)
{
    m.open = m.glow = m.sheen = m.coat = m.metal = m.glass_off = m.glass_through = m.shine = m.pane = m.behind = m.flat_behind = 0.0;
    m.flat_ = 1.0;
    m.hair = {};
    m.grain = grain_of(0.0, 1.0, 1.0);
    m.steps = {};
    for (uint k = 0; k < PARTS; k++) m.parts[k] = k == FLAT_PART ? 1.0 : 0.0;
    return m;
}

float or_one(float ior) { return ior > 0.0 ? ior : 1.0; }
float3 power(float3 x, float y) { return select(x > 0.0, pow(max(x, 1.0e-30), y), 0.0); }

// The lobe of a clear thing's shine, and what all of it comes to.
float3 shine_of(float* t, float2 alpha, float cos_, float ior, float3 f0, float3 gives, out float3 all)
{
    float rough = rough_of(alpha);
    if (rough < 0.02)
    {
        float real = f0_of(ior);
        all = lerp(f0, 1.0, saturate((dielectric(cos_, ior).x - real) / max(1.0 - real, 1.0e-6)));
        return 1.0;
    }
    float3 more = made_up(t, alpha, cos_, gives);
    all = more * in_square(t, rough, sqrt(cos_)) * lerp(f0, 1.0, in_cube(t + SHINES, rough, sqrt(cos_), ior));
    return more;
}

// A pane that is too thin to bend anything: what comes back of light, and what gets through.
float3 pane_of(float* t, Film film, float cos_, float ior, float3 f0, float3 off, float3 tint, out float3 on)
{
    float3 front = clear(t, film, cos_, ior, f0);
    float below = dielectric(cos_, ior).y;
    on = 0.0;
    if (below == 0.0) return front * off;
    float3 color = power(tint, 1.0 / below), back = front;
    if (film.is_there())
    {
        film.ior /= ior;
        back = clear(t, film, below, 1.0 / ior, f0);
    }
    float3 again = back * color;
    on = color * (1.0 - front) * (1.0 - back) / max(1.0 - again * again, 1.0e-6);
    return front * off + on * again;
}

// What goes off the facets, for light that meets them so far aslant.
float3 off_them(Surface m, float cos_)
{
    float3 sum = m.pane;
    if (any(m.metal > 0.0)) sum += m.metal * metals(m.tables, m.film, cos_, m.metal_f0, m.metal_bend);
    if (any(m.shine > 0.0)) sum += m.shine * clear(m.tables, m.film, cos_, m.shine_ior, m.shine_f0);
    if (any(m.glass_off > 0.0)) sum += m.glass_off * clear(m.tables, m.glass_film, cos_, m.glass_ior, m.glass_f0);
    return sum;
}

public struct Light { public float3 light; public float chance; };

// How much of the light from `to` goes on to the eye, for a light that covers one unit of angle, slant included; and how likely `goes_on`
// takes this way, for each unit of angle. Mirrors are not in it: no lamp finds the way by chance.
// `shares`: how much of it counts for what scatters, for what shines and for what lets light through.
public Light gives(Surface m, Spot spot, float3 to, float3 shares)
{
    if (THERE_ARE_STRANDS && m.hair.is_there()) return hair_gives(m, spot, to, shares);
    float own;
    return lobes(m, spot, to, PARTS, PARTS, 0.0, shares, own);
}

// Light that the surface itself has just begun to see can't yet be all there on a bump that faces it: without this a bumped ball has black
// edges between light and shade. Cycles' Bump Map Correction (kernel/closure/bsdf.h).
float grazes(float3 up, float3 n, float3 to)
{
    float d = abs(dot(up, n)), c = abs(dot(up, to));
    if (d >= 0.999999 || c >= 1.0) return 1.0;
    if (c < 1.0e-6) return 0.0;
    float a2 = saturate(0.125 * (1.0 / (d * d) - 1.0));
    return 2.0 / (1.0 + sqrt(1.0 + a2 * (1.0 / (c * c) - 1.0)));
}

// `mirror`: a part so smooth that `to` is the only way it takes, off a facet met so far `aslant`. Then the answer is that part's share alone, and `chance` counts nothing.
// `own`: how likely the part `maker` by itself takes this way.
Light lobes(Surface m, Spot spot, float3 to, uint maker, uint mirror, float aslant, float3 shares, out float own)
{
    own = 0.0;
    float3 sum = 0.0;
    float chance = 0.0;
    if (dot(spot.up, to) > 0.0)
    {
        if (m.parts[SHEEN_PART] > 0.0 && mirror == PARTS)
        {
            float3 w = m.sheen_frame.inward(to);
            float a = m.sheen_bend.x, p = a * w.x + m.sheen_bend.y * w.z, q = a * w.y, k = a / (p * p + q * q + w.z * w.z);
            float f = max(w.z, 0.0) / PI * k * k;
            sum += m.sheen * (f * shares.x);
            chance += f * m.parts[SHEEN_PART];
            if (maker == SHEEN_PART) own = f;
        }
        float3 eye = m.coat_facets.inward(spot.eye), w = m.coat_facets.inward(to);
        bool asked = mirror == PARTS && !m.coat_facets.sharp() || mirror == COAT_PART;
        if (m.parts[COAT_PART] > 0.0 && asked && min(eye.z, w.z) > 0.0)
        {
            float2 f = mirror == PARTS ? off_facets(m.coat_facets.alpha, eye, w) : 1.0;
            sum += m.coat * (shares.y * f.x * dielectric(dot(normalize(eye + w), eye), m.coat_ior).x);
            chance += f.y * m.parts[COAT_PART];
            if (maker == COAT_PART) own = f.y;
        }
        eye = m.facets.inward(spot.eye);
        w = m.facets.inward(to);
        asked = mirror == PARTS && !m.facets.sharp() || mirror == SHINE_PART;
        if (m.parts[SHINE_PART] > 0.0 && asked && min(eye.z, w.z) > 0.0)
        {
            float2 f = mirror == PARTS ? off_facets(m.facets.alpha, eye, w) : 1.0;
            sum += off_them(m, dot(normalize(eye + w), eye)) * (f.x * shares.y);
            chance += f.y * m.parts[SHINE_PART];
            if (maker == SHINE_PART) own = f.y;
        }
        float slant = dot(m.n, to);
        if (slant > 0.0 && mirror == PARTS)
        {
            // light in steps comes evenly from all sides that count
            float all = m.steps.are_there() ? m.steps.chance() : slant / PI, much = m.steps.are_there() ? m.steps.gives(to) : 1.0;
            all = much > 0.0 ? all : 0.0;
            sum += shares.x * (m.steps.are_there() ? m.flat_ * (all * much) : m.flat_ * grain_gives(m.grain, m.n, spot.eye, to) * (m.as_they_are ? 1.0 : grazes(spot.up, m.n, to)));
            chance += all * m.parts[FLAT_PART];
            if (maker == FLAT_PART) own = all;
        }
        return { sum, chance };
    }
    float3 eye = m.facets.inward(spot.eye), w = m.facets.inward(to);
    bool asked = mirror == PARTS && !m.glass_sharp() || mirror == GLASS_PART;
    if (m.parts[GLASS_PART] > 0.0 && asked && w.z < 0.0 && eye.z > 0.0)
    {
        float3 f = mirror == PARTS ? through_facets(m.facets.alpha, eye, w, m.glass_ior) : float3(1.0, 1.0, aslant);
        if (f.y > 0.0)
        {
            sum += m.glass_through * (m.whole ? 1.0 : 1.0 - clear(m.tables, m.glass_film, f.z, m.glass_ior, m.glass_f0)) * (f.x * shares.z);
            chance += f.y * m.parts[GLASS_PART];
            if (maker == GLASS_PART) own = f.y;
        }
    }
    float3 mirrored = to - m.n * (2.0 * dot(m.n, to));
    float slant = dot(m.n, mirrored);
    if (slant <= 0.0 || mirror != PARTS) return { sum, chance };
    if (m.parts[PANE_PART] > 0.0 && eye.z > 0.0)
    {
        float2 f = off_facets(m.behind_alpha, eye, m.facets.inward(mirrored));
        sum += m.behind * (f.x * shares.z);
        chance += f.y * m.parts[PANE_PART];
        if (maker == PANE_PART) own = f.y;
    }
    if (m.parts[FLAT_BEHIND_PART] > 0.0)
    {
        sum += shares.z * m.flat_behind * grain_gives(m.grain, m.n, spot.eye, mirrored) * (m.as_they_are ? 1.0 : grazes(spot.up, m.n, to));
        chance += slant / PI * m.parts[FLAT_BEHIND_PART];
        if (maker == FLAT_BEHIND_PART) own = slant / PI;
    }
    return { sum, chance };
}

// The light it gives by itself toward the eye. The path counts it whole, which is right as long as no lamp that is asked is a thing: the first
// that is one has to be weighed here as `met` in light.slang does with suns, and that then needs to know what was met and how far.
public float3 glows(Surface m, Spot spot) { return m.glow; }

// What is given out for the pixel: of white light, what comes back by scattering and as in a mirror or through it, and how rough it is, 0
// to 1.
public struct Looks { public float3 color, shine; public float rough; };

public Looks given_of(Surface m, Spot spot) { return { m.color, m.shining, m.rough }; }

// A way for the path to go on.
public struct Way
{
    public float3 to;
    public float3 share;         // of the light from there that goes on to the eye, divided by the chance of the way. 0: there is none
    public float chance;         // as above. ONLY_WAY when no lamp could have found it
    public bool straight;        // it is not a new way: the path goes on as if nothing was there
    public uint was;             // what kind of bounce: see paths.slang
};

// Evenly on a disk, put up onto the half ball over it: more often where it counts more.
float3 evenly(float2 u) { float r = sqrt(u.x), around = 2.0 * PI * u.y; return { r * cos(around), r * sin(around), sqrt(max(1.0 - u.x, 1.0e-7)) }; }

// `which` chooses among the parts of a material.
public Way goes_on(Surface m, Spot spot, float2 u, float which)
{
    Way none = { spot.up, 0.0, ONLY_WAY, false, 0 };
    float open = m.parts[OPEN_PART];
    if (THERE_ARE_STRANDS && m.hair.is_there() && which >= open && open < 1.0) return hair_goes(m, spot, u, (which - open) / (1.0 - open));
    uint part = PARTS;
    for (uint k = 0; k < PARTS; k++)
    {
        if (m.parts[k] <= 0.0) continue;
        part = k;
        if (which < m.parts[k]) break;
        which -= m.parts[k];
    }
    if (part == PARTS) return none;
    float p = m.parts[part];
    if (part == OPEN_PART)
    {
        // a way that turns is a new one, as through glass. It never comes back to the side it came from
        float3 on = normalize(m.bend - spot.eye);
        if (any(m.bend != 0.0) && dot(spot.up, on) < 0.0) return { on, m.open / p, ONLY_WAY, false, WAS_GLOSSY | WAS_SHARP | WAS_THROUGH };
        return { -spot.eye, m.open / p, ONLY_WAY, true, 0 };
    }
#ifdef GLASS
    if (part == DEEP_PART)
    {
        // bent as if it came into glass. What the facets hide is not counted, as only its way matters: so does Cycles
        Facets f = { m.facets.x, m.n, m.below.alpha };
        float3 eye = f.inward(spot.eye), h = f.sharp() ? float3(0, 0, 1) : facet(f.alpha, eye, u);
        float c = dot(h, eye);
        float3 in_ = normalize(f.outward(h * (c / m.below.ior - dielectric(c, m.below.ior).y) - eye / m.below.ior));
        float up = dot(spot.up, in_);
        if (up > -1.0e-3) in_ = normalize(in_ - spot.up * (up + max(abs(up), 1.0e-2)));
        return { in_, m.below.share / p, ONLY_WAY, false, WAS_UNDER };
    }
#endif
    bool behind = part == GLASS_PART || part == PANE_PART || part == FLAT_BEHIND_PART;
    bool sharp = false;
    float3 to;
    float aslant = 1.0;
    if (part == SHEEN_PART)
    {
        float3 w = evenly(u);
        to = m.sheen_frame.outward(normalize(float3(w.x - w.z * m.sheen_bend.y, w.y, w.z * m.sheen_bend.x)));
    }
    else if (part >= FLAT_PART)
    {
        Facets f = { m.facets.x, m.n, 1.0 };
        to = m.steps.are_there() && part == FLAT_PART ? m.steps.way(m.facets.x, u) : f.outward(evenly(u));
        if (behind) to -= m.n * (2.0 * dot(m.n, to));
    }
    else
    {
        Facets f = m.facets;
        if (part == COAT_PART) f = m.coat_facets;
        if (part == PANE_PART) f.alpha = m.behind_alpha;
        float3 eye = f.inward(spot.eye), h = f.sharp() ? float3(0, 0, 1) : facet(f.alpha, eye, u);
        float c = dot(h, eye);
        aslant = c;
        if (part == GLASS_PART)
        {
            float below = dielectric(c, m.glass_ior).y;
            if (below == 0.0) return none;
            to = normalize(f.outward(h * (c / m.glass_ior - below) - eye / m.glass_ior));
            sharp = m.glass_sharp();
        }
        else
        {
            to = normalize(f.outward(h * (2.0 * c) - eye));
            if (behind) to -= m.n * (2.0 * dot(m.n, to));
            sharp = f.sharp();
        }
    }
    // A facet can send light to the wrong side, or below the side its own part stands on. Another part may answer for that way, but by its own
    // chance alone, and the light would be too much.
    if (behind != (dot(spot.up, to) < 0.0)) return none;
    float own;
    Light g = lobes(m, spot, to, part, sharp ? part : PARTS, aslant, 1.0, own);
    uint was = (part >= FLAT_PART || part == SHEEN_PART ? WAS_DIFFUSE : sharp ? WAS_GLOSSY | WAS_SHARP : WAS_GLOSSY) | (behind ? WAS_THROUGH : 0);
    if (sharp) return { to, g.light / p, ONLY_WAY, false, was };
    if (own <= 0.0) return none;
    return { to, g.light / g.chance, g.chance, false, was };
}

// Shadows go through what is cut out or thin and clear, and take on its color. A walk asks the first of these at each thing in a shadow's
// way, so it must cost no more than a look at the material. When it says no, `lets_through` is asked at one surface after the other: what
// part of the light goes on.
public float3 lets_through(Shapes* s, Materials* all, Spot spot)
{
    Material* m = all.all + spot.material;
    if ((m.flags & HIDDEN_BACK_SHADOWS) != 0 && spot.inside) return 1.0;
    if ((m.flags & OPEN_SHADOWS) == 0) return 0.0;
    // clear thin glass has layers above it that take of the light. For all else only the formula that says how open it is count
    if ((m.flags & THIN) != 0 && (m.words_many > 0 || m.values[TRANSMISSION] > 0.0)) return surface_at<false>(s, all, spot).open;
    if (THERE_ARE_STRANDS && m.hair() != 0) return surface_at<false>(s, all, spot).open;
    Thing thing = thing_at(s, spot.met.thing, spot.time);
    work_out<false>(m, here_of(s, thing, axes_of(thing), spot, all), true);
    return THERE_ARE_FORMULAS && (m.flags & MIXED) != 0 ? three(m, MIXED_OPEN, 0.0, MOST_LIGHT) : 1.0 - alpha_of(m);
}
