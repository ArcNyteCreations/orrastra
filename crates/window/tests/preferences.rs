// SPDX-License-Identifier: GPL-3.0-or-later
//! Preferences, keys, menus, search, help and messages, as a person uses them.

mod stage;

use orrastra_core::command;
use orrastra_ui::accesskit::{Node, Role};
use orrastra_ui::{Button, Event};
use stage::{Camera, Stage};

/// The keys of a command, as the person has them now.
fn keys(s: &Stage, id: &str) -> Vec<String> {
    let chosen = s.window.desk().preferences();
    chosen
        .keys(command(id).unwrap())
        .iter()
        .map(|k| k.to_string())
        .collect()
}

fn right_click(s: &mut Stage, at: [f32; 2]) {
    s.go(at);
    s.step(vec![Event::Press(Button::Right, 1)]);
    s.step(vec![Event::Release(Button::Right)]);
    s.step(vec![]);
}

fn middle_of(s: &Stage, label: &str) -> [f32; 2] {
    s.find(label)
        .unwrap_or_else(|| panic!("there is no {label}"))
        .1
        .middle()
}

/// A line of the menu that is open. The tool column has buttons of the same name.
fn line(s: &Stage, label: &str) -> [f32; 2] {
    let nodes = &s.tree.as_ref().unwrap().nodes;
    let of = |n: &&(_, Node)| n.1.role() == Role::MenuItem && n.1.label() == Some(label);
    let b = nodes
        .iter()
        .find(of)
        .unwrap_or_else(|| panic!("no menu has {label}"))
        .1
        .bounds()
        .unwrap();
    [(b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0]
}

fn is_told(s: &Stage, text: &str) -> bool {
    s.window.desk().messages().iter().any(|n| n.text.contains(text))
}

#[test]
fn a_key_is_changed_by_hand_and_shows_everywhere() {
    let mut s = Stage::new();
    s.key("Ctrl+,");
    s.click_on("Search preferences and keys");
    s.write("dupl");
    // Duplicate Nodes has the same key and is the first of the two
    let of_objects = |s: &mut Stage| {
        let row = s.find("Keys of Duplicate").unwrap().1.middle();
        let nodes = &s.tree.as_ref().unwrap().nodes;
        let keys = nodes.iter().filter(|(_, n)| n.label() == Some("Shift+D"));
        let spots = keys.map(|(_, n)| n.bounds().unwrap());
        let spots = spots.map(|b| [(b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0]);
        let far = |at: &[f32; 2]| (at[1] - row[1]).abs();
        let at = spots.min_by(|a, b| far(a).total_cmp(&far(b))).unwrap();
        s.click(at);
        s.step(vec![]);
    };
    of_objects(&mut s);
    s.key("Escape");
    assert_eq!(keys(&s, "duplicate"), ["Shift+D"], "Escape is no key");

    // a key another tool has is not taken in silence
    of_objects(&mut s);
    s.key("Ctrl+J");
    assert_eq!(keys(&s, "duplicate"), ["Shift+D"]);
    s.click_on("Swap");
    assert_eq!(keys(&s, "duplicate"), ["Ctrl+J"]);
    assert_eq!(keys(&s, "join"), ["Shift+D"]);

    // while the page is there, keys do nothing to the scene behind it
    s.key("Escape"); // the field
    s.key("Escape"); // the page
    assert!(s.find("Search preferences and keys").is_none());
    s.window.desk().run("add_cube", []);
    s.until(|n| n.picked.len() == 1);
    s.key("Ctrl+,");
    s.key("Ctrl+J");
    s.until(|_| true);
    assert_eq!(s.now().scene.objects().len(), 1);
    s.key("Ctrl+,");
    s.key("Ctrl+J");
    s.until(|n| n.scene.objects().len() == 2);
    s.click([700.0, 400.0]); // puts it down

    // all goes back, once the person says so
    s.key("Ctrl+,");
    s.click_on("Reset All");
    s.click_on("Cancel");
    assert_eq!(keys(&s, "duplicate"), ["Ctrl+J"]);
    s.click_on("Reset All");
    s.click_on("Reset");
    assert_eq!(keys(&s, "duplicate"), ["Shift+D"]);
}

#[test]
fn everything_is_found_by_name() {
    let mut s = Stage::new();
    s.window.desk().run("add_cylinder", []);
    s.until(|n| n.picked.len() == 1);
    let look = |s: &mut Stage, text: &str| {
        s.key("F3");
        s.write(text);
        s.until(|_| true);
        s.key("Return");
        s.until(|_| true);
    };
    look(&mut s, "undo mem"); // a preference
    assert!(s.find("Undo Memory").is_some());
    look(&mut s, "cylidner"); // one letter off
    assert_eq!(s.now().scene.objects().len(), 2);
    // a setting of what is picked stands there once, though the object has two called Location: two rows that are the same
    // thing break a screen reader, and the program with it
    s.key("F3");
    s.write("location");
    s.until(|_| true);
    let rows = |s: &Stage| {
        let all = s.tree.as_ref().unwrap().nodes.iter();
        all.filter(|(_, n)| n.label() == Some("Location") && n.value() == Some("Setting of what is picked"))
            .count()
    };
    assert_eq!(rows(&s), 1);
    s.key("Escape");
    s.key("Alt+A");
    s.until(|n| n.picked.is_empty());
    s.key("F3");
    s.write("cylinder");
    s.until(|_| true);
    // the objects of this name stand below the tool
    let all = s
        .tree
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .filter(|(_, n)| n.value() == Some("Object"));
    assert_eq!(all.count(), 2);
    s.key("Escape");
    // what was used last stands first, before anything is typed
    s.key("F3");
    let recent = s.window.desk().preferences().recent()[0];
    assert_eq!(recent.id, "add_cylinder");
    assert!(line(&s, "Cylinder")[1] < line(&s, "New")[1]);
}

/// What Orrastra can't do yet used to look ready there.
#[test]
fn search_says_what_is_not_here_yet() {
    let mut s = Stage::new();
    let later = |s: &mut Stage, text: &str, name: &str| {
        s.key("F3");
        s.write(text);
        s.until(|_| true);
        let (node, _) = s.find(name).unwrap_or_else(|| panic!("there is no {name}"));
        assert!(node.value().unwrap().contains("not here yet"), "{:?}", node.value());
        s.click_on(name);
        s.until(|_| true);
        assert!(is_told(s, "not here yet"));
        assert_eq!(s.now().scene.nodes().len(), 0);
    };
    later(&mut s, "black hole", "Add Black Hole");
    later(&mut s, "section", "Add a Section");
}

#[test]
fn menus_go_by_drag_by_arrows_and_by_letters() {
    let mut s = Stage::new();
    s.step(vec![]);
    // pressed on the title, let go on a line
    s.go(middle_of(&s, "Add"));
    s.press();
    s.step(vec![]);
    s.go(line(&s, "Cone"));
    s.release();
    s.until(|n| n.scene.objects().len() == 1);
    // the arrow keys go along the menus, and letters look for a line
    s.key("F10");
    s.step(vec![]);
    assert!(s.find("Open...").is_some());
    s.key("Right");
    assert!(s.find("Open...").is_none());
    // letters no line has: the lit line was still meant, and the program ended
    s.key("Down");
    s.key("Down");
    s.write("zz");
    s.key("Return");
    s.key("Ctrl+A");
    s.write("repeat");
    s.key("Return");
    s.until(|n| n.scene.objects().len() == 2);

    // a menu of one's own
    s.click_on("Add");
    let at = line(&s, "Torus");
    right_click(&mut s, at);
    s.click_on("Add to Quick Favorites");
    s.go([700.0, 300.0]);
    s.key("Q");
    s.step(vec![]);
    s.click(line(&s, "Torus"));
    s.until(|n| n.scene.objects().len() == 3);

    // a right click in the view is about what is under the mouse
    right_click(&mut s, [300.0, 700.0]);
    s.until(|_| true); // what is under the mouse is found beside the window
    s.click_on("Select All");
}

/// A long menu goes on beside itself, so nothing in it has to be looked for by scrolling.
#[test]
fn every_line_of_a_long_menu_is_in_the_window() {
    let mut s = Stage::new();
    s.step(vec![]);
    for (menu, some) in [
        ("Select", ["By Name...", "Similar Parts", "Grow", "Every Second"]),
        (
            "Snap",
            [
                "To Points",
                "Stand On the Face",
                "Snap Steps...",
                "Look onto the Work Plane",
            ],
        ),
    ] {
        s.click_on(menu);
        s.step(vec![]);
        for text in some {
            line(&s, text);
        }
        let [w, h] = s.size;
        let nodes = &s.tree.as_ref().unwrap().nodes;
        let lines = nodes.iter().filter(|n| n.1.role() == Role::MenuItem);
        let places: Vec<_> = lines.filter_map(|n| Some((n.1.label()?, n.1.bounds()?))).collect();
        assert!(places.len() > 25, "{menu}: {}", places.len());
        for (text, r) in places {
            let inside = r.x0 >= 0.0 && r.y0 >= 0.0 && r.x1 <= f64::from(w) && r.y1 <= f64::from(h);
            assert!(inside, "{menu} > {text} is out of the window: {r:?}");
        }
        s.key("Escape");
    }
}

#[test]
fn a_flick_looks_from_a_side() {
    let mut s = Stage::new();
    s.go([700.0, 400.0]);
    s.key("`");
    s.go([700.0, 340.0]);
    s.step(vec![Event::KeyUp]);
    s.step(vec![]);
    let top = s.window.look().view().camera;
    assert!(top.flat && top.tilt > 1.5, "{top:?}");
    // a tap leaves it open for a number, and a right click changes nothing
    s.key("`");
    s.step(vec![Event::KeyUp]);
    s.key("6");
    assert_eq!(s.window.look().view().camera.tilt, 0.0);
    let right = s.window.look().view().camera;
    s.key("`");
    s.step(vec![Event::KeyUp]);
    s.go([600.0, 400.0]);
    right_click(&mut s, [600.0, 400.0]);
    assert_eq!(s.window.look().view().camera, right);
}

#[test]
fn what_was_said_can_be_read_again() {
    let mut s = Stage::new();
    s.go([700.0, 400.0]);
    s.key("Shift+D"); // nothing is picked
    s.key("Shift+D");
    assert!(is_told(&s, "Duplicate: "));
    s.step(vec![]);
    s.click_on("Errors to read");
    s.step(vec![]);
    assert!(s.find("Copy All").is_some());
    s.key("Escape");
    s.step(vec![]);
    assert!(s.find("Errors to read").is_none());

    // help for a tool, a node and nothing
    s.go(middle_of(&s, "Cube"));
    s.key("F1");
    s.step(vec![]);
    assert!(s.find("Help: Cube").is_some());
    s.key("Escape");
    s.go([700.0, 400.0]);
    s.key("Tab");
    s.window.broke("it broke in /somewhere".into());
    s.step(vec![]);
    s.step(vec![]);
    let (_, r) = s.find("Copy Report").unwrap();
    s.go(r.middle());
    s.press();
    s.step(vec![Event::Release(Button::Left)]);
    let report = s.window.ui.asks.copy.take().unwrap_or_default();
    assert!(
        report.contains("it broke in /somewhere") && report.contains("Version"),
        "{report}"
    );
}

#[test]
fn work_that_takes_long_is_listed_and_stopped() {
    let mut s = Stage::new();
    let (began, begins) = std::sync::mpsc::channel();
    let work = move |job: &std::sync::Arc<orrastra_core::Job>| {
        began.send(()).unwrap();
        while !job.stopped() {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        job.check()
    };
    let jobs = s.window.desk().jobs();
    jobs.start("", "Counting sheep", orrastra_core::Urgency::View, work, |_| {});
    begins.recv().unwrap();
    s.step(vec![]);
    s.click_on("Help");
    s.click(line(&s, "Running Jobs"));
    s.step(vec![]);
    s.click_on("Stop");
    s.until(|_| true); // waits until nothing is worked on
    assert!(is_told(&s, "Stopped: Counting sheep"));
}

#[test]
fn a_copy_shares_its_shape_when_the_person_wants_that() {
    let mut s = Stage::new();
    s.window.desk().run("add_cube", []);
    s.until(|n| n.picked.len() == 1);
    s.key("Ctrl+,");
    s.click_on("Duplicate Shares the Shape");
    s.key("Escape");
    s.go([700.0, 400.0]);
    s.key("Shift+D");
    s.until(|n| n.scene.objects().len() == 2);
    let now = s.now();
    let mut nodes = now.scene.objects().iter().map(|(_, o)| o.node());
    assert_eq!(nodes.next(), nodes.next());
}

/// Pictures to look at, with `ORRASTRA_PICTURES`.
#[test]
fn all_of_it_is_drawn() {
    let mut s = Stage::new();
    s.window.desk().run("add_cylinder", []);
    s.until(|n| n.picked.len() == 1);
    let mut camera = Camera::new(&s);
    s.key("Ctrl+,");
    camera.save(&mut s, "page");
    s.click_on("Keys");
    s.go(middle_of(&s, "Ctrl+N"));
    camera.save(&mut s, "keys");
    s.click_on("Ctrl+N");
    camera.save(&mut s, "press a key");
    s.key("X"); // two tools have it
    camera.save(&mut s, "clash");
    s.key("Escape");
    s.key("Escape");
    s.key("F3");
    s.write("cyl");
    s.until(|_| true);
    camera.save(&mut s, "search");
    s.key("Escape");
    s.go([700.0, 400.0]);
    s.key("`");
    s.go([740.0, 420.0]);
    camera.save(&mut s, "pie");
    s.key("Escape");
    s.go([500.0, 600.0]);
    s.step(vec![Event::Press(Button::Right, 1)]);
    s.step(vec![Event::Release(Button::Right)]);
    s.until(|_| true);
    camera.save(&mut s, "right click");
    s.key("Escape");
    s.window.desk().tell("A message that is long enough to need more than one line, so that everybody can see how it looks when somebody has a lot to say about what went wrong with a file in a folder far away", true);
    s.window.desk().tell("Saved", false);
    s.window.desk().tell("Saved", false);
    s.window.desk().run("add_cube", [("nothing", "x".into())]);
    s.until(|_| true);
    camera.save(&mut s, "message");
    s.window.look().opens = Some(orrastra_core::Opens::Messages);
    s.step(vec![]);
    camera.save(&mut s, "messages");
    s.key("Escape");
    s.go(middle_of(&s, "Cube"));
    s.key("F1");
    s.step(vec![]);
    camera.save(&mut s, "help");
    s.key("Escape");
    s.window.look().opens = Some(orrastra_core::Opens::About);
    s.step(vec![]);
    camera.save(&mut s, "about");
    s.key("Escape");
    s.size = [640.0, 400.0];
    s.key("Ctrl+,");
    camera.save(&mut s, "tiny");
}

/// Escape gives up a number that is being dragged, on this page as everywhere.
#[test]
fn escape_brings_a_dragged_number_back() {
    let mut s = Stage::new();
    s.key("Ctrl+,");
    let files = |s: &Stage| s.window.desk().preferences().number("recent_files");
    let (before, at) = (files(&s), middle_of(&s, "Recent Files"));
    s.go(at);
    s.press();
    s.go([at[0] + 40.0, at[1]]);
    s.go([at[0] + 80.0, at[1]]);
    s.until(|_| true);
    assert_ne!(files(&s), before);
    s.key("Escape");
    s.release();
    s.until(|_| true);
    assert_eq!(files(&s), before);
}
