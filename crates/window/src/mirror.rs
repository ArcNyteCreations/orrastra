// SPDX-License-Identifier: GPL-3.0-or-later
//! Mirror Across: the planes it can go over are drawn where the tools have their pivot, until a key says which.

use std::sync::Arc;

use orrastra_core::{Ask, Axes, Camera, Pivot, State, command};
use orrastra_scene::{STILL, V3, Value, way};
use orrastra_tools::{Hold, Speaks, tool};
use orrastra_ui::{Button, Rect, Ui};

use crate::Inside;
use crate::overlays::{X, Y, Z, line_on_screen};

/// What would be mirrored, as the scene was when it was asked.
#[derive(Default)]
pub(crate) struct Mirror(Option<(Arc<State>, Option<Hold>)>);

impl Inside {
    /// X, Y or Z does it, with Shift to a copy. Any other click or Escape leaves it.
    pub(crate) fn mirror_keys(&mut self, ui: &mut Ui, view: bool) {
        if !self.look.mirrors {
            self.mirror.0 = None;
            return;
        }
        if !view || ui.focus.is_some() {
            return;
        }
        if self.now.picked.is_empty() {
            self.look.mirrors = false;
            return self.desk.tell("Nothing is picked", true);
        }
        if !self.mirror.0.as_ref().is_some_and(|(of, _)| Arc::ptr_eq(of, &self.now)) {
            let hold = tool("rotate").and_then(|tool| self.hold_of(self.now.picked.clone(), &tool)());
            self.mirror.0 = Some((self.now.clone(), hold));
        }
        for axis in ["X", "Y", "Z"] {
            for (key, copy) in [(axis.to_owned(), false), (format!("Shift+{axis}"), true)] {
                if ui.key(&key) {
                    self.look.mirrors = false;
                    self.mirror_over(axis, copy);
                    return ui.again(0.0);
                }
            }
        }
        if ui.key("Escape") || ui.pressed(Button::Left) || ui.pressed(Button::Right) {
            self.look.mirrors = false;
            ui.again(0.0);
        }
    }

    fn mirror_over(&self, axis: &str, copy: bool) {
        let Some((_, Some(hold))) = &self.mirror.0 else { return };
        let Some(Ok(objects)) = command("mirror").map(|c| self.not_hidden(c)) else {
            return;
        };
        let mut args = vec![("axis", Value::from(axis)), ("copy", copy.into())];
        args.extend(objects.map(|objects| ("objects", objects)));
        match hold.speaks {
            _ if !hold.local => {}
            Speaks::These(degrees) => {
                args.extend([("orientation", "AXES".into()), ("axes", degrees.into())]);
            }
            Speaks::Own | Speaks::Gimbal => args.push(("orientation", "LOCAL".into())),
        }
        if self.look.pivot_at.is_some() || self.look.handling.pivot != Pivot::Individual {
            args.push(("about", hold.middle.into()));
        }
        self.desk.ask(Ask {
            id: "mirror".into(),
            args: args.into_iter().map(|(name, value)| (name.into(), value)).collect(),
            drag: None,
        });
    }

    pub(crate) fn mirror_marks(&self, ui: &mut Ui, i: usize, view: Rect, camera: &Camera) {
        const HALF: f64 = 80.0; // points
        let Some((_, Some(hold))) = self
            .mirror
            .0
            .as_ref()
            .filter(|_| self.look.mirrors && i == self.look.at)
        else {
            return;
        };
        let turn = if hold.local { hold.axes } else { STILL };
        let size = HALF * 2.0 / f64::from(view.h.max(1.0)) * camera.half_at(hold.middle);
        let place = |p: V3| -> V3 {
            let to = way(&turn, p.map(|x| x * size));
            std::array::from_fn(|k| hold.middle[k] + to[k])
        };
        for (axis, color) in [X, Y, Z].into_iter().enumerate() {
            let corner = |[a, b]: [f64; 2]| {
                let mut p = [0.0; 3];
                (p[(axis + 1) % 3], p[(axis + 2) % 3]) = (a, b);
                place(p)
            };
            let around = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].map(corner);
            for k in 0..4 {
                if let Some([a, b]) = line_on_screen(camera, view, [around[k], around[(k + 1) % 4]]) {
                    ui.line(a, b, 2.0, color);
                }
            }
        }
    }

    pub(crate) fn mirror_says(&self) -> Option<[String; 2]> {
        let axes = match self.look.handling.axes {
            Axes::Global => "",
            _ => ", as the tools have it",
        };
        self.look.mirrors.then(|| {
            let keys = format!("X Y Z: across that axis{axes}   Shift+X: a copy   Escape: leave it");
            ["Mirror".to_owned(), keys]
        })
    }
}
