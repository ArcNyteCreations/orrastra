// SPDX-License-Identifier: GPL-3.0-or-later
// The shapes of what is rendered, as the card has them (src/placed.rs sends them). Lengths are meters around a point near the camera, but for what
// is inside a form: that has a space and a unit of its own.
module shapes;
import paths;

// The kinds of form. One entry a line. Each has a file of its own that says what its record is and how a ray meets it, and a line in
// forms.slang.
public static const uint RECIPE = 0;
public static const uint TRIANGLES = 1;              // these are not marched, and all in plain.slang
public static const uint LINES = 2;
public static const uint DOTS = 3;
public static const uint BALLS = 4;
public static const uint STRANDS = 5;                // hair and tubes: strands.slang
public static const float DOT = 1.5;                 // so much thicker than a line a dot is

public struct Form
{
    public float3 low; public uint kind;     // the box around it
    public float3 high; public uint hollow;  // 1: nothing is inside of it, as it is a line, a dot or an open sheet of triangles
    public uint64_t data;                    // the record of its kind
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
    public uint object;          // which one it belongs to: see values.slang
    public uint moves;           // where its places lie in `ways` while the shutter is open. 0: it stands still
    public uint throws;          // 1: the bright patterns it makes of the light of chosen lamps are sent out from there: see thrown.slang
};

// A box of our own tree. The nodes of a tree lie one after the other, a box before what is in it, so a walk is one number that only
// grows: a ray that misses a box goes on at `past`, one that meets it at the next node.
public struct Node
{
    public float3 low; public uint past;
    public float3 high; public uint thing;   // NONE: there are boxes in it
};

// Things that the ray hardware has in one tree. All kinds are in it side by side: a thing stands there once, by its number in the page, and
// what stands there is a box that our own code looks into, or triangles of its own. The hardware only names what may be met; how far it is
// and whether it is met comes from our code, which is the same for our own tree, or the two would not agree to the last bit.
public struct Page
{
    public float3 low; public uint first_thing;
    public float3 high; public uint spare;
    public uint64_t tree;                    // 0 without ray hardware
};

public struct Shapes
{
    public Form* forms;
    public Thing* things;
    public Node* nodes;
    public Page* pages;
    public uint pages_many, nodes_many;          // there is always a node, and a page
    public float3 eye;                           // of the picture
    public float wire_wide, wire_grows;          // half of how thick lines are, and how much more with each meter from the eye
    public uint strands;                         // how those are drawn: see strands.slang
    public uint clear_many, spare;
    public float4* ways;                         // see `Placing`
    public Node* clear_nodes;                    // the same boxes, but only of things that are clear and have a rank: see inside.slang
};

public static const float ENDLESS = 1.0e30;

// A ray that is asked what it meets.
public struct Asked
{
    public float3 from, way;
    public float near, far;
    public float wide, grows;    // its width where it starts, and how much wider it is with each meter
    public float time;           // in the shutter, 0 to 1
    public bool any;             // whatever is met will do: a shadow
    public bool asks;            // it may start inside of something, and nobody knows. Few rays do, and to ask costs all of them a lot
    public uint only;            // 1 and the number of an object: nothing else is met. 0: all. Only our own walk knows it
};

public Met nothing(float far) { return { far, 0, NONE, 0, 0 }; }

// The nearer one is met, and of two at the same place the first: then the order they are found in changes nothing.
public bool is_nearer(float far, uint thing, Met than) { return far < than.far || (far == than.far && thing < than.thing); }

// A shadow's way: it ends at the first solid thing that is found. Where there is none, the nearest of those that let light through is met.
// So how far a walk looks doesn't get less with what is met, as it does for other rays.
public float looks_to(Asked a, Met met) { return a.any ? a.far : met.far; }

// Where a walk stands that stopped before its end, in our own tree: see walk.slang. `reached` is how far the march in the box at `at` came: 0 when it has not begun, and below 0 when
// it began inside of the thing and looks for the way out. That is kept and never asked again: a march along a wall can stand on either side of it.
public struct Stand { public uint at; public float reached; };
public static const Stand START = { 0, 0.0 };

// Whether anything here moves while the shutter is open. Programs for pictures where nothing does are made without what asks for it.
#ifdef MOVES
public static const bool THERE_ARE_MOVES = true;
#else
public static const bool THERE_ARE_MOVES = false;
#endif

// The same for strands.
#ifdef HAIR
public static const bool THERE_ARE_STRANDS = true;
#else
public static const bool THERE_ARE_STRANDS = false;
#endif

// Where something is at a moment of the shutter: its rows to the world. `ways` has how many moments it is known at, then the rows of each.
// Beside how many they are stands from when to when it is there at all. They are evenly apart, the first as the shutter opens and the last as it closes. In between it goes straight from one to the next, so that the
// box around it at all of them holds it all the way.
public struct Placing { public float4 rows[3]; };

// Between which two of so many a moment lies: the first, and how far it is from there to the next.
public float2 between(uint many, float time)
{
    float at = saturate(time) * float(many - 1), first = min(floor(at), float(many - 2));
    return { first, at - first };
}

public Placing placing_at(float4* ways, uint first, float time)
{
    float2 when = between(asuint(ways[first].x), time);
    float4* at = ways + first + 1 + 3 * uint(when.x);
    return { { lerp(at[0], at[3], when.y), lerp(at[1], at[4], when.y), lerp(at[2], at[5], when.y) } };
}

// Whether a thing is there at this time: what changes its shape is another thing for each of many moments.
public bool is_there(Shapes* s, uint thing, float time)
{
    if (!THERE_ARE_MOVES) return true;
    uint moves = s.things[thing].moves;
    if (moves == 0) return true;
    float4 way = s.ways[moves];
    return time >= way.y && (time < way.z || way.z >= 1.0);
}

// The turn and stretch back, by rows.
public struct Back { public float3 rows[3]; };

public Back back_from(Placing p)
{
    float3 a = p.rows[0].xyz, b = p.rows[1].xyz, c = p.rows[2].xyz;
    float3 x = cross(b, c), y = cross(c, a), z = cross(a, b);
    float one = 1.0 / dot(a, x);
    return { { float3(x.x, y.x, z.x) * one, float3(x.y, y.y, z.y) * one, float3(x.z, y.z, z.z) * one } };
}

// Where a thing is at a moment of the shutter. Everything that asks for a place goes through here.
public Thing thing_at(Shapes* s, uint thing, float time)
{
    Thing t = s.things[thing];
    if (!THERE_ARE_MOVES || t.moves == 0) return t;
    Placing p = placing_at(s.ways, t.moves, time);
    t.back = back_from(p).rows;
    t.at = { p.rows[0].w, p.rows[1].w, p.rows[2].w };
    return t;
}

public float3 inward(Thing t, float3 v) { return float3(dot(t.back[0], v), dot(t.back[1], v), dot(t.back[2], v)); }
