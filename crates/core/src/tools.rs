// SPDX-License-Identifier: GPL-3.0-or-later
//! Tools that are dragged in the 3D view. A drag is a plain value: it takes where the pointer is and gives a command, so
//! every window, a script and a test drive the very same tool.

use orrastra_scene::Value;

use crate::commands::Args;
use crate::{Ask, Camera};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Move,
    Rotate,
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
        }
    }

    pub fn hold(&mut self, axis: usize) {
        self.axis = if self.axis == Some(axis) { None } else { Some(axis) };
    }

    /// How far it has come: meters, or degrees.
    pub fn by(&self, camera: &Camera, to: Pointer) -> [f64; 3] {
        let part = if to.fine { 0.1 } else { 1.0 };
        let round = |x: f64, step: f64| if to.steps { (x / step).round() * step } else { x };
        let [x, y, far] = camera.place(self.middle);
        let [right, up, back] = camera.axes();
        match self.tool {
            Tool::Move => {
                let scale = if camera.flat {
                    camera.half()
                } else {
                    far.max(0.0) * Camera::spread()
                } * part;
                let hand = [to.at[0] - self.start[0], to.at[1] - self.start[1]];
                let free: [f64; 3] = std::array::from_fn(|i| (right[i] * hand[0] + up[i] * hand[1]) * scale);
                let Some(axis) = self.axis else {
                    return free.map(|x| round(x, 0.1));
                };
                // Along the axis as it lies in the view, so what is dragged stays under the hand.
                let seen = [right[axis], up[axis]];
                let long = seen[0] * seen[0] + seen[1] * seen[1];
                let mut by = [0.0; 3];
                if long > 1e-4 {
                    by[axis] = round((hand[0] * seen[0] + hand[1] * seen[1]) / long * scale, 0.1);
                }
                by
            }
            Tool::Rotate => {
                let angle = |p: [f64; 2]| (p[1] - y).atan2(p[0] - x).to_degrees();
                let turned = (angle(to.at) - angle(self.start) + 540.0).rem_euclid(360.0) - 180.0;
                // Without an axis, about the one that points most toward the person: angles stay plain to read.
                let axis = self.axis.unwrap_or_else(|| {
                    let long = |i: &usize| back[*i].abs();
                    (0..3).max_by(|a, b| long(a).total_cmp(&long(b))).unwrap_or(2)
                });
                let mut by = [0.0; 3];
                by[axis] = round(turned * part * back[axis].signum(), 5.0);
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
            Tool::Rotate => {
                args.0.set("about", self.middle.into());
                "rotate"
            }
        };
        Ask {
            id: id.into(),
            args,
            drag: Some(self.number),
        }
    }
}
