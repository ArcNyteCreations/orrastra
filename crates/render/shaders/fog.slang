// SPDX-License-Identifier: GPL-3.0-or-later
// Fog: as thick everywhere up to a level, and thinner above it, by the same share for each meter. It has no end to the sides or downward. How
// much of it lies on a ray has a formula, and so does where a given part of that is reached, so no ray goes through it in steps.
//
// What is met of thin fog is little, but near a lamp it is bright. So paths are sent into it nearer to lamps than by chance, and from the eye more
// often than they would meet it, and count for less instead. The sum is the same, with less grain in the beams.
module fog;
import cost;
import paths;
import random;
import shapes;

public struct Fog
{
    public float3 color;         // of the light that it meets this much goes on
    public float thick;          // how much is met with each meter, up to its level
    public float level;
    public float fades;          // above that, with each meter up
    public float leans;          // as of `Smoke`
    public uint spare;

    public float thick_at(float z) { return thick * exp(-max(z - level, 0.0) * fades); }

    // How much of it lies on a ray that starts there, until `far`.
    public float much(float3 from, float3 way, float far)
    {
        float high = from.z - level, steep = abs(way.z);
        float to_level = crosses(high, way.z), before = clamp(to_level, 0.0, far), after_ = far - before;
        bool up = way.z > 0.0;
        float above = up ? after_ : before, below = up ? before : after_, lowest = up ? max(high, 0.0) : max(high - steep * before, 0.0);
        return thick * (below + exp(-lowest * fades) * gone(steep * fades, above));
    }

    // How far it is to where so much of it was met. ENDLESS: nowhere.
    public float where_(float3 from, float3 way, float much)
    {
        float high = from.z - level, each = abs(way.z) * fades, to_level = max(crosses(high, way.z), 0.0);
        if (way.z > 0.0)
        {
            if (much < thick * to_level) return much / thick;
            much = (much - thick * to_level) * exp(max(high, 0.0) * fades) / thick;
            float share = much * each;
            if (!(share < 1.0)) return ENDLESS;
            return to_level + (share < 1.0e-3 ? much * (1.0 + 0.5 * share) : -log(1.0 - share) / each);
        }
        // from so far above that exp can't say it
        float share = log(max(much * each / thick, 1.0e-30)) + max(high, 0.0) * fades;
        float on = much / thick * exp(min(max(high, 0.0) * fades, 80.0));
        if (share > -7.0) on = (share > 20.0 ? share : log(1.0 + exp(share))) / each;
        if (on < to_level) return on;
        return to_level + (much / thick - gone(each, to_level));
    }

    // How far it is to its level, for a ray that changes sides there; below 0 if it doesn't. One that starts below and goes down stays below.
    static float crosses(float high, float up) { return up == 0.0 ? (high > 0.0 ? ENDLESS : 0.0) : -high / up; }

    // What a stretch that gets thinner by `each` a meter counts for, in meters of its thickest end.
    static float gone(float each, float far) { float x = each * far; return x < 1.0e-3 ? far * (1.0 - 0.5 * x) : (1.0 - exp(-x)) / each; }
};

static const float OFTEN = 0.3;  // the chance that an eye's ray goes into fog, however thin
static const float AT_MOST = 30.0;   // but not more often than this many times as it is met

// A place that rays gather around, as the brightest light in fog is there. wide: 0 for none.
public struct Bright { public float3 at; public float wide; };

// Where a ray meets this fog before `far`, or `far`. `weight`: what the path counts for from there. `often`: see above.
public float met_in(Fog* f, Asked a, float far, bool often, Bright bright, float2 u, float which, out float weight)
{
    weight = 1.0;
    float3 from = a.from + a.way * a.near;
    float long_ = far - a.near, much = f.much(from, a.way, long_), met = much < 1.0e-3 ? much * (1.0 - 0.5 * much) : 1.0 - exp(-much);
    worked++;
    if (!(met > 0.0)) return far;
    float chance = often ? max(met, min(OFTEN, AT_MOST * met)) : met;
    if (u.x >= chance)
    {
        weight = exp(-much) / max(1.0 - chance, 1.0e-30);
        if (!often) weight = 1.0;
        return far;
    }
    weight = met / chance;
    float gone = u.y * met, here = min(f.where_(from, a.way, gone < 1.0e-3 ? gone * (1.0 + 0.5 * gone) : -log(1.0 - gone)), long_);
    if (bright.wide > 0.0)
    {
        // as many ways from there to each stretch of the ray as it covers of what is seen from there (Kulla and Fajardo, 2012)
        float middle = dot(bright.at - from, a.way), off = max(length(bright.at - from - a.way * middle), bright.wide);
        float first = atan(-middle / off), last = atan((long_ - middle) / off);
        if (which < 0.5) here = clamp(middle + off * tan(lerp(first, last, u.y)), 0.0, long_);
        float by_fog = f.thick_at(from.z + a.way.z * here) * exp(-f.much(from, a.way, here)) / met;
        float by_place = off / (max(last - first, 1.0e-12) * (off * off + (here - middle) * (here - middle)));
        weight *= by_fog / max(0.5 * (by_fog + by_place), 1.0e-30);
    }
    return a.near + here;
}
