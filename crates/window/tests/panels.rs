// SPDX-License-Identifier: GPL-3.0-or-later
//! Panels, windows and workspaces, arranged with mouse and keys as a person does.

mod stage;

use std::path::PathBuf;

use orrastra_core::{Desk, Editor, Kept};
use orrastra_ui::accesskit::{Role, Toggled};
use orrastra_ui::{Rect, Theme, rect};
use orrastra_window::{Inner, Spot, Window};
use stage::{Camera, Stage};

fn place(s: &Stage, panel: &str) -> Rect {
    s.find(panel).unwrap_or_else(|| panic!("no {panel}")).1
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
    s.drag(border, [border[0] - 200.0, 300.0]);
    assert!((place(&s, "3D View").w - view.w + 200.0).abs() < 2.0);
    s.go([border[0] - 200.0, 300.0]);
    s.press();
    s.go(border);
    s.key("Escape");
    s.release();
    assert!((place(&s, "3D View").w - view.w + 200.0).abs() < 2.0);
    s.drag([border[0] - 200.0, 300.0], border);
    assert!(near(place(&s, "3D View"), view));

    // a corner into the panel makes two of it, into the next one takes that away
    let corner = [view.right() - 4.0, view.y + 4.0];
    s.drag(corner, [view.x + view.w * 0.6, view.y + 30.0]);
    let left = place(&s, "3D View");
    assert!((left.w - view.w * 0.6).abs() < 4.0, "{left:?} of {view:?}");
    camera.save(&mut s, "split");
    s.drag(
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
    s.drag(objects, there.middle());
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
    s.drag([settings.x + 15.0, settings.y + 18.0], [1700.0, 300.0]);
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
    // a frame that is gone to in one window is told to the others
    let arranged = s.window.arranged();
    s.key("Right");
    s.step(vec![]);
    assert_eq!(s.window.look().time, Some(1.0));
    assert!(s.window.arranged() != arranged);

    // the next sitting has it again, also when it is being written down just as the window goes
    std::thread::sleep(std::time::Duration::from_millis(1010));
    s.step(vec![]);
    s.window.keep();
    let mut s = stage(&file);
    assert_eq!(s.window.windows(), [(0, spot), (1, there)]);
    assert!(s.find("Settings").is_none());
    // and closed, its panel is where it came from
    s.window.gone(1);
    s.step(vec![]);
    assert!(near(place(&s, "Settings"), settings) && near(place(&s, "3D View"), view));
    // the next window has a number of its own: what the closed one still waited for is not for it
    s.window.placed(0, spot, Some(main));
    s.drag([settings.x + 15.0, settings.y + 18.0], [1700.0, 300.0]);
    assert_eq!(s.window.windows()[1].0, 2);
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
    // the bar for time has no room, but its menu is among them
    let menus: Vec<String> = all
        .filter(|l| l.starts_with("Animation, File"))
        .map(String::from)
        .collect();
    s.click_on(&menus[0]);
    s.step(vec![]);
    camera.save(&mut s, "small-menu");
    s.key("Up"); // the last entry of the last menu, far below the window's edge
    s.step(vec![]);
    let last = place(&s, "About Orrastra").middle();
    assert!(whole.has(last), "{last:?}");
    s.click(last);
    s.step(vec![]);
    s.step(vec![]);
    let version = s.tree.iter().flat_map(|t| &t.nodes).filter_map(|n| n.1.label());
    assert!(version.into_iter().any(|l| l.starts_with("Version: ")));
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
    s.click_on("Close until something else is done"); // the strip shows the same settings
    assert!(s.find("Radius").is_some() && s.find("Height").is_none());
    // it changes only what it shows, however many are picked
    desk.run("select_all", []);
    s.until(|n| n.picked.len() == 2);
    s.click_on("Location X");
    s.write("3");
    s.key("Return");
    let x = |n: &orrastra_core::State, id: &str| {
        let at = n.scene.objects().get(id).unwrap().setting("location").cloned();
        at.map_or(0.0, |v| v.numbers::<3>().unwrap()[0])
    };
    s.until(|n| x(n, &sphere) == 3.0);
    assert_eq!(x(&s.now(), &cylinder), 0.0);
    desk.run("select", [("objects", orrastra_scene::Value::Text(sphere))]);
    desk.run("delete", []);
    s.until(|n| n.scene.objects().len() == 1);
    desk.run("select", [("objects", orrastra_scene::Value::Text(cylinder))]);
    s.until(|n| n.picked.len() == 1);
    assert!(s.find("Height").is_some());
}

/// Runs a command by its name, as one does with F3.
fn search(s: &mut Stage, command: &str) {
    s.key("F3");
    s.write(command);
    s.key("Return");
    s.step(vec![]);
}

/// It happened: the views shared one picture, and the narrow one showed it squeezed.
#[test]
fn two_views_of_different_size_each_look_right() {
    let mut s = Stage::new();
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    s.click_on("Close until something else is done"); // the strip is over one view only
    let view = place(&s, "3D View");
    s.go(view.middle());
    search(&mut s, "split side by side");
    let border = place(&s, "3D View").right() + 2.5;
    s.drag([border, 300.0], [border - 200.0, 300.0]);
    s.go([5.0, 5.0]);
    s.until(|_| true);
    let left = place(&s, "3D View");
    let right = rect(left.right() + 5.0, view.y, view.right() - left.right() - 5.0, view.h);
    assert!(right.w > left.w + 300.0);
    let mut camera = Camera::new(&s);
    let picture = s.step(vec![]);
    let pixels = camera.whole(&picture, s.size);
    camera.save(&mut s, "two views");
    let around = |r: Rect| {
        let [x, y] = r.middle().map(|m| m as usize);
        let line = move |y: usize| (x - 90..x + 90).map(move |x| (y * 1440 + x) * 4);
        (y - 60..y + 60)
            .flat_map(line)
            .map(|i| i32::from(pixels[i]))
            .collect::<Vec<_>>()
    };
    let (a, b) = (around(left), around(right));
    let off = a.iter().zip(&b).filter(|(a, b)| (*a - *b).abs() > 30).count();
    assert!(off < a.len() / 50, "{off} of {} pixels are not the same", a.len());
}

/// Each looks around on its own, one that is closed leaves the keys to the other, and a scene from a PC with other panels looks
/// from where it did there.
#[test]
fn views_in_two_panels_look_around_apart() {
    let mut s = Stage::new();
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    let whole = place(&s, "3D View");
    s.go(whole.middle());
    s.key("Num 1");
    let front = s.window.look().view().camera;
    search(&mut s, "split side by side");
    let left = place(&s, "3D View").middle();
    let right = [whole.right() - 100.0, whole.middle()[1]];
    s.go(right);
    s.key("Num 7");
    let above = s.window.look().view().camera;
    assert!(above != front);
    s.go(left);
    s.step(vec![]);
    assert_eq!(s.window.look().view().camera, front);

    let path = std::env::temp_dir().join(format!("two-panels-{}.orrastra", std::process::id()));
    let path = path.to_string_lossy().into_owned();
    s.go(right);
    s.window.desk().run("save_scene", [("path", path.as_str().into())]);
    s.until(|n| n.file.is_some() && !n.changed());
    search(&mut s, "close panel");
    s.step(vec![]);
    assert!(near(place(&s, "3D View"), whole));
    assert_eq!(s.window.look().views.len(), 1);
    s.go([5.0, 5.0]);
    s.key("Num 3");
    let side = s.window.look().view().camera;
    assert!(side != front && side != above, "the keys go to a view that is gone");

    // the panel it was closed in has another number here
    let mut other = Stage::new();
    other.go(whole.middle());
    search(&mut other, "split side by side");
    other.go(left);
    search(&mut other, "close panel");
    other.step(vec![]);
    other.window.desk().run("load_scene", [("path", path.as_str().into())]);
    other.until(|n| n.scene.objects().len() == 1);
    std::fs::remove_file(path).unwrap();
    let looks = other.window.look();
    assert_eq!(looks.views.len(), 1);
    assert_eq!(looks.view().camera.is_from(), Some("Top"));
}

#[test]
fn a_panel_is_not_split_more_often_than_a_file_can_hold() {
    let file = file("splits");
    let mut s = stage(&file);
    s.go(place(&s, "3D View").middle());
    for _ in 0..30 {
        search(&mut s, "split side by side");
    }
    let count = |s: &Stage| {
        let nodes = &s.tree.as_ref().unwrap().nodes;
        nodes
            .iter()
            .filter(|(_, n)| n.label() == Some("Panel: 3D View"))
            .count()
    };
    let many = count(&s);
    assert!((10..30).contains(&many), "{many}");
    s.window.keep();
    assert_eq!(count(&stage(&file)), many);
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

/// Two scene lists beside each other are looked through apart, and what is asked for elsewhere happens in one of them.
#[test]
fn each_scene_list_has_its_own_search() {
    let file = file("lists");
    let mut s = stage(&file);
    let desk = s.window.desk().clone();
    desk.run("add_sphere", []);
    desk.run("add_cone", []);
    s.until(|n| n.scene.objects().len() == 2);
    let list = place(&s, "Objects");
    s.drag(
        [list.right() - 4.0, list.y + 4.0],
        [list.right() - 30.0, list.y + list.h * 0.5],
    );
    s.until(|_| true);
    let count = |s: &Stage, label: &str| {
        let nodes = &s.tree.as_ref().unwrap().nodes;
        let rows = nodes.iter().filter(|(_, n)| n.role() == Role::TreeItem);
        rows.filter(|(_, n)| n.label() == Some(label)).count()
    };
    assert_eq!((count(&s, "Sphere"), count(&s, "Cone")), (2, 2));
    s.click_on("Search Objects");
    s.write("sph");
    s.until(|_| true);
    assert_eq!((count(&s, "Sphere"), count(&s, "Cone")), (2, 1));
    s.key("Return");

    // F2 over the view: the name is typed where a list shows it
    desk.run(
        "select",
        [(
            "objects",
            s.now().scene.called("Sphere").next().unwrap().as_ref().into(),
        )],
    );
    s.until(|n| n.picked.len() == 1);
    s.go(place(&s, "3D View").middle());
    s.key("F2");
    s.until(|_| true);
    s.write("Ball");
    s.key("Return");
    s.until(|n| n.scene.called("Ball").next().is_some());

    // how a list is sorted is there again the next time
    s.click_on("Filter");
    s.click_on("Sort by Hand");
    s.key("Escape");
    s.window.keep();
    let mut s = stage(&file);
    s.click_on("Filter");
    let (sort, _) = s.find("Sort by Hand").unwrap();
    assert_eq!(sort.toggled(), Some(Toggled::True));
}

/// Size, colors and motion are preferences, also when a command sets them. The page takes the place of the panels in the window
/// it was asked for in, and the other windows go on.
#[test]
fn the_look_of_the_window_is_a_preference() {
    let mut s = Stage::new();
    for name in ["Larger", "High Contrast", "Reduce Motion"] {
        search(&mut s, name);
    }
    s.step(vec![]);
    assert_eq!((s.window.size(), s.window.theme()), (1.15, Theme::Contrast));
    assert!(s.window.look().still);
    let chosen = s.window.desk().preferences();
    s.window.desk().prefer(chosen.reset(Kept::Settings, Some("Interface")));
    s.step(vec![]);
    assert_eq!((s.window.size(), s.window.theme()), (1.0, Theme::Dark));
    assert!(!s.window.look().still);

    let main = Inner {
        area: rect(0.0, 0.0, 1440.0, 900.0),
        scale: 1.0,
    };
    let spot = s.window.windows()[0].1;
    s.window.placed(0, spot, Some(main));
    s.step(vec![]);
    let settings = place(&s, "Settings");
    s.drag([settings.x + 15.0, settings.y + 18.0], [1700.0, 300.0]);
    s.key("Ctrl+,");
    s.step(vec![]);
    assert!(s.find("Search preferences and keys").is_some() && s.find("3D View").is_none());
    // the size waits until the hand lets go, or the number would run away from under it
    s.go(place(&s, "Interface Size").middle());
    s.press();
    s.go([1200.0, 200.0]);
    s.step(vec![]);
    assert!(s.window.desk().preferences().number("interface_size") > 1.0 && s.window.size() == 1.0);
    s.release();
    s.step(vec![]);
    assert!(s.window.size() > 1.0);
    let size = std::mem::replace(&mut s.size, [300.0, 500.0]);
    s.at = 1;
    s.step(vec![]);
    assert!(s.find("Settings").is_some() && s.find("Search preferences and keys").is_none());
    (s.at, s.size) = (0, size);
    s.key("Escape");
    s.step(vec![]);
    assert!(s.find("3D View").is_some());
    // asked for in a window too small for it
    (s.at, s.size) = (1, [300.0, 500.0]);
    s.key("Ctrl+,");
    s.step(vec![]);
    assert!(s.find("Settings").is_some());
    (s.at, s.size) = (0, size);
    s.step(vec![]);
    assert!(s.find("Search preferences and keys").is_some());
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
