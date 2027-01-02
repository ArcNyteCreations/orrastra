// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, LazyLock, Mutex, PoisonError, Weak};

use anyhow::Result;
use orrastra_scene::{Name, Value};

/// Stands for a result: what is made in the same way from the same has the same key.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Key([u8; 32]);

impl Key {
    pub(crate) fn bytes(&self) -> &[u8; 32] {
        &self.0
    }

    pub(crate) fn from_bytes(bytes: [u8; 32]) -> Key {
        Key(bytes)
    }

    /// Of something that belongs to a result, such as its box.
    pub fn beside(&self, what: &str) -> Key {
        let mut key = KeyMaker::new("beside");
        key.key(self).text(what);
        key.done()
    }

    /// For what is given to a part of a graph from outside, by anything that tells it from others.
    pub fn of(bytes: &[u8]) -> Key {
        let mut key = KeyMaker::new("given");
        key.bytes(bytes);
        key.done()
    }
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.0[..6].iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}

/// What somebody still has, by what it was made of: a setting that changes nothing of it doesn't make it again.
pub(crate) struct Known<T>(Mutex<Vec<(Key, Weak<T>)>>);

impl<T> Known<T> {
    pub const fn new() -> Known<T> {
        Known(Mutex::new(vec![]))
    }

    pub fn once(&self, key: Key, make: impl FnOnce() -> Result<T>) -> Result<Arc<T>> {
        let known = || self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let found = known()
            .iter()
            .find(|(k, _)| *k == key)
            .and_then(|(_, one)| one.upgrade());
        if let Some(one) = found {
            return Ok(one);
        }
        let made = Arc::new(make()?);
        let mut all = known();
        all.retain(|(_, one)| one.strong_count() > 0);
        all.push((key, Arc::downgrade(&made)));
        Ok(made)
    }
}

/// Everything goes in with its length, so no two lists of things can look the same.
pub(crate) struct KeyMaker(blake3::Hasher);

impl KeyMaker {
    pub fn new(what: &str) -> KeyMaker {
        let mut key = KeyMaker(blake3::Hasher::new());
        key.text(what);
        key
    }

    pub fn bytes(&mut self, bytes: &[u8]) -> &mut KeyMaker {
        self.0.update(&(bytes.len() as u64).to_le_bytes()).update(bytes);
        self
    }

    pub fn text(&mut self, text: &str) -> &mut KeyMaker {
        self.bytes(text.as_bytes())
    }

    /// Of a map with long texts, such as strokes, each text is only read the first time: one more stroke must not cost all others.
    pub fn value(&mut self, value: &Value) -> &mut KeyMaker {
        let long = |value: &Value| value.text().is_some_and(|text| text.len() >= LONG);
        let Some(map) = value.map().filter(|map| map.iter().any(|(_, value)| long(value))) else {
            return self.text(&value.write_short());
        };
        let mut sums = SUMS.lock().unwrap_or_else(PoisonError::into_inner);
        self.number(map.len() as u64);
        for (name, value) in map.iter() {
            self.text(name);
            match value {
                Value::Text(text) if long(value) => self.bytes(&sums.of(text)),
                value => self.text(&value.write_short()),
            };
        }
        self
    }

    pub fn number(&mut self, x: u64) -> &mut KeyMaker {
        self.0.update(&x.to_le_bytes());
        self
    }

    /// A file as it is now.
    pub fn file(&mut self, path: &std::path::Path) -> std::io::Result<&mut KeyMaker> {
        let is = std::fs::metadata(path)?;
        self.text(&path.to_string_lossy()).number(is.len());
        Ok(self.text(&format!("{:?}", is.modified().ok())))
    }

    pub fn key(&mut self, key: &Key) -> &mut KeyMaker {
        self.0.update(&key.0);
        self
    }

    pub fn done(&self) -> Key {
        Key(self.0.finalize().into())
    }
}

/// From this many bytes on the sum of a text is kept.
const LONG: usize = 1000;

static SUMS: LazyLock<Mutex<Sums>> = LazyLock::new(Mutex::default);

/// The sums of texts by where they lie in memory. Each text is held here too, so no other one comes to lie there.
#[derive(Default)]
struct Sums {
    known: HashMap<usize, (Name, [u8; 32])>,
    /// How many there may be before those that nobody has any more are let go.
    room: usize,
}

impl Sums {
    fn of(&mut self, text: &Name) -> [u8; 32] {
        let at = text.as_ptr().addr();
        if let Some((_, sum)) = self.known.get(&at) {
            return *sum;
        }
        if self.known.len() >= self.room {
            self.known.retain(|_, (text, _)| Arc::strong_count(text) > 1);
            self.room = 1000 + 2 * self.known.len();
        }
        let sum = *blake3::hash(text.as_bytes()).as_bytes();
        self.known.insert(at, (text.clone(), sum));
        sum
    }
}
