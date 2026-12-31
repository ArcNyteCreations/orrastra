// SPDX-License-Identifier: GPL-3.0-or-later
//! What the graphics card holds of the shapes, within a limit: recipes, and patches of geometry in levels of detail. What was not
//! looked at for longest makes room for what is.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use anyhow::Result;
use orrastra_field::Cells;
use orrastra_gpu::{Buffer, Card, Memory, Work};
use orrastra_jobs::{Jobs, Urgency};
use orrastra_levels::{Group, Held, Levels, Patch, Spot};
use orrastra_store::{Block, Bytes, CardShare, CardUse, Sum, Watch};

use crate::body::Body;
use crate::viewer::Field;

/// The card's memory is taken in pieces of this size.
const SLAB: u64 = 16 << 20;
/// Whatever lies in one begins at a multiple of this.
const GRAIN: u64 = 1024;
/// So much is brought to the card for one picture. Copying more would hold the window up while someone turns the view.
pub(crate) const AT_ONCE: u64 = 8 << 20;
/// A job reads so much from the disk, and so many of them do so side by side.
const LOAD: u64 = 4 << 20;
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
    asked: Option<Instant>,
    share: CardShare,
    /// What came from the disk and is not on the card yet.
    arrived: BySum<Arc<Bytes>>,
    loading: HashSet<Sum>,
    /// Counted by those who start a load, to know how many are on their way.
    loads: Arc<()>,
    from_disk: Receiver<(Sum, Option<Arc<Bytes>>)>,
    to_here: Sender<(Sum, Option<Arc<Bytes>>)>,
    /// So many bytes were brought to the card for this picture.
    pub brought: u64,
    /// Then it has taken long enough for this picture, but for what has to come whole.
    pub until: Option<Instant>,
    /// Another number means that something came.
    pub news: u64,
    /// Counts the choices.
    pub choice: u64,
}

impl Pool {
    pub fn new(card: &Arc<Card>, jobs: &Jobs, share: CardShare) -> Pool {
        let (to_here, from_disk) = channel();
        Pool {
            card: card.clone(),
            jobs: jobs.clone(),
            share,
            slabs: vec![],
            patches: HashMap::default(),
            recipes: HashMap::new(),
            limit: 0,
            asked: None,
            arrived: HashMap::default(),
            loading: HashSet::new(),
            loads: Arc::new(()),
            from_disk,
            to_here,
            brought: 0,
            until: None,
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
            let limit = self.share.most(self.card.memory_free());
            // others come and go: a little more room is no reason to draw everything anew
            if limit < self.limit || limit > self.limit + self.limit / 4 {
                self.limit = limit;
                self.shrink();
            }
        }
        self.limit / 8 * 7
    }

    /// Tells the desk what is taken, how many times farther from the real shapes the pictures are, and how much is left out.
    pub fn say(&self, coarse: f64, left_out: usize) {
        self.share.say(CardUse {
            taken: self.taken(),
            most: self.limit,
            coarse,
            left_out,
        });
    }

    /// Gives slabs back until all fit in the limit.
    fn shrink(&mut self) {
        while self.taken() > self.limit.max(SLAB) {
            let Some(last) = self.slabs.iter().rposition(Option::is_some) else {
                return;
            };
            self.slabs[last] = None;
            self.patches.retain(|_, p| p.there.slab != last);
            self.recipes.retain(|_, (there, _)| there.slab != last);
        }
    }

    /// Where a patch is on the card. It counts as looked at by this choice. `bytes` grows by its size the first time.
    pub fn patch(&mut self, sum: &Sum, bytes: &mut u64) -> Option<u64> {
        let there = &mut self.patches.get_mut(sum)?.there;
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

    /// Whether something is on its way from the disk.
    pub fn loads(&self) -> bool {
        !self.loading.is_empty()
    }

    /// Takes in what came from the disk.
    pub fn collect(&mut self) {
        while let Ok((sum, bytes)) = self.from_disk.try_recv() {
            self.loading.remove(&sum);
            self.news += 1;
            self.arrived.extend(bytes.map(|bytes| (sum, bytes))); // none when it is lost
        }
    }

    /// Brings to the card what is wanted, as far as it is in memory and about `most` bytes, and has the rest loaded.
    /// Nothing that a choice from number `now` on looked at goes for it. Says whether anything came, and whether all that is in
    /// memory found room.
    pub fn fill(
        &mut self,
        work: &mut Work,
        mut wanted: Vec<Wanted>,
        now: u64,
        most: u64,
        sort: &orrastra_gpu::Compute,
    ) -> Result<(bool, bool)> {
        let late = |until: Option<Instant>| until.is_some_and(|until| Instant::now() >= until);
        let most = if self.brought > 0 && late(self.until) { 0 } else { most };
        wanted.sort_by(|a, b| b.first().total_cmp(&a.first()));
        let (mut data, mut copies) = (0, vec![]);
        let (mut sorts, mut looks) = (vec![], 0);
        let (mut to_load, mut keep) = (vec![], HashMap::default());
        let (mut came, mut fits) = (false, true);
        for want in wanted {
            if self.brought + data > most {
                if let Wanted::Patch { block, .. } = &want
                    && let Some(bytes) = self.arrived.remove(&block.sum())
                {
                    keep.insert(block.sum(), bytes);
                }
                continue;
            }
            match want {
                Wanted::Patch {
                    block, patch, spots, ..
                } => {
                    let sum = block.sum();
                    let Some(bytes) = self.arrived.remove(&sum).or_else(|| block.at_hand()) else {
                        if !self.loading.contains(&sum) {
                            to_load.push(block);
                        }
                        continue;
                    };
                    let held = Held { patch, bytes };
                    if !self.patches.contains_key(&sum) {
                        let long = patch.drawn();
                        let Some(there) = self.take(long, now)? else {
                            fits = false;
                            continue;
                        };
                        data += long;
                        copies.push((
                            Copied::Patch(sum, held.bytes.clone(), long as usize),
                            there.slab,
                            there.at,
                        ));
                        let groups = held.groups().into();
                        let spots = None;
                        self.patches.insert(
                            sum,
                            PatchThere {
                                there,
                                block: block.watch(),
                                groups,
                                spots,
                            },
                        );
                    }
                    if spots && let Some(known) = self.patches.get_mut(&sum) {
                        known.spots = Some((held.spots().into(), self.choice));
                    }
                }
                Wanted::Recipe { body, .. } => {
                    let many = body.cells.many() * u64::from(body.many);
                    if body.sorts() && looks >= SORTS {
                        continue;
                    }
                    let (steps, long) = (body.data().len(), recipe_bytes(&body));
                    let Some(there) = self.take(long, now)? else {
                        fits = false;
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
                        sorts.push(field);
                        all.resize(long as usize, 0);
                    } else {
                        // every step matters everywhere, after "nothing here yet"; without seams the value grows as the distance
                        let cell = [(1u32 << body.many) - 1, 0, 0, 0, 1.0e6f32.to_bits(), 1.0f32.to_bits()];
                        let cells = bytemuck::cast_slice(&cell).repeat(body.cells.many() as usize);
                        all.extend_from_slice(&cells);
                    }
                    data += long;
                    copies.push((Copied::Recipe(all), there.slab, there.at));
                    self.recipes.insert(body, (there, field));
                }
            }
            came = true;
        }
        self.arrived = keep;
        self.load(to_load);
        if !copies.is_empty() {
            copies.sort_by_key(|(what, ..)| matches!(what, Copied::Patch(..)));
            let sure = copies.iter().filter(|(what, ..)| matches!(what, Copied::Recipe(_)));
            let sure = sure.count().max(1);
            let all = copies.iter().map(|(what, slab, at)| {
                let to = &self.slabs[*slab].as_ref().expect("it was just taken").buffer;
                let bytes = match what {
                    Copied::Patch(_, bytes, long) => &bytes[..*long],
                    Copied::Recipe(all) => all,
                };
                (bytes, to, *at)
            });
            let many = work.bring(all, |many| many < sure || !late(self.until))?;
            // the rest comes with the next picture
            for (what, ..) in copies.drain(many..) {
                if let Copied::Patch(sum, bytes, long) = what
                    && let Some(patch) = self.patches.remove(&sum)
                {
                    self.give(&patch.there);
                    self.arrived.insert(sum, bytes);
                    data -= long as u64;
                }
            }
        }
        self.brought += data;
        for field in sorts {
            let told = crate::viewer::Told::of(field);
            work.compute(sort, &told, field.count.map(|c| c.div_ceil(4)));
        }
        if self.choice.is_multiple_of(64) {
            let old = |used: u64| used + 256 < self.choice;
            self.patches.values_mut().for_each(|patch| {
                patch.spots.take_if(|(_, used)| old(*used));
            });
        }
        Ok((came, fits))
    }

    /// Takes out the patches whose blocks nobody has any more. Gives whether there were any.
    fn let_go(&mut self) -> bool {
        let gone: Vec<_> = self.patches.extract_if(|_, p| p.block.is_gone()).collect();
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
            if !std::mem::replace(&mut looked, true) && self.let_go() {
                continue;
            }
            let size = long.max(SLAB.min(self.limit));
            if self.taken() + size <= self.limit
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

    fn load(&mut self, blocks: Vec<Block>) {
        let mut blocks = blocks.into_iter().peekable();
        while blocks.peek().is_some() && Arc::weak_count(&self.loads) < LOADS {
            let mut some = vec![];
            let mut bytes = 0;
            while bytes < LOAD
                && let Some(block) = blocks.next()
            {
                bytes += block.len() as u64;
                self.loading.insert(block.sum());
                some.push(block);
            }
            let (send, on_its_way): (_, Weak<()>) = (self.to_here.clone(), Arc::downgrade(&self.loads));
            let work = move |job: &Arc<_>| {
                let _counts = on_its_way;
                let job: &Arc<orrastra_jobs::Job> = job;
                for block in some {
                    job.check()?;
                    // nobody listens any more: the view is gone
                    if send.send((block.sum(), block.read().ok())).is_err() {
                        break;
                    }
                }
                Ok(())
            };
            self.jobs.start("", "Loading what is seen", Urgency::View, work, |_| {});
        }
    }
}

/// Something on its way to the card.
enum Copied {
    /// So many bytes of a patch, from the first on.
    Patch(Sum, Arc<Bytes>, usize),
    Recipe(Vec<u8>),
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
