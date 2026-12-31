// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the 3D view looks from: the mouse, the ball with the axes, and framing.

use orrastra_core::Seen;
use orrastra_scene::{Name, V3};
use orrastra_ui::{Button, Face, Id, Quad, Rect, Touch, Ui, rect, theme as t};
use orrastra_view::{Empty, Parts};

use crate::Inside;
use crate::overlays::{X, Y, Z, lines_of};
use crate::view::pointer;

impl Inside {
    fn picked_parts<'a>(&self, parts: &'a Parts) -> Vec<&'a std::sync::Arc<orrastra_view::Part>> {
        let place = |n: &Name| parts.places.get(n).map(|p| &parts.all[*p as usize]);
        self.now.picked.iter().filter_map(place).collect()
    }

    /// Shows what was asked to be framed.
    pub(crate) fn frame_view(&mut self, ui: &Ui, parts: &Parts) {
        if self.frames_opened() {
            self.look.frame = Some(Seen::All);
        }
        if self.look.frame.is_some() && !self.frames_nodes(ui) {
            let all = match self.look.frame.take() {
                Some(Seen::Picked) => with_empties(
                    Parts::bounds(self.picked_parts(parts).into_iter()),
                    parts.empties.iter().filter(|e| self.is_picked.contains(&e.object)),
                ),
                _ => with_empties(Parts::bounds(parts.all.iter()), parts.empties.iter()),
            };
            if let Some((low, high)) = all {
                self.look.camera.frame(low, high);
            }
        }
    }

    /// The ball with the axes: drag it to turn the view, click an end to look from there.
    pub(crate) fn ball(&mut self, ui: &mut Ui, r: Rect) {
        let id = Id::of("ball");
        let touch = ui.touch(id, r);
        let ([right, up, back], middle) = (self.look.camera.axes(), r.middle());
        if touch.hover || touch.down {
            ui.fill(r, t::TEXT.thin(0.12), 44.0);
        }
        let mut ends: Vec<_> = (0..6)
            .map(|i| {
                let (axis, sign) = (i % 3, if i < 3 { 1.0 } else { -1.0 });
                let at = [
                    middle[0] + (right[axis] * sign) as f32 * 33.0,
                    middle[1] - (up[axis] * sign) as f32 * 33.0,
                ];
                (back[axis] * sign, axis, sign, at)
            })
            .collect();
        ends.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mouse = ui.mouse().unwrap_or([-1e3; 2]);
        let over = ends
            .iter()
            .rposition(|e| (e.3[0] - mouse[0]).hypot(e.3[1] - mouse[1]) < 10.0);
        for (i, (_, axis, sign, at)) in ends.iter().enumerate() {
            let color = [X, Y, Z][*axis];
            let dot = rect(at[0] - 9.0, at[1] - 9.0, 18.0, 18.0);
            let lit = touch.hover && over == Some(i);
            if *sign > 0.0 {
                ui.line(middle, *at, 2.0, color);
                ui.fill(dot, color, 9.0);
                ui.centered(
                    dot,
                    ["X", "Y", "Z"][*axis],
                    Face::Strong,
                    11.0,
                    if lit { t::VALUE } else { t::APP },
                );
            } else {
                let q = Quad::plain(ui.px(dot.inside(1.0)), color.thin(0.35)).round(ui.at(8.0));
                ui.quad(q.border(if lit { t::VALUE } else { color }, ui.at(1.0)));
            }
        }
        let went = ui
            .mouse()
            .is_some_and(|m| (m[0] - ui.start[0]).hypot(m[1] - ui.start[1]) > 3.0);
        if touch.clicked
            && !went
            && let Some(i) = over
        {
            let (_, axis, sign, _) = ends[i];
            let (turn, tilt) = match (axis, sign > 0.0) {
                (0, true) => (0.0, 0.0),
                (0, false) => (180.0, 0.0),
                (1, true) => (90.0, 0.0),
                (1, false) => (-90.0, 0.0),
                (_, true) => (-90.0, 90.0),
                (_, false) => (-90.0, -90.0),
            };
            self.look.camera.from(turn, tilt);
        } else if touch.down && went {
            let by = ui.moved().map(|m| f64::from(m) / 180.0);
            self.look.camera.orbit(by);
        }
    }

    /// Turns, pans and zooms with the mouse.
    pub(crate) fn navigate(&mut self, ui: &mut Ui, view: Rect, touch: &Touch) {
        let camera = self.look.camera;
        let by = ui.moved().map(|m| f64::from(m / view.h));
        let turns = ui.held(Button::Middle) || ui.held(Button::Left) && ui.input.alt;
        if touch.down && turns && !touch.pressed {
            match (ui.input.shift, ui.input.ctrl) {
                (true, _) => self.look.camera.pan(by),
                (_, true) => self.look.camera.zoom(-by[1] * 20.0),
                _ => self.look.camera.orbit(by),
            }
            self.start = None;
        }
        let wheel = ui.wheel_over(view);
        if wheel[1] != 0.0 {
            // toward what the mouse is on
            let at = ui.mouse().map_or([0.0; 2], |m| pointer(ui, view, m).at);
            let before = camera.half();
            self.look.camera.zoom(f64::from(wheel[1]));
            let more = (before - self.look.camera.half()) / 2.0 / self.look.camera.half();
            self.look.camera.pan([-at[0] * more, -at[1] * more]);
        }
    }
}

/// A box that also holds these empties.
fn with_empties<'a>(all: Option<(V3, V3)>, empties: impl Iterator<Item = &'a Empty>) -> Option<(V3, V3)> {
    empties.flat_map(lines_of).flatten().fold(all, |all, p| {
        let (low, high) = all.unwrap_or((p, p));
        Some((
            std::array::from_fn(|i| low[i].min(p[i])),
            std::array::from_fn(|i| high[i].max(p[i])),
        ))
    })
}
