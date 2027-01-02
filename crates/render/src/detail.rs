// SPDX-License-Identifier: GPL-3.0-or-later
//! Geometry too large to be on the card at its finest. It comes as a tree of branches, each with a mesh that stands for all in it. A thread of
//! its own takes as many of them as the eyes can tell apart and the card has room for, and puts them there beside the pictures. Whoever
//! draws takes what is there, so no picture waits for finer shapes.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use orrastra_field::V3;
use orrastra_gpu::{Card, Turns};

use crate::camera::{Projection, View};
use crate::pages::{CrowdThere, FormThere, FormsThere, PagesThere, STILL, Standing};
use crate::placed::{longest, undone};
use crate::plain::{self, Wires};
use crate::subject::{Form, Large, Rows, Thing};
use crate::trials::within;

/// A mesh may be this many pixels away from the real surface.
const FINE: f64 = 0.5;
/// What lies so much outside of the picture is as fine as in it, for a hand that turns the view.
const BESIDE: f64 = 1.25;
/// What is farther out may be so many times as far off. Not any farther: a coarse mesh is wider here and there than what it stands for, and
/// from right beside the eye that would reach into the picture.
const BEYOND: f64 = 10.0;
/// No more branches than this stand on the card, each about 200 bytes.
const BRANCHES: usize = 1 << 18;
const BRANCH: u64 = 200;
/// After so many steps that found no room it is full.
const TIGHT: usize = 256;
/// So much is made ready before it is shown, in seconds: little where nothing is there yet, as while a shape plays. And so many bytes at
/// least and at most.
const FIRST: f64 = 0.03;
const NEXT: f64 = 0.1;
const NEW: [f64; 2] = [2e6, 256e6];
/// Forms go to the card in heaps of about this many bytes, which also leave it together.
const HEAP: u64 = 1 << 20;
/// Lines and dots may be thicker than now by so much before they are cut off: the eye moves on while new ones are made.
const THICKER: f32 = 1.5;
/// How long a picture waits for the first of a shape that wasn't there before.
const WAITS: Duration = Duration::from_millis(250);
/// One that comes in place of nothing, as while a scene is opened, is shown only once it is as fine as it gets, or after so long.
const HOLDS: Duration = Duration::from_millis(500);

/// See [`Details::number`]. 0: nothing is there yet.
static NUMBERS: AtomicU64 = AtomicU64::new(1);

/// A large geometry as the engine asks for it, on a thread that may take its time and read from the disk.
pub trait Detail: Send + Sync {
    /// All of it. None when there is nothing to see.
    fn whole(&self) -> Option<Branch>;

    /// What a branch stands for, one step finer. Together they are all of it.
    fn finer(&self, branch: &Branch) -> Result<Vec<Branch>>;

    /// Its mesh. `bare`: without what hides the gaps beside coarser ones, for whoever sees through things.
    fn forms(&self, branch: &Branch, bare: bool) -> Result<Vec<Form>>;
}

/// A part of a [`Detail`], with a mesh that stands for it.
#[derive(Clone, Copy, Debug)]
pub struct Branch {
    /// From the mesh's own space to that of the whole.
    pub place: Rows,
    /// The box around all it stands for, in the mesh's space, as the next one is.
    pub low: V3,
    pub high: V3,
    /// How far the mesh is from what it stands for. 0: it is all there is.
    pub off: f32,
    /// The same one means the same mesh, wherever it stands.
    pub key: [u8; 32],
    /// What the mesh takes on the card, about.
    pub bytes: u64,
    /// For the [`Detail`] it is of.
    pub own: [u32; 2],
}

/// From where something is looked at, in a picture of so many pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eyes {
    pub view: View,
    pub size: [u32; 2],
}

impl Eyes {
    /// How many pixels wide a length of 1 in the space of `place` is at most, where anything in this box stands. Less for what is not in the
    /// picture: see [`BEYOND`].
    fn pixels(&self, place: &Rows, [low, high]: [V3; 2]) -> f64 {
        let (view, [w, h]) = (&self.view, self.size.map(|s| f64::from(s.max(1))));
        let dot = |a: &[f64; 3], b: &[f64; 3]| (0..3).map(|k| a[k] * b[k]).sum::<f64>();
        let half: [f64; 3] = std::array::from_fn(|k| 0.5 * (f64::from(high[k]) - f64::from(low[k])));
        let middle: [f64; 3] = std::array::from_fn(|k| f64::from(low[k]) + half[k]);
        let columns = [0, 1, 2].map(|c| [0, 1, 2].map(|r| place[r][c]));
        let to: [f64; 3] =
            std::array::from_fn(|r| (0..3).map(|k| place[r][k] * middle[k]).sum::<f64>() + place[r][3] - view.at[r]);
        // along an axis of the camera: where the middle is, and how far the box reaches from there
        let along = |axis: &[f64; 3]| {
            let reach = (0..3).map(|k| dot(axis, &columns[k]).abs() * half[k]).sum::<f64>();
            (dot(axis, &to), reach)
        };
        let [(x, wide), (y, tall), (z, deep)] = [along(&view.axes[0]), along(&view.axes[1]), along(&view.axes[2])];
        let long = longest(place);
        let (half_picture, is_flat) = match view.kind {
            Projection::Eye { half } => (half, false),
            Projection::Flat { half, .. } => (half, true),
            _ => return 0.0, // no plain view has such a camera
        };
        let ahead = if is_flat { 1.0 } else { deep - z };
        let out = |at: f64, reach: f64, half: f64| at.abs() - reach > ahead * half * BESIDE;
        let is_out = ahead <= 0.0 || out(x, wide, half_picture * w / h * view.pixel) || out(y, tall, half_picture);
        let a_meter = long * h / (2.0 * half_picture) / if is_out { BEYOND } else { 1.0 };
        if is_flat {
            return a_meter;
        }
        // how near it comes to the eye, in its own space and from there in the world
        let back = undone(place);
        let outside: [f64; 3] = std::array::from_fn(|k| (dot(&back[k], &to).abs() - half[k]).max(0.0));
        let least = 1.0 / longest(&back.map(|[x, y, z]| [x, y, z, 0.0]));
        a_meter / (dot(&outside, &outside).sqrt() * least)
    }
}

/// What someone looks at.
#[derive(Clone, PartialEq)]
pub(crate) struct Watched {
    pub larges: Vec<Large>,
    pub eyes: Eyes,
    /// Things let through what is behind them.
    pub is_clear: bool,
}

/// By where a [`Detail`] is kept.
type At = usize;

fn at(detail: &Arc<dyn Detail>) -> At {
    Arc::as_ptr(detail).cast::<()>().addr()
}

/// A large geometry, and wherever it stands the eyes that look there. It is as fine as the one that is seen best has to be.
struct Asked {
    detail: Arc<dyn Detail>,
    seen: Vec<(Rows, Eyes)>,
}

/// What of a geometry is drawn.
#[derive(Default)]
struct Chosen {
    /// By the number of the [`Asked`].
    branches: Vec<Vec<Branch>>,
    /// The meshes that finer ones stand there for.
    split: HashSet<[u8; 32]>,
    /// Something finer can come: it is not there yet.
    waits: bool,
    /// How many pixels the worst is off for want of room.
    coarse: f64,
}

/// A branch that may be too coarse. The worst is the largest.
struct Coarse {
    off: f64,
    number: usize,
}

impl PartialEq for Coarse {
    fn eq(&self, o: &Coarse) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}

impl Eq for Coarse {}

impl PartialOrd for Coarse {
    fn partial_cmp(&self, o: &Coarse) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

impl Ord for Coarse {
    fn cmp(&self, o: &Coarse) -> Ordering {
        // of two that are as far off the first goes first, so that the same is chosen each time
        self.off.total_cmp(&o.off).then(o.number.cmp(&self.number))
    }
}

/// Begins with all of everything and makes the worst finer, one after the other, until nobody sees that anything is not the real surface, or
/// no more fits into `room` bytes. What is not among `has` counts as new, and there is no more of that than `new` bytes. Only what was made
/// finer `before` is so again whatever is new: what was seen of it is there, and coarser ones on the way to it would be shown for a moment.
fn choose(all: &[Asked], has: &dyn Fn(&[u8; 32]) -> bool, before: &HashSet<[u8; 32]>, room: u64, new: u64) -> Chosen {
    let mut chosen = Chosen {
        branches: all.iter().map(|_| vec![]).collect(),
        ..Chosen::default()
    };
    let mut branches: Vec<(usize, Option<Branch>)> = vec![];
    let (mut heap, mut stand) = (BinaryHeap::new(), 0);
    // how often each mesh stands there
    let mut meshes: HashMap<[u8; 32], u32> = HashMap::new();
    let (mut bytes, mut fresh, mut tight) = (0, 0, 0);
    let off = |which: usize, branch: &Branch| {
        let asked: &Asked = &all[which];
        let around = [branch.low, branch.high];
        let pixels = asked
            .seen
            .iter()
            .map(|(place, eyes)| eyes.pixels(&within(place, &branch.place), around));
        // one that is flat has no sizes that are numbers
        let off = f64::from(branch.off) * pixels.fold(0.0, f64::max);
        if branch.off > 0.0 && !off.is_nan() { off } else { 0.0 }
    };
    for (which, asked) in all.iter().enumerate() {
        let Some(branch) = asked.detail.whole() else { continue };
        if !has(&branch.key) {
            fresh += branch.bytes;
        }
        bytes += branch.bytes;
        *meshes.entry(branch.key).or_default() += 1;
        heap.push(Coarse {
            off: off(which, &branch),
            number: branches.len(),
        });
        branches.push((which, Some(branch)));
        stand += 1;
    }
    // those for which too much is new already, and how much that was
    let (mut later, mut then): (Vec<Coarse>, u64) = (vec![], 0);
    loop {
        let Some(worst) = heap.pop().filter(|worst| worst.off > FINE) else {
            // some of what was new gave way to finer ones that are there
            if later.is_empty() || fresh >= then {
                break;
            }
            heap = later.drain(..).collect();
            continue;
        };
        let (which, Some(branch)) = branches[worst.number] else {
            continue;
        };
        // what was lost on the disk stays as it is
        let finer = all[which].detail.finer(&branch).unwrap_or_default();
        if finer.is_empty() {
            continue;
        }
        let mut seen = HashSet::new();
        let mut first = finer
            .iter()
            .filter(|b| !meshes.contains_key(&b.key) && seen.insert(b.key));
        let [more, more_new] = first.by_ref().fold([0, 0], |[all, new], b| {
            [all + b.bytes, new + if has(&b.key) { 0 } else { b.bytes }]
        });
        // what it replaces goes, and if it is not there it never has to come
        let less = if meshes[&branch.key] == 1 { branch.bytes } else { 0 };
        let less_new = if has(&branch.key) { 0 } else { less };
        if bytes + more - less + (stand + finer.len()) as u64 * BRANCH > room || stand + finer.len() > BRANCHES {
            chosen.coarse = chosen.coarse.max(worst.off);
            tight += 1;
            // a smaller step may still fit
            if tight < TIGHT {
                continue;
            }
            break;
        }
        // the first step is always taken, or a shape of large branches never gets any finer
        let had = before.contains(&branch.key);
        if !had && fresh > 0 && more_new > 0 && fresh + more_new - less_new > new {
            if later.is_empty() {
                then = fresh;
            }
            later.push(worst);
            continue;
        }
        (bytes, fresh, stand) = (
            bytes + more - less,
            fresh + more_new - less_new,
            stand + finer.len() - 1,
        );
        for branch in finer {
            *meshes.entry(branch.key).or_default() += 1;
            let off = off(which, &branch);
            if off > FINE {
                heap.push(Coarse {
                    off,
                    number: branches.len(),
                });
            }
            branches.push((which, Some(branch)));
        }
        branches[worst.number].1 = None;
        chosen.split.insert(branch.key);
        let left = meshes.get_mut(&branch.key).expect("it stood there");
        *left -= 1;
        if *left == 0 {
            meshes.remove(&branch.key);
        }
    }
    chosen.waits = !later.is_empty();
    for (which, branch) in branches {
        chosen.branches[which].extend(branch);
    }
    // the same ones in the same order, however they were come to: then nothing has to be made anew
    for branches in &mut chosen.branches {
        let bits = |b: &Branch| b.place.map(|row| row.map(f64::to_bits));
        branches.sort_unstable_by(|a, b| a.own.cmp(&b.own).then_with(|| bits(a).cmp(&bits(b))));
    }
    chosen
}

/// What the thread and whoever draws tell each other.
#[derive(Default)]
struct Talk {
    watched: Vec<Watched>,
    /// Bytes.
    room: u64,
    /// Something of it changed since the thread looked.
    is_new: bool,
    /// The thread ends, or has.
    over: bool,
    there: HashMap<At, Arc<CrowdThere>>,
    /// Those that are not shown yet, and since when: see [`HOLDS`]. No picture waits for them.
    held: HashMap<At, Instant>,
    /// Another one after each change of `there`, never one that a thread before had.
    number: u64,
    /// It is at work, or has to be.
    works: bool,
    bytes: u64,
    /// See [`Chosen::coarse`].
    coarse: f64,
    wrong: Option<anyhow::Error>,
}

type Shared = (Mutex<Talk>, Condvar);

fn lock(shared: &Shared) -> MutexGuard<'_, Talk> {
    shared.0.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The large geometries on the card, and the thread that brings them there.
pub(crate) struct Details {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Details {
    /// `most`: how many things a page holds.
    pub fn new(card: &Arc<Card>, most: usize) -> Result<Details> {
        let shared = Arc::new(Shared::default());
        let (mine, card) = (shared.clone(), card.clone());
        let run = move || {
            let did = run(&mine, &card, most);
            let mut talk = lock(&mine);
            (talk.works, talk.over, talk.wrong) = (false, true, did.err());
            mine.1.notify_all();
        };
        let thread = std::thread::Builder::new().name("details".into()).spawn(run)?;
        Ok(Details {
            shared,
            thread: Some(thread),
        })
    }

    /// What is looked at from now on. All else goes.
    pub fn watch(&self, watched: Vec<Watched>, room: u64) {
        let mut talk = lock(&self.shared);
        // also when something beside them moved
        let same = talk.watched == watched;
        // others on the card come and go: a little more room is no reason to begin anew
        let roomy = room >= talk.room && room / 4 * 3 <= talk.room;
        if same && roomy {
            return;
        }
        (talk.watched, talk.is_new) = (watched, true);
        talk.works |= !talk.over;
        if !roomy {
            talk.room = room;
        }
        self.shared.1.notify_all();
    }

    /// What is on the card of each of these, and which state that is. Waits a moment for one of which there is nothing yet.
    pub fn there(&self, larges: &[Large]) -> Result<(Vec<Option<Arc<CrowdThere>>>, u64)> {
        let is_due = |talk: &Talk, at: &At| !talk.there.contains_key(at) && !talk.held.contains_key(at);
        let lacks = |talk: &mut Talk| talk.works && larges.iter().any(|l| is_due(talk, &at(&l.detail)));
        let waits = self.shared.1.wait_timeout_while(lock(&self.shared), WAITS, lacks);
        let mut talk = waits.unwrap_or_else(PoisonError::into_inner).0;
        if let Some(wrong) = talk.wrong.take() {
            return Err(wrong);
        }
        let there = larges.iter().map(|l| talk.there.get(&at(&l.detail)).cloned());
        Ok((there.collect(), talk.number))
    }

    /// See [`Details::there`].
    pub fn number(&self) -> u64 {
        lock(&self.shared).number
    }

    /// Something finer is on its way.
    pub fn works(&self) -> bool {
        lock(&self.shared).works
    }

    /// What broke it was told, and nothing comes any more.
    pub fn is_over(&self) -> bool {
        let talk = lock(&self.shared);
        talk.over && talk.wrong.is_none()
    }

    pub fn bytes(&self) -> u64 {
        lock(&self.shared).bytes
    }

    /// How many times farther from the real shapes it is than it would be with more room.
    pub fn coarse(&self) -> f64 {
        lock(&self.shared).coarse / FINE
    }
}

impl Drop for Details {
    fn drop(&mut self) {
        lock(&self.shared).over = true;
        self.shared.1.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join(); // what broke there was told
        }
    }
}

/// A mesh on the card.
struct MeshThere {
    forms: Vec<FormThere>,
    _held: Option<Arc<FormsThere>>,
    bytes: u64,
    /// In which round it was used last.
    used: u64,
}

/// With whether it is bare.
type Key = ([u8; 32], bool);

fn run(shared: &Shared, card: &Arc<Card>, most: usize) -> Result<()> {
    let mut turns = Turns::new(card)?;
    let mut meshes: HashMap<Key, MeshThere> = HashMap::new();
    let mut shown: HashMap<At, Shown> = HashMap::new();
    let mut round = 0;
    let (mut split, mut was_bare) = (HashSet::new(), false);
    // so many bytes get ready in a second, and so long all else of a round took, as far as is known
    let (mut pace, mut rest) = (0.0, 0.0);
    loop {
        let mut talk = lock(shared);
        talk.works = talk.is_new;
        let waits = shared.1.wait_while(talk, |t| !t.over && !t.is_new);
        let mut talk = waits.unwrap_or_else(PoisonError::into_inner);
        if talk.over {
            return Ok(());
        }
        (talk.is_new, talk.works) = (false, true);
        let (watched, room) = (talk.watched.clone(), talk.room);
        let asked = asked(&watched);
        let wanted: HashSet<At> = asked.iter().map(|a| at(&a.detail)).collect();
        let before = talk.there.len();
        talk.there.retain(|at, _| wanted.contains(at));
        // one that plays comes again and again as another, and has waited since the first
        let gone = talk
            .held
            .iter()
            .filter(|(at, _)| !wanted.contains(at))
            .map(|(_, since)| *since)
            .min();
        talk.held.retain(|at, _| wanted.contains(at));
        let new: Vec<At> = wanted
            .iter()
            .copied()
            .filter(|at| !talk.there.contains_key(at))
            .collect();
        if talk.there.len() == before {
            new.iter().for_each(|at| {
                talk.held.entry(*at).or_insert(gone.unwrap_or_else(Instant::now));
            });
            shared.1.notify_all();
        }
        let is_first = new.iter().any(|at| !talk.held.contains_key(at));
        let held = talk.held.clone();
        drop(talk);
        shown.retain(|at, _| wanted.contains(at));

        round += 1;
        let bare = watched.iter().any(|w| w.is_clear);
        if std::mem::replace(&mut was_bare, bare) != bare {
            split.clear();
        }
        let has = |key: &[u8; 32]| meshes.contains_key(&(*key, bare));
        // and no less than is worth a round
        let long = f64::max(if is_first { FIRST } else { NEXT }, rest);
        let new = (pace * long).clamp(NEW[0], NEW[1]);
        let round_began = Instant::now();
        let mut chosen = choose(&asked, &has, &split, room, new as u64);
        split = std::mem::take(&mut chosen.split);
        let (began, had) = (Instant::now(), meshes.values().map(|m| m.bytes).sum::<u64>());
        bring(card, &mut turns, &mut meshes, &asked, &chosen, bare)?;
        turns.finish()?;
        let took = began.elapsed().as_secs_f64();
        let brought = meshes.values().map(|m| m.bytes).sum::<u64>() - had;
        if brought as f64 >= 0.5 * NEW[0] {
            pace = brought as f64 / took.max(1e-3);
        }
        // never round and round for nothing
        let goes_on = chosen.waits && brought > 0;
        let mut made = vec![];
        for (asked, branches) in asked.iter().zip(&chosen.branches) {
            let mut has_wires = false;
            for branch in branches {
                let mesh = meshes.get_mut(&(branch.key, bare)).expect("it was brought");
                mesh.used = round;
                has_wires |= mesh.forms.iter().any(|form| form.is_thickened);
            }
            let now = Shown {
                bare,
                branches: branches.iter().map(|b| (b.key, b.place)).collect(),
                // only these depend on where the eye is
                seen: if has_wires { asked.seen.clone() } else { vec![] },
            };
            let at = at(&asked.detail);
            if goes_on && held.get(&at).is_some_and(|since| since.elapsed() < HOLDS) {
                continue;
            }
            if shown.get(&at) != Some(&now) {
                let there = stands(card, &mut turns, &meshes, asked, branches, bare, most)?;
                made.push((at, Arc::new(there)));
                shown.insert(at, now);
            }
        }
        turns.finish()?;

        // what was looked at a while ago may be looked at again, so it goes only for want of room
        let mut bytes = meshes.values().map(|m| m.bytes).sum::<u64>();
        let mut old: Vec<(u64, Key)> = vec![];
        if bytes > room {
            let unused = meshes.iter().filter(|(_, m)| m.used < round);
            old.extend(unused.map(|(key, m)| (m.used, *key)));
            old.sort_unstable();
        }
        for (_, key) in old {
            if bytes > room {
                bytes -= meshes.remove(&key).map_or(0, |m| m.bytes);
            }
        }
        rest = round_began.elapsed().as_secs_f64() - took;
        let mut talk = lock(shared);
        if !made.is_empty() {
            talk.number = NUMBERS.fetch_add(1, Relaxed);
            made.iter().for_each(|(at, _)| {
                talk.held.remove(at);
            });
            talk.there.extend(made);
        }
        talk.bytes = bytes + talk.there.values().map(|there| there.pages.bytes()).sum::<u64>();
        talk.coarse = chosen.coarse;
        talk.is_new |= goes_on;
        if !talk.is_new {
            turns.rest();
        }
        shared.1.notify_all();
    }
}

/// What is on the card of a geometry.
#[derive(PartialEq)]
struct Shown {
    bare: bool,
    branches: Vec<([u8; 32], Rows)>,
    seen: Vec<(Rows, Eyes)>,
}

/// Each geometry once, wherever it stands and whoever looks at it.
fn asked(watched: &[Watched]) -> Vec<Asked> {
    let (mut all, mut known): (Vec<Asked>, HashMap<At, usize>) = (vec![], HashMap::new());
    for of in watched {
        for large in &of.larges {
            let i = *known.entry(at(&large.detail)).or_insert(all.len());
            if i == all.len() {
                all.push(Asked {
                    detail: large.detail.clone(),
                    seen: vec![],
                });
            }
            all[i].seen.push((large.place, of.eyes));
        }
    }
    all
}

/// Puts the meshes on the card that are not there yet.
fn bring(
    card: &Arc<Card>,
    turns: &mut Turns,
    meshes: &mut HashMap<Key, MeshThere>,
    asked: &[Asked],
    chosen: &Chosen,
    bare: bool,
) -> Result<()> {
    let mut seen = HashSet::new();
    let mut new: Vec<(&Arc<dyn Detail>, &Branch)> = vec![];
    for (asked, branches) in asked.iter().zip(&chosen.branches) {
        let lacks = |b: &&Branch| !meshes.contains_key(&(b.key, bare)) && seen.insert(b.key);
        new.extend(branches.iter().filter(lacks).map(|b| (&asked.detail, b)));
    }
    if new.is_empty() {
        return Ok(());
    }
    // most of the time goes into their trees for our own walk, so several do that at once, and leave room for the window
    let many = std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).clamp(1, 8));
    let share = new.len().div_ceil(many);
    let forms = |new: &[(&Arc<dyn Detail>, &Branch)]| -> Vec<Vec<Arc<Form>>> {
        // one that was lost on the disk leaves a hole, and that is better than no picture
        let of = |(detail, branch): &(&Arc<dyn Detail>, &Branch)| detail.forms(branch, bare).unwrap_or_default();
        new.iter()
            .map(|new| of(new).into_iter().map(Arc::new).collect())
            .collect()
    };
    let made: Vec<Vec<Arc<Form>>> = std::thread::scope(|s| {
        let parts: Vec<_> = new.chunks(share).map(|new| s.spawn(move || forms(new))).collect();
        let made = parts
            .into_iter()
            .map(|part| part.join().map_err(|_| anyhow!("Making a large shape ready broke")));
        made.collect::<Result<Vec<_>>>()
    })?
    .into_iter()
    .flatten()
    .collect();
    let (mut from, mut full) = (0, 0);
    for i in 0..new.len() {
        full += new[i].1.bytes;
        if full < HEAP && i + 1 < new.len() {
            continue;
        }
        let heap: Vec<Arc<Form>> = made[from..=i].iter().flatten().cloned().collect();
        let (all, held) = match heap.is_empty() {
            true => (vec![], None),
            false => {
                let plain = plain::sent_there(card, turns, &heap.iter().collect::<Vec<_>>())?;
                let plain = plain.into_iter().map(Some).collect();
                let (all, held) = FormsThere::new(card, turns, &heap, plain, vec![])?.apart();
                (all, Some(Arc::new(held)))
            }
        };
        let mut all = all.into_iter();
        for (made, (_, branch)) in made[from..=i].iter().zip(&new[from..=i]) {
            let mesh = MeshThere {
                forms: all.by_ref().take(made.len()).collect(),
                _held: held.clone(),
                bytes: branch.bytes,
                used: 0,
            };
            meshes.insert((branch.key, bare), mesh);
        }
        (from, full) = (i + 1, 0);
    }
    Ok(())
}

/// Puts a geometry on the card out of meshes that are there.
fn stands(
    card: &Arc<Card>,
    turns: &mut Turns,
    meshes: &HashMap<Key, MeshThere>,
    asked: &Asked,
    branches: &[Branch],
    bare: bool,
    most: usize,
) -> Result<CrowdThere> {
    let (mut forms, mut held): (Vec<FormThere>, Vec<Arc<FormsThere>>) = (vec![], vec![]);
    let mut first: HashMap<[u8; 32], u32> = HashMap::new();
    for branch in branches {
        let mesh = &meshes[&(branch.key, bare)];
        first.entry(branch.key).or_insert_with(|| {
            held.extend(mesh._held.iter().cloned());
            forms.extend(mesh.forms.iter().cloned());
            (forms.len() - mesh.forms.len()) as u32
        });
    }
    held.sort_by_key(Arc::as_ptr);
    held.dedup_by(|a, b| Arc::ptr_eq(a, b));
    let whole = asked.detail.whole();
    let middle: [f64; 3] = whole.map_or([0.0; 3], |b| {
        let half = |k: usize| 0.5 * (f64::from(b.low[k]) + f64::from(b.high[k]));
        std::array::from_fn(|r| (0..3).map(|k| b.place[r][k] * half(k)).sum::<f64>() + b.place[r][3])
    });
    let wires: Vec<(Rows, f64, [f64; 3], Wires)> = asked
        .seen
        .iter()
        .map(|(place, eyes)| {
            let longer = longest(&undone(place).map(|[x, y, z]| [x, y, z, 0.0]));
            (*place, longer, eyes.view.at, Wires::of(&eyes.view, eyes.size))
        })
        .collect();
    let thick = |[low, high]: [V3; 2]| {
        let of = |(place, longer, eye, wires): &(Rows, f64, [f64; 3], Wires)| {
            let corner = |i: usize| {
                let p: [f64; 3] =
                    std::array::from_fn(|k| middle[k] + f64::from(if i >> k & 1 == 0 { low[k] } else { high[k] }));
                let to = |r: usize| (0..3).map(|k| place[r][k] * p[k]).sum::<f64>() + place[r][3] - eye[r];
                (0..3).map(|r| to(r) * to(r)).sum::<f64>().sqrt()
            };
            let far = (0..8).map(corner).fold(0.0, f64::max);
            THICKER * wires.at_most(far as f32) * *longer as f32
        };
        wires.iter().map(of).fold(0.0, f32::max)
    };
    let mut standing = Standing::new(&forms, middle, &thick);
    for branch in branches {
        let many = meshes[&(branch.key, bare)].forms.len() as u32;
        for form in first[&branch.key]..first[&branch.key] + many {
            standing.add(
                &Thing {
                    form,
                    place: branch.place,
                    material: 0,
                    id: 0,
                    object: 0,
                },
                STILL,
                false,
            )?;
        }
    }
    // no plain view asks whether something is solid
    let pages = PagesThere::new(card, turns, standing, most, &|_| true, &|_| false, None)?;
    Ok(CrowdThere {
        middle,
        pages,
        forms: held,
        _trees: forms,
    })
}
