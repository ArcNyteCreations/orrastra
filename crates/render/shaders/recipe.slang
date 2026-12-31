// SPDX-License-Identifier: GPL-3.0-or-later
// Recipes of solids and cuts, sorted into cells: see field.slang.
module recipe;
import field;
import shapes;

public Marched march_recipe(Form* f, float3 from, float3 way, float most, float wide, float cone, float within, uint looks_most, uint solids_most)
{
    Field field = *(Field*)f.data;
    if (within < ENDLESS && depth_at(field, from) > within) return march_out(field, from, way, most, wide, cone, looks_most, solids_most);
    return march_some<true>(field, from, way, 0.0, most, wide, cone, looks_most, solids_most);
}

public float3 recipe_facing(Form* f, float3 p, float3 way) { return facing(*(Field*)f.data, p, way); }
