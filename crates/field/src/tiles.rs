// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::HashMap;

type P3 = [f64; 3];
type I3 = [i64; 3];

/// Distances kept in tiles, only where the surface is near: what a filter worked out, which no formula describes. Between its
/// corners a tile goes straight from one to the next.
#[derive(Clone, Default, PartialEq)]
pub struct Tiles {
    /// From one corner to the next.
    pub cell: f64,
    all: HashMap<I3, Tile>,
    /// Where they stop on their way, as a sharp crease.
    pub ends: Option<Box<Tiles>>,
}

#[derive(Clone, Debug, PartialEq)]
struct Tile {
    corners: Box<[f32]>,
    low: f64,
    high: f64,
    /// How much it can change from one cell to the next.
    steep: f64,
}

impl Tile {
    /// The value at a place counted in cells from its first corner.
    fn at(&self, p: P3) -> f64 {
        const S: usize = Tiles::SIDE;
        let first = p.map(|x| (x as usize).min(Tiles::CELLS - 1));
        let part: P3 = std::array::from_fn(|k| p[k] - first[k] as f64);
        let from = (first[0] * S + first[1]) * S + first[2];
        let mix = |i: usize, step: usize, by: f64, of: &dyn Fn(usize) -> f64| of(i) * (1.0 - by) + of(i + step) * by;
        mix(from, S * S, part[0], &|i| {
            mix(i, S, part[1], &|i| mix(i, 1, part[2], &|i| f64::from(self.corners[i])))
        })
    }
}

/// There can be millions of numbers in it, so it says how many tiles and a sum of them.
impl std::fmt::Debug for Tiles {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let mix = |sum: u64, x: u64| (sum ^ x).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29);
        let sums = self.all.iter().map(|(at, tile)| {
            let sum = at.iter().fold(0, |sum, x| mix(sum, *x as u64));
            tile.corners.iter().fold(sum, |sum, x| mix(sum, x.to_bits().into()))
        });
        let sum = sums.fold(0u64, u64::wrapping_add);
        let (cell, many, ends) = (self.cell, self.all.len(), &self.ends);
        write!(
            f,
            "Tiles {{ cell: {cell}, {many} tiles of sum {sum:x}, ends: {ends:?} }}"
        )
    }
}

impl Tiles {
    /// Corners along a side. Two tiles beside each other share theirs.
    pub const SIDE: usize = 8;
    pub const CELLS: usize = Tiles::SIDE - 1;
    pub const CORNERS: usize = Tiles::SIDE * Tiles::SIDE * Tiles::SIDE;

    pub fn new(cell: f64) -> Tiles {
        Tiles {
            cell,
            ..Tiles::default()
        }
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    pub fn has(&self, tile: I3) -> bool {
        self.all.contains_key(&tile)
    }

    pub fn corners(&self, tile: I3) -> Option<&[f32]> {
        self.all.get(&tile).map(|t| &*t.corners)
    }

    /// Where a corner of a tile is, counted in cells.
    pub fn corner(tile: I3, i: usize) -> I3 {
        let on = [
            i / (Tiles::SIDE * Tiles::SIDE),
            i / Tiles::SIDE % Tiles::SIDE,
            i % Tiles::SIDE,
        ];
        std::array::from_fn(|k| tile[k] * Tiles::CELLS as i64 + on[k] as i64)
    }

    /// Z the fastest.
    pub fn set(&mut self, tile: I3, corners: Vec<f32>) {
        assert_eq!(corners.len(), Tiles::CORNERS);
        const S: usize = Tiles::SIDE;
        let end = |f: fn(f32, f32) -> f32| f64::from(corners.iter().copied().reduce(f).expect("it has corners"));
        let (low, high) = (end(f32::min), end(f32::max));
        // the most along the four edges of a cell that go one way, for each way
        let steps = [S * S, S, 1];
        let mut steep = 0f64;
        for i in 0..Tiles::CORNERS {
            let on = [i / (S * S), i / S % S, i % S];
            if on.contains(&Tiles::CELLS) {
                continue;
            }
            let cell = (0..3).map(|k| {
                let [a, b] = [steps[(k + 1) % 3], steps[(k + 2) % 3]];
                let edge = |i: usize| (f64::from(corners[i + steps[k]]) - f64::from(corners[i])).abs();
                [0, a, b, a + b].map(|by| edge(i + by)).into_iter().fold(0.0, f64::max)
            });
            steep = steep.max(cell.map(|x| x * x).sum());
        }
        let (corners, steep) = (corners.into(), steep.sqrt() * (1.0 + 1e-9));
        self.all.insert(
            tile,
            Tile {
                corners,
                low,
                high,
                steep,
            },
        );
    }

    pub(crate) fn bounds(&self) -> [P3; 2] {
        let size = self.cell * Tiles::CELLS as f64;
        let end = |by: i64, f: fn(f64, f64) -> f64, none: f64| {
            let all = self.all.keys().map(|t| t.map(|x| (x + by) as f64 * size));
            all.fold([none; 3], |a, t| std::array::from_fn(|k| f(a[k], t[k])))
        };
        [end(0, f64::min, f64::INFINITY), end(1, f64::max, f64::NEG_INFINITY)]
    }

    /// The least and the most of the tiles that a ball touches, and whether part of it is outside of them all.
    fn around(&self, p: P3, d: f64) -> (Option<[f64; 2]>, bool) {
        let on = p.map(|x| x / self.cell);
        let far = d / self.cell;
        let size = Tiles::CELLS as f64;
        let [low, high] = [-far, far].map(|by| on.map(|x| ((x + by) / size).floor() as i64));
        let many: f64 = (0..3).map(|k| (high[k] - low[k] + 1) as f64).product();
        let (mut all, mut gap) = (None, false);
        let mut take = |i: &I3, tile: &Tile| {
            // the place in the tile that is nearest to the middle of the ball: from there it is no farther to any other
            let v = tile.at(std::array::from_fn(|k| (on[k] - i[k] as f64 * size).clamp(0.0, size)));
            let by = tile.steep * far;
            let [a, b] = all.unwrap_or([f64::INFINITY, f64::NEG_INFINITY]);
            all = Some([a.min((v - by).max(tile.low)), b.max((v + by).min(tile.high))]);
        };
        if many > self.all.len() as f64 {
            self.all.iter().for_each(|(i, tile)| take(i, tile));
            return (all, true);
        }
        for x in low[0]..=high[0] {
            for y in low[1]..=high[1] {
                for z in low[2]..=high[2] {
                    match self.all.get(&[x, y, z]) {
                        Some(tile) => take(&[x, y, z], tile),
                        None => gap = true,
                    }
                }
            }
        }
        (all, gap)
    }
}

/// What tiles do to the shape where there are any.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Within {
    /// They fill something in.
    Add,
    /// They take something off.
    Cut,
    /// They are the shape.
    Instead,
    /// They are added to its distances.
    Shift,
}

impl Within {
    /// The least and the most of a shape at most `d` away from `p`, with the tiles.
    pub(crate) fn join(self, tiles: &Tiles, p: P3, d: f64, [low, high]: [f64; 2]) -> [f64; 2] {
        let (Some(mut own), gap) = tiles.around(p, d) else {
            return [low, high];
        };
        if let Some(ends) = &tiles.ends
            && let (Some(end), open) = ends.around(p, d)
        {
            own = match self {
                // where there are no ends it goes on
                Within::Add => [own[0].max(if open { own[0] } else { end[0] }), own[1].max(end[1])],
                _ => [own[0].min(end[0]), own[1].min(if open { own[1] } else { end[1] })],
            };
        }
        let new = match self {
            Within::Add => [low.min(own[0]), high.min(own[1])],
            Within::Cut => [low.max(own[0]), high.max(own[1])],
            Within::Instead => own,
            Within::Shift => [low + own[0], high + own[1]],
        };
        if gap { [low.min(new[0]), high.max(new[1])] } else { new }
    }
}
