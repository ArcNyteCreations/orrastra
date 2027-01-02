// SPDX-License-Identifier: GPL-3.0-or-later
//! What a person chose, from one start to the next.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use orrastra_core::{
    Desk, Folders, Kept, PreferenceChange, Preferences, Start, command, commands, import, preferences,
};
use orrastra_scene::Value;

struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Home {
        let home = std::env::temp_dir().join(format!("orrastra-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&home);
        Home(home)
    }

    fn file(&self) -> PathBuf {
        self.0.join("person/preferences.json")
    }

    fn put(&self, text: impl AsRef<[u8]>) {
        fs::create_dir_all(self.0.join("person")).unwrap();
        fs::write(self.file(), text).unwrap();
    }

    fn start(&self) -> Desk {
        let folders = Folders {
            person: self.0.join("person"),
            local: self.0.join("local"),
        };
        Desk::open_in(Some(folders), Start::default(), || {})
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn told(desk: &Desk) -> String {
    let all: Vec<String> = desk.messages().iter().map(|m| m.text.to_string()).collect();
    all.join("\n")
}

/// Gives this command this key, whoever has it.
fn bind(desk: &Desk, id: &str, key: &str) {
    let (now, command) = (desk.preferences(), command(id).unwrap());
    match now.bind(command, 0, key).unwrap() {
        Ok(change) => desk.prefer([change]),
        Err(_) => desk.prefer(now.swap(command, 0, key)),
    }
}

fn key<'a>(chosen: &'a Preferences, id: &str) -> &'a str {
    chosen.key(command(id).unwrap())
}

#[test]
fn what_was_chosen_is_there_after_the_next_start() {
    let home = Home::new("kept");
    let desk = home.start();
    desk.prefer([Preferences::set("undo_steps", 50.into())]);
    desk.prefer([PreferenceChange::Set(
        Kept::Favorites,
        "add_cube".into(),
        Some(true.into()),
    )]);
    bind(&desk, "add_cube", "Ctrl+Shift+K");
    desk.close();
    let desk = home.start();
    let chosen = desk.preferences();
    assert_eq!(chosen.number("undo_steps"), 50.0);
    assert_eq!(chosen.favorites()[0].id, "add_cube");
    assert_eq!(key(&chosen, "add_cube"), "Ctrl+Shift+K");
    // back to the usual, and the file no longer mentions it
    desk.prefer([Preferences::set("undo_steps", 1000.into())]);
    desk.prefer(chosen.reset(Kept::Keys, None));
    desk.close();
    let text = fs::read_to_string(home.file()).unwrap();
    assert!(!text.contains("undo_steps") && !text.contains("keys"), "{text}");
}

#[test]
fn two_running_copies_keep_each_others_changes() {
    let home = Home::new("two");
    let (one, two) = (home.start(), home.start());
    one.prefer([Preferences::set("tooltips", false.into())]);
    one.close();
    two.prefer([Preferences::set("undo_steps", 77.into())]);
    two.close();
    let chosen = home.start().preferences();
    assert!(!chosen.is("tooltips") && chosen.number("undo_steps") == 77.0);
}

#[test]
fn damaged_preferences_never_stop_the_start_and_are_kept() {
    for (i, text) in [&b"{ \"settings\": "[..], b"\xff\xfe\0", b"[1, 2]", b"", b"{\"a\": 1}"]
        .iter()
        .enumerate()
    {
        let home = Home::new(&format!("damaged-{i}"));
        home.put(text);
        let desk = home.start();
        assert!(told(&desk).contains("were damaged"), "{}", told(&desk));
        assert_eq!(desk.preferences().number("undo_steps"), 1000.0);
        desk.prefer([Preferences::set("undo_steps", 20.into())]);
        desk.close();
        assert_eq!(
            fs::read(home.file().with_file_name("preferences-damaged.json")).unwrap(),
            *text
        );
        assert_eq!(home.start().preferences().number("undo_steps"), 20.0);
    }
}

#[test]
fn what_a_newer_orrastra_wrote_is_kept_and_what_does_not_fit_falls_back() {
    let home = Home::new("newer");
    home.put(
        r#"{"format": 9, "settings": {"undo_steps": "many", "tooltips": false, "smell": 3}, "keys": {"add_smell": ["U"],
            "add_cube": ["Ctrl+Shift+K", "Escape"], "add_cone": ["Ctrl+Shift+K"],
            "hide": [1, null, {}], "delete": "A"}, "rooms": [1]}"#,
    );
    let desk = home.start();
    let chosen = desk.preferences();
    assert!(!chosen.is("tooltips") && chosen.number("undo_steps") == 1000.0);
    assert_eq!(
        (key(&chosen, "add_cube"), key(&chosen, "add_cone")),
        ("Ctrl+Shift+K", "")
    );
    assert_eq!((key(&chosen, "hide"), key(&chosen, "delete")), ("H", "X"));
    let said = told(&desk);
    for part in [
        "Undo Steps",
        "both Cube and Cone",
        "Escape",
        "keys of Hide",
        "keys of Delete",
    ] {
        assert!(said.contains(part), "{part}: {said}");
    }
    desk.prefer([Preferences::set("mouse_hints", false.into())]);
    desk.close();
    let text = fs::read_to_string(home.file()).unwrap();
    for part in [
        "\"format\": 9",
        "\"smell\": 3",
        "\"many\"",
        "add_smell",
        "rooms",
        "mouse_hints",
    ] {
        assert!(text.contains(part), "{part}: {text}");
    }
}

fn with(now: &Preferences, key: &str) -> Vec<&'static str> {
    now.with_key(key).map(|c| c.id).collect()
}

#[test]
fn one_key_never_means_two_things_in_one_place() {
    let desk = Desk::open(|| {});
    let (cube, hide) = (command("add_cube").unwrap(), command("frame_all").unwrap());
    let now = desk.preferences();
    let Err(others) = now.bind(cube, 0, "Home").unwrap() else {
        panic!("it was given twice");
    };
    assert_eq!(others.iter().map(|c| c.id).collect::<Vec<_>>(), [hide.id]);
    desk.prefer(now.swap(cube, 0, "Home"));
    let now = desk.preferences();
    assert_eq!((now.key(cube), now.key(hide)), ("Home", ""));
    // the render window has keys of its own
    assert_eq!(with(&now, "Home"), ["add_cube", "picture_fit"]);
    // a key of one's own also stays when only that is written down, as after an update that brings a new one
    let taken = Preferences::default().bind(cube, 0, "Ctrl+Shift+F12").unwrap();
    desk.prefer([
        PreferenceChange::All(Default::default()),
        taken.unwrap_or_else(|c| panic!("{} has it", c[0].id)),
    ]);
    assert_eq!(desk.preferences().key(hide), "Home");
    for wrong in ["Escape", "Tab", "Return", "Shift+Shift", "Ctrl+", "Hyper+X"] {
        assert!(desk.preferences().bind(cube, 0, wrong).is_err(), "{wrong}");
    }
    // and every key that comes with Orrastra could have been given by hand
    for c in commands() {
        for (i, key) in c.keys.iter().enumerate() {
            let did = Preferences::default().bind(c, i, key);
            assert!(matches!(did, Ok(Ok(_))), "{key} of {}", c.id);
        }
    }
}

#[test]
fn a_key_of_two_places_is_taken_from_both() {
    let desk = Desk::open(|| {});
    // the node editor's Delete is one the person changed, and still has X
    let nodes = command("delete_nodes").unwrap();
    desk.prefer([desk.preferences().bind(nodes, 2, "F7").unwrap().ok().unwrap()]);
    let anywhere = command("preferences").unwrap();
    let now = desk.preferences();
    let had = now.key(anywhere).to_owned();
    let owners = now.bind(anywhere, 0, "X").unwrap().unwrap_err();
    assert_eq!(owners.len(), 2);
    desk.prefer(now.swap(anywhere, 0, "X"));
    let now = desk.preferences();
    assert_eq!(with(&now, "X"), ["swap_slots", "preferences"]);
    for c in owners {
        assert_eq!(now.key(c), had, "both can have what it gave up");
    }
    // back into one place only: the other keeps the key that works everywhere there
    desk.prefer(now.swap(command("delete").unwrap(), 0, "X"));
    let now = desk.preferences();
    assert_eq!((key(&now, "delete"), now.key(anywhere)), ("X", ""));
    assert_eq!(key(&now, "delete_nodes"), had);
}

#[test]
fn preferences_go_to_another_pc_as_one_file() {
    let (home, other) = (Home::new("from"), Home::new("to"));
    let desk = home.start();
    desk.prefer([
        Preferences::set("undo_steps", 33.into()),
        Preferences::set("servers", "theirs".into()),
    ]);
    bind(&desk, "add_cube", "Ctrl+Shift+K");
    let file = home.0.join("mine.json");
    fs::create_dir_all(&home.0).unwrap();
    fs::write(&file, desk.preferences().write()).unwrap();
    let there = other.start();
    there.prefer([
        Preferences::set("undo_steps", 44.into()),
        Preferences::set("servers", "mine".into()),
    ]);
    there.close();
    let there = other.start();
    let (all, wrong) = import(&file, &there.preferences()).unwrap();
    assert!(wrong.is_empty());
    there.prefer([all]);
    there.close();
    let there = other.start();
    assert_eq!(there.preferences().number("undo_steps"), 33.0);
    assert_eq!(
        &*there.preferences().text("servers"),
        "mine",
        "nobody else says which to trust"
    );
    assert_eq!(key(&there.preferences(), "add_cube"), "Ctrl+Shift+K");
    let before = fs::read_to_string(other.file().with_file_name("preferences-before.json")).unwrap();
    assert!(before.contains("44"), "what it replaced is kept: {before}");
    fs::write(&file, "{\"nodes\": []}").unwrap();
    let own = there.preferences();
    assert!(import(&file, &own).is_err() && import(Path::new("/nowhere.json"), &own).is_err());
    // for this once without them, and nothing is written over
    there.use_factory();
    there.prefer([Preferences::set("undo_steps", 11.into())]);
    there.close();
    assert_eq!(other.start().preferences().number("undo_steps"), 33.0);
}

#[test]
fn undo_keeps_as_many_steps_as_was_chosen() {
    let desk = Desk::open(|| {});
    desk.prefer([Preferences::set("undo_steps", 10.into())]);
    (0..15).for_each(|_| desk.run("add_cube", []));
    let began = Instant::now();
    while desk.behind() || desk.now().scene.objects().len() < 15 {
        assert!(began.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(desk.history().done.len(), 10);
    assert!(desk.history().dropped);
}

#[test]
fn every_preference_takes_what_it_begins_with() {
    for p in preferences() {
        assert_eq!(p.setting.refuses(&p.setting.default), None);
        assert!(
            !p.setting.help.is_empty() && preferences().iter().filter(|q| q.setting.id == p.setting.id).count() == 1
        );
        assert_eq!(Preferences::default().get(&p.setting.id), p.setting.default);
        let _: Value = p.setting.default.clone();
    }
}
