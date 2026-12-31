// SPDX-License-Identifier: GPL-3.0-or-later
//! The form of a pack that stays: blocks one after the other, each with a head that says how long it is and what its sum is, and a
//! list of them at the end. Without a list, because the pack still grows or is damaged, the heads say what is there. A head
//! has a check of its own and is written after what it tells of, so one that is right means a whole block.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fs::{self, File};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};

use crate::Sum;

const START: &[u8; 8] = b"orrpack1";
/// Where the first block goes.
pub(crate) const FIRST: u64 = START.len() as u64;
const END: &[u8; 8] = b"orrlist1";
const HEAD: usize = 56; // the length, the length in the file, the sum, and a check of these three
const TAIL: usize = 48; // where the list begins, its sum, END
const BIGGEST: u64 = 2 << 30; // one block; more is a damaged file

/// A pack that is finished. It never changes.
pub struct PackFile {
    file: File,
    places: HashMap<Sum, Place>,
}

/// Where a block lies in its pack.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Place {
    /// Where its bytes begin, after the head.
    pub at: u64,
    pub long: u64,
    /// Less than `long` when it is compressed.
    pub stored: u64,
}

impl PackFile {
    /// Writes a pack, whole or not at all, and forces it to the disk.
    pub fn write<B: AsRef<[u8]>>(path: &Path, blocks: impl IntoIterator<Item = Result<(Sum, B)>>) -> Result<()> {
        let part = path.with_extension("part");
        let did = PackFile::write_to(&part, blocks).and_then(|()| Ok(rename(&part, path)?));
        if did.is_err() {
            let _ = fs::remove_file(&part);
        }
        did?;
        #[cfg(unix)] // so the name itself is on the disk too
        File::open(path.parent().context("a pack lies in a folder")?)?.sync_all()?;
        Ok(())
    }

    fn write_to<B: AsRef<[u8]>>(part: &Path, blocks: impl IntoIterator<Item = Result<(Sum, B)>>) -> Result<()> {
        let file = File::create(part)?;
        let mut at = begin(&file)?;
        let mut list = vec![];
        for block in blocks {
            let (sum, bytes) = block?;
            let bytes = bytes.as_ref();
            let place = write_block(&file, at, &sum, bytes.len() as u64, &squeezed(bytes))?;
            list.push((sum, place));
            at = place.end();
        }
        write_list(&file, at, &list)?;
        Ok(file.sync_all()?)
    }

    pub fn open(path: &Path) -> Result<PackFile> {
        let file = File::open(path)?;
        let long = file.metadata()?.len();
        let mut start = [0; START.len()];
        ensure!(
            read_at(&file, &mut start, 0).is_ok() && start == *START,
            "it is no pack"
        );
        let places = match listed(&file, long) {
            Some(places) => places,
            None => scan(&file, FIRST, long)?.0.into_iter().collect(),
        };
        Ok(PackFile { file, places })
    }

    pub fn sums(&self) -> impl Iterator<Item = &Sum> {
        self.places.keys()
    }

    /// The block that was written first: what the others are for, where that is one of them.
    pub fn first(&self) -> Option<Sum> {
        self.places.iter().min_by_key(|(_, p)| p.at).map(|(sum, _)| *sum)
    }

    /// How many bytes a block has, when it is here.
    pub fn long(&self, sum: &Sum) -> Option<u64> {
        self.places.get(sum).map(|p| p.long)
    }

    /// How many bytes it takes in the file.
    pub fn stored(&self, sum: &Sum) -> Option<u64> {
        self.places.get(sum).map(|p| HEAD as u64 + p.stored)
    }

    /// What is in a block. Never something else: a damaged one is an error.
    pub fn read(&self, sum: &Sum) -> Result<Vec<u8>> {
        let place = self.places.get(sum).context("the block is not in this pack")?;
        let mut bytes = vec![0; place.long as usize];
        place.read(&self.file, sum, &mut bytes)?;
        Ok(bytes)
    }
}

/// On Windows a virus scanner may have a new file for a moment.
fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    for tries in 1..10 {
        match fs::rename(from, to) {
            Err(e)
                if e.kind() == std::io::ErrorKind::PermissionDenied
                    || matches!(e.raw_os_error(), Some(32 | 33)) && cfg!(windows) =>
            {
                std::thread::sleep(std::time::Duration::from_millis(50 * tries));
            }
            did => return did,
        }
    }
    fs::rename(from, to)
}

/// Makes an empty file a pack. Gives where the first block goes.
pub(crate) fn begin(file: &File) -> Result<u64> {
    write_at(file, START, 0)?;
    Ok(FIRST)
}

/// The bytes as they are stored: compressed when that saves a tenth, for what is hardly smaller is only slower to read.
pub(crate) fn squeezed(bytes: &[u8]) -> Cow<'_, [u8]> {
    match zstd::bulk::compress(bytes, 1) {
        Ok(small) if small.len() < bytes.len() / 10 * 9 => Cow::Owned(small),
        _ => Cow::Borrowed(bytes),
    }
}

/// Writes a block of `long` bytes that were [`squeezed`]. The next one goes to the place's end. Not forced to the disk.
pub(crate) fn write_block(file: &File, at: u64, sum: &Sum, long: u64, stored: &[u8]) -> Result<Place> {
    ensure!(long <= BIGGEST, "a block is too big");
    let place = Place {
        at: at + HEAD as u64,
        long,
        stored: stored.len() as u64,
    };
    write_at(file, stored, place.at)?;
    write_at(file, &place.head(sum), at)?;
    Ok(place)
}

/// Finishes a pack.
pub(crate) fn write_list(file: &File, at: u64, blocks: &[(Sum, Place)]) -> Result<()> {
    let mut list = Vec::with_capacity(blocks.len() * (8 + HEAD) + TAIL);
    for (sum, place) in blocks {
        list.extend_from_slice(&place.at.to_le_bytes());
        list.extend_from_slice(&place.head(sum));
    }
    let sum = Sum::of(&list);
    list.extend_from_slice(&at.to_le_bytes());
    list.extend_from_slice(&sum.0);
    list.extend_from_slice(END);
    Ok(write_at(file, &list, at)?)
}

/// The blocks from here on whose heads are whole, and where that ends.
pub(crate) fn scan(file: &File, mut at: u64, end: u64) -> Result<(Vec<(Sum, Place)>, u64)> {
    let (mut all, mut head) = (vec![], [0; HEAD]);
    while at + HEAD as u64 <= end {
        read_at(file, &mut head, at)?;
        let Some((sum, place)) = Place::of(&head, at + HEAD as u64, end) else {
            break;
        };
        all.push((sum, place));
        at = place.end();
    }
    Ok((all, at))
}

impl Place {
    pub fn end(&self) -> u64 {
        self.at + self.stored
    }

    fn head(&self, sum: &Sum) -> [u8; HEAD] {
        let mut head = [0; HEAD];
        head[..8].copy_from_slice(&self.long.to_le_bytes());
        head[8..16].copy_from_slice(&self.stored.to_le_bytes());
        head[16..48].copy_from_slice(&sum.0);
        let check = Sum::of(&head[..48]);
        head[48..].copy_from_slice(&check.0[..8]);
        head
    }

    /// From a head and where the bytes begin. None when the head is not right, or tells of more than there is.
    fn of(head: &[u8], at: u64, end: u64) -> Option<(Sum, Place)> {
        let place = Place {
            at,
            long: number(&head[..8]),
            stored: number(&head[8..16]),
        };
        let right = Sum::of(&head[..48]).0[..8] == head[48..HEAD]
            && place.long <= BIGGEST
            && place.stored <= place.long
            && at.checked_add(place.stored)? <= end;
        right.then(|| (Sum(head[16..48].try_into().expect("32 bytes")), place))
    }

    /// Reads the block into `bytes`, which has its length.
    pub fn read(&self, file: &File, sum: &Sum, bytes: &mut [u8]) -> Result<()> {
        if self.stored < self.long {
            let mut small = vec![0; self.stored as usize];
            read_at(file, &mut small, self.at).context("a block can't be read")?;
            let long = zstd::bulk::decompress_to_buffer(&small, bytes).context("a block is damaged")?;
            ensure!(long == bytes.len(), "a block is damaged");
        } else {
            read_at(file, bytes, self.at).context("a block can't be read")?;
        }
        ensure!(Sum::of(bytes) == *sum, "a block is damaged");
        Ok(())
    }
}

fn number(bytes: &[u8]) -> u64 {
    u64::from_le_bytes(bytes.try_into().expect("8 bytes"))
}

/// What the list at the end says. None when there is none, or it is damaged.
pub(crate) fn listed(file: &File, long: u64) -> Option<HashMap<Sum, Place>> {
    let mut tail = [0; TAIL];
    let end = long.checked_sub(TAIL as u64)?;
    read_at(file, &mut tail, end).ok()?;
    let from = number(&tail[..8]);
    if tail[40..] != *END || from > end {
        return None;
    }
    let mut list = vec![0; (end - from) as usize];
    read_at(file, &mut list, from).ok()?;
    if Sum::of(&list).0 != tail[8..40] {
        return None;
    }
    let rows = list.as_chunks::<{ 8 + HEAD }>().0.iter();
    rows.map(|row| Place::of(&row[8..], number(&row[..8]), from)).collect()
}

/// The packs in a folder, by name.
pub fn packs(folder: &Path) -> Result<Vec<PathBuf>> {
    let mut all: Vec<_> = match fs::read_dir(folder) {
        Ok(all) => all.map(|e| Ok(e?.path())).collect::<Result<_>>()?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
        Err(e) => return Err(e.into()),
    };
    all.retain(|p: &PathBuf| p.extension().is_some_and(|e| e == "pack"));
    all.sort();
    Ok(all)
}

#[cfg(unix)]
pub(crate) fn write_at(file: &File, bytes: &[u8], at: u64) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::write_all_at(file, bytes, at)
}

#[cfg(unix)]
pub(crate) fn read_at(file: &File, bytes: &mut [u8], at: u64) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(file, bytes, at)
}

#[cfg(windows)]
pub(crate) fn write_at(file: &File, mut bytes: &[u8], mut at: u64) -> std::io::Result<()> {
    while !bytes.is_empty() {
        let n = std::os::windows::fs::FileExt::seek_write(file, bytes, at)?;
        if n == 0 {
            return Err(std::io::ErrorKind::WriteZero.into());
        }
        (bytes, at) = (&bytes[n..], at + n as u64);
    }
    Ok(())
}

#[cfg(windows)]
pub(crate) fn read_at(file: &File, mut bytes: &mut [u8], mut at: u64) -> std::io::Result<()> {
    while !bytes.is_empty() {
        let n = std::os::windows::fs::FileExt::seek_read(file, bytes, at)?;
        if n == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        (bytes, at) = (&mut bytes[n..], at + n as u64);
    }
    Ok(())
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
                assert!(pack.long(&sum).is_none() || pack.read(&sum).is_ok_and(|b| b == *block));
            }
        };
        right(4);
        let mut ends: Vec<usize> = PackFile::open(&path)
            .unwrap()
            .places
            .values()
            .map(|p| p.end() as usize)
            .collect();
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
