// SPDX-License-Identifier: GPL-3.0-or-later
//! What a person does to a scene: it is done once, can be undone, and never keeps the window waiting.

use std::sync::Arc;
use std::time::{Duration, Instant};

use orrastra_core::{
    Args, Ask, Camera, Desk, Drag, Edit, Pointer, Run, State, Tool, Where, change, command, commands, search,
};
use orrastra_scene::{Map, Name, Scene, Value};

fn args<const N: usize>(all: [(&str, Value); N]) -> Args {
    all.into_iter().map(|(n, v)| (n.into(), v)).collect()
}

/// Waits until the desk has done what it was asked.
fn until(desk: &Desk, what: impl Fn(&State) -> bool) -> Arc<State> {
    let began = Instant::now();
    loop {
        let now = desk.now();
        if what(&now) {
            return now;
        }
        assert!(
            began.elapsed() < Duration::from_secs(20),
            "it never came; notice: {:?}",
            desk.notice()
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn center(state: &State, node: &str) -> [f64; 3] {
    let node = state.scene.nodes().get(node).expect("it is there");
    node.setting("center").and_then(Value::numbers).unwrap()
}

/// Everything a change is asked with, enough to run each command once.
fn some_of_each() -> Vec<(&'static str, Args)> {
    vec![
        ("add_cube", args([])),
        ("add_cylinder", args([])),
        ("move", args([("by", [1.0, 0.0, 0.5].into())])),
        ("rotate", args([("by", [0.0, 0.0, 45.0].into())])),
        ("rename", args([("label", "Pipe".into())])),
        ("duplicate", args([])),
        ("select", args([("nodes", "field_box1,field_cylinder1".into())])),
        ("cut", args([])),
        ("move", args([("by", [0.0, 2.0, 0.0].into())])),
        ("add_sphere", args([])),
        ("add_cone", args([])),
        ("add_torus", args([])),
        ("add_capsule", args([])),
        ("add_node", args([("type", "field_boolean".into())])),
        (
            "connect",
            args([
                ("source", "field_sphere1".into()),
                ("output", "field".into()),
                ("target", "field_boolean2".into()),
                ("input", "a".into()),
            ]),
        ),
        (
            "disconnect",
            args([("target", "field_boolean2".into()), ("input", "a".into())]),
        ),
        (
            "set_node_param",
            args([
                ("node", "field_box1".into()),
                ("param", "size".into()),
                ("value", [2.0, 1.0, 1.0].into()),
            ]),
        ),
        ("move_nodes", args([("by", [10.0, 0.0, 0.0].into())])),
        ("select", args([("nodes", "field_torus1".into())])),
        ("hide", args([])),
        ("show_all", args([])),
        ("toggle_view", args([])),
        ("toggle_render", args([])),
        ("select_all", args([])),
        ("select_none", args([])),
        ("select", args([("nodes", "field_cone1,field_torus1".into())])),
        ("join", args([])),
        ("delete_nodes", args([])),
    ]
}

/// What a journal after a crash, scripts and recorded sessions rest on: a command is data, and gives the same again.
#[test]
fn commands_can_be_written_down_and_done_again() {
    let mut first = Edit::new(State::default());
    let mut journal = String::new();
    let all = some_of_each();
    for (id, args) in &all {
        change(&mut first, id, args).unwrap_or_else(|e| panic!("{id}: {e:#}"));
        let line = [
            ("id".into(), Value::from(*id)),
            ("args".into(), Value::Map(args.0.clone())),
        ];
        journal += &(Value::Map(line.into_iter().collect()).write_short() + "\n");
    }
    let mut second = Edit::new(State::default());
    for line in journal.lines() {
        let Value::Map(line) = Value::read(line).unwrap() else {
            panic!()
        };
        change(
            &mut second,
            line.text("id").unwrap(),
            &Args(line.map("args").unwrap().clone()),
        )
        .unwrap();
    }
    assert_eq!(first.state.scene.write(), second.state.scene.write());
    assert_eq!(first.state.picked, second.state.picked);
    for c in commands().iter().filter(|c| matches!(c.run, Run::Change(_))) {
        assert!(all.iter().any(|(id, _)| *id == c.id), "{} is not in this test", c.id);
    }
}

/// What a person counts on around joined shapes, and a script around names.
#[test]
fn commands_do_just_what_they_were_given() {
    let mut edit = Edit::new(State::default());
    let mut go = |id: &str, a: Args| {
        change(&mut edit, id, &a).unwrap_or_else(|e| panic!("{id}: {e:#}"));
        edit.state.clone()
    };
    for _ in 0..4 {
        go("add_cube", args([]));
    }
    let all = go("select", args([("nodes", "field_box1,field_box2".into())]));
    assert_eq!(all.picked.len(), 2);
    // No names is no nodes, not what is picked.
    let same = go("delete_nodes", args([("nodes", Value::List([].into()))]));
    assert_eq!(same.scene.nodes().len(), 4);
    go("join", args([]));
    go("select", args([("nodes", "field_box3,field_box4".into())]));
    go("join", args([]));
    go("select", args([("nodes", "field_boolean1,field_boolean2".into())]));
    let moved = go("move", args([("by", [1.0, 0.0, 0.0].into())]));
    assert_eq!(*moved.picked, ["field_transform1".into(), "field_transform2".into()]);
    let again = go("move", args([("by", [1.0, 0.0, 0.0].into())]));
    assert_eq!(again.scene.nodes().len(), moved.scene.nodes().len());
    // Picked together with a part of itself.
    let gone = go("delete_nodes", args([("nodes", "field_transform1,field_box1".into())]));
    assert_eq!(gone.scene.nodes().len(), 4);

    // Turns add up as they are seen, about the axes of the world.
    let mut edit = Edit::new(State::default());
    for (id, a) in [
        ("add_cube", args([])),
        ("rotate", args([("by", [90.0, 0.0, 0.0].into())])),
        ("rotate", args([("by", [0.0, 0.0, 90.0].into())])),
        (
            "rotate",
            args([("by", [90.0, 0.0, 0.0].into()), ("about", [0.0, 1.0, 0.5].into())]),
        ),
    ] {
        change(&mut edit, id, &a).unwrap();
    }
    let node = edit.state.scene.nodes().get("field_box1").unwrap();
    let turned: [f64; 3] = node.setting("rotation").and_then(Value::numbers).unwrap();
    // Worked out by hand: its X goes to Y and then up, its Y goes up and then to -Y.
    let turned = [turned[0].abs(), turned[1], turned[2]]; // half a turn is the same both ways
    assert!(
        (0..3).all(|i| (turned[i] - [180.0, -90.0, 0.0][i]).abs() < 1e-6),
        "{turned:?}"
    );
    let to = center(&edit.state, "field_box1");
    assert!((0..3).all(|i| (to[i] - [0.0, 1.0, -0.5][i]).abs() < 1e-9), "{to:?}");
    // A Transform of an old scene turns about its pivot before it moves.
    change(&mut edit, "add_node", &args([("type", "field_transform".into())])).unwrap();
    for (setting, value) in [("pivot", [2.0, 0.0, 0.0]), ("translate", [5.0, 0.0, 0.0])] {
        edit.set("field_transform1", setting, value.into()).unwrap();
    }
    let turn = args([("by", [0.0, 0.0, 90.0].into()), ("about", [5.0, 0.0, 0.0].into())]);
    change(&mut edit, "rotate", &turn).unwrap();
    let node = edit.state.scene.nodes().get("field_transform1").unwrap();
    assert_eq!(node.setting("translate"), Some(&[3.0, 2.0, 0.0].into()));
}

/// It happened: a script deleted an object while its new name was being typed, and what it picked instead got the name.
#[test]
fn a_name_for_an_object_that_is_gone_goes_to_no_other() {
    let mut edit = Edit::new(State::default());
    change(&mut edit, "add_cube", &args([])).unwrap();
    change(&mut edit, "delete_nodes", &args([])).unwrap();
    change(&mut edit, "add_sphere", &args([])).unwrap();
    let before = edit.state.scene.write();
    let name = args([("nodes", "field_box1".into()), ("label", "Table".into())]);
    let why = change(&mut edit, "rename", &name).unwrap_err();
    assert_eq!(why.to_string(), "There is no field_box1");
    assert_eq!(edit.state.scene.write(), before);
}

/// While a command runs, the next ones wait. So each is quick in a scene far bigger than any we have.
#[test]
fn no_command_takes_long_in_a_huge_scene() {
    let mut edit = Edit::new(State::default());
    for i in 0..50_000 {
        let name = format!("part{i}");
        let settings = [("center".into(), [f64::from(i), 0.0, 0.0].into())]
            .into_iter()
            .collect();
        let node = orrastra_scene::Node::new("field_box", settings, [0.0, f64::from(i) * 62.0]);
        edit.scene().set_node(&name, node);
        let object: Map = [("node".into(), name.as_str().into())].into_iter().collect();
        edit.scene().set_object(&name, object);
    }
    let slow = if cfg!(debug_assertions) { 10 } else { 1 };
    let limit = Duration::from_millis(slow);
    // Many picked at once: that grows with how many, and no faster.
    let many: Vec<Value> = (0..5_000).map(|i| format!("part{i}").as_str().into()).collect();
    let mut picked = Edit::new(edit.state.clone());
    for (id, args) in [
        ("select", args([("nodes", Value::List(many.into()))])),
        ("move", args([("by", [1.0, 0.0, 0.0].into())])),
        ("hide", args([])),
        ("join", args([])),
        ("delete_nodes", args([])),
    ] {
        let began = Instant::now();
        change(&mut picked, id, &args).unwrap();
        let took = began.elapsed();
        assert!(took < limit * 100, "{id} with 5,000 picked took {took:?}");
    }
    for (id, args) in some_of_each() {
        let mut best = Duration::MAX;
        let mut next = Edit::new(edit.state.clone());
        for _ in 0..5 {
            next = Edit::new(edit.state.clone());
            let began = Instant::now();
            change(&mut next, id, &args).unwrap_or_else(|e| panic!("{id}: {e:#}"));
            best = best.min(began.elapsed());
        }
        let limit = if command(id).unwrap().long { limit * 50 } else { limit };
        assert!(best < limit, "{id} took {best:?}");
        if id != "select_all" {
            edit = next;
        }
    }
}

#[test]
fn undo_brings_back_every_step_and_a_drag_is_one() {
    let desk = Desk::open(|| {});
    let empty = desk.now().scene.write();
    desk.run("add_cube", []);
    let start = until(&desk, |s| s.picked.len() == 1);
    let camera = Camera::FIRST;
    let drag = Drag::new(Tool::Move, center(&start, "field_box1"), Pointer::default(), 1);
    for i in 1..=50 {
        let at = [f64::from(i) * 0.01, 0.2];
        desk.ask(drag.ask(
            &camera,
            Pointer {
                at,
                ..Pointer::default()
            },
        ));
    }
    let end = drag.by(
        &camera,
        Pointer {
            at: [0.5, 0.2],
            ..Pointer::default()
        },
    );
    let far = |s: &State| (0..3).all(|i| (center(s, "field_box1")[i] - [0.0, 0.0, 0.5][i] - end[i]).abs() < 1e-3);
    until(&desk, far);
    desk.run("undo", []);
    until(&desk, |s| {
        s.redo.is_some() && center(s, "field_box1") == [0.0, 0.0, 0.5]
    });
    desk.run("redo", []);
    until(&desk, far);
    // Something else in the middle of a drag ends it: going on would add up twice.
    let at = |x: f64| Pointer {
        at: [x, 0.0],
        ..Pointer::default()
    };
    let second = Drag::new(Tool::Move, end, at(0.0), 2);
    desk.ask(second.ask(&camera, at(0.1)));
    desk.run("rename", [("label", "Pipe".into())]);
    let there = until(&desk, |s| {
        s.scene
            .objects()
            .iter()
            .any(|(_, o)| o.text("label").is_some_and(|l| &**l == "Pipe"))
    });
    desk.ask(second.ask(&camera, at(0.2)));
    desk.run("select_none", []);
    let still = until(&desk, |s| s.picked.is_empty());
    assert_eq!(center(&still, "field_box1"), center(&there, "field_box1"));
    // Giving a drag up takes back that drag, never what was done after it.
    desk.take_back(2);
    let third = Drag::new(Tool::Move, end, at(0.0), 3);
    desk.run("select", [("nodes", "field_box1".into())]);
    desk.ask(third.ask(&camera, at(0.3)));
    desk.take_back(3);
    while desk.behind() {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(center(&desk.now(), "field_box1"), center(&there, "field_box1"));
    assert_eq!(desk.now().undo.as_deref(), Some("Rename"));
    assert!(
        desk.notice().unwrap().text.contains("stays"),
        "the second drag is still there"
    );
    for _ in 0..4 {
        desk.run("undo", []);
    }
    let back = until(&desk, |s| s.undo.is_none());
    assert_eq!(back.scene.write(), empty);
    assert!(!back.changed(), "back at what was there: nothing to save");
    // What can't be done says why, and changes nothing.
    desk.run("delete_nodes", []);
    let began = Instant::now();
    while desk.notice().is_none_or(|n| &*n.text != "Nothing is picked") {
        assert!(began.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(1));
    }
    desk.close();
}

#[test]
fn saving_and_opening_can_be_undone_but_not_lost() {
    let folder = std::env::temp_dir().join(format!("orrastra-desk-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("a.orrun");
    let desk = Desk::open(|| {});
    desk.run("add_cube", []);
    desk.run("save_scene", [("path", path.to_str().unwrap().into())]);
    let saved = until(&desk, |s| s.file.is_some());
    assert!(!saved.changed());
    desk.run("add_sphere", []);
    desk.run("new_scene", []);
    until(&desk, |s| s.scene.nodes().is_empty() && s.file.is_none());
    desk.run("undo", []); // the sphere was never saved
    let back = until(&desk, |s| s.scene.nodes().len() == 2);
    assert!(back.changed() && back.file.as_ref() == Some(&path));
    desk.run("load_scene", [("path", path.to_str().unwrap().into())]);
    let open = until(&desk, |s| s.scene.nodes().len() == 1);
    assert!(!open.changed());
    // Undo takes back the edit, not where the scene was saved.
    let other = folder.join("b.orrun");
    desk.run("add_cone", []);
    desk.run("save_scene", [("path", other.to_str().unwrap().into())]);
    until(&desk, |s| s.file.as_ref() == Some(&other));
    desk.run("undo", []);
    let back = until(&desk, |s| s.scene.nodes().len() == 1);
    assert!(back.changed() && back.file.as_ref() == Some(&other));
    // A save that ends after New belongs to the scene it was made of.
    desk.run("save", []);
    desk.run("new_scene", []);
    until(&desk, |s| s.scene.nodes().is_empty());
    while desk.jobs().now().iter().any(|j| j.must) {}
    desk.run("add_cube", []);
    until(&desk, |s| s.scene.nodes().len() == 1 && s.file.is_none());
    desk.run("undo", []);
    desk.run("undo", []);
    until(&desk, |s| s.file.as_ref() == Some(&other) && !s.changed());
    // Closing right after a save waits for it.
    desk.run("load_scene", [("path", path.to_str().unwrap().into())]);
    until(&desk, |s| s.file.as_ref() == Some(&path));
    desk.run("add_torus", []);
    desk.run("save", []);
    desk.close();
    assert_eq!(
        Scene::read(&std::fs::read_to_string(&path).unwrap())
            .unwrap()
            .nodes()
            .len(),
        2
    );
    std::fs::remove_dir_all(&folder).unwrap();
}

/// Each change once stopped the reading of the one before, so in a big scene nothing new was read until the drag was over.
#[test]
fn panels_keep_up_with_a_drag() {
    let desk = Desk::open(|| {});
    desk.run("open_practice", []);
    until(&desk, |s| s.scene.objects().len() == 2406);
    let first = desk.now().version;
    let began = Instant::now();
    let mut x = 0.0;
    while desk.reading().version <= first + 1 {
        assert!(began.elapsed() < Duration::from_secs(20), "nothing new was read");
        x += 0.001;
        let args = [("node", "box2".into()), ("param", "corner_radius".into())];
        desk.run(
            "set_node_param",
            [args[0].clone(), args[1].clone(), ("value", Value::from(x))],
        );
        std::thread::sleep(Duration::from_micros(200));
    }
    desk.close();
}

/// One list feeds menus, search and keys, so nothing can be hidden, and no key does two things.
#[test]
fn every_tool_can_be_found_on_screen() {
    let mut keys: Vec<(&str, Where, &str)> = vec![];
    for c in commands() {
        assert_eq!(
            c.menu.is_none(),
            matches!(c.run, Run::Answer(_)),
            "{} has no place on screen",
            c.id
        );
        assert!(!c.help.is_empty() && commands().iter().filter(|d| d.id == c.id).count() == 1);
        if c.menu.is_some() {
            let first: Vec<Name> = search(c.name).iter().take(3).map(|f| f.name.clone()).collect();
            assert!(
                first.iter().any(|n| **n == *c.name),
                "searching {} finds {first:?}",
                c.name
            );
        }
        for key in c.keys {
            let clash = keys
                .iter()
                .find(|(k, at, _)| k == key && (*at == c.at || *at == Where::Anywhere || c.at == Where::Anywhere));
            assert!(clash.is_none(), "{key} is both {} and {}", c.id, clash.unwrap().2);
            keys.push((key, c.at, c.id));
        }
    }
    assert_eq!(&*search("cyl")[0].name, "Cylinder");
    assert!(search("boolean").iter().any(|f| &*f.name == "Add Boolean"));
    let _ = Ask {
        id: "undo".into(),
        args: Args::default(),
        drag: None,
    };
}

#[test]
fn what_is_dragged_stays_under_the_pointer() {
    let camera = Camera::FIRST;
    let middle = [1.0, 2.0, 0.5];
    let [x, y, _] = camera.place(middle);
    let drag = Drag::new(
        Tool::Move,
        middle,
        Pointer {
            at: [x, y],
            ..Pointer::default()
        },
        1,
    );
    let to = [x + 0.3, y - 0.2];
    let by = drag.by(
        &camera,
        Pointer {
            at: to,
            ..Pointer::default()
        },
    );
    let now = camera.place(std::array::from_fn(|i| middle[i] + by[i]));
    assert!((now[0] - to[0]).abs() < 1e-9 && (now[1] - to[1]).abs() < 1e-9);
    // and the ray under the pointer runs through it
    let [eye, way] = camera.ray(to);
    let far = (0..3).map(|i| (middle[i] + by[i] - eye[i]) * way[i]).sum::<f64>();
    assert!((0..3).all(|i| (eye[i] + way[i] * far - middle[i] - by[i]).abs() < 1e-9));
}
