// SPDX-License-Identifier: GPL-3.0-or-later
use std::fmt;
use std::sync::Arc;

use immutable_chunkmap::map::Map as Shared;

use crate::Name;

/// Between the places of two that were added one after the other, so that something can come in between.
const GAP: u64 = 1 << 20;

/// Many named things that remember their order. A copy costs nothing, and a changed copy shares all that did not change.
#[derive(Clone)]
pub struct Table<T> {
    all: Shared<Name, Entry<T>, 64>,
    next: u64,
}

pub(crate) struct Entry<T> {
    pub place: u64,
    pub what: Arc<T>,
}

impl<T> Entry<T> {
    /// Whether it is the very same, in the same place.
    pub fn same(&self, other: &Entry<T>) -> bool {
        self.place == other.place && Arc::ptr_eq(&self.what, &other.what)
    }
}

impl<T> Clone for Entry<T> {
    fn clone(&self) -> Self {
        Entry {
            place: self.place,
            what: self.what.clone(),
        }
    }
}

impl<T> Default for Table<T> {
    fn default() -> Self {
        Table {
            all: Shared::new(),
            next: 0,
        }
    }
}

impl<T> Table<T> {
    pub fn len(&self) -> usize {
        self.all.len()
    }

    pub fn is_empty(&self) -> bool {
        self.all.len() == 0
    }

    pub fn get(&self, name: &str) -> Option<&Arc<T>> {
        self.all.get(name).map(|e| &e.what)
    }

    /// The same with the table's own copy of its name.
    pub fn full(&self, name: &str) -> Option<(&Name, &T)> {
        self.all.get_full(name).map(|(n, e)| (n, &*e.what))
    }

    /// The table's own copy of a name, to keep without a new one.
    pub fn name(&self, name: &str) -> Option<&Name> {
        self.all.get_key(name)
    }

    /// In place of the one of this name, or at the end.
    pub fn set(&mut self, name: &str, what: impl Into<Arc<T>>) {
        let (name, place) = match self.all.get_full(name) {
            Some((name, old)) => (name.clone(), old.place),
            None => {
                self.next += GAP;
                (Name::from(name), self.next)
            }
        };
        let what = what.into();
        self.all.insert_cow(name, Entry { place, what });
    }

    pub(crate) fn entry(&self, name: &str) -> Option<&Entry<T>> {
        self.all.get(name)
    }

    pub(crate) fn entries(&self) -> impl Iterator<Item = (&Name, &Entry<T>)> {
        self.all.into_iter()
    }

    /// Puts something at a place in the order, or takes it away.
    pub(crate) fn put(&mut self, name: &str, what: Option<(u64, T)>) {
        let Some((place, what)) = what else {
            self.all.remove_cow(name);
            return;
        };
        self.next = self.next.max(place);
        let (name, what) = (self.name(name).cloned().unwrap_or_else(|| name.into()), Arc::new(what));
        self.all.insert_cow(name, Entry { place, what });
    }

    /// The places of all, in order.
    pub(crate) fn numbers(&self) -> Vec<u64> {
        let mut all: Vec<u64> = self.all.into_iter().map(|(_, e)| e.place).collect();
        all.sort_unstable();
        all
    }

    /// Gives them other places, in the order they have.
    pub(crate) fn number(&mut self, places: &[u64]) {
        let all: Vec<(Name, Arc<T>)> = self
            .in_order()
            .into_iter()
            .map(|(n, t)| (n.clone(), t.clone()))
            .collect();
        self.next = places.last().copied().unwrap_or(0);
        for ((name, what), place) in all.into_iter().zip(places) {
            self.all.insert_cow(name, Entry { place: *place, what });
        }
    }

    /// Changes many at once, which is far quicker than one after the other. `how` says None for one that stays as it is.
    pub fn change(&mut self, names: &[Name], mut how: impl FnMut(&T) -> Option<T>) {
        let new = names.iter().filter_map(|n| {
            let (name, old) = self.all.get_full(n)?;
            let what = Arc::new(how(&old.what)?);
            let place = old.place;
            Some((name.clone(), Entry { place, what }))
        });
        let mut new: Vec<_> = new.collect();
        if !new.is_sorted_by(|a, b| a.0 < b.0) {
            new.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        }
        self.all = self.all.insert_many(new);
    }

    pub fn remove(&mut self, name: &str) -> Option<Arc<T>> {
        self.all.remove_cow(name).map(|e| e.what)
    }

    /// Moves these, as they are ordered here, to just before another one, or to the end. Looks at all: for commands that say they
    /// take long. Gives how many got a new place.
    pub fn put_before(&mut self, names: &[Name], before: Option<&str>) -> usize {
        let mut placed = names.len();
        let many = names.len() as u64;
        let moved: std::collections::HashSet<&Name> = names.iter().collect();
        let ends = |table: &Self| -> Option<(u64, u64)> {
            let Some(to) = before.and_then(|b| table.all.get(b)) else {
                return Some((table.next, table.next + (many + 1) * GAP));
            };
            let others = table.all.into_iter().filter(|(n, _)| !moved.contains(n));
            let last = others.map(|(_, e)| e.place).filter(|p| *p < to.place).max();
            let last = last.unwrap_or(0);
            (to.place - last > many).then_some((last, to.place))
        };
        let (from, to) = ends(self).unwrap_or_else(|| {
            // no room is left there: everything gets a new place
            placed = self.len();
            let all: Vec<Name> = self.in_order().into_iter().map(|(n, _)| n.clone()).collect();
            for (name, i) in all.into_iter().zip(1..) {
                self.put_at(&name, i * (many + 2).max(GAP));
                self.next = i * (many + 2).max(GAP);
            }
            ends(self).expect("there is room now")
        });
        let step = (to - from) / (many + 1);
        for (name, i) in names.iter().zip(1..) {
            self.put_at(name, from + step * i);
        }
        self.next = self.next.max(from + step * many);
        placed
    }

    fn put_at(&mut self, name: &str, place: u64) {
        if let Some((name, entry)) = self.all.get_full(name) {
            let (name, what) = (name.clone(), entry.what.clone());
            self.all.insert_cow(name, Entry { place, what });
        }
    }

    /// By name, which is quick.
    pub fn iter(&self) -> impl Iterator<Item = (&Name, &Arc<T>)> {
        self.all.into_iter().map(|(n, e)| (n, &e.what))
    }

    /// Whether both hold the same names in the same order.
    pub fn same_order(&self, other: &Table<T>) -> bool {
        let mut both = self.all.into_iter().zip(&other.all);
        self.len() == other.len() && both.all(|((a, x), (b, y))| x.place == y.place && a == b)
    }

    /// In the order they were added. Sorts them all: for jobs.
    pub fn in_order(&self) -> Vec<(&Name, &Arc<T>)> {
        let mut all: Vec<_> = self.all.into_iter().collect();
        all.sort_unstable_by_key(|(_, e)| e.place);
        all.into_iter().map(|(n, e)| (n, &e.what)).collect()
    }
}

impl<T> fmt::Debug for Table<T> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{} things", self.len())
    }
}
