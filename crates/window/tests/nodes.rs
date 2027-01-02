// SPDX-License-Identifier: GPL-3.0-or-later
//! The node editor, by hand.

mod stage;

use orrastra_core::Ask;
use orrastra_scene::{Name, Value};
use orrastra_ui::{Button, Event};
use stage::{Camera, Stage};

/// The id of the node that was made as the so-many-th.
fn id(s: &Stage, place: usize) -> Name {
    s.now().scene.nodes().in_order()[place].0.clone()
}

/// A scene with these nodes, and the node editor open over most of the window.
fn with(nodes: &[(&str, [f64; 2])], wires: &[[usize; 2]]) -> Stage {
    let mut s = Stage::new();
    s.size = [1920.0, 1600.0];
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
    s.window.show(orrastra_core::Editor::Nodes, true);
    s.until(|_| true);
    s.click_on("Frame All");
    s.until(|_| true);
    s
}

/// What a screen reader is told about a card.
fn told(s: &Stage, place: usize) -> String {
    let (node, _) = s.card(&id(s, place));
    node.description().unwrap_or_default().to_owned()
}

fn run(s: &Stage, command: &str, args: Vec<(&str, Value)>) {
    let args = args.into_iter().map(|(name, value)| (name.into(), value)).collect();
    let id = command.into();
    s.window.desk().ask(Ask { id, args, drag: None });
}

fn steps(s: &Stage) -> usize {
    s.window.desk().history().done.len()
}

/// The place of a card in the file.
fn at(s: &Stage, place: usize) -> [f64; 2] {
    s.now().scene.nodes().in_order()[place].1.at()
}

/// In the old app all of this was in windows beside the canvas. A card has every setting, to change there, and says what came of it.
#[test]
fn a_card_has_its_settings_and_says_what_it_made() {
    let mut s = with(
        &[("box_mesh", [0.0, 0.0]), ("value_position_set", [150.0, 0.0])],
        &[[0, 1]],
    );
    s.window.show(orrastra_core::Editor::Settings, false); // so there is only one field of each name
    s.until(|_| true);
    assert_eq!(told(&s, 0), "8 points, 6 faces, 1 m × 1 m × 1 m");
    s.click_on("Size X");
    s.key("Ctrl+A");
    s.write("3");
    s.key("Return");
    s.until(|n| {
        n.scene.nodes().in_order()[0]
            .1
            .setting("size")
            .is_some_and(|v| v.numbers() == Some([3.0, 1.0, 1.0]))
    });
    s.until(|_| true);
    assert_eq!(told(&s, 0), "8 points, 6 faces, 3 m × 1 m × 1 m");
    assert!(
        told(&s, 1).contains("3 m"),
        "what hangs on it is told anew: {}",
        told(&s, 1)
    );
}

/// A node that is dropped on a wire goes between, in one step to undo.
#[test]
fn a_card_is_dropped_on_a_wire() {
    let kinds = [
        ("field_box", [0.0, 0.0]),
        ("field_transform", [400.0, 0.0]),
        ("field_transform", [150.0, 80.0]),
    ];
    let mut s = with(&kinds, &[[0, 1]]);
    let (from, before) = (s.head(2), steps(&s));
    let (a, b) = (s.plug(0, true, 0), s.plug(1, false, 0));
    let middle = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
    s.go(from);
    s.press();
    for part in [0.3, 0.7, 1.0] {
        s.go([0, 1].map(|i| from[i] + (middle[i] - from[i]) * part));
    }
    s.until(|_| true);
    s.release();
    s.until(|n| n.scene.wires().count() == 2);
    let (first, new, last) = (id(&s, 0), id(&s, 2), id(&s, 1));
    let scene = s.now().scene.clone();
    let ends: Vec<_> = scene.wires().map(|w| (w.from.clone(), w.to.clone())).collect();
    assert!(ends.contains(&(first, new.clone())) && ends.contains(&(new, last)));
    assert_eq!(steps(&s), before + 1);
    s.key("Ctrl+Z");
    s.until(|n| n.scene.wires().count() == 1);
    assert_eq!(at(&s, 2), [150.0, 80.0]);
}

/// Shift+A, a few letters, Return: the new node hangs at the mouse until a click. Escape takes it back.
#[test]
fn a_node_is_added_from_the_keys() {
    let mut s = with(&[("field_box", [0.0, 0.0])], &[]);
    let before = steps(&s);
    let area = s.window.places()[1];
    let empty = [area.right() - 60.0, area.bottom() - 60.0];
    for (keeps, opens) in [(false, "Space"), (true, "Shift+A")] {
        s.go(empty);
        s.key(opens);
        let typed = s.find("Add a node").unwrap().0.value();
        assert_eq!(typed, Some(""), "{opens} is typed into the search as well");
        s.write("sphere");
        s.key("Return");
        s.until(|n| n.scene.nodes().len() == 2);
        s.go([empty[0] - 200.0, empty[1] - 40.0]);
        if keeps {
            s.press();
            s.release();
        } else {
            s.key("Escape");
            s.until(|n| n.scene.nodes().len() == 1);
        }
    }
    s.until(|n| n.scene.nodes().len() == 2);
    assert_eq!(steps(&s), before + 1);
    let [x, y] = at(&s, 1);
    assert!(x > 0.0 && y > 0.0, "it is where the mouse was: {x} {y}");
}

/// A wire that is let go over nothing asks what to add, and takes only what fits.
#[test]
fn a_wire_let_go_over_nothing_adds_what_fits() {
    let mut s = with(&[("field_box", [0.0, 0.0])], &[]);
    let (from, area) = (s.plug(0, true, 0), s.window.places()[1]);
    s.drag(from, [area.right() - 300.0, from[1] + 60.0]);
    s.until(|_| true);
    s.write("cube");
    assert!(s.find("Mesh Cube").is_none(), "a cube takes no wire");
    s.key("Ctrl+A");
    s.write("transform shape");
    s.key("Return");
    s.until(|n| n.scene.wires().count() == 1);
    s.click([area.right() - 300.0, from[1] + 90.0]);
    s.until(|n| n.scene.nodes().len() == 2 && n.scene.wires().count() == 1);
}

/// Into a group and out, by hand; and an asset of one's own is opened, changed and saved.
#[test]
fn groups_and_assets_open_like_folders() {
    let kinds = [
        ("field_box", [0.0, 0.0]),
        ("field_transform", [150.0, 0.0]),
        ("field_transform", [300.0, 0.0]),
    ];
    let mut s = with(&kinds, &[[0, 1], [1, 2]]);
    let picked = Value::List([Value::Text(id(&s, 0)), Value::Text(id(&s, 1))].into());
    s.window.desk().run("select_nodes", [("nodes", picked)]);
    s.until(|n| n.nodes.len() == 2);
    s.go(s.head(2));
    s.key("Ctrl+G");
    s.until(|n| n.scene.groups().count() == 1);
    s.until(|_| true);
    assert_eq!(
        s.window.canvas().cards.len(),
        2,
        "one card for the group, one for what is outside"
    );
    // also with the mouse on the bar over the canvas
    s.go([s.head(0)[0], s.window.places()[1].y + 45.0]);
    s.key("Tab");
    s.until(|_| true);
    let inside = s.window.canvas();
    assert!(inside.group.is_some() && inside.card(&id(&s, 0)).is_some());
    // what is searched for in there stays in there
    s.key("F3");
    s.write("add sphere");
    s.key("Return");
    s.until(|n| n.scene.nodes().len() == 4);
    let now = s.now();
    assert_eq!(now.scene.group_of(now.nodes.last().unwrap()), inside.group.as_ref());
    s.key("Ctrl+Z");
    s.until(|n| n.scene.nodes().len() == 3);
    s.click_on("Go to Scene");
    s.until(|_| true);
    assert!(s.window.canvas().group.is_none());

    let group = s.now().scene.groups().next().unwrap().0.clone();
    let args = [("group", Value::Text(group)), ("name", "Turned Box".into())];
    s.window.desk().run("create_asset", args);
    s.until(|n| n.scene.assets().len() == 1 && n.scene.groups().count() == 0);
    s.until(|_| true);
    let asset = s.now().nodes.last().unwrap().clone();
    s.window
        .desk()
        .run("select_nodes", [("nodes", Value::Text(asset.clone()))]);
    s.go(s.head(0));
    s.key("Tab");
    s.until(|n| n.scene.groups().count() == 1);
    s.until(|_| true);
    assert!(s.window.canvas().group.is_some(), "an asset opens like a group");
    s.click_on("Save Asset");
    s.until(|n| n.scene.groups().count() == 0);
    s.until(|_| true);
    assert!(s.window.canvas().group.is_none() && s.now().scene.nodes().get(&asset).is_some());
}

/// Two node editors side by side: one stays inside a group while the other shows what is around it, and each tells what its cards
/// made.
#[test]
fn two_node_editors_show_two_places() {
    let mut s = with(&[("field_box", [0.0, 0.0]), ("field_sphere", [150.0, 0.0])], &[]);
    s.window.desk().run("group_nodes", [("nodes", Value::Text(id(&s, 0)))]);
    s.until(|n| n.scene.groups().count() == 1);
    s.until(|_| true);
    let r = s.find("Node Editor").unwrap().1;
    s.drag([r.right() - 4.0, r.y + 4.0], [r.x + r.w * 0.5, r.y + r.h * 0.5]);
    s.until(|_| true);
    let boxes = |s: &Stage, card: &str| {
        let nodes = &s.tree.as_ref().unwrap().nodes;
        let named = nodes.iter().filter(|(_, n)| n.author_id() == Some(card));
        named.map(|(_, n)| n.bounds().unwrap()).collect::<Vec<_>>()
    };
    let group = s.now().scene.groups().next().unwrap().0.clone();
    let inner = id(&s, 0);
    assert_eq!(boxes(&s, &group).len(), 2, "both show the same at first");
    s.window
        .desk()
        .run("select_nodes", [("nodes", Value::Text(group.clone()))]);
    s.until(|n| n.nodes.len() == 1);
    let one = boxes(&s, &group)[0];
    s.go([one.x0 as f32 + 20.0, one.y1 as f32 + 20.0]);
    s.key("Tab");
    s.until(|_| true);
    assert_eq!(boxes(&s, &group).len(), 1, "one went inside, the other stayed");
    assert_eq!(boxes(&s, &inner).len(), 1);
    Camera::new(&s).save(&mut s, "two");
}

/// Copied and pasted, as the program does it with the clipboard: the copy lies under the mouse.
#[test]
fn nodes_are_pasted_at_the_mouse() {
    let mut s = with(
        &[("field_box", [0.0, 0.0]), ("field_transform", [150.0, 0.0])],
        &[[0, 1]],
    );
    s.go(s.head(0));
    s.key("A");
    s.until(|n| n.nodes.len() == 2);
    s.key("Ctrl+C");
    s.until(|_| true);
    let copied = s.window.desk().take_copied().unwrap();
    let [x, y] = s.head(0);
    let mouse = [x + 60.0, y + 320.0];
    s.go(mouse);
    s.key("Ctrl+V");
    assert!(s.window.wants_objects());
    s.window.paste(&copied.piece);
    s.until(|n| n.scene.nodes().len() == 4 && n.scene.wires().count() == 2);
    s.until(|_| true);
    let [a, b] = [s.head(2), s.head(3)];
    let head = if a[0] < b[0] { a } else { b };
    let far = (head[0] - mouse[0]).hypot(head[1] - mouse[1]);
    assert!(far < 260.0, "the mouse is at {mouse:?}, and the copy at {head:?}");
}

/// The button is beside the canvas. The canvas ran away under the new node as long as the mouse stayed there.
#[test]
fn a_node_from_the_button_waits_for_the_mouse_on_the_canvas() {
    let mut s = with(&[("field_box", [0.0, 0.0])], &[]);
    s.click_on("Add Node");
    s.write("sphere");
    s.until(|_| true);
    let (was, button) = (s.head(0), s.mouse);
    s.key("Return");
    s.until(|n| n.scene.nodes().len() == 2);
    let began = std::time::Instant::now();
    while began.elapsed().as_secs_f64() < 0.3 {
        s.step(vec![]);
    }
    assert_eq!(s.mouse, button);
    assert_eq!(s.head(0), was, "the canvas moved");
    let area = s.window.places()[1];
    assert!(area.has(s.head(1)), "the new one is in sight");
    let placed = s.head(1);
    // on its way in it crosses the edge, which doesn't push the canvas either
    s.go([area.x + area.w / 2.0, area.y + 4.0]);
    s.step(vec![]);
    s.until(|_| true);
    assert_eq!(s.head(0), was);
    let to = [area.x + area.w / 2.0, area.y + area.h * 0.8];
    s.go(to);
    s.until(|_| true);
    let head = s.head(1);
    let middle = area.middle();
    let went = [
        head[0] - placed[0] - to[0] + middle[0],
        head[1] - placed[1] - to[1] + middle[1],
    ];
    assert!(
        went[0].hypot(went[1]) < 3.0,
        "it isn't where the mouse is, but {went:?} from there"
    );
    s.click(to);
    s.go([to[0], to[1] - 300.0]);
    s.until(|_| true);
    assert_eq!(s.head(1), head, "it was put down");
}

/// The cards are drawn before the wheel is asked for, so without another picture nothing was seen until the mouse moved.
#[test]
fn a_turn_of_the_wheel_shows_at_once() {
    let mut s = with(&[("field_box", [0.0, 0.0])], &[]);
    s.go(s.window.places()[1].middle());
    s.until(|_| true);
    s.step(vec![]);
    let still = s.window.ui_of(0).asks.again;
    assert!(still.is_none_or(|a| a > 0.0), "{still:?}");
    s.step(vec![Event::Wheel([0.0, -2.0])]);
    assert_eq!(s.window.ui_of(0).asks.again, Some(0.0));
}

/// The canvas is where it was when a scene is opened again.
#[test]
fn a_canvas_is_found_as_it_was_left() {
    let path = std::env::temp_dir().join(format!("orrastra-place-{}.orrastra", std::process::id()));
    let mut s = with(&[("field_box", [0.0, 0.0]), ("field_sphere", [200.0, 0.0])], &[]);
    let middle = s.window.places()[1].middle();
    s.go(middle);
    s.step(vec![Event::Wheel([0.0, -3.0])]);
    s.step(vec![Event::Press(Button::Middle, 1)]);
    s.go([middle[0] - 70.0, middle[1] - 40.0]);
    s.step(vec![Event::Release(Button::Middle)]);
    s.until(|_| true);
    let was = s.head(1);
    let file: Value = path.to_str().unwrap().into();
    s.window.desk().run("save_scene", [("path", file.clone())]);
    s.until(|n| n.file.is_some() && !n.changed());

    let mut s = with(&[], &[]);
    s.window.desk().run("load_scene", [("path", file)]);
    s.until(|n| n.scene.nodes().len() == 2);
    s.until(|_| true);
    std::fs::remove_file(path).unwrap();
    let now = s.head(1);
    let far = (now[0] - was[0]).hypot(now[1] - was[1]);
    assert!(far < 2.0, "it was at {was:?} and is at {now:?}");
}

/// The view shows a node for now, and nothing of the scene changes.
#[test]
fn a_node_is_previewed_in_the_view() {
    let kinds = [
        ("field_box", [0.0, 0.0]),
        ("field_sphere", [0.0, 80.0]),
        ("field_boolean", [200.0, 0.0]),
    ];
    let mut s = with(&kinds, &[[0, 2], [1, 2]]);
    let before = s.now().version;
    let shown = |s: &mut Stage| s.step(vec![]).shown().unwrap().parts.all.len();
    assert_eq!(shown(&mut s), 0, "no object shows any of this");
    s.go(s.head(1));
    s.hold("Ctrl Shift");
    s.press();
    s.release();
    s.hold("");
    s.until(|_| true);
    assert_eq!((shown(&mut s), s.now().version), (1, before));
    s.key("Escape");
    s.until(|_| true);
    assert_eq!(shown(&mut s), 0);
}

/// Each change once stopped the drawing of the one before, so in a big scene nothing new was seen until the drag was over.
#[test]
fn the_canvas_keeps_up_with_a_drag() {
    let mut s = Stage::new();
    s.hall();
    s.window.show(orrastra_core::Editor::Nodes, true);
    s.until(|_| true);
    let (first, began) = (s.window.canvas().version, std::time::Instant::now());
    let mut x = 0.0;
    while s.window.canvas().version <= first + 1 {
        assert!(began.elapsed().as_secs() < 20, "nothing new was seen");
        x += 0.001;
        let args = [
            ("node", "box2".into()),
            ("param", "corner_radius".into()),
            ("value", Value::from(x)),
        ];
        s.window.desk().run("set_node_param", args);
        s.step(vec![]);
    }
}
/// The window has 16 ms for a picture at 60 a second. The cards may take a part of that at any zoom, however many there are.
#[test]
fn a_huge_canvas_is_panned_without_waiting() {
    let mut s = Stage::new();
    s.size = [3840.0, 2160.0];
    let path = std::env::temp_dir().join(format!("orrastra-wide-{}.orrastra", std::process::id()));
    let mut scene = s.now().scene.clone();
    for i in 0..50_000 {
        let at = [f64::from(i % 250) * 150.0, f64::from(i / 250) * 70.0];
        let kind = if i % 250 == 0 { "field_box" } else { "field_transform" };
        scene.set_node(
            &format!("n{i}"),
            orrastra_scene::Node::new(kind, Default::default(), at),
        );
        if i % 250 > 0 {
            scene.add_wire(orrastra_scene::Wire::new(
                &format!("n{}", i - 1),
                "field",
                &format!("n{i}"),
                "field",
            ));
        }
    }
    orrastra_scene::save(&scene, &path, Default::default()).unwrap();
    s.window.chosen(orrastra_window::File::Open, Some(&path));
    s.window.show(orrastra_core::Editor::Nodes, true);
    s.until(|n| n.scene.nodes().len() == 50_000);
    s.until(|_| true);
    std::fs::remove_file(path).unwrap();
    s.click_on("Frame All");
    let middle = s.window.places()[1].middle();
    let slow = if cfg!(debug_assertions) { 15 } else { 1 };
    let mut zoomed = 0;
    for steps in [0, 14, 20, 24, 28, 34] {
        s.go(middle);
        s.step(vec![Event::Wheel([0.0, (steps - zoomed) as f32])]);
        zoomed = steps;
        s.until(|_| true);
        // It is timed by the clock beside other tests, and a busy machine makes a single take slow. A real slowdown makes all of them
        // slow, so one of three under the limit is enough. Every other one goes back the way it came.
        let mut takes = vec![];
        for way in [1.0, -1.0, 1.0] {
            s.go(middle);
            s.step(vec![Event::Press(Button::Middle, 1)]);
            let mut took = vec![];
            for i in 0..30 {
                let began = std::time::Instant::now();
                s.go([middle[0] - way * i as f32 * 9.0, middle[1] - way * i as f32 * 5.0]);
                took.push(began.elapsed());
            }
            s.step(vec![Event::Release(Button::Middle)]);
            took.sort();
            takes.push((took[15], took[29]));
            if took[15].as_millis() < 8 * slow {
                break;
            }
        }
        let cards = s.tree.as_ref().unwrap().nodes.iter();
        let cards = cards.filter(|(_, n)| n.author_id().is_some());
        eprintln!(
            "zoom step {steps}: {} cards read, a picture takes and the slowest {takes:?}",
            cards.count()
        );
        assert!(
            takes.iter().any(|(usual, _)| usual.as_millis() < 8 * slow),
            "a picture is too slow at zoom step {steps} in every take: {takes:?}"
        );
    }
}

/// Every part of the editor, drawn by the card, near and far. Pictures to look at go into the folder that ORRASTRA_PICTURES names.
#[test]
fn cards_are_drawn_at_every_zoom() {
    let kinds = [
        ("field_box", [0.0, 0.0]),
        ("field_sphere", [0.0, 62.0]),
        ("field_boolean", [150.0, 10.0]),
        ("field_transform", [300.0, 10.0]),
        ("box_mesh", [0.0, 130.0]),
        ("value_position", [0.0, 185.0]),
        ("value_position_set", [150.0, 130.0]),
        ("field_to_mesh", [450.0, 10.0]),
        ("grid", [300.0, 130.0]),
    ];
    let mut s = with(&kinds, &[[0, 2], [1, 2], [2, 3], [4, 6], [5, 6], [3, 7]]);
    s.size = [1600.0, 1200.0];
    s.scale = 2.0;
    let node = |s: &Stage, i: usize| Value::Text(id(s, i));
    let nodes = |s: &Stage, all: &[usize]| Value::List(all.iter().map(|i| node(s, *i)).collect());
    let some = nodes(&s, &[2, 6]);
    s.window.desk().run("show_pictures", [("nodes", some)]);
    for (param, value) in [("radius", Value::from(0.6)), ("center", [0.0, 0.0, 0.5].into())] {
        let args = [("node", node(&s, 1)), ("param", param.into()), ("value", value)];
        s.window.desk().run("set_node_param", args);
    }
    s.window.desk().run(
        "set_node_param",
        [
            ("node", node(&s, 2)),
            ("param", "mode".into()),
            ("value", "subtract".into()),
        ],
    );
    s.window.desk().run("frame_nodes", [("nodes", nodes(&s, &[4, 5, 6]))]);
    s.window
        .desk()
        .run("rename_nodes", [("nodes", node(&s, 2)), ("label", "Bowl".into())]);
    s.window.desk().run(
        "comment_nodes",
        [("nodes", node(&s, 3)), ("comment", "Turned to face the door".into())],
    );
    s.window
        .desk()
        .run("number_node", [("node", node(&s, 3)), ("number", 1.0.into())]);
    s.window.desk().run(
        "add_note",
        [
            ("text", "The grid is not used yet.\nTry it for the floor.".into()),
            ("rect", [440.0, 130.0, 100.0, 14.0].into()),
        ],
    );
    s.window.desk().run("select_nodes", [("nodes", node(&s, 3))]);
    s.until(|_| true);
    s.click_on("Frame All");
    s.until(|_| true);
    let mut camera = Camera::new(&s);
    let middle = s.window.places()[1].middle();
    s.go(middle);
    let mut last = 0.0;
    for (name, steps) in [
        ("nodes", 0.0),
        ("nodes-near", 5.0),
        ("nodes-far", -7.0),
        ("nodes-farther", -13.0),
    ] {
        s.step(vec![Event::Wheel([0.0, steps - last])]);
        last = steps;
        s.until(|_| true);
        camera.save(&mut s, name);
    }
}

/// Cards that didn't change are drawn as they were kept, so that a drag leaves the window time for its picture. What is kept must
/// never be old. For a screen reader every card is drawn anew, which tells how they should look.
#[test]
fn cards_that_are_kept_look_like_new_ones() {
    let kinds = [
        ("field_box", [0.0, 0.0]),
        ("field_sphere", [0.0, 80.0]),
        ("field_boolean", [150.0, 10.0]),
        ("field_transform", [300.0, 10.0]),
        ("box_mesh", [0.0, 160.0]),
        ("value_position", [150.0, 160.0]),
        ("value_position_set", [300.0, 160.0]),
    ];
    let mut s = with(&kinds, &[[0, 2], [1, 2], [2, 3], [4, 6], [5, 6]]);
    let ids: Vec<Value> = (0..kinds.len()).map(|i| Value::Text(id(&s, i))).collect();
    let empty = s.mouse;
    let cards = [s.head(0), s.head(2)];
    let same = |s: &mut Stage, what: &str| {
        s.until(|_| true);
        // but for what no panel cuts off: the bar at the bottom says what is held of memory, which never rests, and a message goes
        // by the clock, maybe between these two pictures
        let quads = |p: orrastra_window::Picture| {
            let all = p.frame().quads.iter().filter(|q| q.clip != [0.0, 0.0, 1920.0, 1600.0]);
            all.map(|q| format!("{q:?}")).collect::<Vec<_>>()
        };
        let kept = quads(s.step(vec![]));
        s.listens = true;
        let new = quads(s.step(vec![]));
        s.listens = false;
        assert!(kept == new, "after {what}");
        s.step(vec![]); // keeps them all again
    };
    run(&s, "select_nodes", vec![("nodes", ids[3].clone())]);
    s.until(|n| n.nodes.len() == 1);
    let numbers = ["Radius", "Corner Radius"].map(|name| s.place(name));
    s.listens = false;
    let node = |i: usize| ("node", ids[i].clone());
    let nodes = |all: &[usize]| ("nodes", Value::List(all.iter().map(|i| ids[*i].clone()).collect()));
    let param = |name: &str| ("param", Value::from(name));
    let set = |i, name, value| ("set_node_param", vec![node(i), param(name), ("value", value)]);
    let steps = [
        set(1, "radius", 0.25.into()),
        set(2, "mode", "subtract".into()),
        ("set_units", vec![("length_unit", "cm".into())]),
        ("select_nodes", vec![nodes(&[1, 3])]),
        ("select_nodes", vec![nodes(&[3, 1])]),
        ("lock_node_param", vec![node(1), param("radius"), ("on", true.into())]),
        ("set_key", vec![node(0), param("corner_radius")]),
        ("Shift+Right", vec![]),
        ("set_key", vec![node(0), param("corner_radius"), ("value", 0.1.into())]),
        ("Left", vec![]),
        (
            "set_expression",
            vec![node(3), param("translate.x"), ("text", "F / 10".into())],
        ),
        ("Shift+Left", vec![]),
        ("mute_nodes", vec![nodes(&[2])]),
        ("rename_nodes", vec![nodes(&[4]), ("label", "Plinth".into())]),
        ("comment_nodes", vec![nodes(&[4]), ("comment", "Stands below".into())]),
        ("number_node", vec![node(4), ("number", 2.0.into())]),
        ("move_nodes", vec![nodes(&[4]), ("by", [0.0, 20.0, 0.0].into())]),
        ("fold_nodes", vec![nodes(&[5])]),
        ("group_nodes", vec![nodes(&[1, 2])]),
        ("promote_param", vec![node(1), param("radius")]),
        ("detach_nodes", vec![nodes(&[1])]),
        ("undo", vec![]),
        ("undo", vec![]),
        ("undo", vec![]),
        ("delete_nodes", vec![nodes(&[0])]),
        ("undo", vec![]),
    ];
    same(&mut s, "opening");
    for [x, y] in numbers {
        s.drag([x, y], [x + 40.0, y]);
        s.go(empty);
        same(&mut s, "a number was dragged");
    }
    for _ in 0..3 {
        s.key("Tab");
        same(&mut s, "Tab");
    }
    for (what, args) in steps {
        let (before, by_key) = (s.now().version, args.is_empty() && what != "undo");
        match by_key {
            true => s.key(what),
            false => run(&s, what, args),
        }
        s.until(|n| n.version != before || by_key || what == "select_nodes");
        let notice = s.window.desk().notice();
        assert!(!notice.as_ref().is_some_and(|n| n.bad), "{what}: {notice:?}");
        same(&mut s, what);
    }
    for card in cards {
        s.go(card);
        s.go(empty);
        same(&mut s, "the mouse was on a card");
        s.click(card);
        s.go(empty);
        same(&mut s, "a card was clicked");
    }
    s.step(vec![Event::Wheel([0.0, -2.0])]);
    same(&mut s, "a turn of the wheel");
}

/// A group went on showing the setting of a node that had left it. The same field was then twice on the canvas, which ended the
/// program when a screen reader listened.
#[test]
fn a_group_shows_no_setting_of_a_node_that_left() {
    let mut s = with(&[("field_box", [0.0, 0.0]), ("field_sphere", [0.0, 80.0])], &[]);
    let [cube, ball] = [0, 1].map(|i| Value::Text(id(&s, i)));
    let shown = |s: &Stage| {
        let canvas = s.window.canvas();
        let group = canvas.cards.iter().find(|c| c.kind == orrastra_core::CardKind::Group);
        group.expect("a card for the group").rows.len()
    };
    run(
        &s,
        "group_nodes",
        vec![("nodes", Value::List([cube.clone(), ball].into()))],
    );
    run(
        &s,
        "promote_param",
        vec![("node", cube.clone()), ("param", "corner_radius".into())],
    );
    s.until(|n| n.scene.groups().count() == 1);
    s.until(|_| true);
    assert_eq!(shown(&s), 1);
    run(&s, "separate_nodes", vec![("nodes", cube)]);
    s.until(|_| true);
    assert_eq!(shown(&s), 0);
    run(&s, "undo", vec![]);
    s.until(|_| true);
    assert_eq!(shown(&s), 1, "it is back");
}

/// Hundreds of cards of an old scene can lie in one heap. Its parts that nobody sees cost nothing, and come back with the space.
#[test]
fn what_lies_under_another_card_is_not_drawn() {
    let two = |by: f64| {
        let mut s = with(&[("field_box", [0.0, 0.0]), ("field_box", [by, 0.0])], &[]);
        run(&s, "select_none", vec![]);
        s.until(|n| n.nodes.is_empty());
        s
    };
    let drawn = |s: &mut Stage| {
        s.until(|_| true);
        // without letters: how long a node took, which its card says, has now more and now fewer of them
        s.step(vec![]).frame().quads.iter().filter(|q| q.kind != 2).count()
    };
    let (mut apart, mut half, mut heap) = (two(200.0), two(60.0), two(0.0));
    let [all, some, one] = [&mut apart, &mut half, &mut heap].map(drawn);
    assert!(one < some && some < all, "{all} {some} {one}");
    let above = Value::Text(id(&heap, 1));
    run(
        &heap,
        "move_nodes",
        vec![("nodes", above), ("by", [200.0, 0.0, 0.0].into())],
    );
    heap.until(|_| true);
    heap.click_on("Frame All");
    assert_eq!(drawn(&mut heap), all, "it is back");
}
