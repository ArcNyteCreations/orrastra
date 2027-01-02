// SPDX-License-Identifier: GPL-3.0-or-later
//! What belongs to one window and not to the scene: where the camera stands and what is open. Not undone, and changed on
//! the window's own thread, so the view follows the hand at once.

use std::collections::HashSet;
use std::sync::Arc;

use orrastra_field::HandleKind;
use orrastra_nodes::CHANNELS;
use orrastra_scene::{Map, Name, Turn, V3, Value, flipped};

use crate::tools::PAINT;
use crate::{Brushes, Camera, Handling, Kit, PreferenceChange, Preferences, SolidLook, State};

/// What a panel shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Editor {
    View,
    Objects,
    Settings,
    Steps,
    Layers,
    Nodes,
    Python,
    Addons,
    Ai,
    /// The pictures of renders: the render window.
    Render,
}

/// What the render window shows of a picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Channel {
    #[default]
    Colors,
    Red,
    Green,
    Blue,
    Depth,
}

/// How it shows two.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Compare {
    Wipe,
    Side,
    Difference,
}

/// What is asked of the render window that the mouse was in last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderAsk {
    Fit,
    /// A pixel for each of the screen's.
    Exact,
    /// The same again shows all colors.
    Channel(Channel),
    /// The same again shows one alone.
    Compare(Compare),
    Flip,
    /// How it was made.
    Made,
    /// A slot, by its place.
    Show(usize),
    /// The next slot with a picture, or the one before.
    Along(bool),
    Newest,
    Save,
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

impl Colors {
    /// With the names they have among the preferences.
    pub const ALL: [(Colors, &str); 4] = [
        (Colors::Dark, "Dark"),
        (Colors::Light, "Light"),
        (Colors::Contrast, "High Contrast"),
        (Colors::System, "Same as Windows"),
    ];

    pub fn name(self) -> &'static str {
        Colors::ALL.iter().find(|c| c.0 == self).map_or("", |c| c.1)
    }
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
    /// As a render shows it, from the picture engine.
    Rendered,
}

/// What a view shows alone of materials and paint, without light.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Only {
    /// The place of one of [`orrastra_nodes::CHANNELS`].
    Channel(usize),
    /// The mask that is picked, or that of the picked layer: see [`shown_mask`].
    Mask,
}

impl Only {
    /// All, in the order a key goes through them.
    pub fn all() -> impl DoubleEndedIterator<Item = Only> + Clone {
        (0..CHANNELS.len()).map(Only::Channel).chain([Only::Mask])
    }

    /// Its id and its name.
    pub fn named(self) -> (&'static str, &'static str) {
        let Only::Channel(channel) = self else {
            return ("mask", "Mask");
        };
        let names = [
            "Base Color",
            "Roughness",
            "Metallic",
            "Specular",
            "Normal",
            "Height",
            "Emission",
            "Transparency",
            "Coat",
            "Anisotropic",
            "Anisotropy Direction",
        ];
        (CHANNELS[channel], names[channel])
    }
}

/// The mask that is meant when a view shows one alone: the picked one, else that of the picked layer, else that of the topmost layer of
/// the active object.
pub fn shown_mask(state: &State) -> Option<Name> {
    let scene = &state.scene;
    let top = || scene.objects().get(state.active.as_ref()?)?.paint();
    let (id, node) = scene.nodes().full(state.nodes.last().or_else(top)?)?;
    let gives = scene.kind(node)?.outputs.first()?;
    if *gives.id == *"mask" {
        return Some(id.clone());
    }
    scene.wires_in(id).find(|w| *w.into == *"mask").map(|w| w.from.clone())
}

/// A line drawn in the view to pick what is in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outline {
    Box,
    Lasso,
    /// A circle that paints. It stays in the hand until it is put away.
    Brush,
}

/// What one window shows. One value says where the person is.
#[derive(Clone, Debug)]
pub struct Look {
    /// What the panels and windows are to do; the window does it and clears it.
    pub arrange: Vec<Arrange>,
    pub tools: bool,
    /// Nothing glides: the person or the system wants it so.
    pub still: bool,
    /// The views of all panels. A panel has one, two beside each other, or four: above, one's own, the front and the right.
    pub views: Vec<View>,
    /// The view the mouse is in, or was in last. Keys and menus go to it.
    pub at: usize,
    pub navigation: Navigation,
    /// The tool the hand holds, by its command or [`crate::SHAPE`]: what a drag in a view does. None picks.
    pub tool: Option<&'static str>,
    /// Which of the cutter's tools comes when it is asked for.
    pub cuts: &'static str,
    /// What it cuts with again, when that is not what was cut with last.
    pub cutter: Option<Map>,
    /// The kit piece that goes on a face with the next click: its name, and what is in its file.
    pub kit: Option<(Name, Name)>,
    /// While an outline is drawn, the walls and the floor of what it cuts are shown too.
    pub cut_body: bool,
    /// With Shape only these light up. None: points, edges and faces.
    pub only: Option<HandleKind>,
    pub handling: Handling,
    /// The next click says where this is.
    pub aim: Option<Aim>,
    /// The point a click gave to turn about. Another pivot ends it, and another selection, unless it is pinned.
    pub pivot_at: Option<orrastra_scene::V3>,
    pub pivot_pinned: bool,
    /// Move and Rotate, and their arrows, take the origins of what is picked and leave the shapes.
    pub only_origins: bool,
    /// The next X, Y or Z mirrors what is picked across that axis.
    pub mirrors: bool,
    /// What is added goes where the next click says.
    pub adds_by_click: bool,
    /// The next drag draws this, wherever it begins.
    pub outline: Option<Outline>,
    /// Box and lasso take only what is in them as a whole.
    pub wholly: bool,
    /// They also take points, edges and faces that are hidden. X-ray does it too.
    pub see_through: bool,
    /// With Shape only the objects that are picked light up, and a click on another one doesn't go there.
    pub stays: bool,
    /// No click and no box changes what is picked.
    pub locked_pick: bool,
    pub sculpts: Brushes,
    pub paints: Brushes,
    /// How far the brush that picks reaches, in points.
    pub brush: f32,
    /// Pressed keys are shown in the view.
    pub keys: bool,
    /// What the render window is to do; the window does it and clears it.
    pub render: Vec<RenderAsk>,
    /// Set when a view is to do this; the window does it and clears it.
    pub task: Option<Task>,
    pub search: bool,
    /// Set when a box about files is to open: "recent", "older", "files", "unused", "kit". The window does it and clears it.
    pub boxed: Option<&'static str>,
    /// The list of steps to undo is open.
    pub history: bool,
    /// The list of work that can be recovered is open.
    pub recover: bool,
    /// The box with what is used of memory and disk is open.
    pub memory: bool,
    /// Set when the view, or the node editor under the mouse, is to show these; the window does it and clears it.
    pub frame: Option<Seen>,
    /// The same for the node editor, wherever the mouse is.
    pub nodes_seen: Option<Seen>,
    /// Measurements of the window itself.
    pub meter: bool,
    /// Set to play the speed trial; the window does it and clears it.
    pub trial: bool,
    pub quit: bool,
    /// Tooltips say what scripts call each thing.
    pub script_names: bool,
    /// Set to run what is selected in the editor; the window does it and clears it.
    pub run_selection: bool,
    /// The frame that is shown. It can lie between two. None until a scene is there to say where it starts.
    pub time: Option<f64>,
    pub plays: bool,
    /// Set to go to another frame; the window does it and clears it.
    pub go: Option<Go>,
    /// The preferences are shown, in place of the scene.
    pub preferences: bool,
    /// Set to open one of these over the window; the window does it and clears it.
    pub opens: Option<Opens>,
}

/// Where in time to go.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Go {
    First,
    Last,
    By(f64),
    /// To the next key of what is picked, or to the one before.
    Key(bool),
}

/// The commands that lie round the mouse together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pie {
    /// Sides to look from.
    View,
    /// Where the 3D cursor and what is picked can go.
    Snap,
    Axes,
    Pivot,
    /// The outlines of the cutter.
    Cut,
    /// Lines, slots and small parts.
    Details,
}

/// What the next click in the view gives a place to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aim {
    /// The point tools turn about, until something else is picked.
    Pivot,
    /// The work plane.
    Plane,
    /// The origins of what is picked, or of what is clicked.
    Origin,
    /// What this command adds.
    New(&'static str),
    /// What is picked, which then turns towards it.
    Towards,
    /// The part of a shape that what is picked then goes along with.
    Follow,
    /// The side of what is picked, or of what is clicked, that is then laid on another.
    Side,
    /// That other side.
    OtherSide,
    /// The work plane, which then faces the view.
    PlaneFacing,
    /// Where the shine of the picked lights is then seen.
    Shine,
    /// A place the picked lights then face, straight out from it.
    LightFace,
    /// What is then to throw a shadow.
    ShadowCaster,
    /// Where that shadow falls.
    Shadow,
}

/// What a command opens over the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opens {
    Messages,
    Jobs,
    Renders,
    Help,
    About,
    Favorites,
    /// The Add menu, under the mouse.
    Add,
    /// Up to eight commands round the mouse.
    Pie(Pie),
    /// The shapes to cut with that were kept, and the last ones.
    CutShapes,
    /// The ring with what can be added, round the mouse.
    AddRing,
    /// How shapes look in Solid and Color.
    Solid,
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
    pub solid: SolidLook,
    /// With [`Shading::Rendered`]. It is not kept for the next start.
    pub only: Option<Only>,
    /// All that lies over the shapes: grid, names, origins, marks. Off, only the shapes are left.
    pub overlays: bool,
    pub grid: bool,
    pub axes: bool,
    /// The origins of all objects, not only of what is picked.
    pub origins: bool,
    pub names: bool,
    pub counts: bool,
    /// How long, how big and how far apart the picked points, edges and faces are.
    pub sizes: bool,
    /// Stripes over the shapes, as of lamps in a mirror, that break where a surface has a kink.
    pub stripes: bool,
    /// Faces are blue from the front and red from the back.
    pub sides: bool,
    /// Through a camera, Rendered blurs what its lens does.
    pub lens_blur: bool,
    /// Through a camera, what is sharp is marked.
    pub peaking: bool,
    /// In Rendered, the grain is taken out while something moves, until a view at rest has samples enough to do without.
    pub denoise: bool,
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
    /// It is the camera in use: where the shot cuts to another, so does the view.
    pub cuts: bool,
}

/// What a view does that needs the scene or the mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    /// Puts what is under the mouse in the middle.
    Center,
    /// The next box that is drawn is filled with what is in it.
    ZoomBox,
    /// The next box that is drawn is all that renders make of the camera's picture.
    RenderRegion,
    Walk,
    Alone,
    /// Leaves out what is picked.
    Without,
    Through,
    CameraToView,
    Follow,
    /// Looks straight onto the work plane.
    OntoPlane,
    /// Lays the work plane by the points, edges and faces that are picked, and may look onto it then.
    PlaneToPicks {
        looks: bool,
    },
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
            solid: SolidLook::default(),
            only: None,
            overlays: true,
            grid: true,
            axes: true,
            origins: false,
            names: false,
            counts: false,
            sizes: true,
            stripes: false,
            denoise: true,
            sides: false,
            lens_blur: true,
            peaking: false,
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
    /// Shows all of it this way.
    pub fn shade(&mut self, shading: Shading) {
        (self.shading, self.only) = (shading, None);
    }

    /// Shows this alone, or all with its materials again.
    pub fn show_only(&mut self, only: Option<Only>) {
        (self.shading, self.only) = (Shading::Rendered, only);
    }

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

    /// Looks straight onto a plane, its X to the right, and at `at`, as near as before.
    pub fn onto_plane(&mut self, at: V3, turn: &Turn) {
        self.through = None;
        let mut to = self.camera;
        to.look(flipped(turn));
        to.target = at;
        // as from a side: turning it brings the perspective back
        to.side = to.side || !to.flat;
        to.flat = true;
        self.jump(to);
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
        all.set("rendered", (self.shading == Shading::Rendered).into());
        let on = [
            ("overlays", self.overlays),
            ("grid", self.grid),
            ("axes", self.axes),
            ("origins", self.origins),
            ("names", self.names),
            ("counts", self.counts),
            ("sizes", self.sizes),
            ("stripes", self.stripes),
            ("sides", self.sides),
            ("lens_blur", self.lens_blur),
            ("peaking", self.peaking),
            ("denoise", self.denoise),
            ("xray", self.xray),
            ("locked", self.locked),
        ];
        on.into_iter().for_each(|(name, on)| all.set(name, on.into()));
        if let Some(solid) = self.solid.write() {
            all.set("solid", solid);
        }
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
        let shading = match (is("rendered", false), is("colors", false)) {
            (true, _) => Shading::Rendered,
            (_, true) => Shading::Color,
            _ => Shading::Solid,
        };
        Some(View {
            panel: all.get("panel").and_then(Value::number).unwrap_or(0.0) as u64,
            camera: Camera::read(all)?,
            shading,
            solid: SolidLook::read(all.get("solid")),
            only: None,
            overlays: is("overlays", true),
            grid: is("grid", true),
            axes: is("axes", true),
            origins: is("origins", false),
            names: is("names", false),
            counts: is("counts", false),
            sizes: is("sizes", true),
            stripes: is("stripes", false),
            sides: is("sides", false),
            lens_blur: is("lens_blur", true),
            peaking: is("peaking", false),
            denoise: is("denoise", true),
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
            arrange: vec![],
            render: vec![],
            tools: true,
            still: false,
            views: vec![View::default()],
            at: 0,
            navigation: Navigation::of(&Preferences::default()),
            tool: None,
            cuts: "cut_box",
            cutter: None,
            kit: None,
            cut_body: true,
            only: None,
            handling: Handling::default(),
            aim: None,
            pivot_at: None,
            pivot_pinned: false,
            only_origins: false,
            mirrors: false,
            adds_by_click: false,
            outline: None,
            wholly: false,
            see_through: false,
            stays: true,
            locked_pick: false,
            sculpts: Brushes::new(Kit::Sculpt),
            paints: Brushes::new(Kit::Paint),
            brush: 25.0,
            keys: false,
            task: None,
            search: false,
            history: false,
            recover: false,
            boxed: None,
            memory: false,
            frame: None,
            nodes_seen: None,
            trial: false,
            meter: false,
            quit: false,
            script_names: false,
            run_selection: false,
            time: None,
            plays: false,
            go: None,
            preferences: false,
            opens: None,
        }
    }
}

impl Look {
    /// Those of the tool in the hand. For sculpting when it has none.
    pub fn brushes(&self) -> &Brushes {
        if self.tool == Some(PAINT) {
            &self.paints
        } else {
            &self.sculpts
        }
    }

    pub fn brushes_mut(&mut self) -> &mut Brushes {
        if self.tool == Some(PAINT) {
            &mut self.paints
        } else {
            &mut self.sculpts
        }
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

    /// Steps of a key: turns to the side and up, unless turning is locked.
    pub fn step(&mut self, side: f64, up: f64) {
        let angle = self.navigation.turn_step.to_radians();
        let view = self.view_mut();
        if view.locked {
            return;
        }
        view.through = None;
        let mut to = view.camera;
        to.orbit(to.target, [side * angle, up * angle]);
        view.go(to);
    }

    /// The same about the line of sight.
    pub fn roll(&mut self, side: f64) {
        let angle = self.navigation.turn_step.to_radians();
        let view = self.view_mut();
        if view.locked {
            return;
        }
        let mut to = view.camera;
        to.roll(side * angle);
        view.go(to);
    }

    /// The views of a panel. A new panel gets one like the one the person is in.
    pub fn views_of(&mut self, panel: u64) -> Vec<usize> {
        if !self.views.iter().any(|v| v.panel == panel) {
            let view = View {
                panel,
                locked: false,
                ..self.view().clone()
            };
            self.views.push(view);
        }
        let all = self.views.iter().enumerate();
        all.filter(|(_, v)| v.panel == panel).map(|(i, _)| i).collect()
    }

    /// Forgets the views of the other panels, but never the last view.
    pub fn keep_views(&mut self, keep: impl Fn(u64) -> bool) {
        if !self.views.iter().any(|v| keep(v.panel)) {
            return;
        }
        self.at = self.views[..self.at].iter().filter(|v| keep(v.panel)).count();
        self.views.retain(|v| keep(v.panel));
        self.at = self.at.min(self.views.len() - 1);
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

    /// The three views from the sides, or without them again. One's own is there as it was, whichever the mouse is in.
    pub(crate) fn four_views(&mut self) {
        match self.views_of(self.view().panel)[..] {
            [_, own, _, _] => {
                self.at = own;
                self.split(1);
            }
            _ => self.split(4),
        }
    }

    /// So many views in the panel, 1, 2 or 4. The one the person is in stays.
    pub fn split(&mut self, many: usize) {
        let from_sides = self.views_of(self.view().panel).len() == 4;
        let mut one = View {
            alone: None,
            ..self.view().clone()
        };
        let mut mine = self.views.swap_remove(self.at);
        // those from the sides don't turn, but only as long as they stand beside one that does
        mine.locked &= !from_sides && many != 4;
        let side = |side| {
            let mut view = one.clone();
            (view.locked, view.through, view.follows, view.before) = (true, None, None, vec![]);
            view.look_from(side, false);
            (view.glide, view.before) = (None, vec![]);
            view
        };
        self.views.retain(|v| v.panel != one.panel);
        let (views, at) = match many {
            4 => (vec![side(2), mine, side(4), side(0)], 1),
            2 => {
                one.locked = mine.locked;
                (vec![mine, one], 0)
            }
            _ => (vec![mine], 0),
        };
        self.at = self.views.len() + at;
        self.views.extend(views);
    }

    /// For the file of a scene: where its views look, and what its tools go by.
    pub fn write(&self) -> Value {
        let views: Vec<Value> = self.views.iter().map(View::write).collect();
        let all = [
            ("views", Value::List(views.into())),
            ("at", (self.at as i64).into()),
            ("wholly", self.wholly.into()),
            ("see_through", self.see_through.into()),
            ("stays", self.stays.into()),
            ("brush", f64::from(self.brush).into()),
        ];
        let frame = self.time.map(|t| ("frame", t.into()));
        let all = all.into_iter().chain(frame).map(|(n, v)| (n.into(), v));
        Value::Map(all.chain(self.handling.write()).collect())
    }

    /// How small and how big the brush can be.
    pub const BRUSH: [f32; 2] = [2.0, 400.0];

    /// Shows what a file says, as far as it makes sense. Whether it said where the views look.
    pub fn read(&mut self, all: &Value) -> bool {
        let Value::Map(all) = all else { return false };
        let views = all.get("views").and_then(Value::list).unwrap_or_default();
        let view = |v: &Value| match v {
            Value::Map(v) => View::read(v),
            _ => None,
        };
        let views: Vec<View> = views.iter().filter_map(view).collect();
        let many = |panel| views.iter().filter(|v| v.panel == panel).count();
        let says = !views.is_empty() && views.iter().all(|v| [1, 2, 4].contains(&many(v.panel)));
        if says {
            let at = all.get("at").and_then(Value::number).unwrap_or(0.0) as usize;
            (self.at, self.views) = (at.min(views.len() - 1), views);
        }
        self.handling.read(all);
        if let Some(brush) = all.get("brush").and_then(Value::number) {
            self.brush = (brush as f32).clamp(Look::BRUSH[0], Look::BRUSH[1]);
        }
        for (name, on) in [
            ("wholly", &mut self.wholly),
            ("see_through", &mut self.see_through),
            ("stays", &mut self.stays),
        ] {
            if let Some(Value::Bool(is)) = all.get(name) {
                *on = *is;
            }
        }
        says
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
}
