// SPDX-License-Identifier: GPL-3.0-or-later
//! The tiles a stroke works on, with the distances at their corners as they were and as they are now.

use std::cell::OnceCell;
use std::collections::BTreeSet;
use std::sync::{Arc, LazyLock};

use orrastra_field::Tiles;
use rustc_hash::FxHashMap;

use crate::clay::{Ground, I3, P3, PAGE, Page, Slot, near, touching};

const SIDE: usize = Tiles::SIDE;
const CELLS: i64 = Tiles::CELLS as i64;
pub(crate) const MANY: usize = Tiles::CORNERS;
/// So many of them lie on the outside.
const BORDER: usize = MANY - (SIDE - 2).pow(3);
/// From one corner to the next along X, Y and Z.
pub(crate) const STEPS: [usize; 3] = [SIDE * SIDE, SIDE, 1];

pub(crate) fn on(i: usize) -> [usize; 3] {
    [i / STEPS[0], i / SIDE % SIDE, i % SIDE]
}

pub(crate) fn number(on: [usize; 3]) -> usize {
    (0..3).map(|k| on[k] * STEPS[k]).sum()
}

/// The corners on the outside of a tile.
pub(crate) fn border() -> impl Iterator<Item = usize> {
    (0..MANY).filter(|i| on_border(*i))
}

pub(crate) fn on_border(i: usize) -> bool {
    on(i).iter().any(|x| [0, SIDE - 1].contains(x))
}

#[derive(Clone)]
pub(crate) struct Block {
    /// Of the shape below all strokes.
    pub base: Arc<[f32]>,
    /// How much its numbers are off from distances at each corner. Empty where they aren't.
    pub off: Vec<f32>,
    /// How much of each corner was whole distances when the stroke began, from 0 to 1. Empty where none was.
    pub whole: Vec<f32>,
    /// When the stroke began.
    pub start: Arc<[f32]>,
    pub now: Vec<f32>,
    /// Where what is there now is still to be read from where it came. Empty where nothing is.
    pub unread: Vec<bool>,
    /// How much the stroke did here so far, up to its strength.
    pub laid: Vec<f32>,
    /// From here to where that came from which is here now, for a brush that moves things.
    pub moved: Vec<[f32; 3]>,
    /// What such a brush added besides, or how far the nearest ball or cube of *Boolean* is.
    pub added: Vec<f32>,
    /// How far the surface is that Project goes onto.
    pub onto: Option<Arc<[f32]>>,
    /// How much the mask lets a brush do. Empty where all of it.
    pub free: Vec<f32>,
}

impl Block {
    pub fn free(&self, i: usize) -> f64 {
        self.free.get(i).map_or(1.0, |free| f64::from(*free))
    }
}

pub(crate) type Blocks = FxHashMap<Slot, Arc<Block>>;

/// All there is at one moment of a stroke.
#[derive(Clone)]
pub(crate) struct Now {
    pub ground: Arc<Ground>,
    pub blocks: Arc<Blocks>,
    /// The pages they are in.
    pages: Arc<BTreeSet<Page>>,
    /// How fine the blocks are, the finest first.
    fines: Arc<[i32]>,
}

impl Now {
    pub fn new(ground: &Arc<Ground>, blocks: &Arc<Blocks>) -> Now {
        let mut fines: Vec<i32> = blocks.keys().map(|s| s.fine).collect();
        fines.sort_unstable_by(|a, b| b.cmp(a));
        fines.dedup();
        Now {
            ground: ground.clone(),
            blocks: blocks.clone(),
            pages: Arc::new(blocks.keys().map(|slot| slot.page()).collect()),
            fines: fines.into(),
        }
    }

    /// These are other now. There are no new ones among them.
    pub fn put(&mut self, new: impl Iterator<Item = (Slot, Block)>) {
        let blocks = Arc::make_mut(&mut self.blocks);
        for (slot, block) in new {
            blocks.insert(slot, Arc::new(block));
        }
    }

    /// Whether strokes left something in or beside this box of tiles.
    pub fn any(&self, fine: i32, all: [I3; 2]) -> bool {
        let of = near(fine, all);
        let in_page = |(fine, page): &Page| {
            let [low, high] = of(*fine).map(|at| at.map(|x| x.div_euclid(PAGE)));
            (0..3).all(|k| low[k] <= page[k] && page[k] <= high[k])
        };
        self.pages.iter().any(in_page) || self.ground.clay.any(&of)
    }

    /// The value at a corner that several tiles of a kind may share, from the first of them that is being worked on.
    fn shared(&self, fine: i32, corner: I3, of: &impl Fn(&Block) -> &[f32]) -> Option<f32> {
        let from = corner.map(|x| x.div_euclid(CELLS));
        let edge: [bool; 3] = std::array::from_fn(|k| corner[k].rem_euclid(CELLS) == 0);
        (0..8_usize)
            .filter(|i| (0..3).all(|k| edge[k] || i >> k & 1 == 0))
            .find_map(|i| {
                let at: I3 = std::array::from_fn(|k| from[k] - (i >> k & 1) as i64);
                let block = self.blocks.get(&Slot { fine, at })?;
                let on = std::array::from_fn(|k| (corner[k] - at[k] * CELLS) as usize);
                Some(of(block)[number(on)])
            })
    }

    /// The numbers of a block and the first beside it on each of its six sides: `[side of X, Y or Z][low or high][64]`. What lies
    /// beside nothing goes on as inside.
    pub fn around(&self, slot: Slot, of: &impl Fn(&Block) -> &[f32]) -> Around {
        let own = of(&self.blocks[&slot]);
        let mut beside = [[[0f32; SIDE * SIDE]; 2]; 3];
        let others = OnceCell::new();
        for (k, sides) in beside.iter_mut().enumerate() {
            let (a, b) = ((k + 1) % 3, (k + 2) % 3);
            for (high, side) in sides.iter_mut().enumerate() {
                let mut way = [0; 3];
                way[k] = 2 * high as i64 - 1;
                if let Some(next) = self.blocks.get(&slot.beside(way)) {
                    // the second row of the one beside: the first is ours too
                    let (next, row) = (of(next), if high == 0 { SIDE - 2 } else { 1 });
                    for (j, value) in side.iter_mut().enumerate() {
                        *value = next[row * STEPS[k] + j / SIDE * STEPS[a] + j % SIDE * STEPS[b]];
                    }
                    continue;
                }
                for (j, value) in side.iter_mut().enumerate() {
                    let mut at = [0; 3];
                    (at[a], at[b]) = (j / SIDE, j % SIDE);
                    at[k] = high * (SIDE - 1);
                    let (edge, inner) = (number(at), number(at) + STEPS[k] - 2 * high * STEPS[k]);
                    let mut corner: I3 = std::array::from_fn(|i| slot.at[i] * CELLS + at[i] as i64);
                    corner[k] += 2 * high as i64 - 1;
                    let there = self.shared(slot.fine, corner, of).or_else(|| {
                        let p = corner.map(|x| x as f64 * slot.cell());
                        let others = others.get_or_init(|| self.others(slot));
                        others.iter().find_map(|o| self.read(*o, p, of))
                    });
                    *value = there.unwrap_or(2.0 * own[edge] - own[inner]);
                }
            }
        }
        Around { beside }
    }

    /// Tiles of other sizes that are being worked on and touch this one.
    fn others(&self, slot: Slot) -> Vec<Slot> {
        let (low, size, cell) = (slot.low(), slot.size(), slot.cell());
        let mut all = vec![];
        for fine in self.fines.iter().copied().filter(|f| *f != slot.fine) {
            let first = Slot::of(low.map(|x| x - cell), fine).at;
            let last = Slot::of(low.map(|x| x + size + cell), fine).at;
            for x in first[0]..=last[0] {
                for y in first[1]..=last[1] {
                    for z in first[2]..=last[2] {
                        let other = Slot { fine, at: [x, y, z] };
                        if self.blocks.contains_key(&other) {
                            all.push(other);
                        }
                    }
                }
            }
        }
        all
    }

    /// Between the corners of a block, if the place is in it.
    fn read(&self, slot: Slot, p: P3, of: &impl Fn(&Block) -> &[f32]) -> Option<f32> {
        let (low, cell) = (slot.low(), slot.cell());
        let on: P3 = std::array::from_fn(|k| (p[k] - low[k]) / cell);
        if on.iter().any(|x| !(0.0..=CELLS as f64).contains(x)) {
            return None;
        }
        let all = of(self.blocks.get(&slot)?);
        Some(between(on, |i| f64::from(all[i])) as f32)
    }

    /// What the blocks have at a place, if it is in one.
    pub fn worked(&self, p: P3, of: &impl Fn(&Block) -> &[f32]) -> Option<f64> {
        self.find(p, |slot| self.read(slot, p, of).map(f64::from))
    }

    /// The first answer of a block that a place is in, the finest first, or that it touches.
    pub fn find<T>(&self, p: P3, one: impl Fn(Slot) -> Option<T>) -> Option<T> {
        let fines = || self.fines.iter().copied();
        let inside = fines().find_map(|fine| one(Slot::of(p, fine)));
        inside.or_else(|| fines().find_map(|fine| touching(p, fine).find_map(&one)))
    }

    /// What is there now at a place that has a tile. None where only the shape below is.
    pub fn over(&self, p: P3, base: &mut impl FnMut(P3) -> f64) -> Option<f64> {
        self.worked(p, &|b| &b.now).or_else(|| {
            let [value, weight] = self.ground.clay.over(p)?;
            Some(if weight >= 1.0 {
                value
            } else {
                (1.0 - weight) * base(p) + value
            })
        })
    }
}

/// Straight between the eight corners of the cell that a place is in, counted in cells.
pub(crate) fn between(p: P3, of: impl Fn(usize) -> f64) -> f64 {
    let first = p.map(|x| (x as usize).min(SIDE - 2));
    let part: P3 = std::array::from_fn(|k| p[k] - first[k] as f64);
    let from = number(first);
    (0..8).fold(0.0, |all, i| {
        let near = |k: usize| i >> k & 1 == 1;
        let by: f64 = (0..3).map(|k| if near(k) { part[k] } else { 1.0 - part[k] }).product();
        let at: usize = (0..3).filter(|k| near(*k)).map(|k| STEPS[k]).sum();
        if by == 0.0 { all } else { all + by * of(from + at) }
    })
}

/// How much each corner on the outside of a tile counts at each of its corners: by the square of how far they are, squared.
fn shares() -> &'static [[f32; BORDER]] {
    static ALL: LazyLock<Vec<[f32; BORDER]>> = LazyLock::new(|| {
        let outside: Vec<[usize; 3]> = border().map(on).collect();
        let one = |i: usize| {
            let far = |j: usize| (0..3).map(|k| on(i)[k].abs_diff(outside[j][k]).pow(2)).sum::<usize>() as f32;
            std::array::from_fn(|j| 1.0 / far(j).max(1e-6).powi(2))
        };
        (0..MANY).map(one).collect()
    });
    &ALL
}

/// What is known at some corners on the outside of a tile, in the order of [`border`], goes on into all of it: the nearest counts the
/// most. Nothing where nothing is known.
pub(crate) fn inward<const N: usize>(known: &[Option<[f32; N]>]) -> Option<Vec<[f32; N]>> {
    let column =
        |of: &dyn Fn(&[f32; N]) -> f32| -> [f32; BORDER] { std::array::from_fn(|j| known[j].as_ref().map_or(0.0, of)) };
    let there = column(&|_| 1.0);
    let columns: [[f32; BORDER]; N] = std::array::from_fn(|n| column(&|all| all[n]));
    if columns.iter().flatten().all(|x| *x == 0.0) {
        return None;
    }
    // side by side, or it takes as long as all else
    let sum = |shares: &[f32; BORDER], of: &[f32; BORDER]| -> f32 {
        let mut all = [0f32; 8];
        for (shares, of) in shares.as_chunks::<8>().0.iter().zip(of.as_chunks::<8>().0) {
            (0..8).for_each(|k| all[k] += shares[k] * of[k]);
        }
        all.iter().sum()
    };
    // most often several are the same, or nothing
    let first: [usize; N] = std::array::from_fn(|n| (0..n).find(|m| columns[*m] == columns[n]).unwrap_or(n));
    let one = |shares: &[f32; BORDER]| {
        let whole = sum(shares, &there);
        let mut all = [0.0; N];
        for n in 0..N {
            all[n] = if first[n] == n {
                sum(shares, &columns[n]) / whole
            } else {
                all[first[n]]
            };
        }
        all
    };
    Some(shares().iter().map(one).collect())
}

pub(crate) struct Around {
    beside: [[[f32; SIDE * SIDE]; 2]; 3],
}

impl Around {
    /// The two numbers beside a corner along an axis.
    pub fn pair(&self, own: &[f32], i: usize, k: usize) -> [f64; 2] {
        let at = on(i);
        let side = |high: usize| f64::from(self.beside[k][high][at[(k + 1) % 3] * SIDE + at[(k + 2) % 3]]);
        [
            if at[k] == 0 {
                side(0)
            } else {
                f64::from(own[i - STEPS[k]])
            },
            if at[k] == SIDE - 1 {
                side(1)
            } else {
                f64::from(own[i + STEPS[k]])
            },
        ]
    }

    /// How steep it is at a corner, for a cell of this size.
    pub fn slope(&self, own: &[f32], i: usize, cell: f64) -> P3 {
        std::array::from_fn(|k| {
            let [before, after] = self.pair(own, i, k);
            (after - before) / (2.0 * cell)
        })
    }

    /// The middle of the six beside a corner.
    pub fn middle(&self, own: &[f32], i: usize) -> f64 {
        (0..3).flat_map(|k| self.pair(own, i, k)).sum::<f64>() / 6.0
    }
}
