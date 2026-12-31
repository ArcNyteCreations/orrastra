// SPDX-License-Identifier: GPL-3.0-or-later
//! A pie menu: up to eight things around the mouse. The same way always gives the same thing, so the hand learns it.

use accesskit::{Action, Role};

use crate::draw::{Rect, rect};
use crate::theme as t;
use crate::ui::{Button, Id, Ui};
use crate::{Face, Item};

/// Where each stands, in Blender's order, and the number that takes it: as they lie on the number pad.
const WAYS: [([f32; 2], &str); 8] = [
    ([-1.0, 0.0], "4"),
    ([1.0, 0.0], "6"),
    ([0.0, 1.0], "2"),
    ([0.0, -1.0], "8"),
    ([-0.7, -0.7], "7"),
    ([0.7, -0.7], "9"),
    ([-0.7, 0.7], "1"),
    ([0.7, 0.7], "3"),
];
const FAR: f32 = 96.0; // from the middle to each
const DEAD: f32 = 16.0; // so near the middle nothing is meant

impl Ui {
    /// Shows a pie if it is open (see [`Ui::open_at_mouse`]), and gives what was chosen. Hold the key, flick and let go; or tap
    /// the key and then click or type a number. A right click closes it.
    /// `more` lie in a row below, for a click: their numbers go on after those of `all`. What is `off` there leaves its place empty.
    pub fn pie(&mut self, id: Id, all: &[Item], more: &[Item]) -> Option<usize> {
        let popup = self.popup.as_mut().filter(|p| p.id == id)?;
        let flicked = self.key_up && std::mem::take(&mut popup.by_key);
        let by = popup.by;
        let [w, h] = self.input.size;
        // near an edge all of it still shows
        let middle = [
            by.x.clamp(170.0, (w - 170.0).max(170.0)),
            by.y.clamp(130.0, (h - 170.0).max(130.0)),
        ];
        // the way counts from where the hand was
        let mouse = self.mouse().unwrap_or([by.x, by.y]);
        let (x, y) = (mouse[0] - by.x, mouse[1] - by.y);
        let toward = |i: usize| WAYS[i].0[0] * x + WAYS[i].0[1] * y;
        let ways = (0..all.len().min(WAYS.len())).filter(|i| all[*i].off.is_none());
        let row = self.pie_row([middle[0], middle[1] + FAR + 30.0], more);
        let over = row.iter().position(|r| r.has(mouse));
        let mut lit = ways.clone().max_by(|a, b| toward(*a).total_cmp(&toward(*b)));
        lit = lit.filter(|_| x.hypot(y) > DEAD);
        if let Some(i) = over {
            lit = Some(all.len() + i);
        }
        let mut chosen = lit.filter(|_| flicked || self.pressed(Button::Left));
        for i in ways.clone() {
            if self.key(WAYS[i].1) || self.key(&format!("Num {}", WAYS[i].1)) {
                chosen = Some(i);
            }
        }
        let shut = self.pressed(Button::Right);
        // a click anywhere means a way, so nothing is beside it
        self.over_all();
        let layer = std::mem::replace(&mut self.layer, 1);
        let dot = rect(middle[0] - 9.0, middle[1] - 9.0, 18.0, 18.0);
        self.framed(dot, t::PANEL, t::EDGE, 9.0);
        if let Some(i) = lit.filter(|i| *i < all.len()) {
            let to = [middle[0] + WAYS[i].0[0] * 22.0, middle[1] + WAYS[i].0[1] * 22.0];
            self.line(middle, to, 3.0, t::AMBER);
        }
        for i in ways {
            let (item, ([x, y], number)) = (&all[i], WAYS[i]);
            let wide = self.width(item.text, Face::Plain, t::BODY) + 40.0;
            let left = match () {
                () if x < 0.0 => -wide,
                () if x > 0.0 => 0.0,
                () => -wide / 2.0,
            };
            let r = rect(middle[0] + x * FAR + left, middle[1] + y * FAR - 15.0, wide, 30.0);
            let (ground, edge) = if lit == Some(i) {
                (t::LATCH, t::AMBER)
            } else {
                (t::PANEL, t::EDGE)
            };
            self.framed(r, ground, edge, t::PANEL_RADIUS);
            let mut inner = r.shrink(10.0, 0.0);
            self.label(inner.cut_right(10.0), number, Face::Plain, t::SMALL, t::TEXT_OFF);
            self.label(inner, item.text, Face::Plain, t::BODY, t::TEXT);
            let me = id.and(i);
            self.say(me, Role::MenuItem, item.text, r, |n| n.add_action(Action::Click));
            if self.action(me, Action::Click).is_some() {
                chosen = Some(i);
            }
        }
        for (i, (r, item)) in row.iter().zip(more).enumerate() {
            let at = all.len() + i;
            let (ground, edge) = if lit == Some(at) {
                (t::LATCH, t::AMBER)
            } else {
                (t::PANEL, t::EDGE)
            };
            self.framed(*r, ground, edge, t::PANEL_RADIUS);
            self.centered(*r, item.text, Face::Plain, t::BODY, t::TEXT);
            let me = id.and(at);
            self.say(me, Role::MenuItem, item.text, *r, |n| n.add_action(Action::Click));
            if self.action(me, Action::Click).is_some() {
                chosen = Some(at);
            }
        }
        self.layer = layer;
        if chosen.is_some() || shut {
            self.shut();
        }
        chosen
    }

    /// Beside each other, with their middle here.
    fn pie_row(&mut self, [x, y]: [f32; 2], all: &[Item]) -> Vec<Rect> {
        let wide: Vec<f32> = all
            .iter()
            .map(|item| self.width(item.text, Face::Plain, t::BODY) + 20.0)
            .collect();
        let mut from = x - (wide.iter().sum::<f32>() + 6.0 * wide.len().saturating_sub(1) as f32) / 2.0;
        let one = |w: f32| {
            let r = rect(from, y, w, 28.0);
            from += w + 6.0;
            r
        };
        wide.into_iter().map(one).collect()
    }
}
