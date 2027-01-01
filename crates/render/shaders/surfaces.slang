// SPDX-License-Identifier: GPL-3.0-or-later
// What the surfaces answer on the card, for tests: src/surface.rs has to answer the same.
import shapes;
import subject;
import records;
import material;

struct Question
{
    float3 own, up, eye, to;
    float wide;
    uint material, inside;
    float2 u;
    float which, pick, outside;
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
    Subject* s = asks.subject;
    Spot spot = {};
    spot.own = q.own;
    spot.up = q.up;
    spot.inside = q.inside != 0;
    spot.eye = q.eye;
    spot.wide = q.wide;
    spot.seen = true;
    spot.pick = q.pick;
    spot.material = q.material;
    spot.outside = q.outside;
    Surface m = surface_at<false>(&s.shapes, s.materials, spot);
    Light light = gives(m, spot, q.to, 1.0);
    Way way = goes_on(m, spot, q.u, q.which);
    spot.seen = false;
    asks.answers[i] = { light.light, light.chance, way.to, way.chance, way.share, uint(way.straight), lets_through(&s.shapes, s.materials, spot), glows(m, spot) };
}
