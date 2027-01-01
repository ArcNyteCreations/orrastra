// SPDX-License-Identifier: GPL-3.0-or-later
//! Tiles as rows of numbers for the card: a tree of boxes, 4 to a side, that says for any place which tile it lies in or how far the nearest
//! may be. `find` in shaders/recipe.slang reads it.
use std::sync::Arc;

use super::{I3, P3, Span, Tile, Tiles};

type Row = [f32; 4];

pub(crate) struct OnCard {
    /// First three of all (how many of the coarsest; where they begin, and how much a value changes from cell to cell; the least, the most
    /// and the same of weights), then the boxes: the coarsest beside each other, then blocks of 64. The ones without boxes in them are tiles.
    pub rows: Vec<Row>,
    /// Where the first corner is, in cells.
    pub low: I3,
}

/// The coarsest boxes, along a side at most.
const COARSE: i64 = 8;
/// Rows before the coarsest boxes.
const HEAD: usize = 3;
const SPLIT: i64 = 4;
/// Of what is in a box: some place has no tile, and some tile has weights. Of a tile the first stand for its sides ([`Making::open`]).
const GAP: u8 = 1;
const WEIGHTS: u8 = 64;
const CELLS: i64 = Tiles::CELLS as i64;

/// Where a tile is, counted from the first box; its own number; itself.
type Found<'a> = Vec<(I3, &'a I3, &'a Arc<Tile>)>;

impl Tiles {
    /// What none of them goes beyond.
    pub(crate) fn whole(&self) -> Option<Span> {
        self.pages.values().map(|page| page.span).reduce(Span::with)
    }

    /// How many cells lie between the first corner and the last, along each side.
    pub(crate) fn reach(&self) -> Option<I3> {
        let mut all = self.iter().map(|(at, _)| (at, at));
        let first = all.next()?;
        let (from, to) = all.fold(first, |(a, b), (at, _)| {
            (
                std::array::from_fn(|k| a[k].min(at[k])),
                std::array::from_fn(|k| b[k].max(at[k])),
            )
        });
        Some(std::array::from_fn(|k| (to[k] - from[k] + 1) * CELLS))
    }

    /// Never of none. `by`: how much larger lengths are on the card. `beside` are cells that places are counted from, else its own.
    pub(crate) fn on_card(&self, by: f64, beside: Option<I3>) -> OnCard {
        let by = by * self.times;
        let all: Vec<_> = self.iter().collect();
        let end = |f: fn(i64, i64) -> i64| -> I3 {
            std::array::from_fn(|k| all.iter().map(|(t, _)| t[k]).reduce(f).expect("there is a tile"))
        };
        let (from, to) = (end(i64::min), end(i64::max));
        let (mut levels, mut size) = (0, 1);
        while (0..3).any(|k| (to[k] - from[k]) / size >= COARSE) {
            (levels, size) = (levels + 1, size * SPLIT);
        }
        let count: I3 = std::array::from_fn(|k| (to[k] - from[k]) / size + 1);
        let low = from.map(|x| x * CELLS);
        let off = beside.map_or([0; 3], |at| std::array::from_fn(|k| low[k] - at[k]));
        let whole = self.whole().expect("there is a tile");
        let mut made = Making {
            of: self,
            by,
            rows: vec![
                [count[0] as f32, count[1] as f32, count[2] as f32, levels as f32],
                off.map(|x| x as f32)
                    .into_iter()
                    .chain([(whole.steep * by) as f32])
                    .collect::<Vec<_>>()
                    .try_into()
                    .expect("four"),
                [
                    (whole.low * by) as f32,
                    (whole.high * by) as f32,
                    whole.weight_steep as f32,
                    whole.weight_high as f32,
                ],
            ],
        };
        let all = all
            .iter()
            .map(|(at, tile)| (std::array::from_fn(|k| at[k] - from[k]), at, *tile));
        debug_assert_eq!(made.rows.len(), HEAD);
        made.boxes(HEAD, count, size, all.collect());
        OnCard {
            rows: made.rows,
            low: beside.unwrap_or(low),
        }
    }
}

struct Making<'a> {
    of: &'a Tiles,
    by: f64,
    rows: Vec<Row>,
}

impl Making<'_> {
    /// Boxes of `size` tiles beside each other from row `first` on, X the fastest, with these tiles in them: counted from the first box.
    /// Gives the least and the most in them, and [`GAP`] and [`WEIGHTS`].
    fn boxes(&mut self, first: usize, count: I3, size: i64, tiles: Found) -> (f32, f32, u8) {
        let many = count.iter().product::<i64>() as usize;
        let on = |i: usize| -> I3 {
            let i = i as i64;
            [i % count[0], i / count[0] % count[1], i / (count[0] * count[1])]
        };
        self.rows.resize(self.rows.len().max(first + many), [0.0; 4]);
        let mut parts: Vec<Found> = (0..many).map(|_| vec![]).collect();
        for (at, key, tile) in tiles {
            let b = at.map(|x| x / size);
            parts[((b[2] * count[1] + b[1]) * count[0] + b[0]) as usize].push((at, key, tile));
        }
        let full: Vec<I3> = (0..many).filter(|i| !parts[*i].is_empty()).map(on).collect();
        let (mut low, mut high, mut all) = (f32::INFINITY, f32::NEG_INFINITY, 0);
        for (i, part) in parts.into_iter().enumerate() {
            let at = on(i);
            let next = self.rows.len();
            if part.is_empty() {
                // from it to the nearest with something in it, or to where nobody here knows what is
                let edge = (0..3)
                    .map(|k| at[k].min(count[k] - 1 - at[k]))
                    .min()
                    .expect("three sides");
                // around the coarsest there is nothing
                let edge = if first == HEAD { f64::INFINITY } else { edge as f64 };
                let apart = |b: &I3| {
                    let far: P3 = std::array::from_fn(|k| ((b[k] - at[k]).abs() - 1).max(0) as f64);
                    far.iter().map(|x| x * x).sum::<f64>().sqrt()
                };
                let clear = full.iter().map(apart).fold(edge, f64::min) * (size * CELLS) as f64;
                self.rows[first + i] = [0.0, 0.0, -1.0, clear as f32];
                all |= GAP;
                continue;
            }
            let (a, b, more) = if size == 1 {
                let (_, key, tile) = part[0];
                self.tile(tile);
                let [a, b] = [tile.span.low, tile.span.high].map(|x| (x * self.by) as f32);
                let weights = if tile.weights.is_some() { WEIGHTS } else { 0 };
                (a, b, self.open(key) | weights)
            } else {
                let to = |k: usize, t: I3| t[k] - at[k] * size;
                let inside = part
                    .into_iter()
                    .map(|(t, key, tile)| (std::array::from_fn(|k| to(k, t)), key, tile));
                let made = self.boxes(next, [SPLIT; 3], size / SPLIT, inside.collect());
                all |= made.2;
                made
            };
            (low, high) = (low.min(a), high.max(b));
            all |= more & WEIGHTS;
            self.rows[first + i] = [a, b, next as f32, f32::from(more)];
        }
        (low, high, all)
    }

    /// Through which sides of a tile a place comes to where there is none, straight or past its edge: a bit for each, low X first.
    fn open(&self, key: &I3) -> u8 {
        let lacks = |k: usize, by: i64| {
            (0..9).any(|i| {
                let mut at = *key;
                at[k] += by;
                at[(k + 1) % 3] += i % 3 - 1;
                at[(k + 2) % 3] += i / 3 - 1;
                self.of.get(at).is_none()
            })
        };
        let all = (0..3).flat_map(|k| [(k, -1), (k, 1)]).enumerate();
        all.map(|(bit, (k, by))| u8::from(lacks(k, by)) << bit).sum()
    }

    /// Its corners, two in a number: parts of the way from its least to its most. Behind them its weights, if it has any.
    fn tile(&mut self, tile: &Tile) {
        let (low, wide) = (tile.span.low, (tile.span.high - tile.span.low).max(1e-300));
        let part = |x: &f32| ((f64::from(*x) - low) / wide * 65535.0).round() as u16;
        let mut put = |all: &[u16]| {
            self.rows.extend(all.chunks(8).map(|row| -> Row {
                std::array::from_fn(|i| f32::from_bits(u32::from(row[2 * i]) | u32::from(row[2 * i + 1]) << 16))
            }));
        };
        put(&tile.corners.iter().map(part).collect::<Vec<_>>());
        tile.weights.iter().for_each(|weights| put(weights));
    }
}
