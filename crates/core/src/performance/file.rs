// SPDX-License-Identifier: GPL-3.0-or-later
//! The files of the performance log: one for each run, the oldest go.

use std::fs::{self, File};
use std::io::{Read, Result, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::{HEAD, load};

/// A file that gets bigger is followed by a new one. Those of windows together, and those of scripts together, take no more
/// than `FILES` bytes, and there are no more than `MOST` of each.
const FILE: u64 = 5 << 20;
const FILES: u64 = 25 << 20;
const MOST: usize = 100;
/// A script without a window that takes less leaves no file: somebody may run thousands.
const SHORT: Duration = Duration::from_secs(5);

/// Whose files they are. A long night of scripts must not push out what the window wrote.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Run {
    Window,
    Script,
}

impl Run {
    fn name(self) -> &'static str {
        match self {
            Run::Window => "orrastra",
            Run::Script => "orrastra-run",
        }
    }

    /// The end of the name of its files.
    fn ending(self, process: u32) -> String {
        format!(" {} {process}.csv", self.name())
    }
}

/// Writes the log of this run.
pub(super) struct Writer {
    folder: PathBuf,
    run: Run,
    file: Option<File>,
    /// How many of the facts are in this file.
    facts: usize,
    /// Lines that wait until the run is long enough to be kept.
    waiting: String,
}

impl Writer {
    pub fn new(folder: PathBuf, run: Run) -> Writer {
        Writer {
            folder,
            run,
            file: None,
            facts: 0,
            waiting: String::new(),
        }
    }

    /// Adds a line. Each file has all `facts` in it. Lines go to the system at once, so those before a crash are there afterwards.
    pub fn add(&mut self, since: Duration, facts: &[String], line: &str) -> Result<()> {
        let mut lines = std::mem::take(&mut self.waiting);
        lines += line;
        if self.run == Run::Script && since < SHORT {
            self.waiting = lines;
            return Ok(());
        }
        if self
            .file
            .as_ref()
            .is_some_and(|f| f.metadata().is_ok_and(|m| m.len() > FILE))
        {
            self.file = None;
        }
        let mut text = String::new();
        let file = match &mut self.file {
            Some(file) => file,
            None => {
                fs::create_dir_all(&self.folder)?;
                forget_old(&self.folder, self.run)?;
                let [year, month, day, hour, minute, second] = load::clock();
                let ending = self.run.ending(std::process::id());
                let name = format!("{year}-{month:02}-{day:02} {hour:02}-{minute:02}-{second:02}{ending}");
                let new = File::options().create(true).append(true).open(self.folder.join(name))?;
                text = format!("{HEAD}\n");
                self.facts = 0;
                self.file.insert(new)
            }
        };
        for fact in facts.iter().skip(self.facts) {
            text += &format!("# {fact}\n");
        }
        self.facts = facts.len();
        text += &lines;
        file.write_all(text.as_bytes())
    }
}

/// The files of one sort, the newest first: their names begin with their date.
fn files(folder: &Path, run: Run) -> Vec<PathBuf> {
    let its = format!(" {} ", run.name());
    let all = fs::read_dir(folder).into_iter().flatten().flatten().map(|f| f.path());
    let is_its = |p: &PathBuf| {
        let name = p.file_name().unwrap_or_default().to_string_lossy();
        name.contains(&its) && name.ends_with(".csv")
    };
    let mut all: Vec<_> = all.filter(is_its).collect();
    all.sort_unstable_by(|a, b| b.cmp(a));
    all
}

/// Makes room for one more.
fn forget_old(folder: &Path, run: Run) -> Result<()> {
    let mut room = FILES - FILE;
    for (i, file) in files(folder, run).into_iter().enumerate() {
        let bytes = file.metadata().map_or(0, |m| m.len());
        if i + 1 < MOST && bytes <= room {
            room -= bytes;
        } else {
            room = 0; // what is older goes too
            let _ = fs::remove_file(file); // another Orrastra may be reading it, or have been quicker
        }
    }
    Ok(())
}

/// The last seconds that the window of this process wrote.
pub(super) fn last_lines(folder: &Path, process: u32) -> Option<String> {
    let ending = Run::Window.ending(process);
    let its = |p: &PathBuf| p.to_string_lossy().ends_with(&ending);
    let mut file = File::open(files(folder, Run::Window).into_iter().find(its)?).ok()?;
    let from = file.metadata().ok()?.len().saturating_sub(20_000);
    file.seek(SeekFrom::Start(from)).ok()?;
    let mut bytes = vec![];
    file.read_to_end(&mut bytes).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = text.lines().collect();
    let first = lines.len().saturating_sub(60).max(usize::from(from > 0)); // the first may be half a line
    Some(lines.get(first..)?.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_files_make_room() {
        let home = tempfile::tempdir().unwrap();
        let make = |day: usize, run: Run, bytes: u64| {
            let name = format!("2026-{:02}-{:02} 10-00-00{}", day / 28 + 1, day % 28 + 1, run.ending(7));
            File::create(home.path().join(name)).unwrap().set_len(bytes).unwrap();
        };
        (0..9).for_each(|day| make(day, Run::Window, FILE));
        (0..150).for_each(|day| make(day, Run::Script, 10));
        forget_old(home.path(), Run::Script).unwrap();
        assert_eq!(files(home.path(), Run::Script).len(), MOST - 1);
        assert_eq!(files(home.path(), Run::Window).len(), 9);
        forget_old(home.path(), Run::Window).unwrap();
        let left = files(home.path(), Run::Window);
        assert_eq!(left.len() as u64, (FILES - FILE) / FILE);
        assert!(left[0].ends_with("2026-01-09 10-00-00 orrastra 7.csv"));
    }

    /// Other windows and scripts may have written since, or still do.
    #[test]
    fn the_last_minute_is_that_of_the_run_that_broke() {
        let home = tempfile::tempdir().unwrap();
        let write = |second: u32, run: Run, process: u32, text: &str| {
            let name = format!("2026-12-31 10-00-{second:02}{}", run.ending(process));
            fs::write(home.path().join(name), text).unwrap();
        };
        write(1, Run::Window, 40, "broke\n");
        write(2, Run::Window, 140, "still works\n");
        write(3, Run::Script, 40, "a script\n");
        assert_eq!(last_lines(home.path(), 40).as_deref(), Some("broke"));
        assert_eq!(last_lines(home.path(), 4), None);
    }

    #[test]
    fn short_scripts_leave_no_file_and_every_file_says_which_pc() {
        let home = tempfile::tempdir().unwrap();
        let facts = ["a card".to_owned()];
        let mut writer = Writer::new(home.path().into(), Run::Script);
        writer.add(Duration::from_secs(1), &facts, "1\n").unwrap();
        assert!(files(home.path(), Run::Script).is_empty());
        writer.add(Duration::from_secs(6), &facts, "6\n").unwrap();
        let read = |i: usize| fs::read_to_string(&files(home.path(), Run::Script)[i]).unwrap();
        assert_eq!(read(0), format!("{HEAD}\n# a card\n1\n6\n"));
        let full = &files(home.path(), Run::Script)[0];
        let longer = File::options().write(true).open(full).unwrap(); // Windows lets no file for adding be made longer
        longer.set_len(FILE + 1).unwrap();
        fs::rename(full, home.path().join("full.csv")).unwrap();
        writer.add(Duration::from_secs(7), &facts, "7\n").unwrap();
        assert_eq!(read(0), format!("{HEAD}\n# a card\n7\n"));
    }
}
