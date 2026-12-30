// SPDX-License-Identifier: GPL-3.0-or-later
//! Tools that are dragged in the 3D view. A drag is a plain value: it takes where the pointer is and gives a command, so
//! the window, a script and a test drive the very same tool.

use orrastra_scene::Value;

use crate::commands::Args;
use crate::{Ask, Camera};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Move,
    Rotate,
    Scale,
}

/// The pointer and the keys that count, whatever window they come from.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pointer {
    /// In the view, as [`Camera::place`] gives it: up from -1 to 1, across by the same measure.
    pub at: [f64; 2],
    /// Ctrl: in round steps.
    pub steps: bool,
    /// Shift: a tenth of the way.
    pub fine: bool,
}

/// A drag from its first moment to its last.
#[derive(Clone, Debug)]
pub struct Drag {
    pub tool: Tool,
    /// Only along, or about, this axis: X, Y, Z. The keys of the same names turn it on and off.
    pub axis: Option<usize>,
    /// The middle of what is picked when it began.
    pub middle: [f64; 3],
    pub number: u64,
    start: [f64; 2],
    /// How far it had come when the view last moved under it: meters, degrees, or in the first how many times the size.
    before: Option<[f64; 3]>,
    /// The axis it turns about since then, when none is held.
    about: Option<usize>,
}

impl Drag {
    /// `number` is a new one for each drag.
    pub fn new(tool: Tool, middle: [f64; 3], from: Pointer, number: u64) -> Drag {
        Drag {
            tool,
            axis: None,
            middle,
            number,
            start: from.at,
            before: None,
            about: None,
        }
    }

    pub fn hold(&mut self, axis: usize) {
        self.axis = if self.axis == Some(axis) { None } else { Some(axis) };
    }

    /// The view moves while the pointer goes `from` here `to` there: it goes on from how far it had come, so nothing jumps.
    pub fn view_moves(&mut self, camera: &Camera, from: Pointer, to: Pointer) {
        let come = self.by(camera, Pointer { steps: false, ..from });
        self.about = (self.tool == Tool::Rotate).then(|| self.turns_about(camera));
        self.before = Some(match self.tool {
            Tool::Scale => [come[self.axis.unwrap_or(0)]; 3],
            _ => come,
        });
        self.start = to.at;
    }

    /// Without an axis, the one that points most toward the person: angles stay plain to read.
    fn turns_about(&self, camera: &Camera) -> usize {
        let [_, _, back] = camera.axes();
        let long = |i: &usize| back[*i].abs();
        let most = || (0..3).max_by(|a, b| long(a).total_cmp(&long(b))).unwrap_or(2);
        self.axis.or(self.about).unwrap_or_else(most)
    }

    /// How far it has come: meters, degrees, or how many times the size.
    pub fn by(&self, camera: &Camera, to: Pointer) -> [f64; 3] {
        let part = if to.fine { 0.1 } else { 1.0 };
        let round = |x: f64, step: f64| if to.steps { (x / step).round() * step } else { x };
        let [x, y, far] = camera.place(self.middle);
        let [right, up, back] = camera.axes();
        match self.tool {
            Tool::Scale => {
                // how much farther from the middle than at first; across the middle it mirrors
                let (from, now) = ([self.start[0] - x, self.start[1] - y], [to.at[0] - x, to.at[1] - y]);
                let long = (from[0] * from[0] + from[1] * from[1]).max(1e-6);
                let side = if from[0] * now[0] + from[1] * now[1] < 0.0 {
                    -1.0
                } else {
                    1.0
                };
                let times = side * (now[0] * now[0] + now[1] * now[1]).sqrt() / long.sqrt();
                let times = round((1.0 + (times - 1.0) * part) * self.before.map_or(1.0, |b| b[0]), 0.1);
                std::array::from_fn(|i| if self.axis.is_none_or(|a| a == i) { times } else { 1.0 })
            }
            Tool::Move => {
                let scale = if camera.flat {
                    camera.half()
                } else {
                    far.max(0.0) * camera.spread
                } * part;
                let before = self.before.unwrap_or_default();
                let hand = [to.at[0] - self.start[0], to.at[1] - self.start[1]];
                let free: [f64; 3] =
                    std::array::from_fn(|i| before[i] + (right[i] * hand[0] + up[i] * hand[1]) * scale);
                let Some(axis) = self.axis else {
                    return free.map(|x| round(x, 0.1));
                };
                // Along the axis as it lies in the view, so what is dragged stays under the hand.
                let seen = [right[axis], up[axis]];
                let long = seen[0] * seen[0] + seen[1] * seen[1];
                let mut by = [0.0; 3];
                let along = if long > 1e-4 {
                    (hand[0] * seen[0] + hand[1] * seen[1]) / long * scale
                } else {
                    0.0
                };
                by[axis] = round(before[axis] + along, 0.1);
                by
            }
            Tool::Rotate => {
                let angle = |p: [f64; 2]| (p[1] - y).atan2(p[0] - x).to_degrees();
                let turned = (angle(to.at) - angle(self.start) + 540.0).rem_euclid(360.0) - 180.0;
                let axis = self.turns_about(camera);
                let mut by = [0.0; 3];
                let before = self.before.map_or(0.0, |b| b[axis]);
                by[axis] = round(before + turned * part * back[axis].signum(), 5.0);
                by
            }
        }
    }

    /// The command for where the pointer is now. Each takes the place of the one before.
    pub fn ask(&self, camera: &Camera, to: Pointer) -> Ask {
        let by = self.by(camera, to).map(|x| (x * 1e4).round() / 1e4);
        let mut args: Args = [("by".into(), Value::from(by))].into_iter().collect();
        let id = match self.tool {
            Tool::Move => "move",
            Tool::Rotate | Tool::Scale => {
                args.0.set("about", self.middle.into());
                if self.tool == Tool::Scale { "scale" } else { "rotate" }
            }
        };
        Ask {
            id: id.into(),
            args,
            drag: Some(self.number),
        }
    }
}
