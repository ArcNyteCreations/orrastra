// SPDX-License-Identifier: GPL-3.0-or-later
//! Buttons, numbers, lists, menus. Each is one call that draws it, tells a screen reader about it and gives what the person
//! did.

use accesskit::{Action, ActionData, Role, Toggled};

use crate::draw::{Quad, Rect, rect};
use crate::theme as t;
use crate::ui::{Button, Cursor, Id, Scrub, Ui};
use crate::{Face, TextField, Typed, reckon};

/// What a number may be, and how it is shown.
#[derive(Clone, Copy, Debug)]
pub struct Numeric<'a> {
    pub low: f64,
    pub high: f64,
    /// Where it usually is: shown as a bar that fills up, and the way of a drag.
    pub usual: Option<[f64; 2]>,
    pub step: f64,
    pub decimals: usize,
    pub whole: bool,
    pub unit: &'a str,
}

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

impl Numeric<'_> {
    pub fn show(&self, x: f64) -> String {
        // more than three places only where they say something
        let few = self.decimals.min(3);
        let rough = (x * 1000.0).round() / 1000.0;
        let places = if (x - rough).abs() < 1e-9 { few } else { self.decimals };
        let mut text = format!("{x:.*}", if self.whole { 0 } else { places });
        if !self.unit.is_empty() {
            text += " ";
            text += self.unit;
        }
        text
    }

    /// What a field begins with when it is opened to type in.
    fn typed(&self, x: f64) -> String {
        format!("{x:.*}", if self.whole { 0 } else { self.decimals })
    }

    fn fit(&self, x: f64) -> f64 {
        let x = if self.whole { x.round() } else { x };
        x.clamp(self.low, self.high)
    }
}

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
    }

    pub fn button(&mut self, id: Id, r: Rect, label: &str, on: bool) -> bool {
        let touch = self.press(id, r);
        self.key_cap(r, touch, on);
        self.centered(r.shrink(6.0, 0.0), label, Face::Plain, t::BODY, t::TEXT);
        self.say_button(id, label, r, on.then_some(true));
        touch.clicked
    }

    /// A small button that is on or off, with room for few letters. `label` is what a screen reader says.
    pub fn toggle(&mut self, id: Id, r: Rect, short: &str, label: &str, on: bool) -> bool {
        let touch = self.press(id, r);
        self.key_cap(r, touch, on);
        self.centered(r, short, Face::Plain, t::SMALL, t::TEXT);
        self.say_button(id, label, r, Some(on));
        touch.clicked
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
        let tip = off.map_or(help.to_owned(), |why| format!("{help}\n{why}"));
        self.tip(id, r, touch.hover, &tip);
        self.say_button(id, help.lines().next().unwrap_or_default(), r, on.then_some(true));
        touch.clicked && off.is_none()
    }

    pub fn check(&mut self, id: Id, r: Rect, label: &str, on: bool) -> bool {
        let touch = self.press(id, r);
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
        touch.clicked
    }

    /// Drag it, click it and type, or step it with the arrow keys. While it is dragged, every change comes with the drag's
    /// number.
    pub fn number(&mut self, id: Id, r: Rect, label: &str, x: f64, how: &Numeric) -> Option<(f64, Option<u64>)> {
        if self.typing(id) {
            let field = TextField {
                label,
                face: Face::Mono,
                lines: false,
                framed: true,
            };
            return match self.text_field(id, r, "", field) {
                // left as it was offered: the exact number behind the rounded one stays
                Some(Typed::Done(text) | Typed::Enter(text)) if text == how.typed(x) => None,
                Some(Typed::Done(text) | Typed::Enter(text)) => reckon(&text, how.unit).map(|x| (how.fit(x), None)),
                _ => None,
            }
            .filter(|(new, _)| *new != x);
        }
        let touch = self.touch(id, r);
        self.stop(id);
        let mut new = None;
        if touch.hover {
            self.asks.cursor = Cursor::Wide;
        }
        if touch.pressed && self.held(Button::Left) {
            self.focus = Some(id);
            self.scrub = Some(Scrub {
                id,
                from: x,
                sent: x,
                by: 0.0,
                went: false,
            });
        }
        let moved = self.moved()[0];
        let (way, fine, steps) = (
            self.mouse().map_or(0.0, |m| m[0] - self.start[0]),
            self.input.shift,
            self.input.ctrl,
        );
        let mut scrub = self.scrub.take_if(|s| s.id == id);
        if let Some(s) = &mut scrub
            && !touch.pressed
        {
            s.went |= way.abs() > 3.0;
            // The usual range is one width of the field; without one, a pixel is a step.
            let pixel = how.usual.map_or(how.step, |[a, b]| (b - a) / f64::from(r.w));
            s.by += f64::from(moved) * pixel * if fine { 0.1 } else { 1.0 };
            if s.went {
                let round = 10f64
                    .powi(-(how.decimals as i32))
                    .max(how.step * if steps { 10.0 } else { 1.0 });
                let to = how.fit(((s.from + s.by) / round).round() * round);
                let to = format!("{to:.*}", how.decimals).parse().unwrap_or(to);
                // `x` can be a moment behind the hand.
                new = (to != s.sent).then_some((to, Some(self.drag)));
                s.sent = to;
                self.asks.cursor = Cursor::Wide;
            }
        }
        if touch.clicked && scrub.as_ref().is_none_or(|s| !s.went) || touch.focus && self.key("Return") {
            self.begin_typing(id, &how.typed(x), true);
            self.asks.again = Some(0.0);
        } else if touch.down {
            self.scrub = scrub;
        }
        if touch.focus {
            let by = [("Up", 1.0), ("Right", 1.0), ("Down", -1.0), ("Left", -1.0)];
            for (key, by) in by {
                if self.key(key) {
                    new = Some((how.fit(x + by * how.step.max(10f64.powi(-(how.decimals as i32)))), None));
                }
            }
        }
        for (action, by) in [(Action::Increment, 1.0), (Action::Decrement, -1.0)] {
            if self.action(id, action).is_some() {
                new = Some((how.fit(x + by * how.step), None));
            }
        }
        match self.action(id, Action::SetValue).and_then(|a| a.data) {
            Some(ActionData::NumericValue(to)) => new = Some((how.fit(to), None)),
            Some(ActionData::Value(text)) => new = reckon(&text, how.unit).map(|x| (how.fit(x), None)),
            _ => {}
        }

        let shown = new.map_or(x, |n| n.0);
        let edge = if touch.hover || touch.focus {
            t::BUTTON_EDGE
        } else {
            t::EDGE
        };
        self.framed(r, t::INPUT, edge, t::RADIUS);
        if let Some([low, high]) = how.usual
            && low >= how.low
            && how.high.is_finite()
        {
            let part = ((shown - low) / (high - low)).clamp(0.0, 1.0) as f32;
            let track = rect(r.x + 6.0, r.bottom() - 5.0, r.w - 12.0, 2.0);
            self.fill(track, t::EDGE, 1.0);
            self.fill(rect(track.x, track.y, track.w * part, 2.0), t::FILL, 1.0);
        }
        let (mut inner, mut text) = (r.shrink(6.0, 0.0), how.show(shown));
        let mut w = self.width(&text, Face::Mono, t::SMALL);
        if w > inner.w && !how.unit.is_empty() {
            // the number says more than its unit
            text = Numeric { unit: "", ..*how }.show(shown);
            w = self.width(&text, Face::Mono, t::SMALL);
        }
        self.label(inner.cut_right(w), &text, Face::Mono, t::SMALL, t::VALUE);
        self.say(id, Role::SpinButton, label, r, |n| {
            n.set_numeric_value(shown);
            n.set_min_numeric_value(how.low);
            n.set_max_numeric_value(how.high);
            n.set_numeric_value_step(how.step);
            for a in [
                Action::Focus,
                Action::Click,
                Action::SetValue,
                Action::Increment,
                Action::Decrement,
            ] {
                n.add_action(a);
            }
        });
        new
    }

    /// One of several, from a list that opens.
    pub fn choice(&mut self, id: Id, r: Rect, label: &str, all: &[Item], now: usize) -> Option<usize> {
        let touch = self.press(id, r);
        if touch.clicked {
            self.open(id, r);
        }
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
        self.menu(id, all)
    }

    /// The line of a menu that was clicked with the right button.
    pub fn asked_of(&mut self, menu: Id) -> Option<usize> {
        self.asked.take_if(|a| a.0 == menu).map(|a| a.1)
    }

    /// Shows a menu if it is open (see [`Ui::open`]), and gives the line that was chosen.
    pub fn menu(&mut self, id: Id, all: &[Item]) -> Option<usize> {
        let popup = self.popup.as_ref().filter(|p| p.id == id)?;
        let (by, mut row) = (popup.by, popup.row);
        let width = |ui: &mut Ui, i: &Item| {
            let keys = ui.width(i.keys, Face::Plain, t::SMALL);
            ui.width(i.text, Face::Plain, t::BODY) + if keys > 0.0 { keys + 32.0 } else { 0.0 }
        };
        let widest = all.iter().map(|i| width(self, i)).fold(0.0, f32::max);
        let icons = all.iter().any(|i| i.icon.is_some() || i.on.is_some());
        let before = if icons { 30.0 } else { 12.0 };
        let w = (widest + before + 16.0).max(by.w).max(120.0);
        let lines = all.iter().filter(|i| i.line).count() as f32;
        let h = all.len() as f32 * t::ROW + lines * 9.0 + 8.0;
        let [ww, wh] = self.input.size;
        let x = by.x.min(ww - w - 4.0).max(4.0);
        let y = if by.bottom() + h + 2.0 <= wh {
            by.bottom() + 2.0
        } else if by.y - h >= 2.0 {
            by.y - h - 2.0
        } else {
            4.0
        };
        let area = rect(x, y, w, h.min(wh - 8.0));

        let usable = |i: usize| all[i].off.is_none();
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
            }
        }
        let mut chosen = row.filter(|_| self.key("Return"));
        if self.moved() != [0.0; 2] {
            row = None;
        }
        self.above(area, |ui| {
            ui.framed(area, t::PANEL, t::EDGE, t::PANEL_RADIUS);
            ui.group(id.and("menu"), Role::Menu, "", area, |ui| {
                ui.scroll(id.and("menu"), area.inside(1.0), h - 2.0, |ui, top| {
                    let mut y = top + 3.0;
                    for (i, item) in all.iter().enumerate() {
                        if item.line {
                            ui.fill(rect(area.x + 8.0, y + 4.0, w - 16.0, 1.0), t::EDGE, 0.0);
                            y += 9.0;
                        }
                        let r = rect(area.x + 4.0, y, w - 8.0, t::ROW);
                        y += t::ROW;
                        let me = id.and(i);
                        let touch = ui.touch(me, r);
                        let lit = (touch.hover || row == Some(i)) && item.off.is_none();
                        if lit {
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
                        let tip = match item.off {
                            Some(why) if !item.help.is_empty() => format!("{}\n{why}", item.help),
                            Some(why) => why.to_owned(),
                            None => item.help.to_owned(),
                        };
                        ui.tip(me, r, touch.hover, &tip);
                        ui.say(me, Role::MenuItem, item.text, r, |n| {
                            n.add_action(Action::Click);
                            if item.off.is_some() {
                                n.set_disabled();
                            }
                        });
                        if touch.hover && ui.pressed(Button::Right) {
                            ui.asked = Some((id, i));
                        }
                        if touch.clicked && item.off.is_none() {
                            chosen = Some(i);
                        }
                    }
                });
            });
        });
        if let Some(popup) = &mut self.popup {
            popup.row = row;
        }
        if chosen.is_some() {
            self.shut();
        }
        chosen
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
        let did = self.within(r, |ui| inside(ui, r.y - by.round()));
        if most > 0.0 {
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

    /// The gap between two parts: drag it. Gives how far.
    pub fn split(&mut self, id: Id, r: Rect, wide: bool) -> f32 {
        let touch = self.touch(id, r);
        if touch.hover || touch.down {
            self.asks.cursor = if wide { Cursor::Wide } else { Cursor::Tall };
            let thin = if wide { r.center(2.0, r.h) } else { r.center(r.w, 2.0) };
            self.fill(thin, t::AMBER, 1.0);
        }
        if touch.down && !touch.pressed {
            self.moved()[usize::from(!wide)]
        } else {
            0.0
        }
    }
}
