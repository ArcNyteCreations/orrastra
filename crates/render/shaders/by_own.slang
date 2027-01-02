// SPDX-License-Identifier: GPL-3.0-or-later
// The steps of a render that ask rays, by our own walk, on cards without ray hardware.
import bounce;
import shadow;
import engine;
import light;
import walk;

[[vk::push_constant]] Told told;

[shader("compute")] [numthreads(64, 1, 1)]
void bounce(uint i : SV_DispatchThreadID) { one_bounce<OwnWalk, LoneSun>(told, i); }

[shader("compute")] [numthreads(64, 1, 1)]
void bounce_lamps(uint i : SV_DispatchThreadID) { one_bounce<OwnWalk, AllLamps>(told, i); }

[shader("compute")] [numthreads(64, 1, 1)]
void shadows(uint i : SV_DispatchThreadID) { one_shadow<OwnWalk>(told, i); }

[shader("compute")] [numthreads(8, 8, 1)]
void glance(uint2 at : SV_DispatchThreadID) { one_glance<OwnWalk>(told, at); }

[[vk::push_constant]] Learns learns;

[shader("compute")] [numthreads(8, 8, 1)]
void learn(uint2 at : SV_DispatchThreadID) { one_learn<OwnWalk>(learns, at); }

#ifdef KINDS
[[vk::push_constant]] Tells tells;

[shader("compute")] [numthreads(8, 8, 1)]
void tell(uint2 at : SV_DispatchThreadID) { one_tell<OwnWalk>(tells, at); }
#endif
