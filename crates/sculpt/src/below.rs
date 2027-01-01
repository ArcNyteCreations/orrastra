// SPDX-License-Identifier: GPL-3.0-or-later
//! The shape below the strokes, seen as it lies in the world.

use std::collections::HashMap;
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Mutex, PoisonError};

use orrastra_field::{Change, Gauge, Probe, Shape, ShapeKind, Tile};
use orrastra_scene::{Turn, lengths, sized};
use orrastra_strokes::Dab;
use rustc_hash::FxHashMap;

use crate::clay::{P3, Slot, cell};
use crate::distances::{Distances, Measured, at};

/// The shape that strokes lie on, as the brushes see it: an object that was scaled unevenly is as long along each axis as it is in
/// the world. So a cube made flat takes a stroke as a plate does that was made flat, and no cell is a thousand times as fine along
/// one axis as a brush needs.
pub struct Below {
    pub shape: Arc<Shape>,
    /// So many times as long as the shape's own axes.
    pub(crate) stretch: P3,
    gauge: Gauge,
    /// Of a shape whose own numbers aren't good enough.
    distances: Option<Distances>,
    /// Whether it has an edge in a tile.
    edges: Mutex<HashMap<Slot, bool>>,
}

/// An object whose axes differ less than this, as a part of the longest, was scaled evenly.
const EVEN: f64 = 0.01;

/// Farther from the surface than so many cells an edge makes no difference.
const SOFT: f64 = 3.0;

impl Below {
    /// `world` is what a step in the shape is in the world when the first stroke begins. Later ones go by the same cells.
    pub fn new(shape: &Arc<Shape>, world: &Turn) -> Below {
        let long = lengths(world);
        let [least, most] = [
            long.into_iter().fold(f64::INFINITY, f64::min),
            long.into_iter().fold(0.0, f64::max),
        ];
        let uneven = least > 0.0 && most.is_finite() && most - least > EVEN * most;
        let stretch = if uneven { long } else { [1.0; 3] };
        let gauge = if uneven {
            let [x, y, z] = sized(stretch);
            let change = Change::Matrix([x, y, z, [0.0; 3]]);
            let seen = ShapeKind::Changed {
                of: shape.clone(),
                change,
            };
            Gauge::new(&Shape::new(seen, &"".into()))
        } else {
            Gauge::new(shape)
        };
        let distances = gauge.has_bevels().then(Distances::default);
        Below {
            shape: shape.clone(),
            stretch,
            gauge,
            distances,
            edges: Mutex::default(),
        }
    }

    pub(crate) fn has_distances(&self) -> bool {
        self.distances.is_some()
    }

    /// To ask much about places near each other.
    pub(crate) fn look(&self) -> Look<'_> {
        Look {
            probe: self.probe(),
            distances: self.distances.as_ref(),
            known: FxHashMap::default(),
            last: None,
            tile: None,
        }
    }

    /// Whether the shape bends so much somewhere in this tile that it doesn't lie on straight lines between the corners.
    pub(crate) fn has_edge(&self, slot: Slot) -> bool {
        let all = || self.edges.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(known) = all().get(&slot) {
            return *known;
        }
        let is = has_edge(&mut self.probe(), slot);
        all().insert(slot, is);
        is
    }

    /// What a value here is multiplied with to be one of the shape's.
    pub(crate) fn times(&self) -> f64 {
        1.0 / self.stretch.into_iter().fold(f64::INFINITY, f64::min)
    }

    /// A dab in the shape's space as it lies here.
    pub(crate) fn here(&self, mut dab: Dab) -> Dab {
        if self.stretch != [1.0; 3] {
            dab.at = std::array::from_fn(|k| dab.at[k] * self.stretch[k]);
            dab.frame = self.world(&dab.frame);
        }
        dab
    }

    /// A turn of the shape's space as one of this.
    pub(crate) fn world(&self, turn: &Turn) -> Turn {
        turn.map(|row| std::array::from_fn(|k| row[k] / self.stretch[k]))
    }
}

/// How far places here are from it.
impl Deref for Below {
    type Target = Gauge;

    fn deref(&self) -> &Gauge {
        &self.gauge
    }
}

/// A probe that also knows distances where the shape's own numbers aren't any, and keeps those it needed: many threads ask for the
/// same ones at once.
pub(crate) struct Look<'a> {
    probe: Probe<'a>,
    distances: Option<&'a Distances>,
    known: FxHashMap<Slot, Measured>,
    last: Option<(Slot, Measured)>,
    /// What strokes before this one left there, where it was asked last.
    pub(crate) tile: Option<(Slot, Arc<Tile>)>,
}

impl<'a> Deref for Look<'a> {
    type Target = Probe<'a>;

    fn deref(&self) -> &Probe<'a> {
        &self.probe
    }
}

impl DerefMut for Look<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.probe
    }
}

impl Look<'_> {
    /// How far a place is from the surface, by cells as fine as this. What a brush brings here from elsewhere has its edges anywhere
    /// between the corners, and they would show teeth: `soft` from 0 to 1 makes them as soft as a cell.
    pub fn distance(&mut self, p: P3, fine: i32, soft: f64) -> f64 {
        let cell = cell(fine);
        let value = self.one(p, fine);
        if soft == 0.0 || value.abs() > SOFT * cell {
            return value;
        }
        let corner = |i: usize| std::array::from_fn(|k| p[k] + ((i >> k & 1) as f64 - 0.5) * soft * cell);
        (0..8).map(|i| self.one(corner(i), fine)).sum::<f64>() / 8.0
    }

    fn one(&mut self, p: P3, fine: i32) -> f64 {
        let Some(distances) = self.distances else {
            return self.probe.value(p);
        };
        let slot = Slot::of(p, fine);
        if self.last.as_ref().is_none_or(|(last, _)| *last != slot) {
            let probe = &mut self.probe;
            let all = self.known.entry(slot).or_insert_with(|| distances.of(probe, slot));
            self.last = Some((slot, all.clone()));
        }
        let all = self.last.as_ref().and_then(|(_, all)| all.as_ref());
        match all {
            Some(all) => at(&mut self.probe, p, slot, all),
            None => self.probe.value(p),
        }
    }
}

fn has_edge(probe: &mut Probe, slot: Slot) -> bool {
    /// Of a cell, from one corner to the one after the next.
    const BENDS: f64 = 0.15;
    /// An edge goes on beside the surface, so every other corner near that sees it.
    const NEAR: f64 = 2.0;
    let (low, cell) = (slot.low(), slot.cell());
    if probe.value(slot.middle()).abs() > slot.size() {
        return false;
    }
    let mut at = |on: P3| probe.value(std::array::from_fn(|k| low[k] + on[k] * cell));
    (0..4_usize.pow(3)).any(|i| {
        let on = [i / 16, i / 4 % 4, i % 4].map(|x| 0.5 + 2.0 * x as f64);
        let v = at(on);
        v.abs() < NEAR * cell
            && (0..3).any(|k| {
                let mut beside = |by: f64| {
                    let mut on = on;
                    on[k] += by;
                    at(on)
                };
                (beside(-1.0) + beside(1.0) - 2.0 * v).abs() > BENDS * cell
            })
    })
}
