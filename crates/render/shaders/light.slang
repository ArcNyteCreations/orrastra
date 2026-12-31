// SPDX-License-Identifier: GPL-3.0-or-later
// What gives light. A path asks one lamp at each surface, and gets the light of the sky where it meets nothing.
module light;
import subject;
import material;

// One lamp, asked.
public struct Asks
{
    public float3 to;
    public float far;            // nothing beyond this is in the way
    public float3 light;         // from there, divided by the chance that this lamp and this way were taken. 0: ask nothing
    public uint lamp;
};

public static const float ENDLESS = 1.0e30;

// `which` chooses the lamp, `u` the place on it.
public Asks ask_lamp(Subject* s, Spot spot, float which, float2 u)
{
    // evenly over the sun
    float c = 1.0 - u.x * (1.0 - s.sun_wide), r = sqrt(max(0.0, 1.0 - c * c)), around = 2.0 * PI * u.y;
    float3 z = s.sun, x = normalize(cross(abs(z.z) < 0.9 ? float3(0, 0, 1) : float3(1, 0, 0), z)), y = cross(z, x);
    return { normalize(x * (r * cos(around)) + y * (r * sin(around)) + z * c), ENDLESS, s.sunlight, 0 };
}

public float3 from_sky(Subject* s, float3 way) { return s.sky; }
