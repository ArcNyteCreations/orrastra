// SPDX-License-Identifier: GPL-3.0-or-later
//! What scripts printed: the newest lines of it.

use std::collections::VecDeque;

use orrastra_scene::Name;

/// Lines that are kept.
const LINES: usize = 5000;
/// Letters of a line that are kept. host.py cuts them too; this holds for a line that comes in parts.
const LONGEST: usize = 12_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Printed,
    /// Printed as a mistake, or why a script failed.
    Bad,
    /// Where a script began.
    Begin,
    /// How it ended, or something Orrastra has to say about it.
    Note,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub text: Name,
    pub kind: LineKind,
}

#[derive(Default)]
pub(crate) struct Log {
    lines: VecDeque<Line>,
    /// Lines there were before those that are kept.
    pub left_out: u64,
    /// Another number means there is more to see.
    pub changes: u64,
    /// The last line goes on with what is printed next.
    open: bool,
}

impl Log {
    /// Adds a text as it was printed: without a line break at its end, what comes next goes on in its last line.
    pub fn print(&mut self, text: &str, kind: LineKind) {
        self.changes += 1;
        let mut parts = text.split('\n').peekable();
        while let Some(part) = parts.next() {
            let ends = parts.peek().is_some();
            match self.lines.back_mut().filter(|l| self.open && l.kind == kind) {
                Some(line) if line.text.len() + part.len() <= LONGEST => {
                    line.text = format!("{}{part}", line.text).into()
                }
                Some(_) => {}
                None if ends || !part.is_empty() => self.push(part, kind),
                None => {}
            }
            self.open = !ends && (self.open || !part.is_empty());
        }
    }

    /// Adds whole lines.
    pub fn say(&mut self, text: &str, kind: LineKind) {
        self.changes += 1;
        self.open = false;
        text.split('\n').for_each(|line| self.push(line, kind));
    }

    fn push(&mut self, text: &str, kind: LineKind) {
        self.lines.push_back(Line {
            text: text.into(),
            kind,
        });
        if self.lines.len() > LINES {
            self.lines.pop_front();
            self.left_out += 1;
        }
    }

    pub fn clear(&mut self) {
        *self = Log {
            changes: self.changes + 1,
            ..Log::default()
        };
    }

    pub fn lines(&self) -> Vec<Line> {
        self.lines.iter().cloned().collect()
    }
}

#[test]
fn printed_parts_make_whole_lines() {
    let mut log = Log::default();
    for part in ["one ", "line\ntwo", "\n", "\nfour"] {
        log.print(part, LineKind::Printed);
    }
    log.print("bad", LineKind::Bad);
    log.say("over", LineKind::Note);
    let all: Vec<_> = log.lines().iter().map(|l| l.text.to_string()).collect();
    assert_eq!(all, ["one line", "two", "", "four", "bad", "over"]);
    (0..LINES).for_each(|_| log.print("more\n", LineKind::Printed));
    assert_eq!((log.lines().len(), log.left_out), (LINES, 6));
}
