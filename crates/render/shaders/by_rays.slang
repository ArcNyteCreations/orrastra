// SPDX-License-Identifier: GPL-3.0-or-later
// The steps of a render that ask rays, by the card's ray hardware.
import bounce;
import shadow;
import engine;
import light;
#ifdef GLASS
import thrown;
#endif
import rays;

[[vk::push_constant]] Told told;

#ifndef GLASS // those of glass and of what moves do without, as each of them takes long to make
[shader("compute")] [numthreads(64, 1, 1)]
void bounce(uint i : SV_DispatchThreadID) { one_bounce<Hardware, LoneSun>(told, i); }
#endif

[shader("compute")] [numthreads(64, 1, 1)]
void bounce_lamps(uint i : SV_DispatchThreadID) { one_bounce<Hardware, AllLamps>(told, i); }

#ifndef PROBES // only bounces send rays for a material
[shader("compute")] [numthreads(64, 1, 1)]
void shadows(uint i : SV_DispatchThreadID) { one_shadow<Hardware>(told, i); }

[shader("compute")] [numthreads(8, 8, 1)]
void glance(uint2 at : SV_DispatchThreadID) { one_glance<Hardware>(told, at); }

[[vk::push_constant]] Learns learns;

[shader("compute")] [numthreads(8, 8, 1)]
void learn(uint2 at : SV_DispatchThreadID) { one_learn<Hardware>(learns, at); }
#endif

#if defined(GLASS) && (defined(PROBES) || !defined(MOVES))
[shader("compute")] [numthreads(64, 1, 1)]
void throws(uint i : SV_DispatchThreadID) { one_throw<Hardware>(told, i); }
#endif
