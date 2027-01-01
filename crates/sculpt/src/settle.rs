// SPDX-License-Identifier: GPL-3.0-or-later
//! From the distances a stroke worked on to the tiles that are kept: only what is another shape than the recipe below, and in the
//! form that shows no line of it.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use orrastra_field::{Tile, Tiles};
use orrastra_jobs::Job;

use crate::blocks::{Block, MANY, Now, border, on};
use crate::clay::{Clay, I3, P3, Slot, touching, value, ways, weight};

/// Less than this part of a cell is no change.
const NOTHING: f64 = 1e-5;
/// A value that is steeper or flatter than this is brought back toward a distance.
const STEEP: [f64; 2] = [0.6, 1.4];
/// Where the shape below bends more than this within a cell, as a part of the cell, it has an edge there.
const EDGE: f64 = 0.15;
/// So many cells from the surface nothing more needs to be kept.
const NEAR: f64 = 2.5;

type Made = (Vec<f32>, Vec<u16>);

pub(crate) fn settle(job: &Arc<Job>, now: &Now) -> Result<Clay> {
    let mut slots: Vec<Slot> = now.blocks.keys().copied().collect();
    slots.sort_unstable(); // the coarser ones first
    let slots: Arc<[Slot]> = slots.into();
    let changed = |block: &Block| block.now[..] != block.start[..];

    let (all, of) = (slots.clone(), now.clone());
    let first = job.share(slots.len(), move |i| {
        let block = &of.blocks[&all[i]];
        Ok((evened(&of, all[i], block), edges_of(&of, all[i], block)))
    })?;
    let (first, edges): (Vec<_>, Vec<_>) = first.into_iter().unzip();
    let some = slots.iter().copied().zip(edges).filter(|(_, all)| !all.is_empty());
    let edges: Arc<HashMap<Slot, Vec<I3>>> = Arc::new(some.collect());
    let (all, of) = (slots.clone(), now.clone());
    let made = job.share(slots.len(), move |i| {
        let slot = all[i];
        let block = &of.blocks[&slot];
        if !changed(block) {
            return Ok(None);
        }
        Ok(Some(kept(slot, block, &first[i], &edges)))
    })?;

    let mut clay = now.ground.clay.clone();
    let mut new: Vec<(Slot, Made)> = vec![];
    for (slot, made) in slots.iter().zip(made) {
        match made {
            None => {} // as it was
            Some(None) => clay.put(*slot, None),
            Some(Some(made)) => new.push((*slot, made)),
        }
    }
    let is_new: HashMap<Slot, ()> = new.iter().map(|(slot, _)| (*slot, ())).collect();
    for (slot, (mut values, mut weights)) in new {
        agree(&clay, slot, &is_new, &mut values, &mut weights);
        clay.put(slot, Some(Tile::new(values, Some(weights)).into()));
    }
    Ok(clay)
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
        if v == block.start[i] {
            return v;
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
        (f64::from(v) * by) as f32
    };
    (0..MANY).map(one).collect()
}

/// The corners, counted from the middle of the world, where an edge of the shape below passes, or the line that goes on from one.
fn edges_of(now: &Now, slot: Slot, block: &Block) -> Vec<I3> {
    let around = now.around(slot, &|b| &b.base);
    let most = EDGE * slot.cell();
    let bends = |i: &usize| {
        let v = f64::from(block.base[*i]);
        (0..3).any(|k| {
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
    const FAR: f64 = 7.0; // a tile, so those beside it know all there are
    let none = vec![];
    let [low, high] = [corner(slot, 0), corner(slot, MANY - 1)];
    let near = |p: &&I3| (0..3).all(|k| ((low[k] - p[k]).max(p[k] - high[k]) as f64) <= FAR);
    let all = ways().map(|way| slot.beside(way)).chain([slot]);
    let all: Vec<I3> = all
        .flat_map(|s| edges.get(&s).unwrap_or(&none))
        .filter(near)
        .copied()
        .collect();
    if all.is_empty() {
        return vec![];
    }
    let one = |i: usize| {
        let p = corner(slot, i);
        let far = |e: &I3| (0..3).map(|k| (p[k] - e[k]).pow(2)).sum::<i64>();
        let far = (all.iter().map(far).min().unwrap_or(i64::MAX) as f64).sqrt();
        // evenly, as what shows of the change grows with how quick it is
        ((FAR - far) / (FAR - BESIDE)).clamp(0.0, 1.0)
    };
    (0..MANY).map(one).collect()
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
        let w = weight(by * ((v - b).abs() / (0.5 * cell)).min(1.0));
        let left = 1.0 - f64::from(w) / f64::from(Tile::ALL);
        (value(v - left * b, cell), w)
    };
    Some(all().enumerate().map(one).unzip())
}

/// Takes over what lies on the sides from a coarser tile there, which goes straight between fewer corners, and from one the stroke
/// left alone.
fn agree(clay: &Clay, slot: Slot, new: &HashMap<Slot, ()>, values: &mut [f32], weights: &mut [u16]) {
    let fines: Vec<i32> = clay.kinds().take_while(|f| *f <= slot.fine).collect();
    let alone = fines.iter().all(|f| *f == slot.fine)
        && !ways().any(|way| {
            let other = slot.beside(way);
            !new.contains_key(&other) && clay.get(other).is_some()
        });
    if alone {
        return;
    }
    for i in border() {
        let p = slot.corner(i);
        let all = |fine: i32| touching(p, fine).chain([Slot::of(p, fine)]);
        let other = fines.iter().flat_map(|f| all(*f)).find_map(|other| {
            let old = other.fine < slot.fine || other != slot && !new.contains_key(&other);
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
