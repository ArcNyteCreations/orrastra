// SPDX-License-Identifier: GPL-3.0-or-later
//! The place to write a script: line numbers, colors, and the keys programmers know. Only the lines on screen are laid out, so
//! a long text costs no more than a short one.

use std::ops::Range;

use accesskit::{Action, ActionData, NodeId, Role, TextPosition, TextSelection};

use crate::draw::{Color, Rect, rect};
use crate::theme as t;
use crate::ui::{Button, Cursor, Event, Id, Stroke, Ui};
use crate::{Face, TextField};

/// Letters of a line that are drawn, and lines a screen reader gets.
const WIDEST: usize = 2_000;
const READ: usize = 2_000;
/// Steps to undo.
const STEPS: usize = 2_000;
const TAB: &str = "    ";

/// A place in the text: the line, and the byte in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    pub line: usize,
    pub at: usize,
}

/// A text of many lines that somebody writes or reads, with what is selected in it.
#[derive(Clone)]
pub struct Code {
    lines: Vec<String>,
    /// Which long string each line begins in, if any.
    inside: Vec<Option<char>>,
    /// Other colors for the lines than those of Python.
    colors: Vec<Color>,
    cursor: Place,
    anchor: Place,
    /// Where the cursor wants to be when it goes up and down.
    column: Option<f32>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// The next letter goes on with the last step.
    goes_on: bool,
    compose: String,
    moved: f64,
    aside: f32,
    /// Bring the cursor on screen.
    show: bool,
    /// How often the text was changed. The steps to undo don't tell: there is a most of them.
    changes: u64,
}

/// One change: what stood there, what stands there now.
#[derive(Clone)]
struct Step {
    at: Place,
    old: String,
    new: String,
    cursor: Place,
    anchor: Place,
}

/// How it is shown.
#[derive(Clone, Copy, Default)]
pub struct CodeLook<'a> {
    /// What it is for, read aloud.
    pub label: &'a str,
    pub numbers: bool,
    /// The line with a mistake; the first is 1.
    pub wrong: Option<usize>,
    /// To read and copy, not to change.
    pub fixed: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct CodeDid {
    pub changed: bool,
    /// This line was clicked twice.
    pub twice: Option<usize>,
}

impl Default for Code {
    fn default() -> Code {
        Code {
            lines: vec![String::new()], // there is always one
            inside: vec![None],
            colors: vec![],
            cursor: Place::default(),
            anchor: Place::default(),
            column: None,
            undo: vec![],
            redo: vec![],
            goes_on: false,
            compose: String::new(),
            moved: 0.0,
            aside: 0.0,
            show: false,
            changes: 0,
        }
    }
}

impl Code {
    pub fn new(text: &str) -> Code {
        let mut code = Code {
            lines: text.split('\n').map(str::to_owned).collect(),
            ..Code::default()
        };
        code.color(0);
        code
    }

    /// Lines to read, each in its color.
    pub fn read(lines: impl Iterator<Item = (String, Color)>) -> Code {
        let (lines, colors) = lines.unzip();
        let mut code = Code {
            lines,
            colors,
            ..Code::default()
        };
        if code.lines.is_empty() {
            code.lines.push(String::new());
        }
        code
    }

    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    pub fn cursor(&self) -> Place {
        self.cursor
    }

    fn picked(&self) -> Range<Place> {
        self.cursor.min(self.anchor)..self.cursor.max(self.anchor)
    }

    /// The text that is selected. Empty when nothing is.
    pub fn selected(&self) -> String {
        let Range { start, end } = self.picked();
        self.between(start, end)
    }

    fn between(&self, from: Place, to: Place) -> String {
        if from.line == to.line {
            return self.lines[from.line][from.at..to.at].into();
        }
        let mut all = self.lines[from.line][from.at..].to_owned();
        for line in &self.lines[from.line + 1..to.line] {
            all.push('\n');
            all.push_str(line);
        }
        all.push('\n');
        all.push_str(&self.lines[to.line][..to.at]);
        all
    }

    /// Selects from one place to another; the cursor is at the second.
    pub fn select(&mut self, from: Place, to: Place) {
        (self.anchor, self.cursor) = (self.fit(from), self.fit(to));
        (self.column, self.goes_on, self.show) = (None, false, true);
    }

    /// The nearest place there is.
    fn fit(&self, p: Place) -> Place {
        let line = p.line.min(self.lines.len() - 1);
        let mut at = p.at.min(self.lines[line].len());
        while !self.lines[line].is_char_boundary(at) {
            at -= 1;
        }
        Place { line, at }
    }

    /// Goes to a line; the first is 1.
    pub fn go_to(&mut self, line: usize) {
        let to = Place {
            line: line.saturating_sub(1),
            at: 0,
        };
        self.select(to, to);
    }

    /// Writes in place of what is selected, as one step to undo.
    pub fn insert(&mut self, text: &str) {
        let Range { start, end } = self.picked();
        self.goes_on = false;
        self.replace(start, end, text);
        self.goes_on = false;
    }

    /// Puts another text in, as one step to undo. The cursor stays where it is if it can.
    pub fn set(&mut self, text: &str) {
        let (cursor, end) = (self.cursor, self.end());
        self.goes_on = false;
        self.replace(Place::default(), end, text);
        self.select(cursor, cursor);
    }

    fn end(&self) -> Place {
        let line = self.lines.len() - 1;
        Place {
            line,
            at: self.lines[line].len(),
        }
    }

    fn replace(&mut self, from: Place, to: Place, text: &str) {
        let (cursor, anchor) = (self.cursor, self.anchor);
        let old = self.between(from, to);
        if old.is_empty() && text.is_empty() {
            return;
        }
        let end = self.swap(from, to, text);
        (self.cursor, self.anchor, self.column, self.show) = (end, end, None, true);
        self.changes += 1;
        self.redo.clear();
        // a word is one step to undo, not each letter
        if let Some(last) = self.undo.last_mut().filter(|_| self.goes_on)
            && old.is_empty()
            && !text.contains('\n')
            && after(last.at, &last.new) == from
        {
            last.new.push_str(text);
            return;
        }
        self.undo.push(Step {
            at: from,
            old,
            new: text.into(),
            cursor,
            anchor,
        });
        if self.undo.len() > STEPS {
            self.undo.remove(0);
        }
    }

    /// Changes the lines, and gives where the new text ends.
    fn swap(&mut self, from: Place, to: Place, text: &str) -> Place {
        let mut new = self.lines[from.line][..from.at].to_owned();
        new.push_str(text);
        let end = after(from, text);
        new.push_str(&self.lines[to.line][to.at..]);
        self.lines
            .splice(from.line..=to.line, new.split('\n').map(str::to_owned));
        self.color(from.line);
        end
    }

    fn go_back(&mut self, undo: bool) {
        self.goes_on = false;
        let step = if undo { self.undo.pop() } else { self.redo.pop() };
        let Some(step) = step else { return };
        self.changes += 1;
        if undo {
            self.swap(step.at, after(step.at, &step.new), &step.old);
            (self.cursor, self.anchor) = (step.cursor, step.anchor);
            self.redo.push(step);
        } else {
            let end = self.swap(step.at, after(step.at, &step.old), &step.new);
            (self.cursor, self.anchor) = (end, end);
            self.undo.push(step);
        }
        (self.column, self.show) = (None, true);
    }

    /// Finds out which lines lie in a long string, from this one on.
    fn color(&mut self, from: usize) {
        self.inside.resize(self.lines.len(), None);
        let mut now = if from == 0 { None } else { self.inside[from] };
        for i in from..self.lines.len() {
            self.inside[i] = now;
            now = parts(&self.lines[i], now, |_, _| {});
        }
    }

    /// Finds a text, from the cursor on and around the end. Selects it and says whether there is one.
    pub fn find(&mut self, what: &str, back: bool) -> bool {
        let what = lower(what);
        if what.is_empty() {
            return false;
        }
        let many = self.lines.len();
        let Range { start, end } = self.picked();
        for i in 0..=many {
            let line = if back {
                (start.line + many - i) % many
            } else {
                (end.line + i) % many
            };
            let text = &self.lines[line];
            let range = match (i, back) {
                (0, false) => end.at..text.len(),
                (0, true) => 0..start.at,
                _ => 0..text.len(),
            };
            let there = if back {
                found(&text[range.clone()], &what).last()
            } else {
                found(&text[range.clone()], &what).next()
            };
            if let Some(there) = there {
                let place = |at| Place {
                    line,
                    at: range.start + at,
                };
                self.select(place(there.start), place(there.end));
                return true;
            }
        }
        false
    }

    /// Changes what is selected if it is this text, and goes to the next one.
    pub fn replace_next(&mut self, what: &str, with: &str) -> bool {
        let is = !what.is_empty() && lower(&self.selected()) == lower(what);
        if is {
            self.insert(with);
        }
        self.find(what, false);
        is
    }

    /// Changes all there are, as one step, and says how many.
    pub fn replace_all(&mut self, what: &str, with: &str) -> usize {
        let (was, what, mut many) = (self.cursor, lower(what), 0);
        if what.is_empty() {
            return 0;
        }
        let change = |line: &String| {
            let (mut new, mut from) = (String::new(), 0);
            for there in found(line, &what) {
                new.push_str(&line[from..there.start]);
                new.push_str(with);
                (from, many) = (there.end, many + 1);
            }
            new + &line[from..]
        };
        let text = self.lines.iter().map(change).collect::<Vec<_>>().join("\n");
        if many == 0 {
            return 0;
        }
        self.set(&text);
        self.select(was, was);
        many
    }

    /// The lines with something selected in them. One that is only touched at its start doesn't count.
    fn rows(&self) -> Range<usize> {
        let Range { start, end } = self.picked();
        let last = if end.at == 0 && end.line > start.line {
            end.line
        } else {
            end.line + 1
        };
        start.line..last
    }

    /// Changes whole lines, and keeps them selected.
    fn change_rows(&mut self, change: impl Fn(&str) -> String) {
        let rows = self.rows();
        let new: Vec<String> = self.lines[rows.clone()].iter().map(|l| change(l)).collect();
        let (from, to) = (rows.start, rows.end - 1);
        let end = Place {
            line: to,
            at: self.lines[to].len(),
        };
        let one = self.cursor == self.anchor;
        let right = self.lines[from].len() - self.cursor.at.min(self.lines[from].len());
        self.goes_on = false;
        self.replace(Place { line: from, at: 0 }, end, &new.join("\n"));
        if one {
            let at = self.lines[from].len().saturating_sub(right);
            self.select(Place { line: from, at }, Place { line: from, at });
        } else {
            self.select(
                Place { line: from, at: 0 },
                Place {
                    line: to,
                    at: self.lines[to].len(),
                },
            );
        }
    }

    fn comment(&mut self) {
        let rows = self.rows();
        let full = |l: &&String| !l.trim().is_empty();
        let on = self.lines[rows.clone()]
            .iter()
            .filter(full)
            .all(|l| l.trim_start().starts_with('#'));
        let least = self.lines[rows]
            .iter()
            .filter(full)
            .map(|l| l.len() - l.trim_start().len())
            .min();
        let least = least.unwrap_or(0);
        self.change_rows(|l| match () {
            () if l.trim().is_empty() => l.into(),
            () if on => {
                let (before, rest) = l.split_at(l.len() - l.trim_start().len());
                let rest = rest.strip_prefix("# ").or(rest.strip_prefix('#')).unwrap_or(rest);
                format!("{before}{rest}")
            }
            () => {
                // blanks of another line can be of other lengths
                let (before, rest) = l.split_at(l.floor_char_boundary(least));
                format!("{before}# {rest}")
            }
        });
    }

    fn move_rows(&mut self, down: bool) {
        let rows = self.rows();
        if if down {
            rows.end >= self.lines.len()
        } else {
            rows.start == 0
        } {
            return;
        }
        let (cursor, anchor) = (self.cursor, self.anchor);
        let (from, to) = if down {
            (rows.start, rows.end)
        } else {
            (rows.start - 1, rows.end - 1)
        };
        let mut all = self.lines[from..=to].to_vec();
        if down {
            all.rotate_right(1);
        } else {
            all.rotate_left(1);
        }
        let end = Place {
            line: to,
            at: self.lines[to].len(),
        };
        self.goes_on = false;
        self.replace(Place { line: from, at: 0 }, end, &all.join("\n"));
        let go = |p: Place| Place {
            line: if down { p.line + 1 } else { p.line - 1 },
            ..p
        };
        self.select(go(anchor), go(cursor));
    }

    fn double(&mut self) {
        let rows = self.rows();
        let (cursor, anchor) = (self.cursor, self.anchor);
        let text = self.lines[rows.clone()].join("\n") + "\n";
        let start = Place {
            line: rows.start,
            at: 0,
        };
        self.goes_on = false;
        self.replace(start, start, &text);
        let go = |p: Place| Place {
            line: p.line + rows.len(),
            ..p
        };
        self.select(go(anchor), go(cursor));
    }

    /// The place one letter or one word on.
    fn step(&self, from: Place, right: bool, word: bool) -> Place {
        let line = &self.lines[from.line];
        if right {
            let Some(first) = line[from.at..].chars().next() else {
                let next = from.line + 1;
                return if next < self.lines.len() {
                    Place { line: next, at: 0 }
                } else {
                    from
                };
            };
            let mut at = from.at + first.len_utf8();
            if word {
                let rest = |at: usize, like: &dyn Fn(char) -> bool| {
                    line[at..].find(|c| !like(c)).map_or(line.len(), |x| at + x)
                };
                at = rest(at, &|c| sort(c) == sort(first));
                at = rest(at, &char::is_whitespace);
            }
            Place { at, ..from }
        } else {
            let before = &line[..from.at];
            let Some(last) = before.chars().next_back() else {
                return match from.line.checked_sub(1) {
                    Some(line) => Place {
                        line,
                        at: self.lines[line].len(),
                    },
                    None => from,
                };
            };
            if !word {
                return Place {
                    at: from.at - last.len_utf8(),
                    ..from
                };
            }
            let before = before.trim_end();
            let kind = before.chars().next_back().map(sort);
            let at = before
                .char_indices()
                .rev()
                .take_while(|(_, c)| Some(sort(*c)) == kind)
                .last();
            Place {
                at: at.map_or(0, |a| a.0),
                ..from
            }
        }
    }

    /// Writes something in place of the last letters before the cursor.
    pub fn complete(&mut self, typed: usize, text: &str) {
        let from = Place {
            at: self.cursor.at.saturating_sub(typed),
            ..self.cursor
        };
        self.select(from, self.cursor);
        self.insert(text);
    }

    fn go(&mut self, to: Place, extend: bool) {
        self.cursor = self.fit(to);
        if !extend {
            self.anchor = self.cursor;
        }
        (self.column, self.goes_on, self.show) = (None, false, true);
    }
}

fn after(at: Place, text: &str) -> Place {
    match text.rfind('\n') {
        Some(last) => Place {
            line: at.line + text.matches('\n').count(),
            at: text.len() - last - 1,
        },
        None => Place {
            at: at.at + text.len(),
            ..at
        },
    }
}

fn lower(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).collect()
}

/// Where a text that is in small letters lies in a line, whatever its letters are there.
fn found<'a>(line: &'a str, what: &'a str) -> impl Iterator<Item = Range<usize>> + 'a {
    // small letters can be longer or shorter, so it goes along the line itself
    let long = move |from: usize| {
        let mut rest = what;
        for (i, c) in line[from..].char_indices() {
            if rest.is_empty() {
                return Some(i);
            }
            for c in c.to_lowercase() {
                rest = rest.strip_prefix(c)?;
            }
        }
        rest.is_empty().then_some(line.len() - from)
    };
    let mut free = 0;
    line.char_indices().filter_map(move |(at, _)| {
        let there = at..at + long(at).filter(|_| at >= free)?;
        free = there.end;
        Some(there)
    })
}

/// Letters of one sort belong to one word.
fn sort(c: char) -> u8 {
    match c {
        c if c.is_whitespace() => 0,
        c if c.is_alphanumeric() || c == '_' => 1,
        _ => 2,
    }
}

const WORDS: &str = " and as assert async await break class continue def del elif else except finally for from global if import in is \
                     lambda nonlocal not or pass raise return try while with yield True False None match case ";

/// Cuts a line of Python into parts of one color. `inside` is the quote of the long string it begins in, and the answer the one
/// it ends in.
fn parts(line: &str, mut inside: Option<char>, mut part: impl FnMut(Range<usize>, Color)) -> Option<char> {
    let mut at = 0;
    while at < line.len() {
        let rest = &line[at..];
        if let Some(q) = inside {
            let three = [q; 3].iter().collect::<String>();
            let end = rest.find(&three).map(|e| e + 3);
            part(at..at + end.unwrap_or(rest.len()), t::CODE_TEXT);
            let Some(end) = end else { return inside };
            (inside, at) = (None, at + end);
            continue;
        }
        let first = rest.chars().next().unwrap_or(' ');
        let is_word = |c: char| c.is_alphanumeric() || c == '_';
        let (long, color) = match first {
            '#' => (rest.len(), t::CODE_NOTE),
            '"' | '\'' => {
                if rest[1..].starts_with([first; 2].iter().collect::<String>().as_str()) {
                    part(at..at + 3, t::CODE_TEXT);
                    (inside, at) = (Some(first), at + 3);
                    continue;
                }
                let mut end = rest.len();
                let mut skip = false;
                for (i, c) in rest.char_indices().skip(1) {
                    if skip {
                        skip = false;
                    } else if c == '\\' {
                        skip = true;
                    } else if c == first {
                        end = i + 1;
                        break;
                    }
                }
                (end, t::CODE_TEXT)
            }
            '@' => (
                rest[1..].find(|c| !is_word(c)).map_or(rest.len(), |e| e + 1),
                t::CODE_WORD,
            ),
            c if c.is_ascii_digit() => {
                let number = |c: char| is_word(c) || c == '.';
                (rest.find(|c| !number(c)).unwrap_or(rest.len()), t::CODE_NUMBER)
            }
            c if is_word(c) => {
                let end = rest.find(|c| !is_word(c)).unwrap_or(rest.len());
                let word = &rest[..end];
                let color = match () {
                    () if WORDS.contains(&format!(" {word} ")) => t::CODE_WORD,
                    () if word == "app" || line[..at].ends_with("app.") => t::CODE_APP,
                    () => t::VALUE,
                };
                (end, color)
            }
            _ => {
                let plain = |c: char| !is_word(c) && !"#\"'@".contains(c);
                (rest.find(|c| !plain(c)).unwrap_or(rest.len()), t::TEXT_SOFT)
            }
        };
        part(at..at + long, color);
        at += long;
    }
    inside
}

impl Ui {
    /// Shows a text of many lines, and lets the person write in it.
    pub fn code(&mut self, id: Id, r: Rect, code: &mut Code, how: CodeLook) -> CodeDid {
        let mut did = CodeDid::default();
        let touch = self.touch(id, r);
        self.stop(id, r);
        if touch.hover {
            self.asks.cursor = Cursor::Text;
        }
        if let Some(ActionData::Value(text)) = self.action(id, Action::SetValue).and_then(|a| a.data)
            && !how.fixed
        {
            code.set(&text);
            did.changed = true;
        }
        if touch.pressed {
            self.focus = Some(id);
        }
        let focus = self.focus == Some(id);
        let edge = if focus { t::AMBER } else { t::EDGE };
        self.framed(r, t::INPUT, edge, t::RADIUS);

        let high = Face::Mono.line(t::BODY) + 2.0;
        let letter = self.width("0", Face::Mono, t::BODY);
        let digits = code.lines.len().to_string().len().max(2) as f32;
        let gutter = if how.numbers { (digits + 2.0) * letter } else { 8.0 };
        let whole = r.inside(1.0);
        let mut inner = whole;
        inner.left(gutter);
        let page = (inner.h / high).floor().max(1.0) as usize;

        let covered = self.something_open() && self.layer == 0;
        if focus && !covered {
            let before = code.moved;
            for event in std::mem::take(&mut self.typed) {
                did.changed |= self.write_code(code, event, how.fixed, page, letter);
            }
            self.keys.retain(|k| !ours(k, how.fixed));
            if code.show && before == code.moved {
                code.moved = self.input.time;
            }
        }
        let scroll = id.and("lines");
        if std::mem::take(&mut code.show) {
            code.moved = self.input.time;
            let y = code.cursor.line as f32 * high;
            self.scroll_to(scroll, inner, y, y + high);
            let x = self.beside(&code.lines[code.cursor.line], code.cursor.at, letter);
            let wide = inner.w - 24.0;
            code.aside = code.aside.min((x - 20.0).max(0.0)).max(x - wide);
        }

        let all = code.lines.len() as f32 * high + 4.0;
        self.scroll(scroll, whole, all, |ui, top| {
            let over = ui.mouse().map(|[x, y]| {
                let line = (((y - top) / high).floor().max(0.0) as usize).min(code.lines.len() - 1);
                let at = ui.under(&code.lines[line], x - inner.x + code.aside, letter);
                Place { line, at }
            });
            if let Some(place) = over.filter(|_| touch.down && ui.held(Button::Left) || touch.pressed) {
                let times = ui.times(Button::Left);
                let extend = !touch.pressed || ui.input.shift;
                match times {
                    2 => {
                        let line = &code.lines[place.line];
                        let of = line[place.at..].chars().next().or(line.chars().next_back()).map(sort);
                        let from = line[..place.at]
                            .char_indices()
                            .rev()
                            .take_while(|(_, c)| Some(sort(*c)) == of);
                        let from = from.last().map_or(place.at, |f| f.0);
                        let to = line[place.at..]
                            .find(|c| Some(sort(c)) != of)
                            .map_or(line.len(), |t| place.at + t);
                        code.select(Place { at: from, ..place }, Place { at: to, ..place });
                        did.twice = Some(place.line);
                    }
                    3.. => {
                        let next = Place {
                            line: place.line + 1,
                            at: 0,
                        };
                        let end = Place {
                            at: usize::MAX,
                            ..place
                        };
                        let last = place.line + 1 == code.lines.len();
                        code.select(Place { at: 0, ..place }, if last { end } else { next });
                    }
                    _ if touch.pressed || ui.moved() != [0.0; 2] => code.go(place, extend),
                    _ => {}
                }
                code.show &= !touch.pressed; // the line under the mouse is seen already
                code.moved = ui.input.time;
            }

            let seen = ui.clipped();
            let first = ((seen.y - top) / high).max(0.0) as usize;
            let last = (((seen.bottom() - top) / high).ceil().max(0.0) as usize).min(code.lines.len());
            let picked = code.picked();
            let left = inner.x - code.aside;
            ui.within(inner, |ui| {
                for i in first..last {
                    let row = rect(inner.x, top + i as f32 * high, inner.w, high);
                    if how.wrong == Some(i + 1) {
                        ui.fill(row, t::CODE_WRONG, 0.0);
                    }
                    let line = &code.lines[i];
                    if picked.start < picked.end && (picked.start.line..=picked.end.line).contains(&i) {
                        let from = if i == picked.start.line { picked.start.at } else { 0 };
                        let to = if i == picked.end.line {
                            picked.end.at
                        } else {
                            line.len()
                        };
                        let (a, b) = (ui.beside(line, from, letter), ui.beside(line, to, letter));
                        let more = if i < picked.end.line { letter * 0.6 } else { 0.0 };
                        ui.fill(rect(left + a, row.y, b - a + more, high), t::PICKED_TEXT, 0.0);
                    }
                    let y = row.y + high / 2.0;
                    let cut = line.char_indices().nth(WIDEST).map_or(line.len(), |c| c.0);
                    let mut draw = |range: Range<usize>, color: Color| {
                        let x = left + ui.beside(line, range.start, letter);
                        let text = &line[range.start..range.end.min(cut).max(range.start)];
                        if x < inner.right() && !text.trim().is_empty() {
                            ui.write(x, y, &shown(text), Face::Mono, t::BODY, color);
                        }
                    };
                    match code.colors.get(i) {
                        Some(color) => draw(0..line.len(), *color),
                        None => drop(parts(line, code.inside.get(i).copied().flatten(), draw)),
                    }
                }
                if focus && (first..last).contains(&code.cursor.line) {
                    let x = left + ui.beside(&code.lines[code.cursor.line], code.cursor.at, letter);
                    let row = rect(x, top + code.cursor.line as f32 * high, 1.5, high);
                    if !code.compose.is_empty() {
                        let w = ui.width(&code.compose, Face::Mono, t::BODY);
                        ui.fill(rect(x, row.y, w, high), t::INPUT, 0.0);
                        ui.write(x, row.middle()[1], &code.compose, Face::Mono, t::BODY, t::VALUE);
                        ui.fill(rect(x, row.bottom() - 2.0, w, 1.0), t::AMBER, 0.0);
                    }
                    let blink = ui.input.time - code.moved;
                    if blink.rem_euclid(1.0) < 0.5 {
                        ui.fill(row, t::VALUE, 0.0);
                    }
                    ui.again(0.5 - blink.rem_euclid(0.5));
                    if !how.fixed {
                        ui.asks.typing = Some(row);
                    }
                }
            });
            if how.numbers {
                for i in first..last {
                    let text = (i + 1).to_string();
                    let x = inner.x - letter - text.len() as f32 * letter;
                    let y = top + (i as f32 + 0.5) * high;
                    let color = match () {
                        () if how.wrong == Some(i + 1) => t::ERROR,
                        () if focus && i == code.cursor.line => t::TEXT_SOFT,
                        () => t::TEXT_OFF,
                    };
                    ui.write(x, y, &text, Face::Mono, t::BODY, color);
                }
            }
        });
        self.say_code(id, r, code, how, focus);
        did
    }

    /// How far a place in a line is from its start.
    fn beside(&mut self, line: &str, at: usize, letter: f32) -> f32 {
        let before = &line[..at];
        if before.bytes().all(|b| (b' '..=b'~').contains(&b)) {
            before.len() as f32 * letter
        } else {
            self.width(&shown(before), Face::Mono, t::BODY)
        }
    }

    /// The place in a line that is nearest to this far from its start.
    fn under(&mut self, line: &str, x: f32, letter: f32) -> usize {
        if line.bytes().all(|b| (b' '..=b'~').contains(&b)) {
            return ((x / letter).round().max(0.0) as usize).min(line.len());
        }
        let mut before = 0.0;
        for (i, c) in line.char_indices().take(WIDEST) {
            let after = self.beside(line, i + c.len_utf8(), letter);
            if x < (before + after) / 2.0 {
                return i;
            }
            before = after;
        }
        line.len()
    }

    /// Takes one thing that was typed, and tells whether it changed the text.
    fn write_code(&mut self, code: &mut Code, event: Event, fixed: bool, page: usize, letter: f32) -> bool {
        match event {
            Event::Text(text) | Event::Paste(text) if !fixed => {
                let text = text.replace("\r\n", "\n").replace('\r', "\n").replace('\t', TAB);
                let text: String = text.chars().filter(|c| *c == '\n' || !c.is_control()).collect();
                code.compose.clear();
                if text.is_empty() {
                    return false;
                }
                let paused = self.input.time - code.moved > 1.0;
                code.goes_on &= !paused && !text.starts_with(char::is_whitespace) && text.len() < 5;
                let Range { start, end } = code.picked();
                code.replace(start, end, &text);
                code.goes_on = true;
                true
            }
            Event::Compose(text, _) if !fixed => {
                code.compose = text;
                false
            }
            Event::Key(k) => {
                let was = code.changes;
                self.code_key(code, &k, fixed, page, letter);
                was != code.changes
            }
            _ => false,
        }
    }

    fn code_key(&mut self, code: &mut Code, k: &Stroke, fixed: bool, page: usize, letter: f32) {
        let (cursor, shift) = (code.cursor, k.shift);
        let some = code.cursor != code.anchor;
        let home = {
            let line = &code.lines[cursor.line];
            let first = line.len() - line.trim_start().len();
            Place {
                at: if cursor.at == first { 0 } else { first },
                ..cursor
            }
        };
        let (start, end) = (Place::default(), code.end());
        match (&*k.key, k.ctrl, k.alt) {
            ("Left", ctrl, false) => {
                let to = if some && !shift && !ctrl {
                    code.picked().start
                } else {
                    code.step(cursor, false, ctrl)
                };
                code.go(to, shift);
            }
            ("Right", ctrl, false) => {
                let to = if some && !shift && !ctrl {
                    code.picked().end
                } else {
                    code.step(cursor, true, ctrl)
                };
                code.go(to, shift);
            }
            ("Up" | "Down" | "PageUp" | "PageDown", false, false) => {
                let by = if k.key.starts_with("Page") { page } else { 1 };
                let x = match code.column {
                    Some(x) => x,
                    None => self.beside(&code.lines[cursor.line], cursor.at, letter),
                };
                let line = if k.key.ends_with("Up") {
                    cursor.line.checked_sub(by)
                } else {
                    Some(cursor.line + by)
                };
                let to = match line {
                    None => start,
                    Some(line) if line >= code.lines.len() && by == 1 => end,
                    Some(line) => {
                        let line = line.min(code.lines.len() - 1);
                        let at = self.under(&code.lines[line], x, letter);
                        Place { line, at }
                    }
                };
                code.go(to, shift);
                code.column = Some(x);
            }
            ("Home", false, false) => code.go(home, shift),
            ("End", false, false) => {
                let at = code.lines[cursor.line].len();
                code.go(Place { at, ..cursor }, shift);
            }
            ("Home", true, false) => code.go(start, shift),
            ("End", true, false) => code.go(end, shift),
            ("A", true, false) => code.select(start, end),
            ("C" | "X", true, false) => {
                let cut = k.key == "X" && !fixed;
                if some {
                    self.asks.copy = Some(code.selected());
                    if cut {
                        code.insert("");
                    }
                } else {
                    // without a selection it is the whole line
                    self.asks.copy = Some(code.lines[cursor.line].clone() + "\n");
                    if cut {
                        let next = Place {
                            line: cursor.line + 1,
                            at: 0,
                        };
                        let to = if next.line < code.lines.len() { next } else { end };
                        code.select(Place { at: 0, ..cursor }, to);
                        code.insert("");
                    }
                }
            }
            _ if fixed => {}
            ("V", true, false) => self.asks.paste = true,
            ("Z", true, false) => code.go_back(!shift),
            ("Y", true, false) => code.go_back(false),
            ("D", true, false) => code.double(),
            ("/", true, false) => code.comment(),
            ("Up", false, true) => code.move_rows(false),
            ("Down", false, true) => code.move_rows(true),
            ("Tab", false, false) if shift => code.change_rows(|l| {
                let room = l.len() - l.trim_start_matches(' ').len();
                l[room.min(TAB.len())..].to_owned()
            }),
            ("Tab", false, false) if code.rows().len() > 1 => code.change_rows(|l| {
                if l.trim().is_empty() {
                    l.into()
                } else {
                    format!("{TAB}{l}")
                }
            }),
            ("Tab", false, false) => {
                let at = code.picked().start.at;
                code.insert(&TAB[at % TAB.len()..]);
            }
            ("Return", false, false) => {
                let at = code.picked().start;
                let before = &code.lines[at.line][..at.at];
                let room = before.len() - before.trim_start_matches(' ').len();
                let deeper = if before.trim_end().ends_with(':') { TAB } else { "" };
                let text = format!("\n{}{deeper}", &before[..room]);
                code.insert(&text);
            }
            ("Backspace" | "Delete", ctrl, false) => {
                let mut to = code.step(cursor, k.key == "Delete", ctrl);
                let before = &code.lines[cursor.line][..cursor.at];
                if k.key == "Backspace" && !ctrl && !before.is_empty() && before.bytes().all(|b| b == b' ') {
                    to.at = (cursor.at - 1) / TAB.len() * TAB.len(); // one step out
                }
                if !some {
                    code.select(to, cursor);
                }
                code.insert("");
            }
            _ => {}
        }
        code.moved = self.input.time;
    }

    fn say_code(&mut self, id: Id, r: Rect, code: &Code, how: CodeLook, focus: bool) {
        if !self.access_on {
            return;
        }
        self.parents_push();
        for (i, line) in code.lines.iter().enumerate().take(READ) {
            let mut words = vec![];
            let mut before = ' ';
            for (i, c) in line.chars().enumerate().take(256) {
                if before.is_whitespace() && !c.is_whitespace() {
                    words.push(i as u8);
                }
                before = c;
            }
            let text = format!("{line}\n");
            self.say(id.and(("line", i)), Role::TextRun, "", r, |n| {
                n.set_character_lengths(text.chars().map(|c| c.len_utf8() as u8).collect::<Vec<_>>());
                n.set_value(text);
                n.set_word_starts(words);
            });
        }
        let children = self.parents_pop();
        let place = |p: Place| TextPosition {
            node: NodeId(id.and(("line", p.line)).0),
            character_index: code.lines[p.line][..p.at].chars().count(),
        };
        let selection = TextSelection {
            anchor: place(code.anchor),
            focus: place(code.cursor),
        };
        let seen = code.cursor.line.max(code.anchor.line) < READ;
        self.say(id, Role::MultilineTextInput, how.label, r, |n| {
            n.set_children(children);
            n.set_value(code.lines[..code.lines.len().min(READ)].join("\n"));
            n.add_action(Action::Focus);
            if how.fixed {
                n.set_read_only();
            } else {
                n.add_action(Action::SetValue);
            }
            if focus && seen {
                n.set_text_selection(selection);
            }
        });
    }
}

/// A line as it is drawn: tabs of other editors take as much room as ours.
fn shown(text: &str) -> std::borrow::Cow<'_, str> {
    if text.contains('\t') {
        text.replace('\t', TAB).into()
    } else {
        text.into()
    }
}

/// The keys that are for the text and not for the rest of the window.
fn ours(k: &Stroke, fixed: bool) -> bool {
    let long = k.key.len() > 1;
    let writes = !k.ctrl && !k.alt && !(long && k.key.starts_with('F')) && k.key != "Escape";
    let both = ["A", "C", "Left", "Right", "Home", "End"];
    let edits = ["V", "X", "Z", "Y", "D", "/", "Backspace", "Delete"];
    let moves = k.alt && !k.ctrl && ["Up", "Down"].contains(&&*k.key);
    writes || k.ctrl && !k.alt && (both.contains(&&*k.key) || !fixed && edits.contains(&&*k.key)) || moves
}

impl TextField<'_> {
    /// One line in the letters of code.
    pub fn code(label: &str) -> TextField<'_> {
        TextField {
            label,
            face: Face::Mono,
            lines: false,
            framed: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(line: usize, at: usize) -> Place {
        Place { line, at }
    }

    /// Whatever is done to a text, undo gives it back letter for letter.
    #[test]
    fn every_change_can_be_taken_back() {
        let first = "def a():\n    b = 'ä'\n\n    return b";
        let mut code = Code::new(first);
        let mut seen = vec![first.to_owned()];
        let mut note = |code: &Code| seen.push(code.text());
        code.select(at(1, 0), at(3, 4));
        code.comment();
        assert_eq!(code.lines[1], "    # b = 'ä'");
        note(&code);
        code.comment();
        assert_eq!(code.text(), first);
        note(&code);
        code.select(at(1, 6), at(1, 6));
        code.move_rows(false);
        assert_eq!((&*code.lines[0], code.cursor), ("    b = 'ä'", at(0, 6)));
        note(&code);
        code.double();
        note(&code);
        code.select(at(0, 2), at(2, 3));
        code.insert("x\ny");
        note(&code);
        assert!(code.replace_all("b", "long") > 0);
        note(&code);
        while let Some(text) = seen.pop() {
            assert_eq!(code.text(), text);
            code.go_back(true);
        }
        assert_eq!(code.text(), first);
        for _ in 0..6 {
            code.go_back(false);
        }
        assert!(code.text().contains("return long"));
        let mut code = Code::new(" a\n\u{3000}b");
        code.select(at(0, 0), at(1, 4));
        code.comment();
        assert_eq!(code.text(), " # a\n# \u{3000}b");
    }

    #[test]
    fn finds_go_around_the_end_and_long_strings_over_lines() {
        let mut code = Code::new("one Two\n'''two\n#''' + 1 # two");
        assert_eq!(code.inside, [None, None, Some('\'')]);
        for place in [at(0, 7), at(1, 6), at(2, 14), at(0, 7)] {
            assert!(code.find("two", false));
            assert_eq!(code.cursor, place);
        }
        assert!(code.find("two", true) && code.cursor == at(2, 14));
        assert!(!code.find("three", false));
        let mut wide = Code::new("İ ẞ a = b");
        assert!(wide.find("A", false) && wide.selected() == "a");
        assert!(wide.find("ß", true) && wide.selected() == "ẞ");
        assert!(wide.replace_next("ß", "s"));
        assert_eq!((wide.replace_all("B", "c"), &*wide.text()), (1, "İ s a = c"));
        code.select(at(0, 7), at(0, 7));
        assert_eq!(
            (code.step(at(0, 7), false, true), code.step(at(0, 0), true, true)),
            (at(0, 4), at(0, 4))
        );
    }
}
