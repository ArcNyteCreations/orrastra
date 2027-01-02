// SPDX-License-Identifier: GPL-3.0-or-later
//! What a person draws in a field: a ramp of colors, and a curve through points.

use accesskit::{Action, Role};

use crate::color::{Rgb, on_screen, screen};
use crate::draw::{Rect, rect};
use crate::eyedropper::Dropped;
use crate::number::{Change, Numeric, What};
use crate::theme as t;
use crate::ui::{Button, Cursor, Id, Touch, Ui};
use crate::{Face, Item, Unit};

/// What became of something drawn.
#[derive(Clone, Debug, PartialEq)]
pub enum Drawn<T> {
    /// All of it as it is now. What has the same number is one gesture, and each takes the place of the one before.
    To(Vec<T>, Option<u64>),
    /// That gesture was given up: all is as before it.
    Back(u64),
}

/// A color at a place from 0 to 1.
pub type RampStop = (f64, Rgb);
/// A point, and which of the ways to go through it.
pub type CurvePoint = ([f64; 2], usize);

/// A ramp or a curve, as the field gets it.
pub struct Drawing<'a, T> {
    pub label: &'a str,
    pub all: &'a [T],
    pub most: usize,
    /// Why it can't be changed.
    pub off: Option<&'a str>,
}

/// The field a person works in.
#[derive(Clone)]
pub(crate) struct Held<T> {
    id: Id,
    /// The stop or point that is picked.
    picked: usize,
    /// One is being dragged: the number of the gesture, all as it was before, and which of those it is.
    drag: Option<(u64, Vec<T>, usize)>,
    /// The drag went farther than a hand trembles.
    went: bool,
    /// What part of a curve is seen: from, and how much.
    seen: Option<[f64; 4]>,
}

/// Something with a place, by which it is kept in order.
trait Placed: Copy + PartialEq {
    fn x(&self) -> f64;
}

impl Placed for RampStop {
    fn x(&self) -> f64 {
        self.0
    }
}

impl Placed for CurvePoint {
    fn x(&self) -> f64 {
        self.0[0]
    }
}

/// All of them in order with `one` in the place of number `i`, or beside them. And which one that is then.
fn with<T: Placed>(all: &[T], i: Option<usize>, one: T) -> (Vec<T>, usize) {
    let mut new = all.to_vec();
    if let Some(i) = i {
        new.remove(i);
    }
    let at = new.partition_point(|o| o.x() < one.x());
    // of two at the same place the one that came from the left stays left
    let same = new[at..].iter().take_while(|o| o.x() == one.x()).count();
    let at = at + i.map_or(same, |i| same.min(i.saturating_sub(at)));
    new.insert(at, one);
    (new, at)
}

fn without<T: Placed>(all: &[T], i: usize) -> Vec<T> {
    let rest = all.iter().enumerate().filter(|(k, _)| *k != i);
    rest.map(|(_, one)| *one).collect()
}

fn part(at: f32, from: f32, long: f32) -> f64 {
    f64::from((at - from) / long.max(1.0))
}

/// Rounded where nobody sees it.
fn neat(x: f64) -> f64 {
    (x * 1e4).round() / 1e4
}

/// What a number field makes of `x`: the new number, or that a gesture was given up.
fn typed(x: f64, usual: f64, change: Change) -> Option<Drawn<f64>> {
    let to = match change.what {
        What::To(to) | What::Slide { to, .. } => to,
        What::Add(by) => x + by,
        What::Times(by) => x * by,
        What::Row(all) => *all.first()?,
        What::Default => usual,
        What::Back(_) => return change.drag.map(Drawn::Back),
        What::Says(_) => return None,
    };
    Some(Drawn::To(vec![to], change.drag))
}

fn numeric<'a>(low: f64, high: f64, off: Option<&'a str>) -> Numeric<'a> {
    Numeric {
        edge: None,
        low,
        high,
        usual: Some([0.0, 1.0]),
        stops: false,
        step: 0.01,
        decimals: 4,
        whole: false,
        unit: Unit::plain(""),
        zero: "",
        mixed: false,
        off,
        says: None,
        name: None,
        along: &[],
        group: None,
        rungs: &[],
    }
}

/// A ramp that goes through these colors as well as `most` stops can: first the ends, then wherever it is farthest off.
fn ramp_of(seen: &[Rgb], most: usize) -> Vec<RampStop> {
    const CLOSE: f64 = 0.02; // on screen; nobody sees less
    let last = seen.len().saturating_sub(1);
    let mut at = vec![0, last];
    at.dedup();
    while at.len() < most {
        let off = |k: usize| {
            let next = at.partition_point(|i| *i < k);
            let (from, to) = (at[next.saturating_sub(1)], at[next.min(at.len() - 1)]);
            let share = (k - from) as f64 / (to - from).max(1) as f64;
            let one = |c: usize| {
                let made = seen[from][c] + (seen[to][c] - seen[from][c]) * share;
                (on_screen(made) - on_screen(seen[k][c])).abs()
            };
            one(0).max(one(1)).max(one(2))
        };
        let all = (0..seen.len()).filter(|k| !at.contains(k)).map(|k| (off(k), k));
        match all.max_by(|a, b| a.0.total_cmp(&b.0)) {
            Some((off, k)) if off > CLOSE => at.insert(at.partition_point(|i| *i < k), k),
            _ => break,
        }
    }
    let place = |i: &usize| (neat(*i as f64 / last.max(1) as f64), seen[*i]);
    at.iter().map(place).collect()
}

const OFF_BAR: f32 = 34.0; // so far from the bar a stop falls off it
const NEAR: f32 = 9.0;

impl Ui {
    /// A row of buttons from the right. Gives which was pressed.
    fn drawn_buttons(&mut self, id: Id, head: Rect, off: Option<&str>, all: &[(&str, f32, &str)]) -> Option<usize> {
        let mut head = head;
        let mut pressed = None;
        for (i, (name, wide, help)) in all.iter().enumerate() {
            let (r, me) = (head.left(*wide).shrink(0.0, 1.0), id.and(*name));
            let did = if *name == "eyedropper" {
                self.tool(me, r, name, help, self.has_eyedropper(id), None)
            } else {
                self.button(me, r, name, false)
            };
            if did {
                match off {
                    Some(why) => self.remark(me, why),
                    None => pressed = Some(i),
                }
            }
            if *name != "eyedropper" {
                let hover = self.over(r);
                self.tip(me, r, hover, help);
            }
            self.show_remark(me, r);
            head.left(4.0);
        }
        pressed
    }

    /// A ramp of colors: buttons in `head`, and in `body` the bar with its stops, and the numbers of the one that is picked.
    /// `shown` is how it looks at even places.
    pub fn ramp(
        &mut self,
        id: Id,
        head: Rect,
        body: Rect,
        of: &Drawing<RampStop>,
        shown: &[Rgb],
    ) -> Option<Drawn<RampStop>> {
        let mut held = match self.ramp.take_if(|h| h.id == id) {
            Some(held) => held,
            None => Held::new(id),
        };
        let all = of.all;
        held.picked = held.picked.min(all.len().saturating_sub(1));
        let color_at = |x: f64| {
            let at = (x.clamp(0.0, 1.0) * (shown.len().max(1) - 1) as f64).round() as usize;
            shown
                .get(at)
                .copied()
                .unwrap_or_default()
                .map(|x| (x * 1e6).round() / 1e6)
        };
        let mut new = None;
        let tools = [
            (
                "+",
                24.0,
                "Add a color between this one and the next.\nCtrl+click on the bar adds one there",
            ),
            (
                "−",
                24.0,
                "Remove the color that is picked (Delete, or drag it off the bar)",
            ),
            ("Flip", 44.0, "Turn it round"),
            ("Even", 48.0, "Put all at even distances"),
            (
                "eyedropper",
                22.0,
                "Take a ramp from the screen\nDraw a line over any colors with the mouse button held. Esc stops",
            ),
        ];
        let tools = &tools[..if self.sees_screen { 5 } else { 4 }];
        match self.drawn_buttons(id, head, of.off, tools) {
            Some(4) => self.starts_eyedropper(id),
            Some(0) if all.len() >= of.most => self.remark(id, &format!("A ramp has {} colors at most", of.most)),
            Some(0) => {
                let i = held.picked;
                let from = all.get(i).map_or(0.0, |s| s.0);
                let to = match all.get(i + 1) {
                    Some(next) => next.0,
                    None if from < 1.0 => 1.0,
                    None => i.checked_sub(1).map_or(0.0, |i| all[i].0),
                };
                let at = neat((from + to) / 2.0);
                let (made, picked) = with(all, None, (at, color_at(at)));
                held.picked = picked;
                new = Some(Drawn::To(made, None));
            }
            Some(1) => new = self.remove(id, &mut held, all, 1, "A ramp keeps one color"),
            Some(2) => {
                let turned = all.iter().rev().map(|(at, color)| (neat(1.0 - at), *color));
                held.picked = all.len() - 1 - held.picked;
                new = Some(Drawn::To(turned.collect(), None));
            }
            Some(3) if all.len() > 1 => {
                let (from, to) = (all[0].0, all[all.len() - 1].0);
                let (from, to) = if to > from { (from, to) } else { (0.0, 1.0) };
                let step = (to - from) / (all.len() - 1) as f64;
                let even = all.iter().enumerate();
                let even = even.map(|(i, s)| (neat(from + step * i as f64), s.1));
                new = Some(Drawn::To(even.collect(), None));
            }
            _ => {}
        }

        if let Some(Dropped::Taken(seen)) = self.dropped(id) {
            held.picked = 0;
            new = Some(Drawn::To(ramp_of(&seen, of.most), None));
        }

        let mut body = body;
        let strip = body.top(38.0).shrink(6.0, 0.0);
        let bar = rect(strip.x, strip.y, strip.w, 24.0);
        let place = |at: f64| bar.x + at.clamp(0.0, 1.0) as f32 * bar.w;
        let area = rect(strip.x - 6.0, strip.y, strip.w + 12.0, strip.h);
        let touch = self.press(id, area);
        if let Some([x, y]) = self.mouse() {
            let near = |s: &RampStop| (place(s.0) - x).abs();
            let nearest = (0..all.len()).min_by(|a, b| near(&all[*a]).total_cmp(&near(&all[*b])));
            let at = neat(part(x, bar.x, bar.w).clamp(0.0, 1.0));
            if touch.hover && of.off.is_none() {
                let on = nearest.is_some_and(|i| near(&all[i]) <= NEAR);
                self.asks.cursor = if on || self.input.ctrl {
                    Cursor::Hand
                } else {
                    Cursor::Arrow
                };
            }
            if touch.pressed && self.pressed(Button::Left) {
                if of.off.is_some() {
                    self.remark(id, of.off.unwrap_or_default());
                } else if self.input.ctrl && all.len() < of.most {
                    let (made, picked) = with(all, None, (at, color_at(at)));
                    self.begins(&mut held, &made, picked);
                    new = Some(Drawn::To(made, held.drag.as_ref().map(|d| d.0)));
                } else if self.input.ctrl {
                    self.remark(id, &format!("A ramp has {} colors at most", of.most));
                } else if let Some(i) = nearest.filter(|i| near(&all[*i]) <= NEAR) {
                    // of several at one place the last can be drawn to the right, the first to the left
                    self.begins(&mut held, all, i);
                } else if let Some(i) = nearest {
                    held.picked = i;
                }
            } else if let Some((number, before, i)) = self.dragged(&mut held, touch) {
                let gone = y < bar.y - OFF_BAR || y > strip.bottom() + OFF_BAR;
                let made = if gone && before.len() > 1 {
                    without(&before, i)
                } else {
                    let (made, picked) = with(&before, Some(i), (at, before[i].1));
                    held.picked = picked;
                    made
                };
                if made != all {
                    new = Some(Drawn::To(made, Some(number)));
                }
            }
        }
        // what is still on its way doesn't count any more
        new = self.gives_up(&mut held).or(new);
        if of.off.is_none() && self.wants_away(id, area) {
            new = self.remove(id, &mut held, all, 1, "A ramp keeps one color");
        }

        self.framed(bar, t::INPUT, t::EDGE, 2.0);
        let inside = bar.inside(1.0);
        let wide = inside.w / shown.len().max(1) as f32;
        for (i, rgb) in shown.iter().enumerate() {
            let strip = rect(inside.x + i as f32 * wide, inside.y, wide + 0.5, inside.h).both(&inside);
            self.over_picture(|ui| ui.fill(strip, screen(rgb.map(on_screen)), 0.0));
        }
        for (i, (at, rgb)) in all.iter().enumerate() {
            let x = place(*at);
            let (ring, wide) = if i == held.picked {
                (t::VALUE, 12.0)
            } else {
                (t::TEXT_OFF, 9.0)
            };
            self.over_picture(|ui| ui.line([x, bar.y + 1.0], [x, bar.bottom() + 2.0], 1.0, ring));
            let knob = rect(x - wide / 2.0, bar.bottom() + 1.0, wide, 12.0);
            self.over_picture(|ui| ui.framed(knob, screen(rgb.map(on_screen)), ring, 2.0));
        }
        self.show_remark(id, area);
        self.say(id, Role::ColorWell, of.label, area, |n| {
            n.set_value(format!("{} colors", all.len()));
            n.add_action(Action::Focus);
        });
        self.tip(
            id.and("bar"),
            bar,
            touch.hover && held.drag.is_none(),
            "Drag a color along the bar, or off it to remove it.\nCtrl+click adds one",
        );

        body.top(2.0);
        let mut row = body.top(24.0);
        if let Some((at, rgb)) = all.get(held.picked).copied() {
            let i = held.picked;
            let which = format!("{} of {}", i + 1, all.len());
            self.label(row.left(52.0), &which, Face::Plain, t::SMALL, t::TEXT_FAINT);
            let how = numeric(0.0, 1.0, of.off);
            let change = self.number(id.and("place"), row.left((row.w - 6.0) * 0.4), "Position", at, &how);
            match change.and_then(|c| typed(at, 0.0, c)) {
                Some(Drawn::To(to, drag)) => {
                    let (made, picked) = with(all, Some(i), (to[0].clamp(0.0, 1.0), rgb));
                    held.picked = picked;
                    new = Some(Drawn::To(made, drag));
                }
                Some(Drawn::Back(number)) => new = Some(Drawn::Back(number)),
                None => {}
            }
            row.left(6.0);
            let how = numeric(0.0, 1e6, of.off);
            if let Some(change) = self.color(id.and("color"), row, "Color", rgb, &how) {
                let mut made = all.to_vec();
                match change.what {
                    What::Row(to) if to.len() == 3 => {
                        made[i].1 = [to[0], to[1], to[2]];
                        new = Some(Drawn::To(made, change.drag));
                    }
                    What::Back(_) => new = change.drag.map(Drawn::Back),
                    _ => {}
                }
            }
        }
        if touch.pressed || new.is_some() || held.drag.is_some() || self.ramp.is_none() {
            self.ramp = Some(held);
        }
        new
    }

    /// A curve: buttons in `head`, and in `body` the graph, and the numbers of the point that is picked. `line` is how high it goes at
    /// even places from the first point to the last, `ways` are the ways through a point.
    #[allow(clippy::too_many_arguments)] // it is a field with a list of its own
    pub fn curve(
        &mut self,
        id: Id,
        head: Rect,
        body: Rect,
        of: &Drawing<CurvePoint>,
        line: &[f32],
        ways: &[&str],
        ready: &[(&str, &[CurvePoint])],
    ) -> Option<Drawn<CurvePoint>> {
        let mut held = match self.curve.take_if(|h| h.id == id) {
            Some(held) => held,
            None => Held::new(id),
        };
        let all = of.all;
        held.picked = held.picked.min(all.len().saturating_sub(1));
        let mut new = None;

        // all of its points and the square from 0 to 1
        let usual = || {
            let ends = |k: usize| {
                let on = all.iter().map(|p| p.0[k]);
                let (low, high) = on.fold((0.0f64, 1.0f64), |(l, h), x| (l.min(x), h.max(x)));
                (low - (high - low) * 0.05, (high - low) * 1.1)
            };
            let ((x, w), (y, h)) = (ends(0), ends(1));
            [x, y, w, h]
        };
        // while a point is dragged the graph stays where it is
        let mut seen = held.seen.unwrap_or_else(usual);
        let closer = |seen: [f64; 4], much: f64, at: [f64; 2]| {
            let [x, y, w, h] = seen;
            let (nw, nh) = ((w * much).clamp(1e-3, 1e9), (h * much).clamp(1e-3, 1e9));
            [x + (w - nw) * at[0], y + (h - nh) * at[1], nw, nh]
        };

        let mut head = head;
        let shapes = head.cut_right(26.0).shrink(0.0, 1.0);
        head.cut_right(4.0);
        let tools = [
            (
                "+",
                24.0,
                "Add a point between this one and the next.\nCtrl+click in the graph adds one there",
            ),
            ("−", 24.0, "Remove the point that is picked (Delete)"),
            ("In", 28.0, "See less of the graph, closer (Ctrl+wheel)"),
            ("Out", 34.0, "See more of the graph (Ctrl+wheel)"),
            (
                "All",
                28.0,
                "See all of the graph (Home). The middle mouse button moves it",
            ),
        ];
        let height = |x: f64| {
            let (low, high) = (all[0].0[0], all[all.len() - 1].0[0]);
            let at = ((x - low) / (high - low).max(1e-9)).clamp(0.0, 1.0) * (line.len().max(1) - 1) as f64;
            let near = |i: f64| f64::from(line.get(i as usize).copied().unwrap_or_default());
            near(at.floor()) + (near(at.ceil()) - near(at.floor())) * at.fract()
        };
        let full = format!("A curve has {} points at most", of.most);
        match self.drawn_buttons(id, head, None, &tools) {
            Some(0 | 1) if of.off.is_some() => self.remark(id, of.off.unwrap_or_default()),
            Some(0) if all.len() >= of.most => self.remark(id, &full),
            Some(0) => {
                let i = held.picked.min(all.len().saturating_sub(2));
                let x = neat((all[i].0[0] + all[i + 1].0[0]) / 2.0);
                let (made, picked) = with(all, None, ([x, neat(height(x))], 0));
                held.picked = picked;
                new = Some(Drawn::To(made, None));
            }
            Some(1) => new = self.remove(id, &mut held, all, 2, "A curve keeps two points"),
            Some(2) => seen = closer(seen, 0.7, [0.5; 2]),
            Some(3) => seen = closer(seen, 1.0 / 0.7, [0.5; 2]),
            Some(4) => seen = usual(),
            _ => {}
        }
        let me = id.and("ready");
        let items: Vec<Item> = ready
            .iter()
            .map(|(text, _)| Item {
                text,
                ..Item::default()
            })
            .collect();
        if self.tool(me, shapes, "collapsemenu", "Ready curves", false, of.off) {
            self.open(me, shapes);
        }
        if let Some(i) = self.menu(me, &items) {
            held.picked = 0;
            new = Some(Drawn::To(ready[i].1.to_vec(), None));
            seen = [-0.05, -0.05, 1.1, 1.1];
        }

        let mut body = body;
        let graph = body.top(150.0);
        let to_screen = |[x, y]: [f64; 2], [sx, sy, w, h]: [f64; 4]| {
            [
                graph.x + ((x - sx) / w) as f32 * graph.w,
                graph.bottom() - ((y - sy) / h) as f32 * graph.h,
            ]
        };
        let touch = self.press(id, graph);
        let turned = if self.input.ctrl {
            self.wheel_over(graph)[1]
        } else {
            0.0
        };
        if let Some([x, y]) = self.mouse() {
            let share = [part(x, graph.x, graph.w), 1.0 - part(y, graph.y, graph.h)];
            if turned != 0.0 {
                seen = closer(seen, 0.8f64.powf(f64::from(turned)), share);
            }
            if touch.down && self.held(Button::Middle) {
                let [dx, dy] = self.moved();
                seen[0] -= f64::from(dx / graph.w) * seen[2];
                seen[1] += f64::from(dy / graph.h) * seen[3];
            }
            if touch.hover && self.key("Home") {
                seen = usual();
            }
            let at = [0, 1].map(|k| neat(seen[k] + share[k] * seen[k + 2]));
            let near = |p: &CurvePoint| {
                let [px, py] = to_screen(p.0, seen);
                (px - x).hypot(py - y)
            };
            let nearest = (0..all.len()).min_by(|a, b| near(&all[*a]).total_cmp(&near(&all[*b])));
            let nearest = nearest.filter(|i| near(&all[*i]) <= NEAR);
            // a press on the line itself also makes a point
            let on_line = (to_screen([at[0], height(at[0])], seen)[1] - y).abs() < 5.0;
            let adds = nearest.is_none() && (self.input.ctrl || on_line);
            if touch.hover && of.off.is_none() {
                self.asks.cursor = match () {
                    () if nearest.is_some() => Cursor::Hand,
                    () if adds => Cursor::Cross,
                    () => Cursor::Arrow,
                };
            }
            if touch.pressed && self.pressed(Button::Left) {
                match nearest {
                    _ if of.off.is_some() => self.remark(id, of.off.unwrap_or_default()),
                    Some(i) => {
                        held.seen = Some(seen);
                        self.begins(&mut held, all, i);
                    }
                    None if adds && all.len() >= of.most => self.remark(id, &full),
                    None if adds => {
                        let (made, picked) = with(all, None, (at, 0));
                        self.begins(&mut held, &made, picked);
                        new = Some(Drawn::To(made, held.drag.as_ref().map(|d| d.0)));
                    }
                    None => {}
                }
            } else if let Some((number, before, i)) = self.dragged(&mut held, touch) {
                let (made, picked) = with(&before, Some(i), (at, before[i].1));
                held.picked = picked;
                if made != all {
                    new = Some(Drawn::To(made, Some(number)));
                }
            }
        }
        // what is still on its way doesn't count any more
        new = self.gives_up(&mut held).or(new);
        if of.off.is_none() && self.wants_away(id, graph) {
            new = self.remove(id, &mut held, all, 2, "A curve keeps two points");
        }

        self.framed(graph, t::INPUT, t::EDGE, 2.0);
        self.within(graph.inside(1.0), |ui| {
            // lines at round numbers, not too close
            let step = |wide: f64| {
                let ten = 10f64.powf((wide / 4.0).log10().floor());
                [1.0, 2.5, 5.0, 10.0]
                    .map(|k| k * ten)
                    .into_iter()
                    .find(|s| wide / s <= 6.0)
                    .unwrap_or(wide)
            };
            for k in 0..2 {
                let by = step(seen[k + 2]);
                let first = (seen[k] / by).ceil() as i64;
                for i in first..first + 8 {
                    let x = i as f64 * by;
                    let [px, py] = to_screen([x; 2], seen);
                    let color = if x == 0.0 || x == 1.0 { t::BUTTON_EDGE } else { t::CARD };
                    if k == 0 {
                        ui.line([px, graph.y], [px, graph.bottom()], 1.0, color);
                    } else {
                        ui.line([graph.x, py], [graph.right(), py], 1.0, color);
                    }
                }
            }
            const PIECES: usize = 96;
            let point = |i: usize| {
                let x = seen[0] + seen[2] * i as f64 / PIECES as f64;
                to_screen([x, height(x)], seen)
            };
            for i in 0..PIECES {
                ui.line(point(i), point(i + 1), 1.5, t::TEXT_SOFT);
            }
            for (i, (at, _)) in all.iter().enumerate() {
                let [x, y] = to_screen(*at, seen);
                let color = if i == held.picked { t::AMBER } else { t::VALUE };
                ui.framed(rect(x - 3.5, y - 3.5, 7.0, 7.0), color, t::APP, 2.0);
            }
        });
        self.show_remark(id, graph);
        self.say(id, Role::Canvas, of.label, graph, |n| {
            n.set_value(format!("{} points", all.len()));
            n.add_action(Action::Focus);
        });
        self.tip(
            id.and("graph"),
            graph,
            touch.hover && held.drag.is_none(),
            "Drag its points. A click on the line or Ctrl+click adds one",
        );

        body.top(4.0);
        let mut row = body.top(24.0);
        if let Some((at, way)) = all.get(held.picked).copied() {
            let i = held.picked;
            let w = (row.w - 8.0) / 3.0 - 14.0;
            let how = numeric(-1e6, 1e6, of.off);
            for (k, name) in ["X", "Y"].into_iter().enumerate() {
                self.label(row.left(14.0), name, Face::Plain, t::SMALL, t::TEXT_FAINT);
                let change = self.number(id.and(name), row.left(w), name, at[k], &how);
                match change.and_then(|c| typed(at[k], 0.0, c)) {
                    Some(Drawn::To(to, drag)) => {
                        let mut at = at;
                        at[k] = to[0].clamp(-1e6, 1e6);
                        let (made, picked) = with(all, Some(i), (at, way));
                        held.picked = picked;
                        new = Some(Drawn::To(made, drag));
                    }
                    Some(Drawn::Back(number)) => new = Some(Drawn::Back(number)),
                    None => {}
                }
                row.left(4.0);
            }
            let items: Vec<Item> = ways
                .iter()
                .map(|text| Item {
                    text,
                    ..Item::default()
                })
                .collect();
            if let Some(to) = self.choice(id.and("way"), row, "Handle Type", &items, way)
                && of.off.is_none()
            {
                let mut made = all.to_vec();
                made[i].1 = to;
                new = Some(Drawn::To(made, None));
            }
        }
        held.seen = (seen != usual() || held.drag.is_some()).then_some(seen);
        if touch.pressed || new.is_some() || held.drag.is_some() || held.seen.is_some() || self.curve.is_none() {
            self.curve = Some(held);
        }
        new
    }

    /// A gesture begins on number `i` of these.
    fn begins<T: Placed>(&mut self, held: &mut Held<T>, all: &[T], i: usize) {
        self.drag += 1;
        held.picked = i;
        held.drag = Some(((1 << 59) + self.drag, all.to_vec(), i));
        held.went = false;
    }

    /// The gesture that goes on, if one does.
    fn dragged<T: Placed>(&mut self, held: &mut Held<T>, touch: Touch) -> Option<(u64, Vec<T>, usize)> {
        if !touch.down || !self.held(Button::Left) {
            held.drag = None;
        }
        let far = |[x, y]: [f32; 2]| (x - self.start[0]).hypot(y - self.start[1]) >= 2.0;
        held.went |= self.mouse().is_some_and(far);
        held.drag.clone().filter(|_| held.went)
    }

    /// Escape in the middle of a gesture.
    fn gives_up<T: Placed>(&mut self, held: &mut Held<T>) -> Option<Drawn<T>> {
        if held.drag.is_none() || !self.key("Escape") {
            return None;
        }
        held.drag.take().map(|(number, ..)| Drawn::Back(number))
    }

    fn wants_away(&mut self, id: Id, area: Rect) -> bool {
        (self.over(area) || self.focus == Some(id)) && !self.is_typing() && (self.key("Delete") || self.key("X"))
    }

    fn remove<T: Placed>(
        &mut self,
        id: Id,
        held: &mut Held<T>,
        all: &[T],
        least: usize,
        why: &str,
    ) -> Option<Drawn<T>> {
        if all.len() <= least {
            self.remark(id, why);
            return None;
        }
        let made = without(all, held.picked);
        held.drag = None;
        held.picked = held.picked.min(made.len() - 1);
        Some(Drawn::To(made, None))
    }
}

impl<T> Held<T> {
    fn new(id: Id) -> Held<T> {
        Held {
            id,
            picked: 0,
            drag: None,
            went: false,
            seen: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stop_that_is_moved_goes_past_the_others() {
        let all = [(0.0, [0.0; 3]), (0.5, [0.5; 3]), (1.0, [1.0; 3])];
        let (made, at) = with(&all, Some(0), (0.7, [0.0; 3]));
        assert_eq!((made[1].0, at), (0.7, 1));
        let (made, at) = with(&all, Some(2), (0.0, [1.0; 3]));
        assert_eq!((made[1].1, at), ([1.0; 3], 1));
        assert_eq!(with(&all, None, (0.5, [9.0; 3])).1, 2);
    }

    #[test]
    fn a_ramp_from_the_screen_has_no_more_stops_than_it_needs() {
        let seen: Vec<Rgb> = (0..=40).map(|i| [f64::from(i.min(20)) / 20.0, 0.0, 0.0]).collect();
        let made = ramp_of(&seen, 32);
        assert_eq!(made.iter().map(|s| s.0).collect::<Vec<_>>(), [0.0, 0.5, 1.0]);
        assert_eq!(ramp_of(&seen[..1], 32).len(), 1);
    }
}
