// SPDX-License-Identifier: GPL-3.0-or-later
//! The folder results go to. Every Orrastra that runs writes files of its own there and reads those of all: packs of blocks, and
//! a log that says which result a key stands for. All of it may be gone at any moment, because someone cleared it, and nothing
//! but time is lost then.
//!
//! Locks are taken in this order: `writer`, `looker`, the `blocks` of a pack, `index`. Nobody takes another while they hold one that
//! is not named here.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result};

use crate::pack_file::{self, FIRST, Place, read_at, write_at};
use crate::{Drive, Sum, lock, size};

/// A pack that has this much gets no more. One is cleared as a whole, so small ones give room back sooner.
const FULL: u64 = 64 << 20;
/// Of the drive. Results that are only kept for later never take the last of it.
const FREE: u64 = 15; // percent
/// And no more than this, or a big drive would count as full with hundreds of GB free.
const FREE_MOST: u64 = 50 << 30;
/// What even the results that are needed now leave free, so that the person can still save.
const LAST: u64 = 1 << 30;
const OPEN: usize = 300; // files at a time; some systems allow a thousand
/// How often it is written down that a pack was used.
const TOUCH: Duration = Duration::from_secs(600);
const LOOK: Duration = Duration::from_secs(1);
/// In the log: the key, the sum of the record, how long that is, and a check of these.
const ENTRY: usize = 80;

pub(crate) struct Disk {
    folder: PathBuf,
    /// What the files of this one begin with.
    name: String,
    /// Kept when the program ends, for the next time.
    stays: bool,
    /// Says how much room a drive has.
    drive: fn(&Path) -> Option<Drive>,
    /// What had to be free on the drive when it was looked at last and was not, or 0.
    short: AtomicU64,
    most: AtomicU64,
    used: AtomicU64,
    writer: Mutex<Writer>,
    looker: Mutex<Looker>,
    index: Mutex<Index>,
    open: Mutex<VecDeque<Arc<Pack>>>,
    began: Instant,
}

#[derive(Default)]
struct Writer {
    now: Option<Growing>,
    packs: u64,
    /// Locked for as long as this one lives, so others know.
    alive: Option<File>,
}

struct Growing {
    pack: Arc<Pack>,
    file: Arc<File>,
    end: u64,
}

#[derive(Default)]
struct Looker {
    last: Option<Instant>,
    packs: HashMap<String, Arc<Pack>>,
    /// How much of each log was read.
    logs: HashMap<String, u64>,
}

#[derive(Default)]
struct Index {
    places: HashMap<Sum, Spot>,
    /// By key: the record of the result.
    results: HashMap<[u8; 32], (Sum, u64)>,
}

/// A file of blocks.
struct Pack {
    path: PathBuf,
    file: Mutex<Option<Arc<File>>>,
    blocks: Mutex<Vec<(Sum, Place)>>,
    /// Nothing more will come.
    whole: AtomicBool,
    /// It was deleted. Who has it open can still read it.
    gone: AtomicBool,
    /// Something in it could not be read, so nobody counts on the rest.
    bad: AtomicBool,
    /// How many blocks in memory count on it.
    users: AtomicUsize,
    touched: AtomicU64, // seconds since the disk was opened, and one
}

/// A block on the disk.
#[derive(Clone)]
pub(crate) struct Spot {
    pack: Arc<Pack>,
    place: Place,
}

/// The same for someone who counts on it: its pack is not cleared for as long as they do.
pub(crate) struct Used(Spot);

impl Used {
    /// Whether nobody else finds it any more, so it has to be written again to be kept.
    pub fn gone(&self) -> bool {
        self.0.pack.gone.load(Ordering::Relaxed)
    }

    pub fn bad(&self) -> bool {
        self.0.pack.bad.load(Ordering::Relaxed)
    }
}

impl Drop for Used {
    fn drop(&mut self) {
        self.0.pack.users.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Pack {
    fn new(path: PathBuf) -> Arc<Pack> {
        Arc::new(Pack {
            path,
            file: Mutex::default(),
            blocks: Mutex::default(),
            whole: AtomicBool::new(false),
            gone: AtomicBool::new(false),
            bad: AtomicBool::new(false),
            users: AtomicUsize::new(0),
            touched: AtomicU64::new(0),
        })
    }

    fn used(&self) -> bool {
        self.users.load(Ordering::Relaxed) > 0
    }
}

impl Disk {
    pub fn new(folder: PathBuf, stays: bool, most: u64, drive: fn(&Path) -> Option<Drive>) -> Disk {
        let mut chance = [0; 8];
        getrandom::fill(&mut chance).expect("every system we run on has a source of chance");
        Disk {
            folder,
            name: format!("{:016x}", u64::from_le_bytes(chance)),
            stays,
            drive,
            short: AtomicU64::new(0),
            most: AtomicU64::new(most),
            used: AtomicU64::new(0),
            writer: Mutex::default(),
            looker: Mutex::default(),
            index: Mutex::default(),
            open: Mutex::default(),
            began: Instant::now(),
        }
    }

    pub fn used(&self) -> u64 {
        self.used.load(Ordering::Relaxed)
    }

    pub fn most(&self) -> u64 {
        self.most.load(Ordering::Relaxed)
    }

    pub fn set(&self, most: u64) {
        self.most.store(most, Ordering::Relaxed);
        let _ = self.tidy(&mut lock(&self.looker), 0); // who writes next hears when there is too little
    }

    /// Where a block is, if it is there.
    pub fn find(&self, sum: &Sum) -> Option<Used> {
        let spot = lock(&self.index).places.get(sum).cloned()?;
        self.touch(&spot.pack);
        Some(self.count_on(spot))
    }

    fn count_on(&self, spot: Spot) -> Used {
        spot.pack.users.fetch_add(1, Ordering::Relaxed);
        Used(spot)
    }

    /// Writes a block, unless it is there. When it fails, nothing changed.
    pub fn write(&self, sum: &Sum, bytes: &[u8]) -> Result<Used> {
        if let Some(there) = self.find(sum) {
            return Ok(there);
        }
        let stored = pack_file::squeezed(bytes);
        let mut writer = lock(&self.writer);
        let full = FULL.min(self.most() / 4); // or a small limit would have no room for a second one
        writer.now.take_if(|now| now.pack.bad.load(Ordering::Relaxed));
        let is_full = |now: &Growing| now.end + stored.len() as u64 > full && now.end > FIRST;
        if writer.now.as_ref().is_some_and(is_full) {
            self.finish(&mut writer);
        }
        if writer.now.is_none() {
            self.begin(&mut writer, full.max(stored.len() as u64))?;
        }
        let now = writer.now.as_mut().expect("just begun");
        let place = pack_file::write_block(&now.file, now.end, sum, bytes.len() as u64, &stored)?;
        self.used.fetch_add(place.end() - now.end, Ordering::Relaxed);
        now.end = place.end();
        let spot = Spot {
            pack: now.pack.clone(),
            place,
        };
        let used = self.count_on(spot.clone());
        lock(&spot.pack.blocks).push((*sum, place));
        lock(&self.index).places.insert(*sum, spot);
        Ok(used)
    }

    /// Begins a pack that may get this big.
    fn begin(&self, writer: &mut Writer, big: u64) -> Result<()> {
        fs::create_dir_all(&self.folder)?;
        if self.stays && writer.alive.is_none() {
            let alive = File::create(self.folder.join(format!("{}.alive", self.name)))?;
            let _ = alive.lock(); // where a drive has no locks, others may take over our log too early, which costs little
            writer.alive = Some(alive);
        }
        self.tidy(&mut lock(&self.looker), big)?;
        writer.packs += 1;
        let name = format!("{}-{}.pack", self.name, writer.packs);
        let pack = Pack::new(self.folder.join(&name));
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&pack.path)?;
        let file = Arc::new(file);
        if let Err(e) = pack_file::begin(&file) {
            let _ = fs::remove_file(&pack.path);
            return Err(e);
        }
        *lock(&pack.file) = Some(file.clone());
        lock(&self.looker).packs.insert(name, pack.clone());
        writer.now = Some(Growing { pack, file, end: FIRST });
        Ok(())
    }

    /// Its list only makes the next start quicker, so nothing is lost when that can't be written.
    fn finish(&self, writer: &mut Writer) {
        let Some(now) = writer.now.take() else { return };
        now.pack.whole.store(true, Ordering::Relaxed);
        let _ = pack_file::write_list(&now.file, now.end, &lock(&now.pack.blocks));
        drop(now.file);
        self.opened(&now.pack);
    }

    /// Reads a block. When it can't be read or is not what it was, the pack goes: what else is in it may be no better, and one
    /// that stays would be found damaged again at every start.
    pub fn read(&self, sum: &Sum, at: &Used, into: &mut [u8]) -> Result<()> {
        let pack = &at.0.pack;
        let did = self.file(pack).and_then(|file| at.0.place.read(&file, sum, into));
        if did.is_err() && !pack.bad.swap(true, Ordering::Relaxed) {
            let _ = fs::remove_file(&pack.path);
            let name = pack.path.file_name().and_then(|name| name.to_str());
            self.gone(&mut lock(&self.looker), &[name.unwrap_or_default().into()]);
        }
        did
    }

    fn file(&self, pack: &Arc<Pack>) -> Result<Arc<File>> {
        {
            let mut file = lock(&pack.file);
            if let Some(file) = &*file {
                return Ok(file.clone());
            }
            // written to only to say when it was used last
            let both = OpenOptions::new().read(true).write(true).open(&pack.path);
            let new = Arc::new(both.or_else(|_| File::open(&pack.path))?);
            *file = Some(new);
        }
        self.opened(pack);
        self.file(pack)
    }

    /// Closes the file that is open for longest when there are too many.
    fn opened(&self, pack: &Arc<Pack>) {
        let mut open = lock(&self.open);
        open.push_back(pack.clone());
        if open.len() > OPEN {
            let first = open.pop_front().expect("there are many");
            drop(open);
            *lock(&first.file) = None;
        }
    }

    /// Notes that a pack is of use, for all who clear this folder, now and then.
    fn touch(&self, pack: &Arc<Pack>) {
        let now = self.began.elapsed().as_secs() + 1;
        let last = pack.touched.load(Ordering::Relaxed);
        if last != 0 && now - last < TOUCH.as_secs() {
            return;
        }
        pack.touched.store(now, Ordering::Relaxed);
        if let Ok(file) = self.file(pack) {
            let _ = file.set_modified(SystemTime::now());
        }
    }

    /// Whether the drive has room for results that nobody may ever ask for again.
    pub fn has_room(&self) -> bool {
        let short = (self.drive)(&self.folder).filter(|d| d.free <= leave(d));
        self.short.store(short.as_ref().map_or(0, leave), Ordering::Relaxed);
        self.stays && short.is_none()
    }

    /// How much has to be free on the drive before anything is kept for the next time, when that was not so a moment ago.
    pub fn short(&self) -> Option<u64> {
        Some(self.short.load(Ordering::Relaxed)).filter(|short| *short > 0)
    }

    /// Notes what a key stands for. All its blocks have to be here already.
    pub fn log(&self, key: &[u8; 32], record: &Sum, long: u64) -> Result<()> {
        let _one = lock(&self.writer);
        append(&self.log_path(), &[(*key, *record, long)])?;
        lock(&self.index).results.insert(*key, (*record, long));
        Ok(())
    }

    fn log_path(&self) -> PathBuf {
        self.folder.join(format!("{}.results", self.name))
    }

    /// The record of the result with this key.
    pub fn result(&self, key: &[u8; 32]) -> Option<(Sum, u64)> {
        let index = lock(&self.index);
        let record = *index.results.get(key)?;
        index.places.contains_key(&record.0).then_some(record)
    }

    pub fn forget(&self, key: &[u8; 32]) {
        lock(&self.index).results.remove(key);
    }

    /// Takes in what other Orrastras wrote since, once a second at most. The first time it goes through everything.
    pub fn look(&self) {
        let mut looker = lock(&self.looker);
        if !self.stays || looker.last.is_some_and(|last| last.elapsed() < LOOK) {
            return;
        }
        self.has_room();
        let first = looker.last.is_none();
        let files = files(&self.folder, false).unwrap_or_default(); // the whole folder may be gone
        for file in files.iter().filter(|f| f.is("pack") && !f.name.starts_with(&self.name)) {
            let known = looker.packs.entry(file.name.clone());
            let pack = known.or_insert_with(|| Pack::new(self.folder.join(&file.name))).clone();
            if !pack.whole.load(Ordering::Relaxed) {
                let _ = self.read_more(&pack); // one that can't be read has nothing for us
            }
        }
        // one that is gone, or shorter than it was, begins anew
        let still = |name: &str, read: u64| files.iter().any(|f| f.name == name && f.long >= read);
        looker.logs.retain(|name, read| still(name, *read));
        for file in files
            .iter()
            .filter(|f| f.is("results") && !f.name.starts_with(&self.name))
        {
            let at = looker.logs.entry(file.name.clone()).or_insert(0);
            let (entries, end) = read_log(&self.folder.join(&file.name), *at);
            *at = end;
            let mut index = lock(&self.index);
            for (key, record, long) in entries {
                index.results.insert(key, (record, long));
            }
        }
        let there: HashSet<&str> = files.iter().map(|f| &*f.name).collect();
        let gone: Vec<String> = looker
            .packs
            .keys()
            .filter(|n| !there.contains(&***n))
            .cloned()
            .collect();
        self.gone(&mut looker, &gone);
        self.used.store(files.iter().map(|f| f.long).sum(), Ordering::Relaxed);
        looker.last = Some(Instant::now());
        drop(looker);
        let mut writer = lock(&self.writer);
        if first {
            self.adopt(&writer, &files);
        }
        // Someone cleared the folder: what comes now goes where others find it.
        if writer.now.as_ref().is_some_and(|now| !now.pack.path.exists()) {
            writer.now = None;
        }
        if writer.alive.is_some() && !self.folder.join(format!("{}.alive", self.name)).exists() {
            writer.alive = None;
        }
    }

    /// The blocks of a pack that were not seen yet.
    fn read_more(&self, pack: &Arc<Pack>) -> Result<()> {
        let file = self.file(pack)?;
        let long = file.metadata()?.len();
        let mut blocks = lock(&pack.blocks);
        let from = blocks.last().map_or(FIRST, |(_, place)| place.end());
        let (more, whole) = match pack_file::listed(&file, long) {
            Some(all) => (all.into_iter().filter(|(_, place)| place.at >= from).collect(), true),
            None => (pack_file::scan(&file, from, long)?.0, false),
        };
        pack.whole.store(whole, Ordering::Relaxed);
        let mut index = lock(&self.index);
        for (sum, place) in &more {
            let spot = || Spot {
                pack: pack.clone(),
                place: *place,
            };
            index.places.entry(*sum).or_insert_with(spot);
        }
        blocks.extend(more);
        Ok(())
    }

    /// These packs are not there any more.
    fn gone(&self, looker: &mut Looker, names: &[String]) {
        for name in names {
            let Some(pack) = looker.packs.remove(name) else {
                continue;
            };
            pack.gone.store(true, Ordering::Relaxed);
            let blocks = lock(&pack.blocks);
            let mut index = lock(&self.index);
            for (sum, _) in &*blocks {
                if index.places.get(sum).is_some_and(|spot| Arc::ptr_eq(&spot.pack, &pack)) {
                    index.places.remove(sum);
                }
            }
        }
    }

    /// Takes over the logs of those that ended, without what is gone, so there is not one more file for each start. It writes to
    /// our own log, so only who has the writer may.
    fn adopt(&self, _writer: &Writer, files: &[Entry]) {
        let Some(_only) = self.alone() else { return };
        for log in files
            .iter()
            .filter(|f| f.is("results") && !f.name.starts_with(&self.name))
        {
            let path = self.folder.join(&log.name);
            if lives(&path.with_extension("alive")) {
                continue;
            }
            let mut entries = read_log(&path, 0).0;
            entries.retain(|(key, record, _)| self.result(key).is_some_and(|(sum, _)| sum == *record));
            if entries.is_empty() || append(&self.log_path(), &entries).is_ok() {
                let _ = fs::remove_file(&path);
            }
        }
        for file in files.iter().filter(|f| f.is("alive")) {
            let path = self.folder.join(&file.name);
            if !lives(&path) {
                let _ = fs::remove_file(&path);
            }
        }
    }

    /// Only one at a time clears the folder. None when that is somebody else now.
    fn alone(&self) -> Option<File> {
        let file = File::create(self.folder.join("clearing")).ok()?;
        file.try_lock().ok()?;
        Some(file)
    }

    /// Clears what was not used for longest until `more` bytes fit. Fails when all that is left is needed now.
    fn tidy(&self, looker: &mut Looker, more: u64) -> Result<()> {
        let Ok(mut all) = files(&self.folder, true) else {
            return Ok(());
        };
        let mut used: u64 = all.iter().map(|f| f.long).sum();
        let mut drive = (self.drive)(&self.folder);
        let most = self.most();
        if let Some(_only) = self.alone() {
            all.retain(|f| f.is("pack"));
            all.sort_by_key(|f| f.used);
            for file in all {
                let short = drive.is_some_and(|d| d.free < leave(&d) + more);
                if used + more <= most && !short {
                    break;
                }
                if self.clear_pack(looker, &file) {
                    used -= file.long;
                    drive = drive.map(|d| Drive {
                        free: d.free + file.long,
                        ..d
                    });
                }
            }
        }
        self.used.store(used, Ordering::Relaxed);
        let full = |text: String| Err(io::Error::new(io::ErrorKind::StorageFull, text).into());
        if used + more > most {
            return full(format!(
                "Orrastra may put {} on the disk, and all of it is needed now. Edit > Memory and Disk can give it more",
                size(most)
            ));
        }
        match drive {
            Some(d) if d.free < more + LAST.min(d.all / 20) => full(format!(
                "only {} are free on the drive with Orrastra's cache",
                size(d.free)
            )),
            _ => Ok(()),
        }
    }

    /// Deletes a pack, unless it is needed.
    fn clear_pack(&self, looker: &mut Looker, file: &Entry) -> bool {
        if looker.packs.get(&file.name).is_some_and(|pack| pack.used()) {
            return false;
        }
        let did = fs::remove_file(self.folder.join(&file.name)).is_ok();
        if did {
            self.gone(looker, std::slice::from_ref(&file.name));
        }
        did
    }

    /// Clears all that is not needed now. Gives how many bytes that were.
    pub fn clear(&self) -> Result<u64> {
        let mut writer = lock(&self.writer);
        self.finish(&mut writer);
        let mut looker = lock(&self.looker);
        let mut files = match files(&self.folder, true) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
            files => files?,
        };
        let _only = self.alone().context("Another Orrastra is clearing the cache")?;
        let mut left = files.iter().map(|f| f.long).sum::<u64>();
        files.retain(|f| f.is("pack") && self.clear_pack(&mut looker, f));
        let freed = files.iter().map(|f| f.long).sum();
        left -= freed;
        self.used.store(left, Ordering::Relaxed);
        self.has_room();
        Ok(freed)
    }

    /// Leaves everything in order for the next time.
    pub fn close(&self) {
        let mut writer = lock(&self.writer);
        self.finish(&mut writer);
        if writer.alive.take().is_some() {
            let _ = fs::remove_file(self.folder.join(format!("{}.alive", self.name)));
        }
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        self.close();
        if !self.stays {
            let _ = fs::remove_dir_all(&self.folder);
        }
    }
}

/// What stays free on a drive of what is only kept for later.
fn leave(drive: &Drive) -> u64 {
    (drive.all / 100 * FREE).min(FREE_MOST)
}

struct Entry {
    name: String,
    long: u64,
    used: SystemTime,
}

impl Entry {
    fn is(&self, ending: &str) -> bool {
        Path::new(&self.name).extension().is_some_and(|e| e == ending)
    }
}

/// The files in a folder. One that goes meanwhile is left out. On Windows a folder can say old things about a file that is open;
/// to ask each file is `exact`, and slower.
fn files(folder: &Path, exact: bool) -> io::Result<Vec<Entry>> {
    let entry = |e: io::Result<fs::DirEntry>| {
        let e = e.ok()?;
        let about = if exact { fs::metadata(e.path()) } else { e.metadata() }.ok()?;
        Some(Entry {
            name: e.file_name().into_string().ok()?,
            long: about.len(),
            used: about.modified().unwrap_or(SystemTime::UNIX_EPOCH),
        })
    };
    Ok(fs::read_dir(folder)?.filter_map(entry).collect())
}

/// Whether the Orrastra with this file still runs.
fn lives(alive: &Path) -> bool {
    File::open(alive).is_ok_and(|file| matches!(file.try_lock(), Err(TryLockError::WouldBlock)))
}

pub(crate) type Known = ([u8; 32], Sum, u64);

/// Writes entries behind the last whole one of a log.
pub(crate) fn append(log: &Path, entries: &[Known]) -> io::Result<()> {
    let file = OpenOptions::new().write(true).create(true).truncate(false).open(log)?;
    let mut bytes = Vec::with_capacity(entries.len() * ENTRY);
    for (key, record, long) in entries {
        let from = bytes.len();
        bytes.extend_from_slice(key);
        bytes.extend_from_slice(&record.0);
        bytes.extend_from_slice(&long.to_le_bytes());
        let check = Sum::of(&bytes[from..]);
        bytes.extend_from_slice(&check.0[..8]);
    }
    let end = file.metadata()?.len() / ENTRY as u64 * ENTRY as u64;
    write_at(&file, &bytes, end)
}

/// The entries from this place on, and where they end. A damaged one is passed over.
pub(crate) fn read_log(log: &Path, from: u64) -> (Vec<Known>, u64) {
    let read = || -> io::Result<Vec<u8>> {
        let file = File::open(log)?;
        let more = file.metadata()?.len().saturating_sub(from) / ENTRY as u64 * ENTRY as u64;
        let mut bytes = vec![0; more as usize];
        read_at(&file, &mut bytes, from)?;
        Ok(bytes)
    };
    let bytes = read().unwrap_or_default();
    let part = |e: &[u8], at: usize| <[u8; 32]>::try_from(&e[at..at + 32]).expect("32 bytes");
    let entries = bytes.as_chunks::<ENTRY>().0.iter();
    let good = entries.filter(|e| Sum::of(&e[..72]).0[..8] == e[72..]);
    let long = |e: &[u8]| u64::from_le_bytes(e[64..72].try_into().expect("8 bytes"));
    let all = good.map(|e| (part(e, 0), Sum(part(e, 32)), long(e))).collect();
    (all, from + bytes.len() as u64)
}
