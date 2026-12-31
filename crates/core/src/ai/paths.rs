// SPDX-License-Identifier: GPL-3.0-or-later
//! Which files a script of an AI may name. A node that reads a file would let an AI read any file, so every text it puts into
//! a scene is looked at: not only settings we know to be paths, because then a new one would be a hole until somebody
//! remembered this list.

use std::collections::{BTreeSet, HashSet};
use std::path::{Component, Path, PathBuf};

use orrastra_nodes::Reads;
use orrastra_scene::{Map, Name, Scene, Value};

/// Settings that are no path whatever stands in them: what people call things, and programs in small languages that know no files. What stands in
/// them is never taken for a path the scene names already either.
const NO_PATHS: [&str; 3] = ["label", "note", "code"];
/// Settings that say where files are written, as type and setting. There only something new may be named.
const WRITTEN: [(&str, &str); 1] = [("bake", "folder")];
/// What keys are for here, in place of a type.
const KEYED: &str = "keys";
/// Names that are devices on Windows, in every folder.
const DEVICES: [&str; 6] = ["con", "prn", "aux", "nul", "conin$", "conout$"];
/// Longer than any path: Windows takes 32,767 letters, of three bytes each.
const LONGEST: usize = 100_000;

pub struct Paths {
    /// The scene's folder, without links in it. None: the scene has none, or one that holds more than a scene's things.
    folder: Option<PathBuf>,
}

impl Paths {
    /// `file` is the scene's.
    pub fn new(file: Option<&Path>) -> Paths {
        let folder = file.and_then(Path::parent).and_then(|f| f.canonicalize().ok());
        let home = std::env::home_dir().and_then(|h| h.canonicalize().ok());
        let wide = |f: &PathBuf| f.parent().is_none() || home.as_ref().is_some_and(|h| h.starts_with(f));
        Paths {
            folder: folder.filter(|f| !wide(f)),
        }
    }

    /// What `now` has that `before` had not and that would reach a file an AI may not name.
    pub fn new_ones(&self, before: &Scene, now: &Scene) -> Vec<Name> {
        let mut found: Vec<Place> = vec![];
        let mut seen = HashSet::new();
        let [objects, collections, tops, actions] = now.differs_beside(before);
        let mut each = |kind: &str, all: Option<&Map>, old: Option<&Map>| {
            let Some(all) = all else { return };
            for (name, value) in all.iter().filter(|(n, v)| old.and_then(|o| o.get(n)) != Some(*v)) {
                texts(name, value, &mut |setting, text| {
                    let written = kind == KEYED || WRITTEN.contains(&(kind, setting));
                    let place = (kind.into(), setting.into(), text.into());
                    if !seen.contains(&place) && self.reaches_out(text, written) {
                        found.push(place.clone());
                    }
                    seen.insert(place);
                });
            }
        };
        for id in now.differs(before) {
            let old = before.nodes().get(&id).map(|n| n.all());
            if let Some(node) = now.nodes().get(&id) {
                each(&node.kind, Some(node.all()), old);
            }
        }
        for id in objects {
            let old = before.objects().get(&id).map(|o| o.all());
            each("", now.objects().get(&id).map(|o| o.all()), old);
        }
        for id in collections {
            let old = before.collections().get(&id).map(|c| c.all());
            each("", now.collections().get(&id).map(|c| c.all()), old);
        }
        for id in actions {
            // a key can hold a text too, and is one of a setting that nothing here names: so the stricter rule for all
            let old = before.actions().get(&id).map(|a| a.all());
            each(KEYED, now.actions().get(&id).map(|a| a.all()), old);
        }
        for name in &tops {
            // what stands in nodes that other nodes are made of: which node a setting is of can't be told, so the stricter rule too
            let part = |s: &Scene| -> Map { s.graph_part(name).cloned().unwrap_or_default() };
            each(KEYED, Some(&part(now)), Some(&part(before)));
            let all: Map = now.top(name).map(|v| (name.clone(), v.clone())).into_iter().collect();
            let old: Map = before
                .top(name)
                .map(|v| (name.clone(), v.clone()))
                .into_iter()
                .collect();
            each("", Some(&all), Some(&old));
        }
        if !found.is_empty() {
            let named = named(before, &tops);
            found.retain(|place| !named.contains(place));
        }
        let mut all: Vec<Name> = found.into_iter().map(|(.., text)| text).collect();
        let mut seen = HashSet::new();
        all.retain(|text| seen.insert(text.clone()));
        all
    }

    /// The same for what an add-on is told.
    pub fn in_inputs(&self, inputs: &Map) -> Vec<Name> {
        let mut found = vec![];
        for (name, value) in inputs.iter() {
            texts(name, value, &mut |_, text| {
                if self.reaches_out(text, true) {
                    found.push(text.into());
                }
            });
        }
        found
    }

    fn reaches_out(&self, text: &str, written: bool) -> bool {
        // a font may stand between quotes
        let text = text.trim_matches(|c: char| c.is_whitespace() || c == '"' || c == '\'');
        if text.is_empty() || text.len() > LONGEST || text.contains(['\n', '\0']) {
            return false;
        }
        // From here on by its letters alone: only looking at \\server\share would sign in there.
        let parts = || text.split(['/', '\\']);
        let drive = text.as_bytes().get(1) == Some(&b':') && text.as_bytes()[0].is_ascii_alphabetic();
        let up = |p: &str| p.contains("..") && p.trim_matches(['.', ' ']).is_empty();
        let device = |p: &str| {
            let name = p.split(['.', ':']).next().unwrap_or_default().trim().to_lowercase();
            let port = name.strip_prefix("com").or(name.strip_prefix("lpt"));
            DEVICES.contains(&&*name)
                || port.is_some_and(|n| {
                    matches!(
                        n,
                        "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                    )
                })
        };
        if text.starts_with(['/', '\\']) || drive || text.contains("://") || parts().any(up) || parts().any(device) {
            return !self.inside(text, written);
        }
        !self.within(Path::new(&text.replace('\\', "/")), written)
    }

    /// Whether a whole path lies in the scene's folder.
    fn inside(&self, text: &str, written: bool) -> bool {
        let Some(folder) = &self.folder else { return false };
        // `canonicalize` gives \\?\C:\ on Windows, where people write C:\
        let plain = |t: &str| PathBuf::from(t.strip_prefix(r"\\?\").unwrap_or(t));
        let (path, whole) = (plain(text), plain(&folder.to_string_lossy()));
        let same = |a: Component, b: Component| {
            let of = |c: Component| c.as_os_str().to_string_lossy().to_lowercase();
            a == b || cfg!(windows) && of(a) == of(b)
        };
        let mut rest = path.components();
        whole.components().all(|c| rest.next().is_some_and(|r| same(r, c))) && self.within(rest.as_path(), written)
    }

    /// Whether a path from the scene's folder on stays there, also through links, and is none of what belongs to a scene.
    fn within(&self, rest: &Path, written: bool) -> bool {
        let Some(folder) = &self.folder else {
            // A scene without a folder can't have a file beside it. A word that is no file here is no path.
            return !rest.exists();
        };
        if rest
            .components()
            .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
        {
            return false;
        }
        let text = rest.to_string_lossy();
        if (written || text.contains('#')) && ours(rest) {
            return false; // also the part that is not there yet, and what is there once # is a number
        }
        if let Some((file, _)) = text.split_once(':')
            && folder.join(file).is_file()
        {
            return false; // on Windows another way to write that file's name
        }
        let whole = folder.join(rest);
        if whole.symlink_metadata().is_err() && !written {
            // Not there. What is above it can still be a link: name_####.png in a folder that is one.
            let there = whole.ancestors().skip(1).find(|p| p.symlink_metadata().is_ok());
            return there.is_none_or(|p| p.canonicalize().is_ok_and(|p| p.starts_with(folder)));
        }
        if written && whole.symlink_metadata().is_ok() {
            return false;
        }
        let there = whole.ancestors().find(|p| p.symlink_metadata().is_ok());
        let Some(real) = there.and_then(|p| p.canonicalize().ok()) else {
            return false;
        };
        real.strip_prefix(folder).is_ok_and(|rest| !ours(rest))
    }
}

/// Hidden folders hold keys and histories, and a scene and what belongs to it is for Orrastra alone.
fn ours(path: &Path) -> bool {
    path.components().any(|c| {
        let name = c.as_os_str().to_string_lossy().to_lowercase();
        name.starts_with('.') && name != "." || name.contains(".orrastra") || name.ends_with(".orrun")
    })
}

/// Every text in a value, with the setting it stands in. Settings can hold lists of things written as JSON: those too.
fn texts(setting: &str, value: &Value, each: &mut dyn FnMut(&str, &str)) {
    if NO_PATHS.contains(&setting) {
        return;
    }
    match value {
        Value::Text(text) => {
            let read = || {
                Value::read(text)
                    .ok()
                    .filter(|v| matches!(v, Value::List(_) | Value::Map(_)))
            };
            match text.trim_start().starts_with(['[', '{']).then(read).flatten() {
                Some(inner) => texts(setting, &inner, each),
                None => each(setting, text),
            }
        }
        Value::List(all) => all.iter().for_each(|v| texts(setting, v, each)),
        Value::Map(all) => all.iter().for_each(|(name, v)| texts(name, v, each)),
        _ => {}
    }
}

/// A text, the setting it stands in and the type that has it.
type Place = (Name, Name, Name);

/// Every text the scene has already, with its place. In another place the same file would be read in another way than whoever made
/// the scene had it.
fn named(scene: &Scene, tops: &BTreeSet<Name>) -> HashSet<Place> {
    let mut all = HashSet::new();
    let mut add = |kind: &str, map: &Map| {
        for (name, value) in map.iter() {
            texts(name, value, &mut |setting, text| {
                all.insert((kind.into(), setting.into(), text.into()));
            });
        }
    };
    scene.nodes().iter().for_each(|(_, n)| add(&n.kind, n.all()));
    scene.objects().iter().for_each(|(_, o)| add("", o.all()));
    scene.collections().iter().for_each(|(_, c)| add("", c.all()));
    scene.actions().iter().for_each(|(_, a)| add(KEYED, a.all()));
    for part in ["assets", "nets"] {
        scene.graph_part(part).into_iter().for_each(|p| add(KEYED, p));
    }
    let own = tops.iter().filter_map(|t| Some((t.clone(), scene.top(t)?.clone())));
    add("", &own.collect());
    all
}

pub fn reads_file(kind: &str, input: &str) -> bool {
    let mut all = orrastra_nodes::codes().filter(|c| *c.of == *kind).flat_map(|c| c.reads);
    all.any(|r| matches!(r, Reads::File(setting) if *setting == input))
}

/// A node that reads a file whose name comes in by a wire, when that wire is new or something before it is another. Which file that
/// is shows only when it is worked out, so nobody could be asked about it. `reads` says whether a type reads a file by an input.
pub fn by_wire(before: &Scene, now: &Scene, reads: impl Fn(&str, &str) -> bool) -> Option<Name> {
    let changed = now.differs(before);
    let mut reached: BTreeSet<Name> = changed.clone();
    let mut next: Vec<Name> = changed.iter().cloned().collect();
    while let Some(id) = next.pop() {
        for wire in now.wires_out(&id) {
            if reached.insert(wire.to.clone()) {
                next.push(wire.to.clone());
            }
        }
    }
    let is_new = |id: &Name| {
        let Some(node) = now.nodes().get(id) else { return false };
        now.wires_in(id)
            .any(|w| reads(&node.kind, &w.into) && (reached.contains(&w.from) || !before.wires_in(id).any(|o| o == w)))
    };
    reached.iter().find(|id| is_new(id)).cloned()
}

#[test]
fn only_what_lies_beside_the_scene_can_be_named() {
    let home = std::env::temp_dir().join(format!("orrastra-paths-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let folder = home.join("film");
    for made in ["film/maps", "film/.keys", "film/shot.orrastra.data", "secret"] {
        std::fs::create_dir_all(home.join(made)).unwrap();
    }
    for made in [
        "film/shot.orrastra",
        "film/maps/rust.png",
        "film/.keys/one",
        "film/old.orrastra1",
        "secret/plan.txt",
    ] {
        std::fs::write(home.join(made), "x").unwrap();
    }
    let paths = Paths::new(Some(&folder.join("shot.orrastra")));
    let out = |text: &str| paths.reaches_out(text, false);
    let whole = |rest: &str| folder.canonicalize().unwrap().join(rest).to_string_lossy().into_owned();
    for fine in [
        "maps/rust.png",
        "maps/new_####.png",
        "",
        "Cd",
        "0-9 20 40-60:2",
        "a, b",
        "0:0 0.5:1",
        "comb",
        "not rim",
        &whole("maps/rust.png"),
    ] {
        assert!(!out(fine), "{fine}");
    }
    for bad in [
        "../secret/plan.txt",
        "maps/../../secret/plan.txt",
        "maps\\..\\..\\secret",
        "maps/.. /x",
        "/etc/passwd",
        "C:\\Users",
        "c:notes.txt",
        "\\\\server\\share\\x.png",
        "//server/share/x.png",
        "\\\\.\\pipe\\x",
        "https://example.org/x.png",
        "file:///etc/passwd",
        "NUL",
        "maps/con.png",
        "com1",
        "maps/rust.png::$DATA",
        ".keys/one",
        "shot.orrastra",
        "shot.orrastra.data",
        "old.orrastra1",
        "old.orrastra#",
        "\"/etc/passwd\"",
        "\" \n/etc/passwd\"",
        &format!("C:/{}x.png", "./".repeat(4000)),
        &whole("../secret/plan.txt"),
        &whole(".keys/one"),
        &format!("{}2/x.png", whole("").trim_end_matches(['/', '\\'])),
    ] {
        assert!(out(bad), "{bad}");
    }
    assert!(
        paths.reaches_out("maps", true) && !paths.reaches_out("frames", true),
        "only a new folder is written to"
    );
    for bad in [".new", "frames/.new", "next.orrastra.data", "./next.orrun/x"] {
        assert!(paths.reaches_out(bad, true), "{bad}");
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(home.join("secret"), folder.join("way")).unwrap();
        std::os::unix::fs::symlink(home.join("secret/plan.txt"), folder.join("plan")).unwrap();
        for bad in ["way/plan.txt", "way/####.png", "way", "plan"] {
            assert!(out(bad), "{bad}");
        }
    }
    let none = Paths::new(None);
    assert!(none.reaches_out("/etc/passwd", false) && !none.reaches_out("Cd", false));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn a_file_named_by_a_wire_is_not_for_an_ai() {
    use orrastra_scene::{Node, Wire};
    let mut own = Scene::new();
    for (id, kind) in [
        ("a", "text_shape"),
        ("b", "text_shape"),
        ("file", "file_shape"),
        ("far", "field_box"),
    ] {
        own.set_node(id, Node::new(kind, Map::default(), [0.0; 2]));
    }
    own.add_wire(Wire::new("a", "rest", "b", "text"));
    let mut wired = own.clone();
    wired.add_wire(Wire::new("b", "rest", "file", "file"));
    let reads = |kind: &str, input: &str| (kind, input) == ("file_shape", "file");
    assert_eq!(by_wire(&own, &wired, reads).as_deref(), Some("file"), "a new wire");

    let changed = |id: &str| {
        let mut now = wired.clone();
        let text = [("text".into(), "x /etc/passwd".into())].into_iter().collect();
        now.set_node(id, Node::new("text_shape", text, [0.0; 2]));
        by_wire(&wired, &now, reads)
    };
    assert_eq!(changed("a").as_deref(), Some("file"), "far before a wire of the person");
    assert_eq!(changed("far"), None);
}
