// SPDX-License-Identifier: GPL-3.0-or-later
//! What a file on disk was like, to see later whether someone else changed it. For jobs.

use std::fs::{self, File};
use std::io;
use std::path::Path;
use std::time::UNIX_EPOCH;

use crate::{Map, Value};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub bytes: u64,
    /// When it was last written: milliseconds since 1970.
    pub written: u64,
    sum: String,
}

impl Stamp {
    /// Reads the whole file.
    pub fn of(path: &Path) -> io::Result<Stamp> {
        let (bytes, written) = seen(path)?;
        let mut sum = blake3::Hasher::new();
        sum.update_reader(File::open(path)?)?;
        Ok(Stamp {
            bytes,
            written,
            sum: sum.finalize().to_hex().to_string(),
        })
    }

    /// Whether the file is still the same. One with another date is read: a cloud folder changes dates and nothing else.
    pub fn still(&self, path: &Path) -> io::Result<bool> {
        if seen(path)? == (self.bytes, self.written) {
            return Ok(true);
        }
        Ok(Stamp::of(path)?.sum == self.sum)
    }

    pub fn write(&self) -> Value {
        let number = |n: u64| Value::Int(n as i64);
        let all = [
            ("bytes", number(self.bytes)),
            ("written", number(self.written)),
            ("sum", (&*self.sum).into()),
        ];
        Value::Map(all.into_iter().map(|(n, v)| (n.into(), v)).collect())
    }

    pub fn read(all: &Map) -> Option<Stamp> {
        let number = |name| match all.get(name) {
            Some(Value::Int(n)) => u64::try_from(*n).ok(),
            _ => None,
        };
        Some(Stamp {
            bytes: number("bytes")?,
            written: number("written")?,
            sum: all.text("sum")?.to_string(),
        })
    }
}

fn seen(path: &Path) -> io::Result<(u64, u64)> {
    let about = fs::metadata(path)?;
    let written = about.modified()?.duration_since(UNIX_EPOCH).unwrap_or_default();
    Ok((about.len(), written.as_millis() as u64))
}
