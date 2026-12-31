// SPDX-License-Identifier: GPL-3.0-or-later
//! The big data of a scene, in a folder beside its file: `shot.orrastra.data`. A long text goes there and is named in the file by
//! its sum, so a save writes only what is new, and older versions of the scene share the rest. Each save that has something new
//! writes one pack. Nothing here is ever deleted but by [`clean_up`], when the person asks.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};
use orrastra_store::{PackFile, Sum, packs};

use crate::{Map, Name, Scene, Value};

/// Texts longer than this lie beside the scene.
const BIG: usize = 64 << 10;
/// Stands in the file for a text that lies beside it.
const MARK: &str = "$data";

/// Where the data of a scene lies. Its kept copies, `shot.orrastra2` and `shot.format1.orrastra`, share it.
pub fn folder(path: &Path) -> PathBuf {
    path.with_file_name(format!("{}.data", own_name(path)))
}

/// The name of the scene file that a kept copy is one of.
pub(crate) fn own_name(path: &Path) -> String {
    let name = crate::files::shown(path);
    let kept = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '-');
    if kept.ends_with(".orrun") {
        return kept.to_owned();
    }
    let Some(stem) = kept.strip_suffix(".orrastra") else {
        return name;
    };
    let number =
        |n: &str| n.starts_with(|c: char| c.is_ascii_digit()) && n.bytes().all(|b| b.is_ascii_digit() || b == b'-');
    let stem = match stem.rsplit_once(".format") {
        Some((stem, n)) if number(n) => stem,
        _ => stem,
    };
    format!("{stem}.orrastra")
}

/// Whether two names are one file's. Windows says so of `Shot` and `shot`; elsewhere it only means that more is kept.
pub(crate) fn is_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// The packs of a scene. Only one is open at a time: there can be more than the system lets a program open.
pub struct Data {
    paths: Vec<PathBuf>,
    /// The packs that have a block, and how many bytes it takes there.
    places: HashMap<Sum, (u64, Vec<usize>)>,
    open: Mutex<Option<(usize, PackFile)>>,
    /// Those that can't be read.
    broken: Vec<PathBuf>,
}

impl Data {
    /// Packs that can't be read are left out: what only they have is missing then, and said to be.
    pub fn open(folder: &Path) -> Result<Data> {
        let mut data = Data {
            paths: packs(folder)?,
            places: HashMap::new(),
            open: Mutex::default(),
            broken: vec![],
        };
        for (i, path) in data.paths.iter().enumerate() {
            let Ok(pack) = PackFile::open(path) else {
                data.broken.push(path.clone());
                continue;
            };
            for sum in pack.sums() {
                let long = pack.stored(sum).unwrap_or_default();
                data.places.entry(*sum).or_insert((long, vec![])).1.push(i);
            }
        }
        Ok(data)
    }

    pub fn has(&self, sum: &Sum) -> bool {
        self.places.contains_key(sum)
    }

    pub fn read(&self, sum: &Sum) -> Result<Vec<u8>> {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        let mut last = None;
        // a pack may be damaged where another is not
        for i in self.places.get(sum).into_iter().flat_map(|(_, all)| all) {
            if open.as_ref().is_none_or(|(o, _)| o != i) {
                *open = PackFile::open(&self.paths[*i]).ok().map(|pack| (*i, pack));
            }
            match open.as_ref().map(|(_, pack)| pack.read(sum)) {
                Some(Ok(bytes)) => return Ok(bytes),
                Some(Err(e)) => last = Some(e),
                None => {}
            }
        }
        Err(last.context("it is not there")?)
    }
}

/// Those that are not in the folder yet, each once.
pub(crate) fn missing<'a>(folder: &Path, mut blocks: Vec<(Sum, &'a [u8])>) -> Result<Vec<(Sum, &'a [u8])>> {
    if !blocks.is_empty() {
        let there = Data::open(folder)?;
        let mut seen = HashSet::new();
        blocks.retain(|(s, _)| !there.has(s) && seen.insert(*s));
    }
    Ok(blocks)
}

/// Writes these as one pack.
pub(crate) fn write(folder: &Path, blocks: &[(Sum, &[u8])]) -> Result<()> {
    if blocks.is_empty() {
        return Ok(());
    }
    // named by what is in it: the same save done twice makes the same pack
    let all: Vec<u8> = blocks.iter().flat_map(|(s, _)| s.0).collect();
    let path = folder.join(format!("{}.pack", &Sum::of(&all).to_string()[..32]));
    PackFile::write(&path, blocks.iter().map(|(s, b)| Ok((*s, b))))
}

/// Held by a save and by [`clean_up`], so that neither takes away what the other counts on. Another Orrastra can have the same
/// scene open. None where the disk knows no locks, as some shares don't.
pub(crate) fn lock(folder: &Path) -> Result<Option<File>> {
    let file = File::options()
        .create(true)
        .write(true)
        .truncate(false)
        .open(folder.join("lock"))?;
    let start = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Some(file)),
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(_)) => return Ok(None),
        }
        ensure!(
            start.elapsed() < Duration::from_secs(20),
            "Another Orrastra is saving this scene or cleaning up its data. Try again in a moment"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn stands_for(value: &Value) -> Option<Sum> {
    let all = value.map().filter(|m| m.len() == 2 && m.get("size").is_some())?;
    Sum::read(all.text(MARK)?)
}

impl Scene {
    /// The scene as its file says it, and the big texts that go beside.
    pub(crate) fn apart(&self) -> (Scene, Vec<(Sum, Name)>) {
        let mut big: HashMap<*const u8, (Name, Sum)> = HashMap::new();
        self.changed(&[], &mut |_, value| {
            if let Value::Text(text) = value
                && text.len() > BIG
            {
                big.insert(text.as_ptr(), (text.clone(), Sum([0; 32])));
            }
            None
        });
        big.values_mut().for_each(|(text, sum)| *sum = Sum::of(text.as_bytes()));
        if big.is_empty() {
            return (self.clone(), vec![]);
        }
        let scene = self.changed(&[], &mut |_, value| match value {
            Value::Text(text) if text.len() > BIG => {
                let mut mark = Map::default();
                mark.set(MARK, big[&text.as_ptr()].1.to_string().as_str().into());
                mark.set("size", (text.len() as i64).into());
                Some(Value::Map(mark))
            }
            _ => None,
        });
        (scene, big.into_values().map(|(text, sum)| (sum, text)).collect())
    }

    /// The scene with its big texts in place again. What is not there stays marked, and is written back like that.
    pub fn filled(&self, data: &Data) -> Scene {
        let mut known: HashMap<Sum, Option<Name>> = HashMap::new();
        self.changed(&[], &mut |_, value| {
            let sum = stands_for(value)?;
            let read = || Some(Name::from(String::from_utf8(data.read(&sum).ok()?).ok()?));
            known.entry(sum).or_insert_with(read).clone().map(Value::Text)
        })
    }

    /// How many big texts are missing: the folder beside the scene was not there, or is damaged.
    pub fn unfilled(&self) -> usize {
        let mut missing = BTreeSet::new();
        self.changed(&[], &mut |_, value| {
            missing.extend(stands_for(value));
            None
        });
        missing.len()
    }
}

/// What cleaning up a scene's data did, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cleaned {
    pub before: u64,
    pub after: u64,
}

/// What the scene file and its kept copies say, all that share the folder.
pub fn texts(path: &Path) -> Result<Vec<String>> {
    let own = own_name(path);
    let around = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut all = vec![];
    for entry in fs::read_dir(around)? {
        let file = entry?.path();
        if file.is_file() && is_name(&own_name(&file), &own) {
            let text = fs::read_to_string(&file);
            let failed = || {
                format!(
                    "{} can't be read, so nothing was cleaned up",
                    crate::files::shown(&file)
                )
            };
            all.push(text.with_context(failed)?);
        }
    }
    Ok(all)
}

/// Takes out of the folder what neither the scene nor one of its kept copies names. With `only_look` it says what that would
/// save. Whatever happens on the way, everything that is needed is there.
pub fn clean_up(path: &Path, only_look: bool) -> Result<Cleaned> {
    let folder = folder(path);
    let mut named: HashSet<Sum> = HashSet::new();
    // renamed meanwhile, what the scene needs would look like nobody's
    ensure!(
        path.is_file(),
        "{} is not there under that name, so nothing was cleaned up",
        crate::files::shown(path)
    );
    let _lock = match folder.is_dir() && !only_look {
        true => lock(&folder)?,
        false => None,
    };
    for text in texts(path)? {
        let mark = format!("\"{MARK}\"");
        named.extend(
            text.split(&mark)
                .skip(1)
                .filter_map(|m| Sum::read(m.split('"').nth(1)?)),
        );
    }
    let data = Data::open(&folder)?;
    if let Some(broken) = data.broken.first() {
        bail!("{} is damaged, so nothing was cleaned up", crate::files::shown(broken));
    }
    let mut before = 0;
    for path in &data.paths {
        before += fs::metadata(path)?.len();
    }
    let old = data.paths.clone();
    let mut keep: Vec<&Sum> = data.places.keys().filter(|s| named.contains(*s)).collect();
    keep.sort_unstable();
    if keep.len() == data.places.len() && old.len() < 100 {
        return Ok(Cleaned { before, after: before });
    }
    if only_look {
        let size = |s: &&Sum| data.places[*s].0;
        let after = keep.iter().map(size).sum::<u64>().min(before);
        return Ok(Cleaned { before, after });
    }
    let sums: Vec<u8> = keep.iter().flat_map(|s| s.0).collect();
    let new = folder.join(format!("{}.pack", &Sum::of(&sums).to_string()[..32]));
    let mut after = 0;
    if !keep.is_empty() {
        PackFile::write(&new, keep.iter().map(|s| Ok((**s, data.read(s)?))))?;
        let made = PackFile::open(&new)?;
        keep.iter()
            .try_for_each(|s| made.read(s).map(drop))
            .context("the new pack can't be read back")?;
        after = fs::metadata(&new)?.len();
    }
    drop(data);
    for path in old.iter().filter(|p| **p != new) {
        fs::remove_file(path)?;
    }
    Ok(Cleaned { before, after })
}
