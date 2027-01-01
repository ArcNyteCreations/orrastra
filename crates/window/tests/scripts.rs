// SPDX-License-Identifier: GPL-3.0-or-later
//! Scripts and add-ons as a person uses them. A test program of its own, because add-ons change the list of tools.

mod stage;

use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use orrastra_core::{Arrange, Desk, Editor, Folders, Start};
use orrastra_scene::Value;
use orrastra_ui::{Event, Stroke};
use stage::{Camera, Stage};

struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Home {
        let folder = std::env::temp_dir().join(format!("orrastra-window-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        Home(folder)
    }

    fn stage(&self) -> Stage {
        let folders = Folders {
            person: self.0.join("person"),
            local: self.0.join("local"),
        };
        Stage::of(Desk::open_in(Some(folders), Start::default(), || {}))
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Makes pictures until this is so.
fn until(s: &mut Stage, what: &str, done: impl Fn(&Stage) -> bool) {
    let began = Instant::now();
    while !done(s) {
        s.step(vec![]);
        let notice = s.window.desk().notice();
        assert!(began.elapsed() < Duration::from_secs(20), "{what}; notice: {notice:?}");
        std::thread::sleep(Duration::from_millis(2));
    }
    s.step(vec![]);
}

fn said(s: &Stage, text: &str) -> bool {
    s.window.desk().python().output().contains(text)
}

fn type_script(s: &mut Stage, text: &str) {
    s.click_on("Python code");
    s.key("Ctrl+A");
    s.write(text);
}

#[test]
fn a_script_is_written_run_and_put_right() {
    let home = Home::new("written");
    let mut s = home.stage();
    s.size = [1920.0, 1080.0];
    let mut camera = Camera::new(&s);
    s.key("Shift+F4");
    s.step(vec![]);
    assert!(s.find("First Script").is_some());
    type_script(
        &mut s,
        "def far(many):\n    return many + missing\n\napp.add_cube()\nfar(2)\n",
    );
    s.key("Ctrl+Return");
    until(&mut s, "the mistake", |s| s.window.desk().python().mistake().is_some());
    until(&mut s, "it ends", |s| s.window.desk().python().running().is_none());
    let mistake = s.window.desk().python().mistake().unwrap();
    assert_eq!((&*mistake.file, mistake.line), ("First Script", 2));
    assert!(s.now().scene.objects().is_empty(), "a broken script leaves nothing");
    camera.save(&mut s, "script-mistake");

    // only what is selected runs
    type_script(&mut s, "print('first')\nprint('second')");
    s.key("Home");
    s.key("Shift+End");
    s.click_on("Run Selection");
    until(&mut s, "the second line", |s| {
        said(s, "second") && s.window.desk().python().running().is_none()
    });
    assert!(!said(&s, "first"));

    // the console keeps what it was given, and completes the name of a tool
    s.click_on("A line of Python. Tab completes, Up brings back");
    for line in ["x = 20", "print('x is', x + 1)"] {
        s.write(line);
        s.key("Return");
        until(&mut s, "it is heard and ends", |s| {
            said(s, &format!(">>> {line}")) && s.window.desk().python().running().is_none()
        });
    }
    until(&mut s, "the console", |s| said(s, "x is 21"));
    s.write("app.add_sph");
    s.key("Tab");
    s.step(vec![]);
    camera.save(&mut s, "script-complete");
    s.key("Down");
    s.key("Return");
    s.write(")");
    s.key("Return");
    s.until(|n| n.scene.objects().len() == 1);
    until(&mut s, "it ends", |s| s.window.desk().python().running().is_none());

    s.click_on("Commands");
    s.step(vec![]);
    camera.save(&mut s, "script-done");
    s.click_on("New Script");
    s.step(vec![]);
    let made = s.window.desk().scripts().active().unwrap();
    assert!(made.text.contains("app.add_sphere("), "{}", made.text);

    // what is typed goes on to the disk also when there are more steps than Undo keeps
    type_script(&mut s, "x");
    let press = |key: &str| {
        Event::Key(Stroke {
            key: key.into(),
            ..Stroke::default()
        })
    };
    s.step((0..2100).map(|_| press("Return")).collect());
    s.step(vec![press("Backspace")]);
    let kept = s.window.desk().scripts().active().unwrap();
    assert_eq!(kept.text.len(), 2100);

    s.click_on("Tool Help");
    s.step(vec![]);
    s.click_on("Search the tools");
    s.write("add_c");
    s.key("Return");
    s.step(vec![]);
    s.click_on("add_cylinder");
    s.step(vec![]);
    camera.save(&mut s, "script-help");

    // what was typed is there the next time
    let pages = s.window.desk().scripts().pages().len();
    let _still = s.window.desk().scripts().clone(); // a thread that is not done yet
    s.window.desk().close();
    drop(s);
    let mut s = home.stage();
    s.key("Shift+F4");
    s.step(vec![]);
    assert_eq!(s.window.desk().scripts().pages().len(), pages);
}

#[test]
fn an_addon_is_installed_set_up_and_used() {
    let home = Home::new("addon");
    let from = home.0.join("tiles");
    fs::create_dir_all(&from).unwrap();
    let about = r#"{"id": "tiles", "name": "Tiles", "version": "1.0", "help": "Rows of tiles", "uses": ["files"],
        "settings": {"many": {"label": "Many", "integer": true, "min": 1, "max": 50, "default": 3}},
        "commands": [{"id": "row", "name": "Row of Tiles", "help": "Adds a row", "menu": "Add"}],
        "panels": [{"name": "Tiles", "rows": [{"text": "Lays tiles side by side"}, {"setting": "many"}, {"command": "row"}]}]}"#;
    let code = "def row(app):\n    for i in range(app.settings['many']):\n        app.move(objects=app.add_cube(), by=[i, 0, 0])\n";
    fs::write(from.join("addon.json"), about).unwrap();
    fs::write(from.join("main.py"), code).unwrap();

    let mut s = home.stage();
    s.size = [1920.0, 1200.0];
    let mut camera = Camera::new(&s);
    s.window.look().arrange.push(Arrange::Toggle(Editor::Addons));
    let path = from.to_string_lossy().into_owned();
    s.window.desk().run("install_addon", [("path", (&*path).into())]);
    until(&mut s, "the offer", |s| s.find("Install").is_some());
    camera.save(&mut s, "addon-offer");
    s.click_on("Units"); // folded, there is room for what an add-on shows below
    s.click_on("Install");
    until(&mut s, "it is there", |s| s.find("Row of Tiles").is_some());
    s.click_on("Many");
    s.key("Ctrl+A");
    s.write("4");
    s.key("Return");
    until(&mut s, "the setting", |s| {
        s.window.desk().addons().all()[0].set.get("many") == Some(&Value::Int(4))
    });
    s.click_on("Row of Tiles");
    s.until(|n| n.scene.objects().len() == 4);
    camera.save(&mut s, "addon");

    // a value of one's own
    let object = s.now().active.clone().unwrap();
    s.window.desk().run(
        "set_custom",
        [
            ("object", Value::Text(object)),
            ("name", "price".into()),
            ("value", 2.5.into()),
        ],
    );
    s.click_on("Filter settings");
    s.write("pri");
    until(&mut s, "the value", |s| s.find("price").is_some());
    s.click_on("Remove this value");
    until(&mut s, "it goes", |s| s.find("price").is_none());
}

#[test]
fn a_scene_asks_before_its_scripts_run() {
    let home = Home::new("trust");
    let file = home.0.join("scene.orrastra");
    let code = r#"app.add_cube()
app.keep_script(name="Hello", code="print('it ran')", on="opened")
"#;
    let mut s = home.stage();
    s.window.desk().run("run_script", [("code", code.into())]);
    s.until(|n| n.scene.objects().len() == 1);
    s.window
        .desk()
        .run("save_scene", [("path", (&*file.to_string_lossy()).into())]);
    s.until(|n| n.saved > 0 && !n.changed());
    s.window.desk().close();
    drop(s);
    // another computer, which never said yes
    let _ = fs::remove_dir_all(home.0.join("local"));
    let mut s = home.stage();
    s.size = [1920.0, 1080.0];
    s.window
        .desk()
        .run("load_scene", [("path", (&*file.to_string_lossy()).into())]);
    until(&mut s, "it asks", |s| s.find("Allow This Time").is_some());
    assert!(!said(&s, "it ran"));
    Camera::new(&s).save(&mut s, "trust");
    s.click_on("Allow This Time");
    until(&mut s, "it runs", |s| said(s, "it ran"));
    assert!(s.find("Allow This Time").is_none());
}

/// Closing says that a script is at work and stops, also when all is saved.
#[test]
fn closing_names_a_script_that_runs() {
    let mut s = Stage::new();
    let code = "import time\nwhile True:\n    time.sleep(0.01)\n";
    s.window.desk().run("run_script", [("code", code.into())]);
    let began = Instant::now();
    while s.window.desk().python().running().is_none() {
        assert!(began.elapsed() < Duration::from_secs(20));
        s.step(vec![]);
    }
    s.window.close();
    s.step(vec![]);
    s.step(vec![]);
    assert!(!s.window.closed());
    s.click_on("Cancel");
    assert!(!s.window.closed());
    s.window.close();
    s.step(vec![]);
    s.step(vec![]);
    s.click_on("Close");
    s.step(vec![]);
    assert!(s.window.closed());
}
