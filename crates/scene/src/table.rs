// SPDX-License-Identifier: GPL-3.0-or-later
use std::fmt;
use std::sync::Arc;

use immutable_chunkmap::map::Map as Shared;

use crate::Name;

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
    pub fn set(&mut self, name: &str, what: T) {
        let (name, place) = match self.all.get_full(name) {
            Some((name, old)) => (name.clone(), old.place),
            None => {
                self.next += 1;
                (Name::from(name), self.next)
            }
        };
        let what = Arc::new(what);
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

    pub fn remove(&mut self, name: &str) -> Option<Arc<T>> {
        self.all.remove_cow(name).map(|e| e.what)
    }

    /// By name, which is quick.
    pub fn iter(&self) -> impl Iterator<Item = (&Name, &Arc<T>)> {
        self.all.into_iter().map(|(n, e)| (n, &e.what))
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
