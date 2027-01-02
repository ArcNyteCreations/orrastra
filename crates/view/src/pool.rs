// SPDX-License-Identifier: GPL-3.0-or-later
//! What the graphics card holds of the shapes, within a limit: recipes, and patches of geometry in levels of detail. What was not
//! looked at for longest makes room for what is.

use std::collections::{BTreeMap, HashMap};
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use anyhow::Result;
use orrastra_field::Cells;
use orrastra_gpu::{Buffer, Card, Memory, Work};
use orrastra_jobs::{Jobs, Urgency};
use orrastra_levels::{Group, Held, Levels, Patch, Spot};
use orrastra_store::{Block, Bytes, CardShare, CardUse, Short, Sum, Watch};

use crate::body::Body;
use crate::viewer::Field;

/// The card's memory is taken in pieces of this size.
const SLAB: u64 = 16 << 20;
/// Whatever lies in one begins at a multiple of this.
const GRAIN: u64 = 1024;
/// So much of recipes is brought to the card for one picture. More would hold the window up while someone turns the view.
pub(crate) const AT_ONCE: u64 = 8 << 20;
/// A job gets patches of so many bytes ready for the card, and so many jobs do so side by side: no picture copies more than all of
/// them have.
const LOAD: u64 = 8 << 20;
const LOADS: usize = 4;
/// So many looks at a step the sorting of new recipes may take for one picture: about 10 ms on a fast card.
const SORTS: u64 = 2_000_000;
/// The card is asked this often how much is free.
const ASKS: Duration = Duration::from_secs(1);

/// A sum is as good as a hash.
#[derive(Default)]
pub(crate) struct AsItIs(u64);

impl Hasher for AsItIs {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        if let Some(first) = bytes.first_chunk::<8>() {
            self.0 ^= u64::from_le_bytes(*first);
        }
    }

    fn write_usize(&mut self, _: usize) {}
}

pub(crate) type BySum<T> = HashMap<Sum, T, BuildHasherDefault<AsItIs>>;

/// Where something lies on the card.
struct There {
    slab: usize,
    at: u64,
    long: u64,
    address: u64,
    /// The last choice that needs it, and the last that counted its bytes.
    used: u64,
    counted: u64,
}

struct PatchThere {
    there: There,
    block: Watch,
    groups: Box<[Group]>,
    /// Its places, for the processor, while some of its copies are looked at one by one, and the last choice that did.
    spots: Option<(Arc<[Spot]>, u64)>,
}

struct Slab {
    buffer: Buffer,
    /// From where on so many bytes are free.
    free: BTreeMap<u64, u64>,
}

impl Slab {
    fn take(&mut self, long: u64) -> Option<u64> {
        let (at, room) = self
            .free
            .iter()
            .find(|(_, room)| **room >= long)
            .map(|(a, r)| (*a, *r))?;
        self.free.remove(&at);
        if room > long {
            self.free.insert(at + long, room - long);
        }
        Some(at)
    }

    fn give(&mut self, mut at: u64, mut long: u64) {
        if let Some(after) = self.free.remove(&(at + long)) {
            long += after;
        }
        if let Some((before, room)) = self.free.range(..at).next_back().map(|(b, r)| (*b, *r))
            && before + room == at
        {
            (at, long) = (before, room + long);
        }
        self.free.insert(at, long);
    }

    fn is_empty(&self) -> bool {
        self.free.get(&0) == Some(&self.buffer.bytes())
    }
}

/// Something a choice needs that is not on the card. What counts more comes first.
pub(crate) enum Wanted {
    Patch {
        block: Block,
        patch: Patch,
        first: f32,
        /// Its places are needed here too.
        spots: bool,
    },
    Recipe {
        body: Arc<Body>,
        first: f32,
    },
}

impl Wanted {
    pub fn first(&self) -> f32 {
        match self {
            Wanted::Patch { first, .. } | Wanted::Recipe { first, .. } => *first,
        }
    }

    pub fn bytes(&self) -> u64 {
        match self {
            Wanted::Patch { patch, .. } => taken(patch.drawn()),
            Wanted::Recipe { body, .. } => taken(recipe_bytes(body)),
        }
    }
}

/// So much of a slab goes for so many bytes.
fn taken(bytes: u64) -> u64 {
    bytes.max(1).next_multiple_of(GRAIN)
}

fn recipe_bytes(body: &Body) -> u64 {
    body.data().len() as u64 + body.cells.many() * Cells::BYTES
}

pub(crate) struct Pool {
    card: Arc<Card>,
    pub jobs: Jobs,
    slabs: Vec<Option<Slab>>,
    patches: BySum<PatchThere>,
    recipes: HashMap<Arc<Body>, (There, Field)>,
    /// How much all of it may take, and when that was found out.
    limit: u64,
    /// What doesn't allow more.
    limited_by: Short,
    asked: Option<Instant>,
    share: CardShare,
    /// What jobs get ready for the card. It has its room there already, but for what is there and only has to be known here too.
    coming: BySum<Option<There>>,
    /// What they are done with.
    ready: Vec<Batch>,
    /// Counted by those who start a job, to know how many are on their way.
    loads: Arc<()>,
    batches: Receiver<Batch>,
    to_here: Sender<Batch>,
    /// So long is the smallest thing that found no room the last time.
    short: Option<u64>,
    /// So many bytes were brought to the card for this picture.
    pub brought: u64,
    /// Another number means that something came.
    pub news: u64,
    /// Counts the choices.
    pub choice: u64,
}

impl Pool {
    pub fn new(card: &Arc<Card>, jobs: &Jobs, share: CardShare) -> Pool {
        let (to_here, batches) = channel();
        Pool {
            card: card.clone(),
            jobs: jobs.clone(),
            share,
            slabs: vec![],
            patches: HashMap::default(),
            recipes: HashMap::new(),
            limit: 0,
            limited_by: Short::Card,
            asked: None,
            coming: HashMap::default(),
            ready: vec![],
            loads: Arc::new(()),
            batches,
            to_here,
            short: None,
            brought: 0,
            news: 0,
            choice: 0,
        }
    }

    /// Bytes of the card's memory that are taken now.
    pub fn taken(&self) -> u64 {
        self.slabs.iter().flatten().map(|s| s.buffer.bytes()).sum()
    }

    /// How many bytes of shapes there may be. Some of the limit is lost between them, and at the end of each slab.
    pub fn room(&mut self) -> u64 {
        if self.asked.is_none_or(|asked| asked.elapsed() > ASKS) {
            self.asked = Some(Instant::now());
            let (limit, by) = self.share.most(self.card.memory_free());
            self.limited_by = by;
            // others come and go: a little more room is no reason to draw everything anew
            if limit < self.limit || limit > self.limit + self.limit / 4 {
                self.limit = limit;
                self.shrink();
            }
        }
        self.limit / 8 * 7
    }

    /// Tells the desk what is taken, how many times farther from the real shapes the pictures are, whether that is for want of memory, and how
    /// much is left out.
    pub fn say(&self, coarse: f64, is_full: bool, left_out: usize) {
        self.share.say(CardUse {
            taken: self.taken(),
            most: self.limit,
            coarse,
            short: if is_full { self.limited_by } else { Short::Pace },
            left_out,
            needs: 0,
        });
    }

    /// Gives slabs back until all fit in the limit: the smallest that is enough, or else the largest.
    fn shrink(&mut self) {
        while self.taken() > self.limit.max(SLAB) {
            let over = self.taken() - self.limit;
            let all = self.slabs.iter().enumerate();
            let all = all.filter_map(|(i, slab)| Some((slab.as_ref()?.buffer.bytes(), i)));
            let is_enough = |(bytes, _): &(u64, usize)| *bytes >= over;
            let Some((_, last)) = all.clone().filter(is_enough).min().or_else(|| all.max()) else {
                return;
            };
            self.give_back(last);
        }
    }

    /// Gives all slabs back.
    pub fn empty(&mut self) {
        (0..self.slabs.len()).for_each(|i| self.give_back(i));
        self.say(0.0, false, 0);
    }

    fn give_back(&mut self, slab: usize) {
        self.slabs[slab] = None;
        self.patches.retain(|_, p| p.there.slab != slab);
        self.recipes.retain(|_, (there, _)| there.slab != slab);
        self.coming
            .retain(|_, there| there.as_ref().is_none_or(|there| there.slab != slab));
    }

    /// Where a patch is on the card. It counts as looked at by this choice. `bytes` grows by its size the first time.
    pub fn patch(&mut self, block: &Block, bytes: &mut u64) -> Option<u64> {
        let known = self.patches.get_mut(&block.sum())?;
        // made anew with the same in it: this is the one that counts from now on
        if known.block.is_gone() {
            known.block = block.watch();
        }
        let there = &mut known.there;
        there.look(self.choice, bytes);
        Some(there.address)
    }

    pub fn groups(&self, sum: &Sum) -> Box<[Group]> {
        self.patches
            .get(sum)
            .map(|patch| patch.groups.clone())
            .unwrap_or_default()
    }

    pub fn spots(&mut self, sum: &Sum) -> Option<Arc<[Spot]>> {
        let (spots, used) = self.patches.get_mut(sum)?.spots.as_mut()?;
        *used = self.choice;
        Some(spots.clone())
    }

    pub fn recipe(&mut self, body: &Arc<Body>, bytes: &mut u64) -> Option<Field> {
        let (there, field) = self.recipes.get_mut(body)?;
        there.look(self.choice, bytes);
        Some(*field)
    }

    /// Whether something is on its way.
    pub fn loads(&self) -> bool {
        !self.coming.is_empty()
    }

    /// Takes in what is ready.
    pub fn collect(&mut self) {
        while let Ok(batch) = self.batches.try_recv() {
            self.ready.push(batch);
            self.news += 1;
        }
    }

    /// Has the card copy what is ready.
    pub fn arrive(&mut self, work: &mut Work) {
        for Batch { from, all } in std::mem::take(&mut self.ready) {
            let mut copies = vec![];
            for Ready {
                sum,
                watch,
                at,
                long,
                groups,
                spots,
            } in all
            {
                // the slab it was meant for may be gone
                let Some(there) = self.coming.remove(&sum) else {
                    continue;
                };
                let spots = spots.map(|spots| (spots, self.choice));
                match (there, at) {
                    (Some(there), Some(at)) => {
                        copies.push((at, there.slab, there.at, long));
                        let block = watch;
                        self.patches.insert(
                            sum,
                            PatchThere {
                                there,
                                block,
                                groups,
                                spots,
                            },
                        );
                    }
                    // it is lost
                    (Some(there), None) => self.give(&there),
                    (None, _) => {
                        if let Some(known) = self.patches.get_mut(&sum) {
                            known.spots = spots.or(known.spots.take());
                        }
                    }
                }
            }
            if let Some(from) = from {
                let to = |slab: usize| &self.slabs[slab].as_ref().expect("it holds room for this").buffer;
                let all = copies
                    .iter()
                    .map(|&(at, slab, to_at, long)| (at, to(slab), to_at, long));
                work.bring(&from, all);
            }
        }
    }

    /// Has patches that are wanted got ready by jobs, and brings about `most` bytes of recipes to the card. Nothing that a choice
    /// from number `now` on looked at goes for it. Says whether any recipe came, and whether all that is wanted found room.
    pub fn fill(
        &mut self,
        work: &mut Work,
        mut wanted: Vec<Wanted>,
        now: u64,
        most: u64,
        sort: &[orrastra_gpu::Compute; 2], // for recipes without a bevel, and with one
    ) -> Result<(bool, bool)> {
        wanted.sort_by(|a, b| b.first().total_cmp(&a.first()));
        let (mut data, mut copies) = (0, vec![]);
        let (mut sorts, mut looks) = (vec![], 0);
        let mut asked = [vec![], vec![]];
        let mut new = vec![];
        self.short = None;
        for want in wanted {
            match want {
                Wanted::Patch {
                    block, patch, spots, ..
                } => {
                    let sum = block.sum();
                    let many: u64 = asked.iter().flatten().map(|ask: &Ask| ask.patch.drawn()).sum();
                    let jobs = Arc::weak_count(&self.loads) as u64;
                    if self.coming.contains_key(&sum) || many + jobs * LOAD >= LOADS as u64 * LOAD {
                        continue;
                    }
                    let there = match self.patches.contains_key(&sum) {
                        true => None,
                        false => {
                            let Some(there) = self.take(patch.drawn(), now)? else {
                                continue;
                            };
                            Some(there)
                        }
                    };
                    let bytes = block.at_hand();
                    let brings = there.is_some();
                    self.coming.insert(sum, there);
                    // what has to come from the disk keeps nothing else waiting
                    asked[usize::from(bytes.is_none())].push(Ask {
                        block,
                        bytes,
                        patch,
                        brings,
                        spots,
                    });
                }
                Wanted::Recipe { body, .. } => {
                    let many = body.cells.many() * u64::from(body.many);
                    if self.brought + data > most || body.sorts() && looks >= SORTS {
                        continue;
                    }
                    let (steps, long) = (body.data().len(), recipe_bytes(&body));
                    let Some(there) = self.take(long, now)? else {
                        continue;
                    };
                    let mut all = body.data().to_vec();
                    let field = Field {
                        steps: there.address,
                        cells: there.address + steps as u64,
                        low: body.cells.low,
                        size: body.cells.size,
                        count: body.cells.count,
                        many: body.many,
                    };
                    if body.sorts() {
                        looks += many;
                        sorts.push((usize::from(body.bevel), field));
                        all.resize(long as usize, 0);
                    } else {
                        // every step matters everywhere, after "nothing here yet"; without seams the value grows as the distance
                        let cell = [(1u32 << body.many) - 1, 0, 0, 0, 1.0e6f32.to_bits(), 1.0f32.to_bits()];
                        let cells = bytemuck::cast_slice(&cell).repeat(body.cells.many() as usize);
                        all.extend_from_slice(&cells);
                    }
                    data += long;
                    copies.push((all, there.slab, there.at));
                    new.push((body, there, field));
                }
            }
        }
        asked.into_iter().for_each(|asked| self.get_ready(asked));
        if !copies.is_empty() {
            let mut from = match Buffer::new(&self.card, data, Memory::Bring) {
                Ok(from) => from,
                Err(e) => {
                    new.iter().for_each(|(_, there, _)| self.give(there));
                    return Err(e);
                }
            };
            let mut at = 0;
            let all = copies.iter().map(|(bytes, slab, to_at)| {
                from.write(at, bytes);
                at += bytes.len() as u64;
                let to = &self.slabs[*slab].as_ref().expect("it was just taken").buffer;
                (at - bytes.len() as u64, to, *to_at, bytes.len() as u64)
            });
            let all: Vec<_> = all.collect();
            work.bring(&from, all);
        }
        self.brought += data;
        let came = !new.is_empty();
        let new = new.into_iter().map(|(body, there, field)| (body, (there, field)));
        self.recipes.extend(new);
        for (which, field) in sorts {
            let told = crate::viewer::Told::of(field);
            work.compute(&sort[which], &told, field.count.map(|c| c.div_ceil(4)));
        }
        if self.choice.is_multiple_of(64) {
            let old = |used: u64| used + 256 < self.choice;
            self.patches.values_mut().for_each(|patch| {
                patch.spots.take_if(|(_, used)| old(*used));
            });
        }
        Ok((came, self.short.is_none()))
    }

    /// Takes out the patches whose blocks nobody has any more, and that no choice from `now` on needs: another block may hold the
    /// same. Gives whether there were any.
    fn let_go(&mut self, now: u64) -> bool {
        let gone: Vec<_> = self
            .patches
            .extract_if(|_, p| p.block.is_gone() && p.there.used < now)
            .collect();
        gone.iter().for_each(|(_, patch)| self.give(&patch.there));
        !gone.is_empty()
    }

    /// Makes the room of something free that was taken out.
    fn give(&mut self, there: &There) {
        let slab = self.slabs[there.slab].as_mut().expect("it holds something");
        slab.give(there.at, there.long);
        // a slab of another size, for one big thing
        if slab.is_empty() && slab.buffer.bytes() != SLAB {
            self.slabs[there.slab] = None;
        }
    }

    /// Room for something, if need be of what no choice from `now` on needs. None when there is none.
    fn take(&mut self, bytes: u64, now: u64) -> Result<Option<There>> {
        let long = taken(bytes);
        let mut old: Option<Vec<(u64, Old)>> = None;
        let mut looked = false;
        loop {
            let found = self.slabs.iter_mut().enumerate();
            let found = found.filter_map(|(i, slab)| Some((i, slab.as_mut()?)));
            for (i, slab) in found {
                if let Some(at) = slab.take(long) {
                    return Ok(Some(There {
                        slab: i,
                        at,
                        long,
                        address: slab.buffer.address() + at,
                        used: self.choice,
                        counted: 0,
                    }));
                }
            }
            // what belongs to a shape that is gone makes room first: a value that is dragged leaves many behind
            if !std::mem::replace(&mut looked, true) && self.let_go(now) {
                continue;
            }
            // the last one gets what is left
            let left = self.limit.saturating_sub(self.taken()) / GRAIN * GRAIN;
            let size = long.max(SLAB.min(left));
            if size <= left
                && let Ok(buffer) = Buffer::new(&self.card, size, Memory::Card)
            {
                let slab = Slab {
                    free: [(0, buffer.bytes())].into(),
                    buffer,
                };
                match self.slabs.iter().position(Option::is_none) {
                    Some(i) => self.slabs[i] = Some(slab),
                    None => self.slabs.push(Some(slab)),
                }
                continue;
            }
            let old = old.get_or_insert_with(|| {
                let patches = self.patches.iter().map(|(sum, p)| (p.there.used, Old::Patch(*sum)));
                let recipes = self
                    .recipes
                    .iter()
                    .map(|(body, (t, _))| (t.used, Old::Recipe(body.clone())));
                let mut all: Vec<_> = patches.chain(recipes).filter(|(used, _)| *used < now).collect();
                all.sort_unstable_by_key(|(used, _)| std::cmp::Reverse(*used));
                all
            });
            if old.is_empty() {
                self.short = Some(self.short.map_or(long, |short| short.min(long)));
                return Ok(None);
            }
            // several at a time: one alone seldom leaves a hole that is big enough
            for (_, gone) in old.split_off(old.len().saturating_sub(8)) {
                let there = match gone {
                    Old::Patch(sum) => self.patches.remove(&sum).map(|p| p.there),
                    Old::Recipe(body) => self.recipes.remove(&body).map(|r| r.0),
                };
                self.give(&there.expect("nobody else takes any out"));
            }
        }
    }

    /// Moves what lies in one of the slabs together, when only the gaps in it keep something out that found no room the last time.
    /// Says whether it did: then everything has to be looked up anew.
    pub fn gather(&mut self, work: &mut Work) -> Result<bool> {
        let Some(short) = self.short.take() else {
            return Ok(false);
        };
        let free = |slab: &Slab| slab.free.values().sum::<u64>();
        let all = self.slabs.iter().enumerate();
        let all = all.filter_map(|(i, slab)| Some((free(slab.as_ref()?), i)));
        let Some((free, slab)) = all.max().filter(|(free, _)| *free >= short) else {
            return Ok(false);
        };
        let patches = self.patches.values_mut().map(|p| (&mut p.there, None));
        let coming = self.coming.values_mut().flatten().map(|there| (there, None));
        let recipes = self.recipes.values_mut().map(|(there, field)| (there, Some(field)));
        let all = patches.chain(coming).chain(recipes);
        let mut all: Vec<_> = all.filter(|(there, _)| there.slab == slab).collect();
        all.sort_unstable_by_key(|(there, _)| there.at);
        let into = self.slabs[slab].as_mut().expect("it has room");
        let bytes = into.buffer.bytes() - free;
        // by way of another place, as what is copied may lie over where it goes
        let Ok(aside) = Buffer::new(&self.card, bytes.max(1), Memory::Card) else {
            return Ok(false);
        };
        let mut at = 0;
        let out = all.iter().map(|(there, _)| {
            at += there.long;
            (there.at, &aside, at - there.long, there.long)
        });
        work.bring(&into.buffer, out);
        work.copy(&aside, 0, &into.buffer, 0, bytes);
        at = 0;
        for (there, field) in all {
            (there.at, there.address) = (at, into.buffer.address() + at);
            at += there.long;
            if let Some(field) = field {
                field.cells = there.address + (field.cells - field.steps);
                field.steps = there.address;
            }
        }
        into.free = [(at, free)].into();
        Ok(true)
    }

    /// Has jobs read all this, from the disk if need be, and put it where the card can copy it from.
    fn get_ready(&mut self, asked: Vec<Ask>) {
        let mut asked = asked.into_iter().peekable();
        while asked.peek().is_some() {
            let (mut some, mut bytes) = (vec![], 0);
            while bytes < LOAD
                && let Some(ask) = asked.next()
            {
                bytes += if ask.brings { ask.patch.drawn() } else { 0 };
                some.push(ask);
            }
            let (send, on_its_way): (_, Weak<()>) = (self.to_here.clone(), Arc::downgrade(&self.loads));
            let card = self.card.clone();
            let work = move |_: &_| {
                let _counts = on_its_way;
                let _ = send.send(ready(&card, some, bytes)); // the view may be gone
                Ok(())
            };
            self.jobs.start("", "Loading what is seen", Urgency::Hand, work, |_| {});
        }
    }
}

/// A patch to be got ready.
struct Ask {
    block: Block,
    bytes: Option<Arc<Bytes>>,
    patch: Patch,
    /// It has to be brought to the card. Else it is there, and only what is asked for here is missing.
    brings: bool,
    spots: bool,
}

/// Patches that lie where the card can copy them from.
struct Batch {
    from: Option<Buffer>,
    all: Vec<Ready>,
}

struct Ready {
    sum: Sum,
    watch: Watch,
    /// Where it lies in the batch, if it does, and how much of it the card needs.
    at: Option<u64>,
    long: u64,
    groups: Box<[Group]>,
    spots: Option<Arc<[Spot]>>,
}

fn ready(card: &Arc<Card>, asked: Vec<Ask>, bytes: u64) -> Batch {
    let mut from = (bytes > 0)
        .then(|| Buffer::new(card, bytes, Memory::Bring).ok())
        .flatten();
    let mut full = 0;
    let all = asked.into_iter().map(|ask| {
        let Ask {
            block,
            bytes,
            patch,
            brings,
            spots,
        } = ask;
        let held = bytes.or_else(|| block.read().ok()).map(|bytes| Held { patch, bytes });
        let long = patch.drawn();
        let mut at = None;
        if brings && let (Some(from), Some(held)) = (&mut from, &held) {
            from.write(full, &held.bytes[..long as usize]);
            at = Some(full);
            full += long;
        }
        Ready {
            sum: block.sum(),
            watch: block.watch(),
            at,
            long,
            groups: held.as_ref().map(|held| held.groups().into()).unwrap_or_default(),
            spots: held.filter(|_| spots).map(|held| held.spots().into()),
        }
    });
    let all = all.collect();
    Batch { from, all }
}

enum Old {
    Patch(Sum),
    Recipe(Arc<Body>),
}

impl There {
    fn look(&mut self, choice: u64, bytes: &mut u64) {
        self.used = choice;
        if self.counted != choice {
            self.counted = choice;
            *bytes += self.long;
        }
    }
}

/// What a patch takes on the card.
pub(crate) fn bytes_of(levels: &Levels, patch: usize) -> u64 {
    taken(levels.patches[patch].drawn())
}
