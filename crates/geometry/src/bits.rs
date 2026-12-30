// SPDX-License-Identifier: GPL-3.0-or-later
use std::ops::Range;

/// Yes or no for each of many rows, a bit each, so that it fits where a column wouldn't. It counts the yeses before any row and
/// finds the row of any yes, which is what taking rows away needs.
pub struct Bits {
    words: Vec<u64>,
    /// How many yeses there are before every eighth word.
    before: Vec<u64>,
    many: u64,
    all: u64,
}

const STEP: usize = 8;

impl Bits {
    /// From the bits of each run of 64 rows.
    pub(crate) fn new(mut words: Vec<u64>, rows: u64) -> Bits {
        if let (Some(last), 1..) = (words.last_mut(), rows % 64) {
            *last &= (1 << (rows % 64)) - 1; // nothing behind the last row counts
        }
        let mut many = 0;
        let count = |step: &[u64]| {
            let before = many;
            many += step.iter().map(|w| u64::from(w.count_ones())).sum::<u64>();
            before
        };
        let before = words.chunks(STEP).map(count).collect();
        Bits {
            words,
            before,
            many,
            all: rows,
        }
    }

    pub fn of(rows: impl IntoIterator<Item = bool>) -> Bits {
        BitsMaker::joined(vec![BitsMaker::of(rows)])
    }

    /// The same for each of so many rows.
    pub fn same(yes: bool, rows: u64) -> Bits {
        let word = if yes { u64::MAX } else { 0 };
        Bits::new(vec![word; rows.div_ceil(64) as usize], rows)
    }

    /// Yes where this says no.
    pub fn not(&self) -> Bits {
        Bits::new(self.words.iter().map(|w| !w).collect(), self.all)
    }

    /// How many are yes.
    pub fn many(&self) -> u64 {
        self.many
    }

    pub fn get(&self, row: u64) -> bool {
        self.words[(row / 64) as usize] >> (row % 64) & 1 == 1
    }

    /// How many rows before this one are yes: the new number of a row, when the others are gone.
    pub fn before(&self, row: u64) -> u64 {
        let word = (row / 64) as usize;
        let from = word / STEP * STEP;
        let known = self.before.get(word / STEP).copied().unwrap_or(self.many);
        let whole: u64 = self.words[from.min(self.words.len())..word.min(self.words.len())]
            .iter()
            .map(|w| u64::from(w.count_ones()))
            .sum();
        let part = match row % 64 {
            0 => 0,
            bits => u64::from((self.words[word] & ((1 << bits) - 1)).count_ones()),
        };
        known + whole + part
    }

    /// The rows of these yeses, counted from the first one: the old numbers of new rows.
    pub fn rows(&self, yeses: Range<u64>) -> Vec<u64> {
        let mut rows = Vec::with_capacity((yeses.end - yeses.start) as usize);
        if yeses.is_empty() {
            return rows;
        }
        let step = self.before.partition_point(|before| *before <= yeses.start) - 1;
        let (mut word, mut number) = (step * STEP, self.before[step]);
        while number < yeses.end {
            let mut left = self.words[word];
            while left != 0 && number < yeses.end {
                if number >= yeses.start {
                    rows.push(word as u64 * 64 + u64::from(left.trailing_zeros()));
                }
                number += 1;
                left &= left - 1;
            }
            word += 1;
        }
        rows
    }
}

/// Bits as they come, one after the other.
#[derive(Default)]
pub(crate) struct BitsMaker {
    words: Vec<u64>,
    rows: u64,
}

impl BitsMaker {
    pub fn of(rows: impl IntoIterator<Item = bool>) -> BitsMaker {
        let mut made = BitsMaker::default();
        rows.into_iter().for_each(|yes| made.push(yes));
        made
    }

    pub fn push(&mut self, yes: bool) {
        self.append(u64::from(yes), 1);
    }

    /// The lowest `many` bits, 1 to 64 of them.
    fn append(&mut self, bits: u64, many: u64) {
        let at = self.rows % 64;
        if at == 0 {
            self.words.push(bits);
        } else {
            *self.words.last_mut().expect("just begun") |= bits << at;
            if at + many > 64 {
                self.words.push(bits >> (64 - at));
            }
        }
        self.rows += many;
    }

    pub fn joined(all: Vec<BitsMaker>) -> Bits {
        let mut made = BitsMaker::default();
        for part in all {
            let mut left = part.rows;
            for word in part.words {
                made.append(word, left.min(64));
                left = left.saturating_sub(64);
            }
        }
        Bits::new(made.words, made.rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_and_finds() {
        for every in [1, 2, 7, 700] {
            let is = |i: u64| i % every == every / 2;
            let bits = Bits::of((0..5000).map(is));
            let all: Vec<u64> = (0..5000).filter(|i| is(*i)).collect();
            assert_eq!(bits.many(), all.len() as u64);
            for row in [0, 1, 63, 64, 511, 512, 513, 4999, 5000] {
                assert_eq!(bits.before(row), all.iter().filter(|r| **r < row).count() as u64);
            }
            for from in 0..all.len().min(100) {
                assert_eq!(bits.rows(from as u64..all.len() as u64), all[from..]);
            }
        }
    }
}
