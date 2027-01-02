// SPDX-License-Identifier: GPL-3.0-or-later
// What a ray meets among all things, by the card's ray hardware. It finds the boxes, in no order that is known, and can't be stopped and
// taken up again. So a ray that is too much for one go starts anew in our own walk, or from as far as surely nothing is.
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

static const uint BOXES_MOST = 192;                  // that one ray looks into
static const uint SOLIDS_MOST = 2 * MARCH_SOLIDS;    // and may cost: `spent`

// When `Hardware.meet` didn't come to an end: the ray surely meets nothing up to there. And whether only a program with bevels can go on.
public static float free_to = 0.0;
public static bool needs_bevels = false;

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
        Met now = { triangle_far(s, thing, triangle, a, query.CommittedRayT()), page, thing, triangle, 0 };
        if (!ends_at(subject, a, now) && !is_nearer(now.far, thing, met)) return false;
        met = now;
        return true;
    }

    public static bool meet(Subject* subject, Asked a, out Met met, out Stand stand)
    {
        Shapes* s = &subject.shapes;
        stand = START;
        met = nothing(a.far);
        free_to = 0.0;
        needs_bevels = false;
        bool unsure = false;         // there may be something nearer than `met`, or in a shadow's way: a march did not end
        bool unseen = false;         // boxes of lines or dots were left
        uint before = spent(), boxes = 0;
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
            query.TraceRayInline(RaytracingAccelerationStructure(p.tree), a.any ? RAY_FLAG_ACCEPT_FIRST_HIT_AND_END_SEARCH : RAY_FLAG_FORCE_OPAQUE, 0xff, ray);
            while (query.Proceed())
            {
                uint own_number = query.CandidateInstanceID(), thing = page << IN_PAGE | own_number;
                if (!is_there(s, thing, a.time)) continue;
                if (boxes++ >= BOXES_MOST || spent() - before >= SOLIDS_MOST)
                {
                    query.Abort();
                    met = nothing(a.far);
                    return false;
                }
                if (query.CandidateType() == CANDIDATE_NON_OPAQUE_TRIANGLE)
                {
                    uint number = query.CandidatePrimitiveIndex();
                    float far = triangle_far(s, thing, number, a, query.CandidateTriangleRayT());
                    if (is_nearer(far, thing, met)) met = { far, page, thing, number, 0 };
                    continue;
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
                Marched m = meet_thing(s, thing, a, looks_to(a, met), reached, MARCH_LOOKS, first_solids);
                if (m.how == PASSED) continue;
                Met now = { m.far, page, thing, 0, m.step };
                if (a.any)
                {
                    if (m.how != MET) { unsure = true; continue; }
                    bool ends = is_solid(subject.materials, material_of(s, now));
                    if (ends || is_nearer(m.far, thing, met)) met = now;
                    if (!ends) continue;
                    query.Abort();
                    return true;
                }
                if (!is_nearer(m.far, thing, met)) continue;
                met = now;
                unsure = m.how != MET;
                needs_bevels = m.how == BEVELED;
                query.CommitProceduralPrimitiveHit(m.far);
            }
            if (triangle(subject, a, query, page, met))
            {
                if (ends_at(subject, a, met)) return true;
                unsure = false;
            }
        }
        if (unsure && !unseen) free_to = met.far;
        unsure = unsure || unseen;
        if (unsure) met = nothing(a.far);
        return !unsure;
    }
};
