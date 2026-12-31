// SPDX-License-Identifier: GPL-3.0-or-later
//! Scene files on disk. For jobs, never for the window's thread.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, ensure};

use crate::scene::{OLD_NAME, WRITER};
use crate::{FORMAT, Scene, Value};

const BIGGEST: u64 = 2 << 30; // what the old app allowed

pub fn open(path: &Path) -> Result<Scene> {
    let name = shown(path);
    let bytes = fs::metadata(path)
        .with_context(|| format!("{name} can't be opened"))?
        .len();
    ensure!(bytes <= BIGGEST, "{name} is too big for a scene");
    let text = fs::read(path).with_context(|| format!("{name} can't be read"))?;
    let text = String::from_utf8(text).with_context(|| format!("{name} is damaged or not a scene"))?;
    Scene::read(&text).with_context(|| format!("{name} can't be opened"))
}

/// Writes a scene, whole or not at all. `from` is the file it was opened from: what lies beside that one comes along.
///
/// The file it replaces is kept as `shot.orrastra1`, and one that is not quite ours for good. A scene of the old app is never
/// written over: that one goes on using it. For the same reason nothing new gets its ending.
pub fn save(scene: &Scene, path: &Path, from: Option<&Path>) -> Result<()> {
    let name = shown(path);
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
    let text = scene.write();
    if let Some(from) = from
        && beside(from) != beside(path)
        && beside(from).is_dir()
    {
        bring(&beside(from), &beside(path)).with_context(|| format!("the shapes beside {name} can't be copied"))?;
    }
    if let Some(there) = there {
        keep_original(path, &there).with_context(|| format!("the old {name} can't be kept, so nothing was saved"))?;
        let last = path.with_file_name(format!("{name}1"));
        let _ = fs::remove_file(&last);
        fs::hard_link(path, &last)
            .or_else(|_| fs::copy(path, &last).map(drop)) // some disks have no links
            .with_context(|| format!("the old {name} can't be kept, so nothing was saved"))?;
    }
    write_whole(path, &mut text.as_bytes()).with_context(|| format!("{name} can't be saved"))
}

fn shown(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

/// The folder of bricks beside a scene. Kept copies such as `shot.orrun67` share the one of `shot.orrun`.
fn beside(path: &Path) -> PathBuf {
    let name = shown(path);
    let kept = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '-');
    let name = if kept.ends_with(".orrun") || kept.ends_with(".orrastra") {
        kept
    } else {
        &name
    };
    path.with_file_name(format!("{name}.bricks"))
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

/// What a file says about itself.
struct Header {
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
    let version = there.version;
    let kept = (1..)
        .map(|i| match i {
            1 => path.with_file_name(format!("{}{version}", shown(path))),
            _ => path.with_file_name(format!("{}{version}-{i}", shown(path))),
        })
        .find(|p| !p.exists())
        .expect("one is free");
    write_whole(&kept, &mut File::open(path)?)
}

/// Writes beside the place, then moves it there, so a crash or a full disk never leaves half a file.
pub fn write_whole(path: &Path, what: &mut impl Read) -> Result<()> {
    let fresh = path.with_file_name(format!(".{}.{}", shown(path), std::process::id()));
    let did = (|| {
        let mut file = File::create(&fresh)?;
        io::copy(what, &mut file)?;
        file.flush()?;
        file.sync_all()?;
        drop(file);
        // On Windows a virus scanner or a backup may hold the old file for a moment.
        let mut tries = 0;
        while let Err(e) = fs::rename(&fresh, path) {
            tries += 1;
            if tries == 10 || e.kind() != io::ErrorKind::PermissionDenied {
                return Err(e);
            }
            std::thread::sleep(Duration::from_millis(50 * tries));
        }
        Ok(())
    })();
    if did.is_err() {
        let _ = fs::remove_file(&fresh);
    }
    #[cfg(unix)] // so the new name itself is on the disk too
    if let Some(folder) = path.parent()
        && let Ok(folder) = File::open(folder)
    {
        let _ = folder.sync_all();
    }
    Ok(did?)
}
