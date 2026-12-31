// SPDX-License-Identifier: GPL-3.0-or-later
// Recipes of any kind and length, sorted into cells: see recipe.slang in the field crate.
module recipes;
import recipe;
import shapes;

public Marched march_recipe(Form* f, float3 from, float3 way, float most, float wide, float cone, bool inside, uint looks_most, uint solids_most)
{
    return march((Recipe*)f.data, from, way, 0.0, most, wide, cone, inside, looks_most, solids_most);
}

public float recipe_depth(Form* f, float3 p) { return depth_at((Recipe*)f.data, p); }
public float3 recipe_facing(Form* f, float3 p, float3 way) { return facing((Recipe*)f.data, p, way); }
