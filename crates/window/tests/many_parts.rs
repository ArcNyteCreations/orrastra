// SPDX-License-Identifier: GPL-3.0-or-later
//! Many points, edges and faces at once, by hand: a box, the brush, rules under the mouse, and the keys.

mod stage;

use std::time::{Duration, Instant};

use orrastra_core::{Outline, SHAPE, State};
use orrastra_scene::{Map, Node, Object, Scene, Value, Wire, kind};
use orrastra_ui::{Button, Event, Rect, rect, theme as t};

use stage::{Camera, Stage};

fn view(s: &Stage) -> Rect {
    let nodes = &s.tree.as_ref().unwrap().nodes;
    let is_view = |n: &&(_, orrastra_ui::accesskit::Node)| n.1.label().is_some_and(|l| l.starts_with("3D view"));
    let r = nodes.iter().find(is_view).unwrap().1.bounds().unwrap();
    rect(r.x0 as f32, r.y0 as f32, (r.x1 - r.x0) as f32, (r.y1 - r.y0) as f32)
}

/// Where a point of the scene is in the window.
fn at(s: &mut Stage, p: [f64; 3]) -> [f32; 2] {
    let v = view(s);
    let [x, y, _] = s.window.look().view().camera.place(p);
    [
        v.middle()[0] + x as f32 * v.h / 2.0,
        v.middle()[1] - y as f32 * v.h / 2.0,
    ]
}

/// A cube of 1 m on the ground with a square hole of 0.5 m through it from above, as big as the view, and the Shape tool.
fn block(s: &mut Stage) {
    let desk = s.window.desk().clone();
    desk.run("add_cube", []);
    s.until(|n| n.picked.len() == 1);
    desk.run("add_cube", []);
    desk.run("scale", [("by", [0.5, 0.5, 3.0].into())]);
    desk.run("select", [("objects", "Cube".into()), ("how", "more".into())]);
    desk.run("cut", []);
    s.until(|n| n.scene.objects().len() == 1 && n.picked.len() == 1);
    look_at_all(s);
    assert_eq!(s.window.look().tool, Some(SHAPE));
}

/// All of it in the view, and the Shape tool in the hand.
fn look_at_all(s: &mut Stage) {
    s.go(view(s).middle());
    s.key("Home");
    let camera = |s: &mut Stage| s.window.look().view().camera;
    let mut was = camera(s);
    loop {
        std::thread::sleep(std::time::Duration::from_millis(30));
        s.step(vec![]);
        if std::mem::replace(&mut was, camera(s)) == was {
            break;
        }
    }
    s.key("Tab");
}

fn many(n: &State) -> [usize; 3] {
    ["point", "edge", "face"].map(|kind| n.parts.iter().filter(|p| p.kind() == kind).count())
}

fn photo(s: &mut Stage, camera: &mut Option<Camera>, name: &str) {
    let Some(camera) = camera else { return };
    for _ in 0..6 {
        s.step(vec![]);
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let picture = s.step(vec![]);
    camera.whole(&picture, s.size);
    camera.save(s, name);
}

fn camera(s: &Stage) -> Option<Camera> {
    std::env::var_os("ORRASTRA_PICTURES").map(|_| Camera::new(s))
}

#[test]
fn a_box_takes_what_is_seen_and_see_through_the_rest() {
    let mut s = Stage::new();
    block(&mut s);
    let mut camera = camera(&s);
    let v = view(&s);
    // the camera stands at the front right, above
    let eye = s.window.look().view().camera.eye();
    assert!(eye[0] > 0.6 && eye[1] < -0.6 && eye[2] > 1.2, "{eye:?}");
    let ends = [[v.right() - 20.0, v.bottom() - 20.0], [v.x + 90.0, v.y + 100.0]];
    s.drag(ends[0], ends[1]);
    // the box: 7 corners, 9 edges, 3 sides. The hole: its rim, the two walls that face here, and the edge between them
    s.until(|n| n.parts.len() > 20);
    assert_eq!(many(&s.now()), [7 + 4, 9 + 5, 3 + 2], "only what is seen");
    photo(&mut s, &mut camera, "box-front");
    s.window.desk().run("select_none", []);
    s.until(|n| n.parts.is_empty());
    s.window.desk().run("select", [("objects", "Cube".into())]);
    s.until(|n| n.picked.len() == 1);
    s.key("Alt+X");
    s.until(|_| true);
    assert!(s.window.look().see_through);
    s.drag(ends[0], ends[1]);
    s.until(|n| n.parts.len() >= 50);
    assert_eq!(many(&s.now()), [16, 24, 10], "all there is");
    photo(&mut s, &mut camera, "box-through");
}

#[test]
fn rules_begin_under_the_mouse_and_keys_pick_parts() {
    let mut s = Stage::new();
    block(&mut s);
    let mut camera = camera(&s);
    let rim = at(&mut s, [0.0, 0.25, 1.0]);
    s.hold("Alt");
    s.click(rim);
    s.hold("");
    s.until(|n| many(n) == [0, 4, 0]);
    assert!(
        s.now().last.as_ref().is_some_and(|l| l.command.id == "parts_loop"),
        "its settings are at hand"
    );
    photo(&mut s, &mut camera, "loop");
    // to faces: the way round the hole is no whole face, so nothing changes
    s.key("3");
    s.until(|_| true);
    s.key("3");
    let front = at(&mut s, [0.4, -0.5, 0.3]);
    s.click(front);
    s.until(|n| many(n) == [0, 0, 1]);
    s.key("Ctrl+=");
    s.until(|n| many(n)[2] > 1);
    // beside the front: top, bottom, left and right
    assert_eq!(many(&s.now()), [0, 0, 5]);
    photo(&mut s, &mut camera, "grow");
    s.key("Ctrl+Num -");
    s.until(|n| many(n) == [0, 0, 1]);
    // pressed again before the first is done, it still counts twice: then the walls of the hole are there, too
    s.key("Ctrl+=");
    s.key("Ctrl+=");
    s.until(|n| many(n) == [0, 0, 10]);
    s.key("A");
    s.until(|n| many(n) == [0, 0, 10]);
    s.click(front);
    s.until(|n| many(n) == [0, 0, 1]);
    s.key("Ctrl+L");
    s.until(|n| many(n) == [0, 0, 10]);
    s.click(front);
    s.until(|n| many(n) == [0, 0, 1]);
    s.key("Ctrl+I");
    s.until(|n| many(n) == [0, 0, 9]);
    // out of the way: nothing picks it, and it comes back
    s.key("H");
    s.until(|n| n.parts.is_empty());
    photo(&mut s, &mut camera, "hidden");
    s.key("A");
    s.until(|n| n.parts.len() == 1);
    s.key("Alt+H");
    s.until(|n| many(n) == [0, 0, 9]);
    // a pick keeps its name with the scene
    s.window.desk().run("save_selection", [("name", "Sides".into())]);
    s.key("Alt+A");
    s.until(|n| n.parts.is_empty() && n.picked.len() == 1);
    s.window.desk().run("select_saved", [("name", "Sides".into())]);
    s.until(|n| many(n) == [0, 0, 9]);
}

#[test]
fn the_brush_paints_and_stays_in_the_hand() {
    let mut s = Stage::new();
    block(&mut s);
    let mut camera = camera(&s);
    s.key("2"); // only edges
    s.key("C");
    assert_eq!(s.window.look().outline, Some(Outline::Brush));
    let [a, b] = [[0.5, -0.5, 0.8], [0.5, -0.5, 0.3]].map(|p| at(&mut s, p));
    s.drag(a, b);
    s.until(|n| many(n) == [0, 1, 0]);
    let [a, b] = [[0.3, -0.5, 1.0], [-0.3, -0.5, 1.0]].map(|p| at(&mut s, p));
    s.drag(a, b);
    s.until(|n| many(n) == [0, 2, 0]);
    s.go(a);
    photo(&mut s, &mut camera, "brush");
    let size = s.window.look().brush;
    s.key("]");
    assert!(s.window.look().brush > size);
    s.hold("Ctrl");
    s.drag(a, b);
    s.hold("");
    s.until(|n| many(n) == [0, 1, 0]);
    s.key("Escape");
    assert_eq!((s.window.look().outline, s.window.look().tool), (None, Some(SHAPE)));
}

/// A place that is chosen by a click goes past the brush, and leaves what is picked alone.
#[test]
fn places_are_chosen_with_the_brush_in_the_hand() {
    let mut s = Stage::new();
    block(&mut s);
    let [face, corner] = [[0.4, -0.5, 0.3], [0.5, -0.5, 1.0]].map(|p| at(&mut s, p));
    s.key("3");
    s.click(face);
    s.until(|n| many(n) == [0, 0, 1]);
    s.key("C");
    s.hold("Shift");
    s.go(corner);
    s.step(vec![Event::Press(Button::Right, 1)]);
    s.step(vec![Event::Release(Button::Right)]);
    s.hold("");
    let is_there = |at: [f64; 3]| (0..3).all(|i| (at[i] - [0.5, -0.5, 1.0][i]).abs() < 1e-9);
    s.until(|n| n.scene.cursor().is_some_and(|(at, _)| is_there(at)));
    s.key("Alt+.");
    s.click(corner);
    s.until(|_| true);
    assert!(s.window.look().pivot_at.is_some_and(is_there));
    assert_eq!(many(&s.now()), [0, 0, 1], "nothing was painted");
    assert_eq!(s.window.look().outline, Some(Outline::Brush));
    s.key("Escape");
    assert_eq!((s.window.look().outline, s.window.look().tool), (None, Some(SHAPE)));
}

/// A block with a notch over the middle of its upper front edge. The halves of that edge have one name.
#[test]
fn the_halves_of_a_cut_edge_are_two() {
    let mut s = Stage::new();
    let desk = s.window.desk().clone();
    desk.run("add_cube", []);
    s.until(|n| n.picked.len() == 1);
    desk.run("add_cube", []);
    desk.run("scale", [("by", [0.3, 3.0, 0.5].into())]);
    desk.run("move", [("by", [0.0, 0.0, 0.5].into())]);
    desk.run("select", [("objects", "Cube".into()), ("how", "more".into())]);
    desk.run("cut", []);
    s.until(|n| n.scene.objects().len() == 1 && n.picked.len() == 1);
    look_at_all(&mut s);
    s.key("2");
    let [a, b] = [[-0.35, -0.5, 1.0], [0.35, -0.5, 1.0]].map(|p| at(&mut s, p));
    s.click(a);
    s.until(|n| n.parts.len() == 1);
    s.hold("Shift");
    s.click(b);
    s.until(|n| n.parts.len() == 2);
    assert_eq!(s.now().parts[0].name(), s.now().parts[1].name());
    // a box with Shift over one that is picked takes neither away
    s.key("B");
    s.drag([b[0] - 14.0, b[1] - 14.0], [b[0] + 14.0, b[1] + 14.0]);
    s.hold("");
    s.until(|_| true);
    assert!(s.now().parts.len() >= 2, "{:?}", s.now().parts);
    // one is hidden, the other can still be picked, by hand and by a rule
    s.window.desk().run("select_none", []);
    s.until(|n| n.parts.is_empty());
    s.window.desk().run("select", [("objects", "Cube".into())]);
    s.until(|n| n.picked.len() == 1);
    s.click(a);
    s.until(|n| n.parts.len() == 1);
    s.key("H");
    s.until(|n| n.parts.is_empty());
    s.click(b);
    s.until(|n| n.parts.len() == 1);
    s.key("A");
    s.until(|n| many(n) == [0, 23, 0]);
    // locked, no click and no rule under the mouse changes it
    s.window.look().locked_pick = true;
    s.go(b);
    s.key("L");
    s.hold("Alt");
    s.click(b);
    s.hold("");
    s.until(|_| true);
    assert_eq!(many(&s.now()), [0, 23, 0]);
}

/// A plate with 2,070 square pockets in it: 51,776 points, edges and faces.
#[test]
fn a_box_over_fifty_thousand_parts_is_quick() {
    // a build for tests is many times as slow, so it gets fewer
    let rows = if cfg!(debug_assertions) { 10 } else { 46 };
    let pockets = 45 * rows as usize;
    let mut scene = Scene::new();
    let mut node = |name: &str, of: &str, settings: &[(&str, Value)]| {
        let mut all: Map = kind(of)
            .unwrap()
            .settings
            .iter()
            .map(|s| (s.id.clone(), s.default.clone()))
            .collect();
        settings.iter().for_each(|(id, value)| all.set(id, value.clone()));
        scene.set_node(name, Node::new(of, all, [0.0; 2]));
    };
    node("plate", "field_box", &[("size", [9.4, 9.4, 0.4].into())]);
    node(
        "pocket",
        "field_box",
        &[("size", [0.1, 0.1, 0.2].into()), ("center", [-4.4, -4.5, 0.2].into())],
    );
    node(
        "row",
        "field_array",
        &[("count", 45.into()), ("step", [0.2, 0.0, 0.0].into())],
    );
    node(
        "rows",
        "field_array",
        &[("count", rows.into()), ("step", [0.0, 0.2, 0.0].into())],
    );
    node("cut", "field_boolean", &[("mode", "subtract".into())]);
    for (from, to, into) in [
        ("pocket", "row", "field"),
        ("row", "rows", "field"),
        ("plate", "cut", "a"),
        ("rows", "cut", "b"),
    ] {
        scene.add_wire(Wire::new(from, "field", to, into));
    }
    scene.set_object("Plate", Object::new("Plate", Some("cut")));
    let folder = std::env::temp_dir().join(format!("orrastra many parts {}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("many.orrastra");
    std::fs::write(&file, scene.write()).unwrap();
    let mut s = Stage::new();
    s.window
        .desk()
        .run("load_scene", [("path", file.to_string_lossy().as_ref().into())]);
    s.until(|n| n.scene.objects().len() == 1);
    std::fs::remove_dir_all(&folder).unwrap();
    s.window.desk().run("select", [("objects", "Plate".into())]);
    s.until(|n| n.picked.len() == 1);
    s.go(view(&s).middle());
    s.key("Home");
    s.until(|_| true);
    s.key("Tab");
    let v = view(&s);
    for through in [true, false] {
        s.window.look().see_through = through;
        let mut took = Duration::MAX;
        let mut slowest = Duration::ZERO;
        for _ in 0..3 {
            s.window.desk().run(
                "select_parts",
                [("parts", Value::List([].into())), ("stay", true.into())],
            );
            s.until(|n| n.parts.is_empty());
            s.go([v.x + 5.0, v.y + 60.0]);
            s.key("B");
            s.press();
            s.go(v.middle());
            s.go([v.right() - 5.0, v.bottom() - 5.0]);
            let began = Instant::now();
            s.step(vec![Event::Release(Button::Left)]);
            slowest = slowest.max(began.elapsed());
            while s.now().parts.is_empty() {
                assert!(
                    began.elapsed() < Duration::from_secs(60),
                    "{:?}",
                    s.window.desk().notice()
                );
                std::thread::sleep(Duration::from_micros(500));
                s.step(vec![]);
            }
            took = took.min(began.elapsed());
            s.until(|_| true);
        }
        println!(
            "a box over {} parts, through: {through}: {took:?}, the longest picture {slowest:?}",
            s.now().parts.len()
        );
        let many = s.now().parts.len();
        // of a pocket one sees the rim, two walls and the edge between them, and sometimes a bit of the floor
        let right = if through {
            many == 26 + 25 * pockets
        } else {
            (11 * pockets..14 * pockets).contains(&many)
        };
        assert!(right, "{many} parts");
        let most = Duration::from_millis(if cfg!(debug_assertions) { 1000 } else { 50 });
        assert!(took < most && slowest < most, "{took:?}, the window {slowest:?}");
        // all of them are drawn, not the last 200 only
        let [seen, hidden] = marks(&mut s).map(|all| all.len());
        let lines = seen + hidden;
        assert!(lines > 8 * pockets, "{lines} marks for {many} parts");
        assert!(!through || hidden > 4 * pockets, "{hidden} of {lines} are hidden");
        let began = Instant::now();
        s.step(vec![]);
        println!("a picture with {lines} marks: {:?}", began.elapsed());
    }
    // when others are picked the marks don't go out until the new ones are worked out
    let before = s.now().parts.clone();
    s.window.desk().run("parts_grow", []);
    let mut after = 0;
    while after < 20 {
        after += usize::from(s.now().parts.len() != before.len());
        let [seen, hidden] = marks(&mut s).map(|all| all.len());
        assert!(seen + hidden > pockets, "{seen} marks, {after} pictures after");
    }
}

/// The lines of picked parts in a picture, by how long they are: those that are seen, and those that something hides.
fn marks(s: &mut Stage) -> [Vec<f32>; 2] {
    let picture = s.step(vec![]);
    let lines = |colors: [orrastra_ui::Color; 2]| {
        let all = picture
            .frame()
            .quads
            .iter()
            .filter(|q| q.kind == 4 && colors.contains(&q.color));
        all.map(|q| (q.uv[2] - q.uv[0]).hypot(q.uv[3] - q.uv[1])).collect()
    };
    let all = [t::AMBER, t::VALUE];
    [lines(all), lines(all.map(|c| c.thin(0.22)))]
}

/// Two cubes of 1 m side by side, the first one picked as a whole, and nothing in the hand.
fn two_cubes(s: &mut Stage) {
    let desk = s.window.desk().clone();
    for x in [-1.0, 1.0] {
        desk.run("add_cube", []);
        desk.run("move", [("by", [x, 0.0, 0.0].into())]);
    }
    s.until(|n| n.scene.objects().len() == 2);
    look_at_all(s);
    s.key("Escape");
    assert_eq!(s.window.look().tool, None);
}

/// It took three clicks: one let go of the part, one of the object, and the third picked.
#[test]
fn one_click_goes_on_with_another_object() {
    let mut s = Stage::new();
    two_cubes(&mut s);
    let [a, b] = [[-1.0, -0.5, 0.5], [1.0, -0.5, 0.5]].map(|p| at(&mut s, p));
    let on = |n: &State| n.parts.iter().map(|p| p.object.clone().unwrap()).collect::<Vec<_>>();
    // the object, and at once after the key its face, at the same place
    s.click(a);
    s.until(|n| n.picked.len() == 1);
    let first = s.now().picked[0].clone();
    s.key("Tab");
    s.press();
    s.release();
    s.until(|n| many(n) == [0, 0, 1]);
    assert_eq!(on(&s.now()), std::slice::from_ref(&first));
    s.click(b);
    s.until(|n| on(n).iter().all(|o| *o != first));
    let now = s.now();
    assert_eq!((many(&now), now.picked.len()), ([0, 0, 1], 1));
    assert_ne!(now.picked[0], first);
    // with Shift both stay
    s.hold("Shift");
    s.click(a);
    s.hold("");
    s.until(|n| many(n) == [0, 0, 2] && n.picked.len() == 2);
    // a click with only points says why nothing comes of it
    s.window.desk().run("select", [("objects", Value::Text(first))]);
    s.until(|n| n.parts.is_empty() && n.picked.len() == 1);
    s.key("1");
    s.go([a[0] + 2.0, a[1]]);
    s.until(|_| true);
    s.click(a);
    s.until(|_| true);
    let said = s.window.desk().notice().unwrap().text;
    assert!(said.starts_with("Only points"), "{said}");
}

/// The form wrote down that no object was meant, so what was saved was lost.
#[test]
fn a_pick_is_saved_with_the_form_and_comes_back() {
    let mut s = Stage::new();
    block(&mut s);
    let front = at(&mut s, [0.0, -0.5, 0.2]);
    s.click(front);
    s.until(|n| many(n) == [0, 0, 1]);
    let form = |s: &mut Stage, of: &str| {
        s.key("F3");
        s.write(of);
        s.key("Return");
    };
    form(&mut s, "save selection");
    assert!(
        s.find("Objects")
            .is_none_or(|n| n.0.role() != orrastra_ui::accesskit::Role::TextInput)
    );
    // without a name it says so, and is there again
    s.key("Return");
    s.until(|_| true);
    assert!(s.window.desk().notice().unwrap().text.contains("needs a name"));
    s.write("Front");
    s.key("Return");
    s.until(|n| n.scene.top("selections").is_some());
    s.window.desk().run("select_none", []);
    s.until(|n| n.parts.is_empty());
    form(&mut s, "select saved");
    s.key("Return");
    s.until(|n| many(n) == [0, 0, 1] && n.picked.len() == 1);
}

/// It was drawn in full through the solid.
#[test]
fn what_the_shape_hides_of_an_edge_is_drawn_faint() {
    let mut s = Stage::new();
    let desk = s.window.desk().clone();
    // a post through the middle of a plate hides a part of the plate's upper edge at the back
    desk.run("add_cube", []);
    desk.run("scale", [("by", [1.0, 1.0, 0.2].into())]);
    desk.run("add_cube", []);
    desk.run("scale", [("by", [0.2, 0.2, 1.0].into())]);
    desk.run("select", [("objects", "Cube".into()), ("how", "more".into())]);
    desk.run("join", []);
    s.until(|n| n.scene.objects().len() == 1 && n.picked.len() == 1);
    look_at_all(&mut s);
    let mut camera = camera(&s);
    s.key("2");
    let back = at(&mut s, [0.4, 0.5, 0.6]);
    s.click(back);
    s.until(|n| many(n) == [0, 1, 0]);
    s.go([5.0, 5.0]);
    s.until(|_| true);
    photo(&mut s, &mut camera, "hidden-edge");
    let [seen, hidden] = marks(&mut s);
    let [seen, hidden]: [f32; 2] = [seen, hidden].map(|all| all.iter().sum());
    // the post is a fifth as wide as the plate
    let part = hidden / (seen + hidden);
    assert!((0.15..0.35).contains(&part), "{hidden} of {} are hidden", seen + hidden);
}

/// A part stands on a floor: a box from beside it begins on the floor's face, and is still a box.
#[test]
fn a_box_begins_on_what_lies_behind() {
    let mut s = Stage::new();
    let desk = s.window.desk().clone();
    desk.run("add_cube", []);
    s.until(|n| n.picked.len() == 1);
    look_at_all(&mut s);
    s.key("Escape");
    let cube = s.now().picked[0].clone();
    desk.run("add_cube", []);
    desk.run("scale", [("by", [30.0, 30.0, 0.1].into())]);
    desk.run("move", [("by", [0.0, 0.0, -0.6].into())]);
    desk.run("select", [("objects", Value::Text(cube.clone()))]);
    s.until(|n| n.scene.objects().len() == 2 && *n.picked == [cube.clone()]);
    s.key("Tab");
    let v = view(&s);
    let from = [v.x + 60.0, v.bottom() - 15.0];
    s.go(from);
    s.until(|_| true);
    s.drag(from, [v.right() - 60.0, v.y + 80.0]);
    s.until(|n| !n.parts.is_empty());
    let all_on_it = s.now().parts.iter().all(|p| p.object.as_ref() == Some(&cube));
    assert!(all_on_it && s.now().parts.len() > 10, "{}", s.now().parts.len());
}
