// SPDX-License-Identifier: GPL-3.0-or-later
//! Working on things that move: what a tool does shows at the frame the person is at, and nothing jumps at any other.

use orrastra_core::{Args, Edit, State, change, command};
use orrastra_nodes::{Time, places};
use orrastra_scene::{Matrix, Name, Object, Value};

const LAST: i64 = 24;

fn args<const N: usize>(all: [(&str, Value); N]) -> Args {
    all.into_iter().map(|(n, v)| (n.into(), v)).collect()
}

fn tried(edit: &mut Edit, frame: f64, id: &str, mut args: Args) -> Result<(), String> {
    args.0.set("frame", frame.into());
    let args = command(id).unwrap_or_else(|| panic!("no {id}")).ready(&args);
    let before = edit.state.clone();
    change(edit, id, &args).map_err(|e| {
        edit.state = before;
        format!("{e:#}")
    })
}

fn go(edit: &mut Edit, frame: f64, id: &str, args: Args) {
    tried(edit, frame, id, args).unwrap_or_else(|e| panic!("{id}: {e}"));
}

fn id(edit: &Edit, label: &str) -> Name {
    edit.state.scene.called(label).next().unwrap().clone()
}

fn object(edit: &Edit, label: &str) -> Object {
    Object::clone(edit.state.scene.objects().get(&id(edit, label)).unwrap())
}

/// Where a corner of an object's shape is at every frame: the shape's own steps count too.
fn corner(edit: &Edit, label: &str) -> Vec<[f64; 3]> {
    let (scene, id) = (&edit.state.scene, id(edit, label));
    let node = object(edit, label).node().cloned();
    let half = |frame: i64| {
        let time = Time {
            frame: frame as f64 / 2.0,
            fps: 24.0,
        };
        let world = places(scene, time).world(&id).unwrap();
        world.point(node.as_ref().map_or([0.0; 3], |node| in_shape(edit, node)))
    };
    (-6..=2 * LAST + 6).map(half).collect()
}

/// The corner of a Cube, through the steps that Apply put behind it.
fn in_shape(edit: &Edit, node: &Name) -> [f64; 3] {
    let scene = &edit.state.scene;
    let (mut now, mut all) = (node.clone(), Matrix::NONE);
    loop {
        let one = scene.nodes().get(&now).unwrap();
        let three = |s: &str| one.setting(s).and_then(Value::numbers::<3>).unwrap();
        if &*one.kind == "field_box" {
            let turn = Matrix {
                turn: orrastra_scene::turned(three("rotation")),
                at: three("center"),
            };
            return all.of(&turn).point(three("size").map(|x| x / 2.0));
        }
        let size = one.setting("scale").and_then(Value::number).unwrap();
        let turn = orrastra_scene::turned(three("rotate")).map(|r| r.map(|x| x * size));
        all = all.of(&Matrix {
            turn,
            at: three("translate"),
        });
        let before = scene.wires_in(&now).next().unwrap().from.clone();
        now = before;
    }
}

fn same(a: &[[f64; 3]], b: &[[f64; 3]], what: &str) {
    for (i, (a, b)) in a.iter().zip(b).enumerate() {
        let far = (0..3).map(|k| (a[k] - b[k]).abs()).fold(0.0, f64::max);
        assert!(far < 1e-5, "{what}: {far} away at frame {}", i as f64 / 2.0 - 3.0);
    }
}

/// A Cube that goes from here to there, turns about Z and grows, with an Empty that goes along.
fn moving() -> Edit {
    let mut edit = Edit::new(State::default());
    let of = |param: &str, value: Value| args([("object", "Cube".into()), ("param", param.into()), ("value", value)]);
    go(&mut edit, 0.0, "add_cube", args([]));
    go(&mut edit, 0.0, "insert_key", args([]));
    go(
        &mut edit,
        10.0,
        "set_object_param",
        of("location", [2.0, 1.0, 0.5].into()),
    );
    go(
        &mut edit,
        24.0,
        "set_object_param",
        of("rotation", [0.0, 0.0, 270.0].into()),
    );
    go(&mut edit, 24.0, "set_object_param", of("scale", [2.0, 2.0, 2.0].into()));
    go(&mut edit, 0.0, "add_empty", args([]));
    go(
        &mut edit,
        5.0,
        "parent",
        args([("objects", "Empty".into()), ("to", "Cube".into())]),
    );
    edit
}

#[test]
fn what_is_done_at_a_frame_becomes_a_key_there() {
    let mut edit = moving();
    let before = corner(&edit, "Cube");
    let bare = object(&edit, "Cube");
    go(
        &mut edit,
        10.0,
        "move",
        args([("objects", "Cube".into()), ("by", [0.0, 0.0, 3.0].into())]),
    );
    let after = corner(&edit, "Cube");
    assert!(
        (after[26][2] - before[26][2] - 3.0).abs() < 1e-9,
        "it is where it was put, at frame 10"
    );
    assert_eq!(after[6], before[6], "the key at 0 is as it was");
    assert_eq!(object(&edit, "Cube"), bare, "what is typed is left alone");
}

/// Layers lie over the keys: what the hand does has to show through them, or it is refused.
#[test]
fn a_change_under_a_layer_ends_where_it_was_put() {
    let mut base = moving();
    let cube = id(&base, "Cube");
    let action = object(&base, "Cube").action().unwrap().clone();
    let layers = |mode: &str, weight: f64| {
        let text = format!(
            r#"{{"format": {{"name": "orrastra-scene", "version": 2}}, "graph": {{"actions": {{"a": {{"layers": [{{"id": "l",
            "mode": "{mode}", "weight": {weight}, "channels": {{"location.x": [[0, 4.0, "linear"]], "delta_scale.x": [[0, 0.5, "linear"]]}}}}]}}}}}}}}"#
        );
        let scene = orrastra_scene::Scene::read(&text).unwrap();
        scene.actions().get("a").unwrap().all().get("layers").unwrap().clone()
    };
    let now = |edit: &Edit, frame: f64, setting: &str| {
        let scene = &edit.state.scene;
        let time = Time { frame, fps: 24.0 };
        let object =
            (orrastra_nodes::at(time).object)(scene, &cube, scene.objects().get(&cube).unwrap(), time).into_owned();
        object.setting(setting).and_then(Value::numbers::<3>).unwrap()
    };
    let of = |param: &str, value: Value| args([("object", "Cube".into()), ("param", param.into()), ("value", value)]);
    let bare = Object::clone(&object(&base, "Cube"));
    for (mode, weight) in [("add", 0.5), ("replace", 0.25), ("replace", 1.0)] {
        let mut all = base.state.scene.actions().get(&action).unwrap().all().clone();
        all.set("layers", layers(mode, weight));
        let text = format!(
            r#"{{"format": {{"name": "orrastra-scene", "version": 2}}, "graph": {{"actions": {{"a": {}}}}}}}"#,
            Value::Map(all).write_short()
        );
        let read = orrastra_scene::Scene::read(&text).unwrap();
        let new = orrastra_scene::Action::clone(read.actions().get("a").unwrap());
        base.scene().set_action(&action, Some(new));
        // with keys below the layer, and without any
        for (setting, to) in [("location", [7.0, 1.0, 2.0]), ("delta_scale", [3.0, 1.0, 2.0])] {
            let mut edit = Edit::new(base.state.clone());
            let did = tried(&mut edit, 5.0, "set_object_param", of(setting, to.into()));
            if weight == 1.0 {
                assert!(did.unwrap_err().contains("A layer takes the place"));
                continue;
            }
            did.unwrap();
            let is = now(&edit, 5.0, setting);
            assert!(
                (0..3).all(|i| (is[i] - to[i]).abs() < 1e-9),
                "{mode} {weight} {setting}: {is:?}"
            );
            // a key where there was none changes nothing
            go(
                &mut edit,
                5.0,
                "set_key",
                args([("object", "Cube".into()), ("param", setting.into())]),
            );
            let is = now(&edit, 5.0, setting);
            assert!(
                (0..3).all(|i| (is[i] - to[i]).abs() < 1e-9),
                "key: {mode} {weight} {setting}: {is:?}"
            );
        }
    }
    assert_eq!(object(&base, "Cube"), bare);
}

#[test]
fn a_new_origin_or_apply_moves_nothing_at_any_frame() {
    let on = |what: &str| args([("objects", "Cube".into()), ("bake_keys", (what == "bake").into())]);
    for id in [
        "apply_scale",
        "apply_rotation",
        "apply_rotation_scale",
        "apply_all",
        "to_deltas",
        "set_origin",
    ] {
        let mut edit = moving();
        let (cube, empty) = (corner(&edit, "Cube"), corner(&edit, "Empty"));
        let mut given = on("");
        if id == "set_origin" {
            given.0.set("at", [0.5, 0.0, 0.0].into());
        }
        // moving the keys along is enough where the origin stays; elsewhere it says so, and asks for one on each frame
        if let Err(why) = tried(&mut edit, 7.0, id, given.clone()) {
            assert!(["apply_all", "set_origin"].contains(&id), "{id}: {why}");
            assert!(
                why.contains("Cube has keys on its") && why.contains("A Key on Each Frame"),
                "{why}"
            );
            given.0.set("bake_keys", true.into());
            go(&mut edit, 7.0, id, given);
            // between two keys it is a hair off, so whole frames are looked at
            let whole = |all: &[[f64; 3]]| all.iter().skip(6).step_by(2).take(25).copied().collect::<Vec<_>>();
            same(&whole(&cube), &whole(&corner(&edit, "Cube")), id);
            same(&whole(&empty), &whole(&corner(&edit, "Empty")), id);
        } else {
            same(&cube, &corner(&edit, "Cube"), id);
            same(&empty, &corner(&edit, "Empty"), id);
        }
        if id == "apply_rotation_scale" {
            let time = Time { frame: 7.0, fps: 24.0 };
            let cube = self::id(&edit, "Cube");
            let now = places(&edit.state.scene, time).object(&cube).unwrap().transform();
            assert!(
                now.scale.iter().all(|x| (x - 1.0).abs() < 1e-9),
                "applied where the person is"
            );
        }
    }
}

#[test]
fn who_goes_by_whom_in_a_circle_is_refused_in_words() {
    let mut edit = moving();
    go(&mut edit, 0.0, "add_sphere", args([]));
    let to = |object: &str, to: &str| {
        args([
            ("object", object.into()),
            ("type", "track_to".into()),
            ("to", to.into()),
        ])
    };
    go(&mut edit, 0.0, "add_constraint", to("Sphere", "Empty"));
    let why = tried(&mut edit, 0.0, "add_constraint", to("Cube", "Sphere")).unwrap_err();
    assert_eq!(
        why,
        "Cube can't go by Sphere, which goes by it already: Sphere goes by Empty goes by Cube"
    );
    let parent = |object: &str, to: &str| args([("objects", object.into()), ("to", to.into())]);
    let why = tried(&mut edit, 0.0, "parent", parent("Cube", "Sphere")).unwrap_err();
    assert!(why.contains("Sphere goes by Empty goes by Cube"), "{why}");
    assert!(tried(&mut edit, 9.0, "parent_from_here", parent("Cube", "Sphere")).is_err());
}

#[test]
fn constraints_can_be_let_go_without_a_jump() {
    let mut edit = moving();
    go(&mut edit, 0.0, "add_sphere", args([]));
    go(
        &mut edit,
        0.0,
        "move",
        args([("objects", "Sphere".into()), ("by", [0.0, 3.0, 0.0].into())]),
    );
    let still = corner(&edit, "Empty")[20];
    let at = |edit: &Edit, frame: f64| {
        let time = Time { frame, fps: 24.0 };
        places(&edit.state.scene, time).frame(&id(edit, "Sphere")).unwrap().at
    };
    let before = at(&edit, 7.0);
    let of = [
        ("object", "Sphere".into()),
        ("type", "child_of".into()),
        ("to", "Cube".into()),
    ];
    go(&mut edit, 7.0, "add_constraint", args(of));
    let now = at(&edit, 7.0);
    assert!(
        (0..3).all(|k| (now[k] - before[k]).abs() < 1e-9),
        "it goes along from where it is"
    );
    let goes: Vec<_> = (0..=LAST).map(|f| at(&edit, f as f64)).collect();
    assert!((0..3).any(|k| (goes[0][k] - goes[24][k]).abs() > 0.5));
    // let go for good, every frame as it was
    let mut free = Edit::new(edit.state.clone());
    go(
        &mut free,
        7.0,
        "set_frames",
        args([("start", 0.into()), ("end", LAST.into())]),
    );
    go(
        &mut free,
        7.0,
        "apply_constraint",
        args([("object", "Sphere".into()), ("bake_keys", true.into())]),
    );
    assert!(object(&free, "Sphere").constraints().next().is_none());
    same(
        &goes,
        &(0..=LAST).map(|f| at(&free, f as f64)).collect::<Vec<_>>(),
        "each frame has a key",
    );
    // a parent that lets go on the way: before it as it was, after it still
    go(
        &mut edit,
        7.0,
        "clear_parent_from_here",
        args([("objects", "Empty".into())]),
    );
    let empty = corner(&edit, "Empty");
    assert_eq!(empty[20], empty[50], "still from frame 7 on");
    same(&[empty[20]], &[still], "let go where it was");
}

#[test]
fn keys_go_with_what_has_them() {
    let mut edit = moving();
    let before = corner(&edit, "Cube");
    go(&mut edit, 3.0, "duplicate", args([("objects", "Cube".into())]));
    same(&before, &corner(&edit, "Cube.001"), "a copy moves the same way");
    go(
        &mut edit,
        3.0,
        "move",
        args([("objects", "Cube.001".into()), ("by", [5.0, 0.0, 0.0].into())]),
    );
    same(&before, &corner(&edit, "Cube"), "and has keys of its own");
    go(&mut edit, 3.0, "shift_time", args([("by", 1.5.into())]));
    let later = corner(&edit, "Cube");
    same(&before[..40], &later[3..43], "all of it later, also between frames");
    go(&mut edit, 3.0, "delete", args([("objects", "Cube.001".into())]));
    assert_eq!(edit.state.scene.actions().len(), 1, "its keys went with it");
    // a node's number too
    let node = object(&edit, "Cube").node().cloned().unwrap();
    let key = |value: f64| {
        args([
            ("node", Value::Text(node.clone())),
            ("param", "corner_radius".into()),
            ("value", value.into()),
        ])
    };
    go(&mut edit, 0.0, "set_key", key(0.1));
    go(&mut edit, 8.0, "set_node_param", key(0.3));
    let at = |edit: &Edit, frame: f64| {
        let scene = &edit.state.scene;
        let (kind, node) = (
            orrastra_scene::kind("field_box").unwrap(),
            scene.nodes().get(&node).unwrap(),
        );
        let time = Time { frame, fps: 24.0 };
        orrastra_nodes::setting_at(scene, "", node, kind.setting("corner_radius").unwrap(), time, None).number()
    };
    assert_eq!([0.0, 4.0, 8.0].map(|f| at(&edit, f)), [Some(0.1), Some(0.2), Some(0.3)]);
    let why = tried(
        &mut edit,
        4.0,
        "set_key",
        args([("node", Value::Text(node.clone())), ("param", "nothing".into())]),
    );
    assert_eq!(why.unwrap_err(), "There is no setting nothing here");
}

/// Whatever way a setting is changed, a number of it that has keys gets one. Scripts call the numbers what the panel calls them.
#[test]
fn many_change_at_once_with_keys_or_without() {
    let mut edit = moving();
    go(&mut edit, 0.0, "add_cube", args([]));
    let (one, other) = (id(&edit, "Cube"), id(&edit, "Cube.001"));
    let both = || Value::List([Value::Text(one.clone()), Value::Text(other.clone())].into());
    let of = |object: Value, param: &str, value: Value, how: &str| {
        args([
            ("object", object),
            ("param", param.into()),
            ("value", value),
            ("how", how.into()),
        ])
    };
    let at = |edit: &Edit, id: &Name, frame: f64| {
        let time = Time { frame, fps: 24.0 };
        places(&edit.state.scene, time).world(id).unwrap().at
    };
    let before = [at(&edit, &one, 0.0), at(&edit, &other, 0.0)];
    go(
        &mut edit,
        10.0,
        "set_object_param",
        of(both(), "location.z", 1.0.into(), "add"),
    );
    assert_eq!(at(&edit, &one, 10.0), [2.0, 1.0, 1.5]);
    assert_eq!(at(&edit, &one, 0.0), before[0], "its key at 0 is as it was");
    assert_eq!(
        at(&edit, &other, 0.0)[2],
        before[1][2] + 1.0,
        "it has no keys and gets none"
    );

    // a turn is written with W first, and so its first number is W
    let turn = |edit: &Edit, frame: f64| {
        let time = Time { frame, fps: 24.0 };
        let object = object(edit, "Cube.001");
        let now = (orrastra_nodes::at(time).object)(&edit.state.scene, &other, &object, time);
        now.setting("rotation_quaternion").unwrap().numbers::<4>().unwrap()
    };
    let other_one = || Value::Text(other.clone());
    go(
        &mut edit,
        0.0,
        "set_object_param",
        of(other_one(), "rotation_mode", "QUATERNION".into(), "set"),
    );
    for (frame, x) in [(0.0, 0.0), (10.0, 0.5)] {
        let key = args([
            ("object", other_one()),
            ("param", "rotation_quaternion.x".into()),
            ("value", x.into()),
        ]);
        go(&mut edit, frame, "set_key", key);
    }
    assert_eq!(turn(&edit, 0.0), [1.0, 0.0, 0.0, 0.0]);
    assert_eq!(turn(&edit, 10.0), [1.0, 0.5, 0.0, 0.0]);
    let mode = of(other_one(), "rotation_mode", "XYZ".into(), "set");
    let no = tried(&mut edit, 0.0, "set_object_param", mode).unwrap_err();
    assert!(no.contains("keys on its rotation"), "{no}");

    // a constraint's settings go the same way
    let limit = args([("object", other_one()), ("type", "limit_location".into())]);
    go(&mut edit, 0.0, "add_constraint", limit);
    let constraint = object(&edit, "Cube.001").constraints().next().unwrap().id().to_string();
    let influence = format!("constraints.{constraint}.influence");
    go(
        &mut edit,
        0.0,
        "set_object_param",
        of(other_one(), &influence, 0.5.into(), "times"),
    );
    let now = object(&edit, "Cube.001").constraints().next().unwrap();
    assert_eq!(now.setting("influence"), Some(&Value::Real(0.5)));

    // a lock holds, for keys too
    let lock = args([("object", Value::Text(one.clone())), ("param", "location".into())]);
    go(&mut edit, 0.0, "lock_object_param", lock);
    let key = args([
        ("object", Value::Text(one.clone())),
        ("param", "location.x".into()),
        ("value", 9.0.into()),
    ]);
    let no = tried(&mut edit, 5.0, "set_key", key).unwrap_err();
    assert!(no.contains("locked"), "{no}");
}

/// What stands still and is not what was typed under the keys has to be kept too.
#[test]
fn baking_keeps_a_turn_that_stands_still() {
    let mut edit = Edit::new(State::default());
    go(&mut edit, 0.0, "add_cube", args([]));
    go(&mut edit, 0.0, "insert_key", args([]));
    let turn = args([
        ("object", "Cube".into()),
        ("param", "rotation".into()),
        ("value", [0.0, 0.0, 60.0].into()),
    ]);
    go(&mut edit, 0.0, "set_object_param", turn);
    let before = corner(&edit, "Cube");
    go(&mut edit, 0.0, "bake_motion", args([]));
    same(&before, &corner(&edit, "Cube"), "baked");
}

/// An expression is typed with names and kept with ids, so a new name changes nothing. Taken away, the number stays.
#[test]
fn an_expression_follows_what_it_names() {
    let mut edit = Edit::new(State::default());
    for (tool, name) in [("add_cube", "Table"), ("add_empty", "Lamp")] {
        go(&mut edit, 0.0, tool, args([]));
        let added = edit.state.picked[0].clone();
        go(
            &mut edit,
            0.0,
            "set_object_param",
            args([
                ("object", Value::Text(added)),
                ("param", "label".into()),
                ("value", name.into()),
            ]),
        );
    }
    let says = |object: &str, param: &str, text: &str| {
        args([
            ("object", object.into()),
            ("param", param.into()),
            ("text", text.into()),
        ])
    };
    let x = |edit: &Edit, frame: f64| {
        let scene = &edit.state.scene;
        places(scene, Time { frame, fps: 24.0 })
            .world(&id(edit, "Lamp"))
            .unwrap()
            .at[0]
    };
    let lamp = id(&edit, "Lamp");
    let on_lamp = |param: &str, text: &str| says(&lamp, param, text);
    let to = |edit: &mut Edit, object: &str, param: &str, value: f64| {
        let object = id(edit, object);
        let args = args([
            ("object", Value::Text(object)),
            ("param", param.into()),
            ("value", value.into()),
        ]);
        tried(edit, 0.0, "set_object_param", args)
    };
    go(
        &mut edit,
        0.0,
        "set_expression",
        on_lamp("location.x", "=ch(\"Table.location.y\") + F"),
    );
    to(&mut edit, "Table", "location.y", 3.0).unwrap();
    assert_eq!([x(&edit, 0.0), x(&edit, 10.0)], [3.0, 13.0]);
    let table = id(&edit, "Table");
    go(
        &mut edit,
        0.0,
        "set_object_param",
        args([
            ("object", Value::Text(table.clone())),
            ("param", "label".into()),
            ("value", "Desk".into()),
        ]),
    );
    assert_eq!(x(&edit, 10.0), 13.0);
    let kept = object(&edit, "Lamp")
        .all()
        .map("expr")
        .unwrap()
        .text("location.x")
        .unwrap()
        .clone();
    let read = orrastra_core::with_labels(&edit.state.scene, None, &kept);
    assert_eq!(read, "ch(\"Desk.location.y\") + F");

    // the number it is on takes nothing else, its neighbors do
    assert!(
        to(&mut edit, "Lamp", "location.x", 5.0)
            .unwrap_err()
            .contains("expression")
    );
    to(&mut edit, "Lamp", "location.y", 5.0).unwrap();
    // what can't be is refused, and nothing is changed
    let before = edit.state.scene.clone();
    for (param, text, why) in [
        ("location.z", "ch(\"Table.location.y\")", "Table"),
        ("location.z", "ch(\"Desk.nothing.y\")", "nothing"),
        ("location.z", "ch(\"Desk.location\")", "several"),
        ("location.z", "2 +", "missing"),
        ("location.z", "ch(\"Lamp.location.z\")", "itself"),
        ("rotation_mode", "F", "can't"),
    ] {
        let said = tried(&mut edit, 0.0, "set_expression", on_lamp(param, text)).unwrap_err();
        assert!(said.contains(why), "{text}: {said}");
    }
    assert_eq!(before.objects().get(&lamp), edit.state.scene.objects().get(&lamp));
    let round = says(&table, "location.y", "ch(\"Lamp.location.x\")");
    assert!(
        tried(&mut edit, 0.0, "set_expression", round)
            .unwrap_err()
            .contains("itself")
    );

    go(&mut edit, 7.0, "set_expression", on_lamp("location.x", ""));
    assert_eq!([x(&edit, 0.0), x(&edit, 10.0)], [10.0, 10.0]);
    assert!(object(&edit, "Lamp").all().get("expr").is_none());
}

/// A key on each frame is none at all when nothing moves. The record of the keys goes then, and the object names none.
#[test]
fn keys_that_are_baked_away_leave_no_name() {
    let mut edit = Edit::new(State::default());
    go(&mut edit, 0.0, "add_cube", args([]));
    // a curve held at one value: moving its keys along can't make it another
    let held = args([
        ("object", "Cube".into()),
        ("param", "location.x".into()),
        (
            "keys",
            r#"{"keys": [[0, 0, "linear"], [10, 5, "linear"]], "modifiers": [{"type": "limits", "min": 3, "max": 3}]}"#
                .into(),
        ),
    ]);
    go(&mut edit, 0.0, "set_channel", held);
    let before = corner(&edit, "Cube");
    let origin = args([("at", [1.0, 0.0, 0.0].into()), ("bake_keys", true.into())]);
    go(&mut edit, 5.0, "set_origin", origin);
    same(&before, &corner(&edit, "Cube"), "origin moved");
    assert_eq!(object(&edit, "Cube").action(), None);
    assert_eq!(edit.state.scene.actions().len(), 0);
}

/// Trailing trails something that trails: the second one asks for frames the first has to know too. Far enough from the start
/// that ended the program.
#[test]
fn rules_that_trail_can_stand_behind_each_other() {
    let mut edit = moving();
    go(&mut edit, 0.0, "add_sphere", args([]));
    go(
        &mut edit,
        0.0,
        "parent",
        args([("objects", "Sphere".into()), ("to", "Cube".into())]),
    );
    for kind in ["lag", "spring", "lag"] {
        let of = [
            ("object", "Sphere".into()),
            ("type", kind.into()),
            ("to", "Cube".into()),
        ];
        go(&mut edit, 0.0, "add_constraint", args(of));
        let sphere = id(&edit, "Sphere");
        let mut played = places(&edit.state.scene, Time::default());
        for frame in 0..=400 {
            played.go_to(f64::from(frame));
            let at = played.frame(&sphere).unwrap().at;
            if frame % 80 == 0 {
                let time = Time {
                    frame: f64::from(frame),
                    fps: 24.0,
                };
                let jumped = places(&edit.state.scene, time).frame(&sphere).unwrap().at;
                assert_eq!(jumped, at, "frame {frame}, after another {kind}");
            }
        }
    }
}

/// Playing went on with a trail begun under the settings of earlier frames, so a frame that was jumped to was another one.
#[test]
fn a_trail_whose_settings_have_keys_is_the_same_played_or_jumped_to() {
    for kind in ["lag", "spring"] {
        let mut edit = moving();
        go(&mut edit, 0.0, "add_sphere", args([]));
        let to = [
            ("object", "Sphere".into()),
            ("type", "copy_location".into()),
            ("to", "Cube".into()),
        ];
        go(&mut edit, 0.0, "add_constraint", args(to));
        let trails = [("object", "Sphere".into()), ("type", kind.into())];
        go(&mut edit, 0.0, "add_constraint", args(trails));
        let rule = object(&edit, "Sphere").constraints().nth(1).unwrap().id().to_owned();
        for (frame, frames) in [(0.0, 60.0), (24.0, 3.0)] {
            let key = [
                ("object", "Sphere".into()),
                ("param", format!("constraints.{rule}.frames").as_str().into()),
                ("value", frames.into()),
            ];
            go(&mut edit, frame, "set_key", args(key));
        }
        let sphere = id(&edit, "Sphere");
        let mut played = places(&edit.state.scene, Time::default());
        for frame in 0..=LAST {
            let time = Time {
                frame: frame as f64,
                fps: 24.0,
            };
            played.go_to(time.frame);
            let at = played.frame(&sphere).unwrap().at;
            let jumped = places(&edit.state.scene, time).frame(&sphere).unwrap().at;
            assert_eq!(at, jumped, "{kind}, frame {frame}");
        }
    }
}

/// Each spring asked anew for all the frames of the one above it: half a minute in this build, and now less than a second.
#[test]
fn slow_springs_in_a_row_are_quick_far_from_the_start() {
    let mut edit = moving();
    let mut above = id(&edit, "Cube");
    for _ in 0..3 {
        go(&mut edit, 0.0, "add_sphere", args([]));
        let one = edit.state.active.clone().unwrap();
        let name = |id: &Name| Value::Text(id.clone());
        go(
            &mut edit,
            0.0,
            "parent",
            args([("objects", name(&one)), ("to", name(&above))]),
        );
        go(
            &mut edit,
            0.0,
            "add_constraint",
            args([("object", name(&one)), ("type", "spring".into())]),
        );
        let rule = edit
            .state
            .scene
            .objects()
            .get(&one)
            .unwrap()
            .constraints()
            .next()
            .unwrap();
        let rule = rule.id().to_owned();
        for (setting, value) in [("frames", 100.0), ("damping", 0.05)] {
            let set = [
                ("object", name(&one)),
                ("param", format!("constraints.{rule}.{setting}").as_str().into()),
                ("value", value.into()),
            ];
            go(&mut edit, 0.0, "set_object_param", args(set));
        }
        above = one;
    }
    let began = std::time::Instant::now();
    let time = Time {
        frame: 8000.0,
        fps: 24.0,
    };
    assert!(places(&edit.state.scene, time).frame(&above).is_some());
    let took = began.elapsed();
    assert!(took.as_secs() < 10, "{took:?}");
}

/// Each frame has a trail of its own then, and all of them were kept: 750 MB for this one object.
#[test]
fn a_trail_whose_settings_have_keys_takes_little_memory() {
    let mut edit = moving();
    let cube = || ("object", "Cube".into());
    go(
        &mut edit,
        0.0,
        "add_constraint",
        args([cube(), ("type", "spring".into())]),
    );
    let rule = object(&edit, "Cube").constraints().next().unwrap().id().to_owned();
    let setting = |name: &str| ("param", format!("constraints.{rule}.{name}").as_str().into());
    let damping = args([cube(), setting("damping"), ("value", 0.1.into())]);
    go(&mut edit, 0.0, "set_object_param", damping);
    for (frame, frames) in [(0.0, 100.0), (3000.0, 60.0)] {
        let key = args([cube(), setting("frames"), ("value", frames.into())]);
        go(&mut edit, frame, "set_key", key);
    }
    let cube = id(&edit, "Cube");
    let mut played = places(&edit.state.scene, Time::default());
    for frame in 0..=3000 {
        played.go_to(f64::from(frame));
        played.frame(&cube).unwrap();
    }
    // the most this program ever had, with the other tests: only Linux says it without more ado
    if let Ok(says) = std::fs::read_to_string("/proc/self/status") {
        let most = says.lines().find_map(|line| line.strip_prefix("VmHWM:")).unwrap();
        let most: u64 = most.split_whitespace().next().unwrap().parse().unwrap();
        assert!(most < 300 << 10, "{} MB", most >> 10);
    }
}
