// SPDX-License-Identifier: GPL-3.0-or-later
//! What simulations leave behind: frames, which are shown, and states, from which a run goes on. They are kept data and never
//! cleared by themselves. A frame lies on the scene's shelf under its key. A state is a file of its own beside that, for most of
//! them are of use for seconds.
//!
//! These records outlive the program that wrote them. Whoever changes one gives it another number, and keeps reading the old:
//! `tests/runs` holds a small run of each form.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use anyhow::{Context, Result, ensure};
use orrastra_geometry::Geometry;
use orrastra_scene::Name;
use orrastra_store::{Block, PackFile, Shelf, Store, Sum};

use crate::engine::Broke;
use crate::kept::{self, blocks};
use crate::key::KeyMaker;
use crate::world::{Run, Wish};
use crate::{Data, Key, Wrong};

const FRAME: u64 = 1;
const BAKE: u64 = 1;
const STATE: u64 = 1;
/// States that are kept for runs that are not the one that goes on now.
const OTHERS: usize = 8;

/// A frame that is looked up.
#[derive(Clone)]
pub(crate) enum Kept {
    Run(Box<Wish>),
    /// Of a run that a person said is to stay as it is, whatever changes in the scene.
    Baked {
        id: Sum,
        frame: i64,
    },
}

impl Kept {
    pub fn key(&self) -> Key {
        match self {
            // The run may be another one that comes to the same frame, so its key alone does.
            Kept::Run(wish) => wish
                .run
                .frame_key(&wish.part, wish.frame)
                .expect("it has keys as far as it is looked at"),
            Kept::Baked { id, frame } => KeyMaker::new("baked").bytes(&id.0).number(*frame as u64).done(),
        }
    }
}

/// What is known of the frames of simulations beside the shelf they lie on. A copy is the same one.
#[derive(Clone, Default)]
pub struct Runs(Arc<Inner>);

#[derive(Default)]
struct Inner {
    /// The newest wish for each simulation that lacks a frame.
    wishes: Mutex<BTreeMap<Name, Wish>>,
    wished: Mutex<Option<Box<dyn Fn() + Send>>>,
    /// Why a frame can't be made, by the key of its run there.
    failed: Mutex<HashMap<Key, Name>>,
    baked: Mutex<HashMap<Sum, Option<Arc<Bake>>>>,
    /// The runs without the versions of the code, by the last key with them.
    plain: Mutex<HashMap<Key, Option<Run>>>,
    number: AtomicU64,
}

/// The frames of a run that was baked.
pub struct Bake {
    pub part: Name,
    pub first: i64,
    keys: Vec<Key>,
}

impl Bake {
    pub fn last(&self) -> i64 {
        self.first + self.keys.len() as i64 - 1
    }
}

/// How it stands with the frames of a run.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frames {
    /// Those that are there, from one to another.
    pub there: Vec<[i64; 2]>,
    /// Some were made by an older Orrastra, whose simulations went another way.
    pub older: bool,
}

impl Runs {
    /// Calls this whenever a frame is missing, from any thread.
    pub fn when_wished(&self, call: impl Fn() + Send + 'static) {
        *lock(&self.0.wished) = Some(Box::new(call));
    }

    /// The frames that somebody looked for in vain since this was asked last.
    pub fn wishes(&self) -> Vec<Wish> {
        std::mem::take(&mut *lock(&self.0.wishes)).into_values().collect()
    }

    /// Another number means that a run failed or got frames.
    pub fn number(&self) -> u64 {
        self.0.number.load(Ordering::Acquire)
    }

    /// Something is there that was not.
    pub fn news(&self) {
        self.0.number.fetch_add(1, Ordering::AcqRel);
    }

    /// Notes why a run comes no further than the frame before this one.
    pub fn fail(&self, run: &Run, frame: i64, why: &str) {
        if let Some(key) = run.key(frame) {
            lock(&self.0.failed).insert(*key, why.into());
        }
        self.news();
    }

    /// Lets all that failed be tried again.
    pub fn forget_failures(&self) {
        lock(&self.0.failed).clear();
        self.news();
    }

    /// Where a run failed, and why.
    pub fn failure(&self, run: &Run) -> Option<(i64, Name)> {
        let failed = lock(&self.0.failed);
        let all = run.keys.iter().enumerate().filter(|_| !failed.is_empty());
        let mut all = all.filter_map(|(i, key)| Some((run.first + i as i64, failed.get(key)?.clone())));
        all.next()
    }

    /// Which frames of a run are there. Goes through all, but takes little time.
    pub fn frames(&self, store: &Store, wish: &Run, older: Option<&Run>) -> Frames {
        let mut found = Frames::default();
        let Some(shelf) = store.shelf() else { return found };
        let has = |run: &Run, frame| {
            let key = |part| run.frame_key(part, frame);
            run.parts
                .iter()
                .all(|part| key(part).is_some_and(|key| shelf.has(key.bytes())))
        };
        for frame in wish.first..=wish.last() {
            if !has(wish, frame) {
                if !older.is_some_and(|older| has(older, frame)) {
                    continue;
                }
                found.older = true;
            }
            match found.there.last_mut() {
                Some([_, to]) if *to == frame - 1 => *to = frame,
                _ => found.there.push([frame, frame]),
            }
        }
        found
    }

    /// The keys that the run of a wish has without the versions of the code, if they are known by now.
    pub fn known_plain(&self, run: &Run) -> Option<Run> {
        lock(&self.0.plain).get(run.keys.last()?).cloned().flatten()
    }

    fn plain(&self, wish: &Wish) -> Option<Run> {
        let last = *wish.run.keys.last()?;
        if let Some(known) = lock(&self.0.plain).get(&last) {
            return known.clone();
        }
        let made = wish.plain();
        let mut all = lock(&self.0.plain);
        if all.len() > 100 {
            all.clear(); // one for each change of the scene
        }
        all.insert(last, made.clone());
        made
    }

    pub(crate) fn get(&self, store: &Store, kept: &Kept) -> Result<Arc<[Data]>, Broke> {
        let found = |key: Key| read_frame(store, &key);
        match kept {
            Kept::Run(wish) => {
                let exact = wish.run.frame_key(&wish.part, wish.frame).and_then(found);
                let older = || {
                    let run = self.plain(wish)?;
                    found(run.frame_key(&wish.part, wish.frame)?)
                };
                if let Some(data) = exact.or_else(older) {
                    return Ok(data.into());
                }
                if let Some((_, why)) = self.failure(&wish.run).filter(|(frame, _)| *frame <= wish.frame) {
                    return Err(Broke::Outside(Wrong::Failed(why)));
                }
                lock(&self.0.wishes).insert(wish.run.id().clone(), (**wish).clone());
                if let Some(call) = &*lock(&self.0.wished) {
                    call();
                }
                Err(Broke::Outside(Wrong::NotMade(format!("Frame {}", wish.frame).into())))
            }
            Kept::Baked { id, frame } => {
                let failed = |why: String| Err(Broke::Outside(Wrong::Failed(why.into())));
                let Some(bake) = self.bake(store, id) else {
                    return failed("The frames of its bake are not here. Free the bake to simulate it anew".into());
                };
                let frame = (*frame).clamp(bake.first, bake.last());
                match found(bake.keys[(frame - bake.first) as usize]) {
                    Some(data) => Ok(data.into()),
                    None => failed(format!(
                        "Frame {frame} of its bake is gone or damaged. Free the bake to simulate it anew"
                    )),
                }
            }
        }
    }

    /// What was noted of a bake, once it is on the shelf.
    pub fn bake(&self, store: &Store, id: &Sum) -> Option<Arc<Bake>> {
        if let Some(Some(known)) = lock(&self.0.baked).get(id) {
            return Some(known.clone());
        }
        let made = read_bake(&store.shelf()?.record(&id.0)?).map(Arc::new);
        lock(&self.0.baked).insert(*id, made.clone());
        made
    }

    /// Notes that all frames of a run belong together and stay. Gives what each simulation in it is to say of that.
    pub fn bake_all(&self, store: &Store, run: &Run, older: Option<&Run>) -> Result<Vec<(Name, Sum)>> {
        let shelf = store.shelf().context("There is no place to keep a bake")?;
        let one = |part: &Name| {
            let mut record = vec![];
            number(&mut record, BAKE);
            text(&mut record, part);
            number(&mut record, run.first as u64);
            number(&mut record, run.keys.len() as u64);
            for frame in run.first..=run.last() {
                let key = |run: &Run| run.frame_key(part, frame).filter(|key| shelf.has(key.bytes()));
                let key = key(run).or_else(|| key(older?));
                let key = key.with_context(|| format!("Frame {frame} is not simulated yet"))?;
                record.extend_from_slice(key.bytes());
            }
            let id = Sum::of(&record);
            store.shelve(&id.0, &record, [].into_iter())?;
            Ok((part.clone(), id))
        };
        let all = run.parts.iter().map(one).collect::<Result<_>>()?;
        shelf.settle()?;
        Ok(all)
    }

    /// Deletes all frames and states but those of the bakes that `stays` names. Nothing may write there meanwhile.
    pub fn delete(&self, store: &Store, stays: impl Fn(&Sum) -> bool) -> Result<()> {
        let Some(shelf) = store.shelf() else { return Ok(()) };
        shelf.look()?;
        let mut keep: Vec<([u8; 32], Vec<Sum>)> = vec![];
        let mut seen = HashSet::new();
        for id in shelf.keys().iter().filter(|id| stays(&Sum(**id))) {
            // only a bake is kept under its own sum
            let bake = shelf.record(id).filter(|r| Sum::of(r).0 == *id);
            let bake = bake.and_then(|r| read_bake(&r));
            let bake = bake.context("What was noted of a bake is damaged, so nothing was deleted")?;
            keep.push((*id, vec![]));
            for key in bake.keys.iter().filter(|key| seen.insert(**key)) {
                let record = shelf.record(key.bytes());
                let frame = record.and_then(|r| Frame::read(&r, store));
                let frame = frame.context("A baked frame is damaged, so nothing was deleted")?;
                keep.push((*key.bytes(), blocks(&frame.data).map(Block::sum).collect()));
            }
        }
        shelf.clear_but(&keep)?;
        for (path, ..) in states(shelf.folder()) {
            fs::remove_file(path)?;
        }
        lock(&self.0.baked).clear();
        self.news();
        Ok(())
    }
}

/// What is written down of one simulation at one frame.
pub(crate) struct Frame {
    /// Which run it is of: the key that begins it, and its name.
    pub run: Key,
    pub world: Name,
    /// Several tries of the same run can be told apart by this. So far there is one.
    pub take: u64,
    pub part: Name,
    pub frame: i64,
    /// The Orrastra that made it.
    pub by: String,
    pub key: Key,
    pub before: Key,
    /// All of the simulation is in it, so the next frame can be made from it.
    pub whole: bool,
    /// What comes out of its end. The place for more, such as what hit what, is behind it, under another name.
    pub data: Vec<Data>,
}

const OUTPUTS: [&str; 2] = ["geometry", "objects"];

impl Frame {
    pub fn write(&self) -> Vec<u8> {
        let mut to = vec![];
        number(&mut to, FRAME);
        to.extend_from_slice(self.run.bytes());
        text(&mut to, &self.world);
        number(&mut to, self.take);
        text(&mut to, &self.part);
        number(&mut to, self.frame as u64);
        text(&mut to, &self.by);
        to.extend_from_slice(self.key.bytes());
        to.extend_from_slice(self.before.bytes());
        number(&mut to, u64::from(self.whole));
        named(&mut to, OUTPUTS.into_iter().zip(&self.data));
        to
    }

    pub fn read(mut from: &[u8], store: &Store) -> Option<Frame> {
        let from = &mut from;
        if take(from)? != FRAME {
            return None;
        }
        Some(Frame {
            run: take_key(from)?,
            world: take_text(from)?,
            take: take(from)?,
            part: take_text(from)?,
            frame: take(from)? as i64,
            by: take_text(from)?.to_string(),
            key: take_key(from)?,
            before: take_key(from)?,
            whole: take(from)? == 1,
            data: {
                let mut all = take_named(from, store)?;
                OUTPUTS
                    .map(|name| {
                        all.iter_mut()
                            .find(|(n, _)| **n == *name)
                            .map(|(_, d)| std::mem::replace(d, Data::Nothing))
                    })
                    .map(|data| data.unwrap_or(Data::Nothing))
                    .into()
            },
        })
    }
}

/// A frame from the shelf. One with a part that is damaged is dropped, so it is made anew.
pub(crate) fn read_whole(store: &Store, key: &Key) -> Option<Frame> {
    let shelf = store.shelf()?;
    let record = shelf.record(key.bytes())?;
    let frame = Frame::read(&record, store);
    if frame.is_none() {
        shelf.drop_key(key.bytes());
    }
    frame
}

/// Whether all of it can be read. What can't is known to be damaged from then on.
pub(crate) fn is_sound<'a>(data: impl Iterator<Item = &'a Data>) -> bool {
    let bad = data.filter(|data| {
        blocks(std::slice::from_ref(*data))
            .filter(|b| b.read().is_err())
            .count()
            > 0
    });
    bad.count() == 0
}

fn read_frame(store: &Store, key: &Key) -> Option<Vec<Data>> {
    Some(read_whole(store, key)?.data)
}

fn read_bake(mut from: &[u8]) -> Option<Bake> {
    let from = &mut from;
    if take(from)? != BAKE {
        return None;
    }
    let (part, first) = (take_text(from)?, take(from)? as i64);
    let keys = (0..take(from)?).map(|_| take_key(from)).collect::<Option<Vec<Key>>>()?;
    first.checked_add(i64::try_from(keys.len()).ok()?)?;
    (!keys.is_empty()).then_some(Bake { part, first, keys })
}

/// All that a run needs to go on after a pass: what each simulation is, in their order, and what its nodes kept for themselves.
pub(crate) struct State {
    pub parts: Vec<Part>,
}

/// One simulation of it.
#[derive(Clone)]
pub(crate) struct Part {
    pub data: [Data; 2],
    /// By node.
    pub carried: BTreeMap<Name, Arc<Geometry>>,
}

impl Default for Part {
    fn default() -> Part {
        Part {
            data: [Data::Nothing, Data::Nothing],
            carried: BTreeMap::new(),
        }
    }
}

/// Where a state is from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Place {
    pub frame: i64,
    /// So many passes of the frame are done.
    pub passes: usize,
    pub key: Key,
}

impl State {
    /// Writes it beside the shelf, which has most of its blocks already.
    pub fn save(&self, shelf: &Shelf, at: Place) -> Result<()> {
        let mut record = vec![];
        number(&mut record, STATE);
        record.extend_from_slice(at.key.bytes());
        number(&mut record, self.parts.len() as u64);
        let (mut missing, mut seen): (Vec<Block>, _) = (vec![], HashSet::new());
        for part in &self.parts {
            let carried = part.carried.iter().map(|(n, g)| (&**n, Data::Geometry(g.clone())));
            let carried: Vec<(&str, Data)> = carried.collect();
            named(&mut record, OUTPUTS.into_iter().zip(&part.data));
            named(&mut record, carried.iter().map(|(name, data)| (*name, data)));
            for data in part.data.iter().chain(carried.iter().map(|(_, data)| data)) {
                let new = blocks(std::slice::from_ref(data)).filter(|b| !shelf.holds(&b.sum()) && seen.insert(b.sum()));
                missing.extend(new.cloned());
            }
        }
        let record = std::iter::once(Ok((Sum::of(&record), record)));
        let blocks = missing.into_iter().map(|b| Ok((b.sum(), b.read()?.to_vec())));
        fs::create_dir_all(shelf.folder())?;
        shelf.settle()?; // or a power cut could leave a state whose other half is gone
        let key: String = at.key.bytes()[..16].iter().map(|b| format!("{b:02x}")).collect();
        let name = format!("{}-{}-{key}.state", at.frame, at.passes);
        PackFile::write(&shelf.folder().join(name), record.chain(blocks))
    }

    /// None when it can't be read or is another one.
    pub fn read(store: &Store, path: &Path, at: &Place) -> Option<State> {
        let pack = PackFile::open(path).ok()?;
        let record = pack.first()?;
        // held here until the record has them all
        let _blocks: Vec<Block> = pack
            .sums()
            .filter(|sum| **sum != record)
            .map(|sum| store.put(&pack.read(sum).ok()?).ok())
            .collect::<Option<_>>()?;
        let record = pack.read(&record).ok()?;
        let from = &mut &record[..];
        if take(from)? != STATE || take_key(from)? != at.key {
            return None;
        }
        let mut parts = vec![];
        for _ in 0..take(from)? {
            let data = take_named(from, store)?.into_iter().map(|(_, data)| data);
            let data = data.collect::<Vec<_>>().try_into().ok()?;
            let carried = take_named(from, store)?.into_iter().map(|(name, data)| match data {
                Data::Geometry(geometry) => Some((name, geometry)),
                _ => None,
            });
            parts.push(Part {
                data,
                carried: carried.collect::<Option<_>>()?,
            });
        }
        let state = State { parts };
        state.is_sound().then_some(state)
    }

    /// Most of it lies on the shelf, and may be damaged there.
    pub fn is_sound(&self) -> bool {
        let carried = |part: &Part| part.carried.values().cloned().map(Data::Geometry).collect::<Vec<_>>();
        let sound = |part: &Part| is_sound(part.data.iter()) & is_sound(carried(part).iter());
        self.parts.iter().filter(|part| !sound(part)).count() == 0
    }
}

/// The states beside a shelf: the frame, the passes done, and the beginning of the key.
pub(crate) fn states(folder: &Path) -> Vec<(PathBuf, i64, usize, String)> {
    let all = fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path());
    all.filter_map(|path| {
        let name = path.file_name()?.to_str()?.strip_suffix(".state")?;
        let (rest, key) = name.rsplit_once('-')?;
        let (frame, passes) = rest.rsplit_once('-')?;
        Some((path.clone(), frame.parse().ok()?, passes.parse().ok()?, key.to_string()))
    })
    .collect()
}

pub(crate) fn is_key(short: &str, key: &Key) -> bool {
    let bytes = &key.bytes()[..16];
    short.len() == 32
        && bytes
            .iter()
            .enumerate()
            .all(|(i, b)| short[2 * i..2 * i + 2] == format!("{b:02x}"))
}

/// Deletes states that are of little use: of this run it leaves the newest two, and before them fewer the older they are. `of_run`
/// says which are of this run.
pub(crate) fn thin(folder: &Path, of_run: impl Fn(i64, usize, &str) -> bool) {
    let (mut mine, mut others): (Vec<_>, Vec<_>) = states(folder).into_iter().partition(|s| of_run(s.1, s.2, &s.3));
    mine.sort_by_key(|(_, frame, passes, _)| std::cmp::Reverse((*frame, *passes)));
    let newest = mine.first().map_or(0, |s| s.1);
    let mut last = newest;
    for (i, (path, frame, ..)) in mine.iter().enumerate() {
        if i < 2 || last - frame > (newest - last) / 2 {
            last = *frame;
        } else {
            let _ = fs::remove_file(path);
        }
    }
    others.sort_by_key(|(path, ..)| std::cmp::Reverse(fs::metadata(path).and_then(|m| m.modified()).ok()));
    for (path, ..) in others.iter().skip(OTHERS) {
        let _ = fs::remove_file(path);
    }
}

fn number(to: &mut Vec<u8>, x: u64) {
    to.extend_from_slice(&x.to_le_bytes());
}

fn text(to: &mut Vec<u8>, text: &str) {
    number(to, text.len() as u64);
    to.extend_from_slice(text.as_bytes());
}

/// Each with its name and its length, so one that a later Orrastra writes can be passed over.
fn named<'a>(to: &mut Vec<u8>, all: impl ExactSizeIterator<Item = (&'a str, &'a Data)>) {
    number(to, all.len() as u64);
    for (name, data) in all {
        let mut one = vec![];
        kept::write(&mut one, std::slice::from_ref(data));
        text(to, name);
        number(to, one.len() as u64);
        to.extend_from_slice(&one);
    }
}

fn take(from: &mut &[u8]) -> Option<u64> {
    Some(u64::from_le_bytes(from.split_off(..8)?.try_into().ok()?))
}

fn take_key(from: &mut &[u8]) -> Option<Key> {
    Some(Key::from_bytes(from.split_off(..32)?.try_into().ok()?))
}

fn take_text(from: &mut &[u8]) -> Option<Name> {
    let long = usize::try_from(take(from)?).ok()?;
    Some(std::str::from_utf8(from.split_off(..long)?).ok()?.into())
}

fn take_named(from: &mut &[u8], store: &Store) -> Option<Vec<(Name, Data)>> {
    let mut all = vec![];
    for _ in 0..take(from)? {
        let name = take_text(from)?;
        let long = usize::try_from(take(from)?).ok()?;
        let mut one = from.split_off(..long)?;
        all.push((name, kept::read_one(&mut one, store)?));
    }
    Some(all)
}

/// Whether a result can be written down.
pub(crate) fn can_keep(data: &Data) -> Result<()> {
    ensure!(
        kept::can_be_kept(std::slice::from_ref(data)),
        "What comes out of it holds more than points, faces and copies, and that can't be kept"
    );
    if let Data::Geometry(geometry) | Data::Objects(geometry) = data {
        ensure!(
            geometry.can_be_read(),
            "It has copies of copies more than {} deep, and that can't be kept",
            orrastra_geometry::MOST_LEVELS
        );
    }
    Ok(())
}

fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}
