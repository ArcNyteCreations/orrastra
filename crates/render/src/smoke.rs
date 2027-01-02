// SPDX-License-Identifier: GPL-3.0-or-later
//! Smoke in a picture: where it stands and what it does with light. shaders/smoke.slang says how a path goes through it.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use orrastra_field::V3;
use orrastra_geometry::{CELLS, IN_BRICK, Smoke as Bricks};
use orrastra_gpu::{Buffer, Card, Turns};

use crate::fog::Fog;
use crate::lights::{Lit, fire};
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
    /// How many times as bright as the bricks say it glows.
    pub bright: f32,
}

impl Smoke {
    fn is_thick(&self) -> bool {
        !self.bricks.is_empty() && self.thick > 0.0 && self.thick.is_finite()
    }

    pub(crate) fn glows(&self) -> bool {
        !self.bricks.fires().is_empty() && self.bright > 0.0 && self.bright.is_finite()
    }

    /// Whether it is the same smoke. Its bricks are only compared by where they are kept.
    pub(crate) fn same(&self, other: &Smoke) -> bool {
        Arc::ptr_eq(&self.bricks, &other.bricks)
            && (self.place, self.thick, self.color, self.leans, self.bright)
                == (other.place, other.thick, other.color, other.leans, other.bright)
    }
}

/// The bricks of smokes on the card, each once, by where they are kept. They stay there for the next subject that has them too.
#[derive(Default)]
pub(crate) struct Smokes(HashMap<usize, SmokeThere>);

struct SmokeThere {
    /// Where each brick is, how thick it is at most, its corners, and how they glow.
    all: [Arc<Buffer>; 4],
    /// No other can lie in its place as long as it is held.
    _of: Arc<Bricks>,
}

impl Smokes {
    /// All smoke and fog of a subject as the card has it, or 0 without any, and the bricks that glow as lamps. `held` gets what has to stay there for it.
    pub fn ready(
        &mut self,
        card: &Arc<Card>,
        turns: &mut Turns,
        (wanted, fogs): (&[Smoke], &[Fog]),
        middle: [f64; 3],
        held: &mut Vec<Arc<Buffer>>,
    ) -> Result<(u64, Vec<Lit>)> {
        let place_of = |smoke: &Smoke| Arc::as_ptr(&smoke.bricks).addr();
        // what is still shown elsewhere stays
        let is_used = |old: &SmokeThere| Arc::strong_count(&old.all[0]) > 1;
        self.0
            .retain(|at, old| is_used(old) || wanted.iter().any(|s| place_of(s) == *at));
        let (mut all, mut boxes, mut fires) = (vec![], vec![], vec![]);
        for smoke in wanted {
            let Some((back, _)) = turned_back(&smoke.place) else {
                continue; // flat, or not there at all
            };
            let (is_thick, glows) = (smoke.is_thick(), smoke.glows());
            if !is_thick && !glows {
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
                            send(bytemuck::cast_slice(bricks.glow()))?,
                        ],
                        _of: bricks.clone(),
                    })
                }
            };
            held.extend(there.all.iter().cloned());
            if glows {
                fires.extend(fires_of(smoke, middle, there.all[3].address()));
            }
            if !is_thick {
                continue;
            }
            let long = bricks.bricks().map(|n| (n * CELLS) as f32);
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
        let fogs: Vec<_> = fogs.iter().filter_map(|fog| fog.on_card(middle)).collect();
        if all.is_empty() && fires.is_empty() && fogs.is_empty() {
            return Ok((0, fires));
        }
        let middle = |[a, b]: &[V3; 2]| std::array::from_fn(|k| a[k] + b[k]);
        let middles: Vec<V3> = boxes.iter().map(middle).collect();
        let tree = Tree::new(&boxes, &middles, usize::MAX);
        let all: Vec<_> = tree.order.iter().map(|&i| all[i as usize]).collect();
        let mut nodes = tree.nodes;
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
            fogs_many: fogs.len() as u32,
            fogs: send(bytemuck::cast_slice(&fogs))?,
        };
        Ok((send(bytemuck::bytes_of(&air))?, fires))
    }

    pub fn bytes(&self) -> u64 {
        self.0.values().flat_map(|s| &s.all).map(|b| b.bytes()).sum()
    }
}

/// All of it that glows, as lamps. `glow`: where the card has how the corners do.
fn fires_of(smoke: &Smoke, middle: [f64; 3], glow: u64) -> impl Iterator<Item = Lit> {
    let cell = [0, 1, 2].map(|k| smoke.place.map(|row| row[k]));
    smoke.bricks.fires().iter().filter_map(move |one| {
        let start = |r: usize| smoke.place[r][3] - middle[r];
        let at = std::array::from_fn(|r| start(r) + (0..3).map(|k| cell[k][r] * one.at[k] as f64).sum::<f64>());
        let sides = cell.map(|side| side.map(|x| x * one.cells as f64));
        let [x, y, z] = one.at.map(|c| (c % CELLS) as u32);
        let part = x | y << 3 | z << 6 | (one.cells as u32) << 9;
        let glow = glow + (4 * IN_BRICK * one.glow) as u64;
        fire(at, sides, part, one.mean.map(|m| m * smoke.bright), smoke.bright, glow)
    })
}
