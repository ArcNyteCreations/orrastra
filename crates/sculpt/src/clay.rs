// SPDX-License-Identifier: GPL-3.0-or-later
//! What strokes left on a shape, and what the shape is with it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, PoisonError};

use orrastra_field::{Change, Probe, Shape, ShapeKind, Tile, Tiles, Within, add, long};
use orrastra_scene::Name;

use crate::Below;
use crate::below::Look;
use crate::carry::Went;
use crate::mask::{Mask, Masked, nearest};

pub(crate) type P3 = [f64; 3];
pub(crate) type I3 = [i64; 3];

const CELLS: i64 = Tiles::CELLS as i64;

/// A place for a tile. Its cells are 2^-`fine` meters, so eight finer ones fill one exactly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Slot {
    pub fine: i32,
    pub at: I3,
}

pub(crate) fn cell(fine: i32) -> f64 {
    f64::from_bits(((1023 - i64::from(fine)) as u64) << 52)
}

impl Slot {
    pub fn cell(self) -> f64 {
        cell(self.fine)
    }

    pub fn size(self) -> f64 {
        self.cell() * CELLS as f64
    }

    /// The one of this kind that a place is in.
    pub fn of(p: P3, fine: i32) -> Slot {
        let size = cell(fine) * CELLS as f64;
        // without a call for each
        let down = |x: f64| x as i64 - i64::from(x < x as i64 as f64);
        let at = p.map(|x| down(x / size));
        Slot { fine, at }
    }

    /// Where a corner of a cell is, by its number in the tile.
    pub fn corner(self, i: usize) -> P3 {
        Tiles::corner(self.at, i).map(|x| x as f64 * self.cell())
    }

    pub fn low(self) -> P3 {
        self.at.map(|x| x as f64 * self.size())
    }

    pub fn middle(self) -> P3 {
        self.at.map(|x| (x as f64 + 0.5) * self.size())
    }

    pub fn beside(self, by: I3) -> Slot {
        let at = std::array::from_fn(|k| self.at[k] + by[k]);
        Slot { at, ..self }
    }

    /// The coarser one it is in.
    pub fn around(self, fine: i32) -> Slot {
        let at = self.at.map(|x| x >> (self.fine - fine));
        Slot { fine, at }
    }

    pub fn parts(self) -> [Slot; 8] {
        std::array::from_fn(|i| Slot {
            fine: self.fine + 1,
            at: std::array::from_fn(|k| 2 * self.at[k] + (i as i64 >> k & 1)),
        })
    }

    pub fn page(self) -> Page {
        (self.fine, self.at.map(|x| x.div_euclid(PAGE)))
    }

    pub fn meets(self, [low, high]: [P3; 2]) -> bool {
        let (from, size) = (self.low(), self.size());
        (0..3).all(|k| from[k] < high[k] && low[k] < from[k] + size)
    }
}

/// The 26 ways to a neighbor.
pub(crate) fn ways() -> impl Iterator<Item = I3> {
    let all = (0..27).map(|i| [i / 9 - 1, i / 3 % 3 - 1, i % 3 - 1]);
    all.filter(|way| *way != [0; 3])
}

/// Tiles along a side of a page, which is what stands in a file as one.
pub(crate) const PAGE: i64 = 8;

/// How fine its tiles are, and where it lies, counted in pages.
pub(crate) type Page = (i32, I3);

/// Makes the box larger by what of the shape is in this tile and outside of its old box. There the shape below is no part of it,
/// so it is at most where the tile's own values are below zero. Between two corners they run straight: no place in a cell is past the
/// farthest of its edges.
fn rises(slot: Slot, tile: &Tile, probe: &mut Probe, room: &mut [P3; 2]) {
    const S: usize = Tiles::SIDE;
    // where no brush was they are zero, or next to it
    let none = (1e-3 * slot.cell()) as f32;
    let (values, weights, cell) = (tile.corners(), tile.weights(), slot.cell());
    let mut value = |i: usize| {
        let left = weights.map_or(1.0, |w| 1.0 - f64::from(w[i]) / f64::from(Tile::ALL));
        f64::from(values[i])
            + if left > 0.0 {
                left * probe.value(slot.corner(i))
            } else {
                0.0
            }
    };
    for (i, _) in values.iter().enumerate().filter(|(_, v)| **v < -none) {
        let at = slot.corner(i);
        if (0..3).all(|k| room[0][k] <= at[k] - cell && at[k] + cell <= room[1][k]) {
            continue;
        }
        let here = value(i);
        if here >= 0.0 {
            continue;
        }
        let on = [i / (S * S), i / S % S, i % S];
        for (k, step) in [S * S, S, 1].into_iter().enumerate() {
            // how much of the way to the next corner is in the shape, and a bit more: the shape below can be round
            let mut goes = |next: usize| (here / (here - value(next).max(0.0)) + 0.02).min(1.0) * cell;
            let down = if on[k] > 0 { goes(i - step) } else { 0.0 };
            let up = if on[k] + 1 < S { goes(i + step) } else { 0.0 };
            room[0][k] = room[0][k].min(at[k] - down);
            room[1][k] = room[1][k].max(at[k] + up);
        }
    }
}

/// What all strokes left. A copy costs nothing, and shares what stays the same.
#[derive(Clone, PartialEq)]
pub struct Clay {
    /// See [`Below`].
    stretch: P3,
    times: f64,
    /// By how fine they are, the coarsest first. No place has tiles of two kinds.
    levels: BTreeMap<i32, Arc<Tiles>>,
    /// Where brushes were, also where they met nothing.
    reached: Arc<BTreeSet<Page>>,
    /// What the next strokes may not touch.
    pub(crate) mask: Mask,
    /// When all that came last moved a part.
    pub(crate) went: After,
    made: Made,
}

/// See [`Went`].
#[derive(Clone, Default)]
pub(crate) struct After(pub Option<Arc<Went>>);

impl PartialEq for After {
    fn eq(&self, _: &After) -> bool {
        true // what came of it is compared
    }
}

/// The shape that a sculpt became last, and with how much of it showing. What only changes the mask leaves it the same one.
#[derive(Clone, Default)]
struct Made(Arc<Mutex<Option<Shown>>>);

/// How much of a sculpt shows, and the shape that is.
type Shown = (f64, Arc<Shape>);

impl PartialEq for Made {
    fn eq(&self, _: &Made) -> bool {
        true // it follows from the rest
    }
}

impl Clay {
    /// Nothing yet.
    pub fn on(below: &Below) -> Clay {
        Clay {
            stretch: below.stretch,
            times: below.times(),
            levels: BTreeMap::new(),
            reached: Arc::default(),
            mask: Mask::default(),
            went: After::default(),
            made: Made::default(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.levels.is_empty()
    }

    /// How many of its tiles another one doesn't share.
    pub(crate) fn apart(&self, other: Option<&Clay>) -> usize {
        let of = |(fine, tiles): (&i32, &Arc<Tiles>)| {
            let other = other.and_then(|other| other.levels.get(fine));
            other.map_or(tiles.many(), |other| tiles.apart(other))
        };
        self.levels.iter().map(of).sum()
    }

    /// How many tiles there are of each size of cell, in meters. The coarsest first.
    pub fn sizes(&self) -> impl Iterator<Item = (f64, usize)> {
        self.levels.values().map(|tiles| (tiles.cell, tiles.many()))
    }

    /// With only this part of it showing, from 0 to 1.
    pub fn faded(&self, by: f64) -> Clay {
        if by >= 1.0 {
            return self.clone();
        }
        let mut faded = Clay {
            levels: BTreeMap::new(),
            ..self.clone()
        };
        for (slot, tile) in self.tiles() {
            let values = tile.corners().iter().map(|v| (f64::from(*v) * by) as f32).collect();
            let less = |all: &[u16]| all.iter().map(|w| (f64::from(*w) * by).round() as u16).collect();
            faded.put(slot, Some(Tile::new(values, tile.weights().map(less)).into()));
        }
        faded
    }

    /// The shape below with this part of it showing, from 0 to 1, by the node of this name.
    pub fn shape(&self, below: &Below, by: f64, name: &Name) -> Arc<Shape> {
        let mut made = self.made.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, known)) = made.as_ref().filter(|(of, known)| *of == by && *known.by == **name) {
            return known.clone();
        }
        let (of, change) = (below.shape.clone(), self.faded(by).change(below));
        let new = Shape::new(ShapeKind::Changed { of, change }, name);
        *made = Some((by, new.clone()));
        new
    }

    /// What it does to the shape it was made on.
    pub fn change(&self, below: &Below) -> Change {
        let was = below.tight();
        let mut room = was;
        let mut probe = below.probe();
        for (slot, tile) in self.tiles() {
            let (from, size) = (slot.low(), slot.size());
            if (0..3).any(|k| from[k] < was[0][k] || from[k] + size > was[1][k]) {
                rises(slot, tile, &mut probe, &mut room);
            }
        }
        let room = room.map(|p| std::array::from_fn(|k| p[k] / self.stretch[k]));
        Change::Tiles {
            all: self.levels.values().map(|t| (Within::Blend, t.clone())).collect(),
            room,
        }
    }

    pub(crate) fn tiles(&self) -> impl Iterator<Item = (Slot, &Arc<Tile>)> {
        self.levels.iter().flat_map(|(fine, tiles)| {
            let fine = *fine;
            tiles.iter().map(move |(at, tile)| (Slot { fine, at }, tile))
        })
    }

    pub(crate) fn reached(&self) -> &BTreeSet<Page> {
        &self.reached
    }

    /// Brushes were in these pages too.
    pub(crate) fn reach(&mut self, pages: &BTreeSet<Page>) {
        if !pages.is_subset(&self.reached) {
            Arc::make_mut(&mut self.reached).extend(pages);
        }
    }

    pub fn mask(&self) -> &Mask {
        &self.mask
    }

    /// Whether there are some in these boxes, one for each kind.
    pub(crate) fn any(&self, boxes: &impl Fn(i32) -> [I3; 2]) -> bool {
        self.levels.iter().any(|(fine, tiles)| {
            let [low, high] = boxes(*fine);
            tiles.any(low, high)
        })
    }

    pub(crate) fn kinds(&self) -> impl DoubleEndedIterator<Item = i32> {
        self.levels.keys().copied()
    }

    pub(crate) fn get(&self, slot: Slot) -> Option<&Arc<Tile>> {
        self.levels.get(&slot.fine)?.get(slot.at)
    }

    pub(crate) fn put(&mut self, slot: Slot, tile: Option<Arc<Tile>>) {
        self.made = Made::default();
        let (stretch, times) = (self.stretch, self.times);
        let new = || {
            let mut tiles = Tiles::new(slot.cell());
            (tiles.stretch, tiles.times) = (stretch, times);
            Arc::new(tiles)
        };
        let tiles = self.levels.entry(slot.fine).or_insert_with(new);
        if tile.is_some() || tiles.get(slot.at).is_some() {
            Arc::make_mut(tiles).put(slot.at, tile);
        }
        if tiles.is_empty() {
            self.levels.remove(&slot.fine);
        }
    }

    /// Whether some finer one lies in there, or so much beside it. And so much farther that ones twice as fine as each other fit in between:
    /// next to one of 8 times the size an edge has nothing in common with itself.
    pub(crate) fn has_finer(&self, slot: Slot, beside: [P3; 2]) -> bool {
        let (from, size) = (slot.low(), slot.size());
        self.levels.range(slot.fine + 1..).any(|(fine, tiles)| {
            let by = fine - slot.fine;
            let low = slot.at.map(|x| x << by);
            let small = Slot { fine: *fine, at: low }.size();
            let between = size - 2.0 * small;
            tiles.any(
                std::array::from_fn(|k| low[k].min(((from[k] + beside[0][k] - between) / small).floor() as i64)),
                std::array::from_fn(|k| {
                    let own = low[k] + (1 << by) - 1;
                    own.max(((from[k] + size + beside[1][k] + between) / small).ceil() as i64 - 1)
                }),
            )
        })
    }

    /// The value and the weight of the tile there. On the border of a tile and nothing it is the tile's.
    pub(crate) fn over(&self, p: P3) -> Option<[f64; 2]> {
        Some(self.found(p)?.1)
    }

    /// The same, and how fine that tile is.
    fn found(&self, p: P3) -> Option<(i32, [f64; 2])> {
        let fines = || self.kinds().rev();
        let at = |slot: Slot| Some((slot.fine, self.at(slot, p)?));
        fines()
            .find_map(|fine| at(Slot::of(p, fine)))
            .or_else(|| fines().find_map(|fine| touching(p, fine).find_map(at)))
    }

    /// The same, only of tiles coarser than this, and the coarsest first: on a border the finer ones go by those.
    pub(crate) fn coarser(&self, p: P3, fine: i32) -> Option<[f64; 2]> {
        let coarser = self.kinds().take_while(|f| *f < fine);
        let mut all = coarser.flat_map(|fine| std::iter::once(Slot::of(p, fine)).chain(touching(p, fine)));
        all.find_map(|slot| self.at(slot, p))
    }

    fn at(&self, slot: Slot, p: P3) -> Option<[f64; 2]> {
        let (tile, low) = (self.get(slot)?, slot.low());
        Some(tile.at(std::array::from_fn(|k| {
            ((p[k] - low[k]) / slot.cell()).clamp(0.0, CELLS as f64)
        })))
    }

    /// Puts eight finer ones in the place of one. The shape stays as it is: they go straight between the same corners.
    pub(crate) fn split(&mut self, slot: Slot) {
        let Some(tile) = self.get(slot).cloned() else { return };
        for part in slot.parts() {
            let on = std::array::from_fn::<f64, 3, _>(|k| (part.at[k] - 2 * slot.at[k]) as f64 * 0.5 * CELLS as f64);
            let all = (0..Tiles::CORNERS).map(|i| {
                let i = Tiles::corner([0; 3], i);
                tile.at(std::array::from_fn(|k| on[k] + 0.5 * i[k] as f64))
            });
            let (values, weights) = all.map(|[v, w]| (value(v, part.cell()), weight(w))).unzip();
            self.put(part, Some(Tile::new(values, Some(weights)).into()));
        }
        self.put(slot, None);
    }
}

/// This box of tiles and what touches it, counted in tiles of another size.
pub(crate) fn near(fine: i32, [low, high]: [I3; 2]) -> impl Fn(i32) -> [I3; 2] {
    let [low, high] = [low.map(|x| x - 1), high.map(|x| x + 1)];
    move |other| {
        let by = (other - fine).unsigned_abs();
        if other >= fine {
            [low.map(|x| x << by), high.map(|x| ((x + 1) << by) - 1)]
        } else {
            [low.map(|x| x >> by), high.map(|x| x >> by)]
        }
    }
}

/// Values are whole numbers of this part of a cell, so a file has them to the last digit.
pub(crate) const QUANTUM: f64 = 1.0 / 4096.0;

/// A value as a tile keeps it.
pub(crate) fn value(v: f64, cell: f64) -> f32 {
    let quantum = QUANTUM * cell;
    ((v / quantum).round() * quantum) as f32
}

/// A weight as a tile keeps it.
pub(crate) fn weight(w: f64) -> u16 {
    (w * f64::from(Tile::ALL)).round() as u16
}

/// A shape and what lies on it.
pub(crate) struct Ground {
    pub below: Arc<Below>,
    pub clay: Clay,
    /// Before the stroke cut up its coarser tiles.
    pub whole: Clay,
}

impl Ground {
    /// The box that the shape is in.
    pub fn whole(&self) -> [P3; 2] {
        self.clay.tiles().fold(self.below.whole(), |[low, high], (slot, _)| {
            let (from, size) = (slot.low(), slot.size());
            [
                std::array::from_fn(|k| low[k].min(from[k])),
                std::array::from_fn(|k| high[k].max(from[k] + size)),
            ]
        })
    }

    /// How far a place is from the surface, for a tile as fine as this. `soft` as in [`Look::distance`]: the folds between the cells of a
    /// coarser tile would show in a finer one, too.
    pub fn value(&self, look: &mut Look, p: P3, fine: i32, soft: f64) -> f64 {
        let (coarse, at) = match self.under(look, p, fine) {
            None => return look.distance(p, fine, soft),
            Some(all) => all,
        };
        if coarse >= fine || soft == 0.0 {
            return at_once(look, p, fine, at, soft);
        }
        let corner =
            |i: usize| -> P3 { std::array::from_fn(|k| p[k] + ((i >> k & 1) as f64 - 0.5) * soft * cell(coarse)) };
        let one = |p: P3| match self.under(look, p, fine) {
            Some((_, at)) => at_once(look, p, fine, at, 0.0),
            None => look.distance(p, fine, 0.0),
        };
        (0..8).map(corner).map(one).sum::<f64>() / 8.0
    }
}

impl Ground {
    /// How much brushes may do at each corner of a tile, by the mask at the nearest place of the surface. `start`: how far the corners are from
    /// that. None where nothing is masked.
    pub fn free(&self, look: &mut Look, slot: Slot, start: &[f32]) -> Option<Vec<f32>> {
        let mask = &self.clay.mask;
        if mask.is_empty() {
            return None;
        }
        let most = start.iter().fold(0f32, |most, v| most.max(v.abs()));
        let across = 3f64.sqrt() * slot.cell();
        let near = self.masked(slot.middle(), 0.87 * slot.size() + 1.5 * f64::from(most) + across);
        if let Some(same) = near.same() {
            return (same < 1.0).then(|| vec![same as f32; Tiles::CORNERS]);
        }
        let cell = slot.cell();
        let one = |i: usize| {
            // the same from each tile that has this corner
            let (p, on) = (slot.corner(i), crate::blocks::on(i));
            let slope = std::array::from_fn(|k| {
                let step = crate::blocks::STEPS[k];
                let mut beside = |high: bool| {
                    let inside = if high { on[k] + 1 < Tiles::SIDE } else { on[k] > 0 };
                    if inside {
                        return f64::from(start[if high { i + step } else { i - step }]);
                    }
                    let mut p = p;
                    p[k] += if high { cell } else { -cell };
                    self.value(look, p, slot.fine, 0.0)
                };
                (beside(true) - beside(false)) / (2.0 * cell)
            });
            self.free_by(&near, nearest(p, f64::from(start[i]), slope), across) as f32
        };
        Some((0..Tiles::CORNERS).map(one).collect())
    }

    /// The mask at most so far from a place.
    pub fn masked(&self, at: P3, far: f64) -> Masked<'_> {
        let stretch = self.clay.stretch;
        let least = stretch.into_iter().fold(f64::INFINITY, f64::min);
        self.clay
            .mask
            .near(std::array::from_fn(|k| at[k] / stretch[k]), far / least)
    }

    /// The radius of the smallest dab of this mask.
    pub fn thin(&self, masked: &Masked) -> f64 {
        masked.thin() * self.clay.stretch.into_iter().fold(f64::INFINITY, f64::min)
    }

    /// How much brushes may do at a place of the surface that faces this way, and as far around it as `cell`.
    pub fn free_by(&self, masked: &Masked, [at, out]: [P3; 2], cell: f64) -> f64 {
        let stretch = self.clay.stretch;
        let least = stretch.into_iter().fold(f64::INFINITY, f64::min);
        masked.free(
            std::array::from_fn(|k| at[k] / stretch[k]),
            std::array::from_fn(|k| out[k] * stretch[k]),
            cell / least,
        )
    }

    /// As [`Clay::found`]: most often in the tile that the last place was in.
    fn under(&self, look: &mut Look, p: P3, fine: i32) -> Option<(i32, [f64; 2])> {
        if let Some((slot, tile)) = &look.tile {
            let low = slot.low();
            let on: P3 = std::array::from_fn(|k| (p[k] - low[k]) / slot.cell());
            if on.iter().all(|x| *x > 0.0 && *x < CELLS as f64) {
                return Some((slot.fine, tile.at(on)));
            }
        }
        // most places have none near, and to look for one in every size takes longer than all else
        let slot = Slot::of(p, fine);
        if look.free.is_none_or(|(last, _)| last != slot) {
            look.free = Some((slot, !self.whole.any(&near(fine, [slot.at; 2]))));
        }
        if look.free == Some((slot, true)) {
            return None;
        }
        let (fine, at) = self.whole.found(p)?;
        let slot = Slot::of(p, fine);
        look.tile = self.whole.get(slot).map(|tile| (slot, tile.clone()));
        Some((fine, at))
    }

    /// What is at a corner of a tile that came this way.
    pub fn moved(&self, look: &mut Look, slot: Slot, p: P3, way: P3) -> f64 {
        self.value(look, add(p, way), slot.fine, (long(way) / slot.cell()).min(1.0))
    }
}

fn at_once(look: &mut Look, p: P3, fine: i32, [value, weight]: [f64; 2], soft: f64) -> f64 {
    if weight >= 1.0 {
        value
    } else {
        (1.0 - weight) * look.distance(p, fine, soft) + value
    }
}

/// The other tiles that a place on their border belongs to.
pub(crate) fn touching(p: P3, fine: i32) -> impl Iterator<Item = Slot> {
    let slot = Slot::of(p, fine);
    let on = slot.low().map(f64::to_bits);
    let on: [bool; 3] = std::array::from_fn(|k| on[k] == (p[k] + 0.0).to_bits());
    (1..8)
        .filter(move |i| (0..3).all(|k| on[k] || i >> k & 1 == 0))
        .map(move |i| slot.beside(std::array::from_fn(|k| -(i >> k & 1))))
}
