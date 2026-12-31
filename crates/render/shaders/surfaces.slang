// SPDX-License-Identifier: GPL-3.0-or-later
// What the surfaces answer on the card, for tests: src/surface.rs has to answer the same.
import subject;
import material;

struct Question
{
    float3 own, up, eye, to;
    float wide;
    uint material, inside;
    float2 u;
    float which;
};

struct Answer
{
    float3 light; float chance;      // for light from `to`
    float3 way; float way_chance;    // the way a path takes
    float3 share; uint straight;
    float3 open; float3 glow;
};

struct Asks { Subject* subject; Question* questions; Answer* answers; uint many; };
[[vk::push_constant]] Asks asks;

[shader("compute")] [numthreads(64, 1, 1)]
void ask(uint i : SV_DispatchThreadID)
{
    if (i >= asks.many) return;
    Question q = asks.questions[i];
    Spot spot = { 0.0, q.own, q.up, q.eye, q.wide, q.material, 0, 0.0, q.inside != 0, true };
    Surface m = surface_at(asks.subject, spot);
    Light light = gives(m, spot, q.to);
    Way way = goes_on(m, spot, q.u, q.which);
    asks.answers[i] = { light.light, light.chance, way.to, way.chance, way.share, uint(way.straight), lets_through(asks.subject, spot, false), glows(m) };
}
