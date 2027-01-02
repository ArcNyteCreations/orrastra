// SPDX-License-Identifier: GPL-3.0-or-later
//! What the window does with files, by hand.

mod stage;

use std::path::PathBuf;

use orrastra_core::{Desk, Folders, Start};
use orrastra_scene::{How, Scene, Value};
use orrastra_ui::Event;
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
    let folders = Folders {
        person: folder.file("person"),
        local: folder.file("local"),
    };
    Stage::of(Desk::open_in(Some(folders), Start::default(), || {}))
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

/// Old scenes call an object as its node. Broken ones have a last frame that no film reaches: that took all the memory.
#[test]
fn odd_scenes_open_and_show() {
    let folder = Folder::new("odd");
    let file = folder.file("odd.orrastra");
    let text = r#"{"settings": {"frame_end": 1e308},
        "graph": {"nodes": {"post": {"type": "field_box"}}, "objects": {"post": {"node": "post"}}}}"#;
    std::fs::write(&file, text).unwrap();
    let mut s = Stage::new();
    s.size = [1900.0, 1400.0]; // so all of its settings show
    s.window
        .desk()
        .run("load_scene", [("path", file.to_string_lossy().as_ref().into())]);
    s.until(|n| n.scene.objects().len() == 1);
    s.window.desk().run("select_all", []);
    s.until(|n| n.picked.len() == 1);
    let tree = s.tree.as_ref().unwrap();
    let named = |label| tree.nodes.iter().filter(|(_, n)| n.label() == Some(label)).count();
    assert_eq!(named("Last Frame of the Scene"), 1);
    assert_eq!(named("Key Rotation"), 2, "the object's and its node's are two");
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
    s.window.look().time = Some(12.0);
    s.step(vec![]);
    s.window.desk().run("add_cone", []);
    s.until(|n| n.scene.objects().len() == 2);
    s.key("Ctrl+S");
    s.until(|n| !n.changed());
    let node = s.now().scene.nodes().iter().next().unwrap().0.clone();
    s.window.desk().run("new_scene", []);
    s.until(|n| n.scene.objects().is_empty());
    assert_ne!(s.window.look().view_mut().camera.distance, 42.0);
    assert_eq!(s.window.look().time, None);

    s.key("Ctrl+Shift+O");
    s.until(|_| true);
    look(&mut s, "recent");
    s.click_on("shot.orrastra");
    s.until(|n| n.scene.objects().len() == 2);
    assert!(s.now().scene.nodes().get(&node).is_some());
    assert_eq!(s.window.look().view_mut().camera.distance, 42.0);
    assert_eq!(s.window.look().time, Some(12.0));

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
    s.window.dropped(&shot);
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

/// Someone sends a scene, and gets it back packed: nothing goes along that the person didn't see.
#[test]
fn a_packed_scene_takes_along_what_the_person_ticks() {
    let folder = Folder::new("along");
    let mut s = at_home(&folder);
    let files = ["oak.png", "passwords.txt"].map(|n| folder.file(n));
    files.iter().for_each(|f| std::fs::write(f, "what is in it").unwrap());
    let full = |i: usize| Value::from(&*files[i].to_string_lossy()).write_short();
    let text = format!(
        r#"{{"graph": {{"nodes": {{
            "a": {{"type": "tex_image", "params": {{"image": {}}}}},
            "b": {{"type": "made_up", "params": {{"about": {}}}}}}}, "links": []}}}}"#,
        full(0),
        full(1)
    );
    std::fs::create_dir(folder.file("sent")).unwrap();
    let shot = folder.file("sent").join("shot.orrastra");
    orrastra_scene::save(&Scene::read(&text).unwrap(), &shot, How::default()).unwrap();
    s.window.chosen(File::Open, Some(&shot));
    s.until(|n| n.scene.nodes().len() == 2);

    s.window.look().boxed = Some("files");
    s.until(|_| true);
    s.click_on("Pack into One File...");
    s.until(|_| true);
    s.step(vec![]);
    look(&mut s, "along");
    let ticked = |s: &Stage, name: &str| s.find(name).unwrap().0.toggled() == Some(true.into());
    assert!(ticked(&s, "oak.png") && !ticked(&s, "passwords.txt"));
    s.click_on("Pack...");
    let file = s.window.wants_file().unwrap();
    assert_eq!(file, File::Pack);
    let one = folder.file("one.orrastra");
    s.window.chosen(file, Some(&one));
    s.until(|_| one.exists());
    let there = orrastra_scene::one_file::unpack(&one, |_| Ok(())).unwrap();
    assert!(there.with_file_name("files").join("1/oak.png").is_file());
    let left = std::fs::read_dir(there.with_file_name("files").join("1"))
        .unwrap()
        .count();
    assert_eq!(left, 1);
    s.until(|_| true);
    let said = s.window.desk().notice().unwrap().text;
    assert!(said.contains("not chosen (passwords.txt)"), "{said}");
}

#[cfg(target_os = "linux")] // here a path like a server's leads to an own folder
#[test]
fn a_server_is_looked_at_once_the_person_says_so() {
    let folder = Folder::new("server");
    let mut s = at_home(&folder);
    let there = folder.file("oak.png");
    std::fs::write(&there, "oak").unwrap();
    let there = PathBuf::from(format!("/{}", there.display()));
    let shot = folder.file("shot.orrastra");
    let server = orrastra_scene::outside::server(&there.to_string_lossy()).unwrap();
    orrastra_scene::save(&with_files(&[there]), &shot, How::default()).unwrap();
    s.window.chosen(File::Open, Some(&shot));
    s.until(|n| n.scene.nodes().len() == 1);
    s.click_on("Show");
    s.until(|_| true);
    look(&mut s, "server");
    assert!(s.find("oak.png, not looked at").is_some());
    s.click_on("Look There");
    s.until(|_| true);
    s.step(vec![]);
    assert!(s.find("oak.png").is_some());
    assert_eq!(&*s.window.desk().preferences().text("servers"), server);
}

/// Files come from anywhere. This one ended the window while a screen reader listened.
#[test]
fn an_object_listed_twice_can_be_shown() {
    let folder = Folder::new("twice");
    let mut s = at_home(&folder);
    let shot = folder.file("shot.orrastra");
    let text = r#"{"graph": {"nodes": {}, "links": [], "collections": {"set": {}},
        "objects": {"table": {"collections": ["set", "set"]}}}}"#;
    orrastra_scene::save(&Scene::read(text).unwrap(), &shot, How::default()).unwrap();
    s.window
        .desk()
        .run("load_scene", [("path", shot.to_str().unwrap().into())]);
    s.until(|n| n.scene.objects().len() == 1);
}

/// What is not saved is asked about before the person looks for a file, and only once.
#[test]
fn open_asks_before_a_file_is_chosen() {
    let folder = Folder::new("asks");
    let mut s = at_home(&folder);
    let other = folder.file("other.orrastra");
    orrastra_scene::save(&s.now().scene, &other, How::default()).unwrap();
    s.window.desk().run("add_cube", []);
    s.until(|n| n.scene.objects().len() == 1);
    s.key("Ctrl+O");
    s.step(vec![]);
    assert_eq!(s.window.wants_file(), None);
    s.click_on("Don't Save");
    assert_eq!(s.window.wants_file(), Some(File::Open));
    s.window.chosen(File::Open, Some(&other));
    s.until(|n| n.file.as_ref() == Some(&other));
    assert!(s.now().scene.objects().is_empty());
}

/// A model of one triangle, in a file of its own.
fn model(path: &std::path::Path, bytes: usize) {
    let text = r#"{"asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}], "cameras": [{"type": "perspective"}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "type": "VEC3", "count": 3}],
        "bufferViews": [{"buffer": 0, "byteLength": 36}], "buffers": [{"byteLength": 36}]}"#;
    let text = format!("{text:<width$}", width = text.len().next_multiple_of(4));
    let points: Vec<u8> = [0.0f32, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 2.0, 0.0]
        .iter()
        .flat_map(|x| x.to_le_bytes())
        .collect();
    let long = |many: usize| (many as u32).to_le_bytes();
    let whole = [
        &b"glTF\x02\0\0\0"[..],
        &long(28 + text.len() + 36),
        &long(text.len()),
        b"JSON",
        text.as_bytes(),
        &long(36),
        b"BIN\0",
        &points,
    ]
    .concat();
    std::fs::write(path, &whole[..whole.len() - bytes]).unwrap();
}

#[test]
fn a_model_comes_in_by_the_menu_and_by_dropping_it() {
    let folder = Folder::new("model");
    let mut s = at_home(&folder);
    let [rock, tree, broken, song] = ["Rock.glb", "Tree.GLB", "Broken.glb", "song.mp3"].map(|n| folder.file(n));
    model(&rock, 0);
    model(&tree, 0);
    model(&broken, 9);
    let told = |s: &mut Stage, words: &str| {
        s.until(|_| true);
        let all = s.window.desk().messages();
        assert!(all.iter().any(|m| m.text.contains(words)), "no {words} in {all:?}");
    };

    s.step(vec![]);
    s.click_on("File");
    s.click_on("Import Model...");
    let file = s.window.wants_file().unwrap();
    assert_eq!(file, File::Model);
    s.window.chosen(file, Some(&rock));
    s.until(|n| n.picked.len() == 1);
    told(&mut s, "Imported Rock.glb: 1 triangle. Not shown: 1 camera");
    s.key("Ctrl+Z");
    s.until(|n| n.scene.objects().is_empty() && n.scene.nodes().is_empty());

    // several at once, and each comes in
    for path in [&rock, &broken, &tree, &song] {
        s.window.dropped(path);
    }
    s.until(|n| n.scene.objects().len() == 2);
    told(&mut s, "Broken.glb can't be read: it is cut short");
    told(&mut s, "song.mp3 can't be opened this way");
    let now = s.now();
    let mut labels: Vec<_> = now
        .scene
        .objects()
        .iter()
        .map(|(_, o)| o.label().unwrap().to_string())
        .collect();
    labels.sort();
    assert_eq!(labels, ["Rock", "Tree"]);
    look(&mut s, "model");
}

/// The materials of a model are there by their names, and each can be looked at and given to something else.
#[test]
fn the_materials_of_a_model_can_be_changed() {
    let folder = Folder::new("painted");
    let file = folder.file("Flag.gltf");
    let red_green_blue_white = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEklEQVR4nGP4z8DAAMIM/4EAAB/uBfsL2WiLAAAAAElFTkSuQmCC";
    let text = r#"{"asset": {"version": "2.0"}, "nodes": [{"mesh": 0}], "buffers": [{"uri": "flag.bin", "byteLength": 60}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "TEXCOORD_0": 1}, "material": 0}, {"attributes": {"POSITION": 0}, "material": 1}]}],
        "materials": [{"name": "Cloth", "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}, "metallicFactor": 0}},
            {"name": "Pole", "pbrMetallicRoughness": {"roughnessFactor": 0.25}, "extensions": {"MAKER_sparkle": {"much": 2}}}],
        "textures": [{"source": 0}], "images": [{"name": "Colors", "uri": "URI"}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "type": "VEC3", "count": 3}, {"bufferView": 1, "componentType": 5126, "type": "VEC2", "count": 3}],
        "bufferViews": [{"buffer": 0, "byteLength": 36}, {"buffer": 0, "byteOffset": 36, "byteLength": 24}]}"#;
    std::fs::write(&file, text.replace("URI", red_green_blue_white)).unwrap();
    let numbers = [
        0.0f32, 0.0, 0.0, 2.0, 0.0, 0.0, 0.0, 2.0, 0.0, 0.0, 1.0, 1.0, 1.0, 0.0, 0.0,
    ];
    let numbers: Vec<u8> = numbers.iter().flat_map(|x| x.to_le_bytes()).collect();
    std::fs::write(folder.file("flag.bin"), numbers).unwrap();

    let mut s = at_home(&folder);
    s.window.dropped(&file);
    s.until(|n| n.picked.len() == 1);
    s.until(|_| true);
    let to = s.place("Filter settings");
    s.click(to);
    s.write("material");
    s.step(vec![]);
    look(&mut s, "painted");
    assert!(s.says("Material for Cloth") && s.says("Material for Pole"));
    // the picture is found in the file
    let now = s.now();
    let image = now.scene.nodes().iter().find(|(_, n)| *n.kind == *"value_image");
    let results = s.window.desk().engine().results("view");
    assert!(!results.wrong.contains_key(image.unwrap().0), "{:?}", results.wrong);

    s.click_on("Pole");
    // what the file says beyond it stands under Look
    s.click_on("Clear");
    let filter = s.place("Filter settings");
    s.go([filter[0], filter[1] + 300.0]);
    for _ in 0..40 {
        if !s.says("Flag.gltf says more of it") {
            s.step(vec![Event::Wheel([0.0, -3.0])]);
        }
    }
    look(&mut s, "look");
    assert!(s.says("Flag.gltf says more of it"));
    s.click(filter);
    s.write("material");
    s.click_on("Material for Pole");
    look(&mut s, "pole");
    s.click_on("Default (Plastic)");
    s.until(|n| {
        let object = n.scene.objects().get(&n.picked[0]).unwrap();
        let (_, _, slots) = n.scene.material_slots(object).remove(0);
        slots.text("Pole").is_some_and(|id| id.is_empty()) && slots.text("Cloth").is_some_and(|id| !id.is_empty())
    });
}

/// What of it goes along and what stays behind is said before there is a file.
#[test]
fn a_material_goes_out_by_the_menu() {
    let folder = Folder::new("sent");
    let mut s = at_home(&folder);
    s.window.desk().run("add_cube", []);
    let of = [("stuff", "glass".into()), ("label", "Pane/2".into())];
    s.until(|n| n.picked.len() == 1);
    s.window.desk().run("new_material", of);
    s.until(|n| n.scene.material_said("Pane/2").is_some());
    let id = s.now().scene.material_said("Pane/2").unwrap().0.clone();
    let set = |path: &str, value: Value| {
        let all = [
            ("material", Value::Text(id.clone())),
            ("param", path.into()),
            ("value", value),
        ];
        s.window.desk().run("set_material_param", all);
    };
    set("principled.coat_weight", 1.0.into());
    set("principled.coat_ior", 2.0.into());
    s.until(|_| true);
    s.step(vec![]);
    s.click_on("File");
    s.click_on("Export Material to File...");
    s.until(|_| true);
    for _ in 0..100 {
        s.step(vec![]);
        if s.says("the IOR of its coat") {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    look(&mut s, "sent");
    assert!(s.says("Stays behind") && s.says("the IOR of its coat"));
    s.click_on("Export...");
    assert_eq!(s.window.wants_file(), Some(File::SendMaterial));
    assert_eq!(s.window.material_file_name(), "Pane_2.glb");
    let to = folder.file("Pane.glb");
    s.window.chosen(File::SendMaterial, Some(&to));
    s.until(|_| to.exists());
    assert!(std::fs::read(&to).unwrap().starts_with(b"glTF"));
}

#[test]
fn the_view_names_the_nodes_that_are_not_here_yet() {
    let mut s = Stage::new();
    let text = r#"{"graph": {"nodes": {"bolt": {"type": "lightning"}, "moved": {"type": "transform_geometry"}},
        "links": [{"from": "bolt", "out": "geometry", "to": "moved", "in": "geometry"}],
        "objects": {"a": {"node": "moved"}, "b": {"node": "bolt"}}}}"#;
    let folder = Folder::new("lacks");
    std::fs::write(folder.file("old.orrastra"), text).unwrap();
    s.window.chosen(File::Open, Some(&folder.file("old.orrastra")));
    s.until(|n| n.scene.objects().len() == 2);
    s.until(|_| true);
    assert!(s.says("2 not shown or only in part, for want of nodes that are not here yet: Lightning"));
}
