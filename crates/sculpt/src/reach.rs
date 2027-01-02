// SPDX-License-Identifier: GPL-3.0-or-later
//! Which tiles a dab needs. Only asks, so that many threads can.

use std::sync::Arc;

use orrastra_field::{add, long, scale};

use crate::Below;
use crate::blocks::Now;
use crate::clay::{P3, Slot};
use crate::rules::{Does, Press, Rule};

/// A dab on what is there.
#[derive(Clone)]
pub(crate) struct Reach {
    pub now: Now,
    pub rule: Rule,
    pub press: Press,
}

impl Reach {
    /// How far the surface may go with one dab, or with all of the stroke where that is known and a tile should see all of it: a
    /// place that comes late only guesses how far it was moved by then.
    pub fn moves(&self) -> f64 {
        let (rule, press, dab) = (&self.rule, &self.press, &self.press.dab);
        match rule.does {
            Does::Draw | Does::Inflate | Does::Crease | Does::Blob if !rule.build_up => {
                rule.height * dab.radius * dab.strength * press.longest()
            }
            Does::Draw | Does::Inflate | Does::Clay | Does::Crease | Does::Blob | Does::Thickness | Does::Randomize => {
                rule.height * dab.radius * dab.strength * dab.share * press.longest()
            }
            Does::Nudge | Does::SnakeHook | Does::Grab | Does::Thumb => long(press.step),
            Does::Rotate | Does::Pose => 2.0 * dab.radius * press.longest(),
            Does::Pinch | Does::Twist | Does::Gather => 0.5 * dab.radius * dab.share * press.longest(),
            _ => 0.0,
        }
    }

    /// What the surface goes onto, where that is known.
    pub fn onto(&self) -> Option<&Arc<Below>> {
        let onto = self.now.ground.below.onto();
        onto.filter(|_| self.rule.does == Does::Project)
    }

    /// From where a dab may bring something to a place, as a box around that.
    pub fn comes(&self) -> [P3; 2] {
        let high = self.rule.height * self.press.dab.radius * self.press.dab.strength;
        match self.rule.does {
            Does::Draw | Does::Crease => {
                // the one raises, the other digs
                let up = if self.rule.does == Does::Draw {
                    self.rule.sign
                } else {
                    -self.rule.sign
                };
                let way = self.press.there([0.0, 0.0, -up * high]);
                [way.map(|x| x.min(0.0)), way.map(|x| x.max(0.0))]
            }
            _ => [[0.0; 3]; 2],
        }
    }

    /// Whether the surface of the shape below can come through a tile on its way. Only one that is raised or dug is known to go one way, and
    /// leaves out all that lies on the other side.
    fn passes(&self, slot: Slot, half: f64) -> bool {
        if !self.rule.reads_last() || self.rule.does != Does::Draw {
            return true;
        }
        let [low, high] = self.comes();
        let way = add(low, high);
        let steps = (long(way) / slot.size()).ceil().max(1.0);
        let near = half + 2.0 * slot.cell() + 0.5 * long(way) / steps;
        let mut probe = self.now.ground.below.probe();
        (0..=steps as u32).any(|i| {
            let p = add(slot.middle(), scale(way, f64::from(i) / steps));
            probe.value(p).abs() <= near
        })
    }

    /// Whether what Project goes onto is too far away in all of a tile where no strokes were, so that nothing changes there.
    fn is_apart(&self, slot: Slot) -> bool {
        let Some(onto) = self.onto().filter(|_| !self.now.any(slot.fine, [slot.at; 2])) else {
            return false;
        };
        // no place is farther than this from the nearest of those looked at, and each of the two distances changes no quicker than one goes
        let between = 3f64.sqrt() / 4.0 * slot.size();
        let most = self.rule.distance * self.press.dab.radius * self.press.longest() + 2.0 * between;
        let (mut here, mut there) = (self.now.ground.below.look(), onto.look());
        (0..27).all(|i| {
            let on = [i / 9, i / 3 % 3, i % 3].map(|x| f64::from(x) / 2.0);
            // the last one still in the tile
            let p = std::array::from_fn(|k| slot.low()[k] + on[k].min(0.999) * slot.size());
            let far = here.distance(p, slot.fine, 0.0) - there.distance(p, slot.fine, 0.0);
            far.abs() > most
        })
    }

    /// Whether a brush that moves things would bring an edge of the shape below into this tile, or too near it, or there is one of what
    /// Project goes onto. Between coarse corners nothing is left of an edge but how soft they are.
    pub fn meets_edge(&self, slot: Slot) -> bool {
        const MORE: i32 = 2;
        let left = self.rule.fine + MORE - slot.fine;
        let onto = self.onto();
        if !self.rule.does.moves() && onto.is_none() || left <= 0 {
            return false;
        }
        let [low, high] = self.comes();
        // so that tiles half as large fit between
        let beside = if left > 1 { 0.5 * slot.size() } else { 0.0 };
        let (from, size) = (slot.low(), slot.size());
        let first = Slot::of(std::array::from_fn(|k| from[k] + low[k] - beside), slot.fine).at;
        let last = Slot::of(
            std::array::from_fn(|k| from[k] + 0.999 * size + high[k] + beside),
            slot.fine,
        )
        .at;
        let below = onto.unwrap_or(&self.now.ground.below);
        for x in first[0]..=last[0] {
            for y in first[1]..=last[1] {
                for z in first[2]..=last[2] {
                    let slot = Slot {
                        fine: slot.fine,
                        at: [x, y, z],
                    };
                    if below.has_edge(slot) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Whether the surface goes, or may come, through a place without a tile. `beside`: how near it is to the sides of that place by what was
    /// there before the stroke, once that is known. The same comes back.
    pub fn needs(&self, slot: Slot, beside: Option<f64>) -> (bool, Option<f64>) {
        let ground = &self.now.ground;
        let mut probe = ground.below.probe();
        let middle = slot.middle();
        let far = probe.value(middle);
        let rule = &self.rule;
        let moves = self.moves();
        let near = moves + 2.0 * slot.cell();
        let half = 0.5 * 3f64.sqrt() * slot.size();
        // a brush that levels can take the surface to its plane, however far that is
        let toward = if rule.does.levels() {
            self.press.plane.over(middle)
        } else if let Some(onto) = self.onto() {
            onto.probe().value(middle)
        } else if rule.does == Does::Boolean {
            let solid = self.press.solid(rule.solid, middle);
            if rule.sign > 0.0 {
                far.min(solid)
            } else {
                far.max(-solid)
            }
        } else {
            far
        };
        let comes = far.min(toward) <= half + near && far.max(toward) >= -half - near;
        if comes && self.passes(slot, half) && !self.is_apart(slot) {
            return (true, beside);
        }
        // what strokes left beside it may come in, where the shape below knows nothing of it
        let (low, size, aside) = (slot.low(), slot.size(), 1e-3 * slot.cell());
        let mut places = (0..54).map(|i| {
            let (side, j) = (i / 9, i % 9);
            let k = side / 2;
            let mut p = low;
            p[k] += if side % 2 == 0 { -aside } else { size + aside };
            p[(k + 1) % 3] += size * [0.05, 0.5, 0.95][j / 3];
            p[(k + 2) % 3] += size * [0.05, 0.5, 0.95][j % 3];
            p
        });
        let near = near + 2.5 * slot.cell();
        if self.rule.reads_last() {
            // what is there now may not have been read yet, and the stroke ends within `near` of what was there
            let all = beside.unwrap_or_else(|| {
                let left = places.filter_map(|p| {
                    let [value, weight] = ground.clay.over(p)?;
                    Some((value + (1.0 - weight) * probe.value(p)).abs())
                });
                left.fold(f64::INFINITY, f64::min)
            });
            return (all <= near, Some(all));
        }
        let comes = places.any(|p| {
            let now = self.now.over(p, &mut |p| probe.value(p));
            now.is_some_and(|v| v.abs() <= near)
        });
        (comes, None)
    }

    /// The same as [`Reach::needs`] for a tile, and for the smaller ones in its place where it will be cut up.
    pub fn asks(&self, slot: Slot, beside: Option<f64>, is_cut: bool, found: &mut Vec<(Slot, (bool, Option<f64>))>) {
        if is_cut || self.meets_edge(slot) {
            slot.parts()
                .into_iter()
                .for_each(|part| self.asks(part, None, false, found));
        } else {
            found.push((slot, self.needs(slot, beside)));
        }
    }
}
