// SPDX-License-Identifier: GPL-3.0-or-later
//! Every shader node Blender has is in `shader-nodes.tsv`, with what does its job here, or in words why nothing does.

use orrastra_nodes::codes;
use orrastra_scene::{Kind, kinds};

/// As many as Blender 5.3 has.
const ALL: usize = 105;

#[test]
fn every_shader_node_of_blender_has_an_answer() {
    let rows = include_str!("shader-nodes.tsv").lines().filter(|l| !l.starts_with('#'));
    let mut wrong = vec![];
    let mut all = 0;
    for row in rows {
        all += 1;
        let mut parts = row.split('\t');
        let [Some(blender), Some(_), ours, note] = std::array::from_fn(|_| parts.next()) else {
            panic!("{row}")
        };
        let ours = ours.unwrap_or_default();
        if ours.is_empty() && note.is_none() {
            wrong.push(format!("{blender}: neither a node nor a reason"));
        }
        for one in ours.split(" + ").filter(|o| !o.is_empty()) {
            let (of, with) = one.trim_end_matches(']').split_once('[').unwrap_or((one, ""));
            if !codes().any(|c| c.of == of) {
                wrong.push(format!("{blender}: {of} isn't worked out here"));
            }
            let Some((setting, choices)) = with.split_once('=') else {
                continue;
            };
            let kind = kinds().iter().find(|k| *k.id == *of).unwrap();
            let Some(Kind::Choice(has)) = kind.setting(setting).map(|s| &s.kind) else {
                wrong.push(format!("{blender}: {of} has no choice {setting}"));
                continue;
            };
            let gone = choices.split(',').filter(|c| !has.iter().any(|h| **h == **c));
            wrong.extend(gone.map(|c| format!("{blender}: {setting} of {of} is never {c}")));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert_eq!(all, ALL);
}
