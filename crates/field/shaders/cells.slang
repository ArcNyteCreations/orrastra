// SPDX-License-Identifier: GPL-3.0-or-later
// Finds out which steps of a recipe matter in each of its cells. A cell goes through the list of the one it was cut out of, and of every
// value it works out the least and the most that it can be anywhere in the cell. What can't change where the surface is, is left out. A
// cell with more than a few steps left is cut up again, so a shape of 10,000 steps costs no more where only three of them are.
module cells;
import recipe;

// What a cell says holds a little outside it too, up to this share of its side, and so far whatever its size: for the slope's four values.
static const float SPILL = 0.1, SPILLS = 0.05;
static const uint FEW = 4;                  // a cell with no more steps is not cut up
static const uint LEVELS = 3;

// 64 cells beside each other that wait to be worked out from one list. Cells are kept in the order the blocks wait in.
public struct Block
{
    public Recipe* recipe;
    public uint level;
    public uint first, many;                // the list
    public float3 low; public float size;   // its corner, and the side of one cell
    public float3 middle; public float around; // what the list holds in: a ball
    public uint notes;                      // where its cells can write
    public uint cost;                       // of the recipe's hardest step
    public uint2 wants;                     // which of its cells want to be cut up, a bit each
    public uint gets, next;                 // so many of them are, the first ones, into blocks from here on
    public uint needs, lists;               // so many numbers its cells' own lists have, 0 when there is no room; and from where on they go
    public uint spare;
};

// Everything that waits, one after the other. There is room for all that `share` lets in.
public struct Waiting
{
    public Block* blocks;
    public uint* notes;                     // room to write lists while they are made
    public uint notes_most;
    public uint lists;                      // so many numbers in lists are taken
    public uint made, taken;                // so many blocks were put in, so many taken out
    public uint from, many;                 // those that this work does
    public uint groups[3];
    public uint spare;
};

// What one work may cost at most, in steps times what each costs.
public static const uint WORK_BLOCKS = 4096;

// Takes the next blocks, as many as one work may do.
public void take(Waiting* w, uint work)
{
    uint made = w.made, from = w.taken, many = 0, notes = 0;
    uint64_t cost = 0;
    while (many < WORK_BLOCKS && from + many < made)
    {
        Block* b = w.blocks + from + many;
        uint room = 64 * b.many;
        uint64_t more = uint64_t(room) * b.cost;
        // one that is too much alone is done alone
        if (many > 0 && (cost + more > work || notes + room > w.notes_most)) break;
        b.notes = notes;
        cost += more;
        notes += room;
        many++;
    }
    w.from = many > 0 ? from : 0;           // always a block that is there: see `share`
    w.many = many;
    w.taken = from + many;
    w.groups = { many, 1, 1 };
}

// The least and the most of a value in a ball, what it is in the middle, and where its part of the list begins.
struct Range { float low, high; Value mid; uint begin; };

struct Bounds { float low, high; };

Bounds minus(Bounds a) { return { -a.high, -a.low }; }

struct Decided { bool first, second; Bounds bounds; };

// Which of two values matter, and between what the joined one lies. Beyond `deep` from 0 no value has to be right, only on that side.
Decided decide(Step* s, uint how, Bounds a, Bounds b)
{
    uint seam = seam_of(s);
    float r = s.seam, m = s.deep;
    if (how == BETWEEN)
        return { true, true, { (1.0 - s.a) * a.low + s.a * b.low - s.b, (1.0 - s.a) * a.high + s.a * b.high - s.b } };
    float wide = 0.5 * max(a.high - a.low, b.high - b.low), x = 0.5 * (a.low + a.high), y = 0.5 * (b.low + b.high);
    if (how == NEAREST)
    {
        // how far each is from 0 at least and at most, on either side of it
        float v = abs(y) < abs(x) ? y : x;
        float2 least = max(float2(a.low, b.low), -float2(a.high, b.high)), most = max(float2(a.high, b.high), -float2(a.low, b.low));
        if (least.x > most.y) return { false, true, b };
        if (least.y > most.x) return { true, false, a };
        float far = min(most.x, most.y);
        return { true, true, { max(v - wide, -far), min(v + wide, far) } };
    }
    if (marks(seam))
    {
        float deep = 2.0 * (m + r), off = max(max(b.low, -b.high), 0.0);
        bool idle = seam == TONGUE ? a.high <= -m || off >= r + min(a.high, deep) : a.low >= m || off >= r - max(a.low, -deep);
        if (seam >= SUNK) idle = a.low >= m || b.low >= -max(a.low, -deep);
        if (idle) return { true, false, a };
        float v = marked(seam, r, x, y);
        if (seam == SUNK_ROUND) wide *= 1.41422;
        return { true, true, { v - wide, v + wide } };
    }
    bool flips = how != UNION;
    if (flips) { a = minus(a); x = -x; }
    if (how == INTERSECT) { b = minus(b); y = -y; }
    // below this the lower of the two decides alone, as the other is above that
    float deep = seam == SHARP ? m : seam == ROUND ? max(m, r) : seam == CHAMFER ? max(m, 1.7072 * r) : m + r;
    float2 low = float2(a.low, b.low), high = min(float2(a.high, b.high), deep), over = high;
    if (seam == ROUND) over = max(high, r);
    else if (seam == CHAMFER) over = max(high, r + 0.41422 * high);
    else if (seam != SHARP) over = high + r;
    Decided d;
    d.second = !(a.high <= -m || low.y >= over.x);
    d.first = !d.second || !(b.high <= -m || low.x >= over.y);
    if (!d.second) d.bounds = a;
    else if (!d.first) d.bounds = b;
    else if (seam == COLUMNS || seam == PIPE)
    {
        float v = seamed(seam, r, s.bits >> 24, x, y, flips);
        wide *= seam == PIPE ? 1.41422 : 1.0;
        d.bounds = { v - wide, v + wide };
    }
    else d.bounds = { seamed(seam, r, s.bits >> 24, a.low, b.low, flips), seamed(seam, r, s.bits >> 24, a.high, b.high, flips) };
    if (flips) d.bounds = minus(d.bounds);
    return d;
}

// What a value that was worked out in folded space is between, outside of it.
Bounds bounds_out(Recipe* r, Step* fold, float3 l, float d, Bounds a)
{
    float2 st = stretch(r, fold, l, off_fold(r, fold, l), d);
    a.low /= a.low > 0.0 ? st.y : st.x;
    a.high /= a.high > 0.0 ? st.x : st.y;
    float far = around_all(r, fold, l);
    if (far > d) a.low = max(a.low, far - d);
    if (far > -d) a.high = max(a.high, far + d);
    return a;
}

struct Kept { Range all_; uint many; };

// The sheets of a smooth surface follow each other in a list, often a hundred steps of them. How far each is from a ball around `p` is told by
// where it lies, a hundred times quicker than by the nearest place on it. That is looked for only on those that can be nearest to `p`, and on
// those that are large beside the ball. Goes on from step `k` of the list to the last sheet, and writes to `notes` which of them matter.
Range smooth(Recipe* r, uint first, uint many, float3 p, float d, uint* notes, inout uint k, inout uint n)
{
    uint from = k, best = k, begin = n;
    // of a solid the nearest decides, on either side of it; of a thin surface the least
    bool thin = r.steps[r.lists[first + from] & NUMBER].d > 0.0;
    float far = 1.0e30;
    for (; k < many; k++)
    {
        uint word = r.lists[first + k];
        Step* s = r.steps + (word & NUMBER);
        if (kind_of(s) != SHEETS) break;
        if (k > from && (word >> 30 != AS_WRITTEN || how_of(s) != (thin ? UNION : NEAREST) || seam_of(s) != SHARP)) break;
        float most = length(own(s, p)) + s.f;
        if (most < far) { far = most; best = k; }
    }
    float v = solid<true>(r, r.steps + (r.lists[first + best] & NUMBER), p);
    for (uint i = from; i < k; i++)
    {
        Step* s = r.steps + (r.lists[first + i] & NUMBER);
        if (i == best || length(own(s, p)) - s.f > (thin ? v : abs(v))) continue;
        float w = solid<true>(r, s, p);
        if (thin ? w < v : abs(w) < abs(v)) v = w;
    }
    far = (thin ? v : abs(v)) + 2.0 * d;
    uint first_ = n;
    for (uint i = from; i < k; i++)
    {
        uint at = r.lists[first + i] & NUMBER;
        Step* s = r.steps + at;
        if (length(own(s, p)) - s.f > far) continue;
        if (s.f > 2.0 * d)
        {
            float w = solid<true>(r, s, p);
            if ((thin ? w : abs(w)) > far) continue;
        }
        if (i == best) first_ = n;
        notes[n++] = at;
    }
    // their order is free, but for the one that is written to begin: a ray then looks at the nearest early, and passes most of the others
    uint early = begin + (how_of(r.steps + notes[begin]) == BEGINS ? 1 : 0);
    if (n - begin < k - from && early < first_)
    {
        uint word = notes[first_];
        notes[first_] = notes[early];
        notes[early] = word;
    }
    notes[begin] |= ALONE << 30;
    k--;
    Value one = plain(v, 1.0);
    return { one.v - d * one.grows, one.v + d * one.grows, one, begin };
}

// Goes through a list for a ball around `p`, and writes to `notes` what is left of it.
Kept keep(Recipe* r, uint first, uint many, float3 p, float d, uint* notes)
{
    Range now = {}, aside[ASIDE] = {};
    float3 places[FOLDS] = {};
    float wides[FOLDS] = {};
    uint folds[FOLDS] = {}, begins[FOLDS] = {};
    uint up = 0, deep = 0, n = 0;
    for (uint k = 0; k < many; k++)
    {
        uint word = r.lists[first + k], i = word & NUMBER, as_ = word >> 30;
        if (as_ == TURN)
        {
            now.mid = opposite(now.mid);
            float low = now.low;
            now.low = -now.high;
            now.high = -low;
            notes[n++] = word;
            continue;
        }
        Step* s = r.steps + i;
        uint kind = kind_of(s), how = as_ == AS_WRITTEN ? how_of(s) : BEGINS;
        if (THERE_ARE_PIECES && kind == SHEETS && how == BEGINS && as_ != OPPOSITE)
        {
            aside[up++] = now;
            now = smooth(r, first, many, p, d, notes, k, n);
            continue;
        }
        if (kind <= JOIN)
        {
            Range other;
            if (kind == JOIN) other = aside[--up];
            else if (is_past(s, how, p, d, how == UNION ? now.high : max(now.high, -now.low))) continue;
            else
            {
                Value one = of_solid(r, s, p);
                float wide = d * steep_near(r, s, p, d);
                if (as_ == OPPOSITE) one = opposite(one);
                other = { one.v - wide, one.v + wide, one, n };
            }
            if (how == BEGINS)
            {
                aside[up++] = now;
                now = other;
                notes[n++] = word;
                continue;
            }
            // a is what the other is joined to; of the list the part of the one put aside comes first
            bool hand_first = kind != JOIN || (s.bits & SWAPPED) != 0, takes;
            Range a = other, b = now;
            if (hand_first) { a = now; b = other; }
            Decided j = decide(s, how, { a.low, a.high }, { b.low, b.high });
            Value mid = joined(s, how, a.mid, b.mid, takes);
            uint begin = kind == JOIN ? other.begin : now.begin;
            bool turns = how == SUBTRACT && !j.first;
            if (kind != JOIN)
            {
                if (j.first && j.second) notes[n++] = word;
                else if (!j.first)
                {
                    n = begin;
                    notes[n++] = i | ((turns ? OPPOSITE : ALONE) << 30);
                }
            }
            else
            {
                if (j.first && j.second) notes[n++] = word;
                else if (j.first == hand_first)
                {
                    // what is in hand stays, and moves to where the other began
                    uint from = now.begin, long_ = n - from;
                    for (uint c = 0; c < long_; c++) notes[begin + c] = notes[from + c];
                    n = begin + long_;
                }
                else n = now.begin;
                if (turns) notes[n++] = TURN << 30;
            }
            now = { j.bounds.low, j.bounds.high, mid, begin };
        }
        else if (kind == BACK)
        {
            uint f = --deep;
            Step* fold = r.steps + folds[f];
            float3 l = own(fold, places[f]);
            Bounds b = bounds_out(r, fold, l, wides[f], { now.low, now.high });
            now = { b.low, b.high, out_of(r, fold, l, p, now.mid), begins[f] };
            p = places[f];
            d = wides[f];
            notes[n++] = word;
        }
        else if (kind >= MIRROR)
        {
            places[deep] = p;
            wides[deep] = d;
            folds[deep] = i;
            begins[deep] = n;
            deep++;
            float3 l = own(s, p);
            p = unfolded(r, s, l);
            d = ball(r, s, l, p, d);
            notes[n++] = word;
        }
        else
        {
            if (THERE_ARE_PIECES && kind == TILES)
            {
                if (as_ != AS_WRITTEN)
                {
                    aside[up++] = now;
                    now = { FAR, FAR, plain(FAR, 1.0), n };
                }
                Around t = tiles_around(r, s, p, d);
                if (uint(s.d) == LAID)
                {
                    now.mid = changed(r, s, p, now.mid);
                    if (!t.any_) continue;
                    if (!t.gap)
                    {
                        // all that is below it is as if it weren't there
                        n = now.begin;
                        notes[n++] = i | ALONE << 30;
                        now.low = t.low;
                        now.high = t.high;
                        continue;
                    }
                    now.low = min(now.low, t.low);
                    now.high = t.high > HOLE ? now.high : max(now.high, t.high);
                    notes[n++] = word;
                    continue;
                }
                now.mid = changed(r, s, p, now.mid);
                if (!t.any_) continue;
                float2 left = 1.0 - t.weights, ends = float2(now.low, now.high);
                if (uint(s.d) == BLEND) ends = float2(min(left.x * ends.x, left.y * ends.x), max(left.x * ends.y, left.y * ends.y));
                float low = within(uint(s.d), ends.x, t.low), high = within(uint(s.d), ends.y, t.high);
                now.low = t.gap ? min(now.low, low) : low;
                now.high = t.gap ? max(now.high, high) : high;
                notes[n++] = word;
                continue;
            }
            if (kind == SHELL)
            {
                float a = abs(now.low), b = abs(now.high);
                bool on = now.low <= 0.0 && now.high >= 0.0;
                now.low = (on ? 0.0 : min(a, b)) - s.a;
                now.high = max(a, b) - s.a;
            }
            else if (kind == OFFSET) { now.low -= s.a; now.high -= s.a; }
            else
            {
                float steep_;
                float2 ends;
                float h = lifted(r, s, own(s, p), steep_, ends), slow = slowed(s);
                now.low = (now.low - min(h + steep_ * d, ends.y)) / slow;
                now.high = (now.high - max(h - steep_ * d, ends.x)) / slow;
            }
            now.mid = changed(r, s, p, now.mid);
            notes[n++] = word;
        }
    }
    return { now, n };
}

float3 middle_of(Block b, uint cell) { return b.low + b.size * (float3(cell % 4, cell / 4 % 4, cell / 16) + 0.5); }

// The ball around a cell's middle that what it says holds in.
float reach_of(Block b) { return (0.8660255 + SPILL) * b.size + SPILLS; }

// Works out one of the 64 cells of a block, and says what room it needs. Until `settle` a cell with a surface in it holds whether its list
// is another than the block's, and how long it is.
public void refine(Waiting* waiting, uint job, uint cell)
{
    if (job >= waiting.many) return;
    Block* there = waiting.blocks + waiting.from + job;
    Block b = *there;
    Recipe* r = b.recipe;
    Cell* into = r.cells + 64 * (waiting.from + job) + cell;
    float3 middle = middle_of(b, cell);
    uint* notes = waiting.notes + b.notes + cell * b.many;
    Kept k = keep(r, b.first, b.many, middle, reach_of(b), notes);
    if (k.all_.low > 0.0 || k.all_.high < -r.deep)
    {
        // the list holds only in a ball, and so does what it says of how far nothing is
        float clear = min(abs(k.all_.mid.clear), b.around - length(middle - b.middle));
        *into = { 0, 0, k.all_.high < 0.0 ? min(-clear, -1.0e-3) : max(clear, 0.0) };
        return;
    }
    bool same = k.many == b.many;
    for (uint i = 0; same && i < b.many; i++) same = notes[i] == r.lists[b.first + i];
    *into = { same ? 0 : 1, k.many, 0.0 };
    if (!same) InterlockedAdd(there.needs, k.many);
    if (k.many > FEW && b.level + 1 < LEVELS) InterlockedOr(there.wants[cell / 32], 1u << (cell % 32));
}

// Shares out the room, block by block in their order. Never let the cells take it themselves: they run side by side, so chance would say
// who gets the last of it, and the same shape would be another one each time. Each recipe has room of its own for the same reason: what it
// becomes must not depend on what is made ready beside it.
public void share(Waiting* w)
{
    // Kept here while it goes on: each time that a number written a moment ago is read back, the card waits for its memory
    uint many = w.many, from = w.from, made = w.made, lists = w.lists;
    Recipe* r = w.blocks[from].recipe;
    uint blocks_left = r.blocks_left, lists_left = r.lists_left;
    for (uint i = 0; i < many; i++)
    {
        // Mesa's software driver goes through a loop once more than it should, writes nothing then, but reads: so this is always a block
        // that is there, or it would follow a pointer to nowhere
        Block* there = w.blocks + from + min(i, max(many, 1) - 1);
        Block b = *there;
        if (b.recipe != r)
        {
            r.blocks_left = blocks_left;
            r.lists_left = lists_left;
            r = b.recipe;
            blocks_left = r.blocks_left;
            lists_left = r.lists_left;
        }
        uint needs = b.needs <= lists_left ? b.needs : 0;
        uint gets = min(countbits(b.wants.x) + countbits(b.wants.y), blocks_left);
        there.needs = needs;
        there.lists = lists;
        there.gets = gets;
        there.next = made;
        lists += needs;
        lists_left -= needs;
        made += gets;
        blocks_left -= gets;
    }
    r.blocks_left = blocks_left;
    r.lists_left = lists_left;
    w.made = made;
    w.lists = lists;
}

// Writes what a cell is, now that its block has its room, and puts it in line when it is cut up.
public void settle(Waiting* waiting, uint job, uint cell)
{
    if (job >= waiting.many) return;
    Block* there = waiting.blocks + waiting.from + job;
    Block b = *there;
    Recipe* r = b.recipe;
    Cell* into = r.cells + 64 * (waiting.from + job) + cell;
    Cell found = *into;
    if (found.many == 0) return;
    // without room the list it had is as right, only longer
    uint first = b.first, many = b.many;
    if (found.first != 0 && b.needs > 0)
    {
        many = found.many;
        // where in the block's room it lies changes nothing
        InterlockedAdd(there.lists, many, first);
        uint* notes = waiting.notes + b.notes + cell * b.many;
        for (uint i = 0; i < many; i++) r.lists[first + i] = notes[i];
    }
    uint bit = 1u << (cell % 32), before = countbits(b.wants[cell / 32] & (bit - 1)) + (cell < 32 ? 0 : countbits(b.wants.x));
    if ((b.wants[cell / 32] & bit) != 0 && before < b.gets)
    {
        // its cells are read by nobody before they are worked out
        uint block = b.next + before;
        float3 middle = middle_of(b, cell);
        waiting.blocks[block] = { r, b.level + 1, first, many, middle - 0.5 * b.size, 0.25 * b.size, middle, reach_of(b), 0, b.cost, 0, 0, 0, 0, 0, 0 };
        *into = { block, CUT_UP, 0.0 };
        return;
    }
    bool simple = true;
    for (uint i = 0; simple && i < many; i++)
    {
        uint word = r.lists[first + i], as_ = word >> 30;
        if (as_ == TURN) continue;
        Step* s = r.steps + (word & NUMBER);
        bool begins = as_ != AS_WRITTEN || how_of(s) == BEGINS;
        simple = kind_of(s) < JOIN && kind_of(s) != SWEEP && kind_of(s) != SHEETS && kind_of(s) != BEVEL && kind_of(s) != LEANED && kind_of(s) != LOFT && begins == (i == 0);
    }
    *into = { first, simple ? many | SIMPLE : many, 0.0 };
}
