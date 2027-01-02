// SPDX-License-Identifier: GPL-3.0-or-later
// What keeps a work short. Every loop has a limit and is counted here.
module cost;
import recipe;

// So much of a march is done at once. What a ray meets in a thing depends on the ray and the thing alone only because these are the same
// everywhere: a march that stops starts again a little differently.
public static const uint MARCH_LOOKS = 96;
public static const uint MARCH_SOLIDS = 512;
// The same for the first go of a ray in a plain view, which goes on from where it was.
public static uint first_solids = MARCH_SOLIDS;

// What this path cost by now. All a ray does counts, places where nothing is as well: a work must end in time whatever it meets. So
// whoever adds a loop adds to `looks` with each turn.
public uint spent() { return solids + looks + worked; }

// What a material's instructions cost, in the same measure.
public static uint worked = 0;
