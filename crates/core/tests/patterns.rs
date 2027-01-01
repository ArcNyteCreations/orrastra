// SPDX-License-Identifier: GPL-3.0-or-later
//! The commands that repeat steps: where the copies are in the world, what becomes of them when the list of steps changes, and that
//! single ones are left out, changed and brought back. Looked at on the shape itself.

use std::sync::Arc;

use orrastra_core::{Args, Edit, State, change, command};
use orrastra_field::{Face, Gauge, Handle, HandleKind, Shape, Which};
use orrastra_nodes::{Anchor, Data};
use orrastra_scene::{Name, Value};

#[path = "../../nodes/tests/works/mod.rs"]
mod works;

use works::{Works, want};

fn go(edit: &mut Edit, id: &str, all: &[(&str, Value)]) {
    let args: Args = all.iter().map(|(n, v)| (Name::from(*n), v.clone())).collect();
    if let Err(e) = change(edit, id, &command(id).unwrap().ready(&args)) {
        panic!("{id}: {e:#}");
    }
}

fn refused(edit: &Edit, id: &str, all: &[(&str, Value)]) -> String {
    let args: Args = all.iter().map(|(n, v)| (Name::from(*n), v.clone())).collect();
    let mut edit = Edit::new(edit.state.clone());
    let changed = change(&mut edit, id, &command(id).unwrap().ready(&args));
    format!("{:#}", changed.expect_err("this can't be done"))
}

/// Its upper face, as a click on it gives it, 20 cm beside its middle.
fn top(object: &Name, step: &Name) -> Anchor {
    Anchor {
        object: Some(object.clone()),
        handle: Handle {
            kind: HandleKind::Face,
            of: vec![Face {
                by: (&**step).into(),
                solid: 0,
                side: "+z".into(),
                copies: vec![],
            }],
        },
        on: 0,
        rest: [-0.2, 0.0, 0.5],
        at: [-0.2, 0.0, 0.5],
        axes: Some([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]),
        out: Some([0.0, 0.0, 1.0]),
    }
}

/// A cube of 2 m, which is one of 1 m made twice as large, with a round hole in its top: 20 cm wide, 30 cm deep, at X -60 cm.
fn part() -> Edit {
    let mut edit = Edit::new(State::default());
    go(&mut edit, "add_object", &[("type", "field_box".into())]);
    let object = edit.state.active.clone().unwrap();
    let step = edit.object(&object).unwrap().node().unwrap().clone();
    let one = [
        ("node", Value::Text(step.clone())),
        ("param", "size".into()),
        ("value", [1.0; 3].into()),
    ];
    go(&mut edit, "set_node_param", &one);
    for (param, value) in [("scale", [2.0; 3]), ("location", [0.0; 3])] {
        let object = ("object", Value::Text(object.clone()));
        go(
            &mut edit,
            "set_object_param",
            &[object, ("param", param.into()), ("value", value.into())],
        );
    }
    hole(&mut edit, &object, &step, -0.6, 0.0);
    edit
}

fn hole(edit: &mut Edit, object: &Name, step: &Name, x: f64, y: f64) {
    let hole = [
        ("objects", Value::Text(object.clone())),
        ("shape", "circle".into()),
        ("size", [0.2, 0.2].into()),
        ("depth", 0.3.into()),
        ("location", [x, y, 1.0].into()),
        ("on", Value::List([top(object, step).write()].into())),
    ];
    go(edit, "draw_cut", &hole);
}

fn shape(edit: &Edit, object: &Name) -> Arc<Shape> {
    let step = last(edit, object);
    let results = Works::new(2, 1 << 30, &[]).work(&edit.state.scene, [&*step]);
    let outcome = &results.all[&want(&step)];
    assert!(outcome.wrong.is_none(), "{:?}", outcome.wrong);
    match &outcome.data.as_ref().unwrap()[0] {
        Data::Field(shape) => shape.clone(),
        _ => panic!("no shape"),
    }
}

/// How deep the part is there under its top, in centimeters of the world.
fn deep(edit: &Edit, object: &Name, all: &[[f64; 2]]) -> Vec<i64> {
    let gauge = Gauge::new(&shape(edit, object));
    let one = |[x, y]: &[f64; 2]| {
        let from = [x / 2.0, y / 2.0, 1.0];
        let met = gauge.probe().crossings(from, [0.0, 0.0, -1.0], 3.0, 1e-7);
        (200.0 * (met[0] - 0.5)).round() as i64
    };
    all.iter().map(one).collect()
}

fn kinds(edit: &Edit, object: &Name) -> Vec<String> {
    let steps = orrastra_core::Steps::of(&edit.state.scene, &last(edit, object));
    let of = |r: &orrastra_core::StepRow| edit.state.scene.nodes().get(&r.id).unwrap().kind.to_string();
    steps.rows.iter().map(of).collect()
}

fn last(edit: &Edit, object: &Name) -> Name {
    edit.object(object).unwrap().node().unwrap().clone()
}

fn active(edit: &Edit) -> Name {
    edit.state.active.clone().unwrap()
}

const ROW: [[f64; 2]; 4] = [[-0.6, 0.0], [-0.2, 0.0], [0.2, 0.0], [0.6, 0.0]];

fn row_of(edit: &mut Edit, count: i64) -> Name {
    go(edit, "pattern", &[("count", count.into()), ("spacing", 0.4.into())]);
    edit.state.nodes[0].clone()
}

/// What is picked by a click on the floor of this copy.
fn click(edit: &mut Edit, of: &Name, copy: i64) {
    let mut face = top(&active(edit), of);
    face.handle.of[0].copies = vec![((&**of).into(), Which::Copy(copy))];
    edit.state.parts = [face].into();
}

#[test]
fn rows_and_rings_are_as_large_as_they_say_in_the_world() {
    let mut edit = part();
    let object = active(&edit);
    let before = edit.state.clone();
    let row = row_of(&mut edit, 3);
    assert_eq!(deep(&edit, &object, &ROW), [30, 30, 30, 0]);
    // a pattern of it repeats the first as well
    let across = [("count", 2.into()), ("spacing", 0.5.into()), ("turn", 90.0.into())];
    go(&mut edit, "pattern", &across);
    assert_eq!(kinds(&edit, &object), ["field_box", "cut", "pattern", "pattern"]);
    assert_eq!(deep(&edit, &object, &ROW.map(|[x, _]| [x, 0.5])), [30, 30, 30, 0]);
    assert_ne!(edit.state.nodes[0], row);

    // a ring goes round the middle of the face, or round where it is told to
    let mut edit = Edit::new(before.clone());
    let first = edit.state.clone();
    go(&mut edit, "pattern", &[("layout", "ring".into()), ("count", 4.into())]);
    let round = [[0.0, -0.6], [0.6, 0.0], [0.0, 0.6], [0.0, 0.0]];
    assert_eq!(deep(&edit, &object, &round), [30, 30, 30, 0]);
    let mut edit = Edit::new(first);
    let there = [
        ("layout", "ring".into()),
        ("count", 2.into()),
        ("location", [-0.4, 0.2, 1.0].into()),
    ];
    go(&mut edit, "pattern", &there);
    assert_eq!(deep(&edit, &object, &[[-0.2, 0.4], [0.6, 0.0]]), [30, 0]);
    // by the hand, in the world: the next copy, and the middle of a ring
    edit.state = before.clone();
    go(&mut edit, "pattern", &[("by", [0.4, 0.0, 0.0].into())]);
    assert_eq!(deep(&edit, &object, &ROW), [30, 30, 30, 0]);
    edit.state = before;
    go(
        &mut edit,
        "pattern",
        &[
            ("by", [0.2, 0.2, 0.0].into()),
            ("layout", "ring".into()),
            ("count", 2.into()),
        ],
    );
    assert_eq!(deep(&edit, &object, &[[-0.2, 0.4], [0.6, 0.0]]), [30, 0]);
}

#[test]
fn a_mirror_or_a_later_cut_stays_behind_the_pattern_it_needs() {
    let mut edit = part();
    let object = active(&edit);
    let cut = edit.state.nodes[0].clone();
    go(&mut edit, "add_step", &[("type", "field_mirror".into())]);
    go(
        &mut edit,
        "pattern",
        &[
            ("nodes", Value::Text(cut.clone())),
            ("count", 2.into()),
            ("spacing", 0.4.into()),
        ],
    );
    assert_eq!(kinds(&edit, &object), ["field_box", "cut", "pattern", "field_mirror"]);
    // and the step can't go behind its own pattern
    let after = ("after", Value::Text(edit.state.nodes[0].clone()));
    let why = refused(&edit, "move_steps", &[("nodes", Value::Text(cut)), after]);
    assert!(why.contains("has to come after"), "{why}");
    // what changes the whole shape isn't repeated
    let why = refused(&edit, "pattern", &[("nodes", Value::Text(last(&edit, &object)))]);
    assert!(why.contains("whole shape"), "{why}");
}

#[test]
fn single_copies_are_left_out_changed_and_brought_back() {
    let mut edit = part();
    let object = active(&edit);
    let row = row_of(&mut edit, 3);
    click(&mut edit, &row, 1);
    go(&mut edit, "leave_out_copies", &[]);
    assert!(edit.state.parts.is_empty(), "what is gone isn't picked any more");
    click(&mut edit, &row, 2);
    // what isn't said stays as it is, and the form begins with what there is
    go(&mut edit, "change_copies", &[("y", 0.3.into())]);
    click(&mut edit, &row, 2);
    go(&mut edit, "change_copies", &[("deeper", 0.2.into())]);
    click(&mut edit, &row, 2);
    let now = orrastra_core::copies_now(&edit.state);
    let now = ["x", "y", "size", "deeper"].map(|id| now.get(id).and_then(Value::number).unwrap());
    assert_eq!(now, [0.0, 0.3, 1.0, 0.2]);
    let moved = [ROW[0], ROW[1], ROW[2], [0.2, 0.3], ROW[3]];
    assert_eq!(deep(&edit, &object, &moved), [30, 0, 0, 50, 0]);
    // more of them: each keeps what it was given
    let count = [
        ("node", Value::Text(row.clone())),
        ("param", "count".into()),
        ("value", 4.into()),
    ];
    go(&mut edit, "set_node_param", &count);
    assert_eq!(deep(&edit, &object, &moved), [30, 0, 0, 50, 30]);

    go(&mut edit, "bring_back_copies", &[("copies", "1".into())]);
    assert_eq!(deep(&edit, &object, &moved), [30, 30, 0, 50, 30]);
    go(&mut edit, "bring_back_copies", &[]);
    assert_eq!(deep(&edit, &object, &moved), [30, 30, 30, 0, 30]);
    let why = refused(&edit, "bring_back_copies", &[]);
    assert!(why.contains("left out or changed"), "{why}");
    let why = refused(&edit, "leave_out_copies", &[("copies", "0".into())]);
    assert!(why.contains("the step itself"), "{why}");
    // one copy is taken away, not the step with all of them
    click(&mut edit, &row, 1);
    go(&mut edit, "remove_parts", &[]);
    assert_eq!(kinds(&edit, &object), ["field_box", "cut", "pattern"]);
    assert_eq!(deep(&edit, &object, &ROW), [30, 0, 30, 30]);
}

#[test]
fn a_pattern_goes_where_its_steps_go() {
    let mut edit = part();
    let object = active(&edit);
    let cut = edit.state.nodes[0].clone();
    let row = row_of(&mut edit, 3);
    let second = [ROW[0], ROW[1], [-0.6, 0.5], [-0.2, 0.5]];

    // the object again is a shape of its own: what changes there changes nothing here
    go(&mut edit, "duplicate", &[("objects", Value::Text(object.clone()))]);
    let twin = active(&edit);
    let own = last(&edit, &twin);
    assert_ne!(own, row);
    let named = edit.node(&own).unwrap().setting("steps").unwrap().write_short();
    assert!(!named.contains(&*cut), "{named}");
    assert_eq!(deep(&edit, &twin, &ROW), [30, 30, 30, 0]);

    // both steps for another object, and once more here
    go(&mut edit, "add_object", &[("type", "field_box".into())]);
    let other = active(&edit);
    let steps = Value::List([Value::Text(cut.clone()), Value::Text(row.clone())].into());
    let only = [
        ("nodes", Value::Text(row.clone())),
        ("object", Value::Text(object.clone())),
        ("objects", Value::Text(other.clone())),
    ];
    let why = refused(&edit, "copy_steps", &only);
    assert!(why.contains("Pick both"), "{why}");
    let to = [
        ("nodes", steps.clone()),
        ("object", Value::Text(object.clone())),
        ("objects", Value::Text(other.clone())),
    ];
    go(&mut edit, "copy_steps", &to);
    assert_eq!(kinds(&edit, &other), ["field_box", "cut", "pattern"]);
    let own = last(&edit, &other);
    let named = edit.node(&own).unwrap().setting("steps").unwrap().write_short();
    assert!(!named.contains(&*cut), "{named}");
    shape(&edit, &other);

    // in an asset the steps are called otherwise
    let all = edit.state.scene.steps(&row, 9);
    let all = Value::List(all.into_iter().map(Value::Text).collect());
    let mut asset = Edit::new(edit.state.clone());
    go(&mut asset, "group_nodes", &[("nodes", all)]);
    go(&mut asset, "create_asset", &[("name", "Drilled".into())]);
    assert_eq!(deep(&asset, &object, &ROW), [30, 30, 30, 0]);

    // a step of two that are repeated goes, and the other stays
    go(&mut edit, "select", &[("objects", Value::Text(object.clone()))]);
    go(&mut edit, "delete_steps", &[("nodes", Value::Text(row.clone()))]);
    let first = edit.state.scene.nodes().iter().find(|(_, n)| *n.kind == *"field_box");
    let first = first.unwrap().0.clone();
    hole(&mut edit, &object, &first, -0.6, 0.5);
    let both = Value::List([Value::Text(cut.clone()), Value::Text(edit.state.nodes[0].clone())].into());
    let two = [("nodes", both), ("count", 2.into()), ("spacing", 0.4.into())];
    go(&mut edit, "pattern", &two);
    assert_eq!(deep(&edit, &object, &second), [30; 4]);
    let mut less = Edit::new(edit.state.clone());
    go(&mut less, "delete_steps", &[("nodes", Value::Text(cut.clone()))]);
    assert_eq!(kinds(&less, &object), ["field_box", "cut", "pattern"]);
    assert_eq!(deep(&less, &object, &second), [0, 0, 30, 30]);
    // with the last of them the pattern goes too, and on the canvas it stays and does nothing
    let left = less
        .state
        .scene
        .nodes()
        .iter()
        .find(|(id, n)| *n.kind == *"cut" && is_of(&less, &object, id));
    let left = Value::Text(left.unwrap().0.clone());
    let mut canvas = Edit::new(less.state.clone());
    go(&mut less, "delete_steps", &[("nodes", left.clone())]);
    assert_eq!(kinds(&less, &object), ["field_box"]);
    go(&mut canvas, "dissolve_nodes", &[("nodes", left)]);
    shape(&canvas, &object);
}

/// Whether it is a step of this object.
fn is_of(edit: &Edit, object: &Name, id: &Name) -> bool {
    orrastra_core::Steps::of(&edit.state.scene, &last(edit, object))
        .rows
        .iter()
        .any(|r| r.id == *id)
}
