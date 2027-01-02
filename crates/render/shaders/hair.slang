// SPDX-License-Identifier: GPL-3.0-or-later
// Follows the closures of Cycles (kernel/closure: bsdf_principled_hair_chiang.h, bsdf_principled_hair_huang.h, bsdf_hair.h).
// SPDX-FileCopyrightText: 2009-2010 Sony Pictures Imageworks Inc., et al.; 2011-2026 Blender Foundation. Licences of those files:
// Apache-2.0, and BSD-3-Clause (bsdf_hair.h).
// What a hair does with light: some comes off its skin, some goes through, and some turns back inside and comes out again, with its color.
//
// Chiang et al., A practical and controllable hair and fur model for production path tracing (2016). Huang et al., A Microfacet-based Hair
// Scattering Model (2022). And the two older halves of Blender's Hair BSDF.
//
// `eye` and `to` point away from the hair. Here `to` is where light comes from.
implementing material;
import paths;
import shapes;
import records;
import values;
import random;
import strands;

// `Fiber.kind`. As src/material.rs has it.
static const uint CHIANG = 1, HUANG = 2, OFF_HAIR = 3, THROUGH_HAIR = 4;

public struct Fiber
{
    public uint kind;            // 0: it is no hair
    public float3 x, y, z;              // Huang: y along the hair, else x. Across it the others
    public float3 n;
    public float3 much;
    public float3 sigma;                // how much light dies away in it, for each of its radii
    public float along, around;         // how rough it is: Chiang's two numbers, the two angles of the older ones, or the alpha of Huang's facets
    public float first;                 // the same for what comes off its skin
    public float tilt, ior;
    public float h;                     // where it is met across it: -1 and 1 at its edges
    public float3 lobes;                // how much comes off, goes through and turns back
    public float flat_;                 // the short way through it, of the long one
    public float reach;                 // half of how wide it is seen
    public float pixel;                 // half of how much of that the ray sees

    public bool is_there() { return kind != 0; }
};

struct Dice
{
    uint state;
    [mutating] float next() { state = mix(state, 0x51ed270bu); return float(state >> 8) * 5.9604645e-8; }
    [mutating] float2 two() { float a = next(); return { a, next() }; }
};

Dice dice_of(float3 a, float3 b) { uint3 p = asuint(a), q = asuint(b); return { mix(mix(mix(p.x, p.y), mix(p.z, q.x)), mix(q.y, q.z)) }; }

float root(float x) { return sqrt(max(x, 0.0)); }
float other(float sin_) { return root(1.0 - sin_ * sin_); }
float3 in_frame(Fiber f, float3 w) { return { dot(f.x, w), dot(f.y, w), dot(f.z, w) }; }
float3 in_world(Fiber f, float3 w) { return f.x * w.x + f.y * w.y + f.z * w.z; }

// `radius`: of the hair, in the world.
Fiber fiber_of(Material* m, uint kind, Spot spot, float3 along, float radius, float3 flat_to, float3 much)
{
    Fiber f = {};
    f.kind = kind;
    f.much = much;
    f.n = spot.up;
    f.sigma = three(m, BASE_COLOR, 0.0, MOST_LIGHT);
    f.ior = number(m, IOR, 1.0e-3, 100.0);
    f.ior = abs(f.ior - 1.0) < 1.0e-4 ? 1.0001 : f.ior;
    f.tilt = -number(m, ANISOTROPIC_ROTATION, -1.0e3, 1.0e3);
    // like facets, it is never smoother than a path that came off something dull is told
    f.along = number(m, ROUGHNESS, 0.001, 1.0);
    f.around = number(m, COAT_ROUGHNESS, 0.001, 1.0);
    if (kind == HUANG)
    {
        f.along = max(f.along, spot.least_alpha);
        f.lobes = three(m, SPECULAR_TINT, 0.0, MOST_LIGHT);
        f.flat_ = number(m, SHEEN_ROUGHNESS, 0.01, 100.0);
        f.y = along;
        float3 side = cross(along, spot.eye);
        side = dot(side, side) > 1.0e-12 ? normalize(side) : beside(along);
        f.h = clamp(-dot(side, spot.up), -1.0, 1.0);
        f.x = side;
        if (f.flat_ != 1.0)
        {
            float3 n = flat_to - along * dot(flat_to, along);
            f.x = dot(n, n) > 1.0e-12 ? normalize(n) : beside(along);
            if (f.flat_ > 1.0)
            {
                f.flat_ = 1.0 / f.flat_;
                f.x = normalize(cross(cross(along, f.x), along));
            }
        }
        f.z = cross(f.x, f.y);
        float3 eye = in_frame(f, spot.eye);
        f.reach = sqrt(1.0 - (1.0 - f.flat_ * f.flat_) * eye.x * eye.x / max(eye.x * eye.x + eye.z * eye.z, 1.0e-12));
        f.pixel = spot.seen && radius > 0.0 ? 0.5 * spot.wide / radius : 1.0;
        return f;
    }
    f.x = along;
    if (kind == CHIANG)
    {
        f.y = cross(along, spot.eye);
        f.y = dot(f.y, f.y) > 1.0e-12 ? normalize(f.y) : beside(along);
        f.z = cross(f.x, f.y);
        f.h = clamp(dot(cross(spot.up, f.x), f.z), -1.0, 1.0);
        float first = clamp((1.0 - share(m, COAT)) * f.along, 0.001, 1.0);
        f.first = max(spread(first), spot.least_alpha);
        f.along = max(spread(f.along), spot.least_alpha);
        float s = f.around;
        f.around = (0.265 * s + 1.194 * s * s + 5.372 * pow(s, 22.0)) * 0.626657069;
        f.around = max(f.around, spot.least_alpha);
        return f;
    }
    f.along = max(f.along, spot.least_alpha);
    f.around = max(f.around, spot.least_alpha);
    return f;
}

float spread(float v) { float s = 0.726 * v + 0.812 * v * v + 3.7 * pow(v, 20.0); return s * s; }

// Chiang. ---------------------------------------------------------------------------------------------------------------------------------

float turned(uint p, float out_, float in_) { return 2.0 * float(p) * in_ - 2.0 * out_ + float(p) * PI; }
float around_once(float a) { return a + PI - 2.0 * PI * floor((a + PI) / (2.0 * PI)) - PI; }
float below(float x, float s) { return 1.0 / (1.0 + exp(min(-x / s, 88.0))); }

float across(float phi, uint p, float s, float out_, float in_)
{
    float v = exp(-abs(around_once(phi - turned(p, out_, in_))) / s);
    return v / (s * (1.0 + v) * (1.0 + v)) / (1.0 - 2.0 * below(-PI, s));
}

float bessel(float x)
{
    float q = 0.25 * x * x, one = 1.0, sum = 1.0;
    for (uint i = 1; i < 10; i++) { one *= q / float(i * i); sum += one; }
    return sum;
}

// `sin_`, `cos_`: of the two ways against the plane across the hair.
float lengthwise(float2 a, float2 b, float v)
{
    float c = a.y * b.y / v, s = a.x * b.x / v;
    if (v > 0.1) return exp(-s) * bessel(c) / (sinh(1.0 / v) * 2.0 * v);
    float i0 = c > 12.0 ? c + 0.5 * (1.0 / (8.0 * c) - 1.837877066 - log(c)) : log(bessel(c));
    return exp(i0 - s - 1.0 / v + 0.6931 + log(0.5 / v));
}

struct Chiang
{
    float2 eye[4];               // sine and cosine of the way to the eye, as the scales turn it for each part
    float3 much[4];
    float chance[4];
    float phi, out_, in_;

    float wide(Fiber f, uint p) { return p == 0 ? f.first : p == 1 ? 0.25 * f.along : 4.0 * f.along; }

    Light gives(Fiber f, float2 to, float phi_to)
    {
        float3 sum = 0.0;
        float all = 0.0;
        for (uint p = 0; p < 4; p++)
        {
            float one = lengthwise(to, eye[p], wide(f, p)) * (p == 3 ? 0.5 / PI : across(phi_to - phi, p, f.around, out_, in_));
            sum += much[p] * one;
            all += chance[p] * one;
        }
        return { sum, all };
    }
};

Chiang chiang_of(Fiber f, float3 eye)
{
    Chiang c;
    float3 w = in_frame(f, eye);
    float s = clamp(w.x, -1.0, 1.0), k = other(s);
    c.phi = atan2(w.z, w.y);
    float ct = other(s / f.ior), sin_in = clamp(f.h * k / sqrt(max(f.ior * f.ior - s * s, 1.0e-12)), -1.0, 1.0);
    c.out_ = asin(f.h);
    c.in_ = asin(sin_in);
    float3 t = exp(-f.sigma * (2.0 * other(sin_in) / max(ct, 1.0e-6)));
    float off = dielectric(k * other(f.h), f.ior).x;
    c.much[0] = off;
    c.much[1] = (1.0 - off) * (1.0 - off) * t;
    c.much[2] = c.much[1] * t * off;
    c.much[3] = c.much[2] * t * off / max(1.0 - t * off, 1.0e-6);
    float sum = 0.0;
    for (uint p = 0; p < 4; p++) { c.chance[p] = mean(c.much[p]); sum += c.chance[p]; }
    for (uint p = 0; p < 4; p++) c.chance[p] /= max(sum, 1.0e-30);
    float s1 = sin(f.tilt), c1 = other(s1), s2 = 2.0 * s1 * c1, c2 = c1 * c1 - s1 * s1, s4 = 2.0 * s2 * c2, c4 = c2 * c2 - s2 * s2;
    c.eye[0] = { s * c2 - k * s2, abs(k * c2 + s * s2) };
    c.eye[1] = { s * c1 + k * s1, abs(k * c1 - s * s1) };
    c.eye[2] = { s * c4 + k * s4, abs(k * c4 - s * s4) };
    c.eye[3] = { s, k };
    return c;
}

Way chiang_goes(Fiber f, float3 eye, float2 u, float which)
{
    Chiang c = chiang_of(f, eye);
    uint p = 0;
    for (; p < 3; p++)
    {
        if (which < c.chance[p]) break;
        which -= c.chance[p];
    }
    float z = clamp(which / max(c.chance[p], 1.0e-30), 1.0e-5, 1.0), v = c.wide(f, p);
    float k = 1.0 + v * log(z + (1.0 - z) * exp(-2.0 / v));
    float s = clamp(-k * c.eye[p].x + other(k) * cos(2.0 * PI * u.y) * c.eye[p].y, -1.0, 1.0), phi = 2.0 * PI * u.x;
    if (p < 3)
    {
        float low = below(-PI, f.around), x = u.x * (1.0 - 2.0 * low) + low;
        phi = turned(p, c.out_, c.in_) + clamp(-f.around * log(1.0 / max(x, 1.0e-12) - 1.0), -PI, PI);
    }
    phi += c.phi;
    float2 to = { s, other(s) };
    Light g = c.gives(f, to, phi);
    float3 way = normalize(f.y * (to.y * cos(phi)) + f.z * (to.y * sin(phi)) + f.x * s);
    if (!(g.chance > 0.0)) return { way, 0.0, ONLY_WAY, false, 0 };
    return { way, f.much * g.light / g.chance, g.chance, false, WAS_GLOSSY | (p == 0 ? 0 : WAS_THROUGH) };
}

Light chiang_gives(Fiber f, float3 eye, float3 to)
{
    float3 w = in_frame(f, to);
    float s = clamp(w.x, -1.0, 1.0);
    Light g = chiang_of(f, eye).gives(f, float2(s, other(s)), atan2(w.z, w.y));
    return { f.much * g.light, g.chance };
}

// Huang. In a frame of the hair, whose section is an ellipse 1 wide and `b` high. ---------------------------------------------------------

float level(float3 w) { return root(w.x * w.x + w.z * w.z); }
float phi_of(float3 w) { return atan2(w.x, w.z); }
float to_phi(float gamma, float b) { return b == 1.0 ? gamma : atan2(b * sin(gamma), cos(gamma)); }
float2 on_ellipse(float gamma, float b) { return { sin(gamma), b * cos(gamma) }; }

float gamma_at(float h, float b, float3 eye) { return b == 1.0 ? -asin(h) : atan2(eye.z, -b * eye.x) - acos(-h); }
float h_at(float phi, float b, float3 eye)
{
    if (b == 1.0) return -sin(phi);
    float gamma = atan2(sin(phi), b * cos(phi)), k = max(level(eye), 1.0e-9);
    return -eye.z / k * sin(gamma) + b * eye.x / k * cos(gamma);
}
float gamma_by_h(float3 eye, float gamma, float b)
{
    float k = max(level(eye), 1.0e-9), d = b == 1.0 ? cos(gamma) : eye.z / k * cos(gamma) + b * eye.x / k * sin(gamma);
    return d == 0.0 ? 0.0 : 1.0 / d;
}
float arc(float b, float gamma) { float s = sin(gamma); return b == 1.0 ? 1.0 : sqrt(1.0 - (1.0 - b * b) * s * s); }

// Off the skin there, tilted as its scales are.
float3 off_skin(float tilt, float gamma, float b)
{
    float s = sin(gamma), c = cos(gamma);
    if (b != 1.0 && abs(c) >= 1.0e-6)
    {
        float t = b * s / c;
        c = (c < 0.0 ? -1.0 : 1.0) / sqrt(t * t + 1.0);
        s = c * t;
    }
    return { s * cos(tilt), sin(tilt), c * cos(tilt) };
}

float facet_on(float alpha, float c) { float a = alpha * alpha, k = min(c * c, 1.0), d = 1.0 - k + a * k; return a / (PI * d * d); }
float hid(float alpha, float c) { return 0.5 * (sqrt(1.0 + alpha * alpha * max(1.0 / max(c * c, 1.0e-30) - 1.0, 0.0)) - 1.0); }
float unhid(float alpha, float a, float b) { return 1.0 / (1.0 + hid(alpha, a) + hid(alpha, b)); }
float unhid_then(float alpha, float a, float b) { float h = hid(alpha, a); return (1.0 + h) / (1.0 + h + hid(alpha, b)); }
bool sees(float3 v, float3 m, float3 h) { return dot(v, h) > 0.0 && dot(v, m) > 0.0; }

float3 facet_of(float alpha, float3 eye, float3 m, float2 u)
{
    Facets k = { beside(m), m, alpha };
    return normalize(k.outward(facet(alpha, k.inward(eye), u)));
}

// How much brighter a rough one has to be for the light that is lost between its facets.
float made_up_hair(float* t, float c, float alpha, float ior)
{
    return 1.0 / max(in_cube(t + (ior < 1.0 ? GLASSES_INSIDE : GLASSES), sqrt(alpha), sqrt(saturate(c)), ior), 1.0e-6);
}

float3 back_of_it(float3 w, float3 h) { return h * (2.0 * dot(w, h)) - w; }

float3 dies(float3 sigma, float far, float3 way) { return exp(-sigma * (far / max(level(way), 1.0e-6))); }

float3 huang_off(float* t, Fiber f, float3 eye, float3 to, float2 h)
{
    if (f.lobes.x <= 0.0) return 0.0;
    float b = f.flat_, a = f.along, long_ = h.y - h.x;
    float3 half_ = normalize(eye + to);
    uint many = 2 * uint(ceil(long_ / (1.4 * a)));
    many = clamp(many, 2, 256);
    float step = long_ / float(many), sum = 0.0;
    for (uint i = 0; i <= many; i++)
    {
        float gamma = gamma_at(h.x + float(i) * step, b, eye);
        float3 m = off_skin(f.tilt, gamma, b), level_ = { m.x, 0.0, m.z };
        if (!sees(eye, level_, half_) || !sees(to, level_, half_)) continue;
        float w = (i == 0 || i == many ? 0.5 : float(i % 2 + 1)) * gamma_by_h(eye, gamma, b), c = dot(m, eye);
        sum += w * facet_on(a, dot(m, half_)) * unhid(a, c, dot(m, to)) * arc(b, gamma) * made_up_hair(t, c, a, f.ior);
    }
    return f.lobes.x * 0.25 * dielectric(abs(dot(eye, half_)), f.ior).x * sum * (2.0 / 3.0 * step);
}

// What turns back more than once, from what one turn did.
float3 huang_rest(float back, float3 left)
{
    float t = max(1.0 - back, 1.0e-5);
    return back * back * t * left * left * left / (1.0 - left * (1.0 - t));
}

float3 huang_through(float* t, Fiber f, float3 eye, float3 to, float2 h, inout Dice dice)
{
    if (f.lobes.y <= 0.0 && f.lobes.z <= 0.0) return 0.0;
    float b = f.flat_, a = f.along, long_ = h.y - h.x, inv = 1.0 / f.ior;
    uint many = clamp(2 * uint(ceil(long_ / (1.6 * a))), 2, 256);
    float step = long_ / float(many);
    float3 sum = 0.0, rest = 0.0;
    for (uint i = 0; i <= many; i++)
    {
        // in through the skin. What goes on there points into the hair, and from now on all it meets faces inward
        float gamma = gamma_at(h.x + float(i) * step, b, eye);
        float3 m1 = off_skin(f.tilt, gamma, b), h1 = facet_of(a, eye, m1, dice.two());
        float3 in_;
        float t1 = enters(eye, h1, f.ior, in_), phi = phi_of(in_), gamma2 = 2.0 * to_phi(phi, b) - gamma;
        float i1 = dot(eye, m1), o1 = dot(-in_, m1);
        if (!sees(eye, m1, h1) || !sees(-in_, m1, h1) || !sees(eye, off_skin(0.0, gamma, b), h1) || !sees(-in_, off_skin(0.0, gamma, b), h1)) continue;
        float3 m2 = off_skin(-f.tilt, gamma2, b), flat2 = off_skin(0.0, gamma2, b);
        float i2 = dot(-in_, m2);
        float w = (i == 0 || i == many ? 0.5 : float(i % 2 + 1)) * gamma_by_h(eye, gamma, b) * t1;
        float one = w * made_up_hair(t, i1, a, f.ior) * unhid_then(a, i1, o1) * i1 / o1, again = made_up_hair(t, i2, a, inv);
        float3 left = dies(f.sigma, b == 1.0 ? 2.0 * abs(cos(gamma - phi)) : distance(on_ellipse(gamma, b), on_ellipse(gamma2 + PI, b)), in_);

        // out on the other side
        if (f.lobes.y > 0.0 && dot(to, in_) >= inv - 1.0e-5)
            sum += sound(left * (f.lobes.y * one * again * leaves(a, -in_, to, m2, inv) * arc(b, gamma2)));

        // back from there, and out
        if (f.lobes.z <= 0.0) continue;
        float3 h2 = facet_of(a, -in_, m2, dice.two());
        if (!(dot(-in_, h2) > 0.0)) continue;
        float back = dielectric(dot(-in_, h2), inv).x;
        float3 on = back_of_it(in_, h2), more = w * huang_rest(back, left);
        if (dot(-on, to) < inv - 1.0e-5) { rest += more; continue; }
        if (!sees(-in_, m2, h2) || !sees(-on, m2, h2) || !sees(-in_, flat2, h2) || !sees(-on, flat2, h2)) continue;
        rest += more;
        float phi3 = phi_of(on), gamma3 = gamma - 2.0 * (to_phi(phi, b) - to_phi(phi3, b)) + PI;
        float3 m3 = off_skin(-f.tilt, gamma3, b), h3 = normalize(on + inv * to);
        if (dot(m3, h3) < 0.0 || !sees(on, m3, h3) || !sees(-to, m3, h3) || !sees(on, off_skin(0.0, gamma3, b), h3) || !sees(-to, off_skin(0.0, gamma3, b), h3)) continue;
        float3 left3 = dies(f.sigma, b == 1.0 ? 2.0 * abs(cos(phi3 - gamma2)) : distance(on_ellipse(gamma3, b), on_ellipse(gamma2, b)), on);
        float o2 = dot(m2, -on);
        sum += sound(left * left3 * (f.lobes.z * one * again * back * unhid_then(a, i2, o2) * i2 / o2 * made_up_hair(t, dot(m3, on), a, inv)
            * leaves(a, on, to, m3, inv) * arc(b, gamma3)));
    }
    float all = lengthwise(float2(eye.y, level(eye)), float2(to.y, level(to)), 4.0 * a) / (PI * PI);
    return (sum * inv * inv + rest * all) * (2.0 / 3.0 * step);
}

float3 sound(float3 x) { return all(x >= 0.0 && x < 1.0e30) ? x : 0.0; }

// How much goes in by a facet, and its way from there.
float enters(float3 w, float3 h, float ior, out float3 in_)
{
    float2 d = dielectric(saturate(dot(w, h)), ior);
    in_ = h * (dot(h, w) / ior - d.y) - w / ior;
    return 1.0 - d.x;
}

// How much of what comes along `w` leaves toward `to` by all facets around `m`, which face inward as `w` does.
float leaves(float alpha, float3 w, float3 to, float3 m, float ior)
{
    float3 h = w + ior * to;
    float k = 1.0 / length(h);
    h *= k;
    float up = dot(m, h), c = dot(w, h);
    if (up < 0.0 || c <= 0.0) return 0.0;
    return (1.0 - dielectric(c, ior).x) * facet_on(alpha, up) * unhid(alpha, dot(w, m), dot(-to, m)) * c * dot(-to, h) * k * k;
}

Light huang_gives(float* t, Fiber f, float3 eye_, float3 to_)
{
    Light none = { 0.0, 1.0 };
    float3 eye = in_frame(f, eye_), to = in_frame(f, to_);
    float steep = tan(f.tilt), b = f.flat_, r = f.reach;
    if (steep * to.y < -level(to)) return none;
    float spans = -steep * eye.y / max(level(eye), 1.0e-9);
    if (spans > 1.0) return none;
    spans = acos(max(spans, 0.0));
    float phi = b == 1.0 ? 0.0 : phi_of(eye), part = 2.0;
    float2 h = { h_at(phi + spans, b, eye), h_at(phi - spans, b, eye) };
    if (r > f.pixel)
    {
        // near enough to see where across it the eye looks
        float2 seen = { max(-r, f.h - f.pixel), min(r, f.h + f.pixel) };
        part = (seen.y - seen.x) / r;
        h = { max(h.x, seen.x), min(h.y, seen.y) };
    }
    h = clamp(h / r, -0.999, 0.999);
    if (!(h.y > h.x) || !(part > 0.0)) return none;
    Dice dice = dice_of(to_, eye_ + f.h);
    float3 sum = huang_off(t, f, eye, to, h) + huang_through(t, f, eye, to, h, dice);
    return { f.much * sum / max(level(eye) * part, 1.0e-9), 1.0 };
}

Way huang_goes(float* t, Fiber f, float3 eye_, float2 u, float which)
{
    Way none = { f.n, 0.0, ONLY_WAY, false, 0 };
    float b = f.flat_, a = f.along, inv = 1.0 / f.ior;
    Dice dice = dice_of(float3(u, which), eye_);
    float3 eye = in_frame(f, eye_);
    float h = f.reach > f.pixel ? clamp(f.h / f.reach, -1.0, 1.0) : 2.0 * dice.next() - 1.0;
    float gamma = gamma_at(h, b, eye);
    float3 flat1 = off_skin(0.0, gamma, b), m1 = { flat1.x * cos(f.tilt), sin(f.tilt), flat1.z * cos(f.tilt) };
    float i1 = dot(m1, eye);
    if (i1 <= 0.0 || dot(flat1, eye) <= 0.0) return none;
    float3 h1 = facet_of(a, eye, m1, u), off = back_of_it(eye, h1), in_;
    if (!sees(eye, flat1, h1)) return none;
    float t1 = enters(eye, h1, f.ior, in_), s1 = made_up_hair(t, i1, a, f.ior);
    float3 ways[4] = { off, 0.0, 0.0, 0.0 }, much[4] = { 0.0, 0.0, 0.0, 0.0 };
    if (sees(off, flat1, h1)) much[0] = f.lobes.x * (1.0 - t1) * s1 * unhid_then(a, i1, dot(m1, off));

    float phi = phi_of(in_), gamma2 = 2.0 * to_phi(phi, b) - gamma;
    float3 m2 = off_skin(-f.tilt, gamma2, b), flat2 = off_skin(0.0, gamma2, b), h2 = facet_of(a, -in_, m2, dice.two());
    float i2 = dot(-in_, m2);
    if (i2 > 0.0 && sees(-in_, flat1, h1) && sees(-in_, flat2, h2))
    {
        float3 left = dies(f.sigma, b == 1.0 ? 2.0 * abs(cos(phi - gamma)) : distance(on_ellipse(gamma, b), on_ellipse(gamma2 + PI, b)), in_), out_;
        float t2 = enters(-in_, h2, inv, out_), s2 = made_up_hair(t, i2, a, inv);
        float3 now = left * (t1 * s1 * s2 * unhid_then(a, i1, dot(m1, -in_)));
        ways[1] = out_;
        if (t2 > 0.0 && dot(m2, -out_) > 0.0 && sees(-out_, flat2, h2)) much[1] = now * (f.lobes.y * t2 * unhid_then(a, i2, dot(m2, -out_)));

        float3 on = back_of_it(in_, h2);
        float phi3 = phi_of(on), gamma3 = gamma - 2.0 * (to_phi(phi, b) - to_phi(phi3, b)) + PI;
        float3 m3 = off_skin(-f.tilt, gamma3, b), h3 = facet_of(a, on, m3, dice.two());
        float i3 = dot(m3, on);
        if (i3 > 0.0)
        {
            float t3 = enters(on, h3, inv, out_);
            float3 left3 = dies(f.sigma, b == 1.0 ? 2.0 * abs(cos(phi3 - gamma2)) : distance(on_ellipse(gamma2, b), on_ellipse(gamma3, b)), on);
            now *= left3 * ((1.0 - t2) * made_up_hair(t, i3, a, inv) * unhid_then(a, i2, dot(m2, -on)));
            ways[2] = out_;
            if (t3 > 0.0 && sees(on, off_skin(0.0, gamma3, b), h3) && sees(-out_, off_skin(0.0, gamma3, b), h3))
                much[2] = now * (f.lobes.z * t3 * unhid_then(a, i3, dot(m3, -out_)));

            // what is left comes out to all sides, in a band around the hair
            float z = max(dice.next(), 1.0e-5), k = 1.0 + 4.0 * a * log(z + (1.0 - z) * exp(-0.5 / a));
            float s = clamp(-k * eye.y + other(k) * cos(2.0 * PI * dice.next()) * level(eye), -1.0, 1.0), around = 2.0 * PI * dice.next();
            ways[3] = { sin(around) * other(s), s, cos(around) * other(s) };
            float3 both = sqrt(left * left3);
            float gets = max(0.5 * (t2 + t3), 1.0e-5);
            much[3] = now * (1.0 - t3) * both * gets / (1.0 - both * (1.0 - gets)) * unhid_then(a, i3, dot(m3, -back_of_it(on, h3)));
        }
    }
    float all = 0.0;
    for (uint k = 0; k < 4; k++) { much[k] = sound(much[k]); all += mean(much[k]); }
    if (!(all > 0.0)) return none;
    float left_ = which * all;
    uint part = 0;
    for (uint k = 0; k < 4; k++)
    {
        float one = mean(much[k]);
        if (one <= 0.0) continue;
        part = k;
        if (left_ < one) break;
        left_ -= one;
    }
    // which chance the way has nobody knows. Both who ask it get the same answer, so the light is right
    return { normalize(in_world(f, ways[part])), f.much * much[part] * (all / mean(much[part])), 1.0, false, WAS_GLOSSY };
}

// The two halves of Blender's Hair BSDF. --------------------------------------------------------------------------------------------------

struct Slants { float eye, low, high; };     // of the way to the eye off the plane across the hair, and of all that can be between

Slants slants(Fiber f, float3 eye)
{
    float e = asin(clamp(dot(f.x, eye), -1.0, 1.0));
    return { e, atan((0.5 * (e - 0.5 * PI) - f.tilt) / f.along), atan((0.5 * (e + 0.5 * PI) - f.tilt) / f.along) };
}

float slant_chance(Fiber f, Slants s, float to)
{
    float t = 0.5 * (to + s.eye) - f.tilt;
    return f.along / (2.0 * (t * t + f.along * f.along) * (s.high - s.low) * cos(to));
}

// `phi`: from the eye's side around the hair.
float half_chance(Fiber f, float3 eye, float to, float phi)
{
    if (0.5 * PI - abs(to) < 0.001) return 0.0;
    float one = slant_chance(f, slants(f, eye), to);
    if (f.kind == OFF_HAIR) return phi > 0.5 * PI ? 0.0 : one * cos(0.5 * min(phi / f.around, PI)) * 0.25 / f.around;
    float p = PI - phi;
    return one * f.around / (2.0 * atan(0.5 * PI / f.around) * (p * p + f.around * f.around));
}

// What comes off the skin does so all around: in Cycles the lamps that a surface asks don't, but its light tree leaves those to the ways of chance.
Light half_gives(Fiber f, float3 eye, float3 to)
{
    if (f.kind == THROUGH_HAIR && dot(f.n, to) >= 0.0) return { 0.0, 0.0 };
    float3 a = eye - f.x * dot(f.x, eye), b = to - f.x * dot(f.x, to);
    float c = dot(a, b) / sqrt(max(dot(a, a) * dot(b, b), 1.0e-30));
    float chance = half_chance(f, eye, asin(clamp(dot(f.x, to), -1.0, 1.0)), acos(clamp(c, -1.0, 1.0)));
    return { f.much * chance, chance };
}

Way half_goes(Fiber f, float3 eye, float2 u)
{
    Slants s = slants(f, eye);
    bool off = f.kind == OFF_HAIR;
    float to = 2.0 * (f.along * tan(lerp(s.low, s.high, u.x)) + f.tilt) - s.eye;
    float phi = off ? 2.0 * asin(clamp(1.0 - 2.0 * u.y, -1.0, 1.0)) * f.around : PI + f.around * tan(2.0 * atan(0.5 * PI / f.around) * (u.y - 0.5));
    float3 y = eye - f.x * dot(f.x, eye);
    y = dot(y, y) > 1.0e-12 ? normalize(y) : beside(f.x);
    float3 way = normalize(y * (cos(phi) * cos(to)) + cross(f.x, y) * (sin(phi) * cos(to)) + f.x * sin(to));
    float chance = half_chance(f, eye, to, abs(around_once(phi)));
    if (!(chance > 0.0)) return { way, 0.0, ONLY_WAY, false, 0 };
    return { way, f.much, chance, false, WAS_GLOSSY | (off ? 0 : WAS_THROUGH) };
}

// All of them. ----------------------------------------------------------------------------------------------------------------------------

// What a hair is there, for the rest of this module. `brushed`: which way it goes where no strand says that.
void hair_at(inout Surface o, Material* m, Spot spot, float3 brushed, float3 much)
{
    float3 along = three(m, TANGENT, -1.0e3, 1.0e3);
    along = dot(along, along) > 1.0e-18 ? along : spot.strand.w > 0.0 ? spot.strand.xyz : brushed;
    if (spot.strand.w <= 0.0) along -= spot.up * dot(along, spot.up);
    along = dot(along, along) > 1.0e-18 ? normalize(along) : beside(spot.up);
    o.hair = fiber_of(m, m.hair(), spot, along, spot.strand.w, three(m, NORMAL, -1.0e3, 1.0e3), much);
    // what is inside of a strand sees nothing of it, and a flat hair is as wide as its strand only from one side
    bool beside_ = o.hair.kind == HUANG && abs(o.hair.h) >= o.hair.reach && o.hair.flat_ < 1.0;
    bool free = spot.strand.w > 0.0 && spot.inside || beside_;
    o.open = free ? much : 0.0;
    o.shining = free ? 0.0 : fiber_color(o.hair);
    o.n = spot.up;
    o.rough = share(m, ROUGHNESS);
}

// What goes into a hair comes out behind it: all that happens inside is in its answer. The place where it does, for whoever goes on `to` there.
public Spot behind_hair(Surface m, Spot spot, float3 to, uint drawn)
{
    float slant = dot(spot.up, to);
    if (!THERE_ARE_STRANDS || !m.hair.is_there() || spot.strand.w <= 0.0 || slant >= 0.0 || (drawn & FLAT_ON) != 0) return spot;
    float3 across = to - spot.strand.xyz * dot(spot.strand.xyz, to);
    float share = 2.0 * dot(spot.up, across) / max(dot(across, across), 1.0e-4);
    spot.at -= to * (share * spot.strand.w);
    spot.up = normalize(spot.up - across * share);
    return spot;
}

Light hair_gives(Surface m, Spot spot, float3 to, float3 shares)
{
    Fiber f = m.hair;
    Light g = f.kind == CHIANG ? chiang_gives(f, spot.eye, to) : f.kind == HUANG ? huang_gives(m.tables, f, spot.eye, to) : half_gives(f, spot.eye, to);
    float much = 1.0 - m.parts[OPEN_PART];
    if (much <= 0.0) return { 0.0, 0.0 };
    return { g.light * (f.kind == THROUGH_HAIR ? shares.z : shares.y), g.chance * much };
}

Way hair_goes(Surface m, Spot spot, float2 u, float which)
{
    Fiber f = m.hair;
    Way way = f.kind == CHIANG ? chiang_goes(f, spot.eye, u, which) : f.kind == HUANG ? huang_goes(m.tables, f, spot.eye, u, which) : half_goes(f, spot.eye, u);
    float much = 1.0 - m.parts[OPEN_PART];
    way.share /= much;
    way.chance = way.chance >= ONLY_WAY ? way.chance : way.chance * much;
    return way;
}

// About what it gives back of white light.
float3 fiber_color(Fiber f) { return f.kind > HUANG ? f.much : f.much * exp(-sqrt(f.sigma) * 2.0); }
