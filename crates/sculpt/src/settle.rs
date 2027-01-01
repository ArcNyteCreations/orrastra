// SPDX-License-Identifier: GPL-3.0-or-later
//! From the distances a stroke worked on to the tiles that are kept: only what is another shape than the recipe below, and in the
//! form that shows no line of it.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::Result;
use orrastra_field::{Tile, Tiles, long};
use orrastra_jobs::Job;

use crate::blocks::{Block, Blocks, MANY, Now, border, on};
use crate::clay::{Clay, Ground, I3, P3, Slot, touching, value, ways, weight};

/// Less than this part of a cell is no change.
const NOTHING: f64 = 1e-5;
/// A value that is steeper or flatter than this is brought back toward a distance.
const STEEP: [f64; 2] = [0.6, 1.4];
/// Where the shape below bends more than this within a cell, as a part of the cell, it has an edge there.
const EDGE: f64 = 0.15;
/// The same for how much it is off from a distance.
const OFF: f64 = 0.02;
/// Of a cell: where a stroke changed so much, all that is there is its own.
const CHANGED: f64 = 0.5;
/// The same where the shape below has no distances of its own, which would show through.
const CHANGED_OFF: f64 = 0.1;
/// So many cells from the surface nothing more needs to be kept.
const NEAR: f64 = 2.5;

type Made = (Vec<f32>, Vec<u16>);

/// What came of it the last time. Most of a stroke stays as it was with the next dabs, and is not worked out again.
pub(crate) struct Settled {
    ground: Arc<Ground>,
    blocks: Arc<Blocks>,
    /// The tiles that are the stroke's own.
    own: Arc<HashSet<Slot>>,
    pub clay: Clay,
    /// The same before its finer tiles went over to coarser ones beside them.
    apart: Clay,
    /// Since then these were cut into finer ones.
    parted: Vec<Slot>,
}

/// What a tile becomes depends on the blocks as far as this many of its own size away: the edges around it, and what lies beside those.
const REACH: i64 = 2;

impl Settled {
    /// Tiles that no dab had reached are cut up, and nothing else is new in the ground.
    pub fn split(&mut self, from: &Arc<Ground>, to: &Arc<Ground>, all: impl Iterator<Item = Slot>) {
        if Arc::ptr_eq(&self.ground, from) {
            self.ground = to.clone();
            for slot in all {
                self.clay.split(slot);
                self.apart.split(slot);
                self.parted.push(slot);
            }
        }
    }

    /// Those that may become another tile than the last time, the coarser ones first.
    fn anew(&self, now: &Now, slots: &[Slot]) -> Vec<Slot> {
        let same = |slot: &Slot| self.blocks.get(slot).is_some_and(|b| Arc::ptr_eq(b, &now.blocks[slot]));
        let mut other: HashSet<Slot> = slots.iter().copied().filter(|slot| !same(slot)).collect();
        other.extend(self.parted.iter().flat_map(|slot| slot.parts()));
        let mut all: Vec<Slot> = vec![];
        let mut coarser: HashMap<i32, HashSet<I3>> = HashMap::new();
        for slot in &self.parted {
            coarser.entry(slot.fine).or_default().insert(slot.at);
        }
        for level in slots.chunk_by(|a, b| a.fine == b.fine) {
            let fine = level[0].fine;
            // what is as fine or finer, by the places it is in, and all around those
            let places: HashSet<I3> = other
                .iter()
                .filter(|s| s.fine >= fine)
                .map(|s| s.around(fine).at)
                .collect();
            let wide = 2 * REACH + 1;
            let near = |at: &I3| {
                let at = *at;
                (0..wide.pow(3)).map(move |i| {
                    [
                        at[0] + i % wide - REACH,
                        at[1] + i / wide % wide - REACH,
                        at[2] + i / wide.pow(2) - REACH,
                    ]
                })
            };
            let places: HashSet<I3> = places.iter().flat_map(near).collect();
            // and the sides of a tile go by the coarser ones beside it
            let beside = |slot: &Slot| {
                let coarser = coarser.iter().filter(|(large, _)| **large <= slot.fine);
                { coarser }.any(|(large, all)| {
                    let by = slot.fine - large;
                    let [low, high] = [-REACH, REACH].map(|far| slot.at.map(|x| (x + far) >> by));
                    (low[0]..=high[0])
                        .any(|x| (low[1]..=high[1]).any(|y| (low[2]..=high[2]).any(|z| all.contains(&[x, y, z]))))
                })
            };
            let here: Vec<Slot> = level
                .iter()
                .copied()
                .filter(|s| places.contains(&s.at) || beside(s))
                .collect();
            coarser.entry(fine).or_default().extend(here.iter().map(|s| s.at));
            all.extend(here);
        }
        all
    }
}

pub(crate) fn settle(job: &Arc<Job>, now: &Now, last: Option<&Settled>) -> Result<Settled> {
    let mut slots: Vec<Slot> = now.blocks.keys().copied().collect();
    slots.sort_unstable(); // the coarser ones first
    // tiles were cut up, or a brush that pulls began again with other blocks
    let goes_on = |last: &&Settled| {
        Arc::ptr_eq(&last.ground, &now.ground) && last.blocks.keys().all(|slot| now.blocks.contains_key(slot))
    };
    let last = last.filter(goes_on);
    if let Some(last) = last {
        slots = last.anew(now, &slots);
    }
    let slots: Arc<[Slot]> = slots.into();

    let (all, of) = (slots.clone(), now.clone());
    let first = job.share(slots.len(), move |i| Ok(evened(&of, all[i], &of.blocks[&all[i]])))?;
    let with_edges: HashSet<Slot> = slots
        .iter()
        .flat_map(|slot| ways().map(|way| slot.beside(way)).chain([*slot]))
        .filter(|slot| now.blocks.contains_key(slot))
        .collect();
    let with_edges: Arc<[Slot]> = with_edges.into_iter().collect();
    let (all, of) = (with_edges.clone(), now.clone());
    let edges = job.share(with_edges.len(), move |i| {
        Ok(edges_of(&of, all[i], &of.blocks[&all[i]]))
    })?;
    let some = with_edges.iter().copied().zip(edges).filter(|(_, all)| !all.is_empty());
    let edges: Arc<HashMap<Slot, Vec<I3>>> = Arc::new(some.collect());
    let (all, of) = (slots.clone(), now.clone());
    let made = job.share(slots.len(), move |i| {
        let slot = all[i];
        let block = &of.blocks[&slot];
        if block.now[..] == block.start[..] {
            return Ok(None);
        }
        Ok(Some(kept(slot, block, &first[i], &edges)))
    })?;

    let before = &now.ground.clay;
    let (mut clay, mut own) = last.map_or_else(
        || (before.clone(), HashSet::new()),
        |l| (l.apart.clone(), HashSet::clone(&l.own)),
    );
    let mut new: Vec<(Slot, Made)> = vec![];
    for (slot, made) in slots.iter().zip(made) {
        own.remove(slot);
        match made {
            None => clay.put(*slot, before.get(*slot).cloned()), // as it was
            Some(None) => clay.put(*slot, None),
            Some(Some(made)) => {
                own.insert(*slot);
                new.push((*slot, made));
            }
        }
    }
    // those of a size go by coarser ones, and by none of their own size that is new
    let own = Arc::new(own);
    let new = Arc::new(new);
    let mut from = 0;
    for level in new.chunk_by(|a, b| a.0.fine == b.0.fine) {
        let (all, own, there) = (new.clone(), own.clone(), clay.clone());
        let tiles = job.share(level.len(), move |i| {
            let (slot, (values, weights)) = &all[from + i];
            let (mut values, mut weights) = (values.clone(), weights.clone());
            agree(&there, *slot, &own, &mut values, &mut weights);
            Ok(Arc::new(Tile::new(values, Some(weights))))
        })?;
        for ((slot, _), tile) in level.iter().zip(tiles) {
            clay.put(*slot, Some(tile));
        }
        from += level.len();
    }
    // a coarse corner can lie in a finer tile, so all are there by now
    let apart = clay;
    let mut clay = last.map_or_else(|| before.clone(), |l| l.clay.clone());
    for slot in slots.iter() {
        clay.put(*slot, apart.get(*slot).cloned());
    }
    let mut from = 0;
    for level in new.chunk_by(|a, b| a.0.fine == b.0.fine) {
        let (all, clays) = (new.clone(), [clay.clone(), apart.clone()]);
        let joined = job.share(level.len(), move |i| Ok(joined(&clays, all[from + i].0)))?;
        for ((slot, _), tile) in level.iter().zip(joined) {
            if let Some(tile) = tile {
                clay.put(*slot, Some(Arc::new(tile)));
            }
        }
        from += level.len();
    }
    Ok(Settled {
        ground: now.ground.clone(),
        blocks: now.blocks.clone(),
        own,
        clay,
        apart,
        parted: vec![],
    })
}

/// How much of a corner is what strokes did, from 0 to 1.
fn changed(block: &Block, i: usize, cell: f64) -> f64 {
    let [now, start, base] = [block.now[i], block.start[i], block.base[i]].map(f64::from);
    let off = f64::from(*block.off.get(i).unwrap_or(&0.0));
    let whole = if block.off.is_empty() { CHANGED } else { CHANGED_OFF };
    let did = (now - start).abs().max((start - off - base).abs()) / (whole * cell);
    did.max(f64::from(*block.whole.get(i).unwrap_or(&0.0))).min(1.0)
}

/// What a stroke changed, brought back toward true distances where it became too steep or too flat. The surface stays where it
/// is: there the value is 0, and it is only made larger or smaller.
fn evened(now: &Now, slot: Slot, block: &Block) -> Vec<f32> {
    if block.now[..] == block.start[..] {
        return vec![];
    }
    let around = now.around(slot, &|b| &b.now);
    let one = |i: usize| {
        let v = block.now[i];
        // where the stroke did little, the numbers of the shape below come back, and no step is between
        let off = f64::from(*block.off.get(i).unwrap_or(&0.0)) * (1.0 - changed(block, i, slot.cell()));
        if v == block.start[i] {
            return (f64::from(v) - off) as f32;
        }
        let steep = around
            .slope(&block.now, i, slot.cell())
            .map(|x| x * x)
            .iter()
            .sum::<f64>()
            .sqrt();
        let by = if steep > STEEP[1] {
            STEEP[1] / steep
        } else {
            STEEP[0] / steep.clamp(0.5 * STEEP[0], STEEP[0])
        };
        (f64::from(v) * by - off) as f32
    };
    (0..MANY).map(one).collect()
}

/// The corners, counted from the middle of the world, where an edge of the shape below passes, or the line that goes on from one.
fn edges_of(now: &Now, slot: Slot, block: &Block) -> Vec<I3> {
    let around = now.around(slot, &|b| &b.base);
    let most = EDGE * slot.cell();
    let bends = |i: &usize| {
        let v = f64::from(block.base[*i]);
        // and what isn't a distance can do anything between two corners
        block
            .off
            .get(*i)
            .is_some_and(|off| f64::from(off.abs()) > OFF * slot.cell())
            || (0..3).any(|k| {
                let [a, b] = around.pair(&block.base, *i, k);
                (a + b - 2.0 * v).abs() > most
            })
    };
    (0..MANY).filter(bends).map(|i| corner(slot, i)).collect()
}

/// A corner of a tile, counted in cells from the middle of the world.
fn corner(slot: Slot, i: usize) -> I3 {
    let on = on(i);
    std::array::from_fn(|k| slot.at[k] * Tiles::CELLS as i64 + on[k] as i64)
}

/// How much whole distances are kept at each corner because of an edge nearby: all of them beside it, none farther away, and in
/// between less and less, or a line would show where that changes. Empty where no edge is near.
fn by_edges(slot: Slot, edges: &HashMap<Slot, Vec<I3>>) -> Vec<f64> {
    const BESIDE: f64 = 1.5; // cells
    const FAR: i64 = 7; // a tile, so those beside it know all there are
    const SIDE: usize = Tiles::SIDE;
    /// The corners looked at along an axis.
    const WIDE: usize = SIDE + 2 * FAR as usize;
    const NONE: i64 = 1 << 20;
    let low = corner(slot, 0);
    let mut near = vec![NONE; WIDE * WIDE * WIDE];
    let mut any = false;
    let all = ways().map(|way| slot.beside(way)).chain([slot]);
    for p in all.filter_map(|s| edges.get(&s)).flatten() {
        let at: I3 = std::array::from_fn(|k| p[k] - low[k] + FAR);
        if at.iter().all(|x| (0..WIDE as i64).contains(x)) {
            let [x, y, z] = at.map(|x| x as usize);
            near[(x * WIDE + y) * WIDE + z] = 0;
            any = true;
        }
    }
    if !any {
        return vec![];
    }
    // the square of how far the nearest one is, by one axis after the other: each time the first axis goes and comes back as the last
    for _ in 0..3 {
        let rest = near.len() / WIDE;
        let one = |i: usize| {
            let (i, x) = (i / SIDE, (i % SIDE) as i64 + FAR);
            let far = |j: usize| near[j * rest + i] + (x - j as i64).pow(2);
            (0..WIDE).map(far).min().unwrap_or(NONE)
        };
        near = (0..rest * SIDE).map(one).collect();
    }
    let far = FAR as f64;
    // evenly, as what shows of the change grows with how quick it is
    let one = |near: i64| ((far - (near as f64).sqrt()) / (far - BESIDE)).clamp(0.0, 1.0);
    near.into_iter().map(one).collect()
}

/// The values and weights of a tile, or none where nothing is left to keep.
fn kept(slot: Slot, block: &Block, now: &[f32], edges: &HashMap<Slot, Vec<I3>>) -> Option<Made> {
    let cell = slot.cell();
    let all = || {
        now.iter()
            .zip(&*block.base)
            .map(|(v, b)| (f64::from(*v), f64::from(*b)))
    };
    let differs = |(v, b): (f64, f64)| (v - b).abs() > NOTHING * cell;
    let least = |one: fn((f64, f64)) -> f64| all().map(|both| one(both).abs()).fold(f64::INFINITY, f64::min);
    let near = least(|(v, _)| v).min(least(|(_, b)| b)) < NEAR * cell;
    if !all().any(differs) || !near && all().all(|(v, b)| (v < 0.0) == (b < 0.0)) {
        return None;
    }
    let by_edges = by_edges(slot, edges);
    let one = |(i, (v, b)): (usize, (f64, f64))| {
        if !differs((v, b)) {
            return (0.0, 0);
        }
        // whole distances where the stroke did something, the recipe where it did nothing, and no step between them
        let by = by_edges.get(i).copied().unwrap_or(0.0);
        let w = weight(by * changed(block, i, cell));
        let left = 1.0 - f64::from(w) / f64::from(Tile::ALL);
        (value(v - left * b, cell), w)
    };
    Some(all().enumerate().map(one).unzip())
}

/// Takes over what lies on the sides from a coarser tile there, which goes straight between fewer corners, and from one the stroke
/// left alone.
fn agree(clay: &Clay, slot: Slot, new: &HashSet<Slot>, values: &mut [f32], weights: &mut [u16]) {
    let fines: Vec<i32> = clay.kinds().take_while(|f| *f <= slot.fine).collect();
    let alone = fines.iter().all(|f| *f == slot.fine)
        && !ways().any(|way| {
            let other = slot.beside(way);
            !new.contains(&other) && clay.get(other).is_some()
        });
    if alone {
        return;
    }
    for i in border() {
        let p = slot.corner(i);
        let all = |fine: i32| touching(p, fine).chain([Slot::of(p, fine)]);
        let other = fines.iter().flat_map(|f| all(*f)).find_map(|other| {
            let old = other.fine < slot.fine || other != slot && !new.contains(&other);
            let tile = clay.get(other).filter(|_| old)?;
            let low = other.low();
            let on: P3 = std::array::from_fn(|k| ((p[k] - low[k]) / other.cell()).clamp(0.0, 7.0));
            Some(tile.at(on))
        });
        if let Some([v, w]) = other {
            (values[i], weights[i]) = (value(v, slot.cell()), weight(w));
        }
    }
}

/// A tile beside coarser ones, which goes over to what they can hold: an edge is softer there, and would end in a step. None beside
/// none. The coarser ones have gone over already, the others not.
fn joined([clay, apart]: &[Clay; 2], slot: Slot) -> Option<Tile> {
    let coarser = clay.kinds().take_while(|f| *f < slot.fine);
    let coarser: Vec<i32> = coarser.collect();
    let beside = ways().filter_map(|way| {
        let there = { &coarser }
            .iter()
            .rev()
            .find(|f| clay.get(slot.beside(way).around(**f)).is_some())?;
        Some((way, *there))
    });
    let beside: Vec<(I3, i32)> = beside.collect();
    if beside.is_empty() {
        return None;
    }
    let tile = clay.get(slot)?;
    let wide = Tiles::CELLS as f64;
    let one = |i: usize| {
        let (at, p) = (on(i), slot.corner(i));
        let own = tile.at(at.map(|x| x as f64));
        // how far it is from each of them, in cells
        let far = |way: &I3| {
            let far = |k: usize| match way[k] {
                -1 => at[k] as f64,
                1 => wide - at[k] as f64,
                _ => 0.0,
            };
            long([far(0), far(1), far(2)])
        };
        let near = beside.iter().map(|(way, fine)| (far(way), *fine));
        let (far, fine) = near
            .min_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal))
            .unwrap_or((wide, 0));
        if far >= wide {
            return own;
        }
        let cell = crate::clay::cell(fine);
        let low = p.map(|x| (x / cell).floor());
        let mut sum = own.map(|x| x * far / wide);
        for j in 0..8 {
            let on: [f64; 3] = std::array::from_fn(|k| (j >> k & 1) as f64);
            let by: f64 = (0..3).map(|k| 1.0 - (p[k] / cell - low[k] - on[k]).abs()).product();
            if by > 0.0 {
                let there = std::array::from_fn(|k| (low[k] + on[k]) * cell);
                let there = clay.coarser(there, slot.fine).or_else(|| apart.over(there));
                let there = there.unwrap_or([0.0; 2]);
                (0..2).for_each(|k| sum[k] += (1.0 - far / wide) * by * there[k]);
            }
        }
        sum
    };
    let all = (0..MANY).map(one).map(|[v, w]| (value(v, slot.cell()), weight(w)));
    let (values, weights) = all.unzip();
    Some(Tile::new(values, Some(weights)))
}
