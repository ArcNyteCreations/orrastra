// SPDX-License-Identifier: GPL-3.0-or-later
// Cones and tori: one formula for how far a place is.
module round;
import field;
import cost;
import shapes;

struct Round { float4 x, y, z, numbers; };       // its axes, and its sizes

float round_value(Round* r, uint kind, float3 p)
{
    p = float3(dot(p, r.x.xyz), dot(p, r.y.xyz), dot(p, r.z.xyz));
    float2 q = float2(length(p.xy), p.z);
    float a = r.numbers.x, b = r.numbers.y, h = r.numbers.z;
    if (kind == TORUS) return length(float2(q.x - a, q.y)) - b;
    float2 k1 = float2(b, h), k2 = float2(b - a, 2 * h);
    float2 ca = float2(q.x - min(q.x, q.y < 0 ? a : b), abs(q.y) - h);
    float2 cb = q - k1 + k2 * saturate(dot(k1 - q, k2) / dot(k2, k2));
    return (cb.x < 0 && ca.y < 0 ? -1 : 1) * sqrt(min(dot(ca, ca), dot(cb, cb)));
}

public Marched march_round(Form* f, float3 from, float3 way, float most, float wide, float cone, bool inside, uint looks_most, uint solids_most)
{
    Round* r = (Round*)f.data;
    uint before = spent();
    float far = 0.0;
    for (uint i = 0; i < looks_most && spent() - before < solids_most; i++)
    {
        looks++;
        float d = round_value(r, f.kind, from + way * far), close = 0.1 * (wide + cone * far);
        if (inside && d > OUTSIDE) return { MET, far, 0 };
        if (!inside && d < max(1.0e-3, close)) return { far < most ? MET : PASSED, far, 0 };
        far += inside ? max(-d, 0.5 * max(5.0e-4, close)) : d;
        if (far >= (inside ? behind(most, wide, cone) : most)) return { PASSED, far, 0 };
    }
    return { PAUSED, far, 0 };
}

public float round_depth(Form* f, float3 p) { return -round_value((Round*)f.data, f.kind, p); }

public float3 round_facing(Form* f, float3 p)
{
    Round* r = (Round*)f.data;
    float2 k = float2(1, -1) * 0.05;
    return normalize(k.xyy * round_value(r, f.kind, p + k.xyy) + k.yyx * round_value(r, f.kind, p + k.yyx)
                     + k.yxy * round_value(r, f.kind, p + k.yxy) + k.xxx * round_value(r, f.kind, p + k.xxx));
}
