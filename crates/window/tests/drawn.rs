// SPDX-License-Identifier: GPL-3.0-or-later
//! Ramps, curves and colors in the settings, drawn with the mouse as a person does.

mod stage;

use orrastra_scene::Value;
use orrastra_ui::accesskit::Role;
use orrastra_ui::{Rect, Under, rect};
use stage::{Camera, Stage};

/// A window with the settings of one node of this type.
fn settings(kind: &str) -> Stage {
    let mut s = Stage::new();
    s.size = [1440.0, 1100.0];
    s.window.desk().run("add_node", [("type", kind.into())]);
    s.until(|n| n.nodes.len() == 1);
    s
}

fn text(s: &Stage, setting: &str) -> String {
    let now = s.now();
    let node = now.scene.nodes().get(&now.nodes[0]).unwrap();
    let own = node.setting(setting).and_then(Value::text);
    own.unwrap_or("nothing of its own").to_owned()
}

fn field(s: &Stage, role: Role, label: &str) -> Rect {
    let all = &s.tree.as_ref().unwrap().nodes;
    let (_, node) = all
        .iter()
        .find(|(_, n)| n.role() == role && n.label() == Some(label))
        .unwrap();
    let b = node.bounds().unwrap();
    rect(b.x0 as f32, b.y0 as f32, (b.x1 - b.x0) as f32, (b.y1 - b.y0) as f32)
}

fn steps(s: &Stage) -> usize {
    s.window.desk().history().done.len()
}

#[test]
fn a_ramp_is_drawn_by_hand() {
    let mut s = settings("value_ramp");
    let bar = field(&s, Role::ColorWell, "Ramp").shrink(6.0, 0.0);
    let at = |x: f32| [bar.x + bar.w * x, bar.y + 12.0];
    let before = steps(&s);

    s.hold("Ctrl");
    s.click(at(0.25));
    s.hold("");
    s.until(|_| true);
    assert_eq!(text(&s, "ramp"), "0: 0 0 0, 0.25: 0.25 0.25 0.25, 1: 1 1 1");
    // one drag is one step, and it goes past others
    s.drag(at(0.0), at(0.5));
    s.until(|_| true);
    assert_eq!(text(&s, "ramp"), "0.25: 0.25 0.25 0.25, 0.5: 0 0 0, 1: 1 1 1");
    assert_eq!(steps(&s), before + 2);
    Camera::new(&s).save(&mut s, "ramp");

    // Esc in the middle of it, off the bar, and the keys
    s.go(at(0.5));
    s.press();
    s.go(at(0.8));
    s.go(at(0.7));
    s.key("Escape");
    s.release();
    s.until(|_| true);
    assert_eq!(text(&s, "ramp"), "0.25: 0.25 0.25 0.25, 0.5: 0 0 0, 1: 1 1 1");
    s.drag(at(0.5), [bar.x + bar.w * 0.5, bar.bottom() + 60.0]);
    s.until(|_| true);
    assert_eq!(text(&s, "ramp"), "0.25: 0.25 0.25 0.25, 1: 1 1 1");
    s.click_on("Flip");
    s.click_on("Even");
    s.until(|_| true);
    assert_eq!(text(&s, "ramp"), "0: 1 1 1, 0.75: 0.25 0.25 0.25");
    s.click_on("Position");
    s.key("Ctrl+A");
    s.write("0.125");
    s.key("Return");
    s.until(|_| true);
    assert!(text(&s, "ramp").starts_with("0.125: "), "{}", text(&s, "ramp"));
}

#[test]
fn a_curve_is_drawn_by_hand() {
    let mut s = settings("value_curve");
    let graph = field(&s, Role::Canvas, "Curve");
    // the square from 0 to 1 with a twentieth around it
    let at = |x: f32, y: f32| {
        let part = |x: f32| (x + 0.05) / 1.1;
        [graph.x + graph.w * part(x), graph.bottom() - graph.h * part(y)]
    };
    let place = |s: &Stage, i: usize| -> [f64; 2] {
        let text = text(s, "curve");
        let parts = text.split(' ').nth(i).unwrap().split(',');
        let all: Vec<f64> = parts.take(2).map(|x| x.parse().unwrap()).collect();
        [all[0], all[1]]
    };
    let before = steps(&s);
    // on the line itself, and dragged on in the same go
    s.drag(at(0.5, 0.5), at(0.25, 0.75));
    s.until(|_| true);
    let [x, y] = place(&s, 1);
    assert!(
        (x - 0.25).abs() < 0.01 && (y - 0.75).abs() < 0.01,
        "{}",
        text(&s, "curve")
    );
    assert_eq!(steps(&s), before + 1);
    s.click_on("Handle Type");
    s.click_on("Vector");
    s.until(|_| true);
    assert!(text(&s, "curve").contains(",corner"), "{}", text(&s, "curve"));
    Camera::new(&s).save(&mut s, "curve");
    s.click(at(0.25, 0.75));
    s.key("Delete");
    s.until(|_| true);
    assert_eq!(text(&s, "curve"), "0,0 1,1");
    s.click_on("Ready curves");
    s.click_on("Falling");
    s.until(|_| true);
    assert_eq!(text(&s, "curve"), "0,1 1,0");
    s.click_on("Add Curve");
    s.until(|_| true);
    assert_eq!(text(&s, "red"), "0,0 1,1");
}

#[test]
fn a_color_is_drawn_onto_another_field() {
    let mut s = settings("look_surface");
    s.size = [1440.0, 2400.0];
    s.until(|_| true);
    let all = &s.tree.as_ref().unwrap().nodes;
    let wells = all.iter().filter(|(_, n)| n.role() == Role::ColorWell);
    let names: Vec<String> = wells.map(|(_, n)| n.label().unwrap().to_owned()).collect();
    let [from, to] = [0, 1].map(|i| field(&s, Role::ColorWell, &names[i]).middle());
    let shown = |s: &Stage, name: &str| s.find(name).unwrap().0.value().unwrap().to_owned();
    assert_ne!(shown(&s, &names[0]), shown(&s, &names[1]));
    s.drag(from, to);
    s.until(|_| true);
    assert_eq!(shown(&s, &names[0]), shown(&s, &names[1]));
    assert!(s.find("Hex").is_none(), "no picker opened");
}

#[test]
fn colors_are_taken_from_the_screen_and_saved() {
    let mut s = settings("value_ramp");
    s.window.ui.sees_screen = true;
    let see = |s: &mut Stage, color: [f64; 3], held: bool, let_go: bool| {
        s.under = Some(Under {
            color,
            held,
            let_go,
            given_up: false,
        });
        s.step(vec![]);
    };
    s.until(|_| true);
    // over a swatch
    s.go(field(&s, Role::ColorWell, "Color").middle());
    s.key("E");
    see(&mut s, [1.0, 0.0, 0.0], false, false);
    assert_eq!(text(&s, "ramp"), "0: 0 0 0, 1: 1 1 1", "only looked at so far");
    see(&mut s, [1.0, 0.0, 0.0], true, false);
    see(&mut s, [0.0, 0.0, 1.0], false, true);
    s.until(|_| true);
    assert_eq!(text(&s, "ramp"), "0: 0.5 0 0.5, 1: 1 1 1", "the middle of both");
    // one that is given up changes nothing
    s.under = None;
    s.key("E");
    s.key("Escape");
    see(&mut s, [0.0, 1.0, 0.0], false, true);
    s.under = None;
    s.until(|_| true);
    assert_eq!(text(&s, "ramp"), "0: 0.5 0 0.5, 1: 1 1 1");

    s.click(field(&s, Role::ColorWell, "Color").middle());
    s.click_on("Save this color, for all scenes");
    s.until(|_| true);
    assert_eq!(s.window.desk().preferences().swatches(), [[0.5, 0.0, 0.5]]);
    Camera::new(&s).save(&mut s, "saved-colors");
    s.key("Escape");

    s.click_on("Take a ramp from the screen");
    for (color, held) in [(0.0, true), (0.5, true), (1.0, true), (1.0, false)] {
        see(&mut s, [color, 0.0, 0.0], held, !held);
    }
    s.under = None;
    s.until(|_| true);
    assert_eq!(text(&s, "ramp"), "0: 0 0 0, 0.6667: 1 0 0, 1: 1 0 0");
}
