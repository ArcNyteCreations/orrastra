// SPDX-License-Identifier: GPL-3.0-or-later
//! What the window does with files, by hand.

mod stage;

use std::path::PathBuf;

use orrastra_core::{Folders, Home, Panel};
use orrastra_scene::{How, Scene, Value};
use orrastra_window::File;

use stage::{Camera, Stage};

/// An empty folder that goes when the test ends.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let folder = std::env::temp_dir().join(format!("orrastra-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        Folder(folder)
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn at_home(folder: &Folder) -> Stage {
    let s = Stage::new();
    s.window.desk().live_in(Home::new(Folders {
        person: folder.file("person"),
        local: folder.file("local"),
    }));
    s
}

/// Saves a picture to look at when somebody wants to.
fn look(s: &mut Stage, name: &str) {
    if std::env::var_os("ORRASTRA_PICTURES").is_some() {
        Camera::new(s).save(s, &format!("files-{name}"));
    }
}

/// A pile of nodes that name files, as an old scene would.
fn with_files(files: &[PathBuf]) -> Scene {
    let node = |(i, file): (usize, &PathBuf)| {
        let path = Value::from(&*file.to_string_lossy()).write_short();
        format!(r#""picture{i}": {{"type": "image_file", "params": {{"path": {path}}}}}"#)
    };
    let nodes: Vec<String> = files.iter().enumerate().map(node).collect();
    let text = format!(r#"{{"graph": {{"nodes": {{{}}}, "links": []}}}}"#, nodes.join(","));
    Scene::read(&text).unwrap()
}

#[test]
fn a_scene_is_found_again_by_hand_and_as_it_was() {
    let folder = Folder::new("recent");
    let mut s = at_home(&folder);
    let shot = folder.file("shot.orrastra");
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    s.key("Ctrl+S");
    let file = s.window.wants_file().unwrap();
    s.window.chosen(file, Some(&shot));
    s.until(|n| !n.changed());

    // How it is looked at goes along, and is no change.
    s.window.look().view_mut().camera.distance = 42.0;
    s.window.look().panel = Some(Panel::Nodes);
    s.step(vec![]);
    s.window.desk().run("add_cone", []);
    s.until(|n| n.scene.objects().len() == 2);
    s.key("Ctrl+S");
    s.until(|n| !n.changed());
    let node = s.now().scene.nodes().iter().next().unwrap().0.clone();
    s.window.desk().run("new_scene", []);
    s.until(|n| n.scene.objects().is_empty());
    assert_ne!(s.window.look().view_mut().camera.distance, 42.0);
    s.window.look().panel = None;

    s.key("Ctrl+Shift+O");
    s.until(|_| true);
    look(&mut s, "recent");
    s.click_on("shot.orrastra");
    s.until(|n| n.scene.objects().len() == 2);
    assert!(s.now().scene.nodes().get(&node).is_some());
    assert_eq!(s.window.look().view_mut().camera.distance, 42.0);
    assert_eq!(s.window.look().panel, Some(Panel::Nodes));

    // The version from before the last save, without touching the file.
    s.window.look().boxed = Some("older");
    s.until(|_| true);
    look(&mut s, "older");
    s.click_on("shot.orrastra1");
    s.until(|n| n.scene.objects().len() == 1);
    assert_eq!(s.now().file, None);
    s.key("Ctrl+S");
    assert_eq!(s.window.wants_file(), Some(File::Save));

    // A view nobody could get out of is not taken.
    let text = std::fs::read_to_string(&shot).unwrap();
    assert!(text.contains("\"distance\": 42.0"));
    let text = text.replace("\"distance\": 42.0", "\"distance\": 1e300");
    std::fs::write(&shot, text).unwrap();
    s.window.chosen(File::Open, Some(&shot));
    s.until(|n| n.scene.objects().len() == 2);
    assert!(s.window.look().view_mut().camera.distance < 100.0);
    // The same when nothing is said, as in old scenes: all of it is shown, once it is there.
    let mut far = s.now().scene.clone();
    far.set_top("window", Value::Null);
    let id = far.objects().iter().next().unwrap().0.clone();
    let mut object = far.objects().get(&id).unwrap().as_ref().clone();
    object.set("location", Value::List([500.0, 0.0, 0.0].map(Value::from).into()));
    far.set_object(&id, object);
    orrastra_scene::save(&far, &folder.file("far.orrastra"), How::default()).unwrap();
    s.window.chosen(File::Open, Some(&folder.file("far.orrastra")));
    s.until(|n| n.file.as_ref().is_some_and(|f| f.ends_with("far.orrastra")));
    s.step(vec![]);
    assert!(
        s.window.look().view_mut().camera.distance > 400.0,
        "{:?}",
        s.window.look().view_mut().camera
    );
    s.window.chosen(File::Open, Some(&shot));
    s.until(|n| n.file.as_ref() == Some(&shot));

    // One that is broken says so, and offers what is left.
    std::fs::write(&shot, "").unwrap();
    s.window.chosen(File::Dropped, Some(&shot));
    s.step(vec![]);
    s.step(vec![]);
    s.click_on("Open");
    s.until(|_| true);
    look(&mut s, "broken");
    assert_eq!(s.now().scene.objects().len(), 2, "what was open is still there");
    s.click_on("shot.orrastra1");
    s.until(|n| n.scene.objects().len() == 1);
}

#[test]
fn missing_files_are_found_by_hand() {
    let folder = Folder::new("missing");
    let mut s = at_home(&folder);
    let names = ["oak.png", "pine.png", "rust.png"];
    let old = names.map(|n| folder.file("old").join(n));
    std::fs::create_dir_all(folder.file("old")).unwrap();
    old.iter()
        .for_each(|f| std::fs::write(f, f.to_string_lossy().as_bytes()).unwrap());
    let shot = folder.file("shot.orrastra");
    orrastra_scene::save(&with_files(&old), &shot, How::default()).unwrap();
    std::fs::rename(folder.file("old"), folder.file("new")).unwrap();

    s.window.chosen(File::Open, Some(&shot));
    s.until(|n| n.scene.nodes().len() == 3);
    look(&mut s, "bar");
    s.click_on("Show");
    s.until(|_| true);
    look(&mut s, "missing");
    s.click_on("oak.png, missing");
    s.until(|n| n.nodes.len() == 1);
    s.click_on("Choose...");
    let file = s.window.wants_file().unwrap();
    assert_eq!(file, File::Other);
    s.window.chosen(file, Some(&folder.file("new").join("oak.png")));
    s.until(|_| true);
    look(&mut s, "others");
    s.click_on("Use All");
    s.until(|n| n.changed());
    let all = s.now().scene.outside();
    assert_eq!(all.len(), 3);
    assert!(all.keys().all(|p| std::path::Path::new(&**p).is_file()), "{all:?}");
    s.until(|_| true);
    assert!(s.find("3 files are missing").is_none());
    s.window.desk().run("undo", []);
    s.until(|n| !n.changed());
    assert!(s.now().scene.outside().keys().all(|p| !p.contains("new")), "one step");
}

#[test]
fn a_part_of_another_scene_is_brought_in_and_what_is_unused_goes() {
    let folder = Folder::new("bring");
    let mut s = at_home(&folder);
    for add in ["add_cube", "add_cube", "add_torus"] {
        s.window.desk().run(add, []);
    }
    s.until(|n| n.scene.objects().len() == 3);
    let shot = folder.file("things.orrastra");
    s.window
        .desk()
        .run("save_scene", [("path", (&*shot.to_string_lossy()).into())]);
    s.until(|n| !n.changed());
    s.window.desk().run("new_scene", []);
    s.until(|n| n.scene.objects().is_empty());

    s.window.chosen(File::Bring, Some(&shot));
    s.until(|_| true);
    look(&mut s, "bring");
    s.click_on("Cube.001");
    s.click_on("Bring In 1");
    s.until(|n| n.scene.objects().len() == 1);
    let (id, _) = s
        .now()
        .scene
        .objects()
        .iter()
        .next()
        .map(|(i, o)| (i.clone(), o.clone()))
        .unwrap();
    assert_eq!(&**s.now().scene.label(&id), "Cube.001");
    assert_eq!(&*s.now().picked, [id]);

    // Copied and pasted, as the program does with the clipboard.
    s.go([700.0, 400.0]);
    s.key("Ctrl+C");
    s.until(|_| true);
    let copied = s.window.desk().take_copied().unwrap();
    s.key("Ctrl+V");
    assert!(s.window.wants_objects());
    s.window.paste(&copied.piece);
    s.until(|n| n.scene.objects().len() == 2);

    // Two nodes that nothing is made of: one is kept, the other goes, and undo brings it back.
    for kind in ["field_box", "field_sphere"] {
        s.window.desk().run("add_node", [("type", kind.into())]);
    }
    s.until(|n| n.scene.nodes().len() == 4);
    s.window.look().boxed = Some("unused");
    s.until(|_| true);
    look(&mut s, "unused");
    s.click_on("Keep");
    s.until(|_| true);
    s.click_on("Remove 1");
    s.until(|n| n.scene.nodes().len() == 3);
    s.key("Escape");
    s.key("Ctrl+Z");
    s.until(|n| n.scene.nodes().len() == 4);
}

#[test]
fn a_menu_longer_than_the_window_leaves_the_others_free() {
    let mut s = Stage::new();
    s.size = [704.0, 500.0];
    s.until(|_| true);
    s.click_on("File");
    s.step(vec![]);
    let bar = s.find("Edit").unwrap().1;
    let (_, first) = s.find("New").unwrap();
    assert!(first.y > bar.bottom(), "{first:?}");
    s.go(bar.middle());
    s.step(vec![]);
    assert!(s.find("Paste").is_some(), "the next menu is open");
}
