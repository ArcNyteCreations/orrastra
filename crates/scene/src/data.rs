// SPDX-License-Identifier: GPL-3.0-or-later
//! The big data of a scene, in a folder beside its file: `shot.orrastra.data`. A long text goes there and is named in the file by
//! its sum, so a save writes only what is new, and older versions of the scene share the rest. Each save that has something new
//! writes one pack. Nothing here is ever deleted but by [`clean_up`], when the person asks.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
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

/// The packs of a scene.
pub struct Data(Vec<PackFile>);

impl Data {
    /// Packs that can't be read are left out: what only they have is missing then, and said to be.
    pub fn open(folder: &Path) -> Result<Data> {
        Ok(Data(
            packs(folder)?.into_iter().filter_map(|(_, pack)| pack.ok()).collect(),
        ))
    }

    pub fn has(&self, sum: &Sum) -> bool {
        self.0.iter().any(|p| p.long(sum).is_some())
    }

    pub fn read(&self, sum: &Sum) -> Result<Vec<u8>> {
        // a pack may be damaged where another is not
        let all = self.0.iter().filter(|p| p.long(sum).is_some());
        let mut last = None;
        for pack in all {
            match pack.read(sum) {
                Ok(bytes) => return Ok(bytes),
                Err(e) => last = Some(e),
            }
        }
        Err(last.context("it is not there")?)
    }
}

/// Writes what is not in the folder yet, as one pack.
pub fn write(folder: &Path, blocks: &[(Sum, &[u8])]) -> Result<()> {
    if blocks.is_empty() {
        return Ok(());
    }
    fs::create_dir_all(folder)?;
    let there = Data::open(folder)?;
    let mut seen = HashSet::new();
    let new: Vec<_> = blocks
        .iter()
        .filter(|(s, _)| !there.has(s) && seen.insert(*s))
        .collect();
    if new.is_empty() {
        return Ok(());
    }
    // named by what is in it: the same save done twice makes the same pack
    let all: Vec<u8> = new.iter().flat_map(|(s, _)| s.0).collect();
    let path = folder.join(format!("{}.pack", &Sum::of(&all).to_string()[..32]));
    PackFile::write(&path, new.into_iter().map(|(s, b)| Ok((*s, b))))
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
        // A gigabyte takes a second to add up, so all help. Nothing goes on behind this function's back.
        let mut all: Vec<&mut (Name, Sum)> = big.values_mut().collect();
        all.sort_unstable_by_key(|(text, _)| std::cmp::Reverse(text.len()));
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8);
        let line = std::sync::Mutex::new(all.into_iter());
        std::thread::scope(|scope| {
            for _ in 0..threads {
                scope.spawn(|| {
                    loop {
                        let next = line.lock().expect("nobody breaks here").next();
                        let Some((text, sum)) = next else { return };
                        *sum = Sum::of(text.as_bytes());
                    }
                });
            }
        });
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

/// Takes out of the folder what neither the scene nor one of its kept copies names. With `only_look` it says what that would
/// save. Whatever happens on the way, everything that is needed is there.
pub fn clean_up(path: &Path, only_look: bool) -> Result<Cleaned> {
    let (folder, own) = (folder(path), own_name(path));
    let mut named: HashSet<Sum> = HashSet::new();
    let around = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    for entry in fs::read_dir(around)? {
        let file = entry?.path();
        if file.is_file() && own_name(&file) == own {
            let text = fs::read_to_string(&file).with_context(|| {
                format!(
                    "{} can't be read, so nothing was cleaned up",
                    crate::files::shown(&file)
                )
            })?;
            let mark = format!("\"{MARK}\"");
            named.extend(
                text.split(&mark)
                    .skip(1)
                    .filter_map(|m| Sum::read(m.split('"').nth(1)?)),
            );
        }
    }
    let all = packs(&folder)?;
    let mut before = 0;
    for (path, pack) in &all {
        ensure!(
            pack.is_ok(),
            "{} is damaged, so nothing was cleaned up",
            crate::files::shown(path)
        );
        before += fs::metadata(path)?.len();
    }
    let old: Vec<PathBuf> = all.iter().map(|(p, _)| p.clone()).collect();
    let data = Data(all.into_iter().filter_map(|(_, p)| p.ok()).collect());
    let there: HashSet<&Sum> = data.0.iter().flat_map(PackFile::sums).collect();
    let mut keep: Vec<&Sum> = there.iter().copied().filter(|s| named.contains(*s)).collect();
    keep.sort_unstable();
    if keep.len() == there.len() && old.len() < 100 {
        return Ok(Cleaned { before, after: before });
    }
    if only_look {
        let size = |s: &&Sum| data.0.iter().find_map(|p| p.stored(s)).unwrap_or_default();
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
