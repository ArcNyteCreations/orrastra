// SPDX-License-Identifier: GPL-3.0-or-later
//! A scene with everything it uses in one file, to send or to put away. It is a zip file with a folder in it: the scene, its big
//! data and a copy of every outside file. Opening it unpacks that folder beside it.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use orrastra_store::PackFile;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::files::{bricks, folder_of, in_words, may_write, refuses, room, shown, swap_in, write_whole};
use crate::outside::{self, Looker, Print, file_name, is_row};
use crate::{Map, Name, Scene, User, Value, data};

/// These are small already. Pressing them again takes long and wins nothing.
const PRESSED: [&str; 18] = [
    "pack", "png", "jpg", "jpeg", "webp", "exr", "mp4", "mov", "mkv", "webm", "mp3", "ogg", "flac", "m4a", "zip",
    "usdz", "vdb", "orrastra",
];

/// Whether a file is a scene packed into one file.
pub fn is_packed(path: &Path) -> bool {
    let mut start = [0; 4];
    File::open(path).and_then(|mut f| f.read_exact(&mut start)).is_ok() && start == *b"PK\x03\x04"
}

/// The settings that name a picture, a shape, a font or a sound to read. Not those for texts and tables: anything private can be
/// one.
const READS: [(&str, &str); 27] = [
    ("camera_lens", "distortion_map"),
    ("feather_trace", "image"),
    ("field_import", "path"),
    ("field_texture_displace", "image"),
    ("file_geometry", "path"),
    ("file_shape", "file"),
    ("light", "ies_file"),
    ("light", "pattern_image"),
    ("linked_scene", "path"),
    ("photo_match", "picture"),
    ("scan_skin_import", "path"),
    ("terrain_image", "path"),
    ("terrain_mask", "path"),
    ("terrain_place", "path"),
    ("sky", "background_image"),
    ("sky", "image"),
    ("tex_image", "image"),
    ("text_shape", "font"),
    ("text_shape", "bold_font"),
    ("text_shape", "italic_font"),
    ("text_shape", "both_font"),
    ("value_ies", "file"),
    ("value_image", "image"),
    ("value_sound", "file"),
    ("volume_import", "file"),
    ("window", "font"),
    ("window_text", "font"),
];
/// Whether a setting of a type of node names a file that it reads.
pub fn names_a_file(kind: &str, setting: &str) -> bool {
    READS.contains(&(kind, setting))
}

/// What such a setting can read.
const READ: [&str; 32] = [
    "png", "jpg", "jpeg", "webp", "bmp", "hdr", "exr", "tif", "tiff", "tga", "ply", "stl", "obj", "usd", "usda",
    "usdc", "usdz", "abc", "gltf", "glb", "fbx", "wav", "mp3", "ogg", "flac", "ttf", "otf", "ttc", "woff", "ies",
    "vdb", "dds",
];

/// An outside file that is there, for whoever decides whether it comes along. Someone else may have made the scene, and it can
/// name any file of this computer.
#[derive(Clone, Debug, PartialEq)]
pub struct Along {
    pub path: Name,
    pub size: u64,
    /// It lies in the scene's folder.
    pub beside: bool,
    /// A setting that is there for such files names it. Otherwise it is only a text that looks like a path.
    pub read: bool,
}

impl Along {
    /// Whether it comes along without a word from the person.
    pub fn is_sure(&self) -> bool {
        self.beside && self.read
    }
}

/// Whether what lies at this path is really in this folder, and is what its name says: a link can lead anywhere.
fn leads(path: &Path, home: Option<&Path>, scene: bool) -> (bool, bool) {
    let Ok(there) = path.canonicalize() else {
        return (false, false);
    };
    let beside = home.is_some_and(|h| there.starts_with(h));
    (beside, can_be_read(&there.to_string_lossy(), scene))
}

fn can_be_read(path: &str, scene: bool) -> bool {
    let ending = file_name(path).rsplit('.').next().unwrap_or_default().to_lowercase();
    if scene {
        is_scene(path)
    } else {
        READ.contains(&&*ending)
    }
}

fn is_scene(path: &str) -> bool {
    let path = path.to_lowercase();
    [".orrastra", ".orrun"].iter().any(|ending| path.ends_with(ending))
}

/// Hears of a scene, then of every other scene that is linked in it, or in one of those, with its path. Only one of them is in
/// memory at a time. Goes only into those that `may`, and leaves out what can't be opened.
fn each_scene(
    scene: &Scene,
    may: impl Fn(&str) -> bool,
    mut hears: impl FnMut(&Scene, Option<&Name>, BTreeMap<Name, Vec<User>>) -> Result<()>,
) -> Result<()> {
    let (mut known, mut next, mut looker) = (HashSet::new(), vec![], Looker::default());
    let mut one = |scene: &Scene, path: Option<&Name>, next: &mut Vec<Name>| {
        let named = scene.outside();
        let more = named.keys().filter(|path| is_scene(path) && may(path));
        next.extend(more.filter(|path| known.insert(Name::clone(path))).cloned());
        hears(scene, path, named)
    };
    one(scene, None, &mut next)?;
    while let Some(path) = next.pop() {
        let linked = looker.find(&path).and_then(|file| crate::open(&file, |_| Ok(())).ok());
        if let Some(linked) = linked {
            one(&linked, Some(&path), &mut next)?;
        }
    }
    Ok(())
}

/// The outside files that are there now, also those of the scenes linked in it. `from` is the scene's own file.
pub fn along(scene: &Scene, from: Option<&Path>) -> Vec<Along> {
    let home = from.map(folder_of);
    let (mut read, mut all) = (HashSet::new(), BTreeSet::new());
    let gathered = each_scene(
        scene,
        |_| true,
        |scene, _, named| {
            for (_, node) in scene.nodes().iter() {
                let its = READS.iter().filter(|(k, _)| *node.kind == **k);
                let its = its.filter_map(|(k, setting)| Some((k, node.all().map("params")?.text(setting)?)));
                let its = its.filter(|(k, path)| can_be_read(path, *k == &"linked_scene"));
                read.extend(its.map(|(_, path)| path.clone()));
            }
            all.extend(named.into_keys());
            Ok(())
        },
    );
    gathered.expect("nothing here fails");
    let beside = |path: &str| {
        let steps_out = path.split(['/', '\\']).any(|part| part == "..");
        !steps_out && home.as_ref().is_some_and(|h| Path::new(path).starts_with(h))
    };
    let real = home.as_ref().and_then(|h| Path::new(h).canonicalize().ok());
    let mut looker = Looker::default();
    let one = |path: Name| {
        let found = files_of(&mut looker, &path);
        let leads: Vec<_> = found
            .iter()
            .map(|p| leads(p, real.as_deref(), is_scene(&path)))
            .collect();
        let size = found.iter().map(|p| long(p) + beside_it(p)).sum();
        (!found.is_empty()).then(|| Along {
            size,
            beside: beside(&path) && leads.iter().all(|l| l.0),
            read: read.contains(&path) && leads.iter().all(|l| l.1),
            path,
        })
    };
    all.into_iter().filter_map(one).collect()
}

/// How large the data beside a file is, when it is a scene.
fn beside_it(path: &Path) -> u64 {
    if !is_scene(&path.to_string_lossy()) {
        return 0;
    }
    let mut parts = vec![];
    for folder in [data::folder(path), bricks(path)] {
        if folder.is_dir() {
            let _ = below(&folder, "", &mut parts); // only a number for the person
        }
    }
    parts.iter().map(|(_, p)| long(p)).sum()
}

/// The file, or all of a row of numbered ones.
fn files_of(looker: &mut Looker, path: &str) -> Vec<PathBuf> {
    match is_row(path) {
        true => outside::row(path),
        false => looker.find(path).into_iter().collect(),
    }
}

fn long(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |m| m.len())
}

/// What is not in the packed file.
#[derive(Debug, Default, PartialEq)]
pub struct Without {
    /// Those that are not there, and linked scenes that can't be opened.
    pub missing: Vec<Name>,
    /// Those that nobody said may come along.
    pub left: Vec<Name>,
}

/// Writes the scene with all it uses into one file. Of the outside files only those come along that are in `may`, and when nobody
/// was asked those that [are sure](Along::is_sure). `from` is the scene's own file, with sculpted shapes beside it. `goes_on` hears how far it is, and may end
/// it.
pub fn pack(
    scene: &Scene,
    from: Option<&Path>,
    to: &Path,
    may: Option<&[Name]>,
    goes_on: impl FnMut(f32) -> Result<()>,
) -> Result<Without> {
    let there = may_write(to)?;
    ensure!(
        there.is_none() || is_packed(to),
        "{} is a scene, and packing would replace it. Give the packed one another name",
        shown(to)
    );
    ensure!(
        from.is_none_or(|f| std::path::absolute(f).ok() != std::path::absolute(to).ok()),
        "That is the scene's own file. Give the packed one another name"
    );
    let fresh = to.with_file_name(format!(".{}.{}", shown(to), std::process::id()));
    let big = fresh.with_extension("pack");
    let did = write(scene, from, &fresh, &big, may, goes_on);
    let did = did.and_then(|without| swap_in(&fresh, to).map(|()| without));
    let _ = fs::remove_file(&big);
    did.map_err(|e| {
        let _ = fs::remove_file(&fresh);
        let what = format!("{} was not written", shown(to));
        match e.downcast::<io::Error>() {
            Ok(e) => in_words(e, &what),
            Err(e) => e.context(what),
        }
    })
}

/// What goes into the file, by its place there.
type Parts = Vec<(String, PathBuf)>;

fn write(
    scene: &Scene,
    from: Option<&Path>,
    fresh: &Path,
    big: &Path,
    may: Option<&[Name]>,
    mut goes_on: impl FnMut(f32) -> Result<()>,
) -> Result<Without> {
    // the folder and the scene in it are called like the scene, and nothing says where they were
    let own = from.map_or("scene.orrastra".into(), data::own_name);
    let stem = own.trim_end_matches(".orrun").trim_end_matches(".orrastra").to_owned();
    let not = along(scene, from)
        .into_iter()
        .filter(|a| !may.map_or(a.is_sure(), |m| m.contains(&a.path)));
    let mut without = Without {
        missing: vec![],
        left: not.map(|a| a.path).collect(),
    };
    let laid = Laid::of(scene, &stem, &mut without)?;

    let mut file = Packing {
        file: ZipWriter::new(BufWriter::new(File::create(fresh)?)),
        stem: stem.clone(),
        big,
    };
    let sizes = laid.parts.iter().map(|(_, p)| long(p));
    let all: u64 = sizes.chain(laid.scenes.iter().map(|(_, p)| beside_it(p))).sum();
    room(fresh, all / 2)?;
    let mut done = 0;
    let mut goes_on = |more: u64| {
        done += more;
        goes_on((done as f32 / all.max(1) as f32).min(1.0))
    };
    file.scene(&laid, scene, &format!("{stem}.orrastra"), from, &mut goes_on)?;
    for (place, path) in &laid.parts {
        file.copy(place, path, &mut goes_on)?;
    }
    for (place, path) in &laid.scenes {
        let linked = crate::open(path, |_| Ok(()))?;
        file.scene(&laid, &linked, place, Some(path), &mut goes_on)?;
    }
    let file = file.file.finish()?.into_inner().map_err(|e| e.into_error())?;
    file.sync_all()?;
    Ok(without)
}

/// A packed file while it is written.
struct Packing<'a> {
    file: ZipWriter<BufWriter<File>>,
    stem: String,
    /// Where big data is gathered before it goes in.
    big: &'a Path,
}

impl Packing<'_> {
    /// A scene with its paths as they will lie, its big data and its sculpted shapes. `place` is where it goes, `from` where it is.
    fn scene(
        &mut self,
        laid: &Laid,
        scene: &Scene,
        place: &str,
        from: Option<&Path>,
        goes_on: &mut impl FnMut(u64) -> Result<()>,
    ) -> Result<()> {
        let (scene, blocks) = laid.scene(scene, place).apart();
        let how = SimpleFileOptions::default().compression_level(Some(1));
        self.file
            .start_file(format!("{}/{place}", self.stem), how.large_file(true))?;
        self.file.write_all(scene.write().as_bytes())?;
        if !blocks.is_empty() {
            let _ = fs::remove_file(self.big); // that of the scene before
            PackFile::write(self.big, blocks.iter().map(|(sum, text)| Ok((*sum, text.as_bytes()))))?;
            self.copy(&format!("{place}.data/1.pack"), self.big, goes_on)?;
        }
        if let Some(bricks) = from.map(bricks).filter(|b| b.is_dir()) {
            let mut parts = Parts::new();
            below(&bricks, &format!("{place}.bricks"), &mut parts)?;
            for (place, path) in &parts {
                self.copy(place, path, goes_on)?;
            }
        }
        Ok(())
    }

    fn copy(&mut self, place: &str, path: &Path, goes_on: &mut impl FnMut(u64) -> Result<()>) -> Result<()> {
        let ending = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        let how = SimpleFileOptions::default().large_file(long(path) >> 31 > 0);
        let how = match PRESSED.contains(&&*ending) {
            true => how
                .compression_method(CompressionMethod::Stored)
                .compression_level(None),
            false => how.compression_level(Some(1)),
        };
        self.file.start_file(format!("{}/{place}", self.stem), how)?;
        let mut what = File::open(path).with_context(|| format!("{} can't be read", shown(path)))?;
        let mut piece = vec![0; 1 << 20];
        loop {
            let some = what.read(&mut piece)?;
            if some == 0 {
                return Ok(());
            }
            self.file.write_all(&piece[..some])?;
            goes_on(some as u64)?;
        }
    }
}

/// Where the outside files of a scene, and of those linked in it, will lie beside it.
struct Laid {
    parts: Parts,
    /// The linked scenes among them. They have paths of their own to change.
    scenes: Parts,
    /// The new path of each, and the way there from the scene. A file that stays out has that too, and nothing is said of it.
    new: HashMap<Name, Name>,
    ways: HashMap<Name, (String, bool)>,
}

impl Laid {
    fn of(scene: &Scene, stem: &str, without: &mut Without) -> Result<Laid> {
        let (mut all, mut opens) = (BTreeSet::new(), HashSet::new());
        let may = |path: &str| !without.left.iter().any(|left| **left == *path);
        each_scene(scene, may, |_, path, named| {
            all.extend(named.into_keys());
            opens.extend(path.cloned());
            Ok(())
        })?;
        let mut looker = Looker::default();
        // files that were side by side stay so
        let (mut folders, mut many): (BTreeMap<String, usize>, usize) = (BTreeMap::new(), 0);
        // on Windows `Oak.png` and `oak.png` are one place
        let mut taken: HashMap<String, PathBuf> = HashMap::new();
        let mut laid = Laid {
            parts: vec![],
            scenes: vec![],
            new: HashMap::new(),
            ways: HashMap::new(),
        };
        for path in all {
            let mut number = *folders.entry(outside::folder_of(&path).to_owned()).or_insert_with(|| {
                many += 1;
                many
            });
            let leave = without.left.contains(&path);
            let linked = opens.contains(&path);
            // one that can't be opened would take the paths of this computer along
            let stays = leave || is_scene(&path) && !linked;
            let found = if stays { vec![] } else { files_of(&mut looker, &path) };
            if found.is_empty() && !leave {
                without.missing.push(path.clone());
            }
            // a scene of the old app is one of ours from then on
            let named = |name: &str| match name.strip_suffix(".orrun") {
                Some(stem) if linked => format!("{stem}.orrastra"),
                _ => name.to_owned(),
            };
            let place = |number: usize, p: &Path| format!("files/{number}/{}", named(&shown(p)));
            let low = |number, p: &Path| place(number, p).to_lowercase();
            if found.iter().any(|p| taken.get(&low(number, p)).is_some_and(|t| t != p)) {
                many += 1;
                number = many;
            }
            taken.extend(found.iter().map(|p| (low(number, p), p.clone())));
            let list = if linked { &mut laid.scenes } else { &mut laid.parts };
            list.extend(found.into_iter().map(|p| (place(number, &p), p)));
            let way = format!("files/{number}/{}", named(file_name(&path)));
            let there = Name::from(format!("/{stem}/{way}"));
            laid.ways.insert(there.clone(), (way, leave));
            laid.new.insert(path, there);
        }
        for list in [&mut laid.parts, &mut laid.scenes] {
            list.sort();
            list.dedup();
        }
        Ok(laid)
    }

    /// The scene with its outside files as they will lie, when it lies at this place itself.
    fn scene(&self, scene: &Scene, place: &str) -> Scene {
        let up = "../".repeat(place.matches('/').count());
        let mut scene = scene.with_table().with_paths(&self.new);
        if let Some(Value::Map(table)) = scene.top("files").cloned() {
            let beside = |(path, about): (&Name, &Value)| {
                let mut about = about.map().cloned().unwrap_or_default();
                let (way, leave) = self
                    .ways
                    .get(path)
                    .map_or((String::new(), false), |(way, leave)| (format!("{up}{way}"), *leave));
                if leave {
                    about = Map::default(); // nor what is known of it
                }
                about.set("beside", (*way).into());
                (path.clone(), Value::Map(about))
            };
            scene.set_top("files", Value::Map(table.iter().map(beside).collect()));
        }
        // where renders went is a place on this computer, and none of the other person's
        if let Some(Value::Map(render)) = scene.top("render").cloned()
            && let Some(output) = render.text("output").filter(|o| outside::is_full(o))
        {
            let output = format!("renders/{}", file_name(output));
            let mut render: Map = render.clone();
            render.set("output", output.as_str().into());
            scene.set_top("render", Value::Map(render));
        }
        scene
    }
}

fn below(folder: &Path, place: &str, parts: &mut Parts) -> Result<()> {
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        let place = format!("{place}/{}", shown(&path));
        if path.is_dir() {
            below(&path, &place, parts)?;
        } else {
            parts.push((place, path));
        }
    }
    Ok(())
}

/// Opens a scene file of either kind. One that is packed is unpacked first; the path is the scene's own then.
pub fn open_any(path: &Path, mut goes_on: impl FnMut(f32) -> Result<()>) -> Result<(Scene, PathBuf)> {
    let path = match is_packed(path) {
        true => unpack(path, &mut goes_on)?,
        false => path.to_owned(),
    };
    Ok((crate::open(&path, goes_on)?, path))
}

/// Unpacks such a file into a new folder beside it, whole or not at all, and gives the scene in there.
pub fn unpack(path: &Path, mut goes_on: impl FnMut(f32) -> Result<()>) -> Result<PathBuf> {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let name = |n: usize| match n {
        1 => format!("{stem}"),
        _ => format!("{stem} {n}"),
    };
    let to = (1..).map(|n| path.with_file_name(name(n))).find(|p| !p.exists());
    let to = to.expect("one is free");
    let fresh = path.with_file_name(format!(".{}.{}", shown(&to), std::process::id()));
    let did = take_out(path, &fresh, &mut goes_on).and_then(|scene| {
        fs::rename(&fresh, &to)?;
        Ok(to.join(scene))
    });
    did.map_err(|e| {
        let _ = fs::remove_dir_all(&fresh);
        let what = format!("{} can't be unpacked in {}", shown(path), folder_of(path));
        match e.downcast::<io::Error>() {
            Ok(e) => in_words(e, &what),
            Err(e) => e.context(what),
        }
    })
}

/// Gives the name of the scene.
fn take_out(path: &Path, to: &Path, goes_on: &mut impl FnMut(f32) -> Result<()>) -> Result<String> {
    let mut all = ZipArchive::new(File::open(path)?).context("it is damaged or not a scene")?;
    let mut name = None;
    let many = all.len();
    // a small file can say it holds more than any disk; what it says is checked against what comes out
    let mut needed = 0u64;
    for i in 0..many {
        needed = needed.saturating_add(all.by_index_raw(i)?.size());
    }
    room(to, needed)?;
    fs::create_dir(to)?;
    for i in 0..many {
        goes_on(i as f32 / many as f32)?;
        let mut one = all.by_index(i)?;
        if one.is_dir() {
            continue;
        }
        // someone else made it: nothing in it may land anywhere but in the new folder
        let place = one.name()?.into_owned();
        let parts: Vec<&str> = place.split('/').skip(1).collect();
        ensure!(
            !parts.is_empty()
                && parts
                    .iter()
                    .all(|p| !p.is_empty() && *p != ".." && refuses(p).is_none()),
            "it holds a file with a name that isn't safe: {place}"
        );
        if name.is_none() && parts.len() == 1 && parts[0].ends_with(".orrastra") {
            name = Some(parts[0].to_owned());
        }
        let there = parts.iter().fold(to.to_owned(), |p, part| p.join(part));
        fs::create_dir_all(there.parent().expect("it is in a folder"))?;
        ensure!(!there.exists(), "it holds {place} twice");
        let size = one.size();
        let came = io::copy(&mut (&mut one).take(size.saturating_add(1)), &mut File::create(there)?)?;
        ensure!(came == size, "it is damaged: {place} is not as big as it says");
    }
    name.context("there is no scene in it")
}

/// Copies those outside files that the person `may` and that are not in the scene's folder into `files` there. A linked scene
/// that is copied names the copies too; one that is in the folder already is left as it is. Gives their new places, and the files
/// that nobody said may come.
pub fn collect(
    scene: &Scene,
    path: &Path,
    may: &[Name],
    mut goes_on: impl FnMut(f32) -> Result<()>,
) -> Result<(HashMap<Name, Name>, Vec<Name>)> {
    let home = folder_of(path);
    let away: HashSet<Name> = along(scene, Some(path))
        .into_iter()
        .filter(|a| !a.beside)
        .map(|a| a.path)
        .collect();
    let is_copied = |path: &str| away.contains(path) && may.iter().any(|m| **m == *path);
    let (mut all, mut left, mut scenes) = (BTreeSet::new(), BTreeSet::new(), HashSet::new());
    each_scene(
        scene,
        |_| true,
        |_, own, named| {
            let changes = own.is_none_or(|own| is_copied(own));
            for path in named.into_keys().filter(|path| away.contains(path)) {
                match changes && is_copied(&path) {
                    true => all.insert(path),
                    false => left.insert(path),
                };
            }
            scenes.extend(own.filter(|own| is_copied(own)).cloned());
            Ok(())
        },
    )?;
    left.retain(|path| !all.contains(path));
    let (mut new, mut looker, mut linked) = (HashMap::new(), Looker::default(), vec![]);
    for (i, path) in all.iter().enumerate() {
        goes_on(i as f32 / all.len() as f32)?;
        let found = files_of(&mut looker, path);
        if found.is_empty() {
            continue;
        }
        let is_linked = scenes.contains(path);
        let named = |file: &str| match file.strip_suffix(".orrun") {
            Some(stem) if is_linked => format!("{stem}.orrastra"),
            _ => file.to_owned(),
        };
        // another one of the same name may be there
        let same = |to: &Path| -> Result<bool> {
            for one in &found {
                let there = to.join(named(&shown(one)));
                let is_taken = linked.iter().any(|(_, taken)| *taken == there);
                if is_taken || there.exists() && (is_linked || Print::of(&there)?.sum != Print::of(one)?.sum) {
                    return Ok(false);
                }
            }
            Ok(true)
        };
        let folders = std::iter::once("files".to_owned()).chain((2..).map(|n| format!("files/{n}")));
        for folder in folders {
            let to = PathBuf::from(outside::along(&home, &folder));
            if !same(&to)? {
                continue;
            }
            fs::create_dir_all(&to)?;
            for one in &found {
                let there = to.join(named(&shown(one)));
                if is_linked {
                    linked.push((one.clone(), there));
                } else if !there.exists() {
                    let mut what = File::open(one).with_context(|| format!("{} can't be read", shown(one)))?;
                    let did = write_whole(&there, &mut what);
                    did.with_context(|| format!("{} was not copied", shown(one)))?;
                }
            }
            let place = outside::along(&to.to_string_lossy(), &named(file_name(path)));
            new.insert(path.clone(), place.into());
            break;
        }
    }
    // now that all have their places
    for (from, to) in linked {
        let one = crate::open(&from, |_| Ok(()))?.with_paths(&new);
        let how = crate::How {
            from: Some(&from),
            older: 0,
        };
        crate::save(&one, &to, how)?;
    }
    Ok((new, left.into_iter().collect()))
}
