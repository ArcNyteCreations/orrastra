// SPDX-License-Identifier: GPL-3.0-or-later
//! Fields that take text. The person's own text is kept here while they are at it, so nothing that happens to the scene can
//! take it from under their hands.

use accesskit::{Action, ActionData, NodeId, Role, TextPosition, TextSelection};
use parley::PlainEditor;

use crate::draw::{Quad, Rect, rect};
use crate::theme as t;
use crate::ui::{Button, Cursor, Event, Id, Ui};
use crate::{Face, Item, Text};

/// Every letter typed lays out the whole text again, so longer ones would hold up the window.
const LONGEST: usize = 50_000;

/// A text somebody is typing.
pub(crate) struct Editing {
    editor: PlainEditor<()>,
    first: String,
    /// To undo, with where the cursor was.
    old: Vec<(String, usize)>,
    /// To redo.
    undone: Vec<(String, usize)>,
    last: f64, // when it last changed or the cursor moved
    scale: f32,
    by: [f32; 2], // scrolled
    pub(crate) seen: bool,
    touched: bool,
}

/// What a right click on a text offers, and the key it stands for.
const EDITS: [(&str, &str); 4] = [
    ("Cut", "Ctrl+X"),
    ("Copy", "Ctrl+C"),
    ("Paste", "Ctrl+V"),
    ("Select All", "Ctrl+A"),
];

/// How a field looks and works.
#[derive(Clone, Copy)]
pub struct TextField<'a> {
    /// What it is for: read aloud, and shown while it is empty.
    pub label: &'a str,
    pub face: Face,
    /// Many lines, and Enter makes a new one.
    pub lines: bool,
    pub framed: bool,
}

/// What came of typing.
#[derive(Clone, Debug, PartialEq)]
pub enum Typed {
    /// The text so far.
    Now(String),
    /// The person went on to something else. What was typed stays.
    Done(String),
    /// Enter was pressed.
    Enter(String),
    /// Escape was pressed: the text is as it was before.
    Back(String),
}

impl Ui {
    /// Whether somebody types in this one.
    pub fn typing(&self, id: Id) -> bool {
        self.editors.contains_key(&id)
    }

    /// Starts typing in a field that is about to be shown.
    pub fn begin_typing(&mut self, id: Id, value: &str, all: bool) {
        let mut editing = Editing {
            editor: Text::editor(Face::Plain, 1.0, value),
            first: value.into(),
            old: vec![],
            undone: vec![],
            last: self.input.time,
            scale: 0.0,
            by: [0.0; 2],
            seen: true,
            touched: false,
        };
        let mut driver = editing.editor.driver(&mut self.text.fonts, &mut self.text.layouts);
        if all {
            driver.select_all();
        } else {
            driver.move_to_text_end();
        }
        self.editors.insert(id, editing);
        self.focus = Some(id);
    }

    /// The text that is being typed here, and where the cursor is in it.
    pub(crate) fn text_so_far(&self, id: Id) -> Option<(&str, usize)> {
        let e = &self.editors.get(&id)?.editor;
        Some((e.raw_text(), e.raw_selection().focus().index()))
    }

    /// Puts another text in place of what is being typed.
    pub(crate) fn retype(&mut self, id: Id, text: &str, at: usize) {
        let Some(e) = self.editors.get_mut(&id) else { return };
        let before = (e.editor.raw_text().to_owned(), e.editor.raw_selection().focus().index());
        e.old.push(before);
        e.undone.clear();
        e.editor.set_text(text);
        e.editor
            .driver(&mut self.text.fonts, &mut self.text.layouts)
            .move_to_byte(at);
        (e.last, e.touched) = (self.input.time, true);
    }

    /// A field with this text in it. Escape brings the old text back.
    pub fn text_field(&mut self, id: Id, r: Rect, value: &str, how: TextField) -> Option<Typed> {
        if value.len() > LONGEST && !self.typing(id) {
            self.framed(r, t::INPUT, t::EDGE, t::RADIUS);
            let text = "Too long to edit here";
            self.label(r.shrink(8.0, 0.0), text, Face::Plain, t::BODY, t::TEXT_OFF);
            self.say_field(id, r, text, how, None);
            return None;
        }
        let touch = self.touch(id, r);
        self.stop(id, r);
        if touch.hover {
            self.asks.cursor = Cursor::Text;
        }
        if let Some(set) = self.action(id, Action::SetValue)
            && let Some(ActionData::Value(text)) = set.data
        {
            return Some(Typed::Done(text.into()));
        }
        let focus = touch.pressed || touch.clicked || self.focus == Some(id);
        let fresh = focus && !self.typing(id);
        if fresh {
            self.begin_typing(id, value, !how.lines);
        }
        let Some(mut e) = self.editors.remove(&id) else {
            if how.framed {
                self.framed(r, t::INPUT, t::EDGE, t::RADIUS);
            }
            let inner = r.shrink(8.0, 0.0);
            match (value.is_empty(), how.lines) {
                (true, false) => drop(self.label(inner, how.label, how.face, t::BODY, t::TEXT_OFF)),
                (false, false) => drop(self.label(inner, value, how.face, t::BODY, t::VALUE)),
                (_, true) => self.within(r, |ui| {
                    let mut y = r.y + 15.0;
                    for line in value.split('\n').take(500) {
                        ui.write(inner.x, y, line, how.face, t::BODY, t::VALUE);
                        y += how.face.line(t::BODY);
                    }
                }),
            }
            self.say_field(id, r, value, how, None);
            return None;
        };

        let s = self.input.scale;
        if e.scale != s {
            e.scale = s;
            e.editor.set_scale(1.0);
            Text::dress(&mut e.editor, how.face, t::BODY * s);
        }
        let inner = r.shrink(8.0, if how.lines { 6.0 } else { 0.0 });
        let before = e.editor.raw_text().to_owned();
        let mut over: Option<fn(String) -> Typed> = None;
        let menu = id.and("edits");
        let on_menu = self.is_open(menu);
        if !on_menu {
            let left = touch.pressed && !self.pressed(Button::Right);
            self.follow_mouse(&mut e, r, inner, left && !fresh, how.lines && fresh);
            self.asks_menu(menu, r);
        } else if let Some(chosen) = self.menu(
            menu,
            &EDITS.map(|(text, keys)| Item {
                text,
                keys,
                ..Item::default()
            }),
        ) {
            let stroke = crate::Stroke {
                key: EDITS[chosen].1.trim_start_matches("Ctrl+").into(),
                ctrl: true,
                ..Default::default()
            };
            self.typed.push(Event::Key(stroke));
        }
        let away = (0..3).any(|b| self.pressed(Button::ALL[b])) && !self.over(r) && !on_menu;
        let gone = self.focus != Some(id) || away;
        if gone {
            if self.focus == Some(id) {
                self.focus = None;
            }
            over = Some(Typed::Done);
        } else {
            for event in std::mem::take(&mut self.typed) {
                over = self.type_in(&mut e, event, how.lines);
                if over.is_some() {
                    break;
                }
            }
            // What a field understands is not for the rest of the window.
            let under = self.layer == 0;
            self.keys.retain(|k| {
                let ours = !k.ctrl && !k.alt && !(k.key.len() > 1 && k.key.starts_with('F')) && k.key != "Tab";
                let edits = [
                    "A",
                    "C",
                    "V",
                    "X",
                    "Y",
                    "Z",
                    "Left",
                    "Right",
                    "Backspace",
                    "Delete",
                    "Home",
                    "End",
                ];
                !ours && !(k.ctrl && !k.alt && edits.contains(&&*k.key))
            });
            // A key for the window, such as Ctrl+S, means the scene with what was typed. (Ctrl and Alt together write letters.)
            // Ctrl, Shift or Alt going down is no key yet: Ctrl+Shift+Left starts with them. Nor is Caps Lock.
            let away = |k: &crate::Stroke| {
                let key = !k.is_held() && !k.key.ends_with("Lock");
                key && (k.ctrl != k.alt || k.key.len() > 1 && k.key.starts_with('F'))
            };
            if over.is_none() && under && !how.lines && !e.editor.is_composing() && self.keys.iter().any(away) {
                over = Some(Typed::Done);
            }
        }
        let text = e.editor.raw_text().to_owned();
        if text != before {
            e.last = self.input.time;
            e.touched = true;
        }
        self.touched = e.touched;
        self.show_typing(&mut e, id, r, inner, how);
        match over {
            Some(typed) => {
                if self.focus == Some(id) {
                    self.focus = None;
                }
                if self.keys.iter().any(|k| k.key == "Tab") {
                    self.left = Some(id);
                }
                self.asks.again = Some(0.0);
                let back = typed(String::new()) == Typed::Back(String::new());
                Some(typed(if back { e.first } else { text }))
            }
            None => {
                e.seen = true;
                self.editors.insert(id, e);
                (text != before).then_some(Typed::Now(text))
            }
        }
    }

    fn follow_mouse(&mut self, e: &mut Editing, r: Rect, inner: Rect, pressed: bool, first: bool) {
        let Some(mouse) = self.mouse() else { return };
        let at = self.origin(e, inner);
        let mouse_at = self.pixel(mouse);
        let p = [mouse_at[0] - at[0], mouse_at[1] - at[1]];
        let times = self.times(Button::Left);
        let extend = self.input.shift;
        // beyond its edge the text goes on by itself
        let beyond = self.held(Button::Left) && r.has(self.start) && !inner.has(mouse);
        if beyond {
            self.again(0.03);
        }
        let moved = self.moved() != [0.0; 2] || beyond;
        let drags = self.held(Button::Left) && moved && r.has(self.start);
        let mut driver = e.editor.driver(&mut self.text.fonts, &mut self.text.layouts);
        match (pressed || first, times) {
            (true, 2) => driver.select_word_at_point(p[0], p[1]),
            (true, 3..) => driver.select_hard_line_at_point(p[0], p[1]),
            (true, _) if extend => driver.shift_click_extension(p[0], p[1]),
            (true, 1) => driver.move_to_point(p[0], p[1]),
            _ if drags => driver.extend_selection_to_point(p[0], p[1]),
            _ => return,
        }
        e.last = self.input.time;
    }

    /// Where the text's corner is, in pixels.
    fn origin(&mut self, e: &mut Editing, inner: Rect) -> [f32; 2] {
        let ([x, top], [_, middle]) = (self.pixel([inner.x, inner.y]), self.pixel(inner.middle()));
        let layout = e.editor.layout(&mut self.text.fonts, &mut self.text.layouts);
        let y = if inner.h > 40.0 {
            top // many lines start at the top
        } else {
            (middle - layout.height() / 2.0).round()
        };
        [x.round() - e.by[0], y - e.by[1]]
    }

    fn type_in(&mut self, e: &mut Editing, event: Event, lines: bool) -> Option<fn(String) -> Typed> {
        let clean = |text: &str| -> String {
            let text = text.replace("\r\n", "\n").replace('\r', "\n");
            text.chars()
                .filter_map(|c| match c {
                    '\n' if lines => Some(c),
                    '\n' | '\t' if !lines => Some(' '),
                    '\t' => Some(c),
                    c => (!c.is_control()).then_some(c),
                })
                .collect()
        };
        let keep = |e: &mut Editing| {
            let now = (e.editor.raw_text().to_owned(), e.editor.raw_selection().focus().index());
            if e.old.last().is_none_or(|o| o.0 != now.0) {
                e.old.push(now);
            }
            e.undone.clear();
        };
        let time = self.input.time;
        let (fonts, layouts) = (&mut self.text.fonts, &mut self.text.layouts);
        match event {
            Event::Text(text) | Event::Paste(text) => {
                let text = clean(&text);
                if text.is_empty() {
                    return None;
                }
                // A word is one step to undo, not each letter.
                if time - e.last > 1.0 || text.starts_with(char::is_whitespace) || e.old.is_empty() || text.len() > 4 {
                    keep(e);
                }
                let mut d = e.editor.driver(fonts, layouts);
                d.clear_compose();
                d.insert_or_replace_selection(&text);
            }
            Event::Compose(text, cursor) => {
                if text.is_empty() {
                    e.editor.driver(fonts, layouts).clear_compose();
                } else {
                    e.editor.driver(fonts, layouts).set_compose(&text, cursor);
                }
            }
            Event::Key(k) if !e.editor.is_composing() => {
                if k.ctrl && matches!(&*k.key, "Z" | "Y") {
                    let forth = k.shift || k.key == "Y";
                    let (from, to) = if forth {
                        (&mut e.undone, &mut e.old)
                    } else {
                        (&mut e.old, &mut e.undone)
                    };
                    let now = (e.editor.raw_text().to_owned(), e.editor.raw_selection().focus().index());
                    while let Some((text, at)) = from.pop() {
                        if text != now.0 {
                            to.push(now);
                            e.editor.set_text(&text);
                            e.editor.driver(fonts, layouts).move_to_byte(at);
                            break;
                        }
                    }
                    return None;
                }
                if matches!((&*k.key, k.ctrl), ("Backspace" | "Delete", _) | ("X", true)) || k.key == "Return" && lines
                {
                    keep(e);
                }
                let picked = e.editor.selected_text().map(str::to_owned);
                let mut d = e.editor.driver(fonts, layouts);
                match (&*k.key, k.ctrl, k.shift) {
                    ("Escape", ..) => return Some(if lines { Typed::Done } else { Typed::Back }),
                    ("Tab", ..) => return Some(Typed::Done),
                    ("Return", false, _) if lines => d.insert_or_replace_selection("\n"),
                    ("Return", false, _) => return Some(Typed::Enter),
                    ("Left", false, false) => d.move_left(),
                    ("Left", false, true) => d.select_left(),
                    ("Left", true, false) => d.move_word_left(),
                    ("Left", true, true) => d.select_word_left(),
                    ("Right", false, false) => d.move_right(),
                    ("Right", false, true) => d.select_right(),
                    ("Right", true, false) => d.move_word_right(),
                    ("Right", true, true) => d.select_word_right(),
                    ("Up", _, false) => d.move_up(),
                    ("Up", _, true) => d.select_up(),
                    ("Down", _, false) => d.move_down(),
                    ("Down", _, true) => d.select_down(),
                    ("Home", false, false) => d.move_to_line_start(),
                    ("Home", false, true) => d.select_to_line_start(),
                    ("Home", true, false) => d.move_to_text_start(),
                    ("Home", true, true) => d.select_to_text_start(),
                    ("End", false, false) => d.move_to_line_end(),
                    ("End", false, true) => d.select_to_line_end(),
                    ("End", true, false) => d.move_to_text_end(),
                    ("End", true, true) => d.select_to_text_end(),
                    ("Backspace", false, _) => d.backdelete(),
                    ("Backspace", true, _) => d.backdelete_word(),
                    ("Delete", false, _) => d.delete(),
                    ("Delete", true, _) => d.delete_word(),
                    ("A", true, _) => d.select_all(),
                    ("X", true, _) => {
                        d.delete_selection();
                        self.asks.copy = picked;
                    }
                    ("C", true, _) => self.asks.copy = picked,
                    ("V", true, _) => self.asks.paste = true,
                    _ => return None,
                }
                e.last = time;
            }
            _ => {}
        }
        None
    }

    fn show_typing(&mut self, e: &mut Editing, id: Id, r: Rect, inner: Rect, how: TextField) {
        let s = self.input.scale;
        if how.framed {
            self.framed(r, t::INPUT, t::AMBER, t::RADIUS);
        }
        // Scrolls so that the cursor is seen.
        let at = self.origin(e, inner);
        let line = how.face.line(t::BODY) * s;
        let width = self.at(1.5).max(1.0);
        let cursor = e.editor.cursor_geometry(width);
        if let Some(c) = cursor {
            let [w, h] = [inner.w * s, inner.h * s];
            let (x0, y0) = (c.x0 as f32 - e.by[0], c.y0 as f32 - e.by[1]);
            if x0 < 0.0 || x0 + width > w {
                e.by[0] = (e.by[0] + if x0 < 0.0 { x0 } else { x0 + width - w }).max(0.0);
            }
            if how.lines && (y0 < 0.0 || y0 + line > h) && self.input.time == e.last {
                e.by[1] = (e.by[1] + if y0 < 0.0 { y0 } else { y0 + line - h }).max(0.0);
            }
        }
        if how.lines {
            let wheel = self.wheel_over(r)[1] * 3.0 * line;
            let all = e.editor.try_layout().map_or(0.0, |l| l.height());
            e.by[1] = (e.by[1] - wheel).clamp(0.0, (all - inner.h * s).max(0.0));
        }
        let at = {
            let new = self.origin(e, inner);
            if new == at { at } else { new }
        };
        let within = if how.lines {
            r.inside(1.0)
        } else {
            inner.shrink(-2.0, 0.0)
        };
        let selection = e.editor.selection_geometry();
        let layout = e.editor.layout(&mut self.text.fonts, &mut self.text.layouts).clone();
        let letters = self.text.place(&layout);
        let blink = self.input.time - e.last;
        self.within(within, |ui| {
            let clip = ui.clip_px();
            for (b, _) in selection {
                let r = rect(
                    at[0] + b.x0 as f32,
                    at[1] + b.y0 as f32,
                    (b.x1 - b.x0) as f32,
                    (b.y1 - b.y0) as f32,
                );
                ui.quad(Quad::plain(r, t::PICKED_TEXT));
            }
            letters.draw(at, t::VALUE, clip, ui.quads());
            if let Some(c) = cursor
                && blink.rem_euclid(1.0) < 0.5
            {
                let r = rect(
                    (at[0] + c.x0 as f32).round(),
                    at[1] + c.y0 as f32,
                    width.round(),
                    (c.y1 - c.y0) as f32,
                );
                ui.quad(Quad::plain(r, t::VALUE));
            }
            if e.editor.is_composing() {
                let b = e.editor.ime_cursor_area();
                let y = at[1] + b.y1 as f32 - width;
                ui.quad(Quad::plain(
                    rect(at[0] + b.x0 as f32, y, (b.x1 - b.x0) as f32, width),
                    t::AMBER,
                ));
            }
        });
        self.again(0.5 - blink.rem_euclid(0.5));
        let b = e.editor.ime_cursor_area();
        let [x, y] = [at[0] + b.x0 as f32 - self.shift[0], at[1] + b.y0 as f32 - self.shift[1]];
        let area = rect(x / s, y / s, (b.x1 - b.x0) as f32 / s, (b.y1 - b.y0) as f32 / s);
        self.asks.typing = Some(self.in_window(area));
        let text = e.editor.raw_text().to_owned();
        self.say_field(id, r, &text, how, Some((e, &layout, at)));
    }

    /// What a screen reader needs to read along letter by letter: each line, how long its letters are, and the cursor.
    fn say_field(
        &mut self,
        id: Id,
        r: Rect,
        text: &str,
        how: TextField,
        typing: Option<(&Editing, &parley::Layout<()>, [f32; 2])>,
    ) {
        if !self.access_on {
            return;
        }
        let role = if how.lines {
            Role::MultilineTextInput
        } else {
            Role::TextInput
        };
        let ranges: Vec<_> = match typing {
            Some((_, layout, _)) => layout.lines().map(|l| l.text_range()).collect(),
            None => std::iter::once(0..text.len()).collect(),
        };
        let place = |byte: usize| {
            let line = ranges.iter().rposition(|l| l.start <= byte).unwrap_or(0);
            let start = ranges.get(line).map_or(0, |l| l.start);
            TextPosition {
                node: NodeId(id.and(("line", line)).0),
                character_index: text.get(start..byte).map_or(0, |t| t.chars().count()),
            }
        };
        let picked = typing.map(|(e, ..)| {
            let s = e.editor.raw_selection();
            TextSelection {
                anchor: place(s.anchor().index()),
                focus: place(s.focus().index()),
            }
        });
        let shown = text.to_owned();
        self.parents_push();
        for (i, range) in ranges.iter().enumerate() {
            let line = &text[range.clone()];
            let lengths: Vec<u8> = line.chars().map(|c| c.len_utf8() as u8).collect();
            let mut before = ' ';
            let mut words = vec![];
            for (i, c) in line.chars().enumerate() {
                if before.is_whitespace() && !c.is_whitespace() && i < 256 {
                    words.push(i as u8);
                }
                before = c;
            }
            self.say(id.and(("line", i)), Role::TextRun, "", r, |n| {
                n.set_value(line);
                n.set_character_lengths(lengths);
                n.set_word_starts(words);
            });
        }
        let children = self.parents_pop();
        self.say(id, role, how.label, r, |n| {
            n.set_children(children);
            n.set_value(shown);
            n.add_action(Action::Focus);
            n.add_action(Action::Click);
            n.add_action(Action::SetValue);
            if let Some(picked) = picked {
                n.set_text_selection(picked);
            }
        });
    }
}
