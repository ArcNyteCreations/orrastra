// SPDX-License-Identifier: GPL-3.0-or-later
//! A scene with everything it uses in one file, to send or to put away. It is a zip file with a folder in it: the scene, its big
//! data and a copy of every outside file. Opening it unpacks that folder beside it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use orrastra_store::PackFile;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::files::{bricks, folder_of, in_words, may_write, refuses, room, shown, swap_in, write_whole};
use crate::outside::{self, Looker, Print, file_name, has_frames};
use crate::{Map, Name, Scene, Value, data};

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
const READS: [(&str, &str); 22] = [
    ("camera_lens", "distortion_map"),
    ("feather_trace", "image"),
    ("field_import", "path"),
    ("field_texture_displace", "image"),
    ("file_geometry", "path"),
    ("file_shape", "file"),
    ("photo_match", "picture"),
    ("scan_skin_import", "path"),
    ("terrain_image", "path"),
    ("terrain_mask", "path"),
    ("terrain_place", "path"),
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
fn leads(path: &Path, home: Option<&Path>) -> (bool, bool) {
    let Ok(there) = path.canonicalize() else {
        return (false, false);
    };
    let beside = home.is_some_and(|h| there.starts_with(h));
    (beside, can_be_read(&there.to_string_lossy()))
}

fn can_be_read(path: &str) -> bool {
    let ending = file_name(path).rsplit('.').next().unwrap_or_default().to_lowercase();
    READ.contains(&&*ending)
}

/// The outside files that are there now. `from` is the scene's own file.
pub fn along(scene: &Scene, from: Option<&Path>) -> Vec<Along> {
    let home = from.map(folder_of);
    let read: HashSet<&str> = scene
        .nodes()
        .iter()
        .flat_map(|(_, node)| {
            let kind = &node.kind;
            let its = READS.iter().filter(move |(k, _)| **kind == **k);
            its.filter_map(|(_, setting)| node.all().map("params")?.text(setting).map(|t| &**t))
        })
        .filter(|path| can_be_read(path))
        .collect();
    let beside = |path: &str| {
        let steps_out = path.split(['/', '\\']).any(|part| part == "..");
        !steps_out && home.as_ref().is_some_and(|h| Path::new(path).starts_with(h))
    };
    let real = home.as_ref().and_then(|h| Path::new(h).canonicalize().ok());
    let mut looker = Looker::default();
    let one = |path: Name| {
        let found = files_of(&mut looker, &path);
        let leads: Vec<_> = found.iter().map(|p| leads(p, real.as_deref())).collect();
        let size = found.iter().map(|p| long(p)).sum();
        (!found.is_empty()).then(|| Along {
            size,
            beside: beside(&path) && leads.iter().all(|l| l.0),
            read: read.contains(&*path) && leads.iter().all(|l| l.1),
            path,
        })
    };
    scene.outside().into_keys().filter_map(one).collect()
}

/// The file, or all of a row of numbered ones.
fn files_of(looker: &mut Looker, path: &str) -> Vec<PathBuf> {
    match has_frames(path) {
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
    /// Those that are not there.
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
    let name = format!("{stem}.orrastra");
    let mut parts = Parts::new();
    let not = along(scene, from)
        .into_iter()
        .filter(|a| !may.map_or(a.is_sure(), |m| m.contains(&a.path)));
    let mut without = Without {
        missing: vec![],
        left: not.map(|a| a.path).collect(),
    };
    let scene = with_all(scene, &stem, &mut parts, &mut without);
    let (scene, blocks) = scene.apart();
    if !blocks.is_empty() {
        PackFile::write(big, blocks.iter().map(|(sum, text)| Ok((*sum, text.as_bytes()))))?;
        parts.push((format!("{name}.data/1.pack"), big.to_owned()));
    }
    if let Some(bricks) = from.map(bricks).filter(|b| b.is_dir()) {
        below(&bricks, &format!("{name}.bricks"), &mut parts)?;
    }

    let mut file = ZipWriter::new(BufWriter::new(File::create(fresh)?));
    let how = SimpleFileOptions::default().compression_level(Some(1));
    file.start_file(format!("{stem}/{name}"), how.large_file(true))?;
    file.write_all(scene.write().as_bytes())?;
    let all: u64 = parts.iter().map(|(_, p)| long(p)).sum();
    room(fresh, all / 2)?;
    let mut done = 0;
    let mut piece = vec![0; 1 << 20];
    for (place, path) in &parts {
        let ending = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        let pressed = PRESSED.contains(&&*ending);
        let how = how.large_file(long(path) >> 31 > 0);
        let how = if pressed {
            how.compression_method(CompressionMethod::Stored)
                .compression_level(None)
        } else {
            how
        };
        file.start_file(format!("{stem}/{place}"), how)?;
        let mut what = File::open(path).with_context(|| format!("{} can't be read", shown(path)))?;
        loop {
            let some = what.read(&mut piece)?;
            if some == 0 {
                break;
            }
            file.write_all(&piece[..some])?;
            done += some as u64;
            goes_on(done as f32 / all.max(1) as f32)?;
        }
    }
    let file = file.finish()?.into_inner().map_err(|e| e.into_error())?;
    file.sync_all()?;
    Ok(without)
}

/// The scene with its outside files beside it, as they will lie.
fn with_all(scene: &Scene, stem: &str, parts: &mut Parts, without: &mut Without) -> Scene {
    let scene = scene.with_table();
    let mut looker = Looker::default();
    // files that were side by side stay so
    let (mut folders, mut many): (BTreeMap<String, usize>, usize) = (BTreeMap::new(), 0);
    // on Windows `Oak.png` and `oak.png` are one place
    let mut taken: HashMap<String, PathBuf> = HashMap::new();
    let (mut new, mut ways) = (HashMap::new(), HashMap::new());
    for path in scene.outside().into_keys() {
        let mut number = *folders.entry(outside::folder_of(&path).to_owned()).or_insert_with(|| {
            many += 1;
            many
        });
        let leave = without.left.contains(&path);
        let found = if leave { vec![] } else { files_of(&mut looker, &path) };
        if found.is_empty() && !leave {
            without.missing.push(path.clone());
        }
        let place = |number: usize, p: &Path| format!("files/{number}/{}", shown(p)).to_lowercase();
        if found
            .iter()
            .any(|p| taken.get(&place(number, p)).is_some_and(|t| t != p))
        {
            many += 1;
            number = many;
        }
        taken.extend(found.iter().map(|p| (place(number, p), p.clone())));
        let folder = format!("files/{number}");
        parts.extend(found.into_iter().map(|p| (format!("{folder}/{}", shown(&p)), p)));
        let way = format!("{folder}/{}", file_name(&path));
        let there = Name::from(format!("/{stem}/{way}"));
        ways.insert(there.clone(), (way, leave));
        new.insert(path, there);
    }
    parts.sort();
    parts.dedup();
    let mut scene = scene.with_paths(&new);
    if let Some(Value::Map(table)) = scene.top("files").cloned() {
        let beside = |(path, about): (&Name, &Value)| {
            let mut about = about.map().cloned().unwrap_or_default();
            let (way, leave) = ways.get(path).map_or(("", false), |(way, leave)| (way, *leave));
            if leave {
                about = Map::default(); // nor what is known of it
            }
            about.set("beside", way.into());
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

/// Copies those outside files that the person `may` and that are not in the scene's folder into `files` there. Gives their new
/// places, and the files that nobody said may come.
pub fn collect(
    scene: &Scene,
    path: &Path,
    may: &[Name],
    mut goes_on: impl FnMut(f32) -> Result<()>,
) -> Result<(HashMap<Name, Name>, Vec<Name>)> {
    let home = folder_of(path);
    let away = along(scene, Some(path))
        .into_iter()
        .filter(|a| !a.beside)
        .map(|a| a.path);
    let (all, left): (Vec<Name>, Vec<Name>) = away.partition(|p| may.contains(p));
    let (mut new, mut looker) = (HashMap::new(), Looker::default());
    for (i, path) in all.iter().enumerate() {
        goes_on(i as f32 / all.len() as f32)?;
        let found = files_of(&mut looker, path);
        if found.is_empty() {
            continue;
        }
        // another one of the same name may be there
        let same = |to: &Path| -> Result<bool> {
            for one in &found {
                let there = to.join(shown(one));
                if there.exists() && Print::of(&there)?.sum != Print::of(one)?.sum {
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
                let there = to.join(shown(one));
                if !there.exists() {
                    let mut what = File::open(one).with_context(|| format!("{} can't be read", shown(one)))?;
                    let did = write_whole(&there, &mut what);
                    did.with_context(|| format!("{} was not copied", shown(one)))?;
                }
            }
            let place = outside::along(&to.to_string_lossy(), file_name(path));
            new.insert(path.clone(), place.into());
            break;
        }
    }
    Ok((new, left))
}
