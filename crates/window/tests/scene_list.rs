// SPDX-License-Identifier: GPL-3.0-or-later
//! What a person does in the scene list with mouse and keys, and what they get.

mod stage;

use orrastra_core::State;
use orrastra_scene::{Name, Object};
use orrastra_ui::accesskit::{Role, Toggled};
use stage::Stage;

fn id(s: &State, label: &str) -> Name {
    let mut all = s.scene.collections().iter();
    let set = all.find(|(_, c)| c.label().is_some_and(|l| **l == *label));
    let object = || s.scene.called(label).next();
    let id = set.map(|(id, _)| id).or_else(object);
    id.unwrap_or_else(|| panic!("nothing is called {label}")).clone()
}

fn object(s: &State, label: &str) -> Object {
    Object::clone(s.scene.objects().get(&id(s, label)).unwrap())
}

/// The names of the collections an object is in.
fn inside(s: &State, label: &str) -> Vec<String> {
    let name = |c: &str| s.scene.collections().get(c).unwrap().label().unwrap().to_string();
    object(s, label).collections().map(name).collect()
}

fn picked(s: &State) -> Vec<String> {
    s.picked.iter().map(|p| s.scene.label(p).to_string()).collect()
}

/// [Garage] and [Kitchen], which is empty; in the garage four of a bench: Leg A to Leg D; Lamp in the scene itself.
fn bench() -> Stage {
    let mut s = Stage::new();
    let desk = s.window.desk().clone();
    let make = |shape: &str, label: &str| {
        desk.run(shape, []);
        desk.run("rename", [("label", label.into())]);
    };
    make("add_cone", "Lamp");
    desk.run("new_collection", [("label", "Kitchen".into())]);
    desk.run("pick_collections", [("collections", "".into())]);
    desk.run("new_collection", [("label", "Garage".into())]);
    for leg in ["Leg A", "Leg B", "Leg C", "Leg D"] {
        make("add_cylinder", leg);
    }
    desk.run("select", [("objects", "Lamp".into())]);
    s.until(|n| n.scene.objects().len() == 5 && picked(n) == ["Lamp"]);
    s
}

fn steps(s: &Stage) -> usize {
    s.window.desk().history().done.len()
}

fn eye(label: &str) -> String {
    format!("Show in View, {label}")
}

#[test]
fn things_are_dragged_into_collections() {
    let mut s = bench();
    let before = steps(&s);
    // a run of rows, then one more left out, then all of them dragged by one
    s.click_on("Leg A");
    s.hold("Shift");
    s.click_on("Leg D");
    s.hold("Ctrl");
    s.click_on("Leg C");
    s.hold("");
    s.until(|n| picked(n).len() == 3);
    s.drag(s.place("Leg B"), s.place("Kitchen"));
    s.until(|n| inside(n, "Leg A") == ["Kitchen"]);
    let now = s.now();
    assert_eq!(
        (inside(&now, "Leg D"), inside(&now, "Leg C")),
        (vec!["Kitchen".into()], vec!["Garage".into()])
    );
    assert_eq!(steps(&s), before + 1);
    // with Ctrl it is in both
    s.go(s.place("Leg C"));
    s.press();
    s.hold("Ctrl");
    s.go(s.place("Kitchen"));
    s.release();
    s.hold("");
    s.until(|n| inside(n, "Leg C") == ["Garage", "Kitchen"]);
    // a collection goes along with what is in it; into itself it doesn't
    s.drag(s.place("Kitchen"), s.place("Garage"));
    s.until(|n| n.scene.collection_line(&id(n, "Leg A")).count() == 0 && steps_in(n, "Kitchen") == 2);
    s.drag(s.place("Garage"), s.place("Kitchen"));
    s.until(|_| true);
    assert_eq!(steps_in(&s.now(), "Garage"), 1);
    // Escape lets go of what is dragged, and nothing happened
    let before = steps(&s);
    s.go(s.place("Lamp"));
    s.press();
    s.go(s.place("Kitchen"));
    s.key("Escape");
    s.release();
    s.until(|_| true);
    assert_eq!(steps(&s), before);
}

/// It happened: a click that slipped a little took all that was picked into the collection of that row.
#[test]
fn a_click_that_slips_moves_nothing() {
    let mut s = bench();
    s.click_on("Leg A");
    s.hold("Ctrl");
    s.click_on("Lamp");
    s.hold("");
    s.until(|n| picked(n).len() == 2);
    let before = steps(&s);
    let [x, y] = s.place("Leg A");
    s.drag([x, y], [x + 8.0, y]);
    s.drag(s.place("Garage"), [x + 8.0, s.place("Garage")[1]]);
    s.until(|_| true);
    assert_eq!(steps(&s), before);
}

/// Dropped on another object it goes along with that, and stands where it stood; dropped on its own collection it is free again.
#[test]
fn an_object_dropped_on_another_goes_along_with_it() {
    let mut s = bench();
    let parent = |n: &State, label: &str| object(n, label).parent().map(|p| n.scene.label(p).to_string());
    s.drag(s.place("Leg A"), s.place("Leg B"));
    s.until(|n| parent(n, "Leg A").as_deref() == Some("Leg B"));
    assert_eq!(inside(&s.now(), "Leg A"), ["Garage"]);
    // the other way round would go in a circle
    let before = steps(&s);
    s.drag(s.place("Leg B"), s.place("Leg A"));
    s.until(|_| true);
    assert_eq!(steps(&s), before);
    s.drag(s.place("Leg A"), s.place("Garage"));
    s.until(|n| parent(n, "Leg A").is_none());
    assert_eq!(steps(&s), before + 1);
}

#[test]
fn rows_are_put_in_order_by_hand() {
    let mut s = bench();
    s.click_on("Filter");
    s.click_on("Sort by Hand");
    s.key("Escape");
    s.until(|_| true);
    s.click_on("Leg A");
    s.hold("Ctrl");
    s.click_on("Leg C");
    s.hold("");
    s.until(|n| picked(n).len() == 2);
    // above a row that is carried along
    let [x, y] = s.place("Leg C");
    s.drag(s.place("Leg A"), [x, y - 6.0]);
    let order = |n: &State| -> Vec<String> {
        let all = n.scene.objects().in_order();
        all.iter().map(|(id, _)| n.scene.label(id).to_string()).collect()
    };
    s.until(|n| order(n) == ["Lamp", "Leg B", "Leg A", "Leg C", "Leg D"]);
}

/// It happened: a leg was picked and its collection hidden, and X over the view deleted what nobody saw.
#[test]
fn tools_in_the_view_leave_hidden_things_alone() {
    for way in ["the eye", "its collection", "key 1"] {
        let mut s = bench();
        s.click_on("Leg A");
        s.until(|n| picked(n) == ["Leg A"]);
        let view = [s.size[0] * 0.3, s.size[1] * 0.35];
        match way {
            "the eye" => s.click_on(&eye("Leg A")),
            "its collection" => s.click_on(&eye("Garage")),
            _ => {
                s.go(view);
                s.key("1");
            }
        }
        s.until(|n| !n.scene.shows(&object(n, "Leg A"), "view"));
        let before = steps(&s);
        s.go(view);
        s.key("G");
        s.go([view[0] + 90.0, view[1]]);
        s.key("Return");
        s.key("X");
        s.until(|_| true);
        assert_eq!(steps(&s), before, "hidden with {way}");
        let said = s.window.desk().notice().unwrap().text;
        assert!(said.starts_with("Leg A is hidden"), "{said}");
    }
    // of two only the one that shows; over the list the other too
    let mut s = bench();
    s.click_on("Leg A");
    s.hold("Ctrl");
    s.click_on("Leg B");
    s.hold("");
    s.until(|n| picked(n).len() == 2);
    s.window.desk().run(
        "set_switch",
        [
            ("objects", "Leg A".into()),
            ("switch", "view".into()),
            ("on", false.into()),
        ],
    );
    s.until(|n| !object(n, "Leg A").is("view"));
    s.go([s.size[0] * 0.3, s.size[1] * 0.35]);
    s.key("X");
    s.until(|n| n.scene.objects().len() == 4);
    assert!(s.now().scene.called("Leg A").next().is_some());
    s.click_on("Leg A");
    s.key("X");
    s.until(|n| n.scene.objects().len() == 3);
}

/// How deep a collection is.
fn steps_in(s: &State, label: &str) -> usize {
    s.scene.collection_line(&id(s, label)).count()
}

#[test]
fn switches_are_swept_in_one_step() {
    let mut s = bench();
    let before = steps(&s);
    s.drag(s.place(&eye("Leg A")), s.place(&eye("Leg C")));
    s.until(|n| !object(n, "Leg C").is("view"));
    let now = s.now();
    let eyes = ["Leg A", "Leg B", "Leg C", "Leg D"].map(|l| object(&now, l).is("view"));
    assert_eq!(eyes, [false, false, false, true]);
    assert_eq!(steps(&s), before + 1);
    s.key("Ctrl+Z");
    s.until(|n| object(n, "Leg A").is("view") && object(n, "Leg C").is("view"));
    // all that is picked goes along
    s.click_on("Leg B");
    s.hold("Ctrl");
    s.click_on("Leg D");
    s.hold("");
    s.until(|n| picked(n).len() == 2);
    s.click_on("Show in Renders, Leg D");
    s.until(|n| !object(n, "Leg B").is("render") && !object(n, "Leg D").is("render"));
    // a collection hides what is in it, and brings it back as it was
    s.click_on(&eye("Garage"));
    s.until(|n| !n.scene.shows(&object(n, "Leg A"), "view"));
    assert!(object(&s.now(), "Leg A").is("view"), "its own switch stays");
    let (node, _) = s.find(&eye("Garage")).unwrap();
    assert_eq!(node.toggled(), Some(Toggled::False));
    s.click_on(&eye("Garage"));
    s.until(|n| n.scene.shows(&object(n, "Leg A"), "view"));
}

#[test]
fn a_search_shows_where_things_are_and_escape_ends_it() {
    let mut s = bench();
    s.click_on("Search Objects");
    s.write("leg c");
    s.key("Return");
    s.until(|_| true);
    assert!(s.find("Leg C").is_some() && s.find("Garage").is_some());
    assert!(s.find("Leg B").is_none() && s.find("Lamp").is_none());
    s.go(s.place("Leg C"));
    s.key("A");
    s.until(|n| picked(n) == ["Leg C"]);
    s.key("Escape");
    s.until(|_| true);
    assert!(s.find("Leg B").is_some() && s.find("Lamp").is_some());
}

#[test]
fn names_are_typed_in_the_list() {
    let mut s = bench();
    s.click_on("Garage");
    s.key("F2");
    s.key("Ctrl+A");
    s.write("Shed");
    s.key("Return");
    s.until(|n| {
        n.scene
            .collections()
            .iter()
            .any(|(_, c)| c.label().is_some_and(|l| **l == *"Shed"))
    });
    s.click_on("Leg B");
    s.until(|n| picked(n) == ["Leg B"]);
    s.key("F2");
    s.key("Ctrl+A");
    s.write("Foot");
    s.key("Return");
    s.until(|n| n.scene.called("Foot").next().is_some());
    assert_eq!(inside(&s.now(), "Foot"), ["Shed"]);
}

/// The rows a person closed are closed when the scene is opened again. Closing them is no change to undo.
#[test]
fn closed_rows_stay_closed_and_keys_walk_over_them() {
    let mut s = bench();
    let before = steps(&s);
    s.click_on("Garage");
    s.key("Left");
    s.until(|_| true);
    assert!(s.find("Leg A").is_none());
    s.key("Down");
    s.until(|n| picked(n) == ["Lamp"]);
    s.key("Up");
    s.until(|n| n.collections.len() == 1);
    assert_eq!(steps(&s), before);
    let path = std::env::temp_dir().join(format!("orrastra-rows-{}.orrastra", std::process::id()));
    s.window
        .desk()
        .run("save_scene", [("path", path.to_str().unwrap().into())]);
    s.until(|n| n.file.is_some());
    s.window.chosen(orrastra_window::File::Open, Some(&path));
    let opened = s.now().opened;
    s.until(|n| n.opened != opened);
    s.until(|_| true);
    std::fs::remove_file(path).unwrap();
    assert!(s.find("Garage").is_some() && s.find("Leg A").is_none());
    // something in there is picked elsewhere: its row comes into sight
    s.window.desk().run("select", [("objects", "Leg D".into())]);
    s.until(|n| picked(n) == ["Leg D"]);
    s.until(|_| true);
    assert!(s.find("Leg D").is_some());
}

#[test]
fn menus_of_the_list_and_the_key_m_sort_things() {
    let mut s = bench();
    s.right_click(s.place("Garage"));
    s.click_on("Select Objects");
    s.until(|n| picked(n).len() == 5);
    s.click_on("Leg A");
    s.until(|n| picked(n) == ["Leg A"]);
    s.key("M");
    s.write("kitch");
    s.key("Return");
    s.until(|n| inside(n, "Leg A") == ["Kitchen"]);
    s.key("M");
    s.write("Attic");
    s.key("Return");
    s.until(|n| inside(n, "Leg A") == ["Attic"]);
    s.click_on("Attic");
    s.until(|n| n.collections.len() == 1);
    s.key("X");
    s.until(|n| inside(n, "Leg A").is_empty());
    assert_eq!(s.now().scene.objects().len(), 5, "what was in it is still there");
}

/// The window has 16 ms for a picture at 60 a second. The list may take a small part of that, however long it is.
#[test]
fn a_huge_list_is_scrolled_without_waiting() {
    let mut s = Stage::new();
    s.size = [3840.0, 2160.0];
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    let path = std::env::temp_dir().join(format!("orrastra-long-{}.orrastra", std::process::id()));
    let mut scene = s.now().scene.clone();
    let shape = object(&s.now(), "Cube").node().unwrap().clone();
    for i in 0..50_000 {
        let mut object = Object::new(&format!("Part {i}"), Some(&shape));
        object.set("location", [f64::from(i % 200), f64::from(i / 200), 0.0].into());
        scene.set_object(&format!("part{i}"), object);
    }
    orrastra_scene::save(&scene, &path, Default::default()).unwrap();
    s.window.chosen(orrastra_window::File::Open, Some(&path));
    s.step(vec![]);
    s.step(vec![]);
    if s.find("Don't Save").is_some() {
        s.click_on("Don't Save");
    }
    s.until(|n| n.scene.objects().len() == 50_001);
    s.until(|_| true);
    std::fs::remove_file(path).unwrap();
    let first = s.place("Part 3");
    let mut took = vec![];
    for _ in 0..60 {
        s.go(first);
        let began = std::time::Instant::now();
        s.step(vec![orrastra_ui::Event::Wheel([0.0, -250.0])]);
        took.push(began.elapsed());
        let tree = s.tree.as_ref().unwrap().nodes.iter();
        let rows = tree.filter(|(_, n)| n.role() == Role::TreeItem).count();
        assert!(rows > 25, "only {rows} rows are there");
    }
    took.sort();
    assert!(s.find("Part 3").is_none(), "it did not scroll");
    let slow = if cfg!(debug_assertions) { 15 } else { 1 };
    eprintln!("a picture takes {:?}, the slowest {:?}", took[30], took[59]);
    assert!(took[30].as_millis() < 5 * slow, "a picture takes {:?}", took[30]);
}

/// What the menu of a row has for the object it is about, and what it leaves on it.
#[test]
fn the_menu_of_a_row_copies_locks_and_writes_a_note() {
    let mut s = bench();
    s.right_click(s.place("Leg B"));
    s.click_on("Copy");
    s.until(|_| true);
    let copied = s.window.desk().take_copied().expect("it is on the clipboard").piece;
    s.right_click(s.place("Leg B"));
    s.click_on("Paste");
    assert!(s.window.wants_objects());
    s.window.paste(&copied);
    s.until(|n| n.scene.objects().len() == 6);

    s.right_click(s.place("Leg B"));
    s.click_on("Lock");
    s.until(|n| !object(n, "Leg B").is("selectable"));
    s.step(vec![]);
    assert!(s.find("Locked, Leg B").is_some(), "the row shows that it is locked");
    s.right_click(s.place("Leg B"));
    s.click_on("Unlock");
    s.until(|n| object(n, "Leg B").is("selectable"));
    s.step(vec![]);
    assert!(s.find("Locked, Leg B").is_none());
    s.right_click(s.place("Leg B"));
    s.click_on("Note...");
    s.write("Sand this one");
    s.click_on("Done");
    let note = |n: &State| {
        object(n, "Leg B")
            .all()
            .get("note")
            .and_then(|v| v.text())
            .map(str::to_owned)
    };
    s.until(|n| note(n).as_deref() == Some("Sand this one"));

    s.right_click(s.place("Kitchen"));
    s.click_on("Lock");
    let kitchen = |n: &State| n.scene.collections().get(&id(n, "Kitchen")).unwrap().clone();
    s.until(|n| !kitchen(n).is("selectable"));
    s.right_click(s.place("Kitchen"));
    s.click_on("Note...");
    s.write("Not here yet");
    s.click_on("Done");
    s.until(|n| kitchen(n).all().get("note").and_then(|v| v.text()) == Some("Not here yet"));
}
