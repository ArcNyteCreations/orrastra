// SPDX-License-Identifier: GPL-3.0-or-later
//! What a person sees of work that was not saved.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use orrastra_core::{Desk, Folders, Start};
use orrastra_ui::accesskit::Action;

use crate::stage::{Camera, Stage};

fn start(home: &Path) -> Stage {
    let folders = Folders {
        person: home.join("person"),
        local: home.join("local"),
    };
    let mut stage = Stage::of(Desk::open_in(Some(folders), Start::default(), || {}));
    stage.window.offer_sessions();
    stage
}

/// Makes pictures until something of this name is on screen.
fn see(s: &mut Stage, label: &str) {
    let began = Instant::now();
    while s.find(label).is_none() {
        assert!(began.elapsed() < Duration::from_secs(30), "there is no {label}");
        s.step(vec![]);
        std::thread::sleep(Duration::from_millis(2));
    }
    s.step(vec![]);
}

fn crash(s: Stage) {
    s.window.desk().break_off().unwrap();
}

#[test]
fn what_a_crash_left_is_offered_and_opened() {
    let home = tempfile::tempdir().unwrap();
    let mut first = start(home.path());
    first.window.desk().run("add_cube", []);
    first.until(|s| s.scene.objects().len() == 1);
    first.window.look().view_mut().camera.distance = 3.0;
    first.window.look().time = Some(12.0);
    // the small picture comes when the scene was on screen for a moment
    let mut camera = Camera::new(&first);
    let began = Instant::now();
    let picture = loop {
        camera.take(&mut first);
        let folder = first.window.desk().session();
        if let Some(there) = folder.map(|f| f.join("picture.png")).filter(|p| p.exists()) {
            break there;
        }
        assert!(began.elapsed() < Duration::from_secs(30), "no small picture was kept");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(fs::metadata(picture).unwrap().len() > 1000);
    crash(first);
    let mut second = start(home.path());
    see(&mut second, "Later");
    second.key("Escape");
    for tool in ["add_sphere", "add_cone"] {
        second.window.desk().run(tool, []);
    }
    second.until(|s| s.scene.objects().len() == 2);
    crash(second);

    // both are offered, and one is put away
    let mut s = start(home.path());
    see(&mut s, "Orrastra ended before these were saved");
    Camera::new(&s).save(&mut s, "recover");
    let rows = |s: &Stage| {
        let all = s.tree.as_ref().unwrap().nodes.iter();
        all.filter(|n| n.1.label().is_some_and(|l| l.starts_with("untitled, ")))
            .count()
    };
    assert_eq!(rows(&s), 2);
    s.click_on("Put Away"); // the newest
    see(&mut s, "Orrastra ended before this was saved");
    assert_eq!(rows(&s), 1);
    // on Windows a screen reader can't press a button that says it is on
    let (open, _) = s.find("Open").unwrap();
    assert!(open.supports_action(Action::Click) && open.toggled().is_none());
    s.click_on("Open");
    s.until(|s| s.scene.objects().len() == 1);
    assert_eq!(s.window.look().view().camera.distance, 3.0);
    assert_eq!(s.window.look().time, Some(12.0));
    assert!(s.now().changed());
    assert_eq!(s.window.title(0), "*untitled - Orrastra");

    // what was put away is in the list, and is deleted with a second click
    s.click_on("File");
    s.click_on("Recover...");
    see(&mut s, "Delete");
    s.click_on("Delete");
    assert_eq!(rows(&s), 1);
    s.click_on("Really?");
    see(&mut s, "Recover");
    let began = Instant::now();
    while fs::read_dir(home.path().join("local/sessions")).unwrap().count() > 1 {
        assert!(began.elapsed() < Duration::from_secs(30), "it is still there");
        s.step(vec![]);
    }
    s.click_on("Close");
    assert!(!s.window.ui.something_open());
    s.window.desk().close();

    // nothing crashed: nothing is asked
    let mut s = start(home.path());
    s.until(|_| true);
    assert!(!s.window.ui.something_open());
}

#[test]
fn a_file_changed_by_someone_else_is_asked_about() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("shot.orrastra");
    let mut s = start(home.path());
    s.window.desk().run("add_cube", []);
    s.window
        .desk()
        .run("save_scene", [("path", path.to_str().unwrap().into())]);
    s.until(|s| s.file.is_some() && !s.changed());
    fs::write(&path, "{}").unwrap();
    s.window.desk().run("add_cone", []);
    s.until(|s| s.changed());
    let ask = "shot.orrastra was changed by someone else";
    // on the way out, too
    s.window.close();
    see(&mut s, "Don't Save");
    s.click_on("Save");
    see(&mut s, ask);
    Camera::new(&s).save(&mut s, "conflict");
    s.click_on("Cancel");
    s.until(|_| true);
    assert!(!s.window.closed() && !s.window.ui.something_open());
    assert_eq!(fs::read_to_string(&path).unwrap(), "{}");
    s.window.close();
    see(&mut s, "Don't Save");
    s.click_on("Save");
    see(&mut s, ask);
    s.click_on("Save Over");
    let began = Instant::now();
    while !s.window.closed() {
        assert!(began.elapsed() < Duration::from_secs(30), "it never closed");
        s.step(vec![]);
    }
    assert_eq!(
        fs::read_to_string(home.path().join("shot (theirs).orrastra")).unwrap(),
        "{}"
    );
    assert_eq!(orrastra_scene::open(&path, |_| Ok(())).unwrap().objects().len(), 2);
}

#[test]
fn a_scene_is_held_and_fetched_from_the_list_of_steps() {
    let mut s = Stage::new();
    s.window.desk().run("add_cube", []);
    s.window.desk().run("hold", [("mark", "good one".into())]);
    s.window.desk().run("add_cone", []);
    s.until(|s| s.scene.objects().len() == 2);
    s.click_on("Edit");
    s.click_on("Undo History...");
    see(&mut s, "good one");
    Camera::new(&s).save(&mut s, "held");
    s.click_on("good one");
    s.until(|s| s.scene.objects().len() == 1);
    assert_eq!(s.now().undo.as_deref(), Some("Fetch good one"));
}

#[test]
fn it_says_when_nothing_can_be_written() {
    let home = tempfile::tempdir().unwrap();
    fs::write(home.path().join("local"), "in the way").unwrap();
    let mut s = start(home.path());
    s.window.desk().run("add_cube", []);
    s.until(|s| s.scene.objects().len() == 1);
    let said = |s: &Stage| {
        let mut all = s.tree.as_ref().unwrap().nodes.iter().filter_map(|n| n.1.label());
        all.any(|l| l.starts_with("A crash would lose your last changes"))
    };
    let began = Instant::now();
    for there in [true, false] {
        while said(&s) != there {
            assert!(began.elapsed() < Duration::from_secs(30), "it does not say {there}");
            s.step(vec![]);
            std::thread::sleep(Duration::from_millis(2));
        }
        if there {
            fs::remove_file(home.path().join("local")).unwrap();
        }
    }
}
