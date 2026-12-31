// SPDX-License-Identifier: GPL-3.0-or-later
use std::fmt;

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

    pub fn number(&mut self, x: u64) -> &mut KeyMaker {
        self.0.update(&x.to_le_bytes());
        self
    }

    pub fn key(&mut self, key: &Key) -> &mut KeyMaker {
        self.0.update(&key.0);
        self
    }

    pub fn done(&self) -> Key {
        Key(self.0.finalize().into())
    }
}
