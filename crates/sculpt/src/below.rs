// SPDX-License-Identifier: GPL-3.0-or-later
//! The shape below the strokes, seen as it lies in the world.

use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Mutex, PoisonError};

use orrastra_field::{Change, Gauge, Probe, Shape, ShapeKind, Tile, Tiles};
use orrastra_scene::{Turn, lengths, sized};
use orrastra_strokes::Dab;
use rustc_hash::FxHashMap;

use crate::blocks::{MANY, STEPS, between, number, on};
use crate::clay::{P3, Slot, cell};
use crate::distances::{Distances, Measured, toward};
use crate::onto::Onto;

/// The shape that strokes lie on, as the brushes see it: an object that was scaled unevenly is as long along each axis as it is in
/// the world. So a cube made flat takes a stroke as a plate does that was made flat, and no cell is a thousand times as fine along
/// one axis as a brush needs.
#[derive(Clone)]
pub struct Below {
    pub shape: Arc<Shape>,
    /// What a stroke of Project goes onto: how it was given, and seen as this is.
    onto: Option<(Onto, Arc<Below>)>,
    /// So many times as long as the shape's own axes.
    pub(crate) stretch: P3,
    gauge: Arc<Gauge>,
    /// Of a shape whose own numbers aren't good enough.
    distances: Option<Arc<Distances>>,
    /// Its own numbers at the corners of tiles.
    bases: Arc<Mutex<FxHashMap<Slot, Base>>>,
    /// Whether it has an edge in a tile.
    edges: Arc<Mutex<FxHashMap<Slot, bool>>>,
}

/// The shape's own numbers at the corners of a tile.
#[derive(Clone)]
pub(crate) struct Base {
    pub all: Arc<[f32]>,
    /// The cells between whose corners they go straight, as on a flat face: a bit for each.
    straight: [u64; Tiles::CELLS],
}

impl Base {
    pub fn new(all: Arc<[f32]>, cell: f64) -> Base {
        /// Of a cell.
        const BENDS: f64 = 1e-2;
        let bends = |i: usize, k: usize| {
            let [a, b, c] = [i - STEPS[k], i, i + STEPS[k]].map(|i| f64::from(all[i]));
            (a + c - 2.0 * b).abs() > BENDS * cell
        };
        let inner = |i: usize, k: usize| (1..Tiles::SIDE - 1).contains(&on(i)[k]);
        let mut straight = [u64::MAX; Tiles::CELLS];
        for i in (0..MANY).filter(|i| (0..3).any(|k| inner(*i, k) && bends(*i, k))) {
            let [x, y, z] = on(i).map(|x| x.saturating_sub(1)..=x.min(Tiles::CELLS - 1));
            for x in x {
                for y in y.clone() {
                    z.clone().for_each(|z| straight[x] &= !(1 << (8 * y + z)));
                }
            }
        }
        Base { all, straight }
    }

    /// Whether they go straight everywhere so far around a place of the tile, in cells. None: it reaches out of the tile.
    fn is_straight(&self, at: P3, around: f64) -> Option<bool> {
        const CELLS: f64 = Tiles::CELLS as f64;
        if !at.iter().all(|x| (around..=CELLS - around).contains(x)) {
            return None;
        }
        let [x, y, z] = at.map(|x| [x - around, x + around].map(|x| (x as usize).min(Tiles::CELLS - 1)));
        let all = |x: usize| (y[0]..=y[1]).all(|y| (z[0]..=z[1]).all(|z| self.straight[x] >> (8 * y + z) & 1 == 1));
        Some((x[0]..=x[1]).all(all))
    }
}

/// An object whose axes differ less than this, as a part of the longest, was scaled evenly.
const EVEN: f64 = 0.01;

/// Farther from the surface than so many cells an edge makes no difference.
const SOFT: f64 = 3.0;

/// The numbers of so many tiles are kept, some 100 MB. Then it begins anew.
pub(crate) const KEPT: usize = 50_000;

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
        let distances = gauge.has_bevels().then(Arc::default);
        Below {
            shape: shape.clone(),
            onto: None,
            stretch,
            gauge: gauge.into(),
            distances,
            bases: Arc::default(),
            edges: Arc::default(),
        }
    }

    /// The same, with what strokes of Project go onto. What was worked out of it stays.
    pub fn with(self: &Arc<Below>, onto: &Onto) -> Arc<Below> {
        if self.onto.as_ref().map(|(of, _)| of) == (!onto.is_empty()).then_some(onto) {
            return self.clone();
        }
        let to = onto.shape().map(|shape| {
            let seen = Below::new(&shape, &sized(self.stretch));
            (onto.clone(), Arc::new(seen))
        });
        Arc::new(Below {
            onto: to,
            ..Below::clone(self)
        })
    }

    pub(crate) fn onto(&self) -> Option<&Arc<Below>> {
        self.onto.as_ref().map(|(_, seen)| seen)
    }

    /// What strokes of Project go onto, as it was given.
    pub(crate) fn given(&self) -> Option<&Onto> {
        self.onto.as_ref().map(|(given, _)| given)
    }

    /// Whether strokes of Project go onto the same.
    pub(crate) fn goes_onto(&self, onto: &Onto) -> bool {
        self.onto.as_ref().map_or(onto.is_empty(), |(of, _)| of == onto)
    }

    /// The same for what another goes onto.
    pub(crate) fn goes_as(&self, other: &Below) -> bool {
        other
            .onto
            .as_ref()
            .map_or(self.onto.is_none(), |(onto, _)| self.goes_onto(onto))
    }

    pub(crate) fn has_distances(&self) -> bool {
        self.distances.is_some()
    }

    /// To ask much about places near each other.
    pub(crate) fn look(&self) -> Look<'_> {
        Look {
            probe: self.probe(),
            below: self,
            known: FxHashMap::default(),
            bases: FxHashMap::default(),
            last: None,
            tile: None,
            free: None,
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

    /// Its own numbers at the corners of a tile: strokes ask for the same ones again and again.
    pub(crate) fn base(&self, probe: &mut Probe, slot: Slot) -> Base {
        let all = || self.bases.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(known) = all().get(&slot) {
            return known.clone();
        }
        let values = (0..MANY).map(|i| probe.value(slot.corner(i)) as f32).collect();
        let made = Base::new(values, slot.cell());
        let mut all = all();
        if all.len() >= KEPT {
            all.clear();
        }
        all.insert(slot, made.clone());
        made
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
    below: &'a Below,
    known: FxHashMap<Slot, Measured>,
    bases: FxHashMap<Slot, Base>,
    last: Option<Last>,
    /// What strokes before this one left there, where it was asked last.
    pub(crate) tile: Option<(Slot, Arc<Tile>)>,
    /// The last place for a tile that was looked at, and whether they left nothing in it or beside it.
    pub(crate) free: Option<(Slot, bool)>,
}

struct Last {
    slot: Slot,
    measured: Measured,
    base: Base,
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
    /// What [`Below::base`] says.
    pub fn base(&mut self, slot: Slot) -> Base {
        let (below, probe) = (self.below, &mut self.probe);
        let all = self.bases.entry(slot);
        all.or_insert_with(|| below.base(probe, slot)).clone()
    }

    /// How much distances at the corners of a tile are more than `base`, its own numbers there. Empty where those are good enough everywhere.
    pub fn off(&mut self, slot: Slot, base: &[f32]) -> Vec<f32> {
        if !self.below.has_distances() {
            return vec![];
        }
        // the corners on a high side are the first ones of the tile there
        const LAST: usize = Tiles::SIDE - 1;
        let beside: [Measured; 8] = std::array::from_fn(|i| {
            let way = std::array::from_fn(|k| (i >> k & 1) as i64);
            self.measured(slot.beside(way))
        });
        let one = |(i, base): (usize, &f32)| {
            let on = on(i);
            let all = beside[(0..3).map(|k| usize::from(on[k] == LAST) << k).sum::<usize>()].as_ref();
            let Some(all) = all else { return 0.0 };
            let (far, value) = (f64::from(all.all[number(on.map(|x| x % LAST))]), f64::from(*base));
            (toward(far, slot, || value) - value) as f32
        };
        base.iter().enumerate().map(one).collect()
    }

    fn measured(&mut self, slot: Slot) -> Measured {
        let distances = self.below.distances.as_ref()?;
        let (below, probe) = (self.below, &mut self.probe);
        let all = self.known.entry(slot);
        all.or_insert_with(|| distances.of(below, probe, slot)).clone()
    }

    /// How far a place is from the surface, by cells as fine as this. What a brush brings here from elsewhere has its edges anywhere
    /// between the corners, and they would show teeth: `soft` from 0 to 1 makes them as soft as a cell.
    pub fn distance(&mut self, p: P3, fine: i32, soft: f64) -> f64 {
        let cell = cell(fine);
        let (value, is_straight) = self.one(p, fine, soft);
        if soft == 0.0 || is_straight || value.abs() > SOFT * cell {
            return value; // the middle of them all
        }
        let corner = |i: usize| std::array::from_fn(|k| p[k] + ((i >> k & 1) as f64 - 0.5) * soft * cell);
        (0..8).map(|i| self.one(corner(i), fine, 0.0).0).sum::<f64>() / 8.0
    }

    /// And whether it goes straight all around, as far as `soft` says.
    fn one(&mut self, p: P3, fine: i32, soft: f64) -> (f64, bool) {
        let slot = Slot::of(p, fine);
        if self.last.as_ref().is_none_or(|last| last.slot != slot) {
            self.last = Some(Last {
                slot,
                measured: self.measured(slot),
                base: self.base(slot),
            });
        }
        let Some(last) = &self.last else {
            return (self.probe.value(p), false);
        };
        let numbers = last.measured.as_ref().unwrap_or(&last.base);
        let low = slot.low();
        let on = std::array::from_fn(|k| (p[k] - low[k]) / slot.cell());
        let value = between(on, |i| f64::from(numbers.all[i]));
        let around = numbers.is_straight(on, 0.5 * soft);
        // measured ones may be off by a part of a cell, so on the surface the shape's own say where it is
        let is_own = last.measured.is_some() && value.abs() <= slot.cell();
        if value.abs() > (SOFT + 1.0) * slot.cell()
            || !is_own && (around == Some(true) || numbers.is_straight(on, 0.0) == Some(true))
        {
            return (value, around == Some(true));
        }
        let value = match last.measured {
            Some(_) => toward(value, slot, || self.probe.value(p)),
            None => self.probe.value(p),
        };
        (value, false)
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
