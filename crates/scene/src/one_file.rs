// SPDX-License-Identifier: GPL-3.0-or-later
//! A scene with everything it uses in one file, to send or to put away. It is a zip file with a folder in it: the scene, its big
//! data and a copy of every outside file. Opening it unpacks that folder beside it.

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use orrastra_store::PackFile;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::files::{bricks, folder_of, in_words, may_write, refuses, shown, swap_in, write_whole};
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

/// Writes the scene with all it uses into one file, and gives the files that are missing: those can't come along. `from` is the
/// scene's own file, with sculpted shapes beside it. `goes_on` hears how far it is, and may end it.
pub fn pack(
    scene: &Scene,
    from: Option<&Path>,
    to: &Path,
    goes_on: impl FnMut(f32) -> Result<()>,
) -> Result<Vec<Name>> {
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
    let did = write(scene, from, &fresh, &big, goes_on).and_then(|missing| swap_in(&fresh, to).map(|()| missing));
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
    mut goes_on: impl FnMut(f32) -> Result<()>,
) -> Result<Vec<Name>> {
    // the folder and the scene in it are called like the scene, and nothing says where they were
    let own = from.map_or("scene.orrastra".into(), data::own_name);
    let stem = own.trim_end_matches(".orrun").trim_end_matches(".orrastra").to_owned();
    let name = format!("{stem}.orrastra");
    let mut parts = Parts::new();
    let (scene, missing) = with_all(scene, &stem, &mut parts);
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
    let long = |p: &Path| fs::metadata(p).map_or(0, |m| m.len());
    let all: u64 = parts.iter().map(|(_, p)| long(p)).sum();
    crate::files::room(fresh, all / 2)?;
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
    Ok(missing)
}

/// The scene with its outside files beside it, as they will lie, and which of them are not there now.
fn with_all(scene: &Scene, stem: &str, parts: &mut Parts) -> (Scene, Vec<Name>) {
    let scene = scene.with_table();
    let (mut looker, mut missing) = (Looker::default(), vec![]);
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
        let found = match has_frames(&path) {
            true => outside::row(&path),
            false => looker.find(&path).into_iter().collect(),
        };
        if found.is_empty() {
            missing.push(path.clone());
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
        ways.insert(there.clone(), way);
        new.insert(path, there);
    }
    parts.sort();
    parts.dedup();
    let mut scene = scene.with_paths(&new);
    if let Some(Value::Map(table)) = scene.top("files").cloned() {
        let beside = |(path, about): (&Name, &Value)| {
            let mut about = about.map().cloned().unwrap_or_default();
            about.set("beside", ways.get(path).map_or("", |w| w).into());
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
    (scene, missing)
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
    fs::create_dir(to)?;
    let many = all.len();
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
        io::copy(&mut one, &mut File::create(there)?)?;
    }
    name.context("there is no scene in it")
}

/// Copies the outside files that are not in the scene's folder into `files` there, and gives their new places. Those that are
/// missing are left out.
pub fn collect(scene: &Scene, path: &Path, mut goes_on: impl FnMut(f32) -> Result<()>) -> Result<HashMap<Name, Name>> {
    let home = folder_of(path);
    let all: Vec<Name> = scene.outside().into_keys().collect();
    let away = |p: &Name| !Path::new(&**p).starts_with(&home);
    let (all, mut new) = (all.into_iter().filter(away).collect::<Vec<_>>(), HashMap::new());
    let mut looker = Looker::default();
    for (i, path) in all.iter().enumerate() {
        goes_on(i as f32 / all.len() as f32)?;
        let found = match has_frames(path) {
            true => outside::row(path),
            false => looker.find(path).into_iter().collect(),
        };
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
    Ok(new)
}
