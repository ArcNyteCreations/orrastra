// SPDX-License-Identifier: GPL-3.0-or-later
// Recipes of any kind and length, sorted into cells: see recipe.slang in the field crate.
module recipes;
import recipe;
import shapes;

public Marched march_recipe(Form* f, float3 from, float3 way, float most, float wide, float cone, float asks, inout bool inside, uint looks_most, uint solids_most)
{
    return march((Recipe*)f.data, from, way, 0.0, most, wide, cone, asks, inside, looks_most, solids_most);
}

public float3 recipe_facing(Form* f, float3 p, float3 way) { return facing((Recipe*)f.data, p, way); }

// How deep a place lies under what the form was before it was cut.
public float depth_under(Form* f, float3 p) { return depth_in((Recipe*)f.uncut, p); }
