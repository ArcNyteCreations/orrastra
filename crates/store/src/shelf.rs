// SPDX-License-Identifier: GPL-3.0-or-later
//! What is kept until a person deletes it: the frames of simulations. The same files as the cache has, packs of blocks and logs
//! that say what a key stands for, but nothing here goes by itself. A damaged block costs only what hangs on it. Several
//! programs may write into one folder, each into files of its own, and all read those of all.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result, bail};

use crate::disk::{append, read_log};
use crate::pack_file::{self, FIRST, Place};
use crate::{Sum, lock};

/// A pack that has this much gets no more. They are few, for all of them stay open.
const FULL: u64 = 1 << 30;
const LOG: &str = "kept";
/// Whoever reads or writes here holds this file, together with the others. Whoever deletes holds it alone.
const HELD: &str = "held";

/// A folder with its blocks. Copies are the same one.
#[derive(Clone)]
pub struct Shelf(Arc<Inner>);

struct Inner {
    folder: PathBuf,
    writer: Mutex<Writer>,
    index: Mutex<Index>,
    held: Mutex<Option<File>>,
    /// What it takes on the disk, as far as it was seen.
    long: AtomicU64,
}

#[derive(Default)]
struct Writer {
    /// What our own files begin with.
    name: String,
    now: Option<(Arc<File>, u64)>,
    blocks: Vec<(Sum, Place)>,
    packs: u64,
    /// Something was written that may not be on the disk itself yet.
    fresh: bool,
}

#[derive(Default)]
struct Index {
    places: HashMap<Sum, Kept>,
    /// The same block once more: one was damaged and somebody wrote it anew, or two wrote it at once.
    twice: Vec<(Sum, Kept)>,
    /// By key: the record, and how long it is.
    keys: HashMap<[u8; 32], (Sum, u64)>,
    /// Each pack of others, and how much of it was seen. None: nothing more will come.
    packs: HashMap<PathBuf, (Arc<File>, Option<u64>)>,
    logs: HashMap<PathBuf, u64>,
    /// These could not be read, so they have to be written anew.
    bad: HashSet<Sum>,
}

/// A block here.
#[derive(Clone)]
pub(crate) struct Kept {
    file: Arc<File>,
    place: Place,
}

impl Kept {
    fn is(&self, other: &Kept) -> bool {
        Arc::ptr_eq(&self.file, &other.file) && self.place.at == other.place.at
    }
}

impl Shelf {
    /// Reads nothing yet: [`Shelf::look`] does.
    pub fn new(folder: &Path) -> Shelf {
        Shelf(Arc::new(Inner {
            folder: folder.into(),
            writer: Mutex::default(),
            index: Mutex::default(),
            held: Mutex::default(),
            long: AtomicU64::new(0),
        }))
    }

    pub fn folder(&self) -> &Path {
        &self.0.folder
    }

    /// From now on nobody else can delete here. Waits while somebody does. Where the drive knows no locks it goes on without.
    fn hold(&self) {
        let mut held = lock(&self.0.held);
        if held.is_none() && self.0.folder.is_dir() {
            *held = self.lock_file().ok().filter(|file| file.lock_shared().is_ok());
        }
    }

    /// Whether there is something kept in this folder, and nobody has it open, nor had `young` ago: whoever clears a folder lets
    /// go of it for a moment, see [`Shelf::clear_but`].
    pub fn is_left(folder: &Path, young: Duration) -> bool {
        let held = OpenOptions::new().write(true).open(folder.join(HELD));
        let is_old = |held: &File| {
            let touched = held.metadata().and_then(|about| about.modified());
            touched.is_ok_and(|at| at.elapsed().is_ok_and(|ago| ago >= young))
        };
        // the lock first: who clears sets the time and then lets go, so an old time read before could no longer hold
        held.is_ok_and(|held| held.try_lock().is_ok() && is_old(&held))
    }

    fn lock_file(&self) -> io::Result<File> {
        let path = self.0.folder.join(HELD);
        OpenOptions::new().write(true).create(true).truncate(false).open(path)
    }

    /// Takes in what is there and was not seen yet. Says whether that was anything. Reads files, so for jobs.
    pub fn look(&self) -> Result<bool> {
        self.hold();
        self.take_in()
    }

    fn take_in(&self) -> Result<bool> {
        let all = match fs::read_dir(&self.0.folder) {
            Ok(all) => all.map(|e| Ok(e?.path())).collect::<io::Result<Vec<_>>>()?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => vec![],
            Err(e) => return Err(e.into()),
        };
        let long = all.iter().filter_map(|path| Some(fs::metadata(path).ok()?.len())).sum();
        self.0.long.store(long, Ordering::Relaxed);
        let own = lock(&self.0.writer).name.clone();
        let is_own =
            |path: &Path| !own.is_empty() && path.file_name().is_some_and(|n| n.to_string_lossy().starts_with(&own));
        let with = |ending: &'static str| {
            let ends = move |p: &&PathBuf| p.extension().is_some_and(|e| e == ending);
            let mut all: Vec<_> = all.iter().filter(ends).filter(|p| !is_own(p)).cloned().collect();
            all.sort();
            all
        };
        let mut index = lock(&self.0.index);
        let before = index.keys.len();
        // The logs first: what they name is in the packs by then.
        for log in with(LOG) {
            let from = index.logs.get(&log).copied().unwrap_or(0);
            let (entries, end) = read_log(&log, from);
            index
                .keys
                .extend(entries.into_iter().map(|(key, record, long)| (key, (record, long))));
            index.logs.insert(log, end);
        }
        for pack in with("pack") {
            let _ = index.read_more(&pack); // one that can't be read has nothing for us
        }
        Ok(index.keys.len() > before)
    }

    /// Whether a block is here.
    pub fn holds(&self, sum: &Sum) -> bool {
        lock(&self.0.index).places.contains_key(sum)
    }

    /// Reads a block, and lets go of it when it is damaged.
    pub fn check(&self, sum: &Sum) {
        while let Some(at) = self.find(sum) {
            let Ok(long) = usize::try_from(at.place.long) else {
                return;
            };
            if self.read(sum, &at, &mut vec![0; long]).is_ok() {
                return;
            }
        }
    }

    pub(crate) fn find(&self, sum: &Sum) -> Option<Kept> {
        lock(&self.0.index).places.get(sum).cloned()
    }

    /// Reads a block. One that can't be read is not here any more, and with it nothing that hangs on it, unless there is another.
    pub(crate) fn read(&self, sum: &Sum, at: &Kept, into: &mut [u8]) -> Result<()> {
        let did = at.place.read(&at.file, sum, into);
        if did.is_err() {
            let mut index = lock(&self.0.index);
            // only the copy that was read: somebody may have written it anew meanwhile
            index.twice.retain(|(s, other)| s != sum || !other.is(at));
            if index.places.get(sum).is_some_and(|there| there.is(at)) {
                index.places.remove(sum);
                if let Some(i) = index.twice.iter().position(|(s, _)| s == sum) {
                    let (_, other) = index.twice.swap_remove(i);
                    index.places.insert(*sum, other);
                } else {
                    index.bad.insert(*sum);
                }
            }
        }
        did
    }

    /// Somebody else found all there is of this block damaged. It is written anew when somebody has it again.
    pub fn forget(&self, sum: Sum) {
        let mut index = lock(&self.0.index);
        index.twice.retain(|(s, _)| *s != sum);
        index.places.remove(&sum);
        index.bad.insert(sum);
    }

    /// Those that were found damaged.
    pub fn damaged(&self) -> Vec<Sum> {
        lock(&self.0.index).bad.iter().copied().collect()
    }

    /// Whether something is kept under this key. Takes no time.
    pub fn has(&self, key: &[u8; 32]) -> bool {
        let index = lock(&self.0.index);
        index
            .keys
            .get(key)
            .is_some_and(|(record, _)| index.places.contains_key(record))
    }

    pub fn keys(&self) -> Vec<[u8; 32]> {
        lock(&self.0.index).keys.keys().copied().collect()
    }

    /// What is told under a key.
    pub fn record(&self, key: &[u8; 32]) -> Option<Vec<u8>> {
        let (sum, long) = *lock(&self.0.index).keys.get(key)?;
        // the log may say anything, and there is room only for what is there
        let at = self.find(&sum).filter(|at| at.place.long == long)?;
        let mut record = vec![0; usize::try_from(long).ok()?];
        self.read(&sum, &at, &mut record).ok()?;
        Some(record)
    }

    /// Something that hangs on this record is gone, so it doesn't count until it is put here anew.
    pub fn drop_key(&self, key: &[u8; 32]) {
        lock(&self.0.index).keys.remove(key);
    }

    /// Writes a block, unless it is here.
    pub(crate) fn write(&self, sum: &Sum, bytes: &[u8]) -> Result<Kept> {
        if let Some(there) = self.find(sum) {
            return Ok(there);
        }
        let stored = pack_file::squeezed(bytes);
        let mut writer = lock(&self.0.writer);
        if writer
            .now
            .as_ref()
            .is_some_and(|(_, end)| end + stored.len() as u64 > FULL && *end > FIRST)
        {
            writer.finish()?;
        }
        if writer.now.is_none() {
            fs::create_dir_all(&self.0.folder)?;
            self.hold();
            writer.begin(&self.0.folder)?;
        }
        let (file, end) = writer.now.as_mut().expect("just begun");
        let place = pack_file::write_block(file, *end, sum, bytes.len() as u64, &stored)?;
        self.0.long.fetch_add(place.end() - *end, Ordering::Relaxed);
        *end = place.end();
        let kept = Kept {
            file: file.clone(),
            place,
        };
        writer.blocks.push((*sum, place));
        writer.fresh = true;
        let mut index = lock(&self.0.index);
        index.bad.remove(sum);
        index.places.insert(*sum, kept.clone());
        Ok(kept)
    }

    /// Notes what a key stands for. All blocks that the record names are here already.
    pub(crate) fn note(&self, key: &[u8; 32], record: &[u8]) -> Result<()> {
        let sum = Sum::of(record);
        self.write(&sum, record)?;
        let mut writer = lock(&self.0.writer);
        // the block may have been here while its line was lost, so nothing of ours is begun yet
        let log = self.0.folder.join(format!("{}.{LOG}", writer.name()));
        writer.fresh = true;
        append(&log, &[(*key, sum, record.len() as u64)])?;
        lock(&self.0.index).keys.insert(*key, (sum, record.len() as u64));
        Ok(())
    }

    /// Sees that all of it is on the disk itself, so a power cut costs nothing from before this.
    pub fn settle(&self) -> Result<()> {
        let mut writer = lock(&self.0.writer);
        if !writer.fresh {
            return Ok(());
        }
        if let Some((file, _)) = &writer.now {
            file.sync_all()?;
        }
        let log = self.0.folder.join(format!("{}.{LOG}", writer.name()));
        OpenOptions::new().append(true).create(true).open(log)?.sync_all()?;
        writer.fresh = false;
        Ok(())
    }

    /// What it took on the disk when it was looked at last. Takes no time.
    pub fn long(&self) -> u64 {
        self.0.long.load(Ordering::Relaxed)
    }

    /// What it takes on the disk.
    pub fn bytes(&self) -> u64 {
        let all = fs::read_dir(&self.0.folder).into_iter().flatten().flatten();
        all.filter_map(|e| Some(e.metadata().ok()?.len())).sum()
    }

    /// Puts all of it into another folder too. Where the drive can, both have the same files, which takes no time and no room.
    /// `goes_on` is asked before each file that has to be copied.
    pub fn hand_to(&self, folder: &Path, goes_on: impl Fn() -> Result<()>) -> Result<()> {
        lock(&self.0.writer).finish()?;
        let files = match fs::read_dir(&self.0.folder) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            files => files?.map(|e| Ok(e?.path())).collect::<io::Result<Vec<_>>>()?,
        };
        let (logs, mut all): (Vec<_>, Vec<_>) =
            files.into_iter().partition(|f| f.extension().is_some_and(|e| e == LOG));
        all.extend(logs); // last: what they name is there then
        // the other folder has a lock of its own
        all.retain(|f| f.file_name() != Some(HELD.as_ref()) && f.extension().is_some_and(|e| e != "part"));
        if all.is_empty() {
            return Ok(());
        }
        fs::create_dir_all(folder)?;
        for from in all {
            let to = folder.join(from.file_name().context("a file has a name")?);
            // The same, for no two have the same name by chance. Somebody may have written more since it was copied.
            if fs::metadata(&to).is_ok_and(|there| fs::metadata(&from).is_ok_and(|here| there.len() >= here.len())) {
                continue;
            }
            if fs::hard_link(&from, &to).is_err() {
                goes_on()?;
                let part = to.with_extension("part");
                fs::copy(&from, &part)?;
                File::open(&part)?.sync_all()?;
                fs::rename(&part, &to)?;
            }
        }
        Ok(())
    }

    /// Deletes everything but these keys, each with the blocks its record names. Refused while another Orrastra has them open.
    pub fn clear_but(&self, keep: &[([u8; 32], Vec<Sum>)]) -> Result<()> {
        let mut held = lock(&self.0.held);
        if !self.0.folder.is_dir() {
            return Ok(());
        }
        // from here to the end nobody may hold it for moments: the time on the file says that somebody is there
        let alone = self.lock_file()?;
        let _ = alone.set_modified(SystemTime::now());
        drop(held.take());
        // a process that simulated for us may need a moment to end
        let until = Instant::now() + Duration::from_secs(1);
        let is_held = loop {
            match alone.try_lock() {
                Err(TryLockError::WouldBlock) if Instant::now() < until => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                did => break matches!(did, Err(TryLockError::WouldBlock)),
            }
        };
        if is_held {
            drop(alone);
            *held = self.lock_file().ok().filter(|file| file.try_lock_shared().is_ok());
            bail!(
                "Another Orrastra has this scene open, or is just ending. Close it there, or try again in half a minute"
            );
        }
        let did = self.clear(keep);
        let _ = alone.set_modified(SystemTime::now());
        drop(alone);
        *held = self.lock_file().ok().filter(|file| file.lock_shared().is_ok());
        did
    }

    fn clear(&self, keep: &[([u8; 32], Vec<Sum>)]) -> Result<()> {
        lock(&self.0.writer).finish()?;
        self.take_in()?;
        let old: Vec<PathBuf> = match fs::read_dir(&self.0.folder) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            files => files?.map(|e| Ok(e?.path())).collect::<io::Result<_>>()?,
        };
        let new = Shelf::new(&self.0.folder);
        *lock(&new.0.held) = Some(self.lock_file()?); // ours, and not to be waited for
        for (key, blocks) in keep {
            for sum in blocks {
                let at = self
                    .find(sum)
                    .context("A kept frame is damaged, so nothing was deleted")?;
                let mut bytes = vec![0; at.place.long as usize];
                self.read(sum, &at, &mut bytes)?;
                new.write(sum, &bytes)?;
            }
            new.note(
                key,
                &self
                    .record(key)
                    .context("A kept frame is damaged, so nothing was deleted")?,
            )?;
        }
        new.settle()?;
        lock(&new.0.writer).finish()?;
        for file in old
            .iter()
            .filter(|f| f.is_file() && f.file_name() != Some(HELD.as_ref()))
        {
            fs::remove_file(file)?;
        }
        let new = std::mem::take(&mut *lock(&new.0.index));
        *lock(&self.0.index) = new;
        *lock(&self.0.writer) = Writer::default();
        self.0.long.store(self.bytes(), Ordering::Relaxed);
        Ok(())
    }
}

impl Writer {
    fn name(&mut self) -> &str {
        if self.name.is_empty() {
            let mut chance = [0; 8];
            getrandom::fill(&mut chance).expect("every system we run on has a source of chance");
            self.name = format!("{:016x}", u64::from_le_bytes(chance));
        }
        &self.name
    }

    fn begin(&mut self, folder: &Path) -> Result<()> {
        self.packs += 1;
        let number = self.packs;
        let path = folder.join(format!("{}-{number}.pack", self.name()));
        let file = OpenOptions::new().read(true).write(true).create_new(true).open(path)?;
        let end = pack_file::begin(&file)?;
        self.now = Some((Arc::new(file), end));
        Ok(())
    }

    fn finish(&mut self) -> Result<()> {
        let Some((file, end)) = self.now.take() else {
            return Ok(());
        };
        pack_file::write_list(&file, end, &std::mem::take(&mut self.blocks))?;
        Ok(file.sync_all()?)
    }
}

impl Index {
    fn read_more(&mut self, pack: &Path) -> Result<()> {
        if !self.packs.contains_key(pack) {
            self.packs
                .insert(pack.into(), (Arc::new(File::open(pack)?), Some(FIRST)));
        }
        let (file, seen) = self.packs.get_mut(pack).expect("just put there");
        let Some(from) = *seen else { return Ok(()) };
        let long = file.metadata()?.len();
        let more: Vec<(Sum, Place)> = match pack_file::listed(file, long) {
            Some(all) => {
                *seen = None;
                all.into_iter().filter(|(_, place)| place.at >= from).collect()
            }
            None => {
                let (more, end) = pack_file::scan(file, from, long)?;
                *seen = Some(end);
                more
            }
        };
        let file = file.clone();
        for (sum, place) in more {
            let kept = Kept {
                file: file.clone(),
                place,
            };
            self.bad.remove(&sum); // somebody wrote it anew
            if let Some(other) = self.places.insert(sum, kept) {
                self.twice.push((sum, other));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(shelf: &Shelf, i: u8) -> ([u8; 32], Sum, Vec<u8>) {
        let bytes: Vec<u8> = (0..5000u32)
            .flat_map(|x| (x * 7919 + u32::from(i)).to_le_bytes())
            .collect();
        let sum = Sum::of(&bytes);
        shelf.write(&sum, &bytes).unwrap();
        let key = [i; 32];
        shelf.note(&key, &[&[i][..], &sum.0].concat()).unwrap();
        (key, sum, bytes)
    }

    /// A power cut can take the line of a frame whose blocks are there, and a stranger's file may say anything.
    #[test]
    fn a_line_that_is_lost_or_wrong_costs_nothing_for_good() {
        let folder = tempfile::tempdir().unwrap();
        let (key, ..) = put(&Shelf::new(folder.path()), 1);
        for f in fs::read_dir(folder.path()).unwrap().map(|f| f.unwrap().path()) {
            if f.extension().is_some_and(|e| e == LOG) {
                fs::write(f, b"").unwrap();
            }
        }
        let next = |there: bool| {
            let shelf = Shelf::new(folder.path());
            shelf.look().unwrap();
            assert_eq!(shelf.has(&key), there);
            shelf
        };
        let again = next(false);
        put(&again, 1);
        again.settle().unwrap();
        let record = Sum::of(&next(true).record(&key).unwrap());
        append(&folder.path().join("zz.kept"), &[([7; 32], record, 1 << 46)]).unwrap();
        assert!(next(true).record(&[7; 32]).is_none());
    }

    fn read(shelf: &Shelf, sum: &Sum) -> Option<Vec<u8>> {
        let at = shelf.find(sum)?;
        let mut bytes = vec![0; at.place.long as usize];
        shelf.read(sum, &at, &mut bytes).ok()?;
        Some(bytes)
    }

    /// A night's run hangs on it: others see each frame as it comes, a damaged block costs its own frame and is healed by
    /// putting it again, and deleting leaves what is to stay.
    #[test]
    fn what_is_kept_stays_until_it_is_deleted() {
        let folder = tempfile::tempdir().unwrap();
        let (here, there) = (folder.path().join("a"), folder.path().join("b"));
        let (writer, reader) = (Shelf::new(&here), Shelf::new(&here));
        assert!(!reader.look().unwrap(), "there is no folder yet");
        let mut all = vec![];
        for i in 0..5 {
            all.push(put(&writer, i));
            assert!(reader.look().unwrap());
            let (key, sum, bytes) = &all[usize::from(i)];
            assert!(reader.has(key) && reader.record(key).unwrap()[0] == i);
            assert_eq!(read(&reader, sum).as_ref(), Some(bytes));
        }
        writer.settle().unwrap();
        writer.hand_to(&there, || Ok(())).unwrap();
        // the same files, so damage is in both
        let pack = pack_file::packs(&here).unwrap().remove(0);
        let at = writer.find(&all[2].1).unwrap().place.at;
        pack_file::write_at(&OpenOptions::new().write(true).open(pack).unwrap(), &[9, 9, 9], at).unwrap();
        let other = Shelf::new(&there);
        other.look().unwrap();
        let long = |path: &PathBuf| fs::metadata(path).unwrap().len();
        let on_disk: u64 = pack_file::packs(&there).unwrap().iter().map(long).sum();
        assert!(other.long() >= on_disk, "a person is told what they take");
        for (i, (_, sum, bytes)) in all.iter().enumerate() {
            assert_eq!(read(&other, sum).as_ref() == Some(bytes), i != 2);
        }
        assert_eq!(other.damaged(), [all[2].1]);
        put(&other, 2);
        assert!(read(&other, &all[2].1).is_some());
        let again = Shelf::new(&there);
        again.look().unwrap();
        // whichever of the two it finds first
        assert!(read(&again, &all[2].1).or_else(|| read(&again, &all[2].1)).is_some());
        let clear = || other.clear_but(&[(all[4].0, vec![all[4].1])]);
        assert!(clear().unwrap_err().to_string().contains("Another Orrastra"));
        drop(again);
        clear().unwrap();
        assert!(other.has(&all[4].0) && !other.has(&all[1].0));
        let last = Shelf::new(&there);
        last.look().unwrap();
        assert_eq!(
            (last.keys(), read(&last, &all[4].1)),
            (vec![all[4].0], Some(all[4].2.clone()))
        );
        reader.look().unwrap();
        assert!(read(&reader, &all[0].1).is_some(), "the other folder has its own");
    }
    /// Clearing lets go of the folder for a moment. Another Orrastra that looks for folders left behind right then would delete it.
    #[test]
    fn a_folder_that_was_just_cleared_is_not_left_behind() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("frames");
        fs::create_dir(&folder).unwrap();
        let shelf = Shelf::new(&folder);
        shelf.look().unwrap();
        let long_ago = SystemTime::now() - Duration::from_secs(3600);
        shelf.lock_file().unwrap().set_modified(long_ago).unwrap();
        shelf.clear_but(&[]).unwrap();
        drop(shelf);
        assert!(!Shelf::is_left(&folder, Duration::from_secs(60)));
        assert!(Shelf::is_left(&folder, Duration::ZERO));
    }

    #[test]
    fn a_folder_is_never_left_behind_while_it_is_being_cleared() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("frames");
        fs::create_dir(&folder).unwrap();
        let shelf = Shelf::new(&folder);
        shelf.look().unwrap();
        use std::sync::atomic::{AtomicBool, Ordering};
        let done = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let another = scope.spawn(|| {
                let mut taken = 0;
                while !done.load(Ordering::Acquire) {
                    taken += usize::from(Shelf::is_left(&folder, Duration::from_secs(60)));
                    std::thread::yield_now();
                }
                taken
            });
            let until = Instant::now() + Duration::from_millis(500);
            while Instant::now() < until {
                let long_ago = SystemTime::now() - Duration::from_secs(90_000);
                shelf.lock_file().unwrap().set_modified(long_ago).unwrap();
                shelf.clear_but(&[]).unwrap();
            }
            done.store(true, Ordering::Release);
            assert_eq!(another.join().unwrap(), 0);
        });
    }
}
