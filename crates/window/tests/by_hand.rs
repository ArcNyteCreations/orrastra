// SPDX-License-Identifier: GPL-3.0-or-later
//! What went wrong for a hand that tried everything on a PC, each done again as the hand did it.

mod stage;

use orrastra_core::SHAPE;
use orrastra_scene::Value;
use orrastra_ui::Event;
use stage::{Camera, Stage};

fn stage() -> Stage {
    let mut s = Stage::new();
    s.size = [1600.0, 1400.0];
    s
}

fn cube(s: &mut Stage) {
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
}

/// What a field shows.
fn shown(s: &Stage, label: &str) -> String {
    let (field, _) = s.find(label).unwrap_or_else(|| panic!("there is no {label}"));
    let number = field.numeric_value().map(|x| format!("{x:.2}"));
    number.or(field.value().map(str::to_owned)).unwrap_or_default()
}

/// Everything that is read aloud, in one text.
fn read(s: &Stage) -> String {
    let nodes = s.tree.iter().flat_map(|t| &t.nodes);
    let all = nodes.flat_map(|n| [n.1.label(), n.1.value()]).flatten();
    all.collect::<Vec<_>>().join("\n")
}

fn filter(s: &mut Stage, text: &str) {
    let to = s.place("Filter settings");
    s.click(to);
    s.key("Ctrl+A");
    s.write(text);
}

/// The arrow of a row undid what came after it, because the row took the press.
#[test]
fn the_history_does_a_step_again_and_repeat_step_needs_no_number() {
    let mut s = stage();
    let mut camera = Camera::new(&s);
    cube(&mut s);
    s.window.desk().run("move", [("by", [1.0, 0.0, 0.0].into())]);
    s.window.desk().run("rotate", [("by", [0.0, 0.0, 30.0].into())]);
    let steps = |s: &Stage| s.window.desk().history().done.len();
    s.until(|_| true);
    let before = steps(&s);
    let x = |s: &Stage| {
        let now = s.now();
        now.scene.objects().iter().next().unwrap().1.transform().location[0]
    };
    s.key("Ctrl+Alt+Z");
    let row = s.find("Move Cube").unwrap_or_else(|| panic!("{}", read(&s))).1;
    s.go(row.middle());
    s.click([row.right() - 20.0, row.middle()[1]]);
    s.until(|_| true);
    assert_eq!(
        (steps(&s), x(&s)),
        (before + 1, 2.0),
        "the move was done again, nothing undone"
    );

    s.key("Escape");
    s.until(|_| true);
    s.key("Shift+F3");
    s.key("F3");
    s.write("repeat step");
    s.key("Return");
    camera.save(&mut s, "repeat-step");
    s.key("Up");
    s.key("Up");
    s.key("Return");
    s.until(|_| true);
    assert_eq!((steps(&s), x(&s)), (before + 2, 3.0), "{}", read(&s));
}

/// The lines, the name and the frame of a camera lay over the strip and the buttons of the view.
#[test]
fn a_camera_is_drawn_under_what_lies_over_the_view() {
    let mut s = stage();
    let mut camera = Camera::new(&s);
    cube(&mut s);
    s.window.desk().run("create_camera", []);
    s.until(|n| n.scene.objects().len() == 2);
    let at = s.place("Look Through the Camera");
    s.click(at);
    s.until(|_| true);
    assert!(s.window.look().view().through.is_some());
    // the right line of the frame goes through the column of buttons
    let (_, frame) = s.find("The camera's picture").unwrap();
    let x = frame.right();
    assert!((x - at[0]).abs() < 15.0 && frame.y < at[1] - 14.0, "{frame:?} {at:?}");
    let pixels = camera.take(&mut s);
    let brightest = (-2..=2).map(|k| {
        let place = (at[1] as usize - 12) * s.size[0] as usize + (x as i32 + k) as usize;
        pixels[place * 4..place * 4 + 3].iter().copied().min().unwrap()
    });
    let brightest = brightest.max().unwrap();
    assert!(
        brightest < 80,
        "a line of the frame is drawn over the button: {brightest}"
    );
    camera.save(&mut s, "camera-under");
    s.click(at);
    s.until(|_| true);
    assert!(s.window.look().view().through.is_none());
}

/// A new bevel showed [] and a size of 0, and said nothing of why nothing changed.
#[test]
fn a_new_bevel_says_what_it_needs_and_the_size_stays() {
    let mut s = stage();
    cube(&mut s);
    s.window.desk().run("add_step", [("type", "field_edge_bevel".into())]);
    s.until(|n| n.scene.wires().count() == 1);
    s.until(|_| true);
    let all = read(&s);
    assert!(!all.contains("[]"), "{all}");
    assert!(all.contains("It has no edges yet") && all.contains("Ctrl+B"), "{all}");
    assert_eq!(shown(&s, "Dimensions Z"), "1.00");
    Camera::new(&s).save(&mut s, "new-bevel");
    // what has to be worked out shows its size once it is, and can't be set there
    s.window.desk().run("add_step", [("type", "field_to_mesh".into())]);
    s.until(|n| n.scene.wires().count() == 2);
    s.until(|_| true);
    assert_eq!(shown(&s, "Dimensions Z"), "1.00");
    assert!(s.find("Dimensions Z").unwrap().0.is_disabled());
}

#[test]
fn a_lens_shows_the_angle_its_length_makes() {
    let mut s = stage();
    s.window.desk().run("create_camera", []);
    s.until(|n| n.scene.objects().len() == 1);
    let node = |s: &Stage| {
        let now = s.now();
        let mut lens = now.scene.nodes().iter().filter(|(_, n)| *n.kind == *"camera_lens");
        Value::Text(lens.next().expect("a camera has a lens").0.clone())
    };
    let set = |s: &mut Stage, param: &str, value: Value| {
        let args = [("node", node(s)), ("param", param.into()), ("value", value)];
        s.window.desk().run("set_node_param", args);
        s.until(|_| true);
    };
    set(&mut s, "focal", 18.0.into());
    assert_eq!(shown(&s, "Field of View"), "90.00"); // 36 mm wide
    assert!(s.find("Field of View").unwrap().0.is_disabled());
    set(&mut s, "lens_unit", "angle".into());
    set(&mut s, "angle", 53.130102.into());
    assert_eq!(shown(&s, "Focal Length"), "36.00");
    assert!(!s.find("Field of View").unwrap().0.is_disabled());
}

/// A bump that counts in another unit than the scene says so where the material is looked at.
#[test]
fn a_bump_far_too_large_is_told() {
    let mut s = stage();
    s.size = [1440.0, 2300.0];
    cube(&mut s);
    s.click_on("New Material");
    s.until(|n| n.scene.materials().len() == 1);
    s.window.desk().run("add_node", [("type", "look_bump".into())]);
    let bump = |n: &orrastra_core::State| {
        let mut all = n.scene.nodes().iter().filter(|(_, n)| *n.kind == *"look_bump");
        all.next().map(|(id, _)| Value::Text(id.clone()))
    };
    s.until(|n| bump(n).is_some());
    let node = bump(&s.now()).unwrap();
    let material = Value::Text(s.now().scene.materials().iter().next().unwrap().0.clone());
    let feed = [
        ("material", material),
        ("param", "normal".into()),
        ("node", node.clone()),
    ];
    s.window.desk().run("feed_material", feed);
    s.until(|n| (n.scene.materials().iter()).any(|(_, m)| m.fed("normal").is_some()));
    assert!(!read(&s).contains("far too large"));
    let far = [("node", node), ("param", "distance".into()), ("value", 40.0.into())];
    s.window.desk().run("set_node_param", far);
    s.until(|n| n.undo.as_deref().is_some_and(|u| u.contains("Distance")));
    s.step(vec![]);
    // its panel again, not that of the new node
    s.window.desk().run("select", [("objects", "Cube".into())]);
    s.until(|_| true);
    s.step(vec![]);
    Camera::new(&s).save(&mut s, "bump-far-off");
    assert!(read(&s).contains("far too large"), "{}", read(&s));
}

#[test]
fn a_material_is_found_by_the_filter() {
    let mut s = stage();
    cube(&mut s);
    filter(&mut s, "material");
    assert!(s.find("Material").is_some(), "{}", read(&s));
    Camera::new(&s).save(&mut s, "filter-material");
    filter(&mut s, "location");
    assert!(s.find("Material").is_none(), "{}", read(&s));
}

/// Primer and paint are laid on by hand, stand as they lie, the topmost first, and change places and go by their buttons.
#[test]
fn layers_are_laid_on_by_hand() {
    let mut s = stage();
    cube(&mut s);
    s.window.desk().run("new_material", [("stuff", "steel".into())]);
    s.until(|n| n.scene.materials().len() == 1);
    let side = s.place("Filter settings");
    s.go([side[0], side[1] + 300.0]);
    let scroll_to = |s: &mut Stage, what: &str| {
        for _ in 0..60 {
            if s.find(what).is_none() {
                s.step(vec![Event::Wheel([0.0, -3.0])]);
            }
        }
    };
    scroll_to(&mut s, "Layers and Finishes");
    Camera::new(&s).save(&mut s, "layers-closed");
    s.click_on("Layers and Finishes");
    s.go([side[0], side[1] + 300.0]);
    scroll_to(&mut s, "Add Layer");
    let layers = |s: &Stage| -> Vec<String> {
        let now = s.now();
        let (_, steel) = now.scene.material_of(now.scene.objects().get(&now.picked[0]).unwrap());
        let of = steel.layers_of().map(|id| now.scene.materials().get(id).unwrap());
        of.map(|m| m.label().unwrap().to_string()).collect()
    };
    for (new, many) in [("New Primer", 1), ("New Paint", 2)] {
        s.click_on("Add Layer");
        s.step(vec![]);
        s.click_on(new);
        s.until(|n| n.scene.materials().len() == many + 1);
    }
    assert_eq!(layers(&s), ["Primer", "Paint"]);
    s.click_on("Add Finish");
    s.step(vec![]);
    s.click_on("Brushed");
    s.until(|_| true);
    Camera::new(&s).save(&mut s, "layers");
    s.click_on("Farther in"); // that of the topmost
    s.until(|_| true);
    assert_eq!(layers(&s), ["Paint", "Primer"]);
    s.click_on("Take it off");
    s.until(|_| true);
    assert_eq!(layers(&s), ["Paint"]);
}

/// The strip of a new thing closed after the first number, so its size could be typed but not its height.
#[test]
fn one_number_after_the_other_is_typed_in_the_strip() {
    let mut s = stage();
    s.window.desk().run("add_light", []);
    s.until(|n| n.picked.len() == 1);
    s.step(vec![]);
    let field = |s: &Stage, label: &str| {
        let (_, strip) = s.find("Settings of Light")?;
        let nodes = &s.tree.as_ref().unwrap().nodes;
        let mut all = nodes.iter().filter(|(_, n)| n.label() == Some(label));
        let r = all.find_map(|(_, n)| n.bounds().filter(|b| strip.has([b.x0 as f32, b.y0 as f32])))?;
        Some([(r.x0 + r.x1) as f32 / 2.0, (r.y0 + r.y1) as f32 / 2.0])
    };
    for (label, param, text) in [("Size", "size", "3"), ("Power", "power", "250")] {
        let at = field(&s, label).unwrap_or_else(|| panic!("no {label} in the strip: {}", read(&s)));
        s.click(at);
        s.write(text);
        s.key("Return");
        let to: f64 = text.parse().unwrap();
        s.until(|n| {
            let mut all = n.scene.nodes().iter().filter_map(|(_, node)| node.all().map("params"));
            all.any(|all| all.get(param).and_then(Value::number) == Some(to))
        });
        s.step(vec![]);
    }
    assert!(field(&s, "Size").is_some());
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 2);
    s.step(vec![]);
    assert!(field(&s, "Size").is_none(), "{}", read(&s));
}

/// The strip had fields with names out of the file, such as field_boolean and lock_location.z.
#[test]
fn the_strip_shows_no_names_out_of_the_file() {
    let mut s = stage();
    cube(&mut s);
    let strip = |s: &Stage| read(s).lines().any(|l| l.starts_with("Settings of"));
    s.window.desk().run("add_node", [("type", "field_boolean".into())]);
    s.until(|n| n.scene.nodes().len() == 2);
    assert!(!strip(&s), "{}", read(&s));
    let lock = [("param", "lock_location.z".into()), ("value", true.into())];
    s.window.desk().run("set_object_param", lock);
    s.until(|_| true);
    assert!(!strip(&s), "{}", read(&s));
}

#[test]
fn an_asset_is_made_of_the_group_that_is_picked() {
    let mut s = stage();
    cube(&mut s);
    s.go(s.place("3D view, 1 object"));
    let ask = |s: &mut Stage| {
        s.key("F3");
        s.write("make an asset");
        s.key("Return");
        s.until(|_| true);
    };
    ask(&mut s);
    assert!(read(&s).contains("Pick a group"), "{}", read(&s));
    s.window.desk().run("group_nodes", []);
    s.until(|n| n.nodes.iter().any(|id| n.scene.group(id).is_some()));
    ask(&mut s);
    s.write("Crate");
    s.key("Return");
    s.until(|_| true);
    assert!(read(&s).contains("Crate"), "{}", read(&s));
    assert!(s.now().scene.kind_of("asset.crate").is_some());
}

/// When the mouse jumped from an edge to a face and then stood still, the bar went on naming the edge.
#[test]
fn what_is_lit_is_told_though_the_mouse_stands_still() {
    let mut s = stage();
    cube(&mut s);
    s.window.desk().run("select_none", []);
    s.until(|n| n.picked.is_empty());
    let view = s.find("3D view, 1 object").unwrap().1;
    s.go(view.middle());
    s.key("Home");
    s.key("Tab");
    assert_eq!(s.window.look().tool, Some(SHAPE));
    s.until(|_| true);
    let at = |s: &mut Stage, p: [f64; 3]| {
        let [x, y, _] = s.window.look().view().camera.place(p);
        let [mx, my] = view.middle();
        [mx + x as f32 * view.h / 2.0, my - y as f32 * view.h / 2.0]
    };
    let told = |s: &Stage| {
        read(s)
            .lines()
            .find(|l| l.contains("Arrows, Enter"))
            .unwrap_or("")
            .to_owned()
    };
    std::thread::sleep(std::time::Duration::from_millis(400)); // the view has come to rest
    s.until(|_| true);
    let to = at(&mut s, [0.5, -0.5, 0.5]);
    s.go(to);
    s.until(|_| true);
    assert!(told(&s).starts_with("Edge on Cube"), "{}", told(&s));
    // from here on only pictures the window asks for, as in the program
    let to = at(&mut s, [0.5, 0.1, 0.5]);
    s.go(to);
    while !s.window.desk().jobs().now().is_empty() {
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    std::thread::sleep(std::time::Duration::from_millis(20));
    let mut wants = true;
    for _ in 0..20 {
        if !std::mem::take(&mut wants) {
            break;
        }
        s.step(Vec::<Event>::new());
        wants = s.window.ui_of(0).asks.again == Some(0.0);
    }
    assert!(told(&s).starts_with("Face on Cube"), "{}", told(&s));
}

/// Both were of the scene before.
#[test]
fn a_new_scene_begins_without_old_messages_and_with_all_parts() {
    let mut s = stage();
    cube(&mut s);
    let view = s.place("3D view, 1 object");
    s.go(view);
    s.key("Tab");
    s.key("2");
    assert!(s.window.look().only.is_some());
    s.window.desk().tell("The old scene had something to say", true);
    s.step(vec![]);
    assert!(s.find("The old scene had something to say").is_some());
    s.window.desk().run("new_scene", []);
    s.until(|n| n.scene.objects().is_empty());
    assert!(s.find("The old scene had something to say").is_none());
    assert!(s.window.look().only.is_none());
}
