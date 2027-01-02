// SPDX-License-Identifier: GPL-3.0-or-later
//! How much one work holds. Nobody knows beforehand what a path costs in a scene, or how fast a card is that just rested: one had a
//! thirteenth of its speed then. So works begin so small that the worst they can cost is short on any card, and grow with the times
//! measured, a few times over with each.

/// How much larger than the one it learned from a work may be.
const GROWS: u32 = 4;
/// With fewer paths than this in a work a large card is mostly idle, and the work lasts as long as its longest path. In a full scene an
/// RTX 4090 did 8,000 in 4 ms and 60,000 in 8.
const FILLS: f64 = 65_536.0;

pub(crate) struct Pace {
    /// How long a work should take, in milliseconds.
    wants: f32,
    /// And how long it may take while it holds too few to fill a card.
    bears: f32,
    /// What one is that nothing is known of, and what this card surely gets through in time: see [`Pace::surely`].
    first: u32,
    least: u32,
    most: u32,
    now: u32,
}

impl Pace {
    pub fn new([wants, bears]: [f32; 2], least: u32, most: u32) -> Pace {
        let least = least.min(most);
        Pace {
            wants,
            bears: bears.max(wants),
            first: least,
            least,
            most,
            now: least,
        }
    }

    /// From now on.
    pub fn bears(&mut self, bears: f32) {
        self.bears = bears.max(self.wants);
    }

    /// How long a work like the next one may take.
    pub fn time(&self) -> f32 {
        if f64::from(self.now) < FILLS {
            self.bears
        } else {
            self.wants
        }
    }

    pub fn many(&self) -> u32 {
        self.now
    }

    /// A work that was told to do `told` at most did `did`, in so many milliseconds. `None`: this card has no clock.
    pub fn took(&mut self, told: u32, did: u32, time: Option<f32>) {
        let Some(time) = time else {
            self.now = (4 * self.first).min(self.most);
            return;
        };
        let in_time = |long: f32| f64::from(did) * f64::from(long) / f64::from(time.max(1e-4));
        let fits = in_time(self.wants).max(in_time(self.bears).min(FILLS));
        // one that found little to do says nothing about how much would fit
        if did >= told / 2 || time > self.wants {
            let most = u64::from(told.max(self.least)) * u64::from(GROWS);
            self.now = (fits.min(most as f64) as u32).clamp(self.least, self.most);
        }
    }

    /// The card has had nothing to do, or something else.
    pub fn rested(&mut self) {
        self.now = (self.now / 16).max(self.least);
    }

    /// What comes has nothing to do with what was.
    pub fn again(&mut self) {
        self.least = self.first;
        self.now = self.least;
    }

    /// The card gets through so many in a millisecond, or more, as it has shown. A work takes as long as its longest path whatever else is in
    /// it. Where that alone is more than `wants`, fewer paths are no quicker, and works would shrink to next to nothing.
    pub fn surely(&mut self, many: f32) {
        self.least = ((many * self.wants) as u32).clamp(self.first, self.most);
        self.now = self.now.max(self.least);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn works_grow_to_their_time_and_shrink_at_once() {
        // a card that does 100 a microsecond, with three works in line: what it learns is three works old
        let mut pace = Pace::new([3.0; 2], 1000, 1 << 20);
        let mut line = std::collections::VecDeque::from([1000; 3]);
        let mut run = |pace: &mut Pace, cost: f32, times: usize| {
            for _ in 0..times {
                line.push_back(pace.many());
                let told = line.pop_front().unwrap();
                pace.took(told, told, Some(told as f32 * cost));
            }
        };
        run(&mut pace, 1e-5, 30);
        assert!((pace.many() as f32 - 300_000.0).abs() < 1000.0, "{}", pace.many());
        run(&mut pace, 1e-4, 4);
        assert!(pace.many() <= 30_001, "{}", pace.many());
        pace.rested();
        assert!(pace.many() < 2000);
    }

    /// A render of a sculpted part with bevels came to a few thousand rays a second so: the card did 256 at a time.
    #[test]
    fn works_stay_large_where_one_path_alone_takes_too_long() {
        let mut pace = Pace::new([1.0; 2], 256, 1 << 20);
        for _ in 0..30 {
            pace.surely(10_000.0);
            pace.took(pace.many(), pace.many(), Some(3.0 + pace.many() as f32 * 1e-6));
        }
        assert_eq!(pace.many(), 10_000);
        pace.again();
        assert_eq!(pace.many(), 256);
    }

    /// As in a full scene: its longest path takes 3.8 ms, and of all others the card does 13,000 in one.
    #[test]
    fn works_get_longer_only_to_fill_the_card() {
        let run = |wants, longest: f32, each: f32| {
            let mut pace = Pace::new(wants, 2048, 1 << 20);
            for _ in 0..60 {
                pace.took(pace.many(), pace.many(), Some(longest + pace.many() as f32 * each));
            }
            pace.many()
        };
        assert!(run([4.0, 4.0], 3.8, 1.0 / 13_000.0) < 4_000);
        assert!(run([4.0, 8.0], 3.8, 1.0 / 13_000.0) > 50_000);
        // one that is full without it stays as short as it was
        assert_eq!(run([4.0, 8.0], 0.5, 1e-5), run([4.0, 4.0], 0.5, 1e-5));
    }
}
