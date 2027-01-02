// SPDX-License-Identifier: GPL-3.0-or-later
// What a ray meets among all things, by the card's ray hardware. It finds the boxes, in no order that is known, and can't be stopped and
// taken up again. So a ray that is too much for one go starts anew in our own walk.
module rays;
import recipe;
import cost;
import paths;
import shapes;
import records;
import material;
import subject;
import forms;
import plain;
import walk;
import holes;

static const uint BOXES_MOST = 192;                  // that one ray looks into
static const uint HOLES_MOST = 1024;                 // that it goes through
static const uint SOLIDS_MOST = 2 * MARCH_SOLIDS;    // and may cost: `spent`

public struct Hardware : IWalk
{
    // The hardware goes through triangles by itself. True when the nearest it knows of is one, and nearer than all else: then it is in `met`.
    // A shadow ends at the first that is solid. Those that let light through come as candidates then, and none of them is taken for the end.
    static bool triangle(Subject* subject, Asked a, RayQuery<RAY_FLAG_NONE> query, uint page, inout Met met)
    {
        if (query.CommittedStatus() != COMMITTED_TRIANGLE_HIT) return false;
        Shapes* s = &subject.shapes;
        uint thing = page << IN_PAGE | query.CommittedInstanceID(), triangle = query.CommittedPrimitiveIndex();
        if (met.page == page && met.thing == thing && met.box == triangle) return true;
        float3 part;
        Met now = { triangle_far(s, thing, triangle, a, query.CommittedRayT(), part), page, thing, triangle, 0 };
        if (!ends_at(subject, a, now) && !is_nearer(now.far, thing, met)) return false;
        met = now;
        return true;
    }

    public static bool meet(Subject* subject, Asked a, out Met met, out Stand stand)
    {
        Shapes* s = &subject.shapes;
        stand = START;
        met = nothing(a.far);
        bool unsure = false;         // there may be something nearer than `met`, or in a shadow's way: a march did not end
        bool unseen = false;         // boxes of lines or dots were left
        uint before = spent(), boxes = 0, holes = 0;
        // what may have holes has to be asked about, and only then
        bool asks = a.any || (THERE_ARE_FORMULAS && subject.materials.holes != 0);
        float3 by = over(a.way);
        // through every page that begins nearer than what was met, the nearest first
        float last = -1.0;
        uint last_page = 0;
        for (uint i = 0; i < s.pages_many; i++)
        {
            float next = 3.0e38;
            uint page = NONE;
            for (uint k = 0; k < s.pages_many; k++)
            {
                Page* p = s.pages + k;
                float3 one = (p.low - a.from) * by, two = (p.high - a.from) * by, n = min(one, two), x = max(one, two);
                float enter = max(max(n.x, max(n.y, n.z)), a.near), leave = min(x.x, min(x.y, x.z));
                bool is_left = i == 0 || enter > last || (enter == last && k > last_page);
                if (enter <= leave + 1.0e-6 * abs(leave) && is_left && enter < next) { next = enter; page = k; }
            }
            if (page == NONE || next > looks_to(a, met)) break;
            last = next;
            last_page = page;
            Page* p = s.pages + page;
            Asked own = within(p, a);
            RayQuery<RAY_FLAG_NONE> query;
            RayDesc ray = { own.from, a.near, own.way, looks_to(a, met) };
            uint how = (a.any ? RAY_FLAG_ACCEPT_FIRST_HIT_AND_END_SEARCH : RAY_FLAG_NONE) | (asks ? RAY_FLAG_NONE : RAY_FLAG_FORCE_OPAQUE);
            query.TraceRayInline(RaytracingAccelerationStructure(p.tree), how, 0xff, ray);
            while (query.Proceed())
            {
                uint own_number = query.CandidateInstanceID(), thing = page << IN_PAGE | own_number;
                if (!is_there(s, thing, a.time)) continue;
                bool is_triangle = query.CandidateType() == CANDIDATE_NON_OPAQUE_TRIANGLE;
                uint number = is_triangle ? query.CandidatePrimitiveIndex() : 0, hole = UNSURE;
                float far = 0.0;
                if (is_triangle)
                {
                    float3 part;
                    far = triangle_far(s, thing, number, a, query.CandidateTriangleRayT(), part);
                    hole = hole_in(subject, thing, number, part);
                    if (hole == OPEN && holes++ < HOLES_MOST) continue;
                    if (hole != OPEN && !a.any) { query.CommitNonOpaqueTriangleHit(); continue; }
                }
                if (hole == OPEN || boxes++ >= BOXES_MOST || spent() - before >= SOLIDS_MOST)
                {
                    query.Abort();
                    met = nothing(a.far);
                    return false;
                }
                if (is_triangle)
                {
                    bool stops = hole == CLOSED;
                    if (stops || is_nearer(far, thing, met)) met = { far, page, thing, number, stops ? STOPS : 0 };
                    if (!stops) continue;
                    query.Abort();
                    return true;
                }
                if (triangle(subject, a, query, page, met)) unsure = false;
                if (is_plain(p.things[own_number].form.kind))
                {
                    Met was = met;
                    uint at = 0;
                    if (!meet_plain(subject, thing, a, met, at, 4 * PLAIN_BOXES)) unseen = true;
                    if (ends_at(subject, a, met)) { query.Abort(); return true; }
                    if (a.any || met.thing != thing || (was.thing == thing && was.far == met.far)) continue;
                    unsure = false;
                    query.CommitProceduralPrimitiveHit(met.far);
                    continue;
                }
                float reached = 0.0;
                Marched m = meet_thing(s, thing, a, looks_to(a, met), reached, MARCH_LOOKS, MARCH_SOLIDS);
                if (m.how == PASSED) continue;
                Met now = { m.far, page, thing, 0, m.step };
                if (a.any)
                {
                    if (m.how == PAUSED) { unsure = true; continue; }
                    bool ends = is_solid(subject.materials, material_of(s, now));
                    if (ends || is_nearer(m.far, thing, met)) met = now;
                    if (!ends) continue;
                    query.Abort();
                    return true;
                }
                if (!is_nearer(m.far, thing, met)) continue;
                met = now;
                unsure = m.how == PAUSED;
                query.CommitProceduralPrimitiveHit(m.far);
            }
            if (triangle(subject, a, query, page, met))
            {
                if (ends_at(subject, a, met)) return true;
                unsure = false;
            }
        }
        unsure = unsure || unseen;
        if (unsure) met = nothing(a.far);
        return !unsure;
    }
};
