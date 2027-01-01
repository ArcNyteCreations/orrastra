// SPDX-License-Identifier: GPL-3.0-or-later
//! What paint lies on a surface, in one row of words that formulas read, here and on the card alike.

use std::any::Any;
use std::sync::Arc;

use half::f16;

/// Words that only ever become more, in pages: two that began as one share all pages but the last ones, so whoever has the one gets the
/// other by little.
#[derive(Clone, Debug, Default)]
pub struct Words(Vec<Arc<Vec<u32>>>);

impl Words {
    const PAGE: usize = 1 << 14;

    pub fn many(&self) -> usize {
        self.0
            .last()
            .map_or(0, |last| (self.0.len() - 1) * Self::PAGE + last.len())
    }

    /// Puts these behind what is there, and says where the first one is.
    pub fn push(&mut self, mut words: &[u32]) -> usize {
        let at = self.many();
        while !words.is_empty() {
            if self.0.last().is_none_or(|last| last.len() == Self::PAGE) {
                self.0.push(Arc::new(Vec::with_capacity(Self::PAGE)));
            }
            let last = Arc::make_mut(self.0.last_mut().expect("there is one"));
            let (now, rest) = words.split_at(words.len().min(Self::PAGE - last.len()));
            last.extend_from_slice(now);
            words = rest;
        }
        at
    }
}

/// For each place of a surface how much of each channel lies there. `paint` lays it, this only reads it.
///
/// The words: where the cube around all of it begins (3) and how long it is, which channels have three numbers, and the first node. A
/// node is 0 for nothing; the place of eight more, those of its eighths, X the fastest; or with [`Coat::TILES`] the place of its tiles:
/// one for each side a surface can face (+X, -X, +Y and so on, 0 for none), then for each 16 corners which of them are there, and in
/// the upper half how many are before them. A tile is which channels it has, and for each corner that is there the numbers of each
/// channel times how much of it lies there, and that, as halves.
#[derive(Debug)]
pub struct Coat {
    head: [u32; Coat::HEAD],
    words: Words,
    /// What is still to be laid, when this only stands for it.
    awaits: Option<Arc<dyn Any + Send + Sync>>,
}

impl Coat {
    pub const TILES: u32 = 1 << 31;
    /// Cells along each side of a tile.
    pub const CELLS: usize = 8;
    pub const SIDE: usize = Self::CELLS + 1;
    pub const CORNERS: usize = Self::SIDE * Self::SIDE * Self::SIDE;
    /// Words that say which corners are there.
    pub const MASKS: usize = Self::CORNERS.div_ceil(16);
    /// Words before the first node.
    pub const HEAD: usize = 6;

    /// Of words as they are described above: whoever makes them keeps to that.
    pub fn new(head: [u32; Coat::HEAD], words: Words) -> Coat {
        Coat {
            head,
            words,
            awaits: None,
        }
    }

    /// Stands in formulas for what is laid once it is known on which surface: see [`crate::Formula::laid`]. Until then nothing lies there.
    pub fn awaiting(what: Arc<dyn Any + Send + Sync>) -> Coat {
        Coat {
            head: [0; Coat::HEAD],
            words: Words::default(),
            awaits: Some(what),
        }
    }

    pub fn awaits(&self) -> Option<&Arc<dyn Any + Send + Sync>> {
        self.awaits.as_ref()
    }

    pub fn many(&self) -> usize {
        Self::HEAD + self.words.many()
    }

    /// Whether it is another state of the same coat, so that [`Coat::unlike`] is less than all of it.
    pub fn goes_on(&self, old: &Coat) -> bool {
        let first = [self, old].map(|coat| coat.words.0.first());
        matches!(first, [Some(a), Some(b)] if Arc::ptr_eq(a, b))
    }

    /// The words that are other ones than in `old`, each run with the place of its first.
    pub fn unlike(&self, old: Option<&Coat>) -> Vec<(usize, &[u32])> {
        let pages = self.words.0.iter().enumerate().filter(|(i, page)| {
            let there = old.and_then(|old| old.words.0.get(*i));
            there.is_none_or(|there| !Arc::ptr_eq(there, page))
        });
        let pages = pages.map(|(i, page)| (Self::HEAD + i * Words::PAGE, &page[..]));
        std::iter::once((0, &self.head[..])).chain(pages).collect()
    }

    fn word(&self, at: usize) -> u32 {
        match at.checked_sub(Self::HEAD) {
            None => self.head[at],
            Some(at) => self.words.0[at / Words::PAGE][at % Words::PAGE],
        }
    }

    fn number(&self, at: usize) -> f32 {
        f32::from_bits(self.head[at])
    }

    /// What lies of a channel at a place that faces this way: its numbers, and last how much of it.
    pub fn at(&self, channel: u32, at: [f32; 3], out: [f32; 3]) -> [f32; 4] {
        let size = self.number(3);
        // from 0 to 1 in the cube at hand
        let mut inside: [f32; 3] = std::array::from_fn(|k| (at[k] - self.number(k)) / size);
        if !inside.iter().all(|x| (0.0..=1.0).contains(x)) {
            return [0.0; 4];
        }
        let mut node = self.word(5);
        while node != 0 && node & Self::TILES == 0 {
            let mut part = 0;
            for (k, x) in inside.iter_mut().enumerate() {
                *x *= 2.0;
                if *x >= 1.0 {
                    *x -= 1.0;
                    part |= 1 << k;
                }
            }
            node = self.word(node as usize + part);
        }
        if node == 0 {
            return [0.0; 4];
        }
        let tiles = (node & !Self::TILES) as usize;
        // the side it faces the most, or the next where nothing lies on that one
        let long = out.map(f32::abs);
        let first = if long[0] >= long[1] && long[0] >= long[2] {
            0
        } else if long[1] >= long[2] {
            1
        } else {
            2
        };
        let [a, b] = [(first + 1) % 3, (first + 2) % 3];
        let [second, third] = if long[a] >= long[b] { [a, b] } else { [b, a] };
        let side = |k: usize| match out[k] {
            x if x > 0.0 => self.word(tiles + 2 * k),
            x if x < 0.0 => self.word(tiles + 2 * k + 1),
            _ => 0,
        };
        let tile = [first, second, third]
            .map(side)
            .into_iter()
            .find(|t| *t != 0)
            .unwrap_or(0) as usize;
        let (has, bit) = (if tile == 0 { 0 } else { self.word(tile) }, 1 << channel);
        if has & bit == 0 {
            return [0.0; 4];
        }
        let wide = |has: u32| (2 * has.count_ones() + 2 * (has & self.word(4)).count_ones()) as usize;
        let (each, from) = (wide(has), wide(has & (bit - 1)));
        let many = if self.word(4) & bit != 0 { 3 } else { 1 };
        let cells = inside.map(|x| x * Self::CELLS as f32);
        let low = cells.map(|x| (x as usize).min(Self::CELLS - 1));
        let mut sum = [0.0; 4];
        for i in 0..8 {
            let on = |k: usize| i >> k & 1;
            let share = |k: usize| {
                let t = cells[k] - low[k] as f32;
                if on(k) == 1 { t } else { 1.0 - t }
            };
            let corner = ((low[2] + on(2)) * Self::SIDE + low[1] + on(1)) * Self::SIDE + low[0] + on(0);
            let mask = self.word(tiles + 6 + corner / 16);
            if mask >> (corner % 16) & 1 == 0 {
                continue; // off the surface
            }
            let before = (mask >> 16) + (mask & ((1 << (corner % 16)) - 1)).count_ones();
            let half = before as usize * each + from;
            let share = share(0) * share(1) * share(2);
            for k in 0..=many {
                let word = self.word(tile + 1 + (half + k) / 2);
                let half = f16::from_bits((word >> (16 * ((half + k) % 2))) as u16);
                sum[if k == many { 3 } else { k }] += share * half.to_f32();
            }
        }
        if sum[3] > 0.0 {
            (0..3).for_each(|k| sum[k] /= sum[3]);
        }
        sum
    }
}
