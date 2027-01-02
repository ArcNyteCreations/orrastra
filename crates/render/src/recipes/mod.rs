// SPDX-License-Identifier: GPL-3.0-or-later
//! Recipes on the card, made ready for rays: their steps, and which of them matter where. The card finds that out itself, cell by cell,
//! in works that are all short however long a recipe is.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use anyhow::{Context, Result};
use bytemuck::{Pod, Zeroable};
use orrastra_field::{V3, Written};
use orrastra_gpu::{Buffer, Card, Code, Compute, Memory, Turns};

use crate::placed::put;
use crate::programs::side_by_side;

/// The programs that make shapes ready, in the order they run.
pub(crate) const fn programs(pieces: bool) -> [(Code, &'static str); 4] {
    let code = match pieces {
        true => orrastra_gpu::code!("sort_pieces"),
        false => orrastra_gpu::code!("sort"),
    };
    [
        (code, "take_blocks"),
        (code, "cut_up"),
        (code, "share_room"),
        (code, "settle_cells"),
    ]
}

/// Those for shapes without steps of many pieces, and for shapes with: made only once there is one.
pub(crate) struct Sorting {
    plain: [Compute; 4],
    pieces: OnceLock<[Compute; 4]>,
}

impl Sorting {
    pub fn new(plain: [Compute; 4]) -> Sorting {
        let pieces = OnceLock::new();
        Sorting { plain, pieces }
    }

    fn get(&self, card: &Arc<Card>, pieces: bool) -> Result<&[Compute; 4]> {
        if !pieces {
            return Ok(&self.plain);
        }
        if let Some(made) = self.pieces.get() {
            return Ok(made);
        }
        let made = side_by_side(card, programs(true))?;
        Ok(self.pieces.get_or_init(|| made))
    }
}

/// What one work may cost: steps looked at, times what the hardest one of the shape costs.
const WORK: u32 = 4 << 20;
/// So many works go to the card before we ask whether that was all. Cells have three levels, so less can't be enough.
const AT_ONCE: usize = 4;
/// Shapes of no more steps than this together are little work, and all of it goes to the card at once.
const FEW: u32 = 64;
/// For as many works as this at most, all that may be needed go to the card without a word from it in between.
const SURELY: u64 = 16;
/// Shapes are made ready together until they may need so many blocks of 64 cells.
const BLOCKS: u32 = 1 << 16;
/// Blocks for each step of a shape, and numbers in lists for each block. When a shape has no room left, cells stay larger than they should
/// be: as right to a hair, only slower. Which ones depends on the shape alone, or two renders of it would not be the same.
const BLOCKS_A_STEP: u32 = 16;
const LISTED: u32 = 192;

/// Room to work in is kept up to so many bytes: enough for a part of 1,000 steps.
const KEPT: u64 = 64 << 20;

/// Bytes of a block of 64 cells.
const CELLS: u64 = 64 * 12;

/// The other half of shaders/recipe.slang and cells.slang, byte for byte.
#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct RecipeOnCard {
    steps: u64,
    data: u64,
    cells: u64,
    lists: u64,
    low: V3,
    size: f32,
    count: [u32; 3],
    many: u32,
    block: u32,
    first: u32,
    blocks_left: u32,
    lists_left: u32,
    deep: f32,
    spare: u32,
}

const RECIPE: u64 = size_of::<RecipeOnCard>() as u64;

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Block {
    recipe: u64,
    level: u32,
    first: u32,
    many: u32,
    low: V3,
    size: f32,
    middle: V3,
    around: f32,
    notes: u32,
    cost: u32,
    wants: [u32; 2],
    gets: u32,
    next: u32,
    needs: u32,
    lists: u32,
    spare: u32,
}

#[derive(Clone, Copy, Default, Pod, Zeroable)]
#[repr(C)]
struct Waiting {
    blocks: u64,
    notes: u64,
    notes_most: u32,
    lists: u32,
    made: u32,
    taken: u32,
    from: u32,
    many: u32,
    groups: [u32; 3],
    spare: u32,
}

const WAITING: u64 = size_of::<Waiting>() as u64;

/// Where one lies. It stays there as long as one of these does.
#[derive(Clone)]
pub(crate) struct RecipeThere {
    pub address: u64,
    /// Those that were made ready together share these.
    _held: Arc<[Buffer; 2]>,
    /// This one's own, to tell who still has it.
    used: Arc<()>,
}

impl RecipeThere {
    /// Whether anyone but [`Recipes`] has it.
    fn is_used(&self) -> bool {
        Arc::strong_count(&self.used) > 1
    }
}

/// Room to work in, kept for the next shapes.
struct Scratch {
    waiting: Buffer,
    notes: Buffer,
    cells: Buffer,
    lists: Buffer,
    counts: Buffer,
}

/// All recipes that are on the card.
pub(crate) struct Recipes {
    programs: Arc<Sorting>,
    scratch: Option<Scratch>,
    /// By where each is kept, see [`key`].
    known: HashMap<usize, (Arc<Written>, RecipeThere)>,
}

impl Recipes {
    pub fn new(programs: Arc<Sorting>) -> Recipes {
        Recipes {
            programs,
            scratch: None,
            known: HashMap::new(),
        }
    }

    /// Puts these on the card, those that are not there yet, and lets go of all others.
    pub fn ready(&mut self, card: &Arc<Card>, turns: &mut Turns, all: &[Arc<Written>]) -> Result<Vec<RecipeThere>> {
        let mut old = std::mem::take(&mut self.known);
        let mut new = vec![];
        for shape in all {
            let at = key(shape);
            match old.remove(&at) {
                Some(there) => drop(self.known.insert(at, there)),
                None if self.known.contains_key(&at) => {}
                None => {
                    if new.iter().all(|other: &&Arc<Written>| key(other) != at) {
                        new.push(shape);
                    }
                }
            }
        }
        // first, or the card has to hold both. What is picked comes alone, and the others of its scene are still shown: they stay known
        old.retain(|_, (_, there)| there.is_used());
        // a shape always goes through the same programs, whatever is beside it: two may round differently
        new.sort_by_key(|shape| shape.has_pieces());
        let mut left = &new[..];
        while !left.is_empty() {
            let (mut much, pieces) = (0, left[0].has_pieces());
            let fit = left.iter().take_while(|shape| {
                much += blocks(shape);
                much <= BLOCKS && shape.has_pieces() == pieces
            });
            let (now, rest) = left.split_at(fit.count().max(1));
            let there = self.sort(card, turns, now, pieces).context("making recipes ready")?;
            for (shape, there) in now.iter().zip(there) {
                self.known.insert(key(shape), (Arc::clone(shape), there));
            }
            left = rest;
        }
        self.known.extend(old);
        Ok(all.iter().map(|shape| self.known[&key(shape)].1.clone()).collect())
    }

    /// Bytes that they take, and the room to work in.
    pub fn bytes(&self) -> u64 {
        let mut held: Vec<_> = self.known.values().map(|(_, there)| &there._held).collect();
        held.sort_by_key(|held| Arc::as_ptr(held));
        held.dedup_by_key(|held| Arc::as_ptr(held));
        let shapes = held.iter().flat_map(|held| held.iter()).map(Buffer::bytes).sum::<u64>();
        shapes + self.scratch.as_ref().map_or(0, Scratch::bytes)
    }

    fn sort(
        &mut self,
        card: &Arc<Card>,
        turns: &mut Turns,
        shapes: &[&Arc<Written>],
        pieces: bool,
    ) -> Result<Vec<RecipeThere>> {
        let cells_most = shapes.iter().map(|s| blocks(s)).sum::<u32>();
        let steps: u32 = shapes.iter().map(|s| s.steps.len() as u32).sum();
        let little = steps <= FEW;
        let longest = shapes.iter().map(|s| s.steps.len() as u32).max().unwrap_or(0);
        let lists_most = steps + cells_most * LISTED;
        let notes_most = (64 * longest).max((8 * 64 * cells_most).min(1 << 22));
        let scratch = match self.scratch.take() {
            Some(old) if old.fits(cells_most, lists_most, notes_most) => old,
            _ => Scratch::new(card, cells_most, lists_most, notes_most)?,
        };
        let scratch = &*self.scratch.insert(scratch);

        // the recipes, and behind them all steps and what those read
        let steps_from = shapes.len() as u64 * RECIPE;
        let data_from = steps_from + shapes.iter().map(|s| size_of_val(&s.steps[..]) as u64).sum::<u64>();
        let bytes = data_from + shapes.iter().map(|s| size_of_val(&s.data[..]) as u64).sum::<u64>();
        let held = Buffer::new(card, bytes, Memory::Card)?;
        let (mut steps, mut data) = (held.address() + steps_from, held.address() + data_from);
        let (mut recipes, mut waits, mut lists) = (vec![], vec![], vec![]);
        for shape in shapes {
            let recipe = held.address() + recipes.len() as u64 * RECIPE;
            let (first, many) = (lists.len() as u32, shape.steps.len() as u32);
            lists.extend(0..many);
            recipes.push(RecipeOnCard {
                steps,
                data,
                cells: scratch.cells.address(),
                lists: scratch.lists.address(),
                low: shape.low,
                size: shape.size,
                count: shape.count,
                many,
                block: waits.len() as u32,
                first,
                blocks_left: blocks(shape) - first_blocks(shape),
                lists_left: blocks(shape) * LISTED,
                deep: shape.deep,
                spare: 0,
            });
            steps += size_of_val(&shape.steps[..]) as u64;
            data += size_of_val(&shape.data[..]) as u64;
            let [x, y, z] = shape.count.map(|c| c.div_ceil(4));
            for i in 0..x * y * z {
                let at = [i % x, i / x % y, i / x / y];
                waits.push(Block {
                    recipe,
                    level: 0,
                    first,
                    many,
                    low: std::array::from_fn(|k| shape.low[k] + 4.0 * shape.size * at[k] as f32),
                    size: shape.size,
                    // the first list holds everywhere
                    middle: [0.0; 3],
                    around: 1e30,
                    cost: shape.cost,
                    ..Block::zeroed()
                });
            }
        }
        let begins = Waiting {
            blocks: scratch.waiting.address() + WAITING,
            notes: scratch.notes.address(),
            notes_most,
            lists: lists.len() as u32,
            made: waits.len() as u32,
            ..Default::default()
        };

        let mut all: Vec<u8> = Vec::with_capacity(bytes as usize);
        all.extend_from_slice(bytemuck::cast_slice(&recipes));
        shapes
            .iter()
            .for_each(|s| all.extend_from_slice(bytemuck::cast_slice(&s.steps)));
        shapes
            .iter()
            .for_each(|s| all.extend_from_slice(bytemuck::cast_slice(&s.data)));
        put(card, turns, &all, &held)?;
        put(card, turns, bytemuck::cast_slice(&lists), &scratch.lists)?;
        let mut first = bytemuck::bytes_of(&begins).to_vec();
        first.extend_from_slice(bytemuck::cast_slice(&waits));
        put(card, turns, &first, &scratch.waiting)?;

        let told = [scratch.waiting.address(), u64::from(WORK)];
        let [take, cut, share, settle] = self.programs.get(card, pieces)?;
        let surely = little.then(|| works(shapes, notes_most)).flatten();
        let at_once = surely.unwrap_or(AT_ONCE);
        let (made, listed) = loop {
            for i in 0..at_once {
                let mut work = begun(turns)?;
                if i == 0 || !little {
                    work.part("shapes");
                }
                work.compute(take, &told, [1; 3]);
                let groups = std::mem::offset_of!(Waiting, groups) as u64;
                work.compute_by(cut, &told, &scratch.waiting, groups);
                work.compute(share, &told, [1; 3]);
                work.compute_by(settle, &told, &scratch.waiting, groups);
                if i + 1 == at_once && surely.is_none() {
                    work.copy(&scratch.waiting, 0, &scratch.counts, 0, WAITING);
                }
                if i + 1 == at_once || !little {
                    work.part("end");
                }
                // together they may take as long as one work otherwise does
                if little {
                    work.keep()?;
                } else {
                    work.send()?;
                }
            }
            if surely.is_some() {
                break (cells_most, lists_most);
            }
            turns.finish()?;
            let counts = scratch.counts.read::<Waiting>()[0];
            if counts.taken >= counts.made {
                break (counts.made, counts.lists);
            }
        };

        // What came of it goes where it fits exactly, or where it surely fits when nobody asked how much that is
        let cells = u64::from(made) * CELLS;
        let lists = u64::from(listed) * 4;
        let sorted = Buffer::new(card, cells + lists, Memory::Card)?;
        for recipe in &mut recipes {
            recipe.cells = sorted.address();
            recipe.lists = sorted.address() + cells;
        }
        let from = Buffer::of(card, &recipes)?;
        let mut work = begun(turns)?;
        work.copy(&scratch.cells, 0, &sorted, 0, cells);
        work.copy(&scratch.lists, 0, &sorted, cells, lists);
        work.copy(&from, 0, &held, 0, from.bytes());
        work.keep()?;
        // the room of a whole scene is not kept: what follows is one shape at a time
        if scratch.bytes() > KEPT {
            turns.finish()?;
            self.scratch = None;
        }
        let address = held.address();
        let held = Arc::new([held, sorted]);
        let there = |i: usize| RecipeThere {
            address: address + i as u64 * RECIPE,
            _held: held.clone(),
            used: Arc::default(),
        };
        Ok((0..shapes.len()).map(there).collect())
    }
}

/// The same shape kept once has one key for as long as it is held.
fn key(shape: &Arc<Written>) -> usize {
    Arc::as_ptr(shape) as usize
}

/// So many works are surely enough for these shapes, however their steps lie, if that isn't too many. So the card needn't be waited for to
/// hear whether all is done, which takes longer than a few works that find nothing left to do.
///
/// Cells have three levels, and a work that takes all that waits leaves only cells of a higher one. Any other work stops because the next
/// block was too much for it, by what it costs or by the room for notes: `take` in cells.slang.
fn works(shapes: &[&Arc<Written>], notes_most: u32) -> Option<usize> {
    let notes = |s: &Written| 64 * s.steps.len() as u64; // of a block, at most
    let cost = |s: &Written| notes(s) * u64::from(s.cost);
    let most = |of: &dyn Fn(&Written) -> u64| shapes.iter().map(|s| of(s)).max().unwrap_or(0);
    let all = |of: &dyn Fn(&Written) -> u64| shapes.iter().map(|s| u64::from(blocks(s)) * of(s)).sum::<u64>();
    let stops =
        |of: &dyn Fn(&Written) -> u64, room: u64| Some(all(of) / room.checked_sub(most(of)).filter(|r| *r > 0)?);
    let blocks = shapes.iter().map(|s| u64::from(blocks(s))).sum::<u64>();
    let many = LEVELS + stops(&cost, WORK.into())? + stops(&notes, notes_most.into())? + blocks / BLOCKS_A_WORK;
    (many <= SURELY).then_some(many as usize)
}

/// `LEVELS` and `WORK_BLOCKS` in cells.slang.
const LEVELS: u64 = 3;
const BLOCKS_A_WORK: u64 = 4096;

/// How many blocks its coarsest cells are.
fn first_blocks(shape: &Written) -> u32 {
    shape.count.iter().map(|c| c.div_ceil(4)).product()
}

/// How many blocks of cells a shape may take.
fn blocks(shape: &Arc<Written>) -> u32 {
    first_blocks(shape) + (shape.steps.len() as u32 * BLOCKS_A_STEP).min(BLOCKS - 8)
}

impl Scratch {
    fn new(card: &Arc<Card>, blocks: u32, lists: u32, notes: u32) -> Result<Scratch> {
        // a little more, so that a shape that grows step by step doesn't need new room each time
        let more = |many: u32| u64::from(many).next_power_of_two();
        Ok(Scratch {
            waiting: Buffer::new(card, WAITING + more(blocks) * size_of::<Block>() as u64, Memory::Card)?,
            notes: Buffer::new(card, more(notes) * 4, Memory::Card)?,
            cells: Buffer::new(card, more(blocks) * CELLS, Memory::Card)?,
            lists: Buffer::new(card, more(lists) * 4, Memory::Card)?,
            counts: Buffer::new(card, WAITING, Memory::Read)?,
        })
    }

    fn fits(&self, blocks: u32, lists: u32, notes: u32) -> bool {
        self.cells.bytes() >= u64::from(blocks) * CELLS
            && self.lists.bytes() >= u64::from(lists) * 4
            && self.notes.bytes() >= u64::from(notes) * 4
    }

    fn bytes(&self) -> u64 {
        let all = [&self.waiting, &self.notes, &self.cells, &self.lists, &self.counts];
        all.map(Buffer::bytes).iter().sum()
    }
}

fn begun(turns: &mut Turns) -> Result<orrastra_gpu::Work<'_>> {
    turns.begin(Duration::MAX)?.context("the graphics card did not finish")
}

#[cfg(test)]
pub(crate) mod tests;
