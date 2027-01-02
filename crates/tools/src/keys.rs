// SPDX-License-Identifier: GPL-3.0-or-later
//! The keys of another program, for hands that know it.

use crate::{LINE_KEYS, MIRRORS, ROUND, Tool};

/// Our keys for the numbers of a cut, and those of BoxCutter. There B is for the corners of the outline and Q for the far edge; the
/// edge on the face, which it doesn't have, gets the F that is free then.
const NUMBERS: [(&str, &str); 6] = [
    ("B", "F"),
    ("D", "E"),
    ("F", "Q"),
    ("G", "Shift+X"),
    ("I", "I"),
    ("Q", "B"),
];

/// A tool that cuts, with the keys of BoxCutter's manual for what both can do.
pub fn as_in_boxcutter(tool: &Tool) -> Tool {
    let mut tool = tool.clone();
    if tool.command.id != "draw_cut" {
        return tool; // it has nothing like screws
    }
    for number in &mut tool.numbers {
        let theirs = NUMBERS.iter().find(|(ours, _)| Some(*ours) == number.key);
        number.key = theirs.map(|(_, key)| *key).or(number.key);
    }
    tool.keys = vec![
        ("X", "mode", &["slice", "intersect", "cut"]),
        ("J", "mode", &["add", "cut"]),
        ("A", "mode", &["make", "cut"]),
        ("Y", "mode", &["extract", "cut"]),
        ("K", "mode", &["mark", "cut"]),
        ("Shift+K", "mode", &["face", "cut"]),
        ("T", "band", &[]),
        ("Shift+T", "until", &["through", "both", "wall", "depth"]),
        ("Shift+B", "corner_style", ROUND),
        ("Shift+F", "bevel_style", ROUND),
        ("Shift+Q", "floor_style", ROUND),
        ("Shift+I", "band_side", &["inside", "middle", "outside"]),
        ("Shift+W", "wedge_side", &["+x", "+y", "-x", "-y"]),
        ("M", "mirror", MIRRORS),
    ];
    if tool.always.contains(&("shape", "line")) {
        // E is its depth
        tool.keys
            .extend(LINE_KEYS.iter().map(|&(key, input, through)| match key {
                "E" => ("Shift+E", input, through),
                _ => (key, input, through),
            }));
    }
    tool
}
