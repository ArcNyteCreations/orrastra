// SPDX-License-Identifier: GPL-3.0-or-later
//! How far a picture is, on the disk: its sums, to go on from after a crash. There are two files and they are written in turn, so one of
//! them is always whole, wherever the power fails. Of the one that is written only what changed since it was written last is.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use bytemuck::{Pod, Zeroable};
use orrastra_render::{Holds, Saved};

/// The first save comes after so long.
const FIRST: Duration = Duration::from_secs(60);
/// More than this is not written in an hour, or a long render would wear the drive out.
const MOST_AN_HOUR: u64 = 24_000_000_000;

const WORD: [u8; 8] = *b"ORRSUM02";
/// One piece, as it lies in memory.
const PIECE: usize = 1 << 20;
const HEAD: u64 = size_of::<Head>() as u64;
const ENTRY: u64 = size_of::<Entry>() as u64;

#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
#[repr(C)]
struct Head {
    word: [u8; 8],
    /// Of which picture: everything it depends on, in one sum.
    of: [u8; 32],
    size: [u32; 2],
    /// See [`Holds`]: 1 for its kinds of light, and 2 for its rounds.
    holds: u64,
    samples: u64,
    /// How long it was worked on, in milliseconds.
    spent: u64,
    /// The higher one is the newer file.
    turn: u64,
    pieces: u64,
    /// Of all this and of the pieces' entries, with zeros here.
    sum: [u8; 32],
}

/// Where a piece lies in the file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
#[repr(C)]
struct Entry {
    at: u64,
    long: u32,
    /// How long it may get there.
    room: u32,
    /// Of what it is unpacked.
    sum: [u8; 32],
}

/// When how far a picture is gets written down.
pub struct Pace {
    every: Duration,
}

impl Pace {
    pub fn new(every: Duration) -> Pace {
        Pace { every }
    }

    /// Whether it is time, so long after the picture was begun or gone on with, or after the last save, which wrote so much.
    pub fn is_due(&self, since: Duration, last: Option<u64>) -> bool {
        match last {
            None => since >= FIRST.min(self.every),
            Some(bytes) => {
                let many = (MOST_AN_HOUR / bytes.max(1)).clamp(1, 3600); // whole saves that fit an hour
                since >= self.every.max(Duration::from_secs(3600 / many))
            }
        }
    }
}

/// The two files, for whoever writes them.
pub struct SumsFiles {
    paths: [PathBuf; 2],
    /// What this process wrote into each, as long as it is whole.
    there: [Option<(Head, Vec<Entry>)>; 2],
    turn: u64,
}

/// What a file held.
pub struct Kept {
    pub saved: Saved,
    pub spent: Duration,
}

fn sum(head: &Head, all: &[Entry]) -> [u8; 32] {
    let head = Head { sum: [0; 32], ..*head };
    let mut sum = blake3::Hasher::new();
    sum.update(bytemuck::bytes_of(&head)).update(bytemuck::cast_slice(all));
    *sum.finalize().as_bytes()
}

fn pieces(parts: &[Vec<u8>]) -> impl Iterator<Item = &[u8]> {
    parts.iter().flat_map(|part| part.chunks(PIECE))
}

impl SumsFiles {
    pub fn new(paths: [PathBuf; 2]) -> SumsFiles {
        let turn = paths
            .iter()
            .filter_map(|p| Some(read_head(&mut File::open(p).ok()?).ok()?.0.turn));
        SumsFiles {
            turn: turn.max().unwrap_or(0),
            paths,
            there: [None, None],
        }
    }

    /// The newest that is whole and of this picture.
    pub fn read(&mut self, of: [u8; 32]) -> Option<Kept> {
        let mut all: Vec<_> = self
            .paths
            .iter()
            .filter_map(|p| Some((read_head(&mut File::open(p).ok()?).ok()?, p)))
            .collect();
        all.retain(|((head, _), _)| head.of == of);
        all.sort_by_key(|((head, _), _)| std::cmp::Reverse(head.turn));
        let mut all = all.into_iter();
        let (turn, kept) =
            all.find_map(|((h, entries), path)| Some((h.turn, read_pieces(path, &h, &entries).ok()?)))?;
        self.turn = turn; // so the next one goes into the other file, whatever that says of itself
        Some(kept)
    }

    /// Writes it down in place of the older one. Gives how many bytes went to the disk.
    pub fn write(&mut self, of: [u8; 32], saved: &Saved, spent: Duration) -> Result<u64> {
        let turn = self.turn + 1; // which counts only at the end: after a failure the same file is tried, and the whole one stays
        let which = (turn % 2) as usize;
        let before = self.there[which].take(); // from here on it is half there
        let path = &self.paths[which];
        let many = pieces(saved.parts()).count();
        let begin = HEAD + ENTRY * many as u64;
        let mut entries = match before {
            Some((head, entries)) if head.of == of && entries.len() == many => entries,
            _ => vec![Entry::default(); many],
        };
        let fresh = entries.first().is_none_or(|e| e.room == 0);
        let mut file = File::options()
            .create(true)
            .truncate(fresh)
            .read(true)
            .write(true)
            .open(path)?;
        file.write_all(&[0; 8])?;
        file.sync_data()?; // nobody takes it for whole any more
        let mut end = entries
            .iter()
            .map(|e| e.at + u64::from(e.room))
            .max()
            .unwrap_or(0)
            .max(begin);
        let mut wrote = begin;
        for (entry, piece) in entries.iter_mut().zip(pieces(saved.parts())) {
            let sum = *blake3::hash(piece).as_bytes();
            if entry.room > 0 && entry.sum == sum {
                continue;
            }
            let packed = zstd::bulk::compress(piece, 1)?;
            if packed.len() > entry.room as usize {
                // a little more than now, as sums grow
                let room = (packed.len() + packed.len() / 8).min(zstd::zstd_safe::compress_bound(PIECE)) as u32;
                (entry.at, entry.room) = (end, room);
                end += u64::from(room);
            }
            (entry.long, entry.sum) = (packed.len() as u32, sum);
            file.seek(SeekFrom::Start(entry.at))?;
            file.write_all(&packed)?;
            wrote += packed.len() as u64;
        }
        let mut head = Head {
            word: WORD,
            of,
            size: saved.size(),
            holds: u64::from(saved.holds().kinds) | u64::from(saved.holds().rounds) << 1,
            samples: saved.samples(),
            spent: spent.as_millis() as u64,
            turn,
            pieces: many as u64,
            sum: [0; 32],
        };
        head.sum = sum(&head, &entries);
        file.seek(SeekFrom::Start(HEAD))?;
        file.write_all(bytemuck::cast_slice(&entries))?;
        file.sync_data()?;
        file.seek(SeekFrom::Start(0))?;
        file.write_all(bytemuck::bytes_of(&head))?;
        file.sync_data()?;
        self.turn = turn;
        // pieces that moved leave holes; when there are too many, all is written anew next time
        let used: u64 = entries.iter().map(|e| u64::from(e.room)).sum();
        self.there[which] = (end - begin < used + used / 4).then_some((head, entries));
        Ok(wrote)
    }
}

fn read_head(file: &mut File) -> Result<(Head, Vec<Entry>)> {
    let mut head = Head::zeroed();
    file.read_exact(bytemuck::bytes_of_mut(&mut head))?;
    ensure!(head.word == WORD && head.pieces < 1 << 24, "not whole");
    let mut entries = vec![Entry::default(); head.pieces as usize];
    file.read_exact(bytemuck::cast_slice_mut(&mut entries))?;
    ensure!(sum(&head, &entries) == head.sum, "not whole");
    Ok((head, entries))
}

fn read_pieces(path: &PathBuf, head: &Head, entries: &[Entry]) -> Result<Kept> {
    let mut file = File::open(path)?;
    let mut entries = entries.iter();
    let mut parts = vec![];
    let holds = Holds {
        kinds: head.holds & 1 != 0,
        rounds: head.holds & 2 != 0,
    };
    for long in Saved::lengths(head.size, holds) {
        let mut part = Vec::with_capacity(long as usize);
        while (part.len() as u64) < long {
            let entry = entries.next().context("a piece is missing")?;
            let mut packed = vec![0; entry.long as usize];
            file.seek(SeekFrom::Start(entry.at))?;
            file.read_exact(&mut packed)?;
            let piece = zstd::bulk::decompress(&packed, PIECE)?;
            ensure!(*blake3::hash(&piece).as_bytes() == entry.sum, "a piece is damaged");
            part.extend_from_slice(&piece);
        }
        parts.push(part);
    }
    let saved = Saved::of(head.size, head.samples, holds, parts).context("the pieces don't fit together")?;
    Ok(Kept {
        saved,
        spent: Duration::from_millis(head.spent),
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    const SIZE: [u32; 2] = [300, 200];
    const ALL: Holds = Holds {
        kinds: true,
        rounds: true,
    };

    fn saved(turn: u8) -> Saved {
        let mut parts: Vec<Vec<u8>> = Saved::lengths(SIZE, ALL)
            .into_iter()
            .map(|l| vec![0; l as usize])
            .collect();
        let mut x = u32::from(turn) + 1;
        for byte in parts[0].iter_mut().step_by(5) {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *byte = (x >> 24) as u8;
        }
        Saved::of(SIZE, u64::from(turn), ALL, parts).unwrap()
    }

    fn files(folder: &std::path::Path) -> SumsFiles {
        SumsFiles::new([folder.join("a"), folder.join("b")])
    }

    /// Killed at any byte of a save, what the one before wrote is still there.
    #[test]
    fn half_a_save_costs_only_that_save() {
        let folder = tempfile::tempdir().unwrap();
        let mut writes = files(folder.path());
        let second = Duration::from_secs(1);
        for turn in 1..=4 {
            writes.write([7; 32], &saved(turn), second * u32::from(turn)).unwrap();
        }
        let kept = files(folder.path()).read([7; 32]).unwrap();
        assert!(kept.saved == saved(4) && kept.spent == second * 4);
        assert!(files(folder.path()).read([8; 32]).is_none(), "it is another picture");
        // the newest is in "a", as turn 4 is even
        let whole = fs::read(folder.path().join("a")).unwrap();
        for at in [0, 9, 100, 200, whole.len() / 2] {
            let mut half = whole.clone();
            half[at] ^= 1;
            fs::write(folder.path().join("a"), &half).unwrap();
            assert!(
                files(folder.path()).read([7; 32]).unwrap().saved == saved(3),
                "byte {at}"
            );
            fs::write(folder.path().join("a"), &whole[..at]).unwrap();
            assert!(
                files(folder.path()).read([7; 32]).unwrap().saved == saved(3),
                "cut at {at}"
            );
        }
        // whoever goes on doesn't write over the only one that is whole
        let mut next = files(folder.path());
        assert!(next.read([7; 32]).unwrap().saved == saved(3));
        let before = fs::read(folder.path().join("b")).unwrap();
        next.write([7; 32], &saved(9), second).unwrap();
        assert!(fs::read(folder.path().join("b")).unwrap() == before);
    }

    /// As on a full drive. Two failures took both files.
    #[test]
    fn saves_that_fail_leave_the_newest_alone() {
        let folder = tempfile::tempdir().unwrap();
        let mut writes = files(folder.path());
        for turn in 1..=2 {
            writes.write([7; 32], &saved(turn), Duration::ZERO).unwrap();
        }
        let next = folder.path().join("b");
        fs::remove_file(&next).unwrap();
        fs::create_dir(&next).unwrap(); // nothing can be written there
        for turn in 3..=5 {
            assert!(writes.write([7; 32], &saved(turn), Duration::ZERO).is_err());
            assert!(files(folder.path()).read([7; 32]).unwrap().saved == saved(2));
        }
        fs::remove_dir(&next).unwrap();
        writes.write([7; 32], &saved(6), Duration::ZERO).unwrap();
        assert!(files(folder.path()).read([7; 32]).unwrap().saved == saved(6));
    }

    #[test]
    fn what_did_not_change_is_not_written_again() {
        let folder = tempfile::tempdir().unwrap();
        let mut writes = files(folder.path());
        let mut write = |turn| writes.write([7; 32], &saved(turn), Duration::ZERO).unwrap();
        let (first, _, again) = (write(1), write(1), write(1));
        assert!(again < first / 20, "{again} of {first}");
    }

    /// An hour of a still: no more than 12 saves, however large, and no more than 24 GB.
    #[test]
    fn an_hour_spares_the_drive() {
        for bytes in [1 << 20, 2_000_000_000, 7_000_000_000] {
            let pace = Pace::new(Duration::from_secs(300));
            let (mut last, mut at, mut saves) = (None, 0, 0);
            for second in 0..3600 {
                if pace.is_due(Duration::from_secs(second - at), last) {
                    (last, at, saves) = (Some(bytes), second, saves + 1);
                }
            }
            assert!(
                (1..=12).contains(&saves) && saves * bytes <= MOST_AN_HOUR,
                "{saves} saves of {bytes}"
            );
        }
    }
}
