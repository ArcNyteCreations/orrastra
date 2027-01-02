// SPDX-License-Identifier: GPL-3.0-or-later
// The steps of a render that ask rays, by our own walk, on cards without ray hardware.
import bounce;
import shadow;
import engine;
import light;
#ifdef GLASS
import thrown;
#endif
import walk;

[[vk::push_constant]] Told told;

#ifndef GLASS // those of glass and of what moves do without, as each of them takes long to make
[shader("compute")] [numthreads(64, 1, 1)]
void bounce(uint i : SV_DispatchThreadID) { one_bounce<OwnWalk, LoneSun>(told, i); }
#endif

[shader("compute")] [numthreads(64, 1, 1)]
void bounce_lamps(uint i : SV_DispatchThreadID) { one_bounce<OwnWalk, AllLamps>(told, i); }

#if !defined(PROBES) || defined(KINDS) // only bounces send rays for a material. For passes there is one set for all
[shader("compute")] [numthreads(64, 1, 1)]
void shadows(uint i : SV_DispatchThreadID) { one_shadow<OwnWalk>(told, i); }
#endif

#ifndef PROBES

[shader("compute")] [numthreads(8, 8, 1)]
void glance(uint2 at : SV_DispatchThreadID) { one_glance<OwnWalk>(told, at); }

[[vk::push_constant]] Learns learns;

[shader("compute")] [numthreads(8, 8, 1)]
void learn(uint2 at : SV_DispatchThreadID) { one_learn<OwnWalk>(learns, at); }
#endif

#ifdef KINDS
[[vk::push_constant]] Tells tells;

[shader("compute")] [numthreads(8, 8, 1)]
void tell(uint2 at : SV_DispatchThreadID) { one_tell<OwnWalk>(tells, at); }
#endif

#if defined(GLASS) && (defined(PROBES) || !defined(MOVES))
[shader("compute")] [numthreads(64, 1, 1)]
void throws(uint i : SV_DispatchThreadID) { one_throw<OwnWalk>(told, i); }
#endif
