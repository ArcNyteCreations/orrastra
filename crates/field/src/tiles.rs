// SPDX-License-Identifier: GPL-3.0-or-later
use std::sync::Arc;

use rustc_hash::FxHashMap;

mod on_card;

type P3 = [f64; 3];
type I3 = [i64; 3];

/// Distances kept in tiles, only where the surface is near: what a filter or a brush worked out, which no formula describes.
/// Between its corners a tile goes straight from one to the next. A copy shares all tiles, and a changed copy those that stayed.
#[derive(Clone)]
pub struct Tiles {
    /// From one corner to the next.
    pub cell: f64,
    /// The cells lie in a space that is so many times as long along each axis as the shape's: what is thin there can have cells as
    /// fine across it as it needs, and no more along it.
    pub stretch: P3,
    /// What a value is multiplied with to be one of the shape's.
    pub times: f64,
    pages: FxHashMap<I3, Arc<Page>>,
    /// The first and last tile there was, along each axis.
    around: Option<[I3; 2]>,
    /// Where they stop on their way, as a sharp crease.
    pub ends: Option<Box<Tiles>>,
}

/// Tiles side by side, so many each way: a changed copy of millions has to copy only a few of these.
const PAGE: i64 = 8;

#[derive(Clone)]
struct Page {
    tiles: Box<[Option<Arc<Tile>>]>,
    many: usize,
    span: Span,
    /// Stands for all that is in it.
    sum: u64,
}

pub struct Tile {
    corners: Box<[f32]>,
    /// For [`Within::Blend`]: how much of the shape below each corner takes the place of, [`Tile::ALL`] for all. None: nothing.
    weights: Option<Box<[u16]>>,
    span: Span,
    sum: u64,
}

/// What a tile, or many of them, can't go beyond.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub low: f64,
    pub high: f64,
    /// The most the value changes from one cell to the next, whichever way one goes.
    pub steep: f64,
    /// The same of the weights, from 0 to 1.
    pub weight_low: f64,
    pub weight_high: f64,
    pub weight_steep: f64,
}

impl Span {
    fn with(self, other: Span) -> Span {
        Span {
            low: self.low.min(other.low),
            high: self.high.max(other.high),
            steep: self.steep.max(other.steep),
            weight_low: self.weight_low.min(other.weight_low),
            weight_high: self.weight_high.max(other.weight_high),
            weight_steep: self.weight_steep.max(other.weight_steep),
        }
    }

    /// Of a tile that has this value and weight at one of its places, all that is at most so many cells from there.
    fn near(self, [value, weight]: [f64; 2], far: f64) -> Span {
        let (by, weight_by) = (self.steep * far, self.weight_steep * far);
        Span {
            low: (value - by).max(self.low),
            high: (value + by).min(self.high),
            weight_low: (weight - weight_by).max(self.weight_low),
            weight_high: (weight + weight_by).min(self.weight_high),
            ..self
        }
    }
}

fn mix(sum: u64, x: u64) -> u64 {
    (sum ^ x).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29)
}

/// The least, the most, and the most that it can change from one cell to the next.
fn ends(of: impl Fn(usize) -> f64) -> [f64; 3] {
    const S: usize = Tiles::SIDE;
    const STEPS: [usize; 3] = [S * S, S, 1];
    let all: [f64; Tiles::CORNERS] = std::array::from_fn(of);
    let (mut low, mut high, mut steep) = (f64::INFINITY, f64::NEG_INFINITY, 0f64);
    for (i, v) in all.iter().enumerate() {
        (low, high) = (low.min(*v), high.max(*v));
        if [i / (S * S), i / S % S, i % S].contains(&Tiles::CELLS) {
            continue;
        }
        // the most along the four edges of a cell that go one way, for each way
        let cell = (0..3).map(|k| {
            let [a, b] = [STEPS[(k + 1) % 3], STEPS[(k + 2) % 3]];
            let edge = |i: usize| (all[i + STEPS[k]] - all[i]).abs();
            [0, a, b, a + b].map(|by| edge(i + by)).into_iter().fold(0.0, f64::max)
        });
        steep = steep.max(cell.map(|x| x * x).sum());
    }
    [low, high, steep.sqrt() * (1.0 + 1e-9)]
}

/// What is in a tile that holds nothing: farther than anything is.
const HOLE: f64 = 1e30;

impl Tile {
    /// One of [`Within::Laid`] where the shape stays itself.
    pub fn hole() -> Tile {
        Tile::new(vec![HOLE as f32; Tiles::CORNERS], None)
    }

    /// The weight at which nothing is left of the shape below.
    pub const ALL: u16 = u16::MAX;

    /// Z the fastest.
    pub fn new(corners: Vec<f32>, weights: Option<Vec<u16>>) -> Tile {
        assert_eq!(corners.len(), Tiles::CORNERS);
        let weights = weights.filter(|all| all.iter().any(|w| *w > 0));
        assert!(weights.as_ref().is_none_or(|w| w.len() == Tiles::CORNERS));
        let [low, high, steep] = ends(|i| f64::from(corners[i]));
        let of_weights = weights
            .as_ref()
            .map(|w| ends(|i| f64::from(w[i]) / f64::from(Tile::ALL)));
        let [weight_low, weight_high, weight_steep] = of_weights.unwrap_or_default();
        let sum = corners.iter().fold(1, |sum, x| mix(sum, x.to_bits().into()));
        let sum = weights.iter().flatten().fold(sum, |sum, w| mix(sum, (*w).into()));
        Tile {
            corners: corners.into(),
            weights: weights.map(Into::into),
            span: Span {
                low,
                high,
                steep,
                weight_low,
                weight_high,
                weight_steep,
            },
            sum,
        }
    }

    pub fn corners(&self) -> &[f32] {
        &self.corners
    }

    pub fn weights(&self) -> Option<&[u16]> {
        self.weights.as_deref()
    }

    pub fn span(&self) -> Span {
        self.span
    }

    /// The value and the weight at a place counted in cells from its first corner.
    pub fn at(&self, p: P3) -> [f64; 2] {
        const S: usize = Tiles::SIDE;
        let first = p.map(|x| (x as usize).min(Tiles::CELLS - 1));
        let part: P3 = std::array::from_fn(|k| p[k] - first[k] as f64);
        let from = (first[0] * S + first[1]) * S + first[2];
        let between = |of: &dyn Fn(usize) -> f64| {
            let mix =
                |i: usize, step: usize, by: f64, of: &dyn Fn(usize) -> f64| of(i) * (1.0 - by) + of(i + step) * by;
            mix(from, S * S, part[0], &|i| {
                mix(i, S, part[1], &|i| mix(i, 1, part[2], of))
            })
        };
        let weight = self
            .weights
            .as_ref()
            .map(|w| between(&|i| f64::from(w[i]) / f64::from(Tile::ALL)));
        [between(&|i| f64::from(self.corners[i])), weight.unwrap_or_default()]
    }
}

impl PartialEq for Tile {
    fn eq(&self, other: &Tile) -> bool {
        self.sum == other.sum && self.corners == other.corners && self.weights == other.weights
    }
}

impl Page {
    fn new() -> Page {
        Page {
            tiles: vec![None; (PAGE * PAGE * PAGE) as usize].into(),
            many: 0,
            span: Page::NOTHING,
            sum: 0,
        }
    }

    const NOTHING: Span = Span {
        low: f64::INFINITY,
        high: f64::NEG_INFINITY,
        steep: 0.0,
        weight_low: 1.0,
        weight_high: 0.0,
        weight_steep: 0.0,
    };

    fn put(&mut self, i: usize, tile: Option<Arc<Tile>>) {
        // the place goes in twice: once would only change a few low digits before all are added up
        let named = |tile: &Arc<Tile>| mix(mix(i as u64, tile.sum), i as u64);
        let new = tile.as_ref().map(|t| (t.span, named(t)));
        let old = std::mem::replace(&mut self.tiles[i], tile);
        if let Some(old) = old {
            self.many -= 1;
            self.sum = self.sum.wrapping_sub(named(&old));
            self.span = self
                .tiles
                .iter()
                .flatten()
                .fold(Page::NOTHING, |all, t| all.with(t.span));
        }
        if let Some((span, sum)) = new {
            self.many += 1;
            self.sum = self.sum.wrapping_add(sum);
            self.span = self.span.with(span);
        }
    }
}

impl PartialEq for Tiles {
    fn eq(&self, other: &Tiles) -> bool {
        let same = |a: &Arc<Page>, b: &Arc<Page>| {
            Arc::ptr_eq(a, b) || a.sum == b.sum && a.many == b.many && a.tiles == b.tiles
        };
        [self.cell, self.times] == [other.cell, other.times]
            && self.stretch == other.stretch
            && self.pages.len() == other.pages.len()
            && self
                .pages
                .iter()
                .all(|(at, a)| other.pages.get(at).is_some_and(|b| same(a, b)))
            && self.ends == other.ends
    }
}

/// There can be millions of numbers in it, so it says how many tiles and a sum of them.
impl std::fmt::Debug for Tiles {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let sums = self
            .pages
            .iter()
            .map(|(at, page)| at.iter().fold(page.sum, |sum, x| mix(sum, *x as u64)));
        let sum = sums.fold(0u64, u64::wrapping_add);
        let (cell, many, ends) = (self.cell, self.many(), &self.ends);
        write!(f, "Tiles {{ cell: {cell}, {many} tiles of sum {sum:x}, ends: {ends:?}")?;
        if self.stretch != [1.0; 3] || self.times != 1.0 {
            write!(f, ", stretch: {:?}, times: {}", self.stretch, self.times)?;
        }
        write!(f, " }}")
    }
}

/// The page a tile is in, and its place there.
fn page_of(tile: I3) -> (I3, usize) {
    let [x, y, z] = tile.map(|x| x.rem_euclid(PAGE));
    (tile.map(|x| x.div_euclid(PAGE)), ((x * PAGE + y) * PAGE + z) as usize)
}

/// The other way round.
fn tile_in(page: I3, i: usize) -> I3 {
    let i = i as i64;
    let on = [i / (PAGE * PAGE), i / PAGE % PAGE, i % PAGE];
    std::array::from_fn(|k| page[k] * PAGE + on[k])
}

impl Tiles {
    /// Corners along a side. Two tiles beside each other share theirs.
    pub const SIDE: usize = 8;
    pub const CELLS: usize = Tiles::SIDE - 1;
    pub const CORNERS: usize = Tiles::SIDE * Tiles::SIDE * Tiles::SIDE;

    pub fn new(cell: f64) -> Tiles {
        Tiles {
            cell,
            stretch: [1.0; 3],
            times: 1.0,
            pages: FxHashMap::default(),
            around: None,
            ends: None,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.pages.is_empty()
    }

    pub fn many(&self) -> usize {
        self.pages.values().map(|p| p.many).sum()
    }

    /// How many of its tiles are not the very same as another's.
    pub fn apart(&self, other: &Tiles) -> usize {
        let of = |(at, page): (&I3, &Arc<Page>)| match other.pages.get(at) {
            Some(old) if Arc::ptr_eq(old, page) => 0,
            Some(old) => {
                let same = |(new, old): &(&Option<Arc<Tile>>, &Option<Arc<Tile>>)| match (new, old) {
                    (Some(new), Some(old)) => Arc::ptr_eq(new, old),
                    _ => false,
                };
                page.many - page.tiles.iter().zip(&old.tiles).filter(same).count()
            }
            None => page.many,
        };
        self.pages.iter().map(of).sum()
    }

    /// Boxes around all places where these give another value than the others, in the shape's space.
    pub fn unlike(&self, other: &Tiles) -> Vec<[P3; 2]> {
        let same = |of: &Tiles| (of.cell, of.times, of.stretch);
        if same(self) != same(other) {
            return [self, other].into_iter().flat_map(Tiles::boxes).collect();
        }
        let mut all = match (&self.ends, &other.ends) {
            (None, None) => vec![],
            (Some(a), Some(b)) => a.unlike(b),
            (Some(one), None) | (None, Some(one)) => one.boxes(),
        };
        let nothing = Page::new();
        let gone = other.pages.keys().filter(|at| !self.pages.contains_key(*at));
        for at in self.pages.keys().chain(gone) {
            let [a, b] = [self, other].map(|of| of.pages.get(at));
            if a.zip(b).is_some_and(|(a, b)| Arc::ptr_eq(a, b)) {
                continue;
            }
            let [a, b] = [a, b].map(|page| page.map_or(&nothing, |page| page));
            let is_same = |a: &Option<Arc<Tile>>, b: &Option<Arc<Tile>>| match (a, b) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b) || a == b,
                (a, b) => a.is_none() && b.is_none(),
            };
            let pairs = a.tiles.iter().zip(&b.tiles).enumerate();
            let unlike = pairs.filter(|(_, (a, b))| !is_same(a, b));
            all.extend(unlike.map(|(i, _)| self.box_of(tile_in(*at, i))));
        }
        all
    }

    fn boxes(&self) -> Vec<[P3; 2]> {
        let ends = self.ends.iter().flat_map(|ends| ends.boxes());
        self.iter().map(|(at, _)| self.box_of(at)).chain(ends).collect()
    }

    fn box_of(&self, tile: I3) -> [P3; 2] {
        let size = self.stretch.map(|s| self.cell * Tiles::CELLS as f64 / s);
        [0, 1].map(|end| std::array::from_fn(|k| (tile[k] + end) as f64 * size[k]))
    }

    pub fn get(&self, tile: I3) -> Option<&Arc<Tile>> {
        let (page, i) = page_of(tile);
        self.pages.get(&page)?.tiles[i].as_ref()
    }

    /// Whether there is one from the first to the second of these, along each axis.
    pub fn any(&self, low: I3, high: I3) -> bool {
        let [first, last] = [low, high].map(|t| t.map(|x| x.div_euclid(PAGE)));
        let of_page = |at: &I3, page: &Page| {
            let from: I3 = std::array::from_fn(|k| (low[k] - at[k] * PAGE).max(0));
            let to: I3 = std::array::from_fn(|k| (high[k] - at[k] * PAGE).min(PAGE - 1));
            let row = |x: i64, y: i64| {
                let at = |z: i64| ((x * PAGE + y) * PAGE + z) as usize;
                page.tiles[at(from[2])..=at(to[2])].iter().any(Option::is_some)
            };
            (from[0]..=to[0]).any(|x| (from[1]..=to[1]).any(|y| row(x, y)))
        };
        let many: f64 = (0..3).map(|k| last[k] as f64 - first[k] as f64 + 1.0).product();
        if many > self.pages.len() as f64 {
            let near = |at: &I3| (0..3).all(|k| first[k] <= at[k] && at[k] <= last[k]);
            return self.pages.iter().any(|(at, page)| near(at) && of_page(at, page));
        }
        (first[0]..=last[0]).any(|x| {
            (first[1]..=last[1]).any(|y| {
                (first[2]..=last[2]).any(|z| {
                    let at = [x, y, z];
                    self.pages.get(&at).is_some_and(|page| of_page(&at, page))
                })
            })
        })
    }

    /// All there are, in no order.
    pub fn iter(&self) -> impl Iterator<Item = (I3, &Arc<Tile>)> {
        self.pages.iter().flat_map(|(page, all)| {
            let some = all.tiles.iter().enumerate();
            some.filter_map(move |(i, t)| Some((tile_in(*page, i), t.as_ref()?)))
        })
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
        self.put(tile, Some(Tile::new(corners, None).into()));
    }

    /// None takes it away.
    pub fn put(&mut self, tile: I3, new: Option<Arc<Tile>>) {
        let (at, i) = page_of(tile);
        if new.is_some() {
            let [low, high] = self.around.unwrap_or([tile; 2]);
            self.around = Some([
                std::array::from_fn(|k| low[k].min(tile[k])),
                std::array::from_fn(|k| high[k].max(tile[k])),
            ]);
        } else if self.get(tile).is_none() {
            return;
        }
        let page = Arc::make_mut(self.pages.entry(at).or_insert_with(|| Arc::new(Page::new())));
        let gone = new.is_none();
        page.put(i, new);
        if page.many == 0 {
            self.pages.remove(&at);
        }
        let on_rim = |[low, high]: [I3; 2]| (0..3).any(|k| tile[k] == low[k] || tile[k] == high[k]);
        if gone && self.around.is_some_and(on_rim) {
            let round = |all: Option<[I3; 2]>, (at, _): (I3, _)| {
                let [low, high] = all.unwrap_or([at; 2]);
                let (low, high) = (|k: usize| low[k].min(at[k]), |k: usize| high[k].max(at[k]));
                Some([std::array::from_fn(low), std::array::from_fn(high)])
            };
            self.around = self.iter().fold(None, round);
        }
    }

    pub(crate) fn bounds(&self) -> [P3; 2] {
        let size = self.stretch.map(|s| self.cell * Tiles::CELLS as f64 / s);
        match self.around {
            None => [[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]],
            Some([low, high]) => [
                std::array::from_fn(|k| low[k] as f64 * size[k]),
                std::array::from_fn(|k| (high[k] + 1) as f64 * size[k]),
            ],
        }
    }

    /// What the tiles that a ball touches can't go beyond there, and whether part of it is outside of them all.
    fn around(&self, p: P3, d: f64) -> (Option<Span>, bool) {
        let (all, gap) = self.held(p, d);
        let times = self.times;
        let whole = |span: Span| Span {
            low: span.low * times,
            high: span.high * times,
            steep: span.steep * times,
            ..span
        };
        (all.map(whole), gap)
    }

    /// The same as their numbers are.
    fn held(&self, p: P3, d: f64) -> (Option<Span>, bool) {
        let on: P3 = std::array::from_fn(|k| p[k] * self.stretch[k] / self.cell);
        let by = self.stretch.map(|s| d * s / self.cell);
        // in cells, whichever way
        let far = by.into_iter().fold(0.0, f64::max);
        let size = Tiles::CELLS as f64;
        let [low, high] =
            [-1.0, 1.0].map(|to| -> I3 { std::array::from_fn(|k| ((on[k] + to * by[k]) / size).floor() as i64) });
        let many = |low: I3, high: I3| (0..3).map(|k| high[k] as f64 - low[k] as f64 + 1.0).product::<f64>();
        let (mut all, mut gap) = (None::<Span>, false);
        let mut take = |span: Span| all = Some(all.map_or(span, |all| all.with(span)));
        let on_tile = |k: usize, x: i64| (on[k] - x as f64 * size).clamp(0.0, size);
        // the place in the tile that is nearest to the middle of the ball: from there it is no farther to any other
        let near = |i: I3, tile: &Tile| tile.span.near(tile.at(std::array::from_fn(|k| on_tile(k, i[k]))), far);
        // when there are fewer than places to look at, those there are
        if self.pages.len() <= 2 && many(low, high) > (2 * self.many()) as f64 {
            let some = self
                .iter()
                .filter(|(i, _)| (0..3).all(|k| low[k] <= i[k] && i[k] <= high[k]));
            some.for_each(|(i, tile)| take(near(i, tile)));
            return (all, true);
        }
        // a few one by one, more of them by their pages
        if many(low, high) > PAGE.pow(3) as f64 {
            let [low, high] = [low, high].map(|t| t.map(|x| x.div_euclid(PAGE)));
            if many(low, high) > self.pages.len() as f64 {
                let here = |at: &I3| (0..3).all(|k| low[k] <= at[k] && at[k] <= high[k]);
                let some = self.pages.iter().filter(|(at, _)| here(at));
                some.for_each(|(_, page)| take(page.span));
                return (all, true);
            }
            for x in low[0]..=high[0] {
                for y in low[1]..=high[1] {
                    for z in low[2]..=high[2] {
                        let page = self.pages.get(&[x, y, z]);
                        gap |= page.is_none_or(|page| page.many < page.tiles.len());
                        page.iter().for_each(|page| take(page.span));
                    }
                }
            }
            return (all, gap);
        }
        for x in low[0]..=high[0] {
            for y in low[1]..=high[1] {
                for z in low[2]..=high[2] {
                    let i = [x, y, z];
                    let Some(tile) = self.get(i) else {
                        gap = true;
                        continue;
                    };
                    take(near(i, tile));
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
    /// They are added to what their weights leave of its distances: at 0 to all of them, and at 1 they are the shape. Several
    /// one after the other have cells of unlike sizes, never two in the same place, and agree where they meet. Where they end
    /// away from the surface the value may jump, but never from one side of it to the other.
    Blend,
    /// They stand for the shape in all the room there is, for a card that gets through them more quickly: fine ones along the surface, and
    /// where there are none, those in `ends`, whose cells are as large as a fine tile and which fill a box. In a tile of [`Tile::hole`] the shape stays itself.
    Laid,
}

impl Within {
    /// The least and the most of a shape at most `d` away from `p`, with the tiles.
    pub(crate) fn join(self, tiles: &Tiles, p: P3, d: f64, [low, high]: [f64; 2]) -> [f64; 2] {
        if self == Within::Laid {
            let (fine, gap) = tiles.around(p, d);
            let is_hole = |x: f64| x > HOLE / 2.0;
            let hole = fine.is_some_and(|f| is_hole(f.high));
            let (coarse, open) = match &tiles.ends {
                Some(ends) if gap => ends.around(p, d),
                _ => (None, gap),
            };
            let parts = [fine.filter(|f| !is_hole(f.low)), coarse].into_iter().flatten();
            let parts = parts.map(|s| [s.low, if is_hole(s.high) { s.low } else { s.high }]);
            return parts
                .chain((hole || open).then_some([low, high]))
                .reduce(|a, b| [a[0].min(b[0]), a[1].max(b[1])])
                .unwrap_or([low, high]);
        }
        let (Some(span), gap) = tiles.around(p, d) else {
            return [low, high];
        };
        let mut own = [span.low, span.high];
        if let Some(ends) = &tiles.ends
            && let (Some(end), open) = ends.around(p, d)
        {
            let end = [end.low, end.high];
            own = match self {
                // where there are no ends it goes on
                Within::Add => [own[0].max(if open { own[0] } else { end[0] }), own[1].max(end[1])],
                _ => [own[0].min(end[0]), own[1].min(if open { own[1] } else { end[1] })],
            };
        }
        let new = match self {
            Within::Add => [low.min(own[0]), high.min(own[1])],
            Within::Cut => [low.max(own[0]), high.max(own[1])],
            Within::Instead | Within::Laid => own,
            Within::Shift => [low + own[0], high + own[1]],
            Within::Blend => {
                // nothing is left of a shape that is farther away than any number
                let left = |weight: f64, v: f64| if weight >= 1.0 { 0.0 } else { (1.0 - weight) * v };
                let ends = [span.weight_low, span.weight_high];
                let [a, b] = ends.map(|w| [left(w, low), left(w, high)]);
                [a[0].min(b[0]) + own[0], a[1].max(b[1]) + own[1]]
            }
        };
        if gap { [low.min(new[0]), high.max(new[1])] } else { new }
    }
}
