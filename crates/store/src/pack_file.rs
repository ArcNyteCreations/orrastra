// SPDX-License-Identifier: GPL-3.0-or-later
//! A pack that stays: a file of blocks, written once and never changed. One after the other, each with its length and sum, and a
//! list of them at the end. When the list is missing or damaged, the blocks themselves say what is there.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};

use crate::Sum;
use crate::pack::read_at;

const START: &[u8; 8] = b"orrpack1";
const END: &[u8; 8] = b"orrlist1";
const HEAD: usize = 48; // the length, the length in the file, the sum
const TAIL: usize = 48; // where the list begins, its sum, END
const BIGGEST: u64 = 2 << 30; // one block; more is a damaged file

pub struct PackFile {
    file: File,
    places: HashMap<Sum, Place>,
}

#[derive(Clone, Copy)]
struct Place {
    /// Where its bytes begin, after the head.
    at: u64,
    long: u64,
    /// Less than `long` when it is compressed.
    stored: u64,
}

impl PackFile {
    /// Writes a pack, whole or not at all, and forces it to the disk.
    pub fn write<B: AsRef<[u8]>>(path: &Path, blocks: impl IntoIterator<Item = Result<(Sum, B)>>) -> Result<()> {
        let part = path.with_extension("part");
        let did = PackFile::write_to(&part, blocks).and_then(|()| Ok(fs::rename(&part, path)?));
        if did.is_err() {
            let _ = fs::remove_file(&part);
        }
        did?;
        #[cfg(unix)] // so the name itself is on the disk too
        File::open(path.parent().context("a pack lies in a folder")?)?.sync_all()?;
        Ok(())
    }

    fn write_to<B: AsRef<[u8]>>(part: &Path, blocks: impl IntoIterator<Item = Result<(Sum, B)>>) -> Result<()> {
        let mut out = BufWriter::with_capacity(1 << 20, File::create(part)?);
        out.write_all(START)?;
        let mut at = START.len() as u64;
        let mut list = vec![];
        for block in blocks {
            let (sum, bytes) = block?;
            let bytes = bytes.as_ref();
            ensure!(bytes.len() as u64 <= BIGGEST, "a block is too big");
            // only when it saves a tenth: what is hardly smaller is only slower to read
            let small = zstd::bulk::compress(bytes, 1)?;
            let stored = if small.len() < bytes.len() / 10 * 9 { &small[..] } else { bytes };
            let head = head(bytes.len() as u64, stored.len() as u64, &sum);
            out.write_all(&head)?;
            out.write_all(stored)?;
            list.extend_from_slice(&at.to_le_bytes());
            list.extend_from_slice(&head);
            at += (HEAD + stored.len()) as u64;
        }
        out.write_all(&list)?;
        out.write_all(&at.to_le_bytes())?;
        out.write_all(&Sum::of(&list).0)?;
        out.write_all(END)?;
        out.into_inner().map_err(|e| e.into_error())?.sync_all()?;
        Ok(())
    }

    pub fn open(path: &Path) -> Result<PackFile> {
        let file = File::open(path)?;
        let long = file.metadata()?.len();
        let mut start = [0; 8];
        ensure!(read_at(&file, &mut start, 0).is_ok() && start == *START, "it is no pack");
        let places = match listed(&file, long) {
            Some(places) => places,
            None => found(&file, long)?,
        };
        Ok(PackFile { file, places })
    }

    pub fn sums(&self) -> impl Iterator<Item = &Sum> {
        self.places.keys()
    }

    pub fn has(&self, sum: &Sum) -> bool {
        self.places.contains_key(sum)
    }

    /// How many bytes a block has, when it is here.
    pub fn long(&self, sum: &Sum) -> Option<u64> {
        self.places.get(sum).map(|p| p.long)
    }

    /// What is in a block. Never something else: a damaged one is an error.
    pub fn read(&self, sum: &Sum) -> Result<Vec<u8>> {
        let place = self.places.get(sum).context("the block is not in this pack")?;
        let mut bytes = vec![0; place.stored as usize];
        read_at(&self.file, &mut bytes, place.at).context("a block can't be read")?;
        if place.stored < place.long {
            bytes = zstd::bulk::decompress(&bytes, place.long as usize).context("a block is damaged")?;
        }
        ensure!(Sum::of(&bytes) == *sum, "a block is damaged");
        Ok(bytes)
    }
}

fn head(long: u64, stored: u64, sum: &Sum) -> [u8; HEAD] {
    let mut head = [0; HEAD];
    head[..8].copy_from_slice(&long.to_le_bytes());
    head[8..16].copy_from_slice(&stored.to_le_bytes());
    head[16..].copy_from_slice(&sum.0);
    head
}

/// A block's sum and place, from its head at `at`. None when it can't lie before `end`.
fn place(head: &[u8], at: u64, end: u64) -> Option<(Sum, Place)> {
    let number = |i: usize| u64::from_le_bytes(head[i..i + 8].try_into().expect("8 bytes"));
    let (long, stored) = (number(0), number(8));
    let at = at.checked_add(HEAD as u64)?;
    let fits = long <= BIGGEST && stored <= long && at.checked_add(stored)? <= end;
    let sum = Sum(head[16..HEAD].try_into().expect("32 bytes"));
    fits.then_some((sum, Place { at, long, stored }))
}

/// What the list at the end says.
fn listed(file: &File, long: u64) -> Option<HashMap<Sum, Place>> {
    let mut tail = [0; TAIL];
    let end = long.checked_sub(TAIL as u64)?;
    read_at(file, &mut tail, end).ok()?;
    let from = u64::from_le_bytes(tail[..8].try_into().expect("8 bytes"));
    if tail[40..] != *END || from > end {
        return None;
    }
    let mut list = vec![0; (end - from) as usize];
    read_at(file, &mut list, from).ok()?;
    if Sum::of(&list).0 != tail[8..40] {
        return None;
    }
    let rows = list.chunks_exact(8 + HEAD);
    rows.map(|row| place(&row[8..], u64::from_le_bytes(row[..8].try_into().expect("8 bytes")), from))
        .collect()
}

/// What is there, block by block, up to the first that is not whole.
fn found(file: &File, long: u64) -> Result<HashMap<Sum, Place>> {
    let (mut all, mut at) = (HashMap::new(), START.len() as u64);
    let mut head = [0; HEAD];
    while at + HEAD as u64 <= long {
        read_at(file, &mut head, at)?;
        let Some((sum, place)) = place(&head, at, long) else { break };
        let pack = PackFile {
            file: file.try_clone()?,
            places: HashMap::from([(sum, place)]),
        };
        if pack.read(&sum).is_err() {
            break;
        }
        all.insert(sum, place);
        at = place.at + place.stored;
    }
    Ok(all)
}

/// The packs in a folder, by name, or why one can't be read.
pub fn packs(folder: &Path) -> Result<Vec<(PathBuf, Result<PackFile>)>> {
    let mut all: Vec<_> = match fs::read_dir(folder) {
        Ok(all) => all.map(|e| Ok(e?.path())).collect::<Result<_>>()?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
        Err(e) => return Err(e.into()),
    };
    all.retain(|p: &PathBuf| p.extension().is_some_and(|e| e == "pack"));
    all.sort();
    Ok(all.into_iter().map(|p| (p.clone(), PackFile::open(&p))).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A pack is what a scene's big data hangs on: whatever is cut off or changed, a block comes back right or not at all.
    #[test]
    fn a_torn_or_damaged_pack_gives_only_what_is_right() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.pack");
        let blocks = [vec![7; 900], (0..=255).collect(), vec![], b"last".to_vec()];
        let all = blocks.iter().map(|b| Ok((Sum::of(b), b)));
        PackFile::write(&path, all).unwrap();
        let whole = fs::read(&path).unwrap();
        assert!(whole.len() < 900, "the zeros are packed");
        let right = |many: usize| {
            let pack = PackFile::open(&path).unwrap();
            assert_eq!(pack.sums().count(), many);
            for block in &blocks {
                let sum = Sum::of(block);
                assert!(!pack.has(&sum) || pack.read(&sum).is_ok_and(|b| b == *block));
            }
        };
        right(4);
        let mut ends: Vec<usize> = PackFile::open(&path).unwrap().places.values().map(|p| (p.at + p.stored) as usize).collect();
        ends.sort_unstable();
        for cut in 8..whole.len() {
            fs::write(&path, &whole[..cut]).unwrap();
            right(ends.iter().filter(|e| **e <= cut).count());
        }
        for at in 8..whole.len() {
            let mut bytes = whole.clone();
            bytes[at] ^= 1;
            fs::write(&path, &bytes).unwrap();
            let pack = PackFile::open(&path).unwrap();
            for block in &blocks {
                assert!(pack.read(&Sum::of(block)).is_ok_and(|b| b == *block) || at < *ends.last().unwrap());
            }
        }
    }
}
