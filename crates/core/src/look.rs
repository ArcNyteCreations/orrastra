// SPDX-License-Identifier: GPL-3.0-or-later
//! What belongs to one window and not to the scene: where the camera stands and what is open. Not undone, and changed on
//! the window's own thread, so the view follows the hand at once.

use std::collections::HashSet;
use std::sync::Arc;

use orrastra_scene::{Map, Name, Value};

use crate::{Camera, PreferenceChange, Preferences};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Workspace {
    Layout,
    Modeling,
    Shading,
}

impl Workspace {
    pub const ALL: [(Workspace, &str); 3] = [
        (Workspace::Layout, "Layout"),
        (Workspace::Modeling, "Modeling"),
        (Workspace::Shading, "Shading"),
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Nodes,
    Python,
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
    pub workspace: Workspace,
    pub panel: Option<Panel>,
    pub sidebar: bool,
    pub tools: bool,
    /// The views of all panels. A panel has one, two beside each other, or four: above, one's own, the front and the right.
    pub views: Vec<View>,
    /// The view the mouse is in, or was in last. Keys and menus go to it.
    pub at: usize,
    pub navigation: Navigation,
    /// Set when a view is to do this; the window does it and clears it.
    pub task: Option<Task>,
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
    /// The preferences are shown, in place of the scene.
    pub preferences: bool,
    /// Set to open one of these over the window; the window does it and clears it.
    pub opens: Option<Opens>,
}

/// What a command opens over the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opens {
    Messages,
    Jobs,
    Help,
    About,
    Favorites,
    /// The Add menu, under the mouse.
    Add,
    ViewPie,
    /// The first of the menus at the top, to go on with the arrow keys.
    Menus,
    /// Puts what a report of a mistake needs on the clipboard.
    Report,
}

/// One 3D view: where it looks from and what it shows.
#[derive(Clone, Debug)]
pub struct View {
    /// The panel it is in.
    pub panel: u64,
    pub camera: Camera,
    pub shading: Shading,
    /// All that lies over the shapes: grid, names, origins, marks. Off, only the shapes are left.
    pub overlays: bool,
    pub grid: bool,
    pub axes: bool,
    /// The origins of all objects, not only of what is picked.
    pub origins: bool,
    pub names: bool,
    pub counts: bool,
    /// Shapes let through what is behind them.
    pub xray: bool,
    /// How much of that comes through a shape, from 0 to 1.
    pub clear: f64,
    /// Which kinds are shown, and which can be picked.
    pub shows: Kinds,
    pub picks: Kinds,
    pub alone: Option<Alone>,
    /// It looks from this object, along its own axes: down its Z, with Y up.
    pub through: Option<Through>,
    /// It goes along with this object, which was here when it was last seen.
    pub follows: Option<(Name, Option<[f64; 3]>)>,
    /// Turning is off; it slides and zooms together with the others that are so.
    pub locked: bool,
    /// Where it looked from before each jump, the last one last.
    before: Vec<Camera>,
    /// Where it comes from while it glides, and since when, in the window's seconds.
    pub glide: Option<(Camera, Option<f64>)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kinds {
    pub shapes: bool,
    pub empties: bool,
}

/// Only some objects are shown, in this view alone.
#[derive(Clone, Debug)]
pub struct Alone {
    /// All the others there were when it began. What is made since is shown.
    pub others: Arc<HashSet<Name>>,
    pub before: Camera,
}

#[derive(Clone, Debug)]
pub struct Through {
    pub object: Name,
    pub before: Camera,
    /// Moving the view moves the object.
    pub moves: bool,
}

/// What a view does that needs the scene or the mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    /// Puts what is under the mouse in the middle.
    Center,
    /// The next box that is drawn is filled with what is in it.
    ZoomBox,
    Walk,
    Alone,
    /// Leaves out what is picked.
    Without,
    Through,
    Follow,
}

/// What the mouse does in a view. The same in all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ways {
    Blender,
    Maya,
    Max,
    Houdini,
}

/// How the person wants to move in a view: from their preferences.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Navigation {
    pub ways: Ways,
    /// Turns about what is picked, not about what is under the mouse.
    pub about_picked: bool,
    /// Turns without a horizon.
    pub ball: bool,
    pub zoom_to_mouse: bool,
    /// The digits above the letters look from the sides, for keyboards without a number pad.
    pub digits: bool,
    /// Two fingers on a touchpad turn the view, and with Ctrl they zoom.
    pub touchpad: bool,
    /// A new place to look from is glided to.
    pub glides: bool,
    pub turn_speed: f64,
    /// How far a key turns, in degrees.
    pub turn_step: f64,
    /// Looking from a side has no perspective.
    pub flat_sides: bool,
    /// Zooms by dragging to the side, not up and down.
    pub zoom_sideways: bool,
    pub zoom_reversed: bool,
    /// How far a button goes before it is a drag, in points. Less is a click.
    pub drags: f32,
    /// The ball and the buttons in the view.
    pub ball_shown: bool,
    pub puck: Puck,
}

/// How a 3D mouse moves a view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Puck {
    pub speed: f64,
    /// So little is a cap that rests.
    pub rests: f64,
    /// Which axes are turned round: to the side, up, near, tipping, turning.
    pub reversed: [bool; 5],
}

const WAYS: [(Ways, &str); 4] = [
    (Ways::Blender, "Blender"),
    (Ways::Maya, "Maya"),
    (Ways::Max, "3ds Max"),
    (Ways::Houdini, "Houdini"),
];

impl Navigation {
    pub fn of(chosen: &Preferences) -> Navigation {
        let ways = chosen.text("navigation_ways");
        let reversed = |id: &str, i: usize| {
            let all = chosen.get(id);
            all.list().and_then(|l| l.get(i)) == Some(&Value::Bool(true))
        };
        Navigation {
            ways: WAYS.iter().find(|w| *w.1 == *ways).map_or(Ways::Blender, |w| w.0),
            about_picked: chosen.is("turn_about_picked"),
            ball: chosen.is("turn_as_ball"),
            zoom_to_mouse: chosen.is("zoom_to_mouse"),
            digits: chosen.is("digits_are_pad"),
            touchpad: chosen.is("two_fingers_turn"),
            glides: chosen.is("glides"),
            turn_speed: chosen.number("turn_speed"),
            turn_step: chosen.number("turn_step"),
            flat_sides: chosen.is("flat_from_sides"),
            zoom_sideways: *chosen.text("zoom_drag") == *"To the Side",
            zoom_reversed: chosen.is("zoom_reversed"),
            drags: chosen.number("drag_threshold") as f32,
            ball_shown: chosen.is("navigation_ball"),
            puck: Puck {
                speed: chosen.number("puck_speed"),
                rests: chosen.number("puck_rests"),
                reversed: std::array::from_fn(|i| match i {
                    0..3 => reversed("puck_slides_reversed", i),
                    _ => reversed("puck_turns_reversed", i - 3),
                }),
            },
        }
    }

    /// What a command of the menus changed since, for the person's preferences.
    pub fn changes(&self, since: &Navigation) -> Vec<PreferenceChange> {
        let mut all = vec![];
        if self.ways != since.ways {
            let name = WAYS.iter().find(|w| w.0 == self.ways).expect("all are there").1;
            all.push(Preferences::set("navigation_ways", name.into()));
        }
        for (id, now, was) in [
            ("turn_about_picked", self.about_picked, since.about_picked),
            ("turn_as_ball", self.ball, since.ball),
            ("zoom_to_mouse", self.zoom_to_mouse, since.zoom_to_mouse),
            ("glides", self.glides, since.glides),
            ("digits_are_pad", self.digits, since.digits),
            ("two_fingers_turn", self.touchpad, since.touchpad),
        ] {
            if now != was {
                all.push(Preferences::set(id, now.into()));
            }
        }
        all
    }
}

impl Default for View {
    fn default() -> View {
        let all = Kinds {
            shapes: true,
            empties: true,
        };
        View {
            panel: 0,
            camera: Camera::FIRST,
            shading: Shading::Solid,
            overlays: true,
            grid: true,
            axes: true,
            origins: false,
            names: false,
            counts: false,
            xray: false,
            clear: 0.5,
            shows: all,
            picks: all,
            alone: None,
            through: None,
            follows: None,
            locked: false,
            before: vec![],
            glide: None,
        }
    }
}

impl View {
    /// Lets through so many times as much, with X-ray on.
    pub fn see_through(&mut self, times: f64) {
        self.xray = true;
        self.clear = (self.clear * times).clamp(0.1, 0.95);
    }

    /// Looks from somewhere else, and remembers from where it did.
    pub fn jump(&mut self, to: Camera) {
        const MOST: usize = 50;
        if to == self.camera {
            return;
        }
        if self.before.len() == MOST {
            self.before.remove(0);
        }
        self.before.push(self.camera);
        self.go(to);
    }

    /// The same without remembering.
    pub fn go(&mut self, to: Camera) {
        self.glide = Some((self.camera, None));
        self.camera = to;
    }

    pub fn go_back(&mut self) {
        if let Some(to) = self.before.pop() {
            self.through = None;
            self.go(to);
        }
    }

    fn side(&mut self, turn: f64, tilt: f64) {
        self.through = None;
        let mut to = self.camera;
        to.from(turn, tilt);
        self.jump(to);
    }

    /// Looks from this side. From there already: from the opposite one, when `flips`.
    fn look_from(&mut self, side: usize, flips: bool) {
        use crate::camera::SIDES;
        let there = self.camera.is_from() == Some(SIDES[side].0);
        let (_, turn, tilt) = SIDES[if there && flips { (side + 3) % 6 } else { side }];
        self.side(turn, tilt);
    }

    /// Looks from the other end of the line of sight.
    pub fn turn_round(&mut self) {
        let mut to = self.camera;
        match to.is_from() {
            Some("Top" | "Bottom") => to.tilt = -to.tilt,
            _ => (to.turn, to.tilt) = (to.turn + std::f64::consts::PI, -to.tilt),
        }
        self.through = None;
        self.jump(to);
    }

    fn write(&self) -> Value {
        // looking through an object ends with the sitting; from where it looked stays
        let mut all = self.through.as_ref().map_or(self.camera, |t| t.before).write();
        all.set("panel", (self.panel as i64).into());
        all.set("clear", self.clear.into());
        all.set("colors", (self.shading == Shading::Color).into());
        let on = [
            ("overlays", self.overlays),
            ("grid", self.grid),
            ("axes", self.axes),
            ("origins", self.origins),
            ("names", self.names),
            ("counts", self.counts),
            ("xray", self.xray),
            ("locked", self.locked),
        ];
        on.into_iter().for_each(|(name, on)| all.set(name, on.into()));
        if let Some((object, _)) = &self.follows {
            all.set("follows", Value::Text(object.clone()));
        }
        Value::Map(all)
    }

    fn read(all: &Map) -> Option<View> {
        let is = |name: &str, usual| match all.get(name) {
            Some(Value::Bool(on)) => *on,
            _ => usual,
        };
        let color = is("colors", false);
        Some(View {
            panel: all.get("panel").and_then(Value::number).unwrap_or(0.0) as u64,
            camera: Camera::read(all)?,
            shading: if color { Shading::Color } else { Shading::Solid },
            overlays: is("overlays", true),
            grid: is("grid", true),
            axes: is("axes", true),
            origins: is("origins", false),
            names: is("names", false),
            counts: is("counts", false),
            xray: is("xray", false),
            clear: all.get("clear").and_then(Value::number).unwrap_or(0.5).clamp(0.1, 0.95),
            locked: is("locked", false),
            follows: all.text("follows").map(|o| (o.clone(), None)),
            ..View::default()
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    All,
    Picked,
}

impl Default for Look {
    fn default() -> Look {
        Look {
            workspace: Workspace::Layout,
            panel: None,
            sidebar: true,
            tools: true,
            views: vec![View::default()],
            at: 0,
            navigation: Navigation::of(&Preferences::default()),
            task: None,
            search: false,
            history: false,
            frame: None,
            nodes_seen: None,
            trial: false,
            meter: false,
            quit: false,
            preferences: false,
            opens: None,
        }
    }
}

impl Look {
    pub fn go(&mut self, to: Workspace) {
        self.workspace = to;
        self.panel = (to == Workspace::Shading).then_some(Panel::Nodes);
    }

    pub fn view(&self) -> &View {
        &self.views[self.at]
    }

    pub fn view_mut(&mut self) -> &mut View {
        &mut self.views[self.at]
    }

    /// The person looks from this side. From there already: from the opposite one, when `flips`.
    pub fn look_from(&mut self, side: usize, flips: bool) {
        let flat_sides = self.navigation.flat_sides;
        let view = self.view_mut();
        let was = view.camera;
        view.look_from(side, flips);
        if !flat_sides {
            (view.camera.flat, view.camera.side) = (was.flat, was.side);
        }
    }

    /// Steps of a key: turns to the side and up.
    pub fn step(&mut self, side: f64, up: f64) {
        let angle = self.navigation.turn_step.to_radians();
        let view = self.view_mut();
        view.through = None;
        let mut to = view.camera;
        to.orbit(to.target, [side * angle, up * angle]);
        view.go(to);
    }

    /// The same about the line of sight.
    pub fn roll(&mut self, side: f64) {
        let angle = self.navigation.turn_step.to_radians();
        let view = self.view_mut();
        let mut to = view.camera;
        to.roll(side * angle);
        view.go(to);
    }

    /// The views of a panel. A new panel gets one like the one the person is in.
    pub fn views_of(&mut self, panel: u64) -> Vec<usize> {
        if !self.views.iter().any(|v| v.panel == panel) {
            let view = View {
                panel,
                ..self.view().clone()
            };
            self.views.push(view);
        }
        let all = self.views.iter().enumerate();
        all.filter(|(_, v)| v.panel == panel).map(|(i, _)| i).collect()
    }

    /// The locked views of the panel show the same place, as near as the one the person is in, if that is one of them.
    pub fn together(&mut self) {
        let View {
            camera,
            panel,
            locked: true,
            ..
        } = *self.view()
        else {
            return;
        };
        for view in self.views.iter_mut().filter(|v| v.locked && v.panel == panel) {
            (view.camera.target, view.camera.distance) = (camera.target, camera.distance);
        }
    }

    /// So many views in the panel, 1, 2 or 4. The one the person is in stays.
    pub fn split(&mut self, many: usize) {
        let one = View {
            alone: None,
            ..self.view().clone()
        };
        let mut mine = self.views.swap_remove(self.at);
        let side = |side| {
            let mut view = one.clone();
            (view.locked, view.through, view.follows, view.before) = (true, None, None, vec![]);
            view.look_from(side, false);
            (view.glide, view.before) = (None, vec![]);
            view
        };
        self.views.retain(|v| v.panel != one.panel);
        let (views, at) = match many {
            4 => {
                mine.locked = false;
                (vec![side(2), mine, side(4), side(0)], 1)
            }
            2 => (vec![mine, one], 0),
            _ => (vec![mine], 0),
        };
        self.at = self.views.len() + at;
        self.views.extend(views);
    }

    /// For the file of a scene: where its views look, and what is open.
    pub fn write(&self) -> Value {
        let views: Vec<Value> = self.views.iter().map(View::write).collect();
        let panel = match self.panel {
            Some(Panel::Nodes) => "nodes",
            Some(Panel::Python) => "python",
            None => "",
        };
        let workspace = Workspace::ALL
            .iter()
            .find(|w| w.0 == self.workspace)
            .map_or("", |w| w.1);
        let all = [
            ("views", Value::List(views.into())),
            ("at", (self.at as i64).into()),
            ("workspace", workspace.into()),
            ("panel", panel.into()),
            ("sidebar", self.sidebar.into()),
            ("tools", self.tools.into()),
        ];
        Value::Map(all.into_iter().map(|(n, v)| (n.into(), v)).collect())
    }

    /// Shows what a file says, as far as it makes sense.
    pub fn read(&mut self, all: &Value) {
        let Value::Map(all) = all else { return };
        let views = all.get("views").and_then(Value::list).unwrap_or_default();
        let view = |v: &Value| match v {
            Value::Map(v) => View::read(v),
            _ => None,
        };
        let views: Vec<View> = views.iter().filter_map(view).collect();
        let many = |panel| views.iter().filter(|v| v.panel == panel).count();
        if !views.is_empty() && views.iter().all(|v| [1, 2, 4].contains(&many(v.panel))) {
            let at = all.get("at").and_then(Value::number).unwrap_or(0.0) as usize;
            (self.at, self.views) = (at.min(views.len() - 1), views);
        }
        if let Some(w) = Workspace::ALL
            .iter()
            .find(|w| all.text("workspace").is_some_and(|t| **t == *w.1))
        {
            self.workspace = w.0;
        }
        match all.text("panel").map(|t| &**t) {
            Some("nodes") => self.panel = Some(Panel::Nodes),
            Some("python") => self.panel = Some(Panel::Python),
            Some(_) => self.panel = None,
            None => {}
        }
        for (name, on) in [("sidebar", &mut self.sidebar), ("tools", &mut self.tools)] {
            if let Some(Value::Bool(is)) = all.get(name) {
                *on = *is;
            }
        }
    }

    /// Views as in a new window, for another scene: what was shown of the last one means nothing there.
    pub fn first(&mut self) {
        for view in &mut self.views {
            let side = view.locked.then_some(view.camera);
            view.camera = Camera::FIRST;
            if let Some(was) = side {
                view.camera.from(was.turn.to_degrees(), was.tilt.to_degrees());
            }
            (view.alone, view.through, view.follows, view.glide) = (None, None, None, None);
            view.before.clear();
        }
    }

    pub fn toggle(&mut self, panel: Panel) {
        self.panel = if self.panel == Some(panel) { None } else { Some(panel) };
    }
}
