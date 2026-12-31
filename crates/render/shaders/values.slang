// SPDX-License-Identifier: GPL-3.0-or-later
// Follows the closures of Cycles (kernel/closure: bsdf_microfacet.h, bsdf_util.h, bsdf_sheen.h, bsdf_oren_nayar.h; svm: the Principled
// node, noise.h). SPDX-FileCopyrightText: 2009-2010 Sony Pictures Imageworks Inc., et al.; 2011-2026 Blender Foundation. Licences of those
// files: BSD-3-Clause (bsdf_microfacet.h, bsdf_util.h, noise.h), Apache-2.0.
// The numbers of a material at a place: those somebody typed, and those its instructions work out. The other halves are src/material.rs and
// `worked_out` in src/surface.rs. However wrong a material is, this ends: at most INSTRUCTIONS_MOST instructions of OCTAVES_MOST octaves.
module values;
import cost;

// What a material is on the card.
public struct Material
{
    public float* values;
    public uint2* instructions;
    public uint2* open;          // only those that say how open it is
    public uint values_many, instructions_many, open_many;
    public uint flags;
};

static const uint SLOTS = 256, INSTRUCTIONS_MOST = 256, OCTAVES_MOST = 8;

public static const uint OPEN_PBR = 1;
public static const uint THIN = 2;
public static const uint HIDDEN_BACK = 4;
public static const uint OPEN_SHADOWS = 8;           // light may go straight through: a shadow ray that meets it has to ask
public static const uint HIDDEN_BACK_SHADOWS = 16;

// Where the look's numbers are.
public static const uint BASE_COLOR = 0;
public static const uint BASE_WEIGHT = 3;
public static const uint METALLIC = 4;
public static const uint DIFFUSE_ROUGHNESS = 5;
public static const uint ROUGHNESS = 6;
public static const uint IOR = 7;
public static const uint SPECULAR = 8;
public static const uint SPECULAR_TINT = 9;
public static const uint ANISOTROPIC = 12;
public static const uint ANISOTROPIC_ROTATION = 13;
public static const uint TRANSMISSION = 14;
public static const uint TRANSMISSION_COLOR = 15;
public static const uint SUBSURFACE = 18;
public static const uint SUBSURFACE_COLOR = 19;
public static const uint SUBSURFACE_ANISOTROPY = 22;
public static const uint COAT = 23;
public static const uint COAT_TINT = 24;
public static const uint COAT_ROUGHNESS = 27;
public static const uint COAT_ANISOTROPIC = 28;
public static const uint COAT_IOR = 29;
public static const uint COAT_DARKENING = 30;
public static const uint SHEEN = 31;
public static const uint SHEEN_TINT = 32;
public static const uint SHEEN_ROUGHNESS = 35;
public static const uint THIN_FILM = 36;
public static const uint THIN_FILM_THICKNESS = 37;
public static const uint THIN_FILM_IOR = 38;
public static const uint EMISSION = 39;
public static const uint ALPHA = 42;
public static const uint SLOPE = 43;
public static const uint COAT_SLOPE = 46;
public static const uint LOST = 49;
public static const uint TANGENT = 52;

// What an instruction does.
static const uint COPY = 0;
static const uint ADD = 1;
static const uint MULTIPLY = 2;
static const uint MIX = 3;
static const uint SMOOTH = 4;
static const uint LEAST = 5;
static const uint GREATEST = 6;
static const uint EXP = 7;
static const uint POWER = 8;
static const uint PLACE = 9;
static const uint NOISE = 10;
static const uint RELIEF = 11;

// The place that is asked, along the form's own axes.
public struct Here { public float3 place, up, eye; public float wide; };

static float v[SLOTS + 2];               // an instruction with three answers may begin at the last

// Works out all of the material's numbers there, or only what says how open it is. Then `number` has them.
public void work_out(Material* m, Here here, bool only_open)
{
    uint many = min(only_open ? m.open_many : m.instructions_many, INSTRUCTIONS_MOST);
    if (many == 0) return;
    for (uint k = 0; k < min(m.values_many, SLOTS); k++) v[k] = m.values[k];
    uint2* list = only_open ? m.open : m.instructions;
    worked += many;
    for (uint k = 0; k < many; k++) step_of(list[k], here);
}

// A number that somebody typed or a formula gave: what can't be meant becomes the nearest that can.
public float number(Material* m, uint slot, float low, float high) { return sane(m.instructions_many == 0 ? m.values[slot] : v[slot], low, high); }

// After only what says how open it is.
public float alpha_of(Material* m) { return sane(m.open_many == 0 ? m.values[ALPHA] : v[ALPHA], 0.0, 1.0); }

public float share(Material* m, uint slot) { return number(m, slot, 0.0, 1.0); }

public float3 three(Material* m, uint slot, float low, float high)
{
    return { number(m, slot, low, high), number(m, slot + 1, low, high), number(m, slot + 2, low, high) };
}

// By its bits, since a comparison with a number that is none may be left out by the driver.
public float sane(float x, float low, float high) { return (asuint(x) & 0x7fffffff) > 0x7f800000 ? low : clamp(x, low, high); }

float3 three_at(uint at) { return { v[at], v[at + 1], v[at + 2] }; }

void step_of(uint2 told, Here here)
{
    uint does = told.x & 255, into = (told.x >> 8) & 255;
    uint f0 = (told.x >> 16) & 255, f1 = (told.x >> 24) & 255, f2 = told.y & 255;
    float a = v[f0], b = v[f1], c = v[f2];
    switch (does)
    {
    case COPY: v[into] = a; break;
    case ADD: v[into] = a + b; break;
    case MULTIPLY: v[into] = a * b; break;
    case MIX: v[into] = a + (b - a) * c; break;
    case SMOOTH: { float s = sane((a - b) / (c - b), 0.0, 1.0); v[into] = s * s * (3.0 - 2.0 * s); break; }
    case LEAST: v[into] = min(a, b); break;
    case GREATEST: v[into] = max(a, b); break;
    case EXP: v[into] = exp(min(a, 80.0)); break;
    case POWER: { float x = max(a, 0.0); v[into] = x > 0.0 ? pow(x, b) : (b == 0.0 ? 1.0 : 0.0); break; }
    case PLACE: v[into] = here.place.x; v[into + 1] = here.place.y; v[into + 2] = here.place.z; break;
    case NOISE:
    case RELIEF:
        float3 scale = three_at(f1), at = three_at(f0) * scale + three_at(f2);
        uint octaves = uint(sane(v[(told.y >> 8) & 255], 0.0, float(OCTAVES_MOST)));
        float3 slope, lost;
        float high = octaves_of(at, scale, octaves, v[(told.y >> 16) & 255], here, does == RELIEF, slope, lost);
        if (does == NOISE) { v[into] = high; break; }
        float much = v[(told.y >> 24) & 255];
        for (uint k = 0; k < 3; k++) { v[into + k] += slope[k] * much; v[LOST + k] += lost[k] * much * much; }
        break;
    default: break;
    }
}

public float3 beside(float3 z)
{
    float turn = z.z >= 0.0 ? 1.0 : -1.0, k = -1.0 / (turn + z.z);
    return { 1.0 + turn * z.x * z.x * k, turn * z.x * z.y * k, -turn * z.x };
}

// How much the slope of the noise differs along one axis, squared, where a wave is 1 long.
static const float NOISE_SLOPE = 0.48;

float octaves_of(float3 at, float3 scale, uint many, float rough, Here here, bool fades, out float3 slope, out float3 lost)
{
    // what the eye sees as one is an ellipse on the surface, longer the more aslant it looks
    float slant = max(dot(here.eye, here.up), 0.05);
    float3 along = here.eye - here.up * dot(here.eye, here.up);
    along = slant > 0.99999 ? 0.0 : along * scale / (slant * sqrt(max(dot(along, along), 1.0e-12)));
    float3 across = beside(here.up), other = cross(here.up, across) * scale;
    across *= scale;
    float wide = here.wide * sqrt(dot(along, along) + max(dot(across, across), dot(other, other)));
    float sum = 0.0, much = 1.0, fine = 1.0;
    slope = 0.0;
    lost = 0.0;
    for (uint k = 0; k < min(many, OCTAVES_MOST); k++)
    {
        float s = sane((wide * fine - 0.25) / 0.75, 0.0, 1.0), seen = fades ? 1.0 - s * s * (3.0 - 2.0 * s) : 1.0;
        if (seen > 0.0)
        {
            worked += 4;
            float3 d;
            sum += much * seen * noise(at * fine, d);
            slope += d * scale * (much * fine * seen);
        }
        float3 l = scale * (much * fine);
        lost += NOISE_SLOPE * l * l * (1.0 - seen * seen);
        much *= rough;
        fine *= 2.0;
    }
    return sum;
}

// Perlin's noise as Blender has it, and its slopes.
float noise(float3 p, out float3 slope)
{
    // so far out there is no noise left in the numbers
    p = select(abs(p) < 1.0e6, p, 0.0);
    float3 cell = floor(p), f = p - cell;
    float3 fade = f * f * f * (f * (f * 6.0 - 15.0) + 10.0), steep = 30.0 * f * f * (f * (f - 2.0) + 1.0);
    float sum = 0.0;
    slope = 0.0;
    for (uint corner = 0; corner < 8; corner++)
    {
        int3 on = int3(corner & 1, (corner >> 1) & 1, corner >> 2);
        float3 way = pushes(hash(uint3(int3(cell) + on)));
        float value = dot(way, f - float3(on));
        float3 w = select(on == 1, fade, 1.0 - fade), s = select(on == 1, steep, -steep);
        float all = w.x * w.y * w.z;
        sum += all * value;
        slope += way * all + float3(s.x * w.y * w.z, w.x * s.y * w.z, w.x * w.y * s.z) * value;
    }
    slope *= 0.982;
    return 0.982 * sum;
}

// Which way a corner of the noise pushes.
float3 pushes(uint h)
{
    h &= 15;
    float a = (h & 1) != 0 ? -1.0 : 1.0, b = (h & 2) != 0 ? -1.0 : 1.0;
    float3 u = h < 8 ? float3(a, 0, 0) : float3(0, a, 0);
    return u + (h < 4 ? float3(0, b, 0) : (h == 12 || h == 14) ? float3(b, 0, 0) : float3(0, 0, b));
}

uint less(uint x, uint y, uint r) { return (x ^ y) - ((y << r) | (y >> (32 - r))); }

// Bob Jenkins' last mix, as Blender uses it.
uint hash(uint3 k)
{
    uint start = 0xdeadbeefu + (3 << 2) + 13, a = start + k.x, b = start + k.y, c = start + k.z;
    c = less(c, b, 14); a = less(a, c, 11); b = less(b, a, 25); c = less(c, b, 16);
    a = less(a, c, 4); b = less(b, a, 14); c = less(c, b, 24);
    return c;
}
