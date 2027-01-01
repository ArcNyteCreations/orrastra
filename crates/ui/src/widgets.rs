// SPDX-License-Identifier: GPL-3.0-or-later
//! Buttons, numbers, lists, menus. Each is one call that draws it, tells a screen reader about it and gives what the person
//! did.

use accesskit::{Action, Role, Toggled};

use crate::draw::{Quad, Rect, rect};
use crate::theme as t;
use crate::ui::{Button, Cursor, Id, Ui};
use crate::{Event, Face, TextField, Typed};

/// One line of a menu.
#[derive(Clone, Debug, Default)]
pub struct Item<'a> {
    pub text: &'a str,
    pub help: &'a str,
    pub keys: &'a str,
    pub icon: Option<&'a str>,
    /// Why it can't be used now.
    pub off: Option<&'a str>,
    pub on: Option<bool>,
    /// A line is drawn above it.
    pub line: bool,
}

/// A list longer than this one gets a field to find a line by typing.
const LONG: usize = 12;

impl Ui {
    /// The ground of anything that is pressed.
    fn key_cap(&mut self, r: Rect, touch: crate::Touch, on: bool) {
        let (ground, edge) = match () {
            () if on => (t::LATCH, t::AMBER),
            () if touch.down && touch.hover => (t::BUTTON_DOWN, t::BUTTON_EDGE),
            () if touch.hover => (t::BUTTON_HOVER, t::BUTTON_EDGE),
            () => (t::BUTTON, t::BUTTON_EDGE),
        };
        self.framed(r, ground, edge, t::RADIUS);
        if on {
            // seen without its color too
            let line = rect(r.x + r.w * 0.25, r.bottom() - 4.0, r.w * 0.5, 2.0);
            self.fill(line, t::AMBER, 1.0);
        }
    }

    /// Does something when pressed. `main` makes it stand out from those beside it, and is no state: a screen reader on Windows can't
    /// press a button that says it is on.
    pub fn button(&mut self, id: Id, r: Rect, label: &str, main: bool) -> bool {
        self.worded(id, r, label, main, None)
    }

    /// A button that stays on, until it or another one beside it is pressed.
    pub fn state_button(&mut self, id: Id, r: Rect, label: &str, on: bool) -> bool {
        self.worded(id, r, label, on, Some(on))
    }

    fn worded(&mut self, id: Id, r: Rect, label: &str, bright: bool, on: Option<bool>) -> bool {
        let touch = self.press(id, r);
        self.key_cap(r, touch, bright);
        self.centered(r.shrink(6.0, 0.0), label, Face::Plain, t::BODY, t::TEXT);
        self.say_button(id, label, r, on);
        touch.clicked
    }

    /// A small button that is on or off, with room for few letters. `label` is what a screen reader says.
    pub fn toggle(&mut self, id: Id, r: Rect, short: &str, label: &str, on: bool) -> bool {
        let (touch, turned) = self.turn(id, r, on);
        self.key_cap(r, touch, on);
        self.centered(r, short, Face::Plain, t::SMALL, t::TEXT);
        self.say_button(id, label, r, Some(on));
        turned
    }

    /// A button without a frame until the mouse is over it, with an icon. `off` says why it can't be used.
    pub fn tool(&mut self, id: Id, r: Rect, icon: &str, help: &str, on: bool, off: Option<&str>) -> bool {
        let touch = self.press(id, r);
        if on || touch.hover && off.is_none() {
            self.key_cap(r, touch, on);
        }
        let color = match () {
            () if off.is_some() => t::TEXT_OFF,
            () if on => t::AMBER,
            () => t::TEXT_SOFT,
        };
        self.icon(r, icon, 18.0, color);
        match off {
            Some(why) => self.why(id, r, touch.hover, help, why),
            None => self.tip(id, r, touch.hover, help),
        }
        let name = help.lines().next().unwrap_or_default();
        self.say(id, Role::Button, name, r, |n| {
            n.add_action(Action::Click);
            n.add_action(Action::Focus);
            if on {
                n.set_toggled(Toggled::True);
            }
            if off.is_some() {
                n.set_disabled();
            }
        });
        touch.clicked && off.is_none()
    }

    /// On or off. Gives whether the person turned it.
    pub fn check(&mut self, id: Id, r: Rect, label: &str, on: bool) -> bool {
        let (touch, turned) = self.turn(id, r, on);
        let boxed = rect(r.x, r.middle()[1] - 9.0, 18.0, 18.0);
        let edge = if touch.hover { t::TEXT_FAINT } else { t::BUTTON_EDGE };
        self.framed(boxed, if on { t::FILL } else { t::INPUT }, edge, t::RADIUS);
        if on {
            self.icon(boxed, "checkmark", 16.0, t::APP);
        }
        self.say(id, Role::CheckBox, label, r, |n| {
            n.add_action(Action::Click);
            n.add_action(Action::Focus);
            n.set_toggled(if on { Toggled::True } else { Toggled::False });
        });
        turned
    }

    /// One of several, from a list that opens.
    pub fn choice(&mut self, id: Id, r: Rect, label: &str, all: &[Item], now: usize) -> Option<usize> {
        let touch = self.press(id, r);
        if touch.clicked {
            self.open_list(id, r);
        }
        let wheel = if touch.hover && self.input.ctrl {
            self.wheel_over(r)[1]
        } else {
            0.0
        };
        self.key_cap(r, touch, false);
        let mut inner = r.shrink(8.0, 0.0);
        let arrow = inner.cut_right(16.0);
        self.icon(arrow, "tria_down", 14.0, t::TEXT_FAINT);
        let text = all.get(now).map_or("", |i| i.text);
        self.label(inner, text, Face::Plain, t::BODY, t::VALUE);
        self.say(id, Role::ComboBox, label, r, |n| {
            n.set_value(text);
            n.add_action(Action::Click);
            n.add_action(Action::Focus);
            n.set_expanded(touch.clicked);
        });
        if wheel != 0.0 && !all.is_empty() {
            let last = all.len() - 1;
            let next = match () {
                () if now > last => 0,
                () if wheel > 0.0 => now.saturating_sub(1),
                () => (now + 1).min(last),
            };
            return (next != now).then_some(next);
        }
        self.menu(id, all)
    }

    /// Shows a menu if it is open (see [`Ui::open`]), and gives the line that was chosen. In a long one, typing finds a line.
    pub fn menu(&mut self, id: Id, all: &[Item]) -> Option<usize> {
        if !self.is_open(id) {
            return None;
        }
        if self.query().is_empty() && all.len() <= LONG {
            // letters look for a line in a short one too
            let letters = |e: &Event| matches!(e, Event::Text(t) if !t.trim().is_empty());
            let typed = self.typed.iter().position(letters).map(|i| self.typed.remove(i));
            let (Some(Event::Text(text)), Some(popup)) = (typed, &mut self.popup) else {
                return self.lines(id, all, false);
            };
            (popup.query, popup.row) = (text, None); // the row was one of all the lines
        }
        let query = crate::half_width(self.query()).to_lowercase();
        let fits = |i: &usize| all[*i].text.to_lowercase().contains(&query);
        let some: Vec<usize> = (0..all.len()).filter(fits).collect();
        let shown: Vec<Item> = some.iter().map(|i| all[*i].clone()).collect();
        let chosen = self.lines(id, &shown, true).map(|i| some[i]);
        if let Some(popup) = self.popup.as_mut().filter(|p| p.id == id) {
            for line in [&mut popup.over, &mut popup.lit] {
                *line = line.and_then(|i| some.get(i).copied());
            }
        }
        chosen
    }

    /// The same for lines that were found by [`Ui::query`] already.
    pub fn found(&mut self, id: Id, all: &[Item]) -> Option<usize> {
        self.lines(id, all, true)
    }

    fn lines(&mut self, id: Id, all: &[Item], find: bool) -> Option<usize> {
        self.unzoomed(|ui| ui.lines_in_window(id, all, find))
    }

    fn lines_in_window(&mut self, id: Id, all: &[Item], find: bool) -> Option<usize> {
        let popup = self.popup.as_ref().filter(|p| p.id == id)?;
        let (by, mut row, by_hold) = (popup.by, popup.row, popup.by_hold);
        let width = |ui: &mut Ui, i: &Item| {
            let keys = ui.width(i.keys, Face::Plain, t::SMALL);
            ui.width(i.text, Face::Plain, t::BODY) + if keys > 0.0 { keys + 32.0 } else { 0.0 }
        };
        const NONE: &str = "Nothing has this in its name";
        let widest = match all {
            [] => self.width(NONE, Face::Plain, t::BODY),
            all => all.iter().map(|i| width(self, i)).fold(0.0, f32::max),
        };
        let icons = all.iter().any(|i| i.icon.is_some() || i.on.is_some());
        let before = if icons { 30.0 } else { 12.0 };
        let w = (widest + before + 16.0).max(by.w).max(120.0);
        let head = if find { 36.0 } else { 0.0 };
        let [ww, wh] = self.input.size;
        // One that is longer than the window goes on beside itself, a part with the next, as long as that has room.
        let room = if by.h == 0.0 {
            wh - 8.0
        } else {
            (wh - by.bottom()).max(by.y) - 4.0
        };
        let one = columns(all, f32::INFINITY);
        let (places, tall) = match columns(all, room - 8.0 - head) {
            (places, tall) if places.last().is_some_and(|p| (p.0 + 1) as f32 * w < ww - 8.0) => (places, tall),
            _ => one,
        };
        let many = places.last().map_or(1, |p| p.0 + 1);
        let (one, w) = (w, w * many as f32);
        let h = tall.max(t::ROW) + 8.0 + head;
        let x = by.x.min(ww - w - 4.0).max(4.0);
        // Where it doesn't fit it is scrolled: never over what opened it, which leads to the menus beside it.
        let (below, above) = (wh - by.bottom() - 4.0, by.y - 4.0);
        let area = if by.h == 0.0 && h > below && h > above {
            rect(x, 4.0, w, h.min(wh - 8.0)) // at the mouse there is nothing to cover
        } else if h <= below || below >= above {
            rect(x, by.bottom() + 2.0, w, h.min(below))
        } else {
            let tall = h.min(above);
            rect(x, by.y - 2.0 - tall, w, tall)
        };

        let usable = |i: usize| all[i].off.is_none();
        row = row.filter(|i| *i < all.len() && usable(*i)); // the lines can change while it is open
        for (key, by) in [("Down", 1), ("Up", all.len().saturating_sub(1))] {
            if self.key(key) && (0..all.len()).any(usable) {
                let mut at = row.unwrap_or(if by == 1 { all.len() - 1 } else { 0 });
                loop {
                    at = (at + by) % all.len();
                    if usable(at) {
                        break;
                    }
                }
                row = Some(at);
                let y = places[at].1;
                let seen = rect(0.0, 0.0, 0.0, area.h - 2.0 - head);
                self.scroll_to(id.and("menu"), seen, y, y + t::ROW + 6.0);
            }
        }
        let mut lit_line = None;
        let mut chosen = row
            .or_else(|| (0..all.len()).find(|i| find && usable(*i)))
            .filter(|_| self.key("Return"));
        if self.moved() != [0.0; 2] {
            row = None;
        }
        // pressed on what opens it, dragged to a line and let go there
        let mut let_go = false;
        if by_hold.is_some_and(|b| self.released[b as usize]) {
            let ([x, y], [from_x, from_y]) = (self.mouse().unwrap_or(self.start), self.start);
            let_go = (x - from_x).hypot(y - from_y) > 8.0;
        }
        let mut under = None;
        self.above(area, |ui| {
            ui.framed(area, t::PANEL, t::EDGE, t::PANEL_RADIUS);
            let mut inner = area.inside(1.0);
            if find {
                ui.find_line(id.and("find"), inner.top(head).shrink(4.0, 4.0));
            }
            if all.is_empty() {
                ui.centered(inner, NONE, Face::Plain, t::BODY, t::TEXT_OFF);
            }
            ui.group(id.and("menu"), Role::Menu, "", area, |ui| {
                ui.scroll(id.and("menu"), inner, h - 2.0 - head, |ui, top| {
                    for (i, (item, (column, y))) in all.iter().zip(&places).enumerate() {
                        let (x, y) = (area.x + *column as f32 * one, top + 3.0 + y);
                        if item.line && places[i].1 > 0.0 {
                            ui.fill(rect(x + 8.0, y - 5.0, one - 16.0, 1.0), t::EDGE, 0.0);
                        }
                        let r = rect(x + 4.0, y, one - 8.0, t::ROW);
                        let me = id.and(i);
                        let touch = ui.touch(me, r);
                        let over = ui.over(r);
                        if over {
                            under = Some(i);
                        }
                        let lit = (over || row == Some(i)) && item.off.is_none();
                        if lit {
                            lit_line = Some(i);
                            ui.fill(r, t::ROW_PICKED, t::RADIUS);
                        }
                        let color = if item.off.is_some() { t::TEXT_OFF } else { t::TEXT };
                        let mut inner = r.shrink(8.0, 0.0);
                        let mark = rect(r.x + 4.0, r.y, 18.0, r.h);
                        match (item.on, item.icon) {
                            (Some(true), _) => ui.icon(mark, "checkmark", 16.0, t::AMBER),
                            (_, Some(icon)) => ui.icon(mark, icon, 16.0, color),
                            _ => {}
                        }
                        inner.left(before - 12.0);
                        ui.label(inner, item.text, Face::Plain, t::BODY, color);
                        let keys = ui.width(item.keys, Face::Plain, t::SMALL);
                        ui.label(inner.cut_right(keys), item.keys, Face::Plain, t::SMALL, t::TEXT_FAINT);
                        match item.off {
                            Some(why) if item.help.is_empty() => ui.why(me, r, touch.hover, item.text, why),
                            Some(why) => ui.why(me, r, touch.hover, item.help, why),
                            None => ui.tip(me, r, touch.hover, item.help),
                        }
                        ui.say(me, Role::MenuItem, item.text, r, |n| {
                            n.add_action(Action::Click);
                            if let Some(on) = item.on {
                                n.set_toggled(on.into());
                            }
                            if item.off.is_some() {
                                n.set_disabled();
                            }
                        });
                        if (touch.clicked || let_go && over) && item.off.is_none() {
                            chosen = Some(i);
                        }
                    }
                });
            });
        });
        // typing Escape closed it, and what it was opened from is none
        if let Some(popup) = self.popup.as_mut().filter(|p| p.id == id) {
            (popup.row, popup.lit) = (row, lit_line);
            (popup.over, popup.is_menu) = (under, true);
            popup.by_hold = by_hold.filter(|b| !self.released[*b as usize]);
        }
        if chosen.is_some() {
            self.shut();
        }
        chosen
    }

    fn find_line(&mut self, id: Id, r: Rect) {
        if !self.typing(id) {
            let query = self.query().to_owned();
            self.begin_typing(id, &query, false);
        }
        let how = TextField {
            label: "Type to find",
            face: Face::Plain,
            lines: false,
            framed: true,
        };
        match (self.text_field(id, r, "", how), &mut self.popup) {
            (Some(Typed::Now(text)), Some(popup)) => {
                (popup.query, popup.row) = (text, None);
                self.again(0.0);
            }
            (Some(Typed::Back(_)), _) => self.shut(),
            _ => {}
        }
    }

    /// A part whose inside is `height` high. `inside` gets where that starts, and draws only what [`Ui::clipped`] shows.
    pub fn scroll<R>(&mut self, id: Id, r: Rect, height: f32, inside: impl FnOnce(&mut Ui, f32) -> R) -> R {
        let most = (height - r.h).max(0.0);
        let mut by = self.scrolls.get(&id).copied().unwrap_or(0.0).clamp(0.0, most);
        let bar = rect(r.right() - 10.0, r.y, 10.0, r.h);
        let long = (r.h / height.max(1.0) * r.h).max(24.0);
        let knob = |by: f32| rect(bar.x + 3.0, r.y + (r.h - long) * by / most, 5.0, long);
        let mut lit = false;
        if most > 0.0 {
            let touch = self.touch(id.and("bar"), bar);
            if touch.pressed && !knob(by).inside(-3.0).has(self.start) {
                by = (self.start[1] - r.y - long / 2.0) / (r.h - long) * most;
            } else if touch.down {
                by += self.moved()[1] / (r.h - long) * most;
            }
            by = by.clamp(0.0, most);
            lit = touch.hover || touch.down;
        }
        self.scrollers.push((id, r));
        // what is inside may ask for a stretch of itself to be seen, which counts from the next picture on
        self.scrolls.insert(id, by);
        let did = self.within(r, |ui| inside(ui, r.y - by.round()));
        by = self.scrolls.get(&id).copied().unwrap_or(by).clamp(0.0, most);
        self.scrollers.pop();
        if most > 0.0 {
            // the middle button takes hold of the panel itself
            if self.held(Button::Middle) && self.active.is_none_or(|a| a.0 == id) && r.has(self.start) {
                if self.over(r) || self.active.is_some() {
                    self.active = Some((id, Button::Middle));
                }
                by = (by - self.moved()[1]).clamp(0.0, most);
                self.asks.cursor = Cursor::Grab;
            }
            let wheel = self.wheel_over(r)[1];
            if wheel != 0.0 {
                by = (by - wheel * 3.0 * t::ROW).clamp(0.0, most);
                self.again(0.0);
            }
            let color = if lit { t::TEXT_OFF } else { t::BUTTON };
            self.quad(Quad::plain(self.px(knob(by)), color).round(self.at(2.5)));
        }
        self.scrolls.insert(id, by);
        did
    }

    /// Scrolls so that this stretch is seen.
    pub fn scroll_to(&mut self, id: Id, r: Rect, from: f32, to: f32) {
        let by = self.scrolls.entry(id).or_default();
        *by = by.min(from).max(to - r.h);
    }
}

/// In which column each line of a menu is and how far down, and how tall the tallest column gets. A part stays together if it can.
fn columns(all: &[Item], room: f32) -> (Vec<(usize, f32)>, f32) {
    const GAP: f32 = 9.0;
    let (mut column, mut y, mut tallest) = (0, 0.0f32, 0.0f32);
    let mut places = Vec::with_capacity(all.len());
    for (i, item) in all.iter().enumerate() {
        if item.line && y > 0.0 {
            let part = 1 + all[i + 1..].iter().take_while(|i| !i.line).count();
            let part = part as f32 * t::ROW;
            y += GAP;
            if y + part > room && part <= room {
                (column, y) = (column + 1, 0.0);
            }
        }
        if y + t::ROW > room && y > 0.0 {
            (column, y) = (column + 1, 0.0);
        }
        places.push((column, y));
        y += t::ROW;
        tallest = tallest.max(y);
    }
    (places, tallest)
}
