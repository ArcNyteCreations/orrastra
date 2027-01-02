// SPDX-License-Identifier: GPL-3.0-or-later
//! What a sculpt took on from another object stays when that one is deleted.

use orrastra_core::{Args, Edit, State, change, command};
use orrastra_field::Gauge;
use orrastra_jobs::Urgency;
use orrastra_nodes::{Data, with_tiles};
use orrastra_scene::{Scene, Value};

#[path = "../../nodes/tests/works/mod.rs"]
mod works;

use works::{Works, want};

fn go<const N: usize>(edit: &mut Edit, id: &str, all: [(&str, Value); N]) {
    let all: Args = all.into_iter().map(|(n, v)| (n.into(), v)).collect();
    let ready = command(id).unwrap().ready(&all);
    change(edit, id, &ready).unwrap_or_else(|e| panic!("{id}: {e:#}"));
}

/// How much higher the cube is than it was, at two places: under the one of the others, and under the other.
#[track_caller]
fn same(scene: &Scene, up: [f64; 2]) {
    let (_, cube) = scene
        .objects()
        .iter()
        .find(|(_, o)| o.label().is_some_and(|name| **name == *"Cube"))
        .unwrap();
    let node = cube.node().unwrap();
    let results = Works::new(4, 1 << 30, &[]).ask(scene, vec![want(node)], Urgency::View);
    let outcome = &results.all[&want(node)];
    let Some([Data::Field(shape)]) = outcome.data.as_deref() else {
        panic!("{:?}", outcome.wrong)
    };
    let gauge = Gauge::new(shape);
    for (x, up) in [-0.25, 0.25].into_iter().zip(up) {
        let met = gauge.probe().hit([x, 0.1, 3.0], [0.0, 0.0, -1.0], 6.0);
        let is = met.unwrap().at[2] - 0.5;
        assert!((is - up).abs() < 3e-4, "{is}, not {up}");
    }
}

/// The cube with two others over it, one on each side: 3 and 5 cm higher.
fn projected() -> Edit {
    let mut edit = Edit::new(State::default());
    for _ in 0..3 {
        go(&mut edit, "add_cube", []);
    }
    for (name, by) in [("Cube.001", [-0.5, 0.0, 0.03]), ("Cube.002", [0.5, 0.0, 0.05])] {
        go(&mut edit, "select", [("objects", name.into())]);
        go(&mut edit, "move", [("by", by.into())]);
    }
    let onto = [("object", "Cube".into()), ("onto", "Cube.001, Cube.002".into())];
    go(&mut edit, "sculpt_project", onto);
    edit
}

#[test]
fn what_a_sculpt_took_on_outlives_the_other_object() {
    // as a script does it: nothing was worked out before
    let mut edit = projected();
    go(&mut edit, "delete", [("objects", "Cube.001".into())]);
    same(&edit.state.scene, [0.03, 0.05]);
    // the other one is followed on
    go(&mut edit, "select", [("objects", "Cube.002".into())]);
    go(&mut edit, "move", [("by", [0.0, 0.0, 0.02].into())]);
    same(&edit.state.scene, [0.03, 0.07]);
    go(&mut edit, "delete", [("objects", "Cube.002".into())]);

    // saved, opened, and then the shape below is another
    let saved = Scene::read(&with_tiles(&edit.state.scene).write()).unwrap();
    let mut edit = Edit::new(State {
        scene: saved,
        ..State::default()
    });
    let nodes = edit.state.scene.nodes();
    let sculpt = nodes.iter().find(|(_, n)| *n.kind == *"sculpt_layer").unwrap().0;
    let below = edit.state.scene.wires_in(sculpt).find(|w| *w.into == *"field").unwrap();
    let below = below.from.clone();
    let wider = [
        ("node", Value::Text(below)),
        ("param", "size".into()),
        ("value", [1.0, 1.0, 1.002].into()),
    ];
    go(&mut edit, "set_node_param", wider);
    same(&edit.state.scene, [0.03, 0.07]);
}
