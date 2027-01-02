// SPDX-License-Identifier: GPL-3.0-or-later
//! An object: a shape in a place, with an origin of its own. Its settings are described like a node's, so the settings panel,
//! scripts and checks need nothing special for it.

use std::collections::HashMap;
use std::sync::LazyLock;

use crate::actions::setting_of;
use crate::matrix::{Order, Rotation, STILL, Turn, V3};
use crate::{Kind, Map, Name, Range, Setting, Value};

/// What the file says about an object. What is not known here stays as it was.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Object {
    all: Map,
}

/// Where an object stands and where its origin is, as it is written down: Blender's Transform, and the origin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    /// Where the origin stands: in the world, or beside the parent.
    pub location: V3,
    pub rotation: Rotation,
    pub scale: V3,
    /// Added on top of the three above.
    pub delta: Delta,
    /// The point of the shape that stands at the location, in the shape's own meters.
    pub origin: V3,
    /// Which way the object's own axes point in the shape: degrees about X, then Y, then Z.
    pub origin_rotation: V3,
    /// What a rotation and a scale can't hold.
    pub slant: Turn,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Delta {
    pub location: V3,
    pub rotation: V3,
    pub scale: V3,
}

impl Delta {
    pub const NONE: Delta = Delta {
        location: [0.0; 3],
        rotation: [0.0; 3],
        scale: [1.0; 3],
    };
}

impl Default for Transform {
    fn default() -> Transform {
        Transform {
            location: [0.0; 3],
            rotation: Rotation::Euler(Order::XYZ, [0.0; 3]),
            scale: [1.0; 3],
            delta: Delta::NONE,
            origin: [0.0; 3],
            origin_rotation: [0.0; 3],
            slant: STILL,
        }
    }
}

/// Settings that say where an object is. With keys or an expression on one of them, it can't simply be written anew.
pub const PLACE: [&str; 14] = [
    "location",
    "rotation_mode",
    "rotation",
    "rotation_quaternion",
    "rotation_axis_angle",
    "scale",
    "delta_location",
    "delta_rotation",
    "delta_scale",
    "origin",
    "origin_rotation",
    "slant",
    "parent",
    "parent_inverse",
];

impl Object {
    pub fn new(label: &str, node: Option<&str>) -> Object {
        let mut all = Map::default();
        all.set("label", label.into());
        if let Some(node) = node {
            all.set("node", node.into());
        }
        Object { all }
    }

    pub(crate) fn read(all: Map) -> Object {
        Object { all }
    }

    /// What the file says about it, all of it.
    pub fn all(&self) -> &Map {
        &self.all
    }

    /// What people call it. Never what anything else goes by.
    pub fn label(&self) -> Option<&Name> {
        self.all.text("label")
    }

    /// The node that makes its shape. None for an empty.
    pub fn node(&self) -> Option<&Name> {
        self.all.text("node")
    }

    /// Whether views leave its shape out, to save memory. All else that uses it still has it. Gives the box around the shape as it
    /// was then, in the shape's own meters, when that was known.
    pub fn unloaded(&self) -> Option<Option<[V3; 2]>> {
        match self.all.get("unloaded")? {
            Value::Bool(false) => None,
            Value::List(ends) => {
                let ends: Option<Vec<V3>> = ends.iter().map(Value::numbers).collect();
                Some(ends.and_then(|ends| ends.try_into().ok()))
            }
            _ => Some(None),
        }
    }

    pub fn unload(&mut self, around: Option<[V3; 2]>) {
        let ends = around.map(|ends| Value::List(ends.map(Value::from).to_vec().into()));
        self.all.set("unloaded", ends.unwrap_or(Value::Bool(true)));
    }

    pub fn load(&mut self) {
        self.all.take("unloaded");
    }

    /// The keys it uses.
    pub fn action(&self) -> Option<&Name> {
        self.all.text("action")
    }

    /// The material it names. Which one counts is told by [`crate::Scene::material_of`].
    pub fn material(&self) -> Option<&Name> {
        self.all.text("material")
    }

    /// The node that gives its paint: the topmost layer. It lies on whatever the object is made of.
    pub fn paint(&self) -> Option<&Name> {
        self.all.text("paint")
    }

    pub fn parent(&self) -> Option<&Name> {
        self.all.text("parent").filter(|p| !p.is_empty())
    }

    /// Whether other objects can have a say in where it is.
    pub(crate) fn goes_by_others(&self) -> bool {
        ["parent", "parent_later", "constraints"]
            .iter()
            .any(|k| self.all.get(k).is_some())
    }

    /// What it says about the face, edge, point or hole of its parent that it goes along with. `nodes::Followed` reads it.
    pub fn followed_part(&self) -> Option<&Map> {
        let part = self.all.get("parent_part")?.map()?;
        (**self.all.text("parent_type")? == *"PART").then_some(part)
    }

    /// The same for its origin, which goes along with a part of its own shape.
    pub fn origin_part(&self) -> Option<&Map> {
        self.all.get("origin_part")?.map()
    }

    pub(crate) fn follows_part(&self) -> bool {
        self.followed_part().is_some() || self.origin_part().is_some()
    }

    /// Where it stands follows from its own settings alone, at every frame: it goes by no other object, and has no keys and no
    /// expressions. What is new and moves an object belongs here too.
    pub fn stands_alone(&self) -> bool {
        !self.goes_by_others() && ["action", "expr"].iter().all(|k| self.all.get(k).is_none())
    }

    /// The collections it is in, in the order it came into them.
    pub fn collections(&self) -> impl Iterator<Item = &str> {
        let all = self.all.get("collections").and_then(Value::list).unwrap_or_default();
        all.iter().filter_map(Value::text)
    }

    /// The value of a setting: what the file says, or the default.
    pub fn setting(&self, name: &str) -> Option<&Value> {
        self.all.get(name).or_else(|| Some(&object_setting(name)?.default))
    }

    pub fn is(&self, switch: &str) -> bool {
        self.setting(switch) == Some(&Value::Bool(true))
    }

    /// Sets a value. The file only says what is not as usual.
    pub fn set(&mut self, name: &str, value: Value) {
        if value == Value::Null || object_setting(name).is_some_and(|s| s.default == value) {
            self.all.take(name);
        } else if self.all.get(name) != Some(&value) {
            self.all.set(name, value);
        }
    }

    pub fn take(&mut self, name: &str) -> Option<Value> {
        self.all.take(name)
    }

    fn three(&self, name: &str) -> V3 {
        self.setting(name).and_then(Value::numbers).unwrap_or_default()
    }

    /// How big it is along its own axes when its shape has these bounds, its parents left out.
    pub fn size_of(&self, (low, high): (V3, V3)) -> V3 {
        let own = self.transform();
        let turn = own.from_shape().turn;
        let half: V3 = std::array::from_fn(|i| (high[i] - low[i]) / 2.0);
        std::array::from_fn(|i| {
            let along: f64 = (0..3).map(|k| (turn[i][k] * half[k]).abs()).sum();
            crate::neat(2.0 * along * (own.scale[i] * own.delta.scale[i]).abs())
        })
    }

    pub fn transform(&self) -> Transform {
        let mode = self.setting("rotation_mode").and_then(Value::text).unwrap_or_default();
        let four = |name| self.setting(name).and_then(Value::numbers).unwrap_or_default();
        let rotation = match mode {
            "QUATERNION" => Rotation::Quaternion(four("rotation_quaternion")),
            "AXIS_ANGLE" => Rotation::AxisAngle(four("rotation_axis_angle")),
            _ => Rotation::Euler(order(mode), self.three("rotation")),
        };
        let slant = self.all.get("slant").and_then(Value::numbers::<9>);
        Transform {
            location: self.three("location"),
            rotation,
            scale: self.three("scale"),
            delta: Delta {
                location: self.three("delta_location"),
                rotation: self.three("delta_rotation"),
                scale: self.three("delta_scale"),
            },
            origin: self.three("origin"),
            origin_rotation: self.three("origin_rotation"),
            slant: slant.map_or(STILL, |s| {
                std::array::from_fn(|r| std::array::from_fn(|c| s[r * 3 + c]))
            }),
        }
    }

    pub fn set_transform(&mut self, to: &Transform) {
        self.set("location", to.location.into());
        let (mode, name, value) = match to.rotation {
            Rotation::Euler(order, degrees) => {
                let name = Order::ALL.iter().find(|o| o.1 == order).map_or("XYZ", |o| o.0);
                (name, "rotation", Value::from(degrees))
            }
            Rotation::Quaternion(q) => ("QUATERNION", "rotation_quaternion", q.into()),
            Rotation::AxisAngle(a) => ("AXIS_ANGLE", "rotation_axis_angle", a.into()),
        };
        self.set("rotation_mode", mode.into());
        self.set(name, value);
        for other in ["rotation", "rotation_quaternion", "rotation_axis_angle"] {
            if other != name {
                self.all.take(other); // one truth only
            }
        }
        self.set("scale", to.scale.into());
        self.set("delta_location", to.delta.location.into());
        self.set("delta_rotation", to.delta.rotation.into());
        self.set("delta_scale", to.delta.scale.into());
        self.set("origin", to.origin.into());
        self.set("origin_rotation", to.origin_rotation.into());
        let straight = (0..9).all(|i| (to.slant[i / 3][i % 3] - STILL[i / 3][i % 3]).abs() < 1e-9);
        let slant: [f64; 9] = std::array::from_fn(|i| to.slant[i / 3][i % 3]);
        self.set("slant", if straight { Value::Null } else { slant.into() });
    }

    /// What a tool makes of a place, but for what is locked. Every tool that moves something goes through here; typing a number
    /// and Apply don't.
    pub fn unlocked(&self, was: &Transform, mut to: Transform) -> Transform {
        let locks = |name: &str| -> [bool; 3] {
            if self.locked(name.trim_start_matches("lock_")) {
                return [true; 3];
            }
            let all = self.setting(name).and_then(Value::list).unwrap_or_default();
            std::array::from_fn(|i| all.get(i) == Some(&Value::Bool(true)))
        };
        let (location, rotation, scale) = (locks("lock_location"), locks("lock_rotation"), locks("lock_scale"));
        for i in 0..3 {
            if location[i] {
                to.location[i] = was.location[i];
            }
            if scale[i] {
                to.scale[i] = was.scale[i];
            }
        }
        if rotation == [true; 3] {
            to.rotation = was.rotation;
        } else if rotation.contains(&true) {
            let ((order, before), (_, mut after)) = (was.rotation.degrees(), to.rotation.degrees());
            for i in (0..3).filter(|i| rotation[*i]) {
                after[i] = before[i];
            }
            to.rotation = match to.rotation {
                Rotation::Euler(..) => Rotation::Euler(order, after),
                other => other.with(&Rotation::Euler(order, after).turn()),
            };
        }
        to
    }

    pub fn has_expression(&self, setting: &str) -> bool {
        has_expression(&self.all, setting)
    }

    pub fn locked(&self, setting: &str) -> bool {
        locked(&self.all, setting)
    }

    pub fn lock(&mut self, setting: &str, on: bool) {
        lock(&mut self.all, setting, on);
    }
}

/// Whether an expression says what a setting is, so that typing a value has no use. A setting that has keys gets one.
pub(crate) fn has_expression(all: &Map, setting: &str) -> bool {
    let mut all = all.map("expr").into_iter().flat_map(|e| e.iter());
    all.any(|(path, _)| setting_of(path) == setting)
}

/// The settings that are locked: nothing changes them until they are unlocked.
pub(crate) fn locked<'a>(all: &'a Map, setting: &str) -> bool {
    let all: &'a [Value] = all.get("locked").and_then(Value::list).unwrap_or_default();
    all.iter().any(|v| v.text() == Some(setting))
}

pub(crate) fn lock(all: &mut Map, setting: &str, on: bool) {
    let old = all.get("locked").and_then(Value::list).unwrap_or_default();
    let mut new: Vec<Value> = old.iter().filter(|v| v.text() != Some(setting)).cloned().collect();
    if on {
        new.push(setting.into());
    }
    match new.is_empty() {
        true => drop(all.take("locked")),
        false => all.set("locked", Value::List(new.into())),
    }
}

fn order(mode: &str) -> Order {
    Order::ALL.iter().find(|o| o.0 == mode).map_or(Order::XYZ, |o| o.1)
}

pub fn object_setting(id: &str) -> Option<&'static Setting> {
    // asked for every object of a scene when something is shown or hidden
    static BY_ID: LazyLock<HashMap<&str, &Setting>> = LazyLock::new(|| {
        let all = object_settings().flat_map(|(_, all)| all);
        all.map(|s| (&*s.id, s)).collect()
    });
    BY_ID.get(id).copied()
}

/// How big an object is along its own axes. No file holds it: a new size changes the scale.
pub static DIMENSIONS: LazyLock<Setting> = LazyLock::new(|| Setting {
    id: "dimensions".into(),
    name: "Dimensions".into(),
    help: "How big it is along its own axes. A new size changes the scale, not the shape's own sizes".into(),
    unit: "m".into(),
    kind: Kind::Numbers(Range {
        min: 0.0,
        max: 1e9,
        usual: None,
        step: 0.01,
        decimals: 4,
        whole: false,
    }),
    default: [0.0; 3].into(),
});

/// Every setting of an object, by the part of the panel it is in. Only those something reads.
pub fn object_settings() -> impl Iterator<Item = (&'static str, &'static [Setting])> {
    SETTINGS.iter().map(|(name, all)| (*name, &**all))
}

static SETTINGS: LazyLock<Vec<(&'static str, Vec<Setting>)>> = LazyLock::new(|| {
    let numbers = |id: &str, name: &str, unit: &str, default: Value, most: f64, usual: Option<[f64; 2]>, decimals| {
        let step = if unit == "°" { 1.0 } else { 0.01 };
        Setting {
            id: id.into(),
            name: name.into(),
            help: "".into(),
            unit: unit.into(),
            kind: Kind::Numbers(Range {
                min: -most,
                max: most,
                usual,
                step,
                decimals,
                whole: false,
            }),
            default,
        }
    };
    // 1e9 m: from there on 64 bits are coarser than a thousandth of a millimeter
    let meters = |id, name| numbers(id, name, "m", [0.0; 3].into(), 1e9, None, 4);
    let degrees = |id, name| numbers(id, name, "°", [0.0; 3].into(), 1e6, Some([-180.0, 180.0]), 3);
    let factor = |id, name| numbers(id, name, "", [1.0; 3].into(), 1e6, None, 4);
    let help = |help: &str, s: Setting| Setting { help: help.into(), ..s };
    let one = |id: &str, name: &str, about: &str, kind, default| Setting {
        id: id.into(),
        name: name.into(),
        help: about.into(),
        unit: "".into(),
        kind,
        default,
    };
    let switch = |id, name, about, on: bool| one(id, name, about, Kind::Switch, on.into());
    let three = |id, name, about, on: bool| {
        one(
            id,
            name,
            about,
            Kind::Switches,
            Value::List([on.into(), on.into(), on.into()].into()),
        )
    };
    let text = |id, name, about| one(id, name, about, Kind::Text, "".into());
    let modes = Order::ALL.iter().map(|o| o.0).chain(["QUATERNION", "AXIS_ANGLE"]);
    vec![
        (
            "Transform",
            vec![
                help("Where the origin is", meters("location", "Location")),
                help("Turned about the origin", degrees("rotation", "Rotation")),
                help(
                    "Turned about the origin: W, X, Y, Z",
                    numbers(
                        "rotation_quaternion",
                        "Rotation",
                        "",
                        [1.0, 0.0, 0.0, 0.0].into(),
                        1e6,
                        Some([-1.0, 1.0]),
                        4,
                    ),
                ),
                help(
                    "Turned about the origin: how many degrees, and about which axis",
                    numbers(
                        "rotation_axis_angle",
                        "Rotation",
                        "",
                        [0.0, 0.0, 1.0, 0.0].into(),
                        1e6,
                        None,
                        4,
                    ),
                ),
                one(
                    "rotation_mode",
                    "Mode",
                    "How the rotation is written. XYZ: about X first, then Y, then Z",
                    Kind::Choice(modes.map(Name::from).collect()),
                    "XYZ".into(),
                ),
                help("Sized about the origin. -1 mirrors, 0 hides", factor("scale", "Scale")),
            ],
        ),
        (
            "Origin",
            vec![
                help(
                    "The point of the shape the object turns and scales about",
                    meters("origin", "Origin"),
                ),
                help(
                    "Which way the object's own axes point in the shape",
                    degrees("origin_rotation", "Axes"),
                ),
            ],
        ),
        (
            "Locks",
            vec![
                three(
                    "lock_location",
                    "Lock Location",
                    "Tools don't move it along these. Typing a number still does",
                    false,
                ),
                three(
                    "lock_rotation",
                    "Lock Rotation",
                    "Tools don't turn it about these. Typing a number still does",
                    false,
                ),
                three(
                    "lock_scale",
                    "Lock Scale",
                    "Tools don't scale it along these. Typing a number still does",
                    false,
                ),
            ],
        ),
        (
            "Delta",
            vec![
                help("Added to the location", meters("delta_location", "Location")),
                help("Turned on by this", degrees("delta_rotation", "Rotation")),
                help("Scaled on by this", factor("delta_scale", "Scale")),
            ],
        ),
        (
            "Relations",
            vec![
                one(
                    "parent",
                    "Parent",
                    "The object this one goes along with",
                    Kind::Object,
                    "".into(),
                ),
                three(
                    "parent_takes",
                    "Follows",
                    "What it takes from its parent: location, rotation, scale",
                    true,
                ),
            ],
        ),
        (
            "Weight",
            vec![
                one(
                    "weigh",
                    "Weigh As",
                    "Solid: full of its material. Hollow: a skin of it, as thick as the wall says. Typed: the number you give",
                    Kind::Choice(["SOLID", "HOLLOW", "TYPED"].map(Name::from).into()),
                    "SOLID".into(),
                ),
                Setting {
                    unit: "m".into(),
                    ..one(
                        "wall",
                        "Wall",
                        "How thick the skin of a hollow thing is",
                        Kind::Number(Range {
                            min: 0.0,
                            max: 1e6,
                            usual: Some([0.0, 0.1]),
                            step: 0.001,
                            decimals: 4,
                            whole: false,
                        }),
                        0.002.into(),
                    )
                },
                Setting {
                    unit: "kg".into(),
                    ..one(
                        "weight",
                        "Weight",
                        "What it weighs, whatever its size and material",
                        Kind::Number(Range {
                            min: 0.0,
                            max: 1e12,
                            usual: Some([0.0, 100.0]),
                            step: 0.1,
                            decimals: 3,
                            whole: false,
                        }),
                        1.0.into(),
                    )
                },
            ],
        ),
        (
            "Visibility",
            vec![
                switch("view", "In View", "Seen in the 3D view. H and Alt+H change it", true),
                switch(
                    "viewport",
                    "In Viewports",
                    "Whether it can be seen in the 3D view at all. Alt+H leaves it alone",
                    true,
                ),
                switch("render", "In Renders", "Seen in final renders", true),
                switch(
                    "motion_blur",
                    "Motion Blur",
                    "Off: renders with Motion Blur show it sharp, as it is at the frame",
                    true,
                ),
                switch(
                    "caustics",
                    "Cast Caustics",
                    "Glass and mirrors gather the light of lamps with Caustics on into bright patterns without grain. Renders take longer",
                    false,
                ),
                switch("selectable", "Selectable", "Can be picked in the 3D view", true),
                one(
                    "shown_as",
                    "Show As",
                    "SOLID: as it is. BOUNDS: only the box around it, in the 3D view, for what is there to cut with. Renders go by In \
                     Renders",
                    Kind::Choice(["SOLID", "BOUNDS"].map(Name::from).into()),
                    "SOLID".into(),
                ),
                switch(
                    "snaps",
                    "Snap To",
                    "Other things can land on it. Off: tools and the 3D cursor go past it",
                    true,
                ),
                switch("keep", "Keep", "Stays when unused things are cleaned up", false),
                text("note", "Note", "For whoever opens the scene"),
            ],
        ),
        (
            "Empty",
            vec![
                one(
                    "display_type",
                    "Display",
                    "What stands for it in the view",
                    Kind::Choice(
                        ["PLAIN_AXES", "ARROWS", "CUBE", "SPHERE", "CIRCLE"]
                            .map(Name::from)
                            .into(),
                    ),
                    "PLAIN_AXES".into(),
                ),
                Setting {
                    unit: "m".into(),
                    ..one(
                        "display_size",
                        "Size",
                        "How big it is drawn, whatever its scale",
                        Kind::Number(Range {
                            min: 0.0001,
                            max: 1e6,
                            usual: None,
                            step: 0.01,
                            decimals: 3,
                            whole: false,
                        }),
                        0.5.into(),
                    )
                },
            ],
        ),
    ]
});
