// SPDX-License-Identifier: GPL-3.0-or-later
//! The arrows, squares and rings of the tools that move, turn and size, drawn over the view and taken by the mouse.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use orrastra_core::{Axes, Camera, Handling, State};
use orrastra_scene::Time;
use orrastra_sculpt::Middles;
use orrastra_tools::{Grip, Hold, Lock, Shown, TRANSFORM, grip_at, grips, tool};
use orrastra_ui::{Button, Color, Cursor, Rect, Touch, Ui, theme as t};
use orrastra_view::Parts;

use crate::Inside;
use crate::overlays::{X, Y, Z};

/// What the tool would take hold of. It is worked out beside the window; until it is, the arrows stay where they were.
#[derive(Default)]
pub(crate) struct Gizmo {
    hold: Option<(Of, Option<Hold>)>,
    coming: Option<(Of, Receiver<Option<Hold>>)>,
    /// What the pointer is on.
    lit: Option<(&'static str, Lock, bool)>,
}

struct Of {
    tool: &'static str,
    now: Arc<State>,
    time: Time,
    handling: Handling,
    camera: Camera,
    pivot: Option<[f64; 3]>,
    /// They are worked out beside the window, and give the middle of a box.
    parts: usize,
    /// Of the part that the mask leaves free.
    middles: Option<Middles>,
}

impl Inside {
    fn gizmo_tool(&self) -> Option<&'static str> {
        if self.carries_part() {
            return (self.drag.is_none() && self.part_middles().is_ok()).then_some(TRANSFORM);
        }
        let origins = self.look.only_origins;
        let tool = self.look.tool.or(origins.then_some(TRANSFORM))?;
        let is_one = [TRANSFORM, "move", "rotate", "scale"].contains(&tool);
        let free = self.drag.is_none() && self.dropper.is_none() && self.look.aim.is_none() && !self.look.plays;
        let is_one = is_one && !(origins && tool == "scale");
        (is_one && free && !self.now.picked.is_empty()).then_some(tool)
    }

    /// Those of the tool the hand holds, as a camera sees them, and how long a point is there.
    fn grips(&mut self, view: Rect, camera: &Camera, parts: &Parts) -> Option<(Vec<Grip>, f64)> {
        let id = self.gizmo_tool()?;
        let handling = self.look.handling;
        // the axes of the view are those of the one the hand is in
        let by_view = match handling.axes {
            Axes::View => self.look.view().camera,
            _ => Camera::FIRST,
        };
        let (time, pivot) = (self.time(), self.look.pivot_at);
        let middles = self.part_middles().ok().filter(|_| self.carries_part());
        let place = Arc::as_ptr(&parts.all).cast::<()>() as usize;
        let same = |of: &Of| {
            Arc::ptr_eq(&of.now, &self.now)
                && (of.tool, of.time, of.handling, of.camera, of.pivot, of.parts, of.middles)
                    == (id, time, handling, by_view, pivot, place, middles)
        };
        if let Some((of, answer)) = self.gizmo.coming.take() {
            match answer.try_recv() {
                Ok(hold) => self.gizmo.hold = Some((of, hold)),
                Err(TryRecvError::Empty) => self.gizmo.coming = Some((of, answer)),
                Err(TryRecvError::Disconnected) => {}
            }
        }
        if self.gizmo.coming.is_none() && !self.gizmo.hold.as_ref().is_some_and(|(of, _)| same(of)) {
            let of = Of {
                tool: id,
                now: self.now.clone(),
                time,
                handling,
                camera: by_view,
                pivot,
                parts: place,
                middles,
            };
            let (id, objects) = match (middles, &self.now.active) {
                (Some(_), Some(object)) => ("sculpt_move", [object.clone()].into()),
                _ if id == TRANSFORM => ("move", self.now.picked.clone()),
                _ => (id, self.now.picked.clone()),
            };
            let hold = self.hold_of(objects, &tool(id)?);
            self.gizmo.coming = Some((of, self.work_out(move |_| Ok(hold()))));
        }
        let point = 2.0 / f64::from(view.h.max(1.0));
        let hold = self.gizmo.hold.as_ref()?.1.as_ref()?;
        let mut all = grips(id, hold, camera, point);
        // an origin has no size
        all.retain(|grip| !self.look.only_origins || grip.tool != "scale");
        Some((all, point))
    }

    /// Takes the mouse when it is on one. True when it is.
    pub(crate) fn gizmo(&mut self, ui: &mut Ui, view: Rect, touch: &Touch, parts: &Parts) -> bool {
        self.gizmo.lit = None;
        let camera = self.look.view().camera;
        let free = touch.hover && !ui.something_open() && self.form.is_none() && self.picking.start.is_none();
        let Some(mouse) = ui.mouse().filter(|_| free) else {
            return false;
        };
        let Some((grips, point)) = self.grips(view, &camera, parts) else {
            return false;
        };
        let at = crate::view::pointer(ui, view, mouse).at;
        let Some(grip) = grip_at(&grips, at, point).map(|i| &grips[i]) else {
            return false;
        };
        self.gizmo.lit = Some((grip.tool, grip.lock, grip.by_view));
        self.picking.hover = None;
        ui.asks.cursor = Cursor::Grab;
        if !(touch.pressed && ui.pressed(Button::Left)) {
            return ui.held(Button::Left);
        }
        let copies = grip.tool == "move" && ui.input.shift && !self.look.only_origins && !self.carries_part();
        let id = match copies {
            true if self.chosen.is("duplicate_shares") => "duplicate_linked",
            true => "duplicate",
            false => grip.tool,
        };
        let Some(command) = orrastra_core::command(id) else {
            return true;
        };
        let Ok(objects) = self.not_hidden(command) else {
            return true;
        };
        self.on = objects;
        self.begin_with(ui, id, mouse, (grip.lock, grip.by_view));
        true
    }

    pub(crate) fn gizmo_marks(&mut self, ui: &mut Ui, view: Rect, camera: &Camera, parts: &Parts) {
        let Some((grips, _)) = self.grips(view, camera, parts) else {
            return;
        };
        let half = f64::from(view.h) / 2.0;
        let [mx, my] = view.middle().map(f64::from);
        let on_screen = |p: &[f64; 2]| [(mx + p[0] * half) as f32, (my - p[1] * half) as f32];
        for grip in grips {
            let lit = self.gizmo.lit == Some((grip.tool, grip.lock, grip.by_view));
            let color = match grip.lock {
                _ if lit => t::VALUE,
                _ if grip.by_view => t::TEXT,
                Lock::Free => t::TEXT,
                Lock::Axis(i) | Lock::Plane(i) => [X, Y, Z][i],
            };
            for (shown, line) in &grip.lines {
                let points: Vec<[f32; 2]> = line.iter().map(on_screen).collect();
                match shown {
                    Shown::Line => {
                        for (wide, color) in [(5.0, t::APP.thin(0.45)), (if lit { 3.5 } else { 2.5 }, color)] {
                            points.windows(2).for_each(|w| ui.line(w[0], w[1], wide, color));
                        }
                    }
                    Shown::Filled => filled(ui, &points, color, matches!(grip.lock, Lock::Plane(_)) && !lit),
                }
            }
        }
    }
}

/// A face with few corners, by lines close beside each other.
fn filled(ui: &mut Ui, points: &[[f32; 2]], color: Color, thin: bool) {
    let next = || points.iter().skip(1).chain(points.first());
    let [low, high] = [f32::min, f32::max].map(|most| points.iter().map(|p| p[1]).reduce(most).unwrap_or(0.0));
    let inside = if thin { color.thin(0.45) } else { color };
    let mut y = low + 0.5;
    while y < high {
        let mut cuts: Vec<f32> = points
            .iter()
            .zip(next())
            .filter(|(a, b)| (a[1] > y) != (b[1] > y))
            .map(|(a, b)| a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]))
            .collect();
        cuts.sort_by(f32::total_cmp);
        for [from, to] in cuts.as_chunks().0 {
            ui.fill(orrastra_ui::rect(*from, y - 0.5, to - from, 1.0), inside, 0.0);
        }
        y += 1.0;
    }
    for (a, b) in points.iter().zip(next()) {
        ui.line(*a, *b, 1.5, color);
    }
}
