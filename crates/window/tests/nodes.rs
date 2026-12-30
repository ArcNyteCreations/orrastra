// SPDX-License-Identifier: GPL-3.0-or-later
//! The node editor, by hand.

mod stage;

use orrastra_scene::{Name, Value};
use stage::{Camera, Stage};

/// The id of the node that was made as the so-many-th.
fn id(s: &Stage, place: usize) -> Name {
    s.now().scene.nodes().in_order()[place].0.clone()
}

/// A scene with these nodes, and the node editor open over most of the window.
fn with(nodes: &[(&str, [f64; 2])], wires: &[[usize; 2]]) -> Stage {
    let mut s = Stage::new();
    for (kind, at) in nodes {
        s.window
            .desk()
            .run("add_node", [("type", (*kind).into()), ("at", (*at).into())]);
    }
    s.until(|n| n.scene.nodes().len() == nodes.len());
    for [from, to] in wires {
        let (from, to) = (id(&s, *from), id(&s, *to));
        s.window.desk().run(
            "link_nodes",
            [("nodes", Value::List([Value::Text(from), Value::Text(to)].into()))],
        );
    }
    s.until(|n| n.scene.wires().count() == wires.len());
    s.window.look().panel = Some(orrastra_core::Panel::Nodes);
    s.until(|_| true);
    s.click_on("Frame All");
    s.until(|_| true);
    s
}

#[test]
fn look() {
    let mut s = with(
        &[
            ("field_box", [0.0, 0.0]),
            ("field_transform", [150.0, 0.0]),
            ("field_to_mesh", [300.0, 0.0]),
            ("box_mesh", [0.0, 60.0]),
            ("value_position_set", [150.0, 60.0]),
            ("value_position", [0.0, 130.0]),
        ],
        &[[0, 1], [1, 2], [3, 4], [5, 4]],
    );
    s.size = [1920.0, 1400.0];
    let nodes = s
        .now()
        .scene
        .nodes()
        .in_order()
        .iter()
        .map(|n| Value::Text(n.0.clone()))
        .collect::<Vec<_>>();
    s.window
        .desk()
        .run("show_pictures", [("nodes", Value::List(nodes.into()))]);
    s.until(|_| true);
    s.click_on("Frame All");
    s.until(|_| true);
    let mut camera = Camera::new(&s);
    camera.save(&mut s, "cards");
}
