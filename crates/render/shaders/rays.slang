// SPDX-License-Identifier: GPL-3.0-or-later
// What a ray meets among all things, by the card's ray hardware. It finds the boxes, in no order that is known, and can't be stopped and
// taken up again. So a ray that is too much for one go starts anew in our own walk.
module rays;
import recipe;
import cost;
import paths;
import shapes;
import material;
import subject;
import forms;
import walk;

static const uint BOXES_MOST = 192;                  // that one ray looks into
static const uint SOLIDS_MOST = 2 * MARCH_SOLIDS;    // and may cost: `spent`

public struct Hardware : IWalk
{
    public static bool meet(Subject* subject, Asked a, out Met met, out Stand stand)
    {
        Shapes* s = &subject.shapes;
        stand = START;
        met = nothing(a.far);
        bool unsure = false;         // there may be something nearer than `met`, or in a shadow's way: a march did not end
        uint before = spent(), boxes = 0;
        float3 over = 1.0 / select(abs(a.way) < 1.0e-9, float3(1.0e-9), a.way);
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
                float3 one = (p.low - a.from) * over, two = (p.high - a.from) * over, n = min(one, two), x = max(one, two);
                float enter = max(max(n.x, max(n.y, n.z)), a.near), leave = min(x.x, min(x.y, x.z));
                bool is_left = i == 0 || enter > last || (enter == last && k > last_page);
                if (enter <= leave + 1.0e-6 * abs(leave) && is_left && enter < next) { next = enter; page = k; }
            }
            if (page == NONE || next > looks_to(a, met)) break;
            last = next;
            last_page = page;
            uint first = s.pages[page].first_thing;
            RayQuery<RAY_FLAG_NONE> query;
            RayDesc ray = { a.from, a.near, a.way, looks_to(a, met) };
            query.TraceRayInline(RaytracingAccelerationStructure(s.pages[page].tree), RAY_FLAG_NONE, 0xff, ray);
            while (query.Proceed())
            {
                if (query.CandidateType() != CANDIDATE_PROCEDURAL_PRIMITIVE) continue;
                uint thing = first + query.CandidateInstanceID();
                if (boxes++ >= BOXES_MOST || spent() - before >= SOLIDS_MOST)
                {
                    query.Abort();
                    met = nothing(a.far);
                    return false;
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
        }
        if (unsure) met = nothing(a.far);
        return !unsure;
    }
};
