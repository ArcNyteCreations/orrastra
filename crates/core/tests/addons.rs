// SPDX-License-Identifier: GPL-3.0-or-later
//! Add-ons, scripts that run by themselves, and what stays of a script that was being typed. All in folders of their own.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use orrastra_core::{Allow, Desk, Folders, Run, Start, commands};
use orrastra_scene::Value;

/// A place for one test, which goes with it. The list of tools is one for the whole program, so they take turns.
struct Home(PathBuf, #[allow(dead_code)] Option<MutexGuard<'static, ()>>);

static ONE: Mutex<()> = Mutex::new(());

impl Home {
    fn new(name: &str) -> Home {
        let folder = std::env::temp_dir().join(format!("orrastra-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        Home(folder, Some(ONE.lock().unwrap_or_else(PoisonError::into_inner)))
    }

    fn open(&self, start: Start) -> Desk {
        let desk = Desk::open_in(Some(self.folders()), start, || {});
        desk.begin_here(|_| {});
        desk
    }

    fn folders(&self) -> Folders {
        Folders {
            person: self.0.join("person"),
            local: self.0.join("local"),
        }
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn until(desk: &Desk, what: &str, done: impl Fn(&Desk) -> bool) {
    let began = Instant::now();
    while !done(desk) {
        let log: Vec<_> = desk.python().log().0.into_iter().map(|l| l.text).collect();
        let notice = desk.notice().map(|n| n.text);
        assert!(began.elapsed() < Duration::from_secs(20), "{what}: {notice:?} {log:#?}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn logged(desk: &Desk, text: &str) -> bool {
    desk.python().log().0.iter().any(|l| l.text.contains(text))
}

/// Writes an add-on as a zip.
fn pack(path: &Path, about: &str, code: &str) {
    let mut zip = zip::ZipWriter::new(fs::File::create(path).unwrap());
    for (name, text) in [("tiles/addon.json", about), ("tiles/main.py", code)] {
        zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

fn about(version: &str, more: &str) -> String {
    format!(
        r#"{{"id": "tiles", "name": "Tiles", "version": "{version}", "help": "Rows of tiles", {more}
            "settings": {{"many": {{"label": "Many", "integer": true, "min": 1, "max": 50, "default": 3}}}},
            "commands": [{{"id": "row", "name": "Row of Tiles", "help": "Adds a row", "menu": "Add",
                           "keys": ["Ctrl+Z", "Ctrl+Alt+F9"]}},
                         {{"id": "bad", "name": "Bad One", "help": "Fails"}}],
            "panels": [{{"name": "Tiles", "rows": [{{"setting": "many"}}, {{"command": "row"}}]}}]}}"#
    )
}

const CODE: &str = r#"
def row(app):
    first = app.settings["many"]
    for i in range(first):
        cube = app.add_cube()
        app.set_data("place", i, object=cube)
    app.set_data("rows", app.data("rows", 0) + 1)

def bad(app):
    open("/etc/hostname" if __import__("os").name == "posix" else "C:/Windows/win.ini").read()
"#;

fn install(desk: &Desk, path: &Path) {
    desk.run("install_addon", [("path", (&*path.to_string_lossy()).into())]);
    until(desk, "the offer", |d| d.addons().offer().is_some());
    desk.addons().answer(desk, true);
}

/// From the zip to its tools, its settings, its data in a scene, the version before, and out again. Its keys never take one that
/// is in use.
#[test]
fn an_addon_comes_works_and_goes_without_a_trace() {
    let home = Home::new("addon");
    let zip = home.0.join("tiles.zip");
    pack(&zip, &about("1.0", ""), CODE);
    let desk = home.open(Start::default());
    desk.log_performance(None);
    install(&desk, &zip);
    until(&desk, "it is on", |d| d.addons().all().iter().any(|a| a.on));
    let addon = desk.addons().all()[0].clone();
    assert_eq!((&*addon.version, addon.panels[0].rows.len()), ("1.0", 2));
    let row = commands().iter().find(|c| c.id == "tiles_row").unwrap();
    assert!(matches!(row.run, Run::Addon("tiles")) && row.keys == ["Ctrl+Alt+F9"]);
    assert_eq!(desk.preferences().key(row), "Ctrl+Alt+F9");
    assert!(
        addon.taken[0].contains("Ctrl+Z is the key of Undo"),
        "{:?}",
        addon.taken
    );

    desk.run("tiles_row", []);
    until(&desk, "a row", |d| d.now().scene.objects().len() == 3);
    let done = desk.history().done.clone();
    assert_eq!(done.len(), 1, "a tool of an add-on is one step");
    assert_eq!(&*done[0].0, "Row of Tiles");
    desk.addons().set_setting(&desk, "tiles", "many", Value::Int(2));
    until(&desk, "it is free", |d| d.addons().running().is_empty());
    // a script uses it as any other tool, in one step with the rest
    desk.run("run_script", [("code", "app.add_sphere()\napp.tiles_row()".into())]);
    until(&desk, "a row by a script", |d| d.now().scene.objects().len() == 6);
    assert_eq!(desk.history().done.len(), 2);

    // it never said that it reads files
    until(&desk, "it is free", |d| d.python().running().is_none());
    desk.run("tiles_bad", []);
    until(&desk, "it is told off", |d| {
        logged(d, "Tiles never said that it uses files")
    });
    let (before, scene) = (desk.now().scene.objects().len(), home.0.join("kept.orrastra"));
    assert_eq!(before, 6);

    // a newer version, and back
    until(&desk, "it is free", |d| d.addons().running().is_empty());
    pack(&zip, &about("2.0", ""), CODE);
    install(&desk, &zip);
    until(&desk, "the new one", |d| {
        d.addons().all().iter().any(|a| &*a.version == "2.0")
    });
    assert_eq!(desk.addons().all()[0].before.as_deref(), Some("1.0"));
    desk.addons().put_back(&desk, "tiles");
    until(&desk, "the old one", |d| {
        d.addons().all().iter().any(|a| &*a.version == "1.0")
    });
    assert_eq!(
        desk.addons().all()[0].set.get("many"),
        Some(&Value::Int(2)),
        "its settings stay"
    );

    desk.addons().remove(&desk, "tiles");
    until(&desk, "it is gone", |d| d.addons().all().is_empty());
    assert!(commands().iter().all(|c| !c.id.starts_with("tiles")));
    desk.run("tiles_row", []);
    until(&desk, "it is unknown", |d| {
        d.notice()
            .is_some_and(|n| n.text.contains("There is no command tiles_row"))
    });

    // without it, what it left in the scene goes through a file unchanged
    let kept = |desk: &Desk| {
        let scene = desk.now().scene.clone();
        let objects = scene
            .objects()
            .iter()
            .map(|(_, o)| o.all().map("addons").cloned())
            .collect::<Vec<_>>();
        (scene.top("addons").cloned(), objects)
    };
    let was = kept(&desk);
    assert!(was.0.is_some() && was.1.iter().flatten().count() == 5);
    desk.run("save_scene", [("path", (&*scene.to_string_lossy()).into())]);
    until(&desk, "saved", |d| !d.now().changed());
    desk.close();
    let log = desk.performance().text();
    assert!(
        log.contains("add-on tool x") && !log.to_lowercase().contains("tiles"),
        "{log}"
    );
    let desk = home.open(Start::default());
    desk.run("load_scene", [("path", (&*scene.to_string_lossy()).into())]);
    until(&desk, "open", |d| d.now().scene.objects().len() == 6);
    assert!(kept(&desk) == was);
    desk.close();
}

/// Whatever is in the folder, Orrastra starts, and says what is wrong.
#[test]
fn a_broken_addon_or_start_script_never_stops_the_start() {
    let home = Home::new("start");
    let put = |path: &str, text: &str| {
        let path = home.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    put("local/addons/junk/addon.json", "{");
    put("local/addons/later/main.py", "");
    put(
        "local/addons/later/addon.json",
        r#"{"id": "later", "name": "Later", "version": "1", "orrastra": {"from": "999"}}"#,
    );
    put("local/addons/port/main.py", "");
    put(
        "local/addons/port/addon.json",
        r#"{"id": "com1", "name": "Port", "version": "1"}"#,
    );
    put("person/startup/1.py", "1 / 0");
    put("person/startup/2.py", "app.add_cube()");
    let desk = home.open(Start::default());
    assert_eq!(desk.now().scene.objects().len(), 1, "the second script ran");
    let said = desk.notice().unwrap().text;
    assert!(said.contains("1.py, junk, Later, Port."), "{said}");
    assert!(logged(&desk, "It needs Orrastra 999 or newer") && logged(&desk, "ZeroDivisionError"));
    assert!(logged(&desk, "Windows keeps that name"));
    desk.close();

    // a safe start shows the add-ons, and none works until the next one, whatever is changed meanwhile
    put("local/addons/good/main.py", "def go(app): pass");
    put(
        "local/addons/good/addon.json",
        r#"{"id": "good", "name": "Good", "version": "1", "commands": [{"id": "go", "name": "Go", "help": "Goes"}]}"#,
    );
    let desk = home.open(Start {
        safe: true,
        ..Start::default()
    });
    desk.addons().turn(&desk, "good", true);
    until(&desk, "it is noted", |d| d.addons().all().iter().any(|a| a.wanted));
    assert!(desk.addons().all().iter().all(|a| !a.on) && orrastra_core::command("good_go").is_none());
    assert!(desk.now().scene.objects().is_empty());
    desk.close();

    // it ended in the middle of the start: next time without any of it, and then with it again
    put("local/starting", "");
    let desk = home.open(Start::default());
    assert!(desk.now().scene.objects().is_empty() && logged(&desk, "broke off while it started"));
    desk.close();
    let desk = home.open(Start::default());
    assert_eq!(desk.now().scene.objects().len(), 1);
    assert!(orrastra_core::command("good_go").is_some());
    desk.close();

    // closed in the middle of the start: it ends, and is no crash
    put("person/startup/3.py", "import time\ntime.sleep(60)");
    put("person/startup/4.py", "time.sleep(60)");
    let desk = Desk::open_in(Some(home.folders()), Start::default(), || {});
    desk.begin(None);
    until(&desk, "it starts", |d| {
        d.python().running().is_some_and(|r| r.name == "3.py".into())
    });
    let began = Instant::now();
    desk.close();
    assert!(began.elapsed() < Duration::from_secs(2) && !home.0.join("local/starting").exists());
}

/// Opened with a double click: the add-ons are there to hear of it, and the start scripts find the scene.
#[test]
fn a_start_with_a_file_opens_it_before_the_start_scripts() {
    let home = Home::new("file");
    let file = home.0.join("scene.orrastra");
    let desk = home.open(Start::default());
    // its name and the event together look like the name of a tool
    pack(
        &home.0.join("open.zip"),
        r#"{"id": "open", "name": "Ear", "version": "1", "on": ["opened"], "commands":
            [{"id": "script", "name": "Mine", "help": "Has a name that is taken"}],
            "panels": [{"name": "Ear", "rows": [{"command": "script"}, {"text": "Hello"}]}]}"#,
        "def opened(app): print('heard it')\ndef script(app): pass",
    );
    install(&desk, &home.0.join("open.zip"));
    until(&desk, "it is on", |d| d.addons().all().iter().any(|a| a.on));
    let ear = desk.addons().all()[0].clone();
    assert_eq!((ear.commands.len(), ear.panels[0].rows.len()), (0, 1));
    assert!(ear.taken[0].contains("is called open_script too"), "{:?}", ear.taken);
    desk.run("add_cube", []);
    desk.run("save_scene", [("path", (&*file.to_string_lossy()).into())]);
    until(&desk, "saved", |d| d.now().file.is_some());
    desk.close();

    fs::create_dir_all(home.0.join("person/startup")).unwrap();
    fs::write(home.0.join("person/startup/1.py"), "app.add_sphere()").unwrap();
    let desk = Desk::open_in(Some(home.folders()), Start::default(), || {});
    desk.begin(Some(file.clone()));
    until(&desk, "both are there", |d| d.now().scene.objects().len() == 2);
    until(&desk, "the add-on hears it", |d| logged(d, "heard it"));
    assert_eq!(desk.now().file.as_ref(), Some(&file));
    desk.close();
}

/// Two windows: what is allowed in one is not taken back by the other.
#[test]
fn two_at_once_keep_what_the_other_was_allowed() {
    let home = Home::new("two");
    let (one, two) = (home.open(Start::default()), home.open(Start::default()));
    one.addons().set_online(&one, true);
    one.close();
    two.run("script_memory", [("limit", 3.0.into())]);
    until(&two, "it is noted", |d| {
        d.notice().is_some_and(|n| n.text.contains("3 GB"))
    });
    two.close();
    assert!(home.open(Start::default()).addons().online());
}

/// A scene from somebody else must not run anything by being opened, and a word given for one script counts for no other.
#[test]
fn scripts_in_a_scene_wait_for_a_yes() {
    let home = Home::new("trust");
    let scene = home.0.join("scene.orrastra");
    let path = Value::from(&*scene.to_string_lossy());
    let write = |code: &str| {
        let desk = Desk::open(|| {});
        let keep = [("name", "Hello".into()), ("code", code.into()), ("on", "opened".into())];
        desk.run("keep_script", keep);
        desk.run("save_scene", [("path", path.clone())]);
        until(&desk, "saved", |d| d.now().file.is_some());
        desk.close();
    };
    write("print('hello from the scene')\napp.save()");
    let open = |start| {
        let desk = home.open(start);
        desk.run("load_scene", [("path", path.clone())]);
        until(&desk, "open", |d| d.now().file.is_some());
        desk
    };
    let desk = open(Start::default());
    until(&desk, "it asks", |d| d.waiting().len() == 1);
    assert!(!logged(&desk, "hello"));
    desk.allow(Allow::Always);
    until(&desk, "it runs", |d| logged(d, "hello from the scene"));
    until(&desk, "it can't save", |d| logged(d, "can't open or save scenes"));
    desk.close();
    let desk = open(Start::default());
    until(&desk, "it runs without asking", |d| logged(d, "hello from the scene"));
    desk.close();
    write("print('something else')");
    let desk = open(Start::default());
    until(&desk, "it asks again", |d| d.waiting().len() == 1);
    desk.allow(Allow::No);
    assert!(desk.waiting().is_empty() && !logged(&desk, "something else"));
    desk.close();
    let desk = open(Start {
        safe: true,
        ..Start::default()
    });
    assert!(desk.waiting().is_empty() && !logged(&desk, "something else"));
    desk.close();
}

/// Orrastra goes without a word, in the middle of typing.
#[test]
fn a_script_being_typed_survives_a_crash() {
    let home = Home::new("typing");
    let desk = home.open(Start::default());
    desk.scripts().add("", "print(");
    let page = desk.scripts().active().unwrap();
    desk.scripts().write(page.id, "print('half a scr".into());
    desk.scripts().add("Other", "2");
    // a second Orrastra beside it has pages of its own
    let beside = home.open(Start::default());
    assert!(beside.scripts().pages().is_empty());
    beside.scripts().add("Beside", "3");
    std::thread::sleep(Duration::from_millis(1200)); // no closing: what is on disk by now has to do
    let crashed = home.0.join("crashed");
    // both still run, and a file they write anew has another name until it is whole: once more when one goes meanwhile
    let began = Instant::now();
    while let Err(e) = copy(&home.0.join("person"), &crashed.join("person")) {
        assert!(began.elapsed() < Duration::from_secs(20), "{e}");
        fs::remove_dir_all(&crashed).unwrap();
    }
    let after = Home(crashed, None);
    let desk_after = after.open(Start::default());
    let pages = desk_after.scripts().pages();
    let texts: Vec<_> = pages.iter().map(|p| (&*p.name, &*p.text, p.unsaved)).collect();
    let all = [
        ("Script 1", "print('half a scr", true),
        ("Other", "2", true),
        ("Beside", "3", true),
    ];
    assert_eq!(texts, all);
    // closed by mistake
    desk_after.scripts().close(pages[0].id);
    desk_after.run("open_closed_script", []);
    until(&desk_after, "it is back", |d| d.scripts().pages().len() == 3);
    for desk in [desk, beside, desk_after] {
        desk.close();
    }
}

fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for file in fs::read_dir(from)?.flatten() {
        let to = to.join(file.file_name());
        match file.path().is_dir() {
            true => copy(&file.path(), &to)?,
            false => drop(fs::copy(file.path(), to)?),
        }
    }
    Ok(())
}

/// Another editor saved the same file. Nobody's text is lost.
#[test]
fn a_file_changed_elsewhere_is_noticed() {
    let home = Home::new("elsewhere");
    let desk = home.open(Start::default());
    let file = home.0.join("tool.py");
    fs::write(&file, "\u{feff}one\r\n").unwrap();
    desk.run("open_script", [("path", (&*file.to_string_lossy()).into())]);
    until(&desk, "open", |d| {
        d.scripts().active().is_some_and(|p| &*p.text == "one\n" && !p.unsaved)
    });
    let id = desk.scripts().active().unwrap().id;
    // the file keeps the line ends and the mark it has
    desk.scripts().write(id, "one\nmore\n".into());
    desk.run("save_script", []);
    until(&desk, "it is saved", |d| !d.scripts().active().unwrap().unsaved);
    assert_eq!(fs::read_to_string(&file).unwrap(), "\u{feff}one\r\nmore\r\n");
    fs::write(&file, "two").unwrap();
    desk.scripts().look(&desk);
    until(&desk, "it follows", |d| &*d.scripts().active().unwrap().text == "two");
    desk.scripts().write(id, "mine".into());
    fs::write(&file, "theirs").unwrap();
    desk.run("save_script", []);
    until(&desk, "it sees that", |d| d.scripts().active().unwrap().other);
    assert_eq!(fs::read_to_string(&file).unwrap(), "theirs");
    desk.scripts().save(&desk, id, None, true).unwrap();
    until(&desk, "it is saved", |d| !d.scripts().active().unwrap().unsaved);
    assert_eq!(fs::read_to_string(&file).unwrap(), "mine");
    desk.close();
}

#[test]
fn the_addon_in_the_docs_works() {
    let home = Home::new("docs");
    let text = include_str!("../../../docs/ADDONS.md");
    let part = |of: &str| {
        let from = text.split_once(&format!("```{of}\n")).unwrap().1;
        from.split_once("```").unwrap().0
    };
    let folder = home.0.join("tiles");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("addon.json"), part("json")).unwrap();
    fs::write(folder.join("main.py"), part("python")).unwrap();
    let desk = home.open(Start::default());
    install(&desk, &folder);
    until(&desk, "it is on", |d| d.addons().all().iter().any(|a| a.on));
    desk.run("run_script", [("code", "app.tiles_row(gap=0.2)".into())]);
    until(&desk, "a row", |d| d.now().scene.objects().len() == 3);
    desk.close();
}

/// Otherwise the next start calls the page not saved, and its next Save finds a file "changed by another program".
#[test]
fn a_script_saved_right_before_closing_is_saved_at_the_next_start() {
    let home = Home::new("saved");
    let desk = home.open(Start::default());
    let file = home.0.join("tool.py");
    fs::write(&file, "one\n").unwrap();
    desk.run("open_script", [("path", (&*file.to_string_lossy()).into())]);
    until(&desk, "the script", |d| {
        d.scripts().active().is_some_and(|p| &*p.text == "one\n")
    });
    let page = desk.scripts().active().unwrap();
    desk.scripts().write(page.id, "two\n".into());
    desk.run("save_script", []);
    desk.close();
    assert_eq!(fs::read_to_string(&file).unwrap(), "two\n");

    let again = home.open(Start::default()); // while the closed one is still there
    let page = again.scripts().active().unwrap();
    assert_eq!((&*page.text, page.unsaved), ("two\n", false));
    again.close();
}
