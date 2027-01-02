// SPDX-License-Identifier: GPL-3.0-or-later
//! The step list and the layers: what a person does with the steps of a shape and the paint on it by hand.

mod stage;

use orrastra_core::Editor;
use orrastra_scene::{Name, Value};
use orrastra_ui::accesskit::{Node, Role};
use stage::{Camera, Stage};

/// A plate that is lifted, turned and has a hole, which is a cylinder cut out of it.
fn plate(s: &mut Stage) {
    let desk = s.window.desk().clone();
    let name = |s: &mut Stage, to: &str| {
        s.until(|n| !n.nodes.is_empty());
        s.window.desk().run("rename_nodes", [("label", to.into())]);
    };
    s.window.show(Editor::Steps, true);
    desk.run("add_cube", []);
    name(s, "Base");
    for step in ["Lift", "Turn"] {
        desk.run("add_step", [("type", "field_transform".into())]);
        s.until(|n| n.scene.nodes().len() > 1);
        name(s, step);
    }
    desk.run("add_cylinder", []);
    name(s, "Drill");
    desk.run("scale", [("by", [0.5, 0.5, 3.0].into())]);
    desk.run("select", [("objects", "Cube".into()), ("how", "more".into())]);
    desk.run("cut", []);
    s.until(|n| n.scene.objects().len() == 1);
    desk.run("select", [("objects", "Cube".into())]);
    s.until(|n| n.picked.len() == 1);
}

/// The rows of the list from above, as they read, and what is said of each.
fn rows(s: &Stage) -> Vec<(String, Node)> {
    let nodes = &s.tree.as_ref().unwrap().nodes;
    let list = nodes.iter().find(|(_, n)| {
        ["Steps, ", "Layers, "]
            .iter()
            .any(|l| n.label().is_some_and(|n| n.starts_with(l)))
    });
    let inside = list.expect("the list is there").1.children().to_vec();
    let all = nodes
        .iter()
        .filter(|(id, n)| inside.contains(id) && n.role() == Role::TreeItem);
    let mut all: Vec<(String, Node)> = all.map(|(_, n)| (n.label().unwrap().to_owned(), n.clone())).collect();
    all.sort_by(|a, b| a.1.bounds().unwrap().y0.total_cmp(&b.1.bounds().unwrap().y0));
    all
}

fn names(s: &Stage) -> Vec<String> {
    rows(s).into_iter().map(|r| r.0).collect()
}

fn row(s: &Stage, name: &str) -> [f32; 2] {
    let r = rows(s).into_iter().find(|r| r.0 == name).unwrap().1.bounds().unwrap();
    [r.x0 as f32 + 60.0, ((r.y0 + r.y1) / 2.0) as f32]
}

fn id(s: &Stage, title: &str) -> Name {
    let now = s.now();
    let found = now.scene.nodes().iter().find(|(id, _)| now.scene.title(id) == title);
    found.unwrap().0.clone()
}

#[test]
fn steps_are_ordered_switched_and_deleted_by_hand() {
    let mut s = Stage::new();
    s.size = [1440.0, 1000.0];
    plate(&mut s);
    let cut = names(&s)
        .into_iter()
        .find(|n| !["Base", "Lift", "Turn", "Drill"].contains(&&**n))
        .unwrap();
    assert_eq!(names(&s)[..3], ["Base", "Lift", "Turn"]);
    assert_eq!(names(&s)[3..], [&*cut, "Drill"]);

    // dragged above another
    let [x, y] = row(&s, "Lift");
    s.drag(row(&s, "Turn"), [x, y - 12.0]);
    s.until(|n| n.undo.as_deref() == Some("Move Step"));
    assert_eq!(names(&s)[..3], ["Base", "Turn", "Lift"]);
    // the first can't go anywhere, and it says so before it is let go of
    let (from, to) = (row(&s, "Base"), row(&s, "Lift"));
    s.go(from);
    s.press();
    s.go([to[0], to[1] + 4.0]);
    s.go([to[0], to[1] + 12.0]);
    assert!(s.says("Base is what all others change"));
    Camera::new(&s).save(&mut s, "steps-refused");
    s.release();
    assert_eq!(names(&s)[..3], ["Base", "Turn", "Lift"]);

    // the settings stay those of the object, with the step first
    s.click(row(&s, "Turn"));
    let turn = id(&s, "Turn");
    s.until(|n| *n.nodes == [turn.clone()]);
    assert_eq!(s.now().picked.len(), 1);
    assert!(s.find("Location X").is_some() || s.says("Transform"));
    Camera::new(&s).save(&mut s, "steps");

    // off with its eye, and back
    s.click_on("On, Turn");
    s.until(|n| n.scene.nodes().get(&turn).unwrap().muted());
    s.click_on("On, Turn");
    s.until(|n| !n.scene.nodes().get(&turn).unwrap().muted());

    // Delete over the list takes the step out, and never the object
    s.go(row(&s, "Turn"));
    s.key("Delete");
    s.until(|n| n.scene.nodes().get(&turn).is_none());
    assert_eq!(s.now().scene.objects().len(), 1);
    assert_eq!(names(&s)[..3], ["Base", "Lift", &*cut]);
    s.key("Ctrl+Z");
    s.until(|n| n.scene.nodes().get(&turn).is_some());

    // a name typed in the row
    s.click(row(&s, "Lift"));
    s.until(|n| n.nodes.len() == 1);
    s.key("F2");
    s.key("Ctrl+A");
    s.write("Raise");
    s.key("Return");
    s.until(|n| n.undo.as_deref() == Some("Rename"));
    assert!(names(&s).contains(&"Raise".into()), "{:?}", names(&s));
}

/// A click on a wall of the hole shows the step whose cylinder made it, without the node editor.
#[test]
fn a_click_in_the_view_finds_the_step() {
    let mut s = Stage::new();
    s.size = [1440.0, 1000.0];
    plate(&mut s);
    let desk = s.window.desk().clone();
    desk.run("select", [("objects", Value::List([].into()))]);
    s.until(|n| n.picked.is_empty());
    let view = s.place("Panel: 3D View");
    s.go([view[0] + 300.0, view[1] + 300.0]);
    s.key("Home");
    std::thread::sleep(std::time::Duration::from_millis(600));
    s.until(|_| true);
    let marked = |s: &Stage| {
        let all = rows(s).into_iter().filter(|r| r.1.description().is_some());
        all.map(|r| r.0).collect::<Vec<_>>()
    };
    let nodes = &s.tree.as_ref().unwrap().nodes;
    let r = nodes
        .iter()
        .find(|n| n.1.label().is_some_and(|l| l.starts_with("3D view")))
        .unwrap()
        .1
        .bounds()
        .unwrap();
    let middle = [((r.x0 + r.x1) / 2.0) as f32, ((r.y0 + r.y1) / 2.0) as f32];
    s.click([middle[0], middle[1] + 90.0]);
    s.until(|n| n.picked.len() == 1);
    assert_eq!(marked(&s), ["Base"]);
    // past the rim of the hole to the wall behind it
    let [x, y, _] = s.window.look().view().camera.place([0.0, 0.0, 0.97]);
    let high = (r.y1 - r.y0) as f32 / 2.0;
    s.click([middle[0] + x as f32 * high, middle[1] - y as f32 * high]);
    s.until(|_| true);
    assert_eq!(marked(&s), ["Drill"]);
    Camera::new(&s).save(&mut s, "steps-found");
}

/// Layers of paint are added, masked, put into a folder, looked at alone, blended and deleted in their panel.
#[test]
fn layers_are_stacked_by_hand() {
    let mut s = Stage::new();
    s.size = [1440.0, 1400.0];
    s.window.show(Editor::Layers, true);
    let desk = s.window.desk().clone();
    desk.run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    assert!(s.says("Layers, 0"));
    for (layer, name) in [
        ("fill", "Ground"),
        ("fill", "Rust"),
        ("folder", "Wear"),
        ("fill", "Top"),
    ] {
        desk.run("add_paint_layer", [("layer", layer.into())]);
        desk.run("rename_nodes", [("label", name.into())]);
    }
    s.until(|n| n.scene.nodes().len() == 5);
    assert_eq!(names(&s), ["Top", "Wear", "Rust", "Ground"]);

    // a mask from the button, by its form
    s.click(row(&s, "Rust"));
    let rust = id(&s, "Rust");
    s.until(|n| *n.nodes == [rust.clone()]);
    s.click_on("Add a Mask");
    // the list of a form opens over it, and Escape closes the list alone
    s.click_on("Mask");
    assert!(s.find("dust").is_some(), "the list is open");
    Camera::new(&s).save(&mut s, "layers-form");
    s.key("Escape");
    assert!(s.find("dust").is_none() && s.find("Mask").is_some());
    for keys in [true, false] {
        s.click_on("Mask");
        match keys {
            true => {
                s.write("dus");
                s.key("Return");
            }
            false => s.click_on("edge wear"),
        }
        let (mask, _) = s.find("Mask").expect("the form is still there");
        assert_eq!(mask.value(), Some(if keys { "dust" } else { "edge wear" }));
    }
    s.key("Return");
    s.until(|n| n.scene.nodes().len() == 6);
    assert_eq!(names(&s), ["Top", "Wear", "Rust", "Edge Wear", "Ground"]);
    assert!(s.find("Blending Mode").is_some(), "the head shows how the mask works");

    // over the middle of a folder is into it
    let (from, to) = (row(&s, "Rust"), row(&s, "Wear"));
    s.go(from);
    s.press();
    s.go([to[0], to[1] + 6.0]);
    s.go(to);
    assert!(s.says("Rust: inside Wear"));
    Camera::new(&s).save(&mut s, "layers-carried");
    s.release();
    s.until(|n| n.undo.as_deref() == Some("Move Layer"));
    s.click(row(&s, "Ground"));
    let [x, y] = row(&s, "Top");
    s.drag(row(&s, "Ground"), [x, y - 9.0]);
    s.until(|n| n.scene.wires_out(&rust).count() == 1);
    assert_eq!(names(&s), ["Ground", "Top", "Wear", "Rust", "Edge Wear"]);

    // only one of them, and back
    let off = |n: &orrastra_core::State| n.scene.nodes().iter().filter(|(_, n)| n.muted()).count();
    for many in [2, 0] {
        s.hold("Alt");
        s.click_on("On, Top");
        s.hold("");
        s.until(|n| off(n) == many);
    }

    // one that was switched off by its setting, as in the old app, goes on by its eye
    let top = id(&s, "Top");
    let args = [
        ("node", (&*top).into()),
        ("param", "enabled".into()),
        ("value", false.into()),
    ];
    desk.run("set_node_param", args);
    s.until(|n| n.scene.nodes().get(&top).unwrap().setting("enabled") == Some(&false.into()));
    s.click_on("On, Top");
    s.until(|n| n.scene.nodes().get(&top).unwrap().setting("enabled") == Some(&true.into()));

    s.click(row(&s, "Top"));
    s.until(|n| *n.nodes == [top.clone()]);
    assert!(s.find("Blend").is_some() && s.find("Opacity").is_some());
    desk.run(
        "set_node_param",
        [
            ("node", (&*top).into()),
            ("param", "blend".into()),
            ("value", "multiply".into()),
        ],
    );
    desk.run(
        "set_node_param",
        [
            ("node", (&*top).into()),
            ("param", "opacity".into()),
            ("value", 0.5.into()),
        ],
    );
    s.until(|n| n.scene.nodes().get(&top).unwrap().setting("opacity") == Some(&0.5.into()));
    assert_eq!(rows(&s)[1].1.value(), Some("multiply, 50 %"));
    Camera::new(&s).save(&mut s, "layers");

    s.go(row(&s, "Wear"));
    s.click(row(&s, "Wear"));
    s.key("Delete");
    s.until(|n| n.scene.nodes().len() == 3);
    assert_eq!(names(&s), ["Ground", "Top"]);
}

/// Many steps that look alike are told apart by name and by what the row says, and one pull over their eyes is one step to undo.
#[test]
fn many_steps_that_look_alike() {
    let mut s = Stage::new();
    s.size = [1440.0, 1100.0];
    s.window.show(Editor::Steps, true);
    let desk = s.window.desk().clone();
    let cut = |x: f64, y: f64, shape: &str| {
        let args = [
            ("shape", shape.into()),
            ("size", [0.07, 0.07].into()),
            ("location", [x, y, 1.0].into()),
        ];
        desk.run("draw_cut", args);
    };
    desk.run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    cut(0.4, 0.4, "circle");
    cut(0.0, 0.0, "box");
    for i in 0..30 {
        cut(-0.45 + 0.03 * f64::from(i), -0.3, "box");
    }
    s.until(|n| n.scene.nodes().len() == 33);
    let all = rows(&s);
    assert_eq!(names(&s)[1..4], ["Cut", "Cut.001", "Cut.002"]);
    assert_eq!(all[1].1.value(), Some("circle 0.07 m"));
    assert_eq!(all[2].1.value(), Some("box 0.07 m × 0.07 m"));

    // the search finds what the row says
    s.go(row(&s, "Cut.001"));
    s.key("Ctrl+F");
    s.write("circle");
    assert_eq!(names(&s), ["Cut"]);
    s.key("Escape");
    s.key("Escape");

    // one pull over the eyes
    let muted = |n: &orrastra_core::State| n.scene.nodes().iter().filter(|(_, n)| n.muted()).count();
    let eye = |s: &Stage, name: &str| s.place(&format!("On, {name}"));
    let (first, last) = (eye(&s, "Cut"), eye(&s, "Cut.003"));
    s.go(first);
    s.press();
    for i in 1..=12 {
        let y = first[1] + (last[1] - first[1]) * i as f32 / 12.0;
        s.go([first[0], y]);
    }
    s.release();
    s.until(|n| muted(n) == 4);
    s.key("Ctrl+Z");
    s.until(|n| muted(n) == 0);

    // all that the list shows
    s.go(row(&s, "Cut"));
    s.key("Ctrl+A");
    s.until(|n| n.nodes.len() == 33);

    // a row held at the lower edge takes the list on
    s.click(row(&s, "Cut"));
    let list = s
        .tree
        .as_ref()
        .unwrap()
        .nodes
        .iter()
        .find(|n| n.1.label().is_some_and(|l| l.starts_with("Steps, ")));
    let low = list.unwrap().1.bounds().unwrap().y1 as f32;
    let from = row(&s, "Cut");
    s.go(from);
    s.press();
    s.go([from[0], from[1] + 40.0]);
    s.go([from[0], low - 4.0]);
    for _ in 0..200 {
        s.step(vec![]);
    }
    Camera::new(&s).save(&mut s, "steps-held-low");
    assert!(names(&s).contains(&"Cut.031".into()), "{:?}", names(&s));
    s.key("Escape");
    s.release();

    // copied to where it reaches nothing, it says so, and not where it does cut
    desk.run("add_sphere", []);
    s.until(|n| n.scene.objects().len() == 2);
    desk.run("select", [("objects", "Sphere".into()), ("how", "new".into())]);
    desk.run("select", [("objects", "Cube".into()), ("how", "more".into())]);
    s.until(|n| n.picked.len() == 2);
    for (step, idle) in [("Cut.001", false), ("Cut.031", true)] {
        let cut = id(&s, step);
        let steps = s.now().scene.nodes().len();
        desk.run("copy_steps", [("nodes", Value::Text(cut)), ("object", "Cube".into())]);
        s.until(|n| n.scene.nodes().len() > steps);
        s.step(vec![]);
        assert_eq!(s.says("On Sphere it cuts nothing"), idle, "{step}");
    }
}

#[test]
fn a_lost_step_is_red_in_the_list() {
    let mut s = Stage::new();
    s.size = [1440.0, 1000.0];
    s.window.show(Editor::Steps, true);
    let desk = s.window.desk().clone();
    desk.run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    let cube = id(&s, "Cube");
    let on = format!(
        r#"[{{"kind": "face", "of": [{{"shape": "{cube}", "face": "+z"}}], "rest": [0, 0, 0.5], "at": [0, 0, 0.5]}}]"#
    );
    desk.run(
        "draw_cut",
        [("location", [0.0, 0.0, 1.0].into()), ("on", Value::read(&on).unwrap())],
    );
    s.until(|n| n.scene.nodes().len() == 2);
    let lost = |s: &Stage| {
        rows(s)
            .iter()
            .filter(|r| r.1.description().is_some_and(|d| d.contains("Attach Again")))
            .count()
    };
    s.step(vec![]);
    assert_eq!(lost(&s), 0);
    // as if the face were gone: it names a side the box doesn't have
    let cut = id(&s, "Cut");
    let gone = on.replace("+z", "no such side");
    let args = [
        ("node", Value::Text(cut)),
        ("param", "on".into()),
        ("value", Value::read(&gone).unwrap()),
    ];
    desk.run("set_node_param", args);
    s.until(|n| {
        n.scene
            .nodes()
            .iter()
            .any(|(_, n)| n.setting("on").is_some_and(|v| v.write_short().contains("no such")))
    });
    for _ in 0..20 {
        s.step(vec![]);
        if lost(&s) == 1 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    Camera::new(&s).save(&mut s, "steps-lost");
    assert_eq!(lost(&s), 1);
}

/// A step that can't be done is left out, the rest stays in view, and a click on what the view says of it goes to that step.
#[test]
fn a_step_that_cannot_be_done_is_told_and_found() {
    let mut s = Stage::new();
    s.size = [1440.0, 1000.0];
    plate(&mut s);
    let desk = s.window.desk().clone();
    desk.run("add_step", [("type", "field_stretch".into())]);
    s.until(|n| n.scene.nodes().iter().any(|(_, node)| *node.kind == *"field_stretch"));
    desk.run("rename_nodes", [("label", "Squash".into())]);
    s.until(|_| true);
    let squash = id(&s, "Squash");
    let scale = |to: [f64; 3]| {
        let args = [
            ("node", Value::Text(squash.clone())),
            ("param", "scale".into()),
            ("value", to.into()),
        ];
        desk.run("set_node_param", args);
    };
    scale([1.0, 1.0, 0.0]);
    desk.run("select", [("objects", Value::List([].into()))]);
    s.window.show(Editor::Steps, false);
    s.until(|n| n.picked.is_empty());
    let said = "Cube is without Squash: A scale of zero makes it flat";
    assert!(s.says(said) && s.says("3D view, 1 object"));
    assert!(!s.says("not shown"));
    Camera::new(&s).save(&mut s, "left-out");

    s.click_on(said);
    s.until(|n| *n.nodes == [squash.clone()] && n.picked.len() == 1);
    let (_, row) = rows(&s).into_iter().find(|r| r.0 == "Squash").unwrap();
    assert_eq!(row.description(), Some("A scale of zero makes it flat"));
    assert!(row.is_selected() == Some(true));
    Camera::new(&s).save(&mut s, "left-out-step");

    scale([1.0; 3]);
    s.until(|_| true);
    assert!(!s.says("is without"));
}
