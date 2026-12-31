// SPDX-License-Identifier: GPL-3.0-or-later
//! What the graphics card holds of the shapes, within a limit: recipes, and pages of geometry in levels of detail. What was not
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
use orrastra_levels::{Group, Held, Levels, Page, Spot};
use orrastra_store::{Block, Bytes, Sum};

use crate::body::Body;
use crate::viewer::Field;

/// The card's memory is taken in pieces of this size.
const SLAB: u64 = 16 << 20;
/// Whatever lies in one begins at a multiple of this.
const GRAIN: u64 = 1024;
/// So much is brought to the card for one picture. Copying more would hold the window up.
const AT_ONCE: u64 = 16 << 20;
/// A job reads so much from the disk, and so many of them do so side by side.
const LOAD: u64 = 4 << 20;
const LOADS: usize = 4;
/// So many looks at a step the sorting of new recipes may take for one picture: about 10 ms on a fast card.
const SORTS: u64 = 2_000_000;
/// The card is asked this often how much is free.
const ASKS: Duration = Duration::from_secs(1);
/// Of what is free, this part is for shapes. The rest is for pictures, for other programs, and for what comes and goes.
const SHARE: f64 = 0.75;
/// With less than this nothing sensible can be drawn, so it is tried whatever the driver says.
const LEAST: u64 = 64 << 20;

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
    /// The last cut that needs it, and the last that counted its bytes.
    used: u64,
    counted: u64,
}

struct PageThere {
    there: There,
    groups: Box<[Group]>,
    /// Its places, for the processor, while some of its copies are looked at one by one, and the last cut that did.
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

/// Something a cut needs that is not on the card. What counts more comes first.
pub(crate) enum Wanted {
    Page {
        block: Block,
        page: Page,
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
            Wanted::Page { first, .. } | Wanted::Recipe { first, .. } => *first,
        }
    }

    pub fn bytes(&self) -> u64 {
        match self {
            Wanted::Page { page, .. } => taken(page.drawn()),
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
    jobs: Jobs,
    slabs: Vec<Option<Slab>>,
    pages: BySum<PageThere>,
    recipes: HashMap<Arc<Body>, (There, Field)>,
    /// How much all of it may take, when that was found out, and what a person or a test allows.
    limit: u64,
    asked: Option<Instant>,
    most: Option<u64>,
    /// What came from the disk and is not on the card yet.
    arrived: BySum<Arc<Bytes>>,
    loading: HashSet<Sum>,
    /// What could not be read. Its coarser page is drawn for it.
    lost: HashSet<Sum>,
    /// Counted by those who start a load, to know how many are on their way.
    loads: Arc<()>,
    from_disk: Receiver<(Sum, Option<Arc<Bytes>>)>,
    to_here: Sender<(Sum, Option<Arc<Bytes>>)>,
    /// So many bytes were brought to the card for this picture.
    pub brought: u64,
    /// Another number means that something came.
    pub news: u64,
    /// Counts the cuts.
    pub cut: u64,
}

impl Pool {
    pub fn new(card: &Arc<Card>, jobs: &Jobs) -> Pool {
        let (to_here, from_disk) = channel();
        Pool {
            card: card.clone(),
            jobs: jobs.clone(),
            slabs: vec![],
            pages: HashMap::default(),
            recipes: HashMap::new(),
            limit: 0,
            asked: None,
            most: None,
            arrived: HashMap::default(),
            loading: HashSet::new(),
            lost: HashSet::new(),
            loads: Arc::new(()),
            from_disk,
            to_here,
            brought: 0,
            news: 0,
            cut: 0,
        }
    }

    /// No more than this, whatever the card has.
    pub fn allow(&mut self, most: Option<u64>) {
        if self.most != most {
            self.most = most;
            self.asked = None;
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
            let free = self.card.memory_free() + self.taken();
            let limit = ((free as f64 * SHARE) as u64)
                .max(LEAST)
                .min(self.most.unwrap_or(u64::MAX));
            // others come and go: a little more room is no reason to draw everything anew
            if limit < self.limit || limit > self.limit + self.limit / 4 {
                self.limit = limit;
                self.shrink();
            }
        }
        self.limit / 8 * 7
    }

    /// Gives slabs back until all fit in the limit.
    fn shrink(&mut self) {
        while self.taken() > self.limit.max(SLAB) {
            let Some(last) = self.slabs.iter().rposition(Option::is_some) else {
                return;
            };
            self.slabs[last] = None;
            self.pages.retain(|_, p| p.there.slab != last);
            self.recipes.retain(|_, (there, _)| there.slab != last);
        }
    }

    /// Where a page is on the card. It counts as looked at by this cut. `bytes` grows by its size the first time.
    pub fn page(&mut self, sum: &Sum, bytes: &mut u64) -> Option<u64> {
        let there = &mut self.pages.get_mut(sum)?.there;
        there.look(self.cut, bytes);
        Some(there.address)
    }

    pub fn groups(&self, sum: &Sum) -> Box<[Group]> {
        self.pages.get(sum).map(|page| page.groups.clone()).unwrap_or_default()
    }

    pub fn spots(&mut self, sum: &Sum) -> Option<Arc<[Spot]>> {
        let (spots, used) = self.pages.get_mut(sum)?.spots.as_mut()?;
        *used = self.cut;
        Some(spots.clone())
    }

    pub fn recipe(&mut self, body: &Arc<Body>, bytes: &mut u64) -> Option<Field> {
        let (there, field) = self.recipes.get_mut(body)?;
        there.look(self.cut, bytes);
        Some(*field)
    }

    pub fn is_lost(&self, sum: &Sum) -> bool {
        self.lost.contains(sum)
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
            match bytes {
                Some(bytes) => drop(self.arrived.insert(sum, bytes)),
                None => drop(self.lost.insert(sum)),
            }
        }
    }

    /// Brings to the card what is wanted, as far as it is in memory and one picture can wait for it, and has the rest loaded.
    /// Nothing that a cut from number `now` on looked at goes for it. Says whether anything came, and whether all that is in
    /// memory found room.
    pub fn fill(
        &mut self,
        work: &mut Work,
        mut wanted: Vec<Wanted>,
        now: u64,
        sort: &orrastra_gpu::Compute,
    ) -> Result<(bool, bool)> {
        wanted.sort_by(|a, b| b.first().total_cmp(&a.first()));
        let (mut data, mut copies) = (vec![], vec![]);
        let (mut sorts, mut looks) = (vec![], 0);
        let (mut to_load, mut keep) = (vec![], HashMap::default());
        let (mut came, mut fits) = (false, true);
        for want in wanted {
            if self.brought + data.len() as u64 > AT_ONCE {
                if let Wanted::Page { block, .. } = &want
                    && let Some(bytes) = self.arrived.remove(&block.sum())
                {
                    keep.insert(block.sum(), bytes);
                }
                continue;
            }
            let start = data.len();
            match want {
                Wanted::Page { block, page, spots, .. } => {
                    let sum = block.sum();
                    let Some(bytes) = self.arrived.remove(&sum).or_else(|| block.at_hand()) else {
                        if !self.loading.contains(&sum) {
                            to_load.push(block);
                        }
                        continue;
                    };
                    let held = Held { page, bytes };
                    if !self.pages.contains_key(&sum) {
                        let long = page.drawn();
                        let Some(there) = self.take(long, now)? else {
                            fits = false;
                            continue;
                        };
                        data.extend_from_slice(&held.bytes[..long as usize]);
                        copies.push((start, there.slab, there.at, long));
                        let groups = held.groups().into();
                        let spots = None;
                        self.pages.insert(sum, PageThere { there, groups, spots });
                    }
                    if spots && let Some(known) = self.pages.get_mut(&sum) {
                        known.spots = Some((held.spots().into(), self.cut));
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
                    data.extend_from_slice(body.data());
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
                        data.resize(start + long as usize, 0);
                    } else {
                        // every step matters everywhere, after "nothing here yet"; without seams the value grows as the distance
                        let cell = [(1u32 << body.many) - 1, 0, 0, 0, 1.0e6f32.to_bits(), 1.0f32.to_bits()];
                        let cells = bytemuck::cast_slice(&cell).repeat(body.cells.many() as usize);
                        data.extend_from_slice(&cells);
                    }
                    copies.push((start, there.slab, there.at, long));
                    self.recipes.insert(body, (there, field));
                }
            }
            came = true;
        }
        self.arrived = keep;
        self.load(to_load);
        self.brought += data.len() as u64;
        if !data.is_empty() {
            let from = Buffer::of(&self.card, &data)?;
            for (start, slab, at, long) in copies {
                let to = &self.slabs[slab].as_ref().expect("it was just taken").buffer;
                work.copy(&from, start as u64, to, at, long);
            }
        }
        for field in sorts {
            let told = crate::viewer::Told::of(field);
            work.compute(sort, &told, field.count.map(|c| c.div_ceil(4)));
        }
        if self.cut.is_multiple_of(64) {
            let old = |used: u64| used + 256 < self.cut;
            self.pages.values_mut().for_each(|page| {
                page.spots.take_if(|(_, used)| old(*used));
            });
        }
        Ok((came, fits))
    }

    /// Room for something, if need be of what no cut from `now` on needs. None when there is none.
    fn take(&mut self, bytes: u64, now: u64) -> Result<Option<There>> {
        let long = taken(bytes);
        let mut old: Option<Vec<(u64, Old)>> = None;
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
                        used: self.cut,
                        counted: 0,
                    }));
                }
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
                let pages = self.pages.iter().map(|(sum, p)| (p.there.used, Old::Page(*sum)));
                let recipes = self
                    .recipes
                    .iter()
                    .map(|(body, (t, _))| (t.used, Old::Recipe(body.clone())));
                let mut all: Vec<_> = pages.chain(recipes).filter(|(used, _)| *used < now).collect();
                all.sort_unstable_by_key(|(used, _)| std::cmp::Reverse(*used));
                all
            });
            if old.is_empty() {
                return Ok(None);
            }
            // several at a time: one alone seldom leaves a hole that is big enough
            for (_, gone) in old.split_off(old.len().saturating_sub(8)) {
                let there = match gone {
                    Old::Page(sum) => self.pages.remove(&sum).map(|p| p.there),
                    Old::Recipe(body) => self.recipes.remove(&body).map(|r| r.0),
                };
                let there = there.expect("nobody else takes any out");
                let slab = self.slabs[there.slab].as_mut().expect("it holds something");
                slab.give(there.at, there.long);
                // a slab of another size, for one big thing
                if slab.is_empty() && slab.buffer.bytes() != SLAB {
                    self.slabs[there.slab] = None;
                }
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

enum Old {
    Page(Sum),
    Recipe(Arc<Body>),
}

impl There {
    fn look(&mut self, cut: u64, bytes: &mut u64) {
        self.used = cut;
        if self.counted != cut {
            self.counted = cut;
            *bytes += self.long;
        }
    }
}

/// What a page takes on the card.
pub(crate) fn bytes_of(levels: &Levels, page: usize) -> u64 {
    taken(levels.pages[page].drawn())
}
