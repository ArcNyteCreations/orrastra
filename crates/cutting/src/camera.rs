// SPDX-License-Identifier: GPL-3.0-or-later
use orrastra_field::{V3, add, cross, dot, scale, sub, unit};

/// Looks at `target` from `far` away. Angles in radians, lengths in millimeters, pixels from the top left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub target: V3,
    pub far: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub size: [f32; 2],
}

/// Half the height of the view, one millimeter away.
const OPEN: f32 = 0.27;

impl Camera {
    pub fn new(size: [f32; 2]) -> Camera {
        Camera {
            target: [0.0, 0.0, 10.0],
            far: 900.0,
            yaw: -1.1,
            pitch: 0.75,
            size,
        }
    }

    pub fn eye(&self) -> V3 {
        sub(self.target, scale(self.ahead(), self.far))
    }

    fn ahead(&self) -> V3 {
        let (s, c) = self.pitch.sin_cos();
        [-self.yaw.cos() * c, -self.yaw.sin() * c, -s]
    }

    /// Right and up on screen, each one pixel long at one millimeter from the eye, and ahead.
    pub fn axes(&self) -> [V3; 3] {
        let ahead = self.ahead();
        let right = unit(cross(ahead, [0.0, 0.0, 1.0]));
        let pixel = self.pixel(1.0);
        [scale(right, pixel), scale(cross(right, ahead), pixel), ahead]
    }

    /// How many millimeters a pixel covers, `far` ahead.
    pub fn pixel(&self, far: f32) -> f32 {
        2.0 * OPEN * far / self.size[1].max(1.0)
    }

    /// The way through a pixel.
    pub fn way(&self, at: [f32; 2]) -> V3 {
        let [right, up, ahead] = self.axes();
        let (x, y) = (at[0] - 0.5 * self.size[0], 0.5 * self.size[1] - at[1]);
        unit(add(ahead, add(scale(right, x), scale(up, y))))
    }

    /// Where on screen a point is. None behind the eye.
    pub fn seen(&self, p: V3) -> Option<[f32; 2]> {
        let [right, up, ahead] = self.axes();
        let to = sub(p, self.eye());
        let far = dot(to, ahead);
        let pixel = self.pixel(1.0);
        (far > 1.0).then(|| {
            let along = |axis| dot(to, axis) / (far * pixel * pixel);
            [0.5 * self.size[0] + along(right), 0.5 * self.size[1] - along(up)]
        })
    }

    pub fn orbit(&mut self, by: [f32; 2]) {
        self.yaw -= 0.006 * by[0];
        self.pitch = (self.pitch + 0.006 * by[1]).clamp(-1.5, 1.5);
    }

    pub fn pan(&mut self, by: [f32; 2]) {
        let [right, up, _] = self.axes();
        let step = add(scale(right, -by[0] * self.far), scale(up, by[1] * self.far));
        self.target = add(self.target, step);
    }

    pub fn zoom(&mut self, steps: f32) {
        self.far = (self.far * 0.88f32.powf(steps)).clamp(20.0, 6000.0);
    }
}
