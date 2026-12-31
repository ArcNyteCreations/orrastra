// SPDX-License-Identifier: GPL-3.0-or-later
//! A small file that follows what is in memory: written soon after each change, by a thread of its own, whole or not at all.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use anyhow::Result;

/// So long it waits for more changes, so that typing is not one file per letter.
const SOON: Duration = Duration::from_millis(300);

enum Message {
    /// Makes the text when it is time to write it.
    Write(Box<dyn FnOnce() -> String + Send>),
    Now(Sender<()>),
}

pub(crate) struct Paper(Sender<Message>);

impl Paper {
    /// `failed` is told once in words when the file can't be written.
    pub fn new(path: PathBuf, failed: impl Fn(String) + Send + 'static) -> Paper {
        let (to, from) = channel();
        std::thread::spawn(move || {
            let mut told = false;
            while let Ok(first) = from.recv() {
                let (mut text, mut asked) = (None, vec![]);
                let until = Instant::now() + SOON;
                let mut next = Some(first);
                loop {
                    match next.take() {
                        Some(Message::Write(new)) => text = Some(new),
                        Some(Message::Now(done)) => asked.push(done),
                        None => {}
                    }
                    let wait = if asked.is_empty() {
                        until.saturating_duration_since(Instant::now())
                    } else {
                        Duration::ZERO
                    };
                    match from.recv_timeout(wait) {
                        Ok(more) => next = Some(more),
                        Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => break,
                    }
                }
                if let Some(Err(e)) = text.map(|t| write(&path, t().as_bytes()))
                    && !std::mem::replace(&mut told, true)
                {
                    failed(format!("{} can't be written: {e:#}", path.display()));
                }
                for done in asked {
                    let _ = done.send(());
                }
            }
        });
        Paper(to)
    }

    /// `text` is called on the thread that writes, and not at all when a newer one comes before its time.
    pub fn write(&self, text: impl FnOnce() -> String + Send + 'static) {
        let _ = self.0.send(Message::Write(Box::new(text))); // its thread lives as long as this
    }

    /// Waits until all of it is on disk.
    pub fn flush(&self) {
        let (done, wait) = channel();
        if self.0.send(Message::Now(done)).is_ok() {
            let _ = wait.recv();
        }
    }
}

/// Writes a file in place of the one there is, whole or not at all.
pub(crate) fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let folder = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(folder)?;
    let mut new = path.as_os_str().to_owned();
    new.push(format!(".{}-new", std::process::id()));
    let new = PathBuf::from(new);
    let mut file = File::create(&new)?;
    let did = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    let did = did.and_then(|()| fs::rename(&new, path));
    if did.is_err() {
        let _ = fs::remove_file(&new);
    }
    Ok(did?)
}
