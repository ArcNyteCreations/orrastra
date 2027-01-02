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
    public uint64_t uncut;                   // the recipe of what it was before it was cut, or none
};

// Where a form stands. Its number in the page is the one the ray hardware gives. What the card keeps counts from the page: `thing_of` gives it
// as it is in the world.
public struct Thing
{
    public float3 back[3];       // from the world to the form's space, by rows, for what is counted from `at`
    public float3 at;
    public float least;          // the smallest part of a length that is left on the way there
    public uint material;
    public Form* form;
    public uint id;              // what is given out for it
    public uint object;          // which one it belongs to: see values.slang
    public uint moves;           // where its places lie in `ways` while the shutter is open. 0: it stands still
    public uint throws;          // 1: the bright patterns it makes of the light of chosen lamps are sent out from there: see thrown.slang
};

// A box of our own tree, of which every page has one. The nodes of a tree lie one after the other, a box before what is in it, so a walk is one number that only
// grows: a ray that misses a box goes on at `past`, one that meets it at the next node.
public struct Node
{
    public float3 low; public uint past;
    public float3 high; public uint thing;   // NONE: there are boxes in it
};

// Things that the ray hardware has in one tree. All kinds are in it side by side: a thing stands there once, by its number in the page, and
// what stands there is a box that our own code looks into, or triangles of its own. The hardware only names what may be met; how far it is
// and whether it is met comes from our code, which is the same for our own tree, or the two would not agree to the last bit.
//
// The things of a page may have a space of their own, which is `turned` from the world's: then the page stays as it is when all of them move
// together, or when the world is counted from elsewhere.
public struct Page
{
    public float3 low; public uint turned;   // the box around it, in the world
    public float3 high; public uint nodes_many;  // there is always one
    public uint64_t tree;                    // 0 without ray hardware
    public Thing* things;
    public Node* nodes;
    public uint* made_of;                    // the materials that its things name by their place in here. 0: they name them as they are
    public float3 back[3]; public float3 at; // from the world to its space, by rows, for what is counted from `at`
    public float3 rows[3];                   // and from there to the world
    public float least;                      // as of a thing
    public uint id, object;                  // these come on top of what its things say
};

public struct Shapes
{
    public Page* pages;
    public uint pages_many; public uint beside;
    public float3 eye;                           // of the picture
    public float wire_wide, wire_grows;          // half of how thick lines are, and how much more with each meter from the eye
    public uint strands;                         // how those are drawn: see strands.slang
    public uint clear_many, spare;
    public float4* ways;                         // see `Placing`
    public Node* clear_nodes;                    // the same boxes, but only of things that are clear and have a rank: see inside.slang
};

// Whether pages may have a space of their own. Only plain views have such, and the programs for what follows light are made without it.
#ifdef TURNED
public static const bool THERE_ARE_TURNED = true;
#else
public static const bool THERE_ARE_TURNED = false;
#endif

// The number of a thing among all is that of its page, and in so many low bits its own in there. The same with nodes, in a `Stand`.
public static const uint IN_PAGE = 22;
public static const uint IN_PAGE_MOST = (1 << IN_PAGE) - 1;

public uint page_of(uint thing) { return thing >> IN_PAGE; }

// A thing as its page has it.
public Thing* kept(Shapes* s, uint thing) { return s.pages[page_of(thing)].things + (thing & IN_PAGE_MOST); }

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

// Where a walk stands that stopped before its end, in our own trees: see walk.slang. `at` is a page and a node in it. `reached` is how far the march in the box at `at` came: 0 when it has not begun, and below 0 when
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
    uint moves = kept(s, thing).moves;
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

public float3 inward(Thing t, float3 v) { return float3(dot(t.back[0], v), dot(t.back[1], v), dot(t.back[2], v)); }

public uint material_of(Shapes* s, uint thing)
{
    Page* p = s.pages + page_of(thing);
    uint material = p.things[thing & IN_PAGE_MOST].material;
    return !THERE_ARE_TURNED || p.made_of == nullptr ? material : p.made_of[material];
}

public uint id_of(Shapes* s, uint thing) { return (THERE_ARE_TURNED ? s.pages[page_of(thing)].id : 0) + kept(s, thing).id; }
public uint object_of(Shapes* s, uint thing) { return (THERE_ARE_TURNED ? s.pages[page_of(thing)].object : 0) + kept(s, thing).object; }

// A thing of a page where that page stands.
Thing in_place(Page* p, Thing t)
{
    if (!THERE_ARE_TURNED || p.turned == 0) return t;
    for (uint r = 0; r < 3; r++) t.back[r] = p.back[0] * t.back[r].x + p.back[1] * t.back[r].y + p.back[2] * t.back[r].z;
    t.at = p.at + float3(dot(p.rows[0], t.at), dot(p.rows[1], t.at), dot(p.rows[2], t.at));
    t.least *= p.least;
    if (p.made_of != nullptr) t.material = p.made_of[t.material];
    t.id += p.id;
    t.object += p.object;
    return t;
}

public Thing thing_of(Shapes* s, uint thing) { return in_place(s.pages + page_of(thing), *kept(s, thing)); }

// Where a thing is at a moment of the shutter. Everything that asks for a place goes through here. What moves does so in its page.
public Thing thing_at(Shapes* s, uint thing, float time)
{
    Thing t = *kept(s, thing);
    if (THERE_ARE_MOVES && t.moves != 0)
    {
        Placing p = placing_at(s.ways, t.moves, time);
        t.back = back_from(p).rows;
        t.at = { p.rows[0].w, p.rows[1].w, p.rows[2].w };
    }
    return in_place(s.pages + page_of(thing), t);
}

// The same ray in the space of a page: whatever it meets there is as far along it.
public Asked within(Page* p, Asked a)
{
    if (!THERE_ARE_TURNED || p.turned == 0) return a;
    float3 from = a.from - p.at, way = a.way;
    a.from = float3(dot(p.back[0], from), dot(p.back[1], from), dot(p.back[2], from));
    a.way = float3(dot(p.back[0], way), dot(p.back[1], way), dot(p.back[2], way));
    return a;
}

// 1 by each part of a way, also where that is 0.
public float3 over(float3 way) { return 1.0 / select(abs(way) < 1.0e-9, float3(1.0e-9), way); }
