// SPDX-License-Identifier: GPL-3.0-or-later
//! Smoke in a picture: where it stands and what it does with light. shaders/smoke.slang says how a path goes through it.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use bytemuck::Zeroable;
use orrastra_field::V3;
use orrastra_geometry::Smoke as Bricks;
use orrastra_gpu::{Buffer, Card, Turns};

use crate::paths::{AirOnCard, SmokeOnCard};
use crate::placed::{box_of, sent, turned_back};
use crate::subject::Rows;
use crate::tree::{Node, Tree};

/// Any number of these may overlap, each other and everything else: they add up. They stand still while the shutter is open.
#[derive(Clone, Debug)]
pub struct Smoke {
    /// From its cells, counted from the first corner, to the world.
    pub place: Rows,
    pub bricks: Arc<Bricks>,
    /// How much of the light it meets with each meter where the bricks say 1. So a smoke that is made larger gets thicker to look through.
    pub thick: f32,
    /// How much of the light that it meets goes on, 0 to 1 each. 0 is black soot, 1 white steam.
    pub color: V3,
    /// Where that goes: 1 is ahead, 0 to all sides, -1 back to where it came from.
    pub leans: f32,
}

impl Smoke {
    /// Whether it is the same smoke. Its bricks are only compared by where they are kept.
    pub(crate) fn same(&self, other: &Smoke) -> bool {
        Arc::ptr_eq(&self.bricks, &other.bricks)
            && (self.place, self.thick, self.color, self.leans) == (other.place, other.thick, other.color, other.leans)
    }
}

/// The bricks of smokes on the card, each once, by where they are kept. They stay there for the next subject that has them too.
#[derive(Default)]
pub(crate) struct Smokes(HashMap<usize, SmokeThere>);

struct SmokeThere {
    /// Where each brick is, how thick it is at most, and its corners.
    all: [Arc<Buffer>; 3],
    /// No other can lie in its place as long as it is held.
    _of: Arc<Bricks>,
}

impl Smokes {
    /// All smokes of a subject as the card has them, and whether there are any: the programs for passes ask in any case. `held` gets what has
    /// to stay there for it.
    pub fn ready(
        &mut self,
        card: &Arc<Card>,
        turns: &mut Turns,
        wanted: &[Smoke],
        middle: [f64; 3],
        held: &mut Vec<Arc<Buffer>>,
    ) -> Result<(u64, bool)> {
        let place_of = |smoke: &Smoke| Arc::as_ptr(&smoke.bricks).addr();
        // what is still shown elsewhere stays
        let is_used = |old: &SmokeThere| Arc::strong_count(&old.all[0]) > 1;
        self.0
            .retain(|at, old| is_used(old) || wanted.iter().any(|s| place_of(s) == *at));
        let (mut all, mut boxes) = (vec![], vec![]);
        for smoke in wanted {
            let Some((back, _)) = turned_back(&smoke.place) else {
                continue; // flat, or not there at all
            };
            if smoke.bricks.is_empty() || !(smoke.thick > 0.0 && smoke.thick.is_finite()) {
                continue;
            }
            let bricks = &smoke.bricks;
            let there = match self.0.entry(place_of(smoke)) {
                std::collections::hash_map::Entry::Occupied(old) => old.into_mut(),
                std::collections::hash_map::Entry::Vacant(new) => {
                    let mut send = |what: &[u8]| Ok::<_, anyhow::Error>(Arc::new(sent(card, turns, what)?));
                    new.insert(SmokeThere {
                        all: [
                            send(bytemuck::cast_slice(bricks.places()))?,
                            send(bytemuck::cast_slice(bricks.most()))?,
                            send(bytemuck::cast_slice(bricks.corners()))?,
                        ],
                        _of: bricks.clone(),
                    })
                }
            };
            held.extend(there.all.iter().cloned());
            let long = bricks.bricks().map(|n| (n * orrastra_geometry::CELLS) as f32);
            boxes.push(box_of(&smoke.place, middle, [0.0; 3], long).0);
            let share = |x: f32| if x > 0.0 { x.min(1.0) } else { 0.0 };
            let [where_, most, corners] = [0, 1, 2].map(|i| there.all[i].address());
            all.push(SmokeOnCard {
                back,
                at: std::array::from_fn(|k| (smoke.place[k][3] - middle[k]) as f32),
                bricks: bricks.bricks().map(|n| n as u32),
                // all of it into one way is no scattering
                leans: if smoke.leans.is_finite() {
                    smoke.leans.clamp(-0.99, 0.99)
                } else {
                    0.0
                },
                color: smoke.color.map(share),
                thick: smoke.thick,
                where_,
                most,
                corners,
            });
        }
        let any = !all.is_empty();
        let mut nodes = vec![];
        match any {
            true => {
                let tree = Tree::new(&boxes, usize::MAX);
                all = tree.order.iter().map(|&i| all[i as usize]).collect();
                nodes = tree.nodes;
            }
            false => all.push(Zeroable::zeroed()),
        }
        let nodes_many = nodes.len() as u32;
        // one more that counts for nothing, as in placed.rs
        nodes.push(Node {
            low: [f32::MAX; 3],
            past: nodes_many + 1,
            high: [f32::MAX; 3],
            thing: crate::tree::NONE,
        });
        let mut send = |what: &[u8]| -> Result<u64> {
            let to = Arc::new(sent(card, turns, what)?);
            held.push(to.clone());
            Ok(to.address())
        };
        let air = AirOnCard {
            nodes: send(bytemuck::cast_slice(&nodes))?,
            all: send(bytemuck::cast_slice(&all))?,
            nodes_many,
            spare: 0,
        };
        Ok((send(bytemuck::bytes_of(&air))?, any))
    }

    pub fn bytes(&self) -> u64 {
        self.0.values().flat_map(|s| &s.all).map(|b| b.bytes()).sum()
    }
}
