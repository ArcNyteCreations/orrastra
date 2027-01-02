// SPDX-License-Identifier: GPL-3.0-or-later
// Follows the closures of Cycles (kernel/closure: bsdf_microfacet.h, bsdf_util.h, bsdf_sheen.h, bsdf_oren_nayar.h; svm: the Principled
// node, noise.h). SPDX-FileCopyrightText: 2009-2010 Sony Pictures Imageworks Inc., et al.; 2011-2026 Blender Foundation. Licences of those
// files: BSD-3-Clause (bsdf_microfacet.h, bsdf_util.h, noise.h), Apache-2.0.
// The numbers of a material at a place: those somebody typed, and those its formulas work out. The other halves are src/material and
// `worked_out` in src/surface.rs. However wrong a material is, this ends: its words are counted before they come here.
module values;
import cost;
import recipes;
import shapes;
import camera;
import paths;
import formulas;
import records;
import probes;
import textures;

static const uint OCTAVES_MOST = 8;
static const uint WAYS = 16;
static const uint COLUMNS = 128;           // from here on what a model's own points and faces say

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
public static const uint NORMAL = 55;
public static const uint COAT_NORMAL = 58;
public static const uint SUBSURFACE_RADIUS = 61;
public static const uint SUBSURFACE_SCALE = 64;
static const uint LOOK_SLOTS = 81;
// What the formulas of a mixed one give instead: three numbers for each part from 0 on, and these.
public static const uint MIXED_GLOW = 72;
public static const uint MIXED_OPEN = 75;
public static const uint MIXED_BEND = 78;

// Works out all of the material's numbers there, or only what says how open it is. Then `number` has them.
// `SENDS`: with the rays that it sends. A shadow's material sends none.
public void work_out<let SENDS : bool>(Material* m, Here here, bool only_open)
{
    uint many = only_open ? m.open_many : m.words_many;
    if (!THERE_ARE_FORMULAS || many == 0) return;
    for (uint k = 0; k < LOOK_SLOTS; k++) v[k] = m.values[k];
    uint* words = only_open ? m.open : m.words;
    for (uint at = 0; at < many;)
    {
        Step s = step_of(words[at]);
        worked++;
        take(words + at, m.values, s);
        if (s.does == SET) v[s.kind & (REGISTERS - 1)] = x[0];
        else if (s.does == KNOWN) made.x = known(here, s.kind);
        else if (s.does == RELIEF) relief(here);
        else if (s.does == RAYS)
        {
            // which question, how many, and two times yes or no
            uint which = s.kind & 7, much = (s.kind >> 3) & 127;
            bool yes = (s.kind & 1024) != 0, other = (s.kind & 2048) != 0;
            if (SENDS) made = scene_there == nullptr ? unsent(which, other, x) : sent(here, which, much, yes, other, x);
            else made = unsent(which, other, x);
        }
        else work(s, words + at + 1 + (s.gives + s.gets + 1) / 2, m.values, m.pictures);
        put(words + at, s);
        at += words_of(s);
    }
}

// A number that somebody typed or a formula gave: what can't be meant becomes the nearest that can.
public float number(Material* m, uint slot, float low, float high) { return sane(!THERE_ARE_FORMULAS || m.words_many == 0 ? m.values[slot] : v[slot], low, high); }

// After only what says how open it is.
public float alpha_of(Material* m) { return sane(!THERE_ARE_FORMULAS || m.open_many == 0 ? m.values[ALPHA] : v[ALPHA], 0.0, 1.0); }

public float share(Material* m, uint slot) { return number(m, slot, 0.0, 1.0); }

public float3 three(Material* m, uint slot, float low, float high)
{
    return { number(m, slot, low, high), number(m, slot + 1, low, high), number(m, slot + 2, low, high) };
}

// By its bits, since a comparison with a number that is none may be left out by the driver.
public float sane(float x, float low, float high) { return (asuint(x) & 0x7fffffff) > 0x7f800000 ? low : clamp(x, low, high); }

// What a surface knows where a ray meets it: number `which & 3` of the one `which >> 2`, in the order of src/material/known.rs.
float known(Here h, uint which)
{
    Object* o = h.object;
    float4 own = { 0.0, 0.0, 0.0, 1.0 };
    if (which >= COLUMNS) return column(h, (which - COLUMNS) >> 2)[which & 3];
    float3 a;
    switch (which >> 2)
    {
    case 0: own.xyz = own_of(h); a = float3(dot(row_of(h, 0), own), dot(row_of(h, 1), own), dot(row_of(h, 2), own)); break;
    case 1: a = h.faces; break;
    case 2: a = h.back; break;
    case 3: a = h.place; break;
    case 4: a = float3(h.far, h.wide, h.inside ? 1.0 : 0.0); break;
    // camera, shadow, diffuse
    case 5: a = select(bool3(!h.shadow && h.bounce == 0, h.shadow, !h.shadow && (h.history & WAS_DIFFUSE) != 0), 1.0, 0.0); break;
    // glossy, sharp, transmission
    case 6: a = h.shadow ? 0.0 : select((h.history & uint3(WAS_GLOSSY, WAS_SHARP, WAS_THROUGH)) != 0, 1.0, 0.0); break;
    case 7: a = float3(h.bounce + (h.shadow ? 1 : 0), h.history & PASSES, (h.history / DIFFUSE_ONE) & 63); break;
    case 8: a = float3((h.history / GLOSSY_ONE) & 63, (h.history / THROUGH_ONE) & 63, 0.0); break;
    case 9: a = own_of(h); break;
    case 10: a = float3(row_of(h, 0).w, row_of(h, 1).w, row_of(h, 2).w); break;
    case 11: a = o.low; break;
    case 12: a = o.size; break;
    case 13: a = o.color.xyz; break;
    case 14: a = float3(o.color.w, o.index, o.random); break;
    case 15: case 16: case 17: a = back_of(h, (which >> 2) - 15).xyz; break;
    case 18: case 19: case 20: a = row_of(h, (which >> 2) - 18).xyz; break;
    case 26: case 27: case 28:
        a = scene_there == nullptr ? 0.0 : (which >> 2) == 26 ? scene_there.lights.sun : (which >> 2) == 27 ? scene_there.lights.sunlight : float3(any(scene_there.lights.sunlight > 0.0) ? 1.0 : 0.0);
        break;
    case 29: a = under(h); break;
    default: a = by_camera(h, (which >> 2) - 21); break;
    }
    return a[which & 3];
}

// How deep a place lies under its layers, in meters: see `UNDER` in src/material/formulas.rs. It takes all the code of shapes once more, so
// only programs that have all else know it.
float under(Here h)
{
#if defined(PIECES) && defined(PROBES)
    if (scene_there == nullptr || h.shadow) return 0.0;
    Thing t = thing_at(&scene_there->shapes, h.thing, h.time);
    if (t.form.kind != RECIPE || t.form.uncut == 0) return 0.0;
    float3 longs = { length(t.back[0]), length(t.back[1]), length(t.back[2]) };
    return depth_under(t.form, h.place * longs) / t.least;
#else
    return 0.0;
#endif
}

// What the corners say of column `which`, mixed. From `WAYS` on they are ways along the surface, which turn with the thing.
float3 column(Here h, uint which)
{
    uint i = which % WAYS;
    float3 sum = 0.0;
    if (i >= h.columns_many) return sum;
    for (uint k = 0; k < 3; k++)
    {
        // a corner of a line or a dot that isn't there counts nothing, so it must not be read either
        if (h.part[k] == 0.0) continue;
        float* at = h.columns + 3 * (k * h.columns_many + i);
        sum += h.part[k] * float3(at[0], at[1], at[2]);
    }
    if (which < WAYS || scene_there == nullptr) return sum;
    Thing t = thing_at(&scene_there->shapes, h.thing, h.time);
    float3 x = cross(t.back[1], t.back[2]), y = cross(t.back[2], t.back[0]), z = cross(t.back[0], t.back[1]);
    return (x * sum.x + y * sum.y + z * sum.z) / dot(t.back[0], x);
}

// The rows of its object to the world, and back from there, at the moment of the ray.
float4 row_of(Here h, uint i)
{
    if (!THERE_ARE_MOVES || h.object.moves == 0) return h.object.rows[i];
    float4 row = placing_at(scene_there.shapes.ways, h.object.moves, h.time).rows[i];
    // those of an object count from the middle as its things' do, and what is told of it from the world's
    return { row.xyz, row.w + h.object.middle[i] };
}
float4 back_of(Here h, uint i)
{
    if (!THERE_ARE_MOVES || h.object.moves == 0) return h.object.back[i];
    Placing p = placing_at(scene_there.shapes.ways, h.object.moves, h.time);
    float3 row = back_from(p).rows[i];
    return { row, -dot(row, float3(p.rows[0].w, p.rows[1].w, p.rows[2].w)) };
}

float3 own_of(Here h)
{
    float4 at = float4(h.at, 1.0);
    return { dot(back_of(h, 0), at), dot(back_of(h, 1), at), dot(back_of(h, 2), at) };
}

float3 by_camera(Here h, uint which)
{
    if (seen_by == nullptr) return 0.0;
    OneView c = seen_at(h.time);
    switch (which)
    {
    case 0: return c.right;
    case 1: return c.up;
    case 2: return -c.back;
    case 3: { float3 to = h.at - c.at; return { dot(to, c.right), dot(to, c.up), -dot(to, c.back) }; }
    default: { float2 p = (on_picture(all_of(c), h.at).xy + float2(c.begin)) / float2(c.whole); return { p.x, 1.0 - p.y, 0.0 }; }
    }
}

public float3 beside(float3 z)
{
    float turn = z.z >= 0.0 ? 1.0 : -1.0, k = -1.0 / (turn + z.z);
    return { 1.0 + turn * z.x * z.x * k, turn * z.x * z.y * k, -turn * z.x };
}

// How much the slope of the noise differs along one axis, squared, where a wave is 1 long.
static const float NOISE_SLOPE = 0.48;

// Gives the surface a relief of noise. What of it is too fine to see is added to what is lost, which the look makes roughness of.
void relief(Here here)
{
    float3 scale = { x[3], x[4], x[5] }, at = float3(x[0], x[1], x[2]) * scale + float3(x[6], x[7], x[8]);
    uint many = uint(sane(x[9], 0.0, float(OCTAVES_MOST)));
    // what the eye sees as one is an ellipse on the surface, longer the more aslant it looks
    float slant = max(dot(here.eye, here.up), 0.05);
    float3 along = here.eye - here.up * dot(here.eye, here.up);
    along = slant > 0.99999 ? 0.0 : along * scale / (slant * sqrt(max(dot(along, along), 1.0e-12)));
    float3 across = beside(here.up), other = cross(here.up, across) * scale;
    across *= scale;
    float wide = here.wide * sqrt(dot(along, along) + max(dot(across, across), dot(other, other)));
    float much = x[11], fine = 1.0;
    for (uint k = 0; k < many; k++)
    {
        float s = sane((wide * fine - 0.25) / 0.75, 0.0, 1.0), seen = 1.0 - s * s * (3.0 - 2.0 * s);
        float3 d = 0.0;
        if (seen > 0.0)
        {
            worked += 4;
            d = steepness(at * fine) * scale * (much * fine * seen);
        }
        float3 l = scale * (much * fine);
        l *= NOISE_SLOPE * l * (1.0 - seen * seen);
        for (uint i = 0; i < 3; i++) { v[SLOPE + i] += d[i]; v[LOST + i] += l[i]; }
        much *= x[10];
        fine *= 2.0;
    }
}

// The slopes of Perlin's noise as Blender has it.
float3 steepness(float3 p)
{
    // so far out there is no noise left in the numbers
    p = select(abs(p) < 1.0e6, p, 0.0);
    float3 cell = floor(p), f = p - cell;
    float3 fade = f * f * f * (f * (f * 6.0 - 15.0) + 10.0), steep = 30.0 * f * f * (f * (f - 2.0) + 1.0), slope = 0.0;
    for (uint corner = 0; corner < 8; corner++)
    {
        int3 on = int3(corner & 1, (corner >> 1) & 1, corner >> 2);
        float3 way = pushes(jenkins(uint4(uint3(int3(cell) + on), 0), 3));
        float value = dot(way, f - float3(on));
        float3 w = select(on == 1, fade, 1.0 - fade), s = select(on == 1, steep, -steep);
        slope += way * (w.x * w.y * w.z) + float3(s.x * w.y * w.z, w.x * s.y * w.z, w.x * w.y * s.z) * value;
    }
    return 0.982 * slope;
}

// Which way a corner of the noise pushes.
float3 pushes(uint h)
{
    h &= 15;
    float a = (h & 1) != 0 ? -1.0 : 1.0, b = (h & 2) != 0 ? -1.0 : 1.0;
    float3 u = h < 8 ? float3(a, 0, 0) : float3(0, a, 0);
    return u + (h < 4 ? float3(0, b, 0) : (h == 12 || h == 14) ? float3(b, 0, 0) : float3(0, 0, b));
}
