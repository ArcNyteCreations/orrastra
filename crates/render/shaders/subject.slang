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
public static const uint TRIANGLES = 3;              // these three are in plain.slang
public static const uint LINES = 4;
public static const uint DOTS = 5;

public struct Form
{
    public Field field;                      // for a cone or a torus, only its one step: see Round. For triangles, lines and dots: see Plain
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

public struct Material { public float3 color; public uint spare; };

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
    public float3 sky;                              // the same from everywhere
    public float wire_wide;                         // half of how thick lines are, and how much more with each meter from the eye
    public float3 eye; public float wire_grows;
};

public static const float DOT = 1.5;            // so much thicker than a line a dot is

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
