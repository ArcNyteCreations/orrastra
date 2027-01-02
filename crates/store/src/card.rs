// SPDX-License-Identifier: GPL-3.0-or-later
//! How much memory of the graphics card the 3D views may take, and what they have.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// The memory of the graphics card, shared by those who draw the 3D view: each window has one of its own.
pub struct CardMemory {
    /// 0: what the card can spare.
    limit: AtomicU64,
    /// By the number of who draws.
    uses: Mutex<Vec<(u64, CardUse)>>,
}

/// What the 3D view has of the memory of the graphics card.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CardUse {
    pub taken: u64,
    pub most: u64,
    /// How many times farther from the real shapes the picture is than it would be with more memory. 0 or 1: not at all.
    pub coarse: f64,
    /// So much of `taken` can't be less, whatever the limit: it is not shared out among the others.
    pub needs: u64,
    /// What keeps it from showing more, when it is coarser or leaves something out.
    pub short: Short,
    /// So many things are not drawn, because not even their plainest shape found room.
    pub left_out: usize,
}

/// Why the 3D view shows less than there is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Short {
    /// More at once would take the card too long. There may be a lot of room.
    #[default]
    Pace,
    /// The limit that the person set is reached.
    Limit,
    /// The card has no more.
    Card,
}

/// So much is asked for whatever the driver says.
const LEAST: u64 = 64 << 20;

/// The place of one who draws among those who share the card. Dropped, it gives its share back.
pub struct CardShare {
    of: Arc<CardMemory>,
    number: u64,
}

impl CardMemory {
    /// With so many bytes at most. 0: what the card can spare.
    pub fn new(limit: u64) -> Arc<CardMemory> {
        Arc::new(CardMemory {
            limit: limit.into(),
            uses: Mutex::default(),
        })
    }

    /// Sets how much all may have together. They follow within a second, once they draw.
    pub fn limit(&self, limit: u64) {
        self.limit.store(limit, Ordering::Relaxed);
    }

    /// For one who draws the 3D view.
    pub fn share(self: &Arc<CardMemory>) -> CardShare {
        static NUMBER: AtomicU64 = AtomicU64::new(0);
        let (of, number) = (self.clone(), NUMBER.fetch_add(1, Ordering::Relaxed));
        of.uses().push((number, CardUse::default()));
        CardShare { of, number }
    }

    /// What all have together, and how the worst of them does with it.
    pub fn use_now(&self) -> CardUse {
        let add = |a: CardUse, (_, b): &(u64, CardUse)| CardUse {
            taken: a.taken + b.taken,
            most: a.most + b.most,
            needs: a.needs + b.needs,
            coarse: a.coarse.max(b.coarse),
            short: match (a.is_less(), b.is_less()) {
                (true, true) => a.short.max(b.short),
                (true, false) => a.short,
                _ => b.short,
            },
            left_out: a.left_out + b.left_out,
        };
        let mut all = self.uses().iter().fold(CardUse::default(), add);
        // one that has nothing to draw says no more that it may have less now
        if let limit @ 1.. = self.limit.load(Ordering::Relaxed) {
            all.most = all.most.min(limit);
        }
        all
    }

    fn uses(&self) -> MutexGuard<'_, Vec<(u64, CardUse)>> {
        self.uses.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl CardUse {
    fn is_less(&self) -> bool {
        self.coarse > 1.0 || self.left_out > 0
    }
}

impl CardShare {
    /// How many bytes one may have, when so many are free on the card, and what doesn't allow more. Who [`CardUse::needs`] all it has gets
    /// that and no more.
    pub fn most(&self, free: u64) -> (u64, Short) {
        let uses = self.of.uses();
        let (all, short) = self.all(&uses, free);
        let needs = |u: &CardUse| u.needs > 0;
        if let Some((_, mine)) = uses.iter().find(|(n, u)| *n == self.number && needs(u)) {
            return (mine.needs, short);
        }
        let shared = uses.iter().filter(|(_, u)| !needs(u)).count().max(1) as u64;
        let left = all.saturating_sub(uses.iter().map(|(_, u)| u.needs).sum());
        (left.max(LEAST.min(all)) / shared, short)
    }

    /// How much one who [`CardUse::needs`] what it has may grow to. Others who draw keep what they have, but no more than half.
    pub fn room(&self, free: u64) -> (u64, Short) {
        let uses = self.of.uses();
        let (all, short) = self.all(&uses, free);
        let others = || uses.iter().filter(|(n, _)| *n != self.number).map(|(_, u)| u);
        let left = all.saturating_sub(others().map(|u| u.needs).sum());
        let taken = others().filter(|u| u.needs == 0).map(|u| u.taken).sum::<u64>();
        (left - taken.min(left / 2), short)
    }

    /// What all may have together.
    fn all(&self, uses: &[(u64, CardUse)], free: u64) -> (u64, Short) {
        /// The rest is for pictures, for textures, and for other programs that begin.
        const SHARE: f64 = 0.75;
        let all = free + uses.iter().map(|(_, u)| u.taken).sum::<u64>();
        let all = ((all as f64 * SHARE) as u64).max(LEAST);
        match self.of.limit.load(Ordering::Relaxed) {
            limit if limit > 0 && limit < all => (limit, Short::Limit),
            _ => (all, Short::Card),
        }
    }

    /// Tells what one has now.
    pub fn say(&self, now: CardUse) {
        if let Some((_, was)) = self.of.uses().iter_mut().find(|(n, _)| *n == self.number) {
            *was = now;
        }
    }
}

impl Drop for CardShare {
    fn drop(&mut self) {
        self.of.uses().retain(|(n, _)| *n != self.number);
    }
}

/// A view that has filled its part gives up only what the picture engine beside it can't do without, and gets it back.
#[test]
fn what_one_needs_is_not_shared_out() {
    const GB: u64 = 1 << 30;
    let card = CardMemory::new(0);
    let (view, engine) = (card.share(), card.share());
    let most = |free, taken| {
        view.say(CardUse {
            taken,
            ..Default::default()
        });
        view.most(free).0
    };
    assert_eq!(most(8 * GB, 0), 3 * GB);
    let has = |needs| CardUse {
        taken: needs,
        needs,
        ..Default::default()
    };
    engine.say(has(2 * GB));
    assert_eq!((engine.most(6 * GB).0, most(6 * GB, 0)), (2 * GB, 4 * GB));
    assert_eq!(most(2 * GB, 4 * GB), 4 * GB);
    // more than there is still leaves the view a little
    engine.say(has(7 * GB));
    assert_eq!(most(GB, 0), 64 << 20);
    drop(engine);
    assert_eq!(most(8 * GB, 0), 6 * GB);
}
