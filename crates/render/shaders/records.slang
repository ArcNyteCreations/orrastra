// SPDX-License-Identifier: GPL-3.0-or-later
// What the card knows of the materials of all things (src/placed.rs sends it). What is done with it is in material.slang and values.slang.
module records;
import paths;
import shapes;
import formulas;

public static const float PI = 3.14159265;

// The chance of a way that is the only one, as in a mirror or through clear glass, or toward a lamp without size. `gives` answers nothing
// for a way that only `goes_on` can find: no lamp that is asked shines along it, and what the path meets there counts whole.
public static const float ONLY_WAY = 1.0e30;

// Two ways to find the same light, one that took it with this chance and another that would have with that: the part that is counted here.
public float weigh(float chance, float other) { return chance >= ONLY_WAY ? 1.0 : chance / max(chance + other, 1.0e-30); }

// What a material is on the card.
public struct Material
{
    public float* values;        // the look's numbers, then the constants and tables of its formulas
    public uint* words;          // the formulas: see formulas.slang
    public uint* open;           // only those that say how open it is
    public Picture* pictures;
    public uint words_many, open_many;
    public uint flags;           // in the top half how many parts it has
    public uint first;           // of its parts, which come after all the materials

    public uint group;           // which others count as one with it, for drawn lines
    public uint rank;            // among the clear ones: see inside.slang. 0: it has no inside that light gets into

    public uint parts() { return flags >> 16; }
};

// What the nodes of a material may ask of the object that a thing belongs to.
public struct Object
{
    public float4 back[3];       // from the world, counted from the subject's middle, to the object's own space
    public float4 rows[3];       // and from there to the world itself
    public float3 low; public float index;       // the corner of its box, in its own space
    public float3 size; public float random;
    public float4 color;
    public uint moves;           // as of a thing
    public float3 middle;        // of the subject: `rows` bring it to the world itself, and `back` starts here
};

// Whether materials here have formulas at all. Programs for pictures without any are made without what works them out, which is most of
// their length: src/programs.rs. And whether any sends rays of its own (probes.slang): that brings our whole walk into the program.
#ifdef FORMULAS
public static const bool THERE_ARE_FORMULAS = true;
#else
public static const bool THERE_ARE_FORMULAS = false;
#endif
#ifdef PROBES
public static const bool THERE_ARE_PROBES = true;
#else
public static const bool THERE_ARE_PROBES = false;
#endif

// Whether any is clear and has an inside, so that it matters what a path is in.
#ifdef GLASS
public static const bool THERE_IS_GLASS = true;
#else
public static const bool THERE_IS_GLASS = false;
#endif

// Whether light is also kept apart by what its first surface did with it, for the passes of a compositor. In programs of their own: src/programs.rs.
#ifdef KINDS
public static const bool THERE_ARE_KINDS = true;
#else
public static const bool THERE_ARE_KINDS = false;
#endif

public static const uint OPEN_PBR = 1;
public static const uint THIN = 2;
public static const uint HIDDEN_BACK = 4;
public static const uint OPEN_SHADOWS = 8;           // light may go straight through: a shadow ray that meets it has to ask
public static const uint HIDDEN_BACK_SHADOWS = 16;
public static const uint MIXED = 32;                 // not a look itself: its formulas say how much there is of each part
public static const uint TOON = 64;                  // scattered light comes in steps, as in a drawing
public static const uint TOON_SHINE = 128;           // the same around the way a mirror would send it
public static const uint STRAIGHT_SHADOWS = 4096;    // clear, and light goes straight through to what is behind
public static const uint DEEP_COLOR = 2048;          // clear, and its color comes with the way through it: none of it is in the surface
public static const uint NO_REFLECTION = 256;        // clear, and all light goes through
public static const uint BUMPS_AS_THEY_ARE = 1024;   // no softer edge between light and shade on them

// What a path knows of a clear material that it is inside of, or comes out into.
public struct Clear
{
    public uint material;
    public float ior;
    public float3 tint;          // of light that goes in or out
    public uint by_list;         // 1: a place can't be asked whether it is inside, as it is on triangles or balls
    public float3 lost;          // of the light in it, with each meter
    public float leans;          // what is scattered goes on ahead at 1, to all sides at 0 and back at -1
    public float3 scattered;     // with each meter
    public uint shadow;          // what light of lamps does that comes to others through it: see below
    public float much;           // how much of its surface is clear
    public float splits;         // light into its colors: see rainbow.slang

    // What is left of light after so many meters.
    public float3 left(float far) { return exp(-(lost + scattered) * far); }
    public bool scatters() { return any(scattered > 0.0); }
};

// For `Clear::shadow`. Only CAUSTIC light is found by a path that runs into a lamp behind the glass. STRAIGHT light goes through by a shadow
// ray, and DARK is none.
public static const uint CAUSTIC = 0, STRAIGHT = 1, DARK = 2;

// What all materials share.
public struct Materials
{
    public Material* all;
    public float* tables;        // src/tables.rs
    public Object* objects;
    public Clear* clear;         // by rank. The first is air
    public uint64_t straight;    // not 0: light of lamps goes STRAIGHT through some of them
};

// Whether nothing gets through it, not even a shadow ray.
public bool is_solid(Materials* all, uint material) { return (all.all[material].flags & (OPEN_SHADOWS | HIDDEN_BACK_SHADOWS | STRAIGHT_SHADOWS)) == 0; }

// The one place that knows whose material a hit has.
public uint material_of(Shapes* s, Met met) { return material_of(s, met.thing); }
