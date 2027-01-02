// SPDX-License-Identifier: GPL-3.0-or-later
//! Lights by hand: added from the menu, seen and picked by their lines, turned to a place, and changed in the panel.

mod stage;

use orrastra_nodes::light::{Light, Shines};
use orrastra_nodes::{Time, places};
use orrastra_scene::{Value, across, dot, minus};
use orrastra_ui::Rect;
use orrastra_window::File;
use stage::{Camera, Stage};

fn view(s: &Stage) -> Rect {
    let nodes = &s.tree.as_ref().unwrap().nodes;
    let is_view = |n: &&(_, orrastra_ui::accesskit::Node)| n.1.label().is_some_and(|l| l.starts_with("3D view"));
    let r = nodes.iter().find(is_view).unwrap().1.bounds().unwrap();
    // the tree counts in pixels, the mouse in points
    let [x, y, w, h] = [r.x0, r.y0, r.x1 - r.x0, r.y1 - r.y0].map(|x| x as f32 / s.scale);
    orrastra_ui::rect(x, y, w, h)
}

const TIME: Time = Time { frame: 0.0, fps: 24.0 };

#[test]
fn a_light_is_added_picked_turned_and_changed() {
    let mut s = Stage::new();
    if std::env::var_os("ORRASTRA_PICTURES").is_some() {
        s.scale = 2.0;
    }
    s.size = [1440.0, 1250.0]; // high enough for all settings of a light
    let mut camera = Camera::new(&s);
    s.window.desk().run("add_cube", []);
    s.until(|n| n.picked.len() == 1);
    for (name, label) in [
        ("Point Light", "Point"),
        ("Sun Light", "Sun"),
        ("Spot Light", "Spot"),
        ("Area Light", "Area"),
    ] {
        s.click_on("Add");
        s.click_on(name);
        s.until(|n| n.active.as_ref().is_some_and(|id| &**n.scene.label(id) == label));
        s.key("Home");
        (0..30).for_each(|_| drop(s.step(vec![])));
        camera.save(&mut s, &format!("light-{label}"));
        if label != "Area" {
            s.window.desk().run("delete", []);
            s.until(|n| n.scene.objects().len() == 1);
            s.window.desk().run("select_all", []);
            s.until(|n| n.picked.len() == 1);
        }
    }
    let area = s.now().active.clone().unwrap();
    // only what acts is in the panel
    assert!(s.find("Size").is_some() && s.find("Blend").is_none() && s.find("Kelvin").is_none());

    // its lines are what a click is for
    let stands = |s: &Stage| {
        let frame = places(&s.now().scene, TIME).frame(&area).unwrap();
        let light = Light::at(&s.now().scene, s.now().scene.objects().get(&area).unwrap(), TIME).unwrap();
        light.stands(&frame)
    };
    let (light, at) = stands(&s);
    let Shines::Area { size: [x, y], .. } = light.shape else {
        panic!()
    };
    let seen = s.window.look().view().camera;
    let on_screen = |p: [f64; 3]| {
        let (view, [x, y, _]) = (view(&s), seen.place(p));
        let ([mx, my], half) = (view.middle(), view.h / 2.0);
        [mx + x as f32 * half, my - y as f32 * half]
    };
    let edge = on_screen(at.point([x / 2.0, y / 6.0, 0.0]));
    let top = on_screen([0.0, 0.0, 1.0]);
    s.key("Alt+A");
    s.until(|n| n.picked.is_empty());
    s.click(edge);
    s.until(|n| n.picked[..] == [area.clone()]);

    // turned to the place that is clicked
    s.go(top);
    s.key("Shift+T");
    s.click(top);
    let before = at.turn;
    s.until(|n| places(&n.scene, TIME).frame(&area).unwrap().turn != before);
    let (_, at) = stands(&s);
    let (ahead, to) = (at.turn.map(|row| -row[2]), minus([0.0, 0.0, 1.0], at.at));
    let aside = across(ahead, to);
    assert!(
        dot(aside, aside).sqrt() < 0.05,
        "it shines past the place that was clicked"
    );

    // another type shows what that has, and its light shows at once
    s.window.desk().run(
        "set_node_param",
        [
            ("node", Value::Text(area.clone())),
            ("param", "kind".into()),
            ("value", "spot".into()),
        ],
    );
    s.until(|n| {
        matches!(
            Light::at(&n.scene, n.scene.objects().get(&area).unwrap(), TIME)
                .unwrap()
                .shape,
            Shines::Spot { .. }
        )
    });
    s.step(vec![]);
    assert!(s.find("Blend").is_some() && s.find("Size").is_none());
    camera.save(&mut s, "light-changed");

    // typed as a data sheet says it, in the unit that is chosen and in another
    let watts = |s: &Stage| stands(s).0.watts();
    s.window.desk().run(
        "set_node_param",
        [
            ("node", Value::Text(area.clone())),
            ("param", "power_unit".into()),
            ("value", "cd".into()),
        ],
    );
    s.until(|_| true);
    for (text, candela) in [
        ("500", 500.0),
        ("1366 W", 1366.0 * 683.0 / (4.0 * std::f64::consts::PI)),
    ] {
        s.click_on("Power");
        s.write(text);
        s.key("Return");
        s.until(|_| true);
        let is = watts(&s) * 683.0 / (4.0 * std::f64::consts::PI);
        assert!((is / candela - 1.0).abs() < 1e-6, "{text}: {is} cd");
    }
    camera.save(&mut s, "light-candela");
}

/// A picture of a sky that falls on the window lights the scene, and the panel shows only what acts.
#[test]
fn a_sky_is_added_and_a_picture_dropped_for_it() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("day.hdr");
    let bytes = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 1 +X 2\n\x80\x80\x80\x81\x80\x80\x80\x80";
    std::fs::write(&file, bytes).unwrap();
    let mut s = Stage::new();
    s.size = [1440.0, 1250.0];
    let mut camera = Camera::new(&s);
    s.window.desk().run("add_cube", []);
    s.until(|n| n.picked.len() == 1);
    s.click_on("Add");
    s.click_on("Sky");
    s.until(|n| n.scene.objects().len() == 2);
    (0..30).for_each(|_| drop(s.step(vec![])));
    assert!(s.find("Sun Elevation").is_some() && s.find("Latitude").is_none() && s.find("Background Color").is_none());
    camera.save(&mut s, "sky");
    s.window.dropped(&file);
    let kind = |n: &orrastra_core::State| {
        let node = n.scene.nodes_typed("sky").next().and_then(|n2| n.scene.nodes().get(n2));
        node.and_then(|n| n.setting("kind")).cloned()
    };
    s.until(|n| kind(n) == Some("picture".into()));
    s.step(vec![]);
    assert!(s.now().scene.objects().len() == 2, "a scene has one sky");
    assert!(s.find("Sun Elevation").is_none() && s.find("Picture").is_some());
    // another by the folder beside its name
    s.click_on("Choose a File");
    let wanted = s.window.wants_file().unwrap();
    assert_eq!(wanted, File::Setting);
    let other = folder.path().join("dusk.hdr");
    std::fs::copy(&file, &other).unwrap();
    s.window.chosen(wanted, Some(&other));
    s.until(|n| n.scene.outside().keys().any(|p| p.ends_with("dusk.hdr")));
    s.window.desk().run("undo", []);
    s.window.desk().run("undo", []);
    s.until(|n| kind(n) == Some("sky".into()));
}

/// The file of a real lamp falls on the window and is the active light's. Without one the person hears what to do.
#[test]
fn a_light_file_dropped_is_for_the_active_light() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("lamp.ies");
    let text = "IESNA:LM-63-2002\nTILT=NONE\n1 -1 1 2 1 1 2 0 0 0 1 1 50\n0 90\n0\n200 100\n";
    std::fs::write(&file, text).unwrap();
    let mut s = Stage::new();
    s.size = [1440.0, 1250.0];
    s.window.desk().run("add_cube", []);
    s.until(|n| n.picked.len() == 1);
    s.window.dropped(&file);
    (0..3).for_each(|_| drop(s.step(vec![])));
    assert!(
        s.find("An IES file is for a light. Click a light first, then drop the file again")
            .is_some()
    );
    s.window.desk().run("add_point_light", []);
    s.until(|n| n.scene.objects().len() == 2);
    s.step(vec![]);
    s.window.dropped(&file);
    s.until(|n| n.scene.outside().keys().any(|p| p.ends_with("lamp.ies")));
    (0..30).for_each(|_| drop(s.step(vec![])));
    assert!(s.find("IES File").is_some());
}
