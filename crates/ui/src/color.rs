// SPDX-License-Identifier: GPL-3.0-or-later
//! A color: a swatch and its hex number, and a picker that opens. Colors are kept linear, and picked as they look on screen.

use accesskit::{Action, Role};

use crate::draw::{Color, Quad, Rect, rect};
use crate::eyedropper::{Dropped, EYEDROPPER, middle};
use crate::number::{Change, Numeric, What};
use crate::theme as t;
use crate::ui::{Button, Cursor, Event, Id, Ui};
use crate::{Face, TextField, Typed, Unit, reckon_all};

/// Red, green and blue, linear.
pub type Rgb = [f64; 3];

/// The picker that is open.
pub(crate) struct Mixing {
    id: Id,
    /// As it was when it opened.
    old: Rgb,
    /// Hue in degrees, saturation and value of the color on screen. Kept because gray has no hue of its own.
    hsv: [f64; 3],
    /// What it gave last.
    now: Rgb,
    /// All of it is one step to undo.
    number: u64,
}

const RECENT: usize = 9; // so many in a row, too
const SAVED: usize = 26;
const WIDE: f32 = 264.0;
const TALL: f32 = 326.0;
const ROW: f32 = 27.0; // of swatches
const CARRY: f32 = 6.0; // the mouse goes so far before a color goes along

pub(crate) fn on_screen(x: f64) -> f64 {
    let x = x.max(0.0);
    if x <= 0.0031308 {
        x * 12.92
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
    }
}

/// A number from 0 to 1 as screens have it, as light.
pub fn linear(x: f64) -> f64 {
    let x = x.max(0.0);
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}

fn to_hsv(rgb: Rgb) -> [f64; 3] {
    let [r, g, b] = rgb.map(on_screen);
    let (high, low) = (r.max(g).max(b), r.min(g).min(b));
    let wide = high - low;
    let hue = match () {
        () if wide <= 0.0 => 0.0,
        () if high == r => ((g - b) / wide).rem_euclid(6.0),
        () if high == g => (b - r) / wide + 2.0,
        () => (r - g) / wide + 4.0,
    };
    [hue * 60.0, if high > 0.0 { wide / high } else { 0.0 }, high]
}

/// The color on screen, not linear.
fn of_hsv([h, s, v]: [f64; 3]) -> Rgb {
    [5.0, 3.0, 1.0].map(|n: f64| {
        let k = (n + h / 60.0).rem_euclid(6.0);
        v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
    })
}

/// Rounded where nobody sees it, so that no dust is written to the file.
fn from_hsv(hsv: [f64; 3]) -> Rgb {
    of_hsv(hsv).map(|x| (linear(x) * 1e6).round() / 1e6)
}

pub(crate) fn screen(rgb: Rgb) -> Color {
    let [r, g, b] = rgb.map(|x| (x.clamp(0.0, 1.0) * 255.0).round() as u32);
    Color::hex(r << 16 | g << 8 | b)
}

fn hex(rgb: Rgb) -> String {
    let [r, g, b] = rgb.map(|x| (on_screen(x).min(1.0) * 255.0).round() as u32);
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// `#FF8800`, `f80`, or three linear numbers.
fn read(text: &str) -> Option<Rgb> {
    let digits = text.trim().trim_start_matches('#');
    let full: String = match digits.len() {
        3 => digits.chars().flat_map(|c| [c, c]).collect(),
        6 => digits.to_owned(),
        _ => String::new(),
    };
    if !full.is_empty() && full.bytes().all(|b| b.is_ascii_hexdigit()) {
        let all = u32::from_str_radix(&full, 16).ok()?;
        return Some([16, 8, 0].map(|at| linear(f64::from(all >> at & 255) / 255.0)));
    }
    reckon_all(text, &Unit::plain(""))?.try_into().ok()
}

impl Ui {
    /// A spot of it, to look at only.
    pub fn color_spot(&mut self, r: Rect, rgb: Rgb) {
        self.framed(r, screen(rgb.map(on_screen)), t::EDGE, t::RADIUS);
    }

    /// A color. `how` is for each of its three numbers.
    pub fn color(&mut self, id: Id, r: Rect, label: &str, now: Rgb, how: &Numeric) -> Option<Change> {
        let (low, high, mixed, off) = (how.low, how.high, how.mixed, how.off);
        let mut r = r;
        let dropped = self.dropped(id);
        let drops = self.sees_screen && off.is_none() && r.w > 110.0;
        if drops {
            let at = r.cut_right(22.0).center(20.0, 20.0);
            let on = self.has_eyedropper(id);
            if self.tool(id.and("eyedropper"), at, "eyedropper", EYEDROPPER, on, None) {
                self.starts_eyedropper(id);
            }
        }
        let touch = self.press(id, r);
        let fit = |rgb: Rgb| rgb.map(|x| x.clamp(low, high));
        let whole = |rgb: Rgb, drag| Change {
            what: What::Row(fit(rgb).to_vec()),
            drag,
            also: vec![],
        };
        let mut new = None;
        let changing =
            touch.clicked || touch.hover && !self.is_typing() && (self.key("Ctrl+V") || self.key("Backspace"));
        if let Some(why) = off.filter(|_| changing) {
            self.remark(id, why);
        } else if touch.clicked && self.carried.is_none() {
            self.drag += 1;
            self.mixing = Some(Mixing {
                id,
                old: now,
                hsv: to_hsv(now),
                now,
                number: (1 << 61) + self.drag,
            });
            self.open(id, r);
        }
        if touch.hover && !self.is_typing() && !self.is_open(id) {
            if self.key("Ctrl+C") || self.key("Ctrl+Alt+C") {
                self.asks.copy = Some(now.map(|x| x.to_string()).join(", "));
            }
            if off.is_none() && (self.key("Ctrl+V") || self.key("Ctrl+Alt+V")) {
                self.paste_into(id);
            }
            if drops && self.key("E") {
                self.starts_eyedropper(id);
            }
            if off.is_none() && self.key("Backspace") {
                new = Some(Change {
                    what: What::Default,
                    drag: None,
                    also: vec![],
                });
            }
        }
        if let Some(text) = self.pasted_text(id) {
            match read(&text) {
                Some(rgb) => new = Some(whole(rgb, None)),
                None => self.remark(id, "What was copied is no color. Try #FF8800, or three numbers"),
            }
        }
        let gone = self
            .mouse()
            .map_or(0.0, |[x, y]| (x - self.start[0]).hypot(y - self.start[1]));
        if touch.down && self.held(Button::Left) && gone > CARRY && !self.is_open(id) && !mixed {
            self.carried = Some(now);
        }
        let carried = self.carried.filter(|_| self.over(r) && !touch.down);
        if let Some(rgb) = carried.filter(|_| self.released[Button::Left as usize]) {
            match off {
                Some(why) => self.remark(id, why),
                None => new = Some(whole(rgb, None)),
            }
        }
        let mut over = carried.filter(|_| off.is_none());
        let mut taken = None;
        match dropped {
            Some(Dropped::Over(rgb)) => over = Some(rgb),
            Some(Dropped::Taken(all)) => taken = Some(middle(&all)),
            None => {}
        }
        if let Some(rgb) = taken.filter(|_| !self.is_open(id)) {
            new = Some(whole(rgb, None));
        }
        if self.carried.is_some() && touch.down {
            self.asks.cursor = Cursor::Grab;
            let [x, y] = self.mouse().unwrap_or_default();
            self.above(rect(x + 8.0, y + 8.0, 30.0, 20.0), |ui| {
                ui.framed(
                    rect(x + 8.0, y + 8.0, 30.0, 20.0),
                    screen(now.map(on_screen)),
                    t::VALUE,
                    2.0,
                );
            });
        }
        // what the field would get
        let now = over.unwrap_or(now);
        let ground = if off.is_some() { t::PANEL } else { t::INPUT };
        let edge = if touch.hover { t::BUTTON_EDGE } else { t::EDGE };
        self.framed(r, ground, edge, t::RADIUS);
        let mut inner = r.inside(3.0);
        let swatch = inner.left(44.0);
        self.over_picture(|ui| ui.fill(swatch, screen(now.map(on_screen)), 2.0));
        inner.left(8.0);
        // what is brighter than white has no hex number
        let bright = now.iter().any(|x| *x > 1.0);
        let text = match () {
            () if mixed && over.is_none() => "differs".into(),
            () if bright => now.map(|x| format!("{x:.2}")).join("  "),
            () => hex(now),
        };
        let color = if mixed || off.is_some() { t::TEXT_OFF } else { t::VALUE };
        self.label(inner, &text, Face::Mono, t::SMALL, color);
        self.show_remark(id, r);
        self.say(id, Role::ColorWell, label, r, |n| {
            n.set_value(text);
            n.add_action(Action::Click);
            n.add_action(Action::Focus);
        });
        let Some(mut m) = self.mixing.take_if(|m| m.id == id) else {
            return new;
        };
        // whoever types or drags in it takes Escape first
        if !self.is_typing() && self.scrub.is_none() && self.key("Escape") {
            self.shut();
            return Some(Change {
                what: What::Back(m.old.to_vec()),
                drag: Some(m.number),
                also: vec![],
            });
        }
        if !self.is_open(id) {
            // done: it is one of the last used from now on
            if m.now != m.old {
                self.recent.retain(|c| *c != m.now);
                self.recent.insert(0, m.now);
                self.recent.truncate(RECENT);
            }
            return new;
        }
        let by = self.in_window(r);
        let (mut rgb, said) = self.unzoomed(|ui| ui.mix(by, &mut m, how));
        if let Some(taken) = taken {
            rgb = Some(taken);
            m.hsv = to_hsv(taken);
        }
        if let Some((number, text)) = said {
            self.shut();
            return Some(Change {
                what: What::Says(text),
                drag: None,
                also: vec![number],
            });
        }
        if let Some(rgb) = rgb {
            m.now = fit(rgb);
            new = Some(whole(rgb, Some(m.number)));
        }
        self.mixing = Some(m);
        new
    }

    /// The picker itself, in the points of the window.
    fn mix(&mut self, by: Rect, m: &mut Mixing, of: &Numeric) -> (Option<Rgb>, Option<(Id, String)>) {
        let (low, high) = (of.low, of.high);
        let [ww, wh] = self.input.size;
        let x = (by.right() - WIDE).clamp(4.0, (ww - WIDE - 4.0).max(4.0));
        let below = by.bottom() + 4.0;
        let rows = self.recent.len().min(1) + self.swatches.len().min(SAVED) / RECENT + 1;
        let tall = TALL + ROW * rows as f32 + 6.0;
        let y = if below + tall > wh { by.y - tall - 4.0 } else { below };
        let area = rect(x, y.clamp(4.0, (wh - tall - 4.0).max(4.0)), WIDE, tall);
        let id = m.id;
        let (mut new, mut said) = (None, None);
        self.above(area, |ui| {
            ui.framed(area, t::PANEL, t::EDGE, t::PANEL_RADIUS);
            let mut inner = area.inside(10.0);
            let part = |at: f32, from: f32, long: f32| f64::from(((at - from) / long).clamp(0.0, 1.0));

            let square = inner.top(150.0);
            const STRIPS: usize = 64;
            let hue = m.hsv[0];
            let wide = square.w / STRIPS as f32;
            for i in 0..STRIPS {
                let s = (i as f64 + 0.5) / STRIPS as f64;
                let strip = ui.px(rect(square.x + i as f32 * wide, square.y, wide, square.h));
                ui.over_picture(|ui| ui.quad(Quad::plain(strip, screen(of_hsv([hue, s, 1.0]))).fade(Color::hex(0))));
            }
            let touch = ui.touch(id.and("square"), square);
            if let Some([x, y]) = ui.mouse().filter(|_| touch.down && ui.held(Button::Left)) {
                m.hsv[1] = part(x, square.x, square.w);
                m.hsv[2] = 1.0 - part(y, square.y, square.h);
                new = Some(from_hsv(m.hsv));
            }
            let dot = [
                square.x + m.hsv[1] as f32 * square.w,
                square.bottom() - m.hsv[2].min(1.0) as f32 * square.h,
            ];
            let ring = rect(dot[0] - 6.0, dot[1] - 6.0, 12.0, 12.0);
            ui.over_picture(|ui| ui.framed(ring, screen(m.now.map(on_screen)), t::VALUE, 6.0));

            inner.top(8.0);
            let bar = inner.top(16.0);
            let wide = bar.w / 72.0;
            for i in 0..72 {
                let color = screen(of_hsv([(i as f64 + 0.5) * 5.0, 1.0, 1.0]));
                let part = rect(bar.x + i as f32 * wide, bar.y, wide, bar.h);
                ui.over_picture(|ui| ui.fill(part, color, 0.0));
            }
            let touch = ui.touch(id.and("bar"), bar);
            if touch.hover || touch.down {
                ui.asks.cursor = Cursor::Wide;
            }
            if let Some([x, _]) = ui.mouse().filter(|_| touch.down && ui.held(Button::Left)) {
                m.hsv[0] = part(x, bar.x, bar.w) * 360.0;
                new = Some(from_hsv(m.hsv));
            }
            let at = bar.x + (m.hsv[0] / 360.0) as f32 * bar.w;
            ui.framed(rect(at - 3.0, bar.y - 2.0, 6.0, bar.h + 4.0), t::APP, t::VALUE, 2.0);

            inner.top(8.0);
            let mut row = inner.top(26.0);
            if ui.sees_screen {
                let at = row.cut_right(26.0).center(22.0, 22.0);
                if ui.tool(id.and("take"), at, "eyedropper", EYEDROPPER, false, None) {
                    ui.starts_eyedropper(id);
                }
            }
            let before = row.left(44.0);
            ui.over_picture(|ui| ui.fill(before, screen(m.old.map(on_screen)), 2.0));
            let touch = ui.touch(id.and("old"), before);
            ui.tip(id.and("old"), before, touch.hover, "As it was\nClick to go back to it");
            if touch.clicked {
                new = Some(m.old);
                m.hsv = to_hsv(m.old);
            }
            ui.over_picture(|ui| ui.fill(row.left(44.0), screen(m.now.map(on_screen)), 2.0));
            row.left(8.0);
            let how = TextField {
                label: "Hex",
                face: Face::Mono,
                lines: false,
                framed: true,
            };
            let text = hex(m.now);
            if let Some(Typed::Done(typed) | Typed::Enter(typed)) = ui.text_field(id.and("hex"), row, &text, how)
                && typed != text
            {
                match read(&typed) {
                    Some(rgb) => {
                        new = Some(rgb);
                        m.hsv = to_hsv(rgb);
                    }
                    None => ui.remark(id.and("hex"), "A color is written as #FF8800"),
                }
            }
            ui.show_remark(id.and("hex"), row);

            // linear as it is kept, and as it looks
            let numeric = |name: usize, high: f64, step: f64, unit| Numeric {
                low: if name == 0 { low } else { 0.0 },
                high,
                usual: Some([0.0, if name == 1 { 360.0 } else { 1.0 }]),
                stops: name != 0,
                step,
                decimals: 3,
                whole: false,
                unit: Unit::plain(unit),
                zero: "",
                mixed: false,
                off: None,
                edge: None,
                says: of.says.filter(|_| name == 0),
                name: None,
                along: &[],
                group: None,
                rungs: &[],
            };
            for (title, names, kind) in [
                ("Linear", ["Red", "Green", "Blue"], 0),
                ("On screen", ["Hue", "Saturation", "Value"], 1),
            ] {
                ui.label(inner.top(20.0), title, Face::Plain, t::SMALL, t::TEXT_FAINT);
                let mut row = inner.top(26.0);
                let w = (row.w - 8.0) / 3.0;
                for (i, name) in names.into_iter().enumerate() {
                    let (x, how) = match (kind, i) {
                        (0, _) => (m.now[i], numeric(0, high, 0.01, "")),
                        (_, 0) => (m.hsv[0], numeric(1, 360.0, 1.0, "°")),
                        _ => (m.hsv[i], numeric(2, 1e3, 0.01, "")),
                    };
                    let to = match ui.number(id.and(name), row.left(w), name, x, &how).map(|c| c.what) {
                        Some(What::To(to) | What::Slide { to, .. }) => Some(to),
                        Some(What::Add(by)) => Some(x + by),
                        Some(What::Times(by)) => Some(x * by),
                        Some(What::Row(all)) if kind == 0 && all.len() == 3 => {
                            new = Some([all[0], all[1], all[2]]);
                            None
                        }
                        Some(What::Says(text)) => {
                            said = Some((id.and(name), text));
                            None
                        }
                        _ => None,
                    };
                    row.left(4.0);
                    let Some(to) = to else { continue };
                    if kind == 0 {
                        let mut rgb = m.now;
                        rgb[i] = to;
                        new = Some(rgb);
                    } else {
                        m.hsv[i] = to;
                        new = Some(from_hsv(m.hsv));
                    }
                    if kind == 0 {
                        m.hsv = to_hsv(new.unwrap_or(m.now));
                    }
                }
            }

            inner.top(8.0);
            let (recent, saved) = (ui.recent.clone(), ui.swatches.clone());
            let mut chosen = None;
            let mut row = Rect::default();
            if !recent.is_empty() {
                row = inner.top(ROW);
            }
            for (i, rgb) in recent.into_iter().enumerate() {
                let help = "Used before. Right-click to save it";
                match ui.swatch(id.and(("recent", i)), &mut row, rgb, help) {
                    Some(Button::Left) => chosen = Some(rgb),
                    Some(_) => ui.asks.swatch = Some((rgb, true)),
                    None => {}
                }
            }
            row = inner.top(ROW);
            let add = row.left(22.0);
            row.left(5.0);
            let at = rect(add.x, add.y, 22.0, 22.0);
            let full = (saved.len() >= SAVED).then_some("There is no room for more. Right-click one to remove it");
            if ui.tool(
                id.and("save"),
                at,
                "add",
                "Save this color, for all scenes",
                false,
                full,
            ) && full.is_none()
            {
                ui.asks.swatch = Some((m.now, true));
            }
            for (i, rgb) in saved.into_iter().take(SAVED).enumerate() {
                if (i + 1) % RECENT == 0 {
                    row = inner.top(ROW);
                }
                let help = "Saved. Right-click to remove it";
                match ui.swatch(id.and(("saved", i)), &mut row, rgb, help) {
                    Some(Button::Left) => chosen = Some(rgb),
                    Some(_) => ui.asks.swatch = Some((rgb, false)),
                    None => {}
                }
            }
            if let Some(rgb) = chosen {
                new = Some(rgb);
                m.hsv = to_hsv(rgb);
            }
        });
        (new, said)
    }

    /// One of the colors at hand: which button took it.
    fn swatch(&mut self, id: Id, row: &mut Rect, rgb: Rgb, help: &str) -> Option<Button> {
        let at = row.left(22.0);
        row.left(5.0);
        let r = rect(at.x, at.y, 22.0, 22.0);
        let touch = self.touch(id, r);
        self.over_picture(|ui| ui.framed(r, screen(rgb.map(on_screen)), t::EDGE, 2.0));
        self.tip(id, r, touch.hover, &format!("{}\n{help}", hex(rgb)));
        self.say(id, Role::Button, &hex(rgb), r, |n| n.add_action(Action::Click));
        match () {
            () if touch.clicked => Some(Button::Left),
            () if touch.right => Some(Button::Right),
            () => None,
        }
    }

    /// What the clipboard held, for the field that asked for it with [`Ui::paste_into`].
    pub fn pasted_text(&mut self, id: Id) -> Option<String> {
        if self.pastes != Some(id) || self.is_typing() {
            return None;
        }
        let at = self.typed.iter().position(|e| matches!(e, Event::Paste(_)))?;
        self.pastes = None;
        match self.typed.remove(at) {
            Event::Paste(text) => Some(text),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_color_is_the_same_however_it_is_written() {
        for all in [0xff8800, 0x000000, 0xffffff, 0x3c7a01, 0x0000ff, 0x808080] {
            let text = format!("#{all:06X}");
            let rgb = read(&text).unwrap();
            assert_eq!(hex(rgb), text);
            let again = from_hsv(to_hsv(rgb));
            assert!((0..3).all(|i| (again[i] - rgb[i]).abs() < 2e-6), "{text}: {again:?}");
        }
        // half of the light is far more than half of the number
        assert_eq!(hex([0.5; 3]), "#BCBCBC");
        assert_eq!(read("0.2, 0.5, 4"), Some([0.2, 0.5, 4.0]));
        assert_eq!(read("orange"), None);
    }
}
