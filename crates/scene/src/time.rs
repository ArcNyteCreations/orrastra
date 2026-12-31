// SPDX-License-Identifier: GPL-3.0-or-later
use crate::{Scene, Value};

/// The moment a scene is worked out for.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Time {
    /// It may lie between two frames, or before frame 0.
    pub frame: f64,
    pub fps: f64,
}

impl Time {
    /// The frame the scene opens at.
    pub fn first(scene: &Scene) -> Time {
        Time {
            frame: scene.frames()[0],
            fps: scene.fps(),
        }
    }

    pub fn seconds(self) -> f64 {
        self.frame / self.fps.max(1e-6) // a file can say 0
    }

    pub(crate) fn at(self, frame: f64) -> Time {
        Time { frame, ..self }
    }
}

impl Scene {
    fn general(&self, name: &str) -> Option<f64> {
        match self.top("settings") {
            Some(Value::Map(all)) => all.get(name)?.number(),
            _ => None,
        }
    }

    /// The first and the last frame it plays.
    pub fn frames(&self) -> [f64; 2] {
        let given = |name| self.general(name).unwrap_or(0.0);
        match [given("frame_start"), given("frame_end")] {
            // files say "not set yet" this way
            [0.0, 0.0] => [0.0, 240.0],
            [first, last] => [first, last.max(first)],
        }
    }

    pub fn fps(&self) -> f64 {
        self.general("fps").unwrap_or(24.0)
    }
}
