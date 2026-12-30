// SPDX-License-Identifier: GPL-3.0-or-later
//! What belongs to one window and not to the scene: where the camera stands and what is open. Not undone, and changed on
//! the window's own thread, so the view follows the hand at once.

/// What a panel shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Editor {
    View,
    Objects,
    Settings,
    Nodes,
    Python,
}

/// The colors of the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Colors {
    #[default]
    Dark,
    Light,
    Contrast,
    /// One of the three, as the system is set.
    System,
}

/// What is asked of the panels, the windows and the workspaces. "This" panel is the one the mouse was in last.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Arrange {
    /// Shows this editor, or hides it.
    Toggle(Editor),
    /// The same for the object list and the settings together.
    Sidebar,
    /// This panel shows another editor.
    Become(Editor),
    Pin,
    Maximize,
    /// `wide`: side by side.
    Split {
        wide: bool,
    },
    Swap,
    Close,
    /// Into a window of its own.
    Out {
        copy: bool,
    },
    /// The keyboard goes to the next panel, or the one before.
    Next(bool),
    /// Every window comes to this screen.
    Gather,
    Reset,
    ResetAll,
    /// To the workspace of this name.
    Go(&'static str),
    /// To the next workspace, or the one before.
    Along(bool),
    Add(String),
    Rename(String),
    /// The tab goes right, or left.
    Shift(bool),
    Delete,
    /// Larger, smaller, or 0 for as the system has it.
    Size(i8),
    Colors(Colors),
    /// Whether nothing glides.
    Still,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shading {
    Solid,
    /// Each object in a color of its own.
    Color,
}

/// What one window shows. One value says where the person is.
#[derive(Clone, Debug)]
pub struct Look {
    /// What the panels and windows are to do; the window does it and clears it.
    pub arrange: Vec<Arrange>,
    pub tools: bool,
    /// Nothing glides: the person or the system wants it so.
    pub still: bool,
    pub shading: Shading,
    pub grid: bool,
    pub camera: Camera,
    pub search: bool,
    /// The list of steps to undo is open.
    pub history: bool,
    /// Set when the view, or the node editor under the mouse, is to show these; the window does it and clears it.
    pub frame: Option<Seen>,
    /// The same for the node editor, wherever the mouse is.
    pub nodes_seen: Option<Seen>,
    /// Measurements of the window itself.
    pub meter: bool,
    /// Set to play the speed trial; the window does it and clears it.
    pub trial: bool,
    pub quit: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    All,
    Picked,
}

/// Turns about a point, as Blender's view does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub target: [f64; 3],
    pub distance: f64,
    /// Around the vertical, and up from the ground, in radians.
    pub turn: f64,
    pub tilt: f64,
    pub flat: bool, // no perspective
}

/// Half the height of the picture at distance 1: Blender's 50 mm view.
const SPREAD: f64 = 0.36;

impl Camera {
    pub const FIRST: Camera = Camera {
        target: [0.0, 0.0, 0.5],
        distance: 6.0,
        turn: -0.9,
        tilt: 0.45,
        flat: false,
    };

    /// Unit vectors to the right, up and toward the camera.
    pub fn axes(&self) -> [[f64; 3]; 3] {
        let ((st, ct), (se, ce)) = (self.turn.sin_cos(), self.tilt.sin_cos());
        let back = [ct * ce, st * ce, se];
        let right = [-st, ct, 0.0];
        let up = [-ct * se, -st * se, ce];
        [right, up, back]
    }

    pub fn eye(&self) -> [f64; 3] {
        let [_, _, back] = self.axes();
        std::array::from_fn(|i| self.target[i] + back[i] * self.distance)
    }

    /// Half the height of what is seen at the target.
    pub fn half(&self) -> f64 {
        self.distance * SPREAD
    }

    pub fn spread() -> f64 {
        SPREAD
    }

    /// Looks from this side, in degrees, without perspective.
    pub fn from(&mut self, turn: f64, tilt: f64) {
        (self.turn, self.tilt, self.flat) = (turn.to_radians(), tilt.to_radians(), true);
    }

    /// The line into the scene through this place in the view (as [`Camera::place`] gives it): a start and a direction.
    pub fn ray(&self, [x, y]: [f64; 2]) -> [[f64; 3]; 2] {
        let ([right, up, back], eye) = (self.axes(), self.eye());
        let side = |s: f64| std::array::from_fn(|i| (right[i] * x + up[i] * y) * s);
        if self.flat {
            let off: [f64; 3] = side(self.half());
            // without perspective, what is behind the eye is seen as well
            return [
                std::array::from_fn(|i| eye[i] + off[i] + back[i] * 100.0),
                back.map(|b| -b),
            ];
        }
        let off: [f64; 3] = side(SPREAD);
        let to: [f64; 3] = std::array::from_fn(|i| off[i] - back[i]);
        let long = to.iter().map(|x| x * x).sum::<f64>().sqrt();
        [eye, to.map(|x| x / long)]
    }

    /// Turns by a drag, in parts of the view's height.
    pub fn orbit(&mut self, by: [f64; 2]) {
        self.turn -= by[0] * 3.0;
        self.tilt = (self.tilt + by[1] * 3.0).clamp(-1.5, 1.5);
        self.flat = false;
    }

    pub fn pan(&mut self, by: [f64; 2]) {
        let [right, up, _] = self.axes();
        let all = self.half() * 2.0;
        for i in 0..3 {
            self.target[i] += (up[i] * by[1] - right[i] * by[0]) * all;
        }
    }

    pub fn zoom(&mut self, steps: f64) {
        self.distance = (self.distance * 0.87f64.powf(steps)).clamp(1e-4, 1e7);
    }

    /// Puts a box in the middle of the view.
    pub fn frame(&mut self, low: [f64; 3], high: [f64; 3]) {
        self.target = std::array::from_fn(|i| (low[i] + high[i]) / 2.0);
        let size = (0..3).map(|i| (high[i] - low[i]).powi(2)).sum::<f64>().sqrt();
        self.distance = (size / 2.0 / SPREAD * 1.1).max(0.01);
    }

    /// Where a point lies in the view: from -1 to 1 up, and as much times the width's share across. The last is how far.
    pub fn place(&self, at: [f64; 3]) -> [f64; 3] {
        let axes = self.axes();
        let eye = self.eye();
        let to: [f64; 3] = std::array::from_fn(|i| at[i] - eye[i]);
        let dot = |a: [f64; 3]| (0..3).map(|i| a[i] * to[i]).sum::<f64>();
        let far = -dot(axes[2]);
        let scale = if self.flat { self.half() } else { far.max(1e-9) * SPREAD };
        [dot(axes[0]) / scale, dot(axes[1]) / scale, far]
    }
}

impl Default for Look {
    fn default() -> Look {
        Look {
            arrange: vec![],
            tools: true,
            still: false,
            shading: Shading::Solid,
            grid: true,
            camera: Camera::FIRST,
            search: false,
            history: false,
            frame: None,
            nodes_seen: None,
            trial: false,
            meter: false,
            quit: false,
        }
    }
}
