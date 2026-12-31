// SPDX-License-Identifier: GPL-3.0-or-later
//! What a journal left on disk: finding the sessions there are, and bringing one back with its undo history. How it is written
//! is in `journal.rs`.
//!
//! A session is a folder with:
//!
//! - `lock`, held while the Orrastra that writes there lives
//! - `journal-1`, `journal-2`, ...: a line for each thing that happened, with a sum in front of it
//! - `copy-1`, ...: the whole scene at one version, with a sum in front of it
//! - `big`: long texts of the journal, by their sum
//! - `picture.png`
//! - `closed`, once the person was done with it, and `tried`, while it is being brought back

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, BufRead, BufReader, Read};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, bail, ensure};
use orrastra_nodes::Anchor;
use orrastra_scene::{FORMAT, Map, Name, Scene, Stamp, Value};

use crate::desk::{Picked, WholePick};
use crate::simulations::RUNS;
use crate::{State, Who};

/// How long a closed session stays.
const STAYS: Duration = Duration::from_secs(7 * 24 * 3600);
/// What all closed sessions may take together. The oldest go first.
const ROOM: u64 = 20 << 30;
/// One without a lock may just be being made.
const YOUNG: Duration = Duration::from_secs(60);
/// What stands in the journal in place of a long text.
const BIG: &str = "orrastra text by its sum";
pub(crate) const LONG: usize = 64 << 10;

/// A session that can be opened again.
#[derive(Clone, Debug)]
pub struct Session {
    pub folder: PathBuf,
    /// The scene's name, and where it was saved, if it ever was.
    pub name: String,
    pub file: Option<PathBuf>,
    /// When the last change was made.
    pub when: SystemTime,
    pub objects: usize,
    /// How many steps can be undone in it.
    pub steps: usize,
    /// Orrastra ended while it was open, with changes that are in no file.
    pub crashed: bool,
    /// Orrastra also ended while it was brought back.
    pub tried: bool,
    pub picture: Option<PathBuf>,
}

/// Every session in this folder that is not open in some Orrastra, the newest first.
pub(crate) fn list(root: &Path) -> Vec<Session> {
    let mut all: Vec<_> = folders(root).iter().filter_map(|folder| look(folder)).collect();
    all.sort_by_key(|s| std::cmp::Reverse(s.when));
    all
}

fn folders(root: &Path) -> Vec<PathBuf> {
    let all = fs::read_dir(root).into_iter().flatten().flatten().map(|e| e.path());
    all.filter(|p| p.is_dir()).collect()
}

fn look(folder: &Path) -> Option<Session> {
    let _held = hold(folder)?;
    let last = numbered(folder, "journal-").into_iter().rev();
    let found = last.map(|n| Found::read(folder, &[n])).find(|f| f.at > 0);
    let found = found.or_else(|| Found::from_copy(folder))?;
    if !found.changed {
        return None;
    }
    let file = found.file.clone();
    let closed = folder.join("closed").exists();
    // everything is in the person's own file: there is nothing to bring back
    let safe = || {
        let (Some(file), Some(stamp)) = (&file, &found.stamp) else {
            return false;
        };
        found.saved == found.at && stamp.still(file).unwrap_or(false)
    };
    Some(Session {
        name: State {
            file: file.clone(),
            beside: found.beside,
            older: found.older,
            ..State::default()
        }
        .name(),
        when: UNIX_EPOCH + Duration::from_millis(found.when),
        objects: found.objects,
        steps: found.undo,
        crashed: !closed && !safe(),
        tried: folder.join("tried").exists(),
        picture: Some(folder.join("picture.png")).filter(|p| p.exists()),
        folder: folder.into(),
        file,
    })
}

/// Deletes what nobody will ask for any more: sessions without a change, and those closed long ago.
pub(crate) fn clean(root: &Path) {
    clean_older(root, YOUNG);
}

fn clean_older(root: &Path, young: Duration) {
    let mut closed = vec![];
    for folder in folders(root) {
        let Some(held) = hold(&folder) else { continue };
        let age = |path: &Path| fs::metadata(path).and_then(|m| m.modified()).ok()?.elapsed().ok();
        let since = age(&folder.join("closed"));
        if since.is_some() {
            // Frames of a scene that never got a file: they can be simulated again, and would soon fill the disk.
            let _ = fs::remove_dir_all(folder.join(RUNS));
        }
        let empty = !folder.join("closed").exists() && age(&folder).is_some_and(|a| a > young) && {
            let journals = numbered(&folder, "journal-").into_iter();
            let all: Vec<_> = journals.map(|n| Found::read(&folder, &[n])).collect();
            all.iter().all(|f| !f.changed && f.lost == 0)
                && (all.iter().any(|f| f.at > 0) || Found::from_copy(&folder).is_none())
        };
        drop(held); // Windows deletes no open file
        if empty || since.is_some_and(|s| s > STAYS) {
            let _ = fs::remove_dir_all(&folder);
        } else if let Some(since) = since {
            closed.push((since, size(&folder), folder));
        }
    }
    closed.sort();
    let mut all = 0;
    for (_, bytes, folder) in closed {
        all += bytes;
        if all > ROOM {
            let _ = fs::remove_dir_all(&folder);
        }
    }
}

fn size(folder: &Path) -> u64 {
    let all = fs::read_dir(folder).into_iter().flatten().flatten();
    all.map(|e| match e.metadata() {
        Ok(about) if about.is_dir() => size(&e.path()),
        Ok(about) => about.len(),
        Err(_) => 0,
    })
    .sum()
}

/// The person doesn't want to be asked about it again. It stays a while, like one they closed.
pub(crate) fn put_away(folder: &Path) -> Result<()> {
    let _held = hold(folder).ok_or_else(|| anyhow!("Another Orrastra has it open"))?;
    File::create(folder.join("closed"))?;
    Ok(())
}

pub(crate) fn delete(folder: &Path) -> Result<()> {
    drop(hold(folder).ok_or_else(|| anyhow!("Another Orrastra has it open"))?);
    fs::remove_dir_all(folder).context("It could not be deleted")
}

/// The other Orrastras that have this file open now.
pub(crate) fn others(root: &Path, file: &Path, mine: Option<&Path>) -> bool {
    let theirs = |folder: &PathBuf| {
        let last = numbered(folder, "journal-").pop()?;
        Found::read(folder, &[last]).file
    };
    let open = folders(root)
        .into_iter()
        .filter(|f| Some(&**f) != mine && hold(f).is_none());
    open.filter_map(|f| theirs(&f)).any(|f| f == file)
}

/// Takes the lock of a session, to have it open. None when someone else has it open, or when that can't be told.
pub(crate) fn lock(folder: &Path) -> Option<File> {
    take(folder, File::try_lock, Duration::from_secs(2))
}

/// Holds a session while it is only looked at: others can look too, but nobody opens or deletes it. None when someone has it open.
fn hold(folder: &Path) -> Option<File> {
    take(folder, File::try_lock_shared, Duration::from_millis(200))
}

/// Tries for a while: who looks lets go soon, and a program that was just started has a copy of every lock for a moment, also
/// of one that was let go.
fn take(folder: &Path, how: fn(&File) -> Result<(), TryLockError>, longest: Duration) -> Option<File> {
    let file = OpenOptions::new()
        .read(true)
        .create(true)
        .truncate(false)
        .write(true) // Windows locks no file that is open for adding only
        .open(folder.join("lock"))
        .ok()?;
    let began = Instant::now();
    loop {
        match how(&file) {
            Ok(()) => return Some(file),
            Err(TryLockError::WouldBlock) if began.elapsed() < longest => std::thread::sleep(Duration::from_millis(5)),
            Err(_) => return None,
        }
    }
}

/// The numbers of the files of this kind, in order.
pub(crate) fn numbered(folder: &Path, kind: &str) -> Vec<u64> {
    let all = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut all: Vec<u64> = all
        .filter_map(|e| e.file_name().to_str()?.strip_prefix(kind)?.parse().ok())
        .collect();
    all.sort_unstable();
    all
}

/// One line of a journal.
pub(crate) fn line(entry: Map) -> String {
    let text = Value::Map(entry).write_short();
    format!("{} {text}\n", short_sum(text.as_bytes()))
}

fn short_sum(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex()[..16].to_owned()
}

/// What `line` wrote. None when a byte of it is not as it was.
fn read_line(line: &[u8]) -> Option<Map> {
    let line = std::str::from_utf8(line).ok()?;
    let (sum, text) = line.split_once(' ')?;
    match Value::read(text) {
        Ok(Value::Map(entry)) if short_sum(text.as_bytes()) == sum => Some(entry),
        _ => None,
    }
}

fn has_long(value: &Value) -> bool {
    match value {
        Value::Text(text) => text.len() > LONG,
        Value::List(all) => all.iter().any(has_long),
        Value::Map(all) => all.iter().any(|(_, v)| has_long(v)),
        _ => false,
    }
}

/// Takes long texts out of what goes into a journal, and hands them to `keep`.
pub(crate) fn without_long(value: &Value, keep: &mut impl FnMut(&str, &str) -> io::Result<()>) -> io::Result<Value> {
    Ok(match value {
        _ if !has_long(value) => value.clone(),
        Value::Text(text) if text.len() > LONG => {
            let sum = blake3::hash(text.as_bytes()).to_hex();
            keep(&sum, text)?;
            Value::Map([(BIG.into(), Value::from(&*sum))].into_iter().collect())
        }
        Value::List(all) => {
            let all: io::Result<Vec<_>> = all.iter().map(|v| without_long(v, keep)).collect();
            Value::List(all?.into())
        }
        Value::Map(all) => {
            let one = |(n, v): (&Name, &Value)| Ok((n.clone(), without_long(v, keep)?));
            Value::Map(all.iter().map(one).collect::<io::Result<_>>()?)
        }
        _ => value.clone(),
    })
}

/// Puts them in again.
fn with_long(value: &Value, folder: &Path) -> Result<Value> {
    Ok(match value {
        Value::Map(all) if all.len() == 1 && all.text(BIG).is_some() => {
            let sum = all.text(BIG).expect("just seen");
            let text = fs::read(folder.join("big").join(&**sum)).context("a long text is missing")?;
            ensure!(*blake3::hash(&text).to_hex() == **sum, "a long text is damaged");
            Value::Text(String::from_utf8(text)?.into())
        }
        Value::List(all) => {
            let all: Result<Vec<_>> = all.iter().map(|v| with_long(v, folder)).collect();
            Value::List(all?.into())
        }
        Value::Map(all) => {
            let one = |(n, v): (&Name, &Value)| Ok((n.clone(), with_long(v, folder)?));
            Value::Map(all.iter().map(one).collect::<Result<_>>()?)
        }
        _ => value.clone(),
    })
}

/// A step as the journal has it.
pub(crate) struct Written {
    /// The version it was made from.
    pub after: u64,
    /// The journal it is in.
    pub journal: u64,
    pub name: Name,
    pub who: Who,
    change: Map,
    bytes: usize,
}

/// What journals say, one after the other. Versions form a tree: undo goes down, and another step from there is another branch.
#[derive(Default)]
pub(crate) struct Found {
    pub format: i64,
    pub steps: HashMap<u64, Written>,
    /// Where the scene was opened: undo ends there.
    pub first: u64,
    /// The version that is on screen, and the last one that redo reaches.
    pub at: u64,
    pub tip: u64,
    pub file: Option<PathBuf>,
    pub stamp: Option<Stamp>,
    pub beside: Option<PathBuf>,
    pub older: bool,
    /// What the last save knew of the scene's outside files.
    files: Option<Value>,
    pub saved: u64,
    pub view: Option<Value>,
    pub marks: Vec<(Name, u64)>,
    picks: HashMap<u64, WholePick>,
    /// The picked points, edges and faces as they were last written: a line names them only when they are others.
    parts: Arc<[Anchor]>,
    pub when: u64,
    objects: usize,
    undo: usize,
    /// Something was done in this session.
    changed: bool,
    /// Lines that could not be read, but for one at the end of a journal: the last one is cut off when the power goes.
    lost: usize,
    /// Versions a journal goes on from while no step says how they came to be: the end of the journal before it is not on the disk.
    gaps: Vec<Gap>,
}

struct Gap {
    version: u64,
    /// The last version before it that is known.
    after: u64,
    journal: u64,
    steps: usize,
}

pub(crate) fn number(all: &Map, name: &str) -> Option<u64> {
    match all.get(name)? {
        Value::Int(n) => u64::try_from(*n).ok(),
        _ => None,
    }
}

impl Found {
    fn read(folder: &Path, journals: &[u64]) -> Found {
        let mut found = Found::default();
        for journal in journals {
            let mut text = vec![];
            let file = File::open(folder.join(format!("journal-{journal}")));
            if file.and_then(|mut f| f.read_to_end(&mut text)).is_err() {
                found.lost += 1;
                continue;
            }
            for line in text.split_inclusive(|b| *b == b'\n') {
                let whole = line.strip_suffix(b"\n");
                match whole.and_then(read_line) {
                    Some(entry) => found.take(*journal, entry),
                    None if whole.is_none() => {} // only the last one can be without its end
                    None => found.lost += 1,
                }
            }
        }
        found
    }

    /// What is known when no journal can be read any more: the newest whole copy.
    fn from_copy(folder: &Path) -> Option<Found> {
        numbered(folder, "copy-").into_iter().rev().find_map(|n| {
            let path = folder.join(format!("copy-{n}"));
            let (scene, at, _) = read_copy(&path).ok()?;
            let when = fs::metadata(&path).and_then(|m| m.modified()).ok()?;
            Some(Found {
                at,
                objects: scene.objects().len(),
                when: when.duration_since(UNIX_EPOCH).ok()?.as_millis() as u64,
                changed: true,
                ..Found::default()
            })
        })
    }

    fn take(&mut self, journal: u64, mut entry: Map) {
        if let Some(version) = number(&entry, "at").filter(|v| self.at > 0 && *v != self.at)
            && version != self.first
            && !self.steps.contains_key(&version)
        {
            let undo = number(&entry, "undo").map_or(0, |n| n as usize);
            self.gaps.push(Gap {
                version,
                after: self.at,
                journal,
                steps: undo.saturating_sub(self.undo).max(1),
            });
        }
        self.when = number(&entry, "when").unwrap_or(self.when);
        self.objects = number(&entry, "objects").map_or(self.objects, |n| n as usize);
        self.undo = number(&entry, "undo").map_or(self.undo, |n| n as usize);
        if let Some(format) = entry.get("format").and_then(Value::number) {
            self.format = format as i64;
        }
        self.first = number(&entry, "first").unwrap_or(self.first);
        self.changed |= entry.get("changed") == Some(&Value::Bool(true));
        if let Some(step) = number(&entry, "step") {
            let after = number(&entry, "after").unwrap_or(self.at);
            if after != self.first && !self.steps.contains_key(&after) && self.at != after && self.lost > 0 {
                // the line of that one is damaged; what comes after it still counts
                self.steps.insert(after, Written::unread(self.at, journal));
            }
            let change = entry.take("change");
            let written = Written {
                after,
                journal,
                name: entry.text("name").cloned().unwrap_or_default(),
                who: Who::read(entry.text("who").map_or("", |w| &**w)),
                bytes: number(&entry, "bytes").unwrap_or(0) as usize,
                change: match change {
                    Some(Value::Map(change)) => change,
                    _ => Map::default(),
                },
            };
            self.steps.insert(step, written);
            (self.at, self.tip, self.changed) = (step, step, true);
        }
        if let Some(at) = number(&entry, "at") {
            (self.at, self.tip) = (at, number(&entry, "tip").unwrap_or(at));
        }
        if let Some(parts) = entry.get("parts") {
            self.parts = read_parts(parts);
        }
        if let Some(mut picked) = entry.get("picked").and_then(read_picked) {
            picked.0.parts = self.parts.clone();
            self.picks.insert(self.at, picked);
        }
        if let Some(view) = entry.get("view") {
            self.view = Some(view.clone());
        }
        if let Some(saved) = number(&entry, "saved") {
            self.saved = saved;
            self.file = entry.text("file").map(|f| PathBuf::from(&**f));
            self.beside = entry.text("beside").map(|f| PathBuf::from(&**f));
            self.older = entry.get("older") == Some(&Value::Bool(true));
            self.files = entry.get("files").filter(|f| **f != Value::Null).cloned();
            self.stamp = entry.map("stamp").and_then(Stamp::read);
        }
        if let Some(marks) = entry.map("marks") {
            let one = |(name, _): (&Name, &Value)| Some((name.clone(), number(marks, name)?));
            self.marks = marks.iter().filter_map(one).collect();
        }
    }

    /// The versions from one to another: down to where their branches meet, then up. None when the journals don't say.
    fn way(&self, from: u64, to: u64) -> Option<(Vec<u64>, Vec<u64>)> {
        way(from, to, |v| self.steps.get(&v).map(|s| s.after))
    }

    /// Goes on over the gaps, so that a lost end costs only that end, and less when one of the `copies` was made within it.
    fn bridge(&mut self, copies: &[u64]) {
        for gap in std::mem::take(&mut self.gaps) {
            if copies.contains(&gap.version) {
                continue; // that needs nothing before it
            }
            // later versions have higher numbers
            let within = |v: &&u64| (gap.after + 1..gap.version).contains(v) && !self.steps.contains_key(v);
            let mut after = gap.after;
            if let Some(copy) = copies.iter().filter(within).max() {
                self.steps.insert(*copy, Written::unread(after, gap.journal));
                after = *copy;
            }
            self.steps.insert(gap.version, Written::unread(after, gap.journal));
            self.lost += gap.steps;
        }
    }

    /// Follows the way from one scene to another version. What doesn't fit is left out, and counted.
    fn go(&mut self, folder: &Path, scene: &Scene, from: u64, to: u64) -> Option<Scene> {
        let (down, up) = self.way(from, to)?;
        let mut scene = scene.clone();
        for (version, forward) in down
            .into_iter()
            .map(|v| (v, false))
            .chain(up.into_iter().map(|v| (v, true)))
        {
            scene = self.one(folder, &scene, version, forward);
        }
        Some(scene)
    }

    fn one(&mut self, folder: &Path, scene: &Scene, version: u64, forward: bool) -> Scene {
        let Some(step) = self.steps.get_mut(&version) else {
            return scene.clone();
        };
        // A mistake of ours in one entry must not cost the others.
        let did = catch_unwind(AssertUnwindSafe(|| {
            let Value::Map(change) = with_long(&Value::Map(step.change.clone()), folder)? else {
                bail!("it is no change");
            };
            scene.changed_by(&change, forward)
        }));
        match did {
            Ok(Ok(scene)) => scene,
            _ => {
                self.lost += 1;
                step.change = Map::default(); // the same when it is passed again, and counted once
                scene.clone()
            }
        }
    }
}

impl Written {
    fn unread(after: u64, journal: u64) -> Written {
        Written {
            after,
            journal,
            name: "A step that could not be read".into(),
            who: Who::Person,
            change: Map::default(),
            bytes: 0,
        }
    }
}

/// The way between two versions in a tree of steps: what to take back, then what to do.
pub(crate) fn way(from: u64, to: u64, after: impl Fn(u64) -> Option<u64>) -> Option<(Vec<u64>, Vec<u64>)> {
    let down = |start: u64| std::iter::successors(Some(start), |v| after(*v));
    let seen: HashSet<u64> = down(from).collect();
    let meet = down(to).find(|v| seen.contains(v))?;
    let down_to = |start| down(start).take_while(|v| *v != meet).collect::<Vec<_>>();
    let mut up = down_to(to);
    up.reverse();
    Some((down_to(from), up))
}

/// All but the points, edges and faces, which can be thousands: they are written beside it, by [`write_parts`].
pub(crate) fn write_picked((picked, collections): &WholePick) -> Value {
    let names = |all: &[Name]| Value::List(all.iter().map(|n| Value::Text(n.clone())).collect());
    let active = picked.active.clone().map_or(Value::Null, Value::Text);
    Value::List([names(&picked.objects), active, names(&picked.nodes), names(collections)].into())
}

pub(crate) fn write_parts(parts: &[Anchor]) -> Value {
    Value::List(parts.iter().map(Anchor::write).collect())
}

/// Leaves out what a later build wrote in a way this one can't read: only the pick is less for it, not the scene.
pub(crate) fn read_parts(value: &Value) -> Arc<[Anchor]> {
    let all = value.list().unwrap_or_default();
    all.iter().filter_map(|p| Anchor::read(p).ok()).collect()
}

fn read_picked(value: &Value) -> Option<WholePick> {
    let name = |v: &Value| match v {
        Value::Text(name) => Some(name.clone()),
        _ => None,
    };
    let [objects, active, nodes, collections] = value.list()? else {
        return None;
    };
    let names = |v: &Value| v.list()?.iter().map(name).collect::<Option<Arc<[Name]>>>();
    let picked = Picked {
        objects: names(objects)?,
        active: name(active),
        nodes: names(nodes)?,
        ..Picked::default()
    };
    Some((picked, names(collections)?))
}

/// A whole copy as it lies on disk: a sum over all that follows it, a line with what a scene file doesn't say, the file.
pub(crate) fn copy_text(scene: &Scene, version: u64, picked: &WholePick) -> String {
    let all = [
        ("version", Value::Int(version as i64)),
        ("numbers", scene.numbers()),
        ("picked", write_picked(picked)),
        ("parts", write_parts(&picked.0.parts)),
    ];
    let about = Value::Map(all.into_iter().map(|(n, v)| (n.into(), v)).collect()).write_short();
    let text = format!("{about}\n{}", scene.write());
    format!("{} {text}", blake3::hash(text.as_bytes()).to_hex())
}

/// A whole copy: the scene, its version and what was picked.
type Whole = (Scene, u64, WholePick);

fn read_copy(path: &Path) -> Result<Whole> {
    let text = String::from_utf8(fs::read(path)?)?;
    let (sum, text) = text.split_once(' ').ok_or_else(|| anyhow!("it is cut off"))?;
    ensure!(*blake3::hash(text.as_bytes()).to_hex() == *sum, "it is damaged");
    let (about, scene) = text.split_once('\n').ok_or_else(|| anyhow!("it is cut off"))?;
    let Value::Map(about) = Value::read(about)? else {
        bail!("it says nothing about itself")
    };
    let version = number(&about, "version").ok_or_else(|| anyhow!("it has no version"))?;
    let scene = Scene::read_as_it_is(scene)?.with_numbers(about.get("numbers").unwrap_or(&Value::Null))?;
    let mut picked = about.get("picked").and_then(read_picked).unwrap_or_default();
    picked.0.parts = about.get("parts").map(read_parts).unwrap_or_default();
    Ok((scene, version, picked))
}

/// The version a copy has, from its first line alone.
pub(crate) fn copy_version(folder: &Path, copy: u64) -> Option<u64> {
    let mut first = String::new();
    BufReader::new(File::open(folder.join(format!("copy-{copy}"))).ok()?)
        .read_line(&mut first)
        .ok()?;
    match Value::read(first.split_once(' ')?.1).ok()? {
        Value::Map(about) => number(&about, "version"),
        _ => None,
    }
}

/// The scene at one version, and what was picked there last.
pub(crate) struct Then {
    pub version: u64,
    pub scene: Scene,
    pub picked: WholePick,
}

pub(crate) struct Undoable {
    pub name: Name,
    pub who: Who,
    /// The state that undo, or redo, goes to.
    pub to: Then,
    pub bytes: usize,
}

/// A session read from its folder. Its versions are numbered as they were.
pub(crate) struct Back {
    pub folder: PathBuf,
    /// Held from now on: the session goes on where it ended.
    pub lock: File,
    pub found: Found,
    pub now: Then,
    /// The oldest first, and the next one first.
    pub undo: Vec<Undoable>,
    pub redo: Vec<Undoable>,
    pub marks: Vec<(Name, Then)>,
    /// Steps before the first are gone.
    pub dropped: bool,
    /// What could not be brought back, in words.
    pub short: Option<String>,
}

/// The newest scene from which the journals lead to where it ended. `copies` are those looked at, newest first.
fn begin(folder: &Path, found: &Found, copies: &mut Vec<Whole>) -> Result<Option<Whole>> {
    let leads = |from: u64| found.way(from, found.at).is_some();
    if let Some(i) = copies.iter().position(|c| leads(c.1)) {
        return Ok(Some(copies.swap_remove(i)));
    }
    if copies.is_empty() {
        for copy in numbered(folder, "copy-").into_iter().rev() {
            let Ok(copy) = read_copy(&folder.join(format!("copy-{copy}"))) else {
                continue;
            };
            if leads(copy.1) {
                return Ok(Some(copy));
            }
            copies.push(copy);
        }
    }
    let (Some(file), Some(stamp)) = (&found.file, &found.stamp) else {
        return Ok(None);
    };
    if !stamp.still(file).unwrap_or(false) || found.saved != found.first || !leads(found.first) {
        return Ok(None);
    }
    // It ended before its first copy was whole; the file it was opened from is the same thing. One saved since would not do:
    // read again, it has other numbers for its order than those the changes name.
    let scene = orrastra_scene::open(file, |_| Ok(()))?;
    Ok(Some((scene, found.saved, WholePick::default())))
}

/// Reads a session back: the newest whole copy that is sound, and from there along what the journals say. The last
/// numbers are how many steps to undo are wanted at most, and how many bytes they may hold.
pub(crate) fn bring_back(folder: &Path, [steps, most]: [usize; 2]) -> Result<Back> {
    ensure!(folder.is_dir(), "It is no longer there");
    let lock = lock(folder).ok_or_else(|| anyhow!("Another Orrastra has it open"))?;
    let _ = File::create(folder.join("tried"));
    let mut found = Found::read(folder, &numbered(folder, "journal-"));
    ensure!(
        found.format <= FORMAT,
        "It was made by a newer Orrastra. Open it with that one"
    );
    let mut copies = vec![];
    let mut start = begin(folder, &found, &mut copies)?;
    if start.is_none() {
        found.bridge(&copies.iter().map(|c| c.1).collect::<Vec<_>>());
        start = begin(folder, &found, &mut copies)?;
    }
    let mut only_copy = None;
    let start = match (start, copies.into_iter().next()) {
        (Some(start), _) => start,
        (None, Some(copy)) => {
            // the journals don't lead there: the copy is all there is
            (found.at, found.tip) = (copy.1, copy.1);
            only_copy = Some("Only a whole copy could be read. What was done after it was made is gone".to_owned());
            copy
        }
        _ => bail!("Nothing in it can be read any more"),
    };
    let (scene, version, picked) = start;
    found.picks.entry(version).or_insert(picked);
    let at = found.at;
    let mut now = found.go(folder, &scene, version, at).expect("the way was just seen");
    if let Some(files) = found.files.take() {
        now.set_top("files", files);
    }

    let mut undo = vec![];
    let mut bytes = 0;
    let (mut version, mut scene) = (at, now.clone());
    while let Some(step) = found.steps.get(&version)
        && (undo.is_empty() || undo.len() < steps && bytes < most)
    {
        let (name, who, own, after) = (step.name.clone(), step.who, step.bytes, step.after);
        scene = found.one(folder, &scene, version, false);
        version = after;
        bytes += own;
        undo.push(Undoable {
            name,
            who,
            to: found.then(version, scene.clone()),
            bytes: own,
        });
    }
    undo.reverse();
    let dropped = version != found.first;
    let mut redo = vec![];
    if let Some((down, up)) = found.way(at, found.tip).filter(|w| w.0.is_empty()) {
        debug_assert!(down.is_empty());
        let mut scene = now.clone();
        for version in up {
            scene = found.one(folder, &scene, version, true);
            let step = &found.steps[&version];
            redo.push(Undoable {
                name: step.name.clone(),
                who: step.who,
                bytes: step.bytes,
                to: found.then(version, scene.clone()),
            });
        }
    }
    let mut marks = vec![];
    for (name, version) in found.marks.clone() {
        if let Some(scene) = found.go(folder, &now, at, version) {
            marks.push((name, found.then(version, scene)));
        }
    }
    let mut now = found.then(at, now);
    let mut short = match found.lost {
        _ if only_copy.is_some() => only_copy,
        0 => None,
        1 => Some("One step could not be read and was left out. The rest is there".to_owned()),
        many => Some(format!(
            "{many} steps could not be read and were left out. The rest is there"
        )),
    };
    if found.format < FORMAT {
        now.scene = now.scene.brought_up()?;
        (undo, redo, marks) = (vec![], vec![], vec![]);
        short.get_or_insert("The scene is there. Its undo history was made by an older Orrastra and is not".into());
    }
    Ok(Back {
        folder: folder.into(),
        lock,
        now,
        undo,
        redo,
        marks,
        dropped,
        short,
        found,
    })
}

impl Found {
    fn then(&self, version: u64, scene: Scene) -> Then {
        Then {
            version,
            picked: self.picks.get(&version).cloned().unwrap_or_default(),
            scene,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
