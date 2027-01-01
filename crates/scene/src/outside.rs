// SPDX-License-Identifier: GPL-3.0-or-later
//! Files that a scene uses and doesn't hold: pictures, sounds, imports. In memory a scene says where they are in full. Its file
//! also says the way from the scene, how big each was and what was in it, so they are found again after a move.
//!
//! A path is known by its look, not by the setting it is in: a text that is a full path to something with an ending. So files that
//! belong to parts we don't understand yet are found and moved along too.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use anyhow::Result;
use orrastra_store::Sum;

use crate::{Map, Name, Node, Object, Scene, User, Value};

/// Entries whose text is for people, or says where something will be written.
const NO_PATHS: [&str; 10] = [
    "format",
    "files",
    "window",
    "label",
    "note",
    "title",
    "help",
    "expr",
    "output",
    "video_file",
];
const WHOLE: u64 = 3 << 20; // files up to this size are read whole to know them again: a save looks at every new one
const PIECE: u64 = 1 << 20; // of bigger ones the beginning, the middle and the end

/// Whether a text says where something is, without a folder to start from. Both kinds, whatever system this runs on.
pub fn is_full(path: &str) -> bool {
    let b = path.as_bytes();
    let drive = b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'/' | b'\\');
    drive || path.starts_with('/') || path.starts_with("\\\\")
}

fn is_file_path(text: &str) -> bool {
    if text.len() > 4096 || !is_full(text) || text.contains(['\n', '\0', '"']) {
        return false;
    }
    let ending = file_name(text).rsplit_once('.').filter(|(stem, _)| !stem.is_empty());
    ending.is_some_and(|(_, e)| {
        (1..=9).contains(&e.len())
            && e.bytes().all(|b| b.is_ascii_alphanumeric())
            && e.bytes().any(|b| b.is_ascii_alphabetic())
    })
}

/// The server a path is on, in small letters. A drive that stands for one is none: Windows is signed in there already.
pub fn server(path: &str) -> Option<String> {
    if !path.starts_with(['/', '\\']) || !path[1..].starts_with(['/', '\\']) {
        return None;
    }
    let mut parts = path.split(['/', '\\']).filter(|p| !p.is_empty());
    let mut name = parts.next()?;
    if ["?", "."].contains(&name) {
        name = parts.next()?;
        if name.ends_with(':') {
            return None; // `\\?\C:\`, a drive after all
        }
        if name.eq_ignore_ascii_case("unc") {
            name = parts.next()?;
        }
    }
    Some(name.to_lowercase())
}

static TRUSTED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// From now on files on the server of this path are looked at. Only after the person chose something there: looking signs in to
/// it, and a scene from someone else can name any server.
pub fn trust(path: &str) {
    let name = server(path).into_iter();
    TRUSTED.lock().unwrap_or_else(PoisonError::into_inner).extend(name);
}

/// The server that this path is on, when nobody has said yet that it may be looked at.
pub fn waits(path: &str) -> Option<String> {
    let known = |name: &String| TRUSTED.lock().unwrap_or_else(PoisonError::into_inner).contains(name);
    server(path).filter(|name| !known(name))
}

/// The last part of a path of either system.
pub fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// The folder of a path of either system.
pub(crate) fn folder_of(path: &str) -> &str {
    path[..path.len() - file_name(path).len()].trim_end_matches(['/', '\\'])
}

/// A folder as the system wants it: a drive alone would be the folder one last was in there.
fn whole(folder: &str) -> String {
    match folder {
        _ if folder.is_empty() || folder.ends_with(':') => format!("{folder}/"),
        _ => folder.to_owned(),
    }
}

/// The path at a frame: `####` stands for its number.
pub fn at_frame(path: &str, frame: f64) -> String {
    match hashes(path) {
        Some((before, long, after)) => format!("{before}{:0long$}{after}", frame.floor() as i64),
        None => path.to_owned(),
    }
}

pub fn has_frames(path: &str) -> bool {
    hashes(path).is_some()
}

/// Stands in a name for the number of a tile.
pub const TILE: &str = "<UDIM>";

pub fn has_tiles(path: &str) -> bool {
    file_name(path).contains(TILE)
}

/// Whether a path stands for a row of numbered files.
pub fn is_row(path: &str) -> bool {
    has_frames(path) || has_tiles(path)
}

/// The path around the number that a row of files has.
fn around(path: &str) -> Option<(&str, &str)> {
    let hashes = hashes(path).map(|(before, _, after)| (before, after));
    hashes.or_else(|| has_tiles(path).then(|| path.rsplit_once(TILE)).flatten())
}

/// The tiles that are there of a path with [`TILE`] in it, by number.
pub fn tiles(path: &str) -> Vec<(u32, PathBuf)> {
    let Some((before, after)) = path.rsplit_once(TILE).filter(|_| waits(path).is_none()) else {
        return vec![];
    };
    let place = |n: u32| (n, PathBuf::from(format!("{before}{n}{after}")));
    (1001..=1100).map(place).filter(|(_, path)| path.is_file()).collect()
}

/// The path around the last `#`s of its name, and how many there are.
fn hashes(path: &str) -> Option<(&str, usize, &str)> {
    let end = path.rfind('#')? + 1;
    let start = path[..end].trim_end_matches('#').len();
    (end > path.len() - file_name(path).len()).then_some((&path[..start], end - start, &path[end..]))
}

/// The way from a folder to a file, with `/`. None when there is none, such as from one drive to another.
fn way(folder: &str, file: &str) -> Option<String> {
    let parts = |p: &str| {
        p.split(['/', '\\'])
            .filter(|s| !s.is_empty() && *s != ".")
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let (from, to) = (parts(folder), parts(file));
    let windows = !folder.starts_with('/');
    let same = |a: &str, b: &str| if windows { a.eq_ignore_ascii_case(b) } else { a == b };
    let shared = from.iter().zip(&to).take_while(|(a, b)| same(a, b)).count();
    // the first part is the drive or the server
    if windows == file.starts_with('/') || windows && shared == 0 {
        return None;
    }
    let up = std::iter::repeat_n("..".to_owned(), from.len() - shared);
    Some(up.chain(to[shared..].iter().cloned()).collect::<Vec<_>>().join("/"))
}

/// The other way round: where a way from a folder leads.
pub(crate) fn along(folder: &str, way: &str) -> String {
    let (slash, mut at) = (
        if folder.contains('\\') { "\\" } else { "/" },
        folder.trim_end_matches(['/', '\\']).to_owned(),
    );
    for part in way.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => at.truncate(folder_of(&at).len()),
            part => at = format!("{at}{slash}{part}"),
        }
    }
    at
}

/// Where a way from a folder leads, or the path itself when it is a full one.
fn full(folder: &str, way: &str) -> String {
    if is_full(way) { way.into() } else { along(folder, way) }
}

/// What a file is known again by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Print {
    pub size: u64,
    /// When it was written, in seconds since 1970.
    pub date: i64,
    /// Of all that is in it; of a big one, its size and three pieces of it.
    pub sum: Sum,
}

impl Print {
    pub fn of(path: &Path) -> Result<Print> {
        let mut file = File::open(path)?;
        let about = file.metadata()?;
        let size = about.len();
        let mut bytes = vec![];
        if size <= WHOLE {
            file.read_to_end(&mut bytes)?;
        } else {
            bytes.extend(size.to_le_bytes());
            for at in [0, size / 2, size - PIECE] {
                file.seek(SeekFrom::Start(at))?;
                (&mut file).take(PIECE).read_to_end(&mut bytes)?;
            }
        }
        Ok(Print {
            size,
            date: date(&about),
            sum: Sum::of(&bytes),
        })
    }

    fn read(all: &Map) -> Option<Print> {
        Some(Print {
            size: all.get("size")?.number()? as u64,
            date: all.get("date")?.number()? as i64,
            sum: Sum::read(all.text("sum")?)?,
        })
    }
}

fn date(about: &fs::Metadata) -> i64 {
    let since = about
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
    since.map_or(0, |d| d.as_secs() as i64)
}

/// Looks for files, and asks no folder twice: one on a server that is gone takes seconds to say so.
#[derive(Default)]
pub struct Looker {
    folders: HashMap<String, bool>,
}

impl Looker {
    fn folder(&mut self, folder: &str) -> bool {
        if let Some(there) = self.folders.get(folder) {
            return *there;
        }
        let above = folder_of(folder);
        // of a server only its shares can be asked about
        let first = above.is_empty() || above.starts_with("\\\\") && !above[2..].contains(['\\', '/']);
        let there = (first || self.folder(above)) && Path::new(&whole(folder)).is_dir();
        self.folders.insert(folder.to_owned(), there);
        there
    }

    /// The file, or the first of a row of numbered ones. None also for one that [`waits`].
    pub fn find(&mut self, path: &str) -> Option<PathBuf> {
        if waits(path).is_some() {
            return None;
        }
        let folder = folder_of(path);
        if !folder.is_empty() && !self.folder(folder) {
            return None;
        }
        if is_row(path) {
            return row(path).into_iter().next();
        }
        Path::new(path).is_file().then(|| path.into())
    }
}

/// All numbered files that a path with `####` or [`TILE`] stands for, in their order.
pub(crate) fn row(path: &str) -> Vec<PathBuf> {
    let Some((before, after)) = around(path).filter(|_| waits(path).is_none()) else {
        return vec![];
    };
    let before = file_name(before);
    let number = |name: &str| name.strip_prefix(before)?.strip_suffix(after)?.parse::<i64>().ok();
    let all = fs::read_dir(whole(folder_of(path))).into_iter().flatten().flatten();
    let mut all: Vec<_> = all
        .filter_map(|e| Some((number(e.file_name().to_str()?)?, e.path())))
        .collect();
    all.sort();
    all.into_iter().map(|(_, path)| path).collect()
}

/// `change` for every path in a value, also in lists that are kept as text.
fn paths(value: &Value, change: &mut dyn FnMut(&Name) -> Option<Name>) -> Option<Value> {
    let Value::Text(text) = value else { return None };
    if is_file_path(text) {
        return change(text).map(Value::Text);
    }
    let holds = text.starts_with(['[', '{']) && [":\\\\", ":/", "\"/"].iter().any(|s| text.contains(s));
    let list = if holds { Value::read(text).ok()? } else { return None };
    let new = list.changed(&NO_PATHS, &mut |v| paths(v, change))?;
    Some(Value::Text(new.write_short().into()))
}

impl Scene {
    /// Every outside file the scene names, by its full path, and what uses it. Looks at everything, and works nothing out.
    pub fn outside(&self) -> BTreeMap<Name, Vec<User>> {
        let mut all: BTreeMap<Name, Vec<User>> = BTreeMap::new();
        self.each_path(&mut |user, path| {
            let users = all.entry(path.clone()).or_default();
            if users.last() != Some(user) {
                users.push(user.clone());
            }
            None
        });
        all
    }

    /// Whether a file may be opened whose name nodes put together, from pieces that nobody can take for a path. Only when it lies in
    /// the scene's folder, or when the scene names it in full somewhere, where a person sees it and where an AI is held up.
    pub fn may_open(&self, path: &str, frame: f64) -> bool {
        self.has_at_home(&at_frame(path, frame)) || self.names(path)
    }

    fn names(&self, path: &str) -> bool {
        let mut found = false;
        // code knows no files, so nobody looks for paths there
        self.changed(&[&NO_PATHS[..], &["code"]].concat(), &mut |_, value| {
            paths(value, &mut |named| {
                found |= **named == *path;
                None
            })
        });
        found
    }

    /// Goes by where the file really is, whatever links and dots its name has.
    fn has_at_home(&self, path: &str) -> bool {
        if waits(path).is_some() {
            return false;
        }
        let real = |path: &Path| path.canonicalize().ok();
        let (Some(home), Some(file)) = (self.home().and_then(real), real(Path::new(path))) else {
            return false;
        };
        // a scene that lies in the person's own folder, or above it, has everything beside it
        let own = std::env::home_dir().and_then(|own| real(&own));
        if home.parent().is_none() || own.is_some_and(|own| own.starts_with(&home)) {
            return false;
        }
        // hidden folders hold keys, and scenes are for Orrastra alone
        let fine = |part: Component| {
            let name = part.as_os_str().to_string_lossy().to_lowercase();
            !(name.starts_with('.') || name.contains(':') || name.contains(".orrastra") || name.ends_with(".orrun"))
        };
        file.strip_prefix(&home).is_ok_and(|rest| rest.components().all(fine))
    }

    /// The scene with other paths in place of these.
    pub fn with_paths(&self, new: &HashMap<Name, Name>) -> Scene {
        let mut scene = self.each_path(&mut |_, path| new.get(path).cloned());
        if let Some(Value::Map(table)) = self.top("files") {
            let moved = table
                .iter()
                .map(|(path, about)| (new.get(path).unwrap_or(path).clone(), about.clone()));
            scene.set_top("files", Value::Map(moved.collect()));
        }
        scene
    }

    fn each_path(&self, change: &mut dyn FnMut(&User, &Name) -> Option<Name>) -> Scene {
        self.changed(&NO_PATHS, &mut |user, value| {
            paths(value, &mut |path| change(user, path))
        })
    }

    /// What the file said about an outside file when it was saved.
    pub fn print_of(&self, path: &str) -> Option<Print> {
        match self.top("files")? {
            Value::Map(all) => Print::read(all.map(path)?),
            _ => None,
        }
    }

    /// A scene of the old app names the scenes it is made of by the way from its folder. In memory every path is full. Those that
    /// stand in it as one thing become linked scenes. One that moves with the time stays as it was: it has no keys here yet.
    pub(crate) fn beside(&self, folder: &str) -> Scene {
        let Some(Value::Map(parts)) = self.top("compose") else {
            return self.clone();
        };
        let whole = |path: &Name| (!is_full(path)).then(|| Value::Text(along(folder, path).into()));
        let mut parts = parts.clone();
        if let Some(Value::List(all)) = parts.get("sublayers") {
            let all = all.iter().map(|v| match v {
                Value::Text(path) => whole(path).unwrap_or_else(|| v.clone()),
                _ => v.clone(),
            });
            let all = Value::List(all.collect());
            parts.set("sublayers", all);
        }
        if let Some(Value::List(all)) = parts.get("references") {
            let one = |v: &Value| {
                let mut all = v.map()?.clone();
                let path = whole(all.text("asset")?)?;
                all.set("asset", path);
                Some(Value::Map(all))
            };
            let mut scene = self.clone();
            let mut all: Vec<Value> = all.iter().map(|v| one(v).unwrap_or_else(|| v.clone())).collect();
            // a file written down in full, as the old app's own saves are, has what it links in it already
            if parts.get("flat") != Some(&Value::Bool(true)) {
                all.retain(|v| !v.map().is_some_and(|link| scene.link(link)));
            }
            parts.set("references", Value::List(all.into()));
            scene.set_top("compose", Value::Map(parts));
            return scene;
        }
        let mut scene = self.clone();
        scene.set_top("compose", Value::Map(parts));
        scene
    }

    /// Adds an object that shows another scene, as the old app wrote it down. False when it can't be one.
    fn link(&mut self, link: &Map) -> bool {
        // each value has frames before it: [[0, [1, 2, 3]]]
        let still = |name: &str| match link.get(name) {
            None => Some(None),
            Some(value) => match value.list() {
                Some([Value::List(one)]) if one.len() == 2 => Some(Some(one[1].clone())),
                Some(all) if all.iter().all(|v| v.number().is_some()) => Some(Some(value.clone())),
                None => Some(Some(value.clone())),
                _ => None,
            },
        };
        let (Some(name), Some(asset)) = (link.text("name"), link.text("asset")) else {
            return false;
        };
        let (Some(place), Some(size)) = (still("translate"), still("scale")) else {
            return false;
        };
        let node = format!("{name}:link");
        if self.objects().get(name).is_some() || self.nodes().get(&node).is_some() {
            return false;
        }
        let settings = [("path".into(), Value::Text(asset.clone()))].into_iter().collect();
        self.set_node(&node, Node::new("linked_scene", settings, [0.0; 2]));
        let mut object = Object::new(name, Some(&node));
        if let Some(place) = place.and_then(|v| v.numbers::<3>()) {
            object.set("location", place.into());
        }
        if let Some(size) = size.and_then(|v| v.number()) {
            object.set("scale", [size; 3].into());
        }
        let from = [("reference".into(), Value::Map(link.clone()))];
        object.set("from", Value::Map(from.into_iter().collect()));
        if link.get("loaded") == Some(&Value::Bool(false)) {
            object.unload(None);
        }
        self.set_object(name, object);
        true
    }

    /// For a scene just read from a file in this folder: goes from the way beside the scene to where that is now.
    pub(crate) fn settle(&self, folder: &str) -> Scene {
        let Some(Value::Map(table)) = self.top("files") else {
            return self.clone();
        };
        let mut looker = Looker::default();
        let mut new = HashMap::new();
        for (path, about) in table.iter() {
            let Value::Map(about) = about else { continue };
            // where it is as it was, the path stays as it was written
            let moved = about.text("beside").filter(|b| way(folder, path).as_deref() != Some(b));
            let there = moved.map(|way| full(folder, way));
            if let Some(there) = there.filter(|t| **t != **path && looker.find(t).is_some()) {
                new.insert(path.clone(), there.into());
            }
        }
        // In memory the way beside the scene is a full path too: it holds wherever the scene is saved next.
        let guess = |(path, about): (&Name, &Value)| {
            let mut about = about.map().cloned().unwrap_or_default();
            if let Some(way) = about.text("beside").map(|way| full(folder, way)) {
                about.set("beside", way.as_str().into());
            }
            (path.clone(), Value::Map(about))
        };
        let table = table.iter().map(guess).collect();
        let mut scene = self.clone();
        scene.set_top("files", Value::Map(table));
        if new.is_empty() { scene } else { scene.with_paths(&new) }
    }

    /// The scene with the table of its outside files as they are now. What is said there about one that is missing now still
    /// holds.
    pub(crate) fn with_table(&self) -> Scene {
        let old: HashMap<Name, Map> = match self.top("files") {
            Some(Value::Map(all)) => all
                .iter()
                .filter_map(|(n, v)| Some((n.clone(), v.map()?.clone())))
                .collect(),
            _ => HashMap::new(),
        };
        let mut looker = Looker::default();
        let one = |path: Name| {
            let mut about = old.get(&path).cloned().unwrap_or_default();
            if let Some(there) = looker.find(&path) {
                let now = fs::metadata(&there).ok();
                let known = Print::read(&about)
                    .filter(|p| now.as_ref().is_some_and(|m| (p.size, p.date) == (m.len(), date(m))));
                // a save doesn't fetch what is kept online only
                let away = now.as_ref().is_some_and(crate::files::is_away);
                if let Some(print) = known.or_else(|| if away { None } else { Print::of(&there).ok() }) {
                    about.set("size", (print.size as i64).into());
                    about.set("date", print.date.into());
                    about.set("sum", print.sum.to_string().as_str().into());
                }
                about.take("beside"); // it is where the path says
            }
            (path, Value::Map(about))
        };
        let table: Map = self.outside().into_keys().map(one).collect();
        let mut scene = self.clone();
        if !table.is_empty() || self.top("files").is_some() {
            scene.set_top("files", Value::Map(table));
        }
        scene
    }

    /// The same for a file in this folder: the table says the way from there.
    pub(crate) fn with_ways(&self, folder: &str) -> Scene {
        let Some(Value::Map(table)) = self.top("files") else {
            return self.clone();
        };
        let one = |(path, about): (&Name, &Value)| {
            let mut about = about.map().cloned().unwrap_or_default();
            let place = about.text("beside").unwrap_or(path);
            match way(folder, place) {
                Some(way) => about.set("beside", way.as_str().into()),
                None => drop(about.take("beside")),
            }
            (path.clone(), Value::Map(about))
        };
        let table = table.iter().map(one).collect();
        let mut scene = self.clone();
        scene.set_top("files", Value::Map(table));
        scene
    }
}

/// Where a missing file may be now.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub places: Vec<Name>,
    /// It is the one, as far as can be known. Otherwise the person has to say.
    pub sure: bool,
}

/// Looks for missing files in a folder and all below it: by name, then by size and what is in them. `goes_on` is asked now and
/// then; an error from it ends the search.
pub fn search(
    scene: &Scene,
    missing: &[Name],
    folder: &Path,
    goes_on: impl Fn() -> Result<()>,
) -> Result<HashMap<Name, Found>> {
    // of numbered files the first that was there stands for all; the name around the number counts
    let simple = |name: &str| name.to_lowercase();
    let mut wanted: HashMap<String, Vec<&Name>> = HashMap::new();
    let mut rows = vec![];
    for path in missing {
        match around(path) {
            Some((before, after)) => rows.push((simple(file_name(before)), simple(after), path)),
            None => wanted.entry(simple(file_name(path))).or_default().push(path),
        }
    }
    let mut all: HashMap<Name, Vec<PathBuf>> = HashMap::new();
    let (mut next, mut seen) = (vec![folder.to_owned()], HashSet::new());
    while let Some(folder) = next.pop() {
        goes_on()?;
        // a link can lead round in a circle
        if !seen.insert(folder.canonicalize().unwrap_or_else(|_| folder.clone())) {
            continue;
        }
        let Ok(entries) = fs::read_dir(&folder) else { continue }; // one that may not be read
        let mut found_rows = HashSet::new();
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = entry.file_name().to_str().map(simple) else {
                continue;
            };
            if path.is_dir() {
                next.push(path);
                continue;
            }
            for one in wanted.get(&name).into_iter().flatten() {
                all.entry(Name::clone(one)).or_default().push(path.clone());
            }
            for (i, (before, after, one)) in rows.iter().enumerate() {
                let number = name
                    .strip_prefix(before.as_str())
                    .and_then(|n| n.strip_suffix(after.as_str()));
                if number.is_some_and(|n| n.parse::<i64>().is_ok()) && found_rows.insert(i) {
                    all.entry(Name::clone(one))
                        .or_default()
                        .push(folder.join(file_name(one)));
                }
            }
        }
    }
    let mut found = HashMap::new();
    for (path, mut places) in all {
        places.sort();
        let print = scene.print_of(&path).filter(|_| !is_row(&path));
        let mut sure = places.len() == 1 && print.is_none();
        if let Some(print) = print {
            goes_on()?;
            let same = places.iter().find(|p| Print::of(p).is_ok_and(|n| n.sum == print.sum));
            if let Some(same) = same {
                places = vec![same.clone()]; // the very same, however many copies there are
                sure = true;
            }
        }
        let places = places.iter().map(|p| p.to_string_lossy().as_ref().into()).collect();
        found.insert(path, Found { places, sure });
    }
    Ok(found)
}

/// The path for a file that was chosen in place of another. When that stood for a row of numbered files, so does the new one.
pub fn in_place_of(old: &str, new: &str) -> String {
    let start = new.len() - file_name(new).len();
    let stem = start + new[start..].rfind('.').unwrap_or(new.len() - start);
    let Some(end) = new[start..stem].rfind(|c: char| c.is_ascii_digit()) else {
        return new.into();
    };
    let end = start + end + 1;
    let first = new[start..end].trim_end_matches(|c: char| c.is_ascii_digit()).len() + start;
    if !is_row(old) || is_row(new) {
        return new.into();
    }
    if has_tiles(old) {
        return format!("{}{TILE}{}", &new[..first], &new[end..]);
    }
    format!("{}{}{}", &new[..first], "#".repeat(end - first), &new[end..])
}

/// Where the others are when one was found by hand: at the same way from there.
pub fn along_with(old: &str, new: &str, others: &[Name]) -> HashMap<Name, Name> {
    let (mut old, mut new) = (folder_of(old), folder_of(new));
    // as far up as the two are alike: what was beside is still beside
    while !old.is_empty() && !new.is_empty() && file_name(old).eq_ignore_ascii_case(file_name(new)) {
        (old, new) = (folder_of(old), folder_of(new));
    }
    let mut looker = Looker::default();
    let one = |path: &Name| {
        let rest = path.strip_prefix(old).filter(|r| r.starts_with(['/', '\\']))?;
        let there = along(new, rest);
        looker.find(&there).map(|_| (path.clone(), Name::from(there)))
    };
    others.iter().filter_map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ways_go_there_and_back_on_both_systems() {
        for (folder, file, there) in [
            ("C:\\film\\shots", "C:\\film\\wood\\oak.png", Some("../wood/oak.png")),
            ("C:/Film/shots", "c:\\film\\shots\\a.wav", Some("a.wav")),
            ("C:\\film", "D:\\wood\\oak.png", None),
            ("\\\\nas\\film\\shots", "\\\\nas\\film\\oak.png", Some("../oak.png")),
            ("/home/a", "/home/b/x.obj", Some("../b/x.obj")),
            ("/", "/x.obj", Some("x.obj")),
        ] {
            let found = way(folder, file);
            assert_eq!(found.as_deref(), there, "{folder} to {file}");
            if let Some(found) = found {
                let same = |p: &str| p.replace('\\', "/").to_lowercase();
                assert_eq!(same(&along(folder, &found)), same(file));
            }
        }
        for (path, name) in [
            ("\\\\NAS\\film\\oak.png", Some("nas")),
            ("//nas/film/oak.png", Some("nas")),
            ("\\/nas/film/oak.png", Some("nas")),
            ("\\\\?\\UNC\\nas\\film\\oak.png", Some("nas")),
            ("//./unc/nas/film/oak.png", Some("nas")),
            ("\\\\?\\C:\\film\\oak.png", None),
            ("C:\\film\\oak.png", None),
            ("/film/oak.png", None),
        ] {
            assert_eq!(server(path).as_deref(), name, "{path}");
        }
        assert_eq!(at_frame("/x/a.####.png", 12.7), "/x/a.0012.png");
        for no in [
            "max(1, 2.5)",
            "renders/a.png",
            "/only/a/folder",
            "C:drive.x",
            "http://a.b/c.png",
            "/1.5",
        ] {
            assert!(!is_file_path(no), "{no}");
        }
    }
}
