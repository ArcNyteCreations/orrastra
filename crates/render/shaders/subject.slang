// SPDX-License-Identifier: GPL-3.0-or-later
// What is rendered, as the card has it (src/subject.rs is the other half). Lengths are meters around a point near the camera, but for what
// is inside a form: that has a space and a unit of its own.
module subject;
import field;
import paths;

// The kinds of form. One entry a line. How a ray meets each is in forms.slang.
public static const uint RECIPE = 0;
public static const uint CONE = 1;
public static const uint TORUS = 2;

public struct Form
{
    public Field field;                      // or, for a cone or a torus, only its one step: see Round
    public float3 low; public uint kind;     // the box around it
    public float3 high; public uint spare;
};

// Where a form stands. Its number in the page is the one the ray hardware gives.
public struct Thing
{
    public float3 back[3];       // from the world to the form's space, by rows, for what is counted from `at`
    public float3 at;
    public float least;          // the smallest part of a length that is left on the way there
    public uint form;
    public uint material;
    public uint id;              // what is given out for it
};

// A box of our own tree. The nodes of a tree lie one after the other, a box before what is in it, so a walk is one number that only
// grows: a ray that misses a box goes on at `past`, one that meets it at the next node.
public struct Node
{
    public float3 low; public uint past;
    public float3 high; public uint thing;   // NONE: there are boxes in it
};

// Things that the ray hardware has in one tree.
public struct Page
{
    public float3 low; public uint first_thing;
    public float3 high; public uint spare;
    public uint64_t tree;                    // 0 without ray hardware
};

// What a material is on the card.
public struct Material
{
    public float* values;
    public uint2* instructions;
    public uint2* open;          // only those that say how open it is
    public float* tables;
    public uint values_many, instructions_many, open_many;
    public uint flags;
};

public struct Subject
{
    public Form* forms;
    public Thing* things;
    public Node* nodes;
    public Page* pages;
    public Material* materials;
    public uint pages_many, nodes_many;          // there is always a node, and a page
    public float3 sun; public float sun_wide;       // the way to it; the cosine of half the angle it is wide
    public float3 sunlight;                         // what falls on a surface that faces it; 0: no sun
    public uint spare;
    public float3 sky; public uint spare2;          // the same from everywhere
};

// A ray that is asked what it meets.
public struct Asked
{
    public float3 from, way;
    public float near, far;
    public float wide, grows;    // its width where it starts, and how much wider it is with each meter
    public float time;           // in the shutter, 0 to 1
    public bool any;             // whatever is met will do: a shadow
};

// What it met. `far` is as far as it was asked when it met nothing.
public struct Met { public float far; public uint page, thing, box, step; };

public Met nothing(float far) { return { far, 0, NONE, 0, 0 }; }

// Where a walk stands that stopped before its end, in our own tree: see walk.slang. `reached` is how far the march in the box at `at` came, below 0 when it has not begun.
public struct Stand { public uint at; public float reached; };
public static const Stand START = { 0, -1.0 };

// Where a thing is at a moment of the shutter. Everything that asks for a place goes through here.
public Thing thing_at(Subject* s, uint thing, float time) { return s.things[thing]; }

public float3 inward(Thing t, float3 v) { return float3(dot(t.back[0], v), dot(t.back[1], v), dot(t.back[2], v)); }
