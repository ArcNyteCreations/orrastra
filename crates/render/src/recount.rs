// SPDX-License-Identifier: GPL-3.0-or-later
//! Counts the things of a page from elsewhere on the card itself, once the eye went on. To send a million of them anew takes half a second,
//! which everybody sees as a jerk. The other half is shaders/recount.slang.

use std::sync::Arc;

use anyhow::Result;
use bytemuck::{Pod, Zeroable};
use orrastra_field::V3;
use orrastra_gpu::{Buffer, Card, Compute, Memory, Placed, Work};

use crate::tree::Node;

/// See there.
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
pub(crate) struct Origin {
    pub at: V3,
    pub is_box: u32,
    pub rest: V3,
    pub spare: u32,
}

impl Origin {
    pub fn new(at: [f64; 3], is_box: bool) -> Origin {
        let near = at.map(|x| x as f32);
        Origin {
            at: near,
            is_box: is_box.into(),
            rest: std::array::from_fn(|k| (at[k] - f64::from(near[k])) as f32),
            spare: 0,
        }
    }

    /// Where it is, counted from `middle`: the same numbers as the card gets.
    pub fn off(&self, middle: [f64; 3]) -> V3 {
        std::array::from_fn(|k| {
            let (at, middle) = (self.at[k], middle[k] as f32);
            let sum = at - middle;
            let back = sum - at;
            let lost = (at - (sum - back)) - (middle + back);
            sum + (lost + self.rest[k])
        })
    }
}

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Told {
    things: u64,
    stands: u64,
    was: u64,
    becomes: u64,
    nodes: u64,
    middle: V3,
    things_many: u32,
    went: V3,
    nodes_many: u32,
}

/// Things of a page, and its nodes, by their addresses.
pub(crate) struct Counted<'a> {
    pub things: u64,
    /// How many, with one [`Origin`] each at `stands`.
    pub many: u32,
    pub stands: u64,
    /// As the ray hardware gets them, but that each is counted from where its thing stands.
    pub was: &'a Buffer,
    pub nodes: u64,
    pub nodes_many: u32,
}

/// The programs for it.
pub(crate) struct Recount {
    things: Compute,
    nodes: Compute,
}

impl Recount {
    pub fn new(card: &Arc<Card>) -> Result<Recount> {
        let make = |name| Compute::new(card, orrastra_gpu::code!("recount"), name);
        Ok(Recount {
            things: make("things")?,
            nodes: make("nodes")?,
        })
    }

    /// Gives what the ray hardware's tree is to be made of now. `from`: where the nodes are counted from.
    pub fn count(
        &self,
        card: &Arc<Card>,
        work: &mut Work,
        of: &Counted,
        from: [f64; 3],
        middle: [f64; 3],
    ) -> Result<Buffer> {
        let becomes = Buffer::new(card, u64::from(of.many) * size_of::<Placed>() as u64, Memory::Card)?;
        let told = Told {
            things: of.things,
            stands: of.stands,
            was: of.was.address(),
            becomes: becomes.address(),
            nodes: of.nodes,
            middle: middle.map(|x| x as f32),
            things_many: of.many,
            went: std::array::from_fn(|k| (middle[k] - from[k]) as f32),
            nodes_many: of.nodes_many,
        };
        // 1,024 groups of 64 in a row, as the card may not do so many in one
        let groups = |many: u32| {
            let groups = many.div_ceil(64);
            [groups.min(1024), groups.div_ceil(1024), 1]
        };
        work.compute(&self.things, &told, groups(of.many));
        work.compute(&self.nodes, &told, groups(of.nodes_many));
        Ok(becomes)
    }
}

/// A box that was counted from elsewhere, a hair larger.
pub(crate) fn box_from([low, high]: [V3; 2], went: V3) -> [V3; 2] {
    let end = |at: V3, side: f32| -> V3 {
        std::array::from_fn(|k| {
            let x = at[k] - went[k];
            x + side * 1.2e-7 * x.abs()
        })
    };
    [end(low, -1.0), end(high, 1.0)]
}

pub(crate) fn nodes_from(nodes: &mut [Node], went: V3) {
    for node in nodes {
        [node.low, node.high] = box_from([node.low, node.high], went);
    }
}
