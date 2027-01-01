// SPDX-License-Identifier: GPL-3.0-or-later
//! What every tool in the 3D view goes by. The tools themselves are in the crate `tools`.

use orrastra_scene::{Map, Name, Value};

/// The id of the tool that lights up points, edges and faces, among the ids of [`crate::Look::tool`]. The others are commands.
pub const SHAPE: &str = "shape";

/// The same for the tool that places the 3D cursor.
pub const CURSOR: &str = "cursor";
/// The tool that shapes with brushes.
pub const SCULPT: &str = "sculpt";
/// And the one that paints with them.
pub const PAINT: &str = "paint";
/// The tool that puts rulers into the scene.
pub const MEASURE: &str = "measure";

/// The pointer and the keys that count, whatever window they come from.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pointer {
    /// In the view, as [`Camera::place`] gives it: up from -1 to 1, across by the same measure.
    pub at: [f64; 2],
    /// Ctrl: in round steps.
    pub steps: bool,
    /// Shift: a tenth of the way, and of the steps. While an outline is drawn: both ways the same, or straight on.
    pub fine: bool,
    /// Alt: what is drawn has its middle where it began.
    pub middle: bool,
}

/// The point several objects turn and scale about, in Blender's words.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pivot {
    /// The middle of their origins.
    #[default]
    Median,
    Active,
    Cursor,
    /// Each its own origin.
    Individual,
    /// The middle of the box around them.
    Bounds,
    /// Of a part that is moved while the rest is masked: where the mask begins. Of objects as [`Pivot::Median`].
    Border,
}

impl Pivot {
    pub const ALL: [(Pivot, &str); 6] = [
        (Pivot::Median, "median"),
        (Pivot::Active, "active"),
        (Pivot::Cursor, "cursor"),
        (Pivot::Individual, "individual"),
        (Pivot::Bounds, "bounds"),
        (Pivot::Border, "border"),
    ];
}

/// Which way X, Y and Z of a tool point, in Blender's words. The key of an axis pressed again gives the world's in place of these,
/// and the object's own in place of the world's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Axes {
    #[default]
    Global,
    Local,
    /// Z out of the face that is picked.
    Normal,
    /// Those the three numbers of a rotation turn about.
    Gimbal,
    View,
    Cursor,
    Parent,
    /// Of the work plane.
    Plane,
}

impl Axes {
    pub const ALL: [(Axes, &str); 8] = [
        (Axes::Global, "global"),
        (Axes::Local, "local"),
        (Axes::Normal, "normal"),
        (Axes::Gimbal, "gimbal"),
        (Axes::View, "view"),
        (Axes::Cursor, "cursor"),
        (Axes::Parent, "parent"),
        (Axes::Plane, "plane"),
    ];
}

/// What a snap can land on, the likeliest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Target {
    Point,
    /// Of an edge.
    Middle,
    /// Of a round edge or wall.
    Center,
    /// Of a face.
    FaceMiddle,
    /// Where an edge goes through a mirror or the work plane.
    Crossing,
    Origin,
    /// Where an edge is square to the way from where the tool began.
    Square,
    Edge,
    /// Halfway through an object.
    Volume,
    Face,
}

impl Target {
    pub const ALL: [(Target, &str); 10] = [
        (Target::Point, "point"),
        (Target::Middle, "middle"),
        (Target::Center, "center"),
        (Target::FaceMiddle, "face_middle"),
        (Target::Crossing, "crossing"),
        (Target::Origin, "origin"),
        (Target::Square, "square"),
        (Target::Edge, "edge"),
        (Target::Volume, "volume"),
        (Target::Face, "face"),
    ];
}

/// Some of the [`Target`]s.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Targets(u16);

impl Targets {
    pub const ALL: Targets = Targets(0x3ff);

    pub fn of(all: &[Target]) -> Targets {
        Targets(all.iter().fold(0, |set, t| set | 1 << *t as u16))
    }

    pub fn has(self, target: Target) -> bool {
        self.0 & 1 << target as u16 != 0
    }

    pub fn turn_around(&mut self, target: Target) {
        self.0 ^= 1 << target as u16;
    }
}

/// What of the thing that is held lands on the target.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Base {
    /// The nearest of its corners and its origin.
    #[default]
    Closest,
    /// Where the tool has hold of it: the pivot.
    Pivot,
    Active,
}

impl Base {
    pub const ALL: [(Base, &str); 3] = [
        (Base::Closest, "closest"),
        (Base::Pivot, "pivot"),
        (Base::Active, "active"),
    ];
}

/// How tools snap. Ctrl turns it around for as long as it is held.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snapping {
    pub on: bool,
    /// Whether moving, turning and sizing land on targets. Without, they go in round steps.
    pub moves: bool,
    pub turns: bool,
    pub sizes: bool,
    pub to: Targets,
    pub base: Base,
    /// What is moved turns to stand on the face it lands on.
    pub align: bool,
    /// What is moved stays in the work plane, or in the plane of the view, and lands beside its target.
    pub flat: bool,
    /// While there is a work plane, what is landed on counts where it lies straight above or below it in that plane.
    pub laid: bool,
    /// Round steps count from the zero point of the world, not from where it was.
    pub grid: bool,
    /// The steps of lengths in meters. 0 goes by how much is seen, as the grid does.
    pub length: f64,
    /// Those of angles, in degrees.
    pub angle: f64,
}

impl Default for Snapping {
    fn default() -> Snapping {
        use Target::{Center, Crossing, Edge, FaceMiddle, Middle, Point};
        Snapping {
            on: false,
            moves: true,
            turns: false,
            sizes: false,
            to: Targets::of(&[Point, Middle, Center, FaceMiddle, Crossing, Edge]),
            base: Base::Closest,
            align: false,
            flat: false,
            laid: false,
            grid: false,
            length: 0.0,
            angle: 5.0,
        }
    }
}

/// What tools go by until it is set another way. Kept with the window's look.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Handling {
    pub axes: Axes,
    pub pivot: Pivot,
    pub snapping: Snapping,
}

fn name_of<T: PartialEq>(all: &[(T, &'static str)], one: &T) -> &'static str {
    all.iter().find(|(t, _)| t == one).map_or("", |(_, name)| name)
}

fn word<'a>(all: &'a Map, name: &str) -> Option<&'a str> {
    all.get(name).and_then(Value::text)
}

fn named<T: Copy>(all: &[(T, &str)], name: Option<&str>) -> Option<T> {
    let name = name?;
    all.iter().find(|(_, n)| *n == name).map(|(t, _)| *t)
}

impl Handling {
    pub(crate) fn write(&self) -> impl Iterator<Item = (Name, Value)> {
        let s = &self.snapping;
        let to = Target::ALL.iter().filter(|(t, _)| s.to.has(*t));
        let to: Vec<Value> = to.map(|(_, name)| (*name).into()).collect();
        let snapping: [(&str, Value); 12] = [
            ("on", s.on.into()),
            ("moves", s.moves.into()),
            ("turns", s.turns.into()),
            ("sizes", s.sizes.into()),
            ("to", Value::List(to.into())),
            ("base", name_of(&Base::ALL, &s.base).into()),
            ("align", s.align.into()),
            ("flat", s.flat.into()),
            ("laid", s.laid.into()),
            ("grid", s.grid.into()),
            ("length", s.length.into()),
            ("angle", s.angle.into()),
        ];
        let snapping: Map = snapping.into_iter().map(|(name, value)| (name.into(), value)).collect();
        [
            ("axes", name_of(&Axes::ALL, &self.axes).into()),
            ("pivot", name_of(&Pivot::ALL, &self.pivot).into()),
            ("snapping", Value::Map(snapping)),
        ]
        .into_iter()
        .map(|(name, value)| (name.into(), value))
    }

    /// Takes what a file says, as far as it makes sense.
    pub(crate) fn read(&mut self, all: &Map) {
        self.axes = named(&Axes::ALL, word(all, "axes")).unwrap_or(match all.get("local") {
            Some(Value::Bool(true)) => Axes::Local, // as it was written before there were more
            _ => self.axes,
        });
        self.pivot = named(&Pivot::ALL, word(all, "pivot")).unwrap_or(self.pivot);
        let Some(all) = all.map("snapping") else { return };
        let s = &mut self.snapping;
        for (name, on) in [
            ("on", &mut s.on),
            ("moves", &mut s.moves),
            ("turns", &mut s.turns),
            ("sizes", &mut s.sizes),
            ("align", &mut s.align),
            ("flat", &mut s.flat),
            ("laid", &mut s.laid),
            ("grid", &mut s.grid),
        ] {
            if let Some(Value::Bool(is)) = all.get(name) {
                *on = *is;
            }
        }
        if let Some(to) = all.get("to").and_then(Value::list) {
            let known = to.iter().filter_map(|t| named(&Target::ALL, t.text()));
            s.to = Targets::of(&known.collect::<Vec<_>>());
        }
        s.base = named(&Base::ALL, word(all, "base")).unwrap_or(s.base);
        let number = |name| all.get(name).and_then(Value::number).filter(|x: &f64| x.is_finite());
        s.length = number("length").filter(|x| *x >= 0.0).unwrap_or(s.length);
        s.angle = number("angle").filter(|x| *x > 0.0).unwrap_or(s.angle);
    }
}

/// To whole steps.
pub fn round_to(x: f64, step: f64) -> f64 {
    // by what goes into one, which is whole, so that 0.3 is 0.3
    if step < 1.0 {
        let into = (1.0 / step).round();
        (x * into).round() / into
    } else {
        (x / step).round() * step
    }
}
