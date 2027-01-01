// SPDX-License-Identifier: GPL-3.0-or-later
//! Which keys pick points, edges and faces while the Shape tool is in the hand.

/// The keys of the first, which picks objects, do the second with parts. So a hand knows them already, and keys that a person
/// chose for the one count for the other.
pub const PART_KEYS: [(&str, &str); 10] = [
    ("select_all", "parts_all"),
    ("select_none", "select_parts"),
    ("select_invert", "parts_invert"),
    ("select_same_type", "parts_similar"),
    ("delete", "remove_parts"),
    ("hide", "hide_parts"),
    ("hide_others", "hide_other_parts"),
    ("show_all", "show_parts"),
    ("make_links", "parts_linked"), // Ctrl+L, as in Blender
    ("cut", "parts_shrink"),        // Ctrl+Num -, as in Blender
    ("render_region", "bevel"),     // Ctrl+B, as in Blender
];
