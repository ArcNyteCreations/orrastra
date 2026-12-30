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
    let limit = Duration::from_millis(if cfg!(debug_assertions) { 10 } else { 1 });
    for (id, args) in some_of_each() {
        let mut best = Duration::MAX;
        let mut next = Edit::new(edit.state.clone());
        for _ in 0..5 {
            next = Edit::new(edit.state.clone());
            let began = Instant::now();
            change(&mut next, id, &args).unwrap_or_else(|e| panic!("{id}: {e:#}"));
            best = best.min(began.elapsed());
        }
        assert!(command(id).unwrap().long || best < limit, "{id} took {best:?}");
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
    desk.run("undo", []);
    desk.run("undo", []);
    let back = until(&desk, |s| s.undo.is_none());
    assert_eq!(back.scene.write(), empty);
    assert!(!back.changed(), "back at what was there: nothing to save");
    // What can't be done says why, and changes nothing.
    desk.run("delete_nodes", []);
    let began = Instant::now();
    while desk.notice().is_none() {
        assert!(began.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(&*desk.notice().unwrap().text, "Nothing is picked");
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
    // Closing waits for what is being saved.
    desk.run("add_torus", []);
    until(&desk, |s| s.scene.nodes().len() == 2);
    desk.run("save", []);
    while desk.jobs().now().iter().all(|j| !j.must) && desk.now().changed() {}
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
