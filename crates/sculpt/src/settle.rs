// SPDX-License-Identifier: GPL-3.0-or-later
//! From the distances a stroke worked on to the tiles that are kept: only what is another shape than the recipe below, and in the
//! form that shows no line of it.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use orrastra_field::{Tile, Tiles};
use orrastra_jobs::Job;

use crate::blocks::{Block, MANY, Now, border, on};
use crate::clay::{Clay, P3, Slot, touching, value, ways, weight};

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
        Ok((evened(&of, all[i], block), has_edge(&of, all[i], block)))
    })?;
    let edges: Arc<HashMap<Slot, bool>> = Arc::new(slots.iter().copied().zip(first.iter().map(|f| f.1)).collect());
    let first = Arc::new(first);
    let (all, of) = (slots.clone(), now.clone());
    let made = job.share(slots.len(), move |i| {
        let slot = all[i];
        let block = &of.blocks[&slot];
        if !changed(block) {
            return Ok(None);
        }
        Ok(Some(kept(slot, block, &first[i].0, &edges)))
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

/// Whether an edge of the shape below, or the line that goes on from one, passes through a tile or along its side.
fn has_edge(now: &Now, slot: Slot, block: &Block) -> bool {
    let around = now.around(slot, &|b| &b.base);
    let most = EDGE * slot.cell();
    (0..MANY).any(|i| {
        let v = f64::from(block.base[i]);
        (0..3).any(|k| {
            let [a, b] = around.pair(&block.base, i, k);
            (a + b - 2.0 * v).abs() > most
        })
    })
}

/// The values and weights of a tile, or none where nothing is left to keep.
fn kept(slot: Slot, block: &Block, now: &[f32], edges: &HashMap<Slot, bool>) -> Option<Made> {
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
    let edge = |slot: &Slot| edges.get(slot) == Some(&true);
    let own = edge(&slot);
    let beside = !own && ways().any(|way| edge(&slot.beside(way)));
    let one = |(i, (v, b)): (usize, (f64, f64))| {
        if !differs((v, b)) {
            return (0.0, 0);
        }
        let on_side = || on(i).iter().any(|x| [0, Tiles::SIDE - 1].contains(x));
        let near_edge = own
            || beside
                && on_side()
                && touching(slot.corner(i), slot.fine)
                    .chain([Slot::of(slot.corner(i), slot.fine)])
                    .any(|s| edge(&s));
        // whole distances where the stroke did something, the recipe where it did nothing, and no step between them
        let w = if near_edge {
            weight(((v - b).abs() / (0.5 * cell)).min(1.0))
        } else {
            0
        };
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
