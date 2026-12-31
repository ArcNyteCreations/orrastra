// SPDX-License-Identifier: GPL-3.0-or-later
//! Picking and dragging in the 3D view, as a hand and keys do it.

mod stage;

use std::time::{Duration, Instant};

use orrastra_core::{Editor, State};
use orrastra_nodes::{Time, places};
use orrastra_scene::{Name, Scene, Value};
use orrastra_ui::{Button, Event, Rect, rect};
use orrastra_window::{Inner, Spot};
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

/// Where an object's origin is.
fn stands(scene: &Scene, id: &Name) -> [f64; 3] {
    places(scene, Time::first(scene)).frame(id).unwrap().at
}

fn picked(s: &Stage) -> Vec<String> {
    let now = s.now();
    now.picked.iter().map(|p| now.scene.label(p).to_string()).collect()
}

fn active(s: &Stage) -> Option<String> {
    let now = s.now();
    now.active.as_ref().map(|p| now.scene.label(p).to_string())
}

/// Cubes of 1 m with these middles, called Cube, Cube.001 and so on. None is picked.
fn cubes(s: &mut Stage, all: &[[f64; 3]]) {
    for by in all {
        s.window.desk().run("add_cube", []);
        let by = [by[0], by[1], by[2] - 0.5]; // a new one stands on the ground
        s.window.desk().run("move", [("by", by.into())]);
    }
    s.window.desk().run("select_none", []);
    let many = all.len();
    s.until(move |n| n.scene.objects().len() == many && n.picked.is_empty());
}

fn drag(s: &mut Stage, from: [f32; 2], to: [f32; 2]) {
    s.go(from);
    s.press();
    for i in 1..=5 {
        s.go([0, 1].map(|k| from[k] + (to[k] - from[k]) * i as f32 / 5.0));
    }
}

/// All a tool could change.
fn all_of(n: &State) -> impl PartialEq + std::fmt::Debug + use<> {
    let names = (n.picked.clone(), n.active.clone(), n.nodes.clone());
    (n.scene.write(), names, n.undo.clone(), n.redo.clone())
}

/// The rule every tool goes by: given up at any moment, all is as it was; kept, it is one step; nothing done is none.
#[test]
fn every_tool_gives_back_what_was_there() {
    let mut s = Stage::new();
    cubes(&mut s, &[[0.0, -1.0, 0.5], [0.0, 1.0, 0.5]]);
    s.window
        .desk()
        .run("move", [("objects", "Cube".into()), ("by", [0.0, 0.0, 1.0].into())]);
    s.window.desk().run("undo", []);
    s.key("A");
    s.until(|n| n.picked.len() == 2 && n.redo.is_some());
    let was = all_of(&s.now());
    let v = view(&s);
    let [x, y] = v.middle();
    let start = [x + 100.0, y];
    let far = [x + 160.0, y + 40.0];
    type Do = fn(&mut Stage);
    let ends: [(&str, Do); 3] = [
        ("Escape", |s| s.key("Escape")),
        ("right click", |s| {
            s.step(vec![Event::Press(Button::Right, 1)]);
            s.step(vec![Event::Release(Button::Right)]);
        }),
        ("another window", |s| {
            s.step(vec![Event::Away]);
        }),
    ];
    let moments: [(&str, Do); 5] = [
        ("at once", |_| {}),
        ("on an axis", |s| s.key("X")),
        ("while typing", |s| s.write("2")),
        ("after an arrow", |s| s.key("Right")),
        ("as another tool", |s| {
            s.key("R");
            s.until(|_| true);
        }),
    ];
    // tools of keys
    for key in ["G", "S", "R"] {
        for (when, then) in moments {
            for (how, end) in ends {
                s.go(start);
                s.key(key);
                s.go(far);
                then(&mut s);
                end(&mut s);
                s.until(|_| true);
                assert_eq!(all_of(&s.now()), was, "{key} given up {when} by {how}");
            }
        }
    }
    // tools that a drag starts, and picking
    for tool in [
        "tool_move",
        "tool_rotate",
        "tool_scale",
        "tool_shape",
        "select_box",
        "select_lasso",
        "tool_select",
    ] {
        for (how, end) in ends {
            let run = orrastra_core::command(tool).unwrap().run;
            let orrastra_core::Run::Window(run) = run else { panic!() };
            run(s.window.look(), &Default::default());
            drag(&mut s, start, far);
            end(&mut s);
            s.release();
            s.until(|_| true);
            assert_eq!(all_of(&s.now()), was, "{tool} given up by {how}");
        }
        s.window.look().tool = None;
    }
    // kept, but nothing was done
    for key in ["G", "R", "S"] {
        s.go(start);
        s.key(key);
        s.go(far);
        s.go(start);
        s.press();
        s.release();
        s.until(|_| true);
        assert_eq!(all_of(&s.now()), was, "{key} there and back");
    }
    // kept: one step, and the click that keeps it picks nothing
    for (key, name) in [("G", "Move"), ("R", "Rotate"), ("S", "Scale")] {
        s.go(start);
        s.key(key);
        s.go([x + 130.0, y + 10.0]);
        s.go(far);
        s.press();
        s.release();
        s.until(|n| n.undo.as_deref().is_some_and(|u| u.starts_with(name)));
        assert_eq!(s.now().picked.len(), 2);
        s.key("Ctrl+Z");
        s.until(|n| n.redo.as_deref().is_some_and(|u| u.starts_with(name)));
        let now = s.now();
        assert_eq!((now.scene.write(), now.picked.len()), (was_scene(&s), 2));
    }
    // a copy that is given up stays, as in Blender, and is one step
    s.go(start);
    s.key("Shift+D");
    s.go(far);
    s.key("Escape");
    s.until(|n| n.scene.objects().len() == 4);
    assert!(s.window.desk().notice().unwrap().text.contains("The copy is there"));
    let now = s.now();
    let mut places: Vec<_> = now
        .scene
        .objects()
        .iter()
        .map(|(id, _)| stands(&now.scene, id))
        .collect();
    places.sort_by(|a, b| a[1].total_cmp(&b[1]));
    assert!(places[0] == places[1] && places[2] == places[3], "{places:?}");
    s.key("Ctrl+Z");
    s.until(|n| n.scene.objects().len() == 2);
}

fn was_scene(s: &Stage) -> String {
    s.now().scene.write()
}

/// What is typed is what comes: numbers for each axis, units, sums, signs, and the bar says it.
#[test]
fn numbers_are_typed_while_dragging() {
    let mut s = Stage::new();
    cubes(&mut s, &[[0.0, 0.0, 0.0]]);
    s.key("A");
    s.until(|n| n.picked.len() == 1);
    let middle = view(&s).middle();
    let place = |s: &Stage| {
        let now = s.now();
        stands(&now.scene, &now.picked[0])
    };
    let mut goes = |keys: &[&str], to: [f64; 3]| {
        s.go(middle);
        s.key("G");
        s.go([middle[0] + 50.0, middle[1]]);
        for key in keys {
            match key.strip_prefix('\'') {
                Some(text) => s.write(text),
                None => s.key(key),
            }
        }
        s.key("Return");
        s.until(|_| true);
        let now = place(&s);
        assert!((0..3).all(|i| (now[i] - to[i]).abs() < 1e-9), "{keys:?} gave {now:?}");
        s.key("Ctrl+Z");
        s.until(|_| true);
    };
    goes(&["'1.5"], [1.5, 0.0, 0.0]);
    goes(&["'1", "Tab", "'2", "Tab", "'3", "'-"], [1.0, 2.0, -3.0]);
    goes(&["Z", "'25 cm"], [0.0, 0.0, 0.25]);
    goes(&["'4", "Y", "'/"], [0.0, 0.25, 0.0]);
    goes(&["X", "'=1/4+2*3"], [6.25, 0.0, 0.0]);
    goes(&["Shift+X", "'1", "Tab", "'2"], [0.0, 1.0, 2.0]);
    goes(&["Y", "'12", "Backspace"], [0.0, 1.0, 0.0]);
    // with nothing left of what was typed the mouse has it again, and the arrows go in steps
    s.go(middle);
    s.key("G");
    s.key("X");
    s.write("3");
    s.key("Backspace");
    s.key("Right");
    s.key("Shift+Right");
    s.key("Return");
    s.until(|_| true);
    let now = place(&s)[0].abs();
    assert!((now - 0.11).abs() < 1e-9, "{now}");
    // a number without a unit is in what the scene shows
    s.window.desk().run("set_units", [("length_unit", "cm".into())]);
    s.until(|n| &*n.scene.units().length == "cm");
    s.key("G");
    s.key("Z");
    s.write("25");
    s.key("Return");
    s.until(|_| true);
    let now = place(&s)[2];
    assert!((now - 0.25).abs() < 1e-9, "{now}");
}

/// Tab beside the view sends the keys to a button. What was typed for a tool after that was lost without a word.
#[test]
fn numbers_reach_a_tool_after_tab() {
    let mut s = Stage::new();
    cubes(&mut s, &[[0.0, 0.0, 0.0]]);
    s.key("A");
    s.until(|n| n.picked.len() == 1);
    let beside = view(&s);
    s.go([beside.right() + 60.0, beside.middle()[1]]);
    s.key("Tab");
    assert!(s.window.ui.focus.is_some());
    s.go(view(&s).middle());
    for key in ["G", "X", "5", "Return"] {
        s.key(key);
    }
    s.until(|n| (stands(&n.scene, &n.picked[0])[0] - 5.0).abs() < 1e-9);
}

/// A field that waits for an object gets the one that is clicked, and the pick stays as it is.
#[test]
fn a_field_takes_what_is_clicked() {
    let mut s = Stage::new();
    cubes(&mut s, &[[0.0, 0.0, 0.0], [0.0, 3.0, 0.0]]);
    let now = s.now();
    let ids: Vec<_> = now.scene.objects().iter().map(|(id, _)| id.clone()).collect();
    let near = |id: &Name| stands(&now.scene, id)[1] < 1.0;
    let (parent, child) = if near(&ids[0]) {
        (&ids[0], &ids[1])
    } else {
        (&ids[1], &ids[0])
    };
    s.window
        .desk()
        .run("select", [("objects", (&**child).into()), ("how", "new".into())]);
    s.until(|n| *n.picked == [child.clone()]);
    s.click_on("Filter settings");
    s.write("parent");
    s.until(|_| true);
    s.click_on("Pick by Clicking");
    let middle = view(&s).middle();
    s.click(middle);
    s.until(|n| n.scene.objects().get(child).unwrap().parent() == Some(parent));
    assert_eq!(s.now().picked.iter().collect::<Vec<_>>(), [child]);
}

#[test]
fn clicks_go_deeper_and_a_list_shows_all() {
    let mut s = Stage::new();
    let camera = s.window.look().view().camera;
    s.step(vec![]);
    let [_, _, back] = camera.axes();
    // three in one line from the eye
    let line = |far: f64| std::array::from_fn(|i| -back[i] * far);
    cubes(&mut s, &[line(0.0), line(3.0), line(-2.5)]);
    let spot = at(&mut s, line(0.0));
    let hover = |s: &mut Stage| {
        s.until(|_| true);
        let picture = s.step(vec![]);
        let hover = picture.shown().unwrap().hover.clone();
        hover.map(|h| s.now().scene.label(&h).to_string())
    };
    s.go(spot);
    for name in ["Cube.002", "Cube", "Cube.001", "Cube.002"] {
        // what lights up is what the click takes
        assert_eq!(hover(&mut s).as_deref(), Some(name));
        s.press();
        s.release();
        s.until(|n| !n.picked.is_empty());
        assert_eq!(picked(&s), [name]);
    }
    // the mouse moved: the nearest again
    s.click([spot[0] + 1.0, spot[1]]);
    s.until(|_| true);
    assert_eq!(picked(&s), ["Cube.002"]);
    // with Shift: added; the active one: out; then in the list, all three
    s.held[1] = true;
    s.click([spot[0] + 1.0, spot[1]]);
    s.until(|_| true);
    s.held[1] = false;
    assert!(picked(&s).is_empty());
    s.held[2] = true;
    s.click(spot);
    s.held[2] = false;
    s.until(|_| true);
    s.step(vec![]);
    let was = s.window.look().view().camera;
    for _ in 0..3 {
        s.key("Down");
    }
    assert_eq!(hover(&mut s).as_deref(), Some("Cube.001"));
    s.key("Return");
    s.until(|n| n.picked.len() == 1);
    assert_eq!(
        (picked(&s), active(&s)),
        (vec!["Cube.001".into()], Some("Cube.001".into()))
    );
    assert_eq!(s.window.look().view().camera, was);
    // nothing there: nothing picked, but with Shift it all stays
    let v = view(&s);
    let empty = [v.x + 300.0, v.bottom() - 80.0];
    s.held[1] = true;
    s.click(empty);
    s.held[1] = false;
    s.until(|_| true);
    assert_eq!(picked(&s).len(), 1);
    s.click(empty);
    s.until(|n| n.picked.is_empty());
}

#[test]
fn boxes_and_lassos_take_what_they_touch() {
    let mut s = Stage::new();
    cubes(&mut s, &[[0.0, -3.0, 0.0], [0.0, 0.0, 0.0], [0.0, 3.0, 0.0]]);
    let places = [-3.0, 0.0, 3.0].map(|y| at(&mut s, [0.0, y, 0.0]));
    let around = |i: usize, r: f32| {
        let [x, y] = places[i];
        ([x - r, y - r], [x + r, y + r])
    };
    // begun beside it: from on a picked one the drag moves that
    let beside = [[400.0, 560.0], [700.0, 520.0], [900.0, 420.0]];
    let onto = |i: usize| (beside[i], places[i]);
    let boxed = |s: &mut Stage, (from, to): ([f32; 2], [f32; 2]), held: [bool; 3]| {
        drag(s, from, to);
        s.held = held;
        s.release();
        s.held = [false; 3];
        s.until(|_| true);
        let mut all = picked(s);
        all.sort();
        all
    };
    let (new, more, less, both) = (
        [false; 3],
        [false, true, false],
        [true, false, false],
        [true, true, false],
    );
    // touching is enough, whichever way the box is drawn
    assert_eq!(boxed(&mut s, around(0, 10.0), new), ["Cube"]);
    assert_eq!(boxed(&mut s, onto(1), more), ["Cube", "Cube.001"]);
    let (low, high) = onto(2);
    assert_eq!(boxed(&mut s, (low, high), more).len(), 3);
    assert_eq!(boxed(&mut s, onto(0), less), ["Cube.001", "Cube.002"]);
    assert_eq!(boxed(&mut s, onto(1), both), ["Cube.001"]);
    // wholly inside: a box over a part of it is not enough
    s.window.look().wholly = true;
    assert!(boxed(&mut s, onto(1), new).is_empty());
    assert!(boxed(&mut s, around(1, 150.0), new).contains(&"Cube.001".into()));
    s.window.look().wholly = false;
    // a lasso around the first and the last, past the one between them
    s.key("A");
    s.held[0] = true;
    s.go([places[0][0] - 20.0, places[0][1]]);
    s.press();
    let [a, _, c] = places;
    let under = view(&s).bottom() - 60.0;
    for p in [
        [a[0] - 20.0, a[1] - 15.0],
        [a[0] + 20.0, a[1] - 15.0],
        [a[0] + 20.0, under - 10.0],
        [c[0] - 20.0, under - 10.0],
        [c[0] - 20.0, c[1] - 15.0],
        [c[0] + 20.0, c[1] - 15.0],
        [c[0] + 20.0, under],
        [a[0] - 20.0, under],
    ] {
        s.go(p);
    }
    s.release();
    s.held[0] = false;
    s.until(|n| n.picked.len() == 2);
    let mut all = picked(&s);
    all.sort();
    assert_eq!(all, ["Cube", "Cube.002"]);
}

/// A box over 50,000 objects, while the window goes on.
#[test]
fn a_box_over_a_huge_scene_is_quick() {
    const MANY: usize = 50_000;
    let mut s = Stage::new();
    cubes(&mut s, &[[0.0; 3]]);
    let mut scene: Scene = s.now().scene.clone();
    let (_, cube) = scene
        .objects()
        .iter()
        .next()
        .map(|(id, o)| (id.clone(), o.clone()))
        .unwrap();
    for i in 1..MANY {
        let mut object = (*cube).clone();
        let place = [(i % 224) as f64 * 1.5 - 168.0, (i / 224) as f64 * 1.5 - 168.0, 0.0];
        object.set("location", place.into());
        object.set("label", format!("Part {i}").as_str().into());
        scene.set_object(&format!("part{i}"), object);
    }
    let folder = std::env::temp_dir().join(format!("orrastra picking {}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("many.orrastra");
    std::fs::write(&file, scene.write()).unwrap();
    s.window
        .desk()
        .run("load_scene", [("path", file.to_string_lossy().as_ref().into())]);
    s.until(|n| n.scene.objects().len() == MANY);
    std::fs::remove_dir_all(&folder).unwrap();
    s.key("Home");
    s.until(|_| true);
    let v = view(&s);
    let mut took = Duration::MAX;
    let mut slowest = Duration::ZERO;
    for _ in 0..3 {
        s.key("Alt+A");
        s.until(|n| n.picked.is_empty());
        s.key("B");
        drag(&mut s, [v.x + 5.0, v.y + 60.0], [v.right() - 5.0, v.bottom() - 5.0]);
        let began = Instant::now();
        s.step(vec![Event::Release(Button::Left)]);
        slowest = slowest.max(began.elapsed());
        while s.now().picked.len() < MANY / 2 {
            assert!(
                began.elapsed() < Duration::from_secs(20),
                "{} picked",
                s.now().picked.len()
            );
            std::thread::sleep(Duration::from_micros(500));
            s.step(vec![]);
        }
        took = took.min(began.elapsed());
        s.until(|_| true);
    }
    println!("a box over {MANY} objects: {took:?}; the window's longest picture {slowest:?}");
    let slow = if cfg!(debug_assertions) { 20 } else { 1 };
    assert!(took < Duration::from_millis(50) * slow, "{took:?}");
}

/// Rules look at what the view shows, and saved selections come back.
#[test]
fn rules_pick_in_this_view() {
    let mut s = Stage::new();
    cubes(&mut s, &[[0.0, -3.0, 0.0], [0.0; 3], [0.0, 3.0, 0.0]]);
    s.window.desk().run("select", [("objects", "Cube,Cube.001".into())]);
    s.until(|n| n.picked.len() == 2);
    s.go(view(&s).middle());
    s.key("/");
    s.key("Alt+A");
    s.key("A");
    s.until(|n| n.picked.len() == 2);
    s.key("/");
    s.key("A");
    s.until(|n| n.picked.len() == 3);
    s.window.desk().run("select", [("objects", "Cube.002".into())]);
    s.window.desk().run("save_selection", [("name", "Last".into())]);
    s.window.desk().run("select_all", []);
    s.until(|n| n.picked.len() == 3 && n.scene.top("selections").is_some());
    s.key("F3");
    s.write("select saved");
    s.key("Return");
    s.click_on("Last");
    s.key("Escape");
    s.window.desk().run("select_saved", [("name", "Last".into())]);
    s.until(|n| n.picked.len() == 1);
    assert_eq!(picked(&s), ["Cube.002"]);
}

/// Pictures to look at: picked, active, hover, behind something, and a tool that runs.
#[test]
fn pictures_of_picking() {
    let mut s = Stage::new();
    s.step(vec![]);
    cubes(
        &mut s,
        &[[0.0, -1.6, 0.5], [0.0, 0.0, 0.5], [0.0, 1.6, 0.5], [-2.0, 0.4, 0.5]],
    );
    s.window
        .desk()
        .run("select", [("objects", "Cube,Cube.003,Cube.001".into())]);
    s.until(|n| n.picked.len() == 3);
    let spot = at(&mut s, [0.0, 1.6, 0.6]);
    s.go(spot);
    s.until(|_| true);
    let mut camera = Camera::new(&s);
    for _ in 0..5 {
        camera.take(&mut s);
        std::thread::sleep(Duration::from_millis(60));
    }
    camera.save(&mut s, "picking");
    s.window.look().keys = true;
    s.key("G");
    s.key("Y");
    s.go([spot[0] + 90.0, spot[1] + 20.0]);
    s.down = vec!["KeyY".trim_start_matches("Key").into()];
    s.until(|_| true);
    camera.save(&mut s, "dragging");
    s.down.clear();
    s.write("1.5");
    s.until(|_| true);
    camera.save(&mut s, "typing");
    s.key("Escape");
    s.held[2] = true;
    s.click(spot);
    s.held[2] = false;
    s.until(|_| true);
    camera.save(&mut s, "list");
}

/// The view in a window of its own: what is asked in one window opens in that one, and a tool that is asked for in the other
/// takes keys there and the mouse in the view.
#[test]
fn a_tool_goes_from_one_window_to_the_view_in_another() {
    let mut s = Stage::new();
    cubes(&mut s, &[[0.0, 0.0, 0.0]]);
    let main = s.size;
    let inner = Inner {
        area: rect(0.0, 0.0, main[0], main[1]),
        scale: 1.0,
    };
    let spot = Spot {
        at: Some([0, 0]),
        size: main,
        maximized: false,
    };
    s.window.placed(0, spot, Some(inner));
    s.step(vec![]);
    let panel = s.find("3D View").unwrap().1;
    s.drag([panel.x + 15.0, panel.y + 18.0], [main[0] + 300.0, 300.0]);
    let [_, (1, there)] = s.window.windows()[..] else {
        panic!("the view has no window")
    };
    let go_to = |s: &mut Stage, window: u32| {
        (s.at, s.size) = (window, if window == 0 { main } else { there.size });
        s.mouse = [-1.0; 2];
        s.step(vec![]);
    };
    go_to(&mut s, 1);
    let cube = at(&mut s, [0.0; 3]);

    // the menu under the right button: the other window is drawn first, and leaves it alone
    s.go(cube);
    s.step(vec![Event::Press(Button::Right, 1)]);
    s.step(vec![Event::Release(Button::Right)]);
    std::thread::sleep(Duration::from_millis(50));
    go_to(&mut s, 0);
    assert!(s.find("Duplicate").is_none(), "the menu is in the wrong window");
    go_to(&mut s, 1);
    s.until(|n| n.picked.len() == 1);
    assert!(s.find("Duplicate").is_some(), "there is no menu");
    s.key("Escape");

    let x = |s: &Stage| stands(&s.now().scene, &s.now().picked[0])[0];
    go_to(&mut s, 0);
    let list = s.find("Objects").unwrap().1;
    // numbers and keys, all in the window without the view
    s.go([list.middle()[0], list.bottom() - 20.0]);
    s.key("G");
    s.write("1.5");
    s.key("Return");
    s.until(|_| true);
    assert_eq!(x(&s), 1.5);
    s.key("G");
    s.write("7");
    s.until(|_| true);
    assert_eq!(x(&s), 8.5);
    s.key("Escape");
    s.until(|_| true);
    assert_eq!(x(&s), 1.5, "Escape gives it back");
    s.key("G");
    s.write("7");
    s.until(|_| true);
    s.window.show(Editor::Python, true);
    s.step(vec![]);
    let code = s.find("Python code").unwrap().1.middle();
    s.go(code);
    s.step(vec![Event::Press(Button::Right, 1)]);
    s.step(vec![Event::Release(Button::Right)]);
    s.until(|_| true);
    assert_eq!(
        s.window.doing(),
        None,
        "a script has the keys now, and the tool went on"
    );
    assert_eq!(x(&s), 1.5);
    s.window.show(Editor::Python, false);
    s.key("Escape");

    // begun there, done with the mouse in the view
    s.key("G");
    go_to(&mut s, 1);
    s.go(cube);
    s.go([cube[0] + 100.0, cube[1]]);
    s.press();
    s.release();
    s.until(|_| true);
    assert_ne!(x(&s), 1.5);
    let kept = x(&s);
    s.go([cube[0] - 100.0, cube[1]]);
    s.until(|_| true);
    assert_eq!(x(&s), kept, "the click kept it");
}

/// Another scene as one object in this one, and one of the things in it that is another here. Its file is left alone.
#[test]
fn one_thing_of_a_linked_scene_can_be_another() {
    let mut street = Scene::new();
    street.set_node(
        "house",
        orrastra_scene::Node::new("field_box", Default::default(), [0.0; 2]),
    );
    for (id, y) in [("left", -3.0), ("middle", 0.0), ("right", 3.0)] {
        let mut house = orrastra_scene::Object::new(id, Some("house"));
        house.set("location", [0.0, y, 0.0].into());
        street.set_object(id, house);
    }
    let folder = std::env::temp_dir().join(format!("orrastra street {}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("street.orrastra");
    orrastra_scene::save(&street, &path, orrastra_scene::How::default()).unwrap();
    let before = std::fs::read(&path).unwrap();

    let mut s = Stage::new();
    s.window
        .desk()
        .run("link_scene", [("path", path.to_str().unwrap().into())]);
    s.until(|n| n.picked.len() == 1);
    let [middle, right] = [[0.0; 3], [0.0, 3.0, 0.0]].map(|p| at(&mut s, p));
    s.right_click(middle);
    s.until(|_| true);
    s.click_on("Change One Copy...");
    s.until(|n| n.scene.nodes().len() == 2);
    let step = s.now().scene.objects().iter().next().unwrap().1.node().unwrap().clone();
    s.window.desk().run(
        "set_node_param",
        [
            ("node", Value::Text(step)),
            ("param", "hide".into()),
            ("value", true.into()),
        ],
    );
    s.until(|n| {
        n.scene
            .nodes()
            .iter()
            .any(|(_, n)| n.setting("hide") == Some(&true.into()))
    });
    s.click([right[0], right[1] + 200.0]);
    s.until(|n| n.picked.is_empty());
    s.click(middle);
    s.until(|_| true);
    assert!(s.now().picked.is_empty(), "it is still there");
    s.click(right);
    s.until(|n| n.picked.len() == 1);
    assert_eq!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_dir_all(&folder).unwrap();
}

/// Of a scene too large to work in, only a part is loaded. A box stands for each of the rest, to be picked, moved and brought back,
/// and nothing of it is lost.
#[test]
fn what_is_not_loaded_is_still_there() {
    let mut s = Stage::new();
    cubes(&mut s, &[[0.0, -2.0, 0.5], [0.0, 2.0, 0.5]]);
    let [left, right] = [[0.0, -2.0, 0.5], [0.0, 2.0, 0.5]].map(|p| at(&mut s, p));
    s.click(left);
    s.until(|n| n.picked.len() == 1);
    let before = s.now().scene.clone();
    s.window.desk().run("load_only", []);
    let away = |n: &State| n.scene.objects().iter().filter(|(_, o)| o.unloaded().is_some()).count();
    s.until(move |n| away(n) == 1);
    let other = s.now().scene.called("Cube.001").next().unwrap().clone();
    let around = s.now().scene.objects().get(&other).unwrap().unloaded().unwrap();
    let [low, high] = around.expect("the shape was known");
    let fits = (0..3).all(|k| (low[k] + 0.5).abs() < 0.02 && (high[k] - 0.5).abs() < 0.02);
    assert!(fits, "the box is as large as the shape: {low:?} {high:?}");
    let shown = |s: &Stage| {
        let results = s.window.desk().engine().results("view");
        results.all.len()
    };
    assert_eq!(shown(&s), 1, "only one is worked out");

    // the middle of a box is empty, as that of an empty is
    s.click(right);
    s.until(|n| n.picked.is_empty());
    let corner = at(&mut s, [0.5, 1.5, 1.0]);
    s.click(corner);
    s.until(|n| n.picked.len() == 1);
    assert_eq!(picked(&s), ["Cube.001"]);
    s.window.desk().run("move", [("by", [0.0, 0.0, 1.0].into())]);
    s.until(|_| true);
    s.click_on("Load");
    s.until(move |n| away(n) == 0);
    assert_eq!(shown(&s), 2);
    s.window.desk().run("undo", []);
    s.window.desk().run("undo", []);
    s.window.desk().run("undo", []);
    s.until(|_| true);
    assert_eq!(s.now().scene.write(), before.write());
}

/// Another workspace comes while the hand is busy in the view of this one.
#[test]
fn nothing_goes_on_unseen_in_another_workspace() {
    let mut s = Stage::new();
    cubes(&mut s, &[[0.0, 0.0, 0.0]]);
    s.window.desk().run("select_none", []);
    s.until(|n| n.picked.is_empty());
    let v = view(&s);
    s.go([v.x + 60.0, v.y + 60.0]);
    s.press();
    s.go([v.x + 160.0, v.y + 160.0]);
    s.key("Ctrl+PageDown");
    s.go([v.right() - 60.0, v.bottom() - 60.0]);
    s.release();
    s.until(|_| true);
    assert_eq!(picked(&s), [""; 0], "the box went on in the other view");
}
