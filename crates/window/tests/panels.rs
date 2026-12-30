// SPDX-License-Identifier: GPL-3.0-or-later
//! Panels, windows and workspaces, arranged with mouse and keys as a person does.

#[allow(dead_code, reason = "window.rs uses the rest")]
mod stage;

use std::path::PathBuf;

use orrastra_core::{Desk, Editor};
use orrastra_ui::{Rect, rect};
use orrastra_window::{Inner, Spot, Window};
use stage::{Camera, Stage};

fn place(s: &Stage, panel: &str) -> Rect {
    s.find(panel).unwrap_or_else(|| panic!("no {panel}")).1
}

fn drag(s: &mut Stage, from: [f32; 2], to: [f32; 2]) {
    s.go(from);
    s.press();
    s.go([(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0]);
    s.go(to);
    s.release();
}

fn near(a: Rect, b: Rect) -> bool {
    [a.x - b.x, a.y - b.y, a.w - b.w, a.h - b.h]
        .iter()
        .all(|d| d.abs() < 2.0)
}

/// A folder of its own for a layout file, empty at first.
fn file(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("orrastra-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    folder.join("layout.json")
}

fn stage(file: &std::path::Path) -> Stage {
    let mut s = Stage::with(Window::open(Desk::open(|| {}), Some(file.into())));
    s.until(|_| true);
    s
}

#[test]
fn panels_are_arranged_by_hand() {
    let mut s = Stage::new();
    let mut camera = Camera::new(&s);
    s.hall();
    let (view, list) = (place(&s, "3D View"), place(&s, "Objects"));
    // a border: it goes along, and Esc puts it back
    let border = [view.right() + 2.5, 300.0];
    drag(&mut s, border, [border[0] - 200.0, 300.0]);
    assert!((place(&s, "3D View").w - view.w + 200.0).abs() < 2.0);
    s.go([border[0] - 200.0, 300.0]);
    s.press();
    s.go(border);
    s.key("Escape");
    s.release();
    assert!((place(&s, "3D View").w - view.w + 200.0).abs() < 2.0);
    drag(&mut s, [border[0] - 200.0, 300.0], border);
    assert!(near(place(&s, "3D View"), view));

    // a corner into the panel makes two of it, into the next one takes that away
    let corner = [view.right() - 4.0, view.y + 4.0];
    drag(&mut s, corner, [view.x + view.w * 0.6, view.y + 30.0]);
    let left = place(&s, "3D View");
    assert!((left.w - view.w * 0.6).abs() < 4.0, "{left:?} of {view:?}");
    camera.save(&mut s, "split");
    drag(
        &mut s,
        [left.right() - 4.0, left.bottom() - 4.0],
        [view.right() - 100.0, left.y + 100.0],
    );
    assert!(near(place(&s, "3D View"), view));

    // its button moves a panel: to a side of another, or into its place
    let settings = place(&s, "Settings");
    let button = |r: Rect| [r.x + 15.0, r.y + 18.0];
    s.go(button(settings));
    s.press();
    s.go([400.0, 400.0]);
    s.go([view.x + 20.0, view.y + view.h / 2.0]);
    camera.save(&mut s, "move");
    s.release();
    assert!((place(&s, "Settings").x - view.x).abs() < 2.0);
    assert!(place(&s, "3D View").x > view.x + 100.0);
    let there = place(&s, "3D View");
    let objects = button(place(&s, "Objects"));
    drag(&mut s, objects, there.middle());
    assert!(near(place(&s, "Objects"), there));
    assert!((place(&s, "3D View").x - list.x).abs() < 2.0);

    // one fills the window and goes back; a workspace put back is as it was
    s.go(there.middle());
    s.key("Ctrl+Space");
    s.step(vec![]);
    assert!(s.find("Settings").is_none() && place(&s, "Objects").w > 1300.0);
    s.key("Ctrl+Space");
    s.step(vec![]);
    assert!(near(place(&s, "Objects"), there));
    s.key("F3");
    s.write("reset layout");
    s.key("Return");
    s.step(vec![]);
    assert!(near(place(&s, "3D View"), view));
    assert!(near(place(&s, "Objects"), list));
}

#[test]
fn a_panel_has_a_window_of_its_own_and_comes_back() {
    let file = file("window");
    let mut s = stage(&file);
    let main = Inner {
        area: rect(100.0, 50.0, 1440.0, 810.0),
        scale: 1.0,
    };
    let spot = Spot {
        at: Some([92, 20]),
        size: [1440.0, 810.0],
        maximized: false,
    };
    s.window.placed(0, spot, Some(main));
    s.step(vec![]);
    let (view, settings) = (place(&s, "3D View"), place(&s, "Settings"));
    drag(&mut s, [settings.x + 15.0, settings.y + 18.0], [1700.0, 300.0]);
    assert!(s.find("Settings").is_none());
    let [(0, _), (1, there)] = s.window.windows()[..] else {
        panic!("one more window")
    };
    let at = there.at.unwrap();
    assert!((at[0] - 1776).abs() < 40 && (at[1] - 306).abs() < 40, "{at:?}");

    // the new one, as the program opens it
    s.at = 1;
    s.size = there.size;
    s.step(vec![]);
    let alone = place(&s, "Settings");
    assert!(alone.w > there.size[0] - 12.0 && alone.h > there.size[1] - 12.0);
    Camera::new(&s).save(&mut s, "beside");

    // the next sitting has it again
    s.window.keep();
    let mut s = stage(&file);
    assert_eq!(s.window.windows(), [(0, spot), (1, there)]);
    assert!(s.find("Settings").is_none());
    // and closed, its panel is where it came from
    s.window.gone(1);
    s.step(vec![]);
    assert!(near(place(&s, "Settings"), settings) && near(place(&s, "3D View"), view));
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

/// Neither one that was cut off nor one of a newer Orrastra keeps the window from opening, and both are kept.
#[test]
fn a_layout_that_cannot_be_read_is_put_aside() {
    let file = file("broken");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    for text in [r#"{"format": 1, "workspaces": [{"na"#, r#"{"format": 99}"#, ""] {
        std::fs::write(&file, text).unwrap();
        let s = stage(&file);
        assert!(s.find("3D View").is_some() && s.find("Settings").is_some());
        assert!(
            s.window
                .desk()
                .notice()
                .is_some_and(|n| n.bad && n.text.contains("layout.old.json"))
        );
        assert_eq!(std::fs::read_to_string(file.with_extension("old.json")).unwrap(), text);
    }
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

/// The smallest window with text one and a half times as large: nothing goes out of reach.
#[test]
fn everything_is_reached_in_a_small_window() {
    let mut s = Stage::new();
    let mut camera = Camera::new(&s);
    s.window.show(Editor::Nodes, true);
    s.size = [426.0, 266.0];
    s.step(vec![]);
    camera.save(&mut s, "small");
    let whole = rect(0.0, 0.0, 426.0, 266.0);
    for panel in ["3D View", "Objects", "Settings", "Node Editor"] {
        let r = place(&s, &format!("Panel: {panel}"));
        assert!(whole.both(&r).w >= r.w && whole.both(&r).h >= r.h, "{panel}: {r:?}");
    }
    let all = s.tree.iter().flat_map(|t| &t.nodes).filter_map(|n| n.1.label());
    let menus: Vec<String> = all.filter(|l| l.ends_with(", Window")).map(String::from).collect();
    s.click_on(&menus[0]);
    s.step(vec![]);
    camera.save(&mut s, "small-menu");
    s.key("Up"); // the last entry of the last menu, far below the window's edge
    s.step(vec![]);
    let last = place(&s, "Reduce Motion").middle();
    assert!(whole.has(last), "{last:?}");
    s.click(last);
    s.step(vec![]);
    assert!(s.window.look().still);
}

/// The screen it was on is gone, or the window is larger than the one it is on now.
#[test]
fn a_window_opens_where_it_can_be_reached() {
    let screens = [
        (rect(0.0, 0.0, 1920.0, 1080.0), 1.0),
        (rect(1920.0, 0.0, 3840.0, 2160.0), 2.0),
    ];
    let spot = |at, size| Spot {
        at: Some(at),
        size,
        maximized: false,
    };
    let fits = spot([2000, 100], [1200.0, 800.0]);
    assert_eq!(fits.on(&screens), fits);
    let back = fits.on(&screens[..1]);
    assert_eq!(back.at, Some([360, 140]));
    let large = spot([-4000, 90], [5000.0, 3000.0]).on(&screens);
    assert!(large.size[0] <= 1920.0 && large.size[1] <= 1080.0);
    assert!(large.at.unwrap()[0] >= 0 && large.at.unwrap()[1] >= 0);
}

/// Settings that are pinned show the same thing whatever is picked, until that is gone.
#[test]
fn pinned_settings_stay() {
    let mut s = Stage::new();
    let desk = s.window.desk().clone();
    desk.run("add_sphere", []);
    s.until(|n| n.scene.objects().len() == 1);
    let sphere = s.now().picked[0].clone();
    let settings = place(&s, "Settings").middle();
    s.go(settings);
    s.click_on("Pin");
    desk.run("add_cylinder", []);
    s.until(|n| n.scene.objects().len() == 2);
    let cylinder = s.now().picked[0].clone();
    assert!(s.find("Radius").is_some() && s.find("Height").is_none());
    desk.run("select", [("objects", orrastra_scene::Value::Text(sphere))]);
    desk.run("delete", []);
    s.until(|n| n.scene.objects().len() == 1);
    desk.run("select", [("objects", orrastra_scene::Value::Text(cylinder))]);
    s.until(|n| n.picked.len() == 1);
    assert!(s.find("Height").is_some());
}

/// The same window in every theme, to look at. That text can be read in each is checked where the colors are.
#[test]
fn every_theme_is_drawn() {
    let mut s = Stage::new();
    let mut camera = Camera::new(&s);
    s.hall();
    s.click_on("Shading");
    s.until(|_| true);
    let mut seen = vec![];
    for name in ["Light", "High Contrast", "Dark"] {
        s.key("F3");
        s.write(name);
        s.key("Return");
        s.step(vec![]);
        camera.save(&mut s, name);
        seen.push(camera.take(&mut s)[..3].to_vec());
    }
    assert!(seen[0] != seen[1] && seen[1] != seen[2] && seen[2] != seen[0]);
}
