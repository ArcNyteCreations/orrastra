// SPDX-License-Identifier: GPL-3.0-or-later
use std::fs::File;
use std::path::Path;
use std::sync::Arc;

use anyhow::{Context, Result, ensure};

use crate::{Bytes, Sum};

/// A file that is full gets no more blocks. It goes when nobody needs one of its blocks any more, so small files give the
/// disk back sooner.
const FULL: u64 = 64 << 20;
const HEAD: usize = 40; // how long, and the sum

/// A file of blocks, one after the other. The system deletes it when the last one who has it lets go, also after a crash.
pub(crate) struct Pack(File);

/// Where a block lies.
pub(crate) struct Place {
    pack: Arc<Pack>,
    at: u64,
}

/// Writes blocks into packs, one pack at a time.
#[derive(Default)]
pub(crate) struct Packer {
    now: Option<(Arc<Pack>, u64)>,
}

impl Packer {
    pub fn write(&mut self, folder: &Path, sum: &Sum, bytes: &[u8]) -> Result<Place> {
        let (pack, end) = match self.now.take() {
            Some((pack, end)) if end < FULL => (pack, end),
            _ => (Arc::new(Pack(tempfile::tempfile_in(folder)?)), 0),
        };
        let mut head = [0; HEAD];
        head[..8].copy_from_slice(&(bytes.len() as u64).to_le_bytes());
        head[8..].copy_from_slice(&sum.0);
        // When it fails, the next one is written over what is there of this one.
        let did = write_at(&pack.0, &head, end).and_then(|()| write_at(&pack.0, bytes, end + HEAD as u64));
        let after = if did.is_ok() {
            end + (HEAD + bytes.len()) as u64
        } else {
            end
        };
        self.now = Some((pack.clone(), after));
        did?;
        Ok(Place { pack, at: end })
    }
}

impl Place {
    pub fn read(&self, sum: &Sum, mut into: Bytes) -> Result<Bytes> {
        let mut head = [0; HEAD];
        read_at(&self.pack.0, &mut head, self.at).context("A result can't be read back from the disk")?;
        let right = head[..8] == (into.len() as u64).to_le_bytes() && head[8..] == sum.0;
        if right {
            read_at(&self.pack.0, into.as_mut(), self.at + HEAD as u64)?;
        }
        ensure!(
            right && Sum::of(&into) == *sum,
            "A result came back damaged from the disk"
        );
        Ok(into)
    }
}

#[cfg(unix)]
pub(crate) fn write_at(file: &File, bytes: &[u8], at: u64) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::write_all_at(file, bytes, at)
}

#[cfg(unix)]
pub(crate) fn read_at(file: &File, bytes: &mut [u8], at: u64) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(file, bytes, at)
}

#[cfg(windows)]
pub(crate) fn write_at(file: &File, mut bytes: &[u8], mut at: u64) -> std::io::Result<()> {
    while !bytes.is_empty() {
        let n = std::os::windows::fs::FileExt::seek_write(file, bytes, at)?;
        if n == 0 {
            return Err(std::io::ErrorKind::WriteZero.into());
        }
        (bytes, at) = (&bytes[n..], at + n as u64);
    }
    Ok(())
}

#[cfg(windows)]
pub(crate) fn read_at(file: &File, mut bytes: &mut [u8], mut at: u64) -> std::io::Result<()> {
    while !bytes.is_empty() {
        let n = std::os::windows::fs::FileExt::seek_read(file, bytes, at)?;
        if n == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        (bytes, at) = (&mut bytes[n..], at + n as u64);
    }
    Ok(())
}
