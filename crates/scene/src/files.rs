// SPDX-License-Identifier: GPL-3.0-or-later
//! Scene files on disk. For jobs, never for the window's thread.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail, ensure};

use crate::data::{self, Data};
use crate::scene::{OLD_NAME, WRITER};
use crate::{FORMAT, Scene, Value, outside};

const BIGGEST: u64 = 2 << 30; // what the old app allowed

/// Opens a scene file. `goes_on` hears how far it is, from 0 to 1, and may end it with an error.
pub fn open(path: &Path, mut goes_on: impl FnMut(f32) -> Result<()>) -> Result<Scene> {
    let name = shown(path);
    outside::trust(&folder_of(path)); // the person chose it there
    let mut file = File::open(path).map_err(|e| in_words(e, &format!("{name} can't be opened")))?;
    let long = file.metadata().map_or(0, |m| m.len());
    ensure!(long <= BIGGEST, "{name} is too big for a scene");
    let mut text = Vec::with_capacity(long as usize);
    while (&mut file)
        .take(8 << 20)
        .read_to_end(&mut text)
        .map_err(|e| in_words(e, &format!("{name} can't be read")))?
        > 0
    {
        goes_on(0.4 * text.len() as f32 / long.max(1) as f32)?;
    }
    ensure!(
        text.iter().any(|b| !matches!(b, 0 | b' ' | b'\n' | b'\r')),
        "{name} is damaged: there is nothing in it"
    );
    let text =
        String::from_utf8(text).map_err(|_| anyhow!("{name} is damaged or not a scene: what is in it is no text"))?;
    let scene = Scene::read(&text).with_context(|| format!("{name} can't be opened"))?;
    drop(text);
    goes_on(0.7)?;
    let folder = folder_of(path);
    let scene = scene.beside(&folder).filled(&Data::open(&data::folder(path))?);
    goes_on(0.9)?;
    Ok(scene.settle(&folder))
}

/// How a scene is saved, besides where.
#[derive(Clone, Copy, Debug, Default)]
pub struct How<'a> {
    /// The file it was opened from. What lies beside that one comes along.
    pub from: Option<&'a Path>,
    /// How many of the files before are kept: `shot.orrastra1` is the last one, `shot.orrastra2` the one before that.
    pub older: usize,
}

/// Writes a scene, whole or not at all: wherever this is stopped, the file is the old one or the new one, with its data.
///
/// One that is not quite ours is kept for good, as `shot.format1.orrastra`. A scene of the old app is never written over: that
/// one goes on using it. For the same reason nothing new gets its ending.
///
/// Gives what is known of the outside files now, for the scene's `files`: the next save then has less to look at.
pub fn save(scene: &Scene, path: &Path, how: How) -> Result<Option<Value>> {
    let name = shown(path);
    let there = may_write(path)?;
    let not_saved = |e: anyhow::Error| match e.downcast::<io::Error>() {
        Ok(e) => in_words(e, &format!("{name} was not saved")),
        Err(e) => e.context(format!("{name} was not saved")),
    };
    outside::trust(&folder_of(path));
    sweep(path);
    step().map_err(not_saved)?;
    let known = scene.with_table();
    let (scene, big) = known.with_ways(&folder_of(path)).apart();
    let blocks: Vec<_> = big.iter().map(|(sum, text)| (*sum, text.as_bytes())).collect();
    // what is there now has to be there until the scene that names it is
    let _lock = if blocks.is_empty() {
        None
    } else {
        fs::create_dir_all(data::folder(path)).map_err(|e| not_saved(e.into()))?;
        data::lock(&data::folder(path)).map_err(not_saved)?
    };
    let blocks = data::missing(&data::folder(path), blocks).map_err(not_saved)?;
    let text = scene.write();
    let needed = text.len() + blocks.iter().map(|(_, text)| text.len() / 4).sum::<usize>();
    room(path, needed as u64).map_err(not_saved)?;
    data::write(&data::folder(path), &blocks).map_err(not_saved)?;
    step().map_err(not_saved)?;
    if let Some(from) = how.from
        && bricks(from) != bricks(path)
        && bricks(from).is_dir()
    {
        bring(&bricks(from), &bricks(path)).map_err(not_saved)?;
    }
    let fresh = write_beside(path, &mut text.as_bytes()).map_err(not_saved)?;
    let did = (|| {
        let mut older = None;
        if let Some(there) = &there {
            keep_original(path, there)?;
            older = Some(Older::keep(path, how.older)?);
        }
        let did = swap_in(&fresh, path);
        match older {
            Some(older) if did.is_err() => older.back(path),
            Some(older) => older.done(),
            None => {}
        }
        did
    })();
    if did.is_err() {
        let _ = fs::remove_file(&fresh);
    }
    did.map_err(not_saved)?;
    Ok(known.top("files").cloned())
}

/// Whether a file of ours may be written here, in place of what is there. Gives what that says about itself.
pub(crate) fn may_write(path: &Path) -> Result<Option<Header>> {
    let name = shown(path);
    if let Some(why) = refuses(&name) {
        bail!(why);
    }
    let there = header(path).with_context(|| format!("the old {name} can't be read, so nothing was saved"))?;
    ensure!(
        there.as_ref().is_none_or(|t| !t.old_app),
        "{name} belongs to the old app, and Orrastra never changes those. Save under another name, one that ends \
         in .orrastra"
    );
    ensure!(
        !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("orrun")),
        "{name} would look like a scene of the old app, which can't open it. Save under a name that ends in .orrastra"
    );
    ensure!(
        there.as_ref().is_none_or(|t| t.ours || t.version <= FORMAT),
        "{name} was saved by a newer Orrastra. This one keeps what it doesn't know, but can't be sure it still fits: save \
         under another name"
    );
    ensure!(
        !fs::metadata(path).is_ok_and(|m| m.permissions().readonly()),
        "{name} is marked as read only, so nothing was saved. Save under another name, or take the mark away"
    );
    Ok(there)
}

/// The kept files of before, the newest first.
pub fn older(path: &Path) -> Vec<PathBuf> {
    let (own, name) = (data::own_name(path), shown(path));
    let Ok(around) = fs::read_dir(folder_of(path)) else {
        return vec![];
    };
    let all = around.filter_map(|e| Some(e.ok()?.path()));
    let kept = all.filter(|p| shown(p) != name && data::is_name(&data::own_name(p), &own) && p.is_file());
    let when = |p: &PathBuf| fs::metadata(p).and_then(|m| m.modified()).ok();
    let mut kept: Vec<_> = kept.map(|p| (std::cmp::Reverse(when(&p)), p)).collect();
    kept.sort(); // of two from the same moment the lower number is the newer
    kept.into_iter().map(|(_, p)| p).collect()
}

/// The next free name in a row: `shot_004` after `shot_003`, and `shot_001` after `shot`.
pub fn next_name(path: &Path) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let text = stem.trim_end_matches(|c: char| c.is_ascii_digit());
    let digits = &stem[text.len()..];
    let (text, long) = match digits.len() {
        0 => (format!("{stem}_"), 3),
        long => (text.to_owned(), long),
    };
    let name = |n: u128| path.with_file_name(format!("{text}{n:0long$}.orrastra"));
    let mut n = digits.parse::<u128>().unwrap_or(0) + 1;
    while name(n).exists() {
        n += 1;
    }
    name(n)
}

pub(crate) fn shown(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

/// Its folder in full, as text.
pub(crate) fn folder_of(path: &Path) -> String {
    let full = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    full.parent().unwrap_or(&full).to_string_lossy().into_owned()
}

/// Names that Windows can't open again, though some ways of writing them seem to work.
pub(crate) fn refuses(name: &str) -> Option<String> {
    if let Some(c) = name.chars().find(|c| "<>:\"/\\|?*".contains(*c) || c.is_control()) {
        return Some(format!(
            "A file's name can't have {} in it",
            if c.is_control() { ' ' } else { c }
        ));
    }
    let first = name.split('.').next().unwrap_or_default().trim_end().to_uppercase();
    let device = ["CON", "PRN", "AUX", "NUL"].contains(&&*first)
        || first.len() == 4
            && (first.starts_with("COM") || first.starts_with("LPT"))
            && first.ends_with(|c: char| c.is_ascii_digit() && c != '0');
    if device {
        return Some(format!("Windows keeps the name {first} for itself. Choose another one"));
    }
    name.ends_with(['.', ' '])
        .then(|| "Windows can't keep a name that ends in a dot or a space. Choose another one".into())
}

/// What went wrong with a file, with what to do about it.
pub(crate) fn in_words(e: io::Error, what: &str) -> anyhow::Error {
    let why = match e.kind() {
        io::ErrorKind::NotFound => "It is not there any more, or its folder isn't".into(),
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => "The disk is full. Make room and try again".into(),
        io::ErrorKind::ReadOnlyFilesystem => "That disk can only be read. Choose another place".into(),
        // what Windows says of files that a sync tool keeps elsewhere
        _ if cfg!(windows) && matches!(e.raw_os_error(), Some(358..=404 | 426)) => {
            "It is kept online only, and can't be fetched now. Check the connection and try again".into()
        }
        _ if is_held(&e) => {
            "Another program has it open, or it may not be changed. Try again, or save under another name".into()
        }
        _ => format!("The disk or the network said: {e}"),
    };
    anyhow::anyhow!("{what}. {why}")
}

/// Fails when the disk clearly has no room for this many bytes. Better said before than halfway.
pub(crate) fn room(path: &Path, needed: u64) -> Result<()> {
    let free = orrastra_store::drive(Path::new(&folder_of(path))).map_or(u64::MAX, |d| d.free); // some shares don't say
    let mb = |bytes: u64| bytes.div_ceil(1 << 20);
    ensure!(
        needed <= free,
        "The disk is full: this needs {} MB, and {} MB are free. Make room and try again",
        mb(needed),
        mb(free)
    );
    Ok(())
}

/// Whether a file is only a name so far, and reading it would fetch it from OneDrive or the like.
pub(crate) fn is_away(about: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const OFFLINE_OR_RECALL: u32 = 0x1000 | 0x4_0000 | 0x40_0000;
        about.file_attributes() & OFFLINE_OR_RECALL != 0
    }
    #[cfg(not(windows))]
    {
        let _ = about;
        false
    }
}

/// Whether another program may just have the file for a moment, such as a virus scanner or a backup.
fn is_held(e: &io::Error) -> bool {
    // on Windows: shared with nobody, and a part of it locked
    e.kind() == io::ErrorKind::PermissionDenied || cfg!(windows) && matches!(e.raw_os_error(), Some(32 | 33))
}

/// The folder of sculpted shapes beside a scene of the old app. Kept copies such as `shot.orrun67` share the one of `shot.orrun`.
pub(crate) fn bricks(path: &Path) -> PathBuf {
    path.with_file_name(format!("{}.bricks", data::own_name(path)))
}

/// Copies the files that are not there yet. They are named by what is in them, so one that is there is the same.
fn bring(from: &Path, to: &Path) -> Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let there = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            bring(&entry.path(), &there)?;
        } else if !there.exists() {
            write_whole(&there, &mut File::open(entry.path())?)?;
        }
    }
    Ok(())
}

/// Copies a file that someone else saved and that is about to be replaced to `shot (theirs).orrastra`, with the data beside it.
/// `beside` is told the new name and brings what else belongs there; the file itself comes last.
pub fn keep_theirs(path: &Path, beside: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    let part = |p: Option<&std::ffi::OsStr>| p.unwrap_or_default().to_string_lossy().into_owned();
    let (stem, ending) = (part(path.file_stem()), part(path.extension()));
    let name = |i| match i {
        1 => format!("{stem} (theirs).{ending}"),
        _ => format!("{stem} (theirs {i}).{ending}"),
    };
    let free = (1..).map(|i| path.with_file_name(name(i))).find(|p| !p.exists());
    let free = free.expect("one is free");
    let (from, to) = (data::folder(path), data::folder(&free));
    // no clean-up may take a pack away on the way
    let _lock = from.is_dir().then(|| data::lock(&from)).transpose()?;
    if from.is_dir() {
        fs::create_dir_all(&to)?;
        for entry in fs::read_dir(&from)? {
            let entry = entry?;
            let (pack, there) = (entry.path(), to.join(entry.file_name()));
            // a pack is never written again, so two names for one do, and cost no room
            if pack.extension().is_some_and(|e| e == "pack") && !there.exists() && fs::hard_link(&pack, &there).is_err()
            {
                write_whole(&there, &mut File::open(&pack)?)?;
            }
        }
    }
    if bricks(path).is_dir() {
        bring(&bricks(path), &bricks(&free))?;
    }
    beside(&free)?;
    write_whole(&free, &mut File::open(path)?)
}

/// What a file says about itself.
pub(crate) struct Header {
    version: i64,
    /// Written by an Orrastra that knows no more than this one.
    ours: bool,
    old_app: bool,
}

fn header(path: &Path) -> Result<Option<Header>> {
    let mut start = vec![];
    match File::open(path) {
        Ok(file) => file.take(4096).read_to_end(&mut start)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let start = String::from_utf8_lossy(&start);
    let header = start.split_once("\"format\"").and_then(|(_, rest)| {
        let rest = &rest[rest.find('{')?..];
        Value::read(&rest[..=rest.find('}')?]).ok()
    });
    let Some(Value::Map(header)) = header else {
        return Ok(Some(Header {
            version: FORMAT,
            ours: false,
            old_app: path.extension().is_some_and(|e| e == "orrun"),
        }));
    };
    let version = header.get("version").and_then(Value::number);
    let version = version.map_or(FORMAT, |v| v as i64);
    let app = header.text("app").map_or("", |a| &**a);
    let ours = app == *WRITER || version == FORMAT && app.starts_with("orrastra ");
    let old_app = header.text("name").is_some_and(|n| &**n == OLD_NAME);
    Ok(Some(Header { version, ours, old_app }))
}

/// Copies the file that is about to be replaced, unless Orrastra wrote it.
fn keep_original(path: &Path, there: &Header) -> Result<()> {
    if there.ours {
        return Ok(());
    }
    let stem = data::own_name(path);
    let stem = stem.strip_suffix(".orrastra").unwrap_or(&stem);
    let name = |n: u64| match n {
        1 => format!("{stem}.format{}.orrastra", there.version),
        _ => format!("{stem}.format{}-{n}.orrastra", there.version),
    };
    let kept = (1..).map(|n| path.with_file_name(name(n))).find(|p| !p.exists());
    write_whole(&kept.expect("one is free"), &mut File::open(path)?)
}

/// The kept files, moved on by one to make room for the one that is about to be replaced. At every moment all of them are there
/// under some name, and a save that fails puts them back.
struct Older {
    /// The numbers that were moved on by one, the highest first.
    moved: Vec<usize>,
    /// The file as it is now has the first number too.
    made: bool,
    /// The one that goes once the save is done, and its number.
    last: Option<(PathBuf, usize)>,
}

impl Older {
    fn keep(path: &Path, many: usize) -> Result<Older> {
        let mut older = Older {
            moved: vec![],
            made: false,
            last: None,
        };
        if many > 0
            && let Err(e) = older.make_room(path, many)
        {
            older.back(path);
            return Err(e);
        }
        Ok(older)
    }

    fn make_room(&mut self, path: &Path, many: usize) -> Result<()> {
        // those behind a gap can stay where they are
        let first = (1..=many).find(|n| !kept(path, *n).exists()).unwrap_or(many);
        if kept(path, first).exists() {
            self.last = Some((link(&kept(path, first), &aside(path, 1))?, first));
        }
        for n in (1..first).rev() {
            step()?;
            fs::rename(kept(path, n), kept(path, n + 1))?;
            self.moved.push(n);
        }
        step()?;
        let now = link(path, &aside(path, 2))?;
        step()?;
        fs::rename(now, kept(path, 1))?;
        self.made = true;
        step()
    }

    /// As it was. Nothing more can be done where that fails: the files are there, one number on.
    fn back(self, path: &Path) {
        let _ = fs::remove_file(aside(path, 2));
        if self.made && self.last.as_ref().is_none_or(|(_, n)| *n > 1) {
            let _ = fs::remove_file(kept(path, 1));
        }
        for n in self.moved.into_iter().rev() {
            let _ = fs::rename(kept(path, n + 1), kept(path, n));
        }
        if let Some((last, n)) = self.last {
            let _ = fs::rename(&last, kept(path, n));
            let _ = fs::remove_file(last); // still there when both names were one file
        }
    }

    fn done(self) {
        self.last.into_iter().for_each(|(last, _)| drop(fs::remove_file(last)));
    }
}

fn kept(path: &Path, number: usize) -> PathBuf {
    path.with_file_name(format!("{}{number}", shown(path)))
}

/// A name beside a file that [`sweep`] knows.
fn aside(path: &Path, number: u32) -> PathBuf {
    path.with_file_name(format!(".{}.{number}0{}", shown(path), std::process::id()))
}

/// The same file under another name, or a copy where a disk has no links.
fn link(from: &Path, to: &Path) -> Result<PathBuf> {
    let _ = fs::remove_file(to); // from a save that was killed
    fs::hard_link(from, to).or_else(|_| fs::copy(from, to).map(drop))?;
    Ok(to.to_owned())
}

/// Writes beside the place, then moves it there, so a crash or a full disk never leaves half a file.
pub fn write_whole(path: &Path, what: &mut impl Read) -> Result<()> {
    let fresh = write_beside(path, what)?;
    let did = swap_in(&fresh, path);
    if did.is_err() {
        let _ = fs::remove_file(&fresh);
    }
    did
}

/// Writes all of it to a file of its own beside the place, and forces it to the disk.
pub(crate) fn write_beside(path: &Path, what: &mut impl Read) -> Result<PathBuf> {
    let fresh = path.with_file_name(format!(".{}.{}", shown(path), std::process::id()));
    let did = (|| {
        step()?;
        let mut file = File::create(&fresh)?;
        step()?;
        io::copy(what, &mut file)?;
        file.sync_all()?;
        step()
    })();
    if did.is_err() {
        let _ = fs::remove_file(&fresh);
    }
    did.map(|()| fresh)
}

pub(crate) fn swap_in(fresh: &Path, path: &Path) -> Result<()> {
    let mut tries = 0;
    while let Err(e) = fs::rename(fresh, path) {
        tries += 1;
        if tries == 10 || !is_held(&e) {
            return Err(e.into());
        }
        std::thread::sleep(Duration::from_millis(50 * tries));
    }
    step()?;
    #[cfg(unix)] // so the new name itself is on the disk too
    if let Ok(folder) = File::open(folder_of(path)) {
        let _ = folder.sync_all();
    }
    Ok(())
}

/// Removes what a save left behind that was killed on its way.
fn sweep(path: &Path) {
    let begin = format!(".{}.", shown(path));
    let old = |p: &Path| {
        let when = fs::metadata(p).and_then(|m| m.modified()).ok();
        when.and_then(|w| w.elapsed().ok())
            .is_some_and(|since| since > Duration::from_secs(600)) // another may be at it
    };
    let left = |p: &Path| {
        shown(p)
            .strip_prefix(&begin)
            .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
    };
    let part = |p: &Path| p.extension().is_some_and(|e| e == "part");
    let list = |folder: PathBuf| {
        fs::read_dir(folder)
            .into_iter()
            .flatten()
            .filter_map(|e| Some(e.ok()?.path()))
    };
    let all = list(folder_of(path).into()).filter(|p| left(p));
    for file in all
        .chain(list(data::folder(path)).filter(|p| part(p)))
        .filter(|p| old(p))
    {
        let _ = fs::remove_file(file);
    }
}

/// Stands where a save can be stopped. Tests stop it there.
#[cfg(not(test))]
fn step() -> Result<()> {
    Ok(())
}

#[cfg(test)]
use tests::step;

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::Node;

    thread_local! {
        /// How many steps go well, and whether the one after that kills the save or is an error of the disk.
        static LEFT: Cell<(usize, bool)> = const { Cell::new((usize::MAX, false)) };
    }

    pub fn step() -> Result<()> {
        let (left, kills) = LEFT.get();
        LEFT.set((left.saturating_sub(1), kills));
        match (left, kills) {
            (0, true) => std::panic::panic_any("killed"),
            (0, false) => Err(io::Error::from(io::ErrorKind::StorageFull).into()),
            _ => Ok(()),
        }
    }

    fn scene(big: char) -> Scene {
        let mut scene = Scene::new();
        let text: String = std::iter::repeat_n(big, 100_000).collect();
        let settings = [("strokes".into(), text.as_str().into())].into_iter().collect();
        scene.set_node("a", Node::new("field_box", settings, [0.0; 2]));
        scene
    }

    /// Stopped or refused by the disk at any step, a save leaves the old scene or the new one, with all its data, and the copies
    /// of before.
    #[test]
    fn a_save_that_is_stopped_leaves_a_whole_scene() {
        // it is killed many times, which needs no word
        std::panic::set_hook(Box::new(|p| {
            if p.payload_as_str() != Some("killed") {
                eprintln!("{p}")
            }
        }));
        for (kills, older_ones) in [(true, 2), (false, 2), (true, 1), (false, 1)] {
            let how = How {
                from: None,
                older: older_ones,
            };
            for stop in 0.. {
                let folder = tempfile::tempdir().unwrap();
                let path = folder.path().join("shot.orrastra");
                let all = ['1', '2', '3', '4'].map(scene);
                all[..3].iter().for_each(|s| drop(save(s, &path, how).unwrap()));
                LEFT.set((stop, kills));
                let did = std::panic::catch_unwind(|| save(&all[3], &path, how).map(drop));
                LEFT.set((usize::MAX, false));
                let went_well = matches!(did, Ok(Ok(())));
                if let Ok(Err(e)) = &did {
                    assert!(format!("{e:#}").contains("The disk is full"), "{e:#}");
                }
                let read = |p: &Path| {
                    let scene = open(p, |_| Ok(())).unwrap();
                    scene
                        .nodes()
                        .get("a")
                        .unwrap()
                        .setting("strokes")
                        .and_then(Value::text)
                        .unwrap()
                        .chars()
                        .next()
                };
                let now = read(&path);
                assert!(
                    now == Some('4') || !went_well && now == Some('3'),
                    "step {stop}: {now:?}"
                );
                let kept: Vec<_> = older(&path).iter().map(|p| read(p)).collect();
                let before = if went_well { '3' } else { '2' };
                // killed right before the new one is there, the only kept one can be the same as the file
                let same = kills && older_ones == 1 && kept == [Some('3')];
                assert!(kept.contains(&Some(before)) || same, "step {stop}: {kept:?}");
                if !went_well && !kills {
                    let right = [Some('2'), Some('1')];
                    assert_eq!(kept, right[..older_ones], "step {stop}: as it was");
                }
                save(&all[3], &path, how).unwrap();
                assert_eq!(read(&path), Some('4'), "and it can be saved again");
                if went_well {
                    assert!(stop > 8, "it was stopped at every step");
                    break;
                }
            }
        }
    }
}
