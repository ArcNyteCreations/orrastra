// SPDX-License-Identifier: GPL-3.0-or-later
//! What rules an object besides its parent: Blender's constraints, and Lag, Spring and Joint of ours. An object's constraints
//! are a list, and work from first to last on where the object is after its parent. Each moves, turns or sizes the whole object.

use std::f64::consts::PI;
use std::sync::LazyLock;

use crate::matrix::{
    Matrix, Order, Rotation, STILL, Turn, V3, across, after, degrees, dot, flipped, minus, nearest, plus, quaternion,
    rotation_in, sized, turned, unit, volume, way,
};
use crate::{CurvePath, Kind, Map, Name, Object, Range, Setting, Value};

/// A type of constraint, described like a type of node.
pub struct ConstraintKind {
    pub id: &'static str,
    pub name: &'static str,
    pub help: &'static str,
    /// Its own settings, then those that all have.
    pub settings: Vec<Setting>,
}

/// As many as one object can have.
pub const MOST_CONSTRAINTS: usize = 32;

pub fn constraint_kinds() -> &'static [ConstraintKind] {
    &KINDS
}

pub fn constraint_kind(id: &str) -> Option<&'static ConstraintKind> {
    KINDS.iter().find(|k| k.id == id)
}

impl ConstraintKind {
    pub fn setting(&self, id: &str) -> Option<&Setting> {
        self.settings.iter().find(|s| *s.id == *id)
    }

    /// Whether anything reads a setting while the others are as they are in `c`.
    pub fn reads(&self, id: &str, c: &Constraint) -> bool {
        match (self.id, id) {
            ("joint", "value_2") => matches!(c.word("moves"), "piston" | "ball"),
            ("joint", "value_3") => c.word("moves") == "ball",
            ("joint", "lower" | "upper") => c.on("limited"),
            ("joint", "lower_2") => c.on("limited") && c.word("moves") == "piston",
            ("joint", "upper_2") => c.on("limited") && matches!(c.word("moves"), "piston" | "ball"),
            ("follow_path", "start_frame" | "frames" | "ease" | "offset") => !c.on("fixed_position"),
            ("follow_path", "offset_factor") => c.on("fixed_position"),
            ("follow_path", "forward_axis" | "up_axis") => c.on("follow_curve"),
            ("limit_scale", "least") => c.on("use_min"),
            ("limit_scale", "most") => c.on("use_max"),
            ("limit_location" | "limit_rotation", id) if !id.starts_with("use_") => match id.split_once('_') {
                Some(("min" | "max", _)) => c.on(&format!("use_{id}")),
                _ => true,
            },
            (_, "target_space") => !c.word("target").is_empty(),
            _ => true,
        }
    }

    /// Why these settings don't go together, in words.
    pub fn refuses(&self, c: &Constraint) -> Option<String> {
        let above = |low: &str, high: &str| {
            let on = |id: &str| self.reads(id, c);
            let name = |id| self.setting(id).map_or("", |s| &s.name);
            (on(low) && on(high) && c.number(low) > c.number(high))
                .then(|| format!("{} can't be above {}", name(low), name(high)))
        };
        let same = |a: &str, b: &str| {
            let (one, other) = (c.word(a), c.word(b));
            let name = |id| self.setting(id).map_or("", |s| &s.name);
            (one.ends_with(other)).then(|| format!("{} and {} can't be the same axis", name(a), name(b)))
        };
        match self.id {
            "track_to" => same("track_axis", "up_axis"),
            "locked_track" => same("track_axis", "lock_axis"),
            "follow_path" if c.on("follow_curve") => same("forward_axis", "up_axis"),
            "limit_scale" => above("least", "most"),
            "limit_location" | "limit_rotation" => AXES
                .iter()
                .find_map(|a| above(&format!("min_{a}"), &format!("max_{a}"))),
            "joint" if unit(c.three("axis")).is_none() => Some("The axis of a joint needs a way to point".into()),
            "joint" => {
                above("lower", "upper").or_else(|| above("lower_2", "upper_2").filter(|_| c.word("moves") == "piston"))
            }
            _ => None,
        }
    }
}

const AXES: [&str; 3] = ["x", "y", "z"];
const SIDES: [&str; 6] = ["x", "y", "z", "-x", "-y", "-z"];
const BIG: f64 = 1e6;

static KINDS: LazyLock<Vec<ConstraintKind>> = LazyLock::new(|| {
    let setting = |id: &str, name: &str, unit: &str, kind, default: Value, help: &str| Setting {
        id: id.into(),
        name: name.into(),
        help: help.into(),
        unit: unit.into(),
        kind,
        default,
    };
    let range = |min: f64, max: f64, unit: &str| Range {
        min,
        max,
        usual: None,
        step: if unit == "°" || unit == "frames" { 1.0 } else { 0.01 },
        decimals: 3,
        whole: false,
    };
    let number = |id: &str, name: &str, unit: &str, usual: f64, least: f64, most: f64, help: &str| {
        setting(
            id,
            name,
            unit,
            Kind::Number(range(least, most, unit)),
            usual.into(),
            help,
        )
    };
    let three = |id: &str, name: &str, unit: &str, usual: V3, help: &str| {
        setting(
            id,
            name,
            unit,
            Kind::Numbers(range(-BIG, BIG, unit)),
            usual.into(),
            help,
        )
    };
    let switch = |id: &str, name: &str, on: bool, help: &str| setting(id, name, "", Kind::Switch, on.into(), help);
    let choice = |id: &str, name: &str, all: &[&str], usual: &str, help: &str| {
        let all = all.iter().map(|a| Name::from(*a)).collect();
        setting(id, name, "", Kind::Choice(all), usual.into(), help)
    };
    let target = || setting("target", "Target", "", Kind::Object, "".into(), "The object it goes by");
    let space = |id: &str, name: &str, help: &str| choice(id, name, &["world", "local"], "world", help);
    let own_space = || space("space", "Owner", "World, or local: beside its parent");
    let spaces = || {
        let of_target = "World, or local: the target beside its own parent";
        [own_space(), space("target_space", "Target Space", of_target)]
    };
    let per_axis = || {
        let uses = AXES.map(|a| switch(&format!("use_{a}"), &a.to_uppercase(), true, "Takes this axis"));
        let turns = AXES.map(|a| {
            let name = format!("Invert {}", a.to_uppercase());
            switch(&format!("invert_{a}"), &name, false, "Takes it the other way round")
        });
        uses.into_iter().chain(turns)
    };
    let limits = |unit: &str| {
        let mut all = vec![];
        for a in AXES {
            for (side, name) in [("min", "Minimum"), ("max", "Maximum")] {
                let (id, name) = (format!("{side}_{a}"), format!("{name} {}", a.to_uppercase()));
                all.push(switch(&format!("use_{id}"), &format!("Use {name}"), false, ""));
                all.push(number(&id, &name, unit, 0.0, -BIG, BIG, ""));
            }
        }
        all
    };
    let add = || switch("add_own", "Offset", false, "On top of its own instead of in its place");
    let toward = || {
        choice(
            "track_axis",
            "Track Axis",
            &SIDES,
            "-y",
            "The side that points at the target",
        )
    };
    let up = || choice("up_axis", "Up", &AXES, "z", "The side that stays up");
    let place = || switch("place", "Location", true, "Its location trails");
    let turn = || switch("turn", "Rotation", true, "Its rotation trails");

    let all: Vec<(&str, &str, &str, Vec<Setting>)> = vec![
        (
            "copy_location",
            "Copy Location",
            "Stands where the target stands",
            [target()]
                .into_iter()
                .chain(per_axis())
                .chain([add()])
                .chain(spaces())
                .collect(),
        ),
        (
            "copy_rotation",
            "Copy Rotation",
            "Turned as the target is",
            [target()]
                .into_iter()
                .chain(per_axis())
                .chain([add()])
                .chain(spaces())
                .collect(),
        ),
        (
            "copy_scale",
            "Copy Scale",
            "As large as the target",
            [
                target(),
                number(
                    "power",
                    "Power",
                    "",
                    1.0,
                    -100.0,
                    100.0,
                    "The scale of the target to this power",
                ),
                add(),
            ]
            .into_iter()
            .chain(spaces())
            .collect(),
        ),
        (
            "copy_transforms",
            "Copy Transforms",
            "Stands, turned and as large as the target",
            [target()].into_iter().chain(spaces()).collect(),
        ),
        (
            "child_of",
            "Child Of",
            "Goes along with the target as with a parent. Influence lets go of it",
            vec![
                target(),
                switch("use_location", "Location", true, "Goes along with its location"),
                switch("use_rotation", "Rotation", true, "Goes along with its rotation"),
                switch("use_scale", "Scale", true, "Goes along with its scale"),
            ],
        ),
        (
            "limit_distance",
            "Limit Distance",
            "Stays within a distance of the target, or beyond it",
            vec![
                target(),
                number("distance", "Distance", "m", 1.0, 0.0, BIG, ""),
                choice(
                    "clamp_region",
                    "Clamp Region",
                    &["inside", "outside", "on_surface"],
                    "inside",
                    "Where it may be, seen from the target",
                ),
            ],
        ),
        (
            "limit_location",
            "Limit Location",
            "Its location stays between two values",
            limits("m").into_iter().chain([own_space()]).collect(),
        ),
        (
            "limit_rotation",
            "Limit Rotation",
            "Its rotation stays between two values",
            limits("°").into_iter().chain([own_space()]).collect(),
        ),
        (
            "limit_scale",
            "Limit Scale",
            "Its scale stays between two values",
            vec![
                switch("use_min", "Use Minimum", false, ""),
                number("least", "Minimum", "", 1.0, 1e-6, BIG, ""),
                switch("use_max", "Use Maximum", false, ""),
                number("most", "Maximum", "", 1.0, 1e-6, BIG, ""),
                own_space(),
            ],
        ),
        (
            "floor",
            "Floor",
            "Can't go through a plane at the target",
            vec![
                target(),
                choice("side", "Side", &SIDES, "z", "The side of the plane it stays on"),
                number(
                    "gap",
                    "Offset",
                    "m",
                    0.0,
                    -BIG,
                    BIG,
                    "How far from the target the plane is",
                ),
            ],
        ),
        (
            "track_to",
            "Track To",
            "Points at the target and stays upright",
            vec![
                target(),
                toward(),
                up(),
                switch(
                    "target_z",
                    "Target Z",
                    false,
                    "Up is where the target's Z points, not the world's",
                ),
            ],
        ),
        (
            "damped_track",
            "Damped Track",
            "Points at the target by the shortest turn",
            vec![target(), toward()],
        ),
        (
            "locked_track",
            "Locked Track",
            "Points at the target as far as turning about one axis lets it",
            vec![
                target(),
                toward(),
                choice("lock_axis", "Locked Axis", &AXES, "z", "The axis it turns about"),
            ],
        ),
        (
            "pivot",
            "Pivot",
            "Its rotation swings it about a point",
            vec![
                target(),
                three(
                    "pivot_offset",
                    "Offset",
                    "m",
                    [0.0; 3],
                    "The point, from the target or, without one, from itself",
                ),
            ],
        ),
        (
            "follow_path",
            "Follow Path",
            "Goes along a curve",
            vec![
                target(),
                number(
                    "start_frame",
                    "Start Frame",
                    "frames",
                    0.0,
                    -BIG,
                    BIG,
                    "When it sets off",
                ),
                number(
                    "frames",
                    "Frames",
                    "frames",
                    100.0,
                    1e-3,
                    BIG,
                    "How long the whole way takes",
                ),
                choice(
                    "ease",
                    "Interpolation",
                    &["linear", "ease", "ease_in", "ease_out"],
                    "linear",
                    "",
                ),
                number("offset", "Offset", "frames", 0.0, -BIG, BIG, "So many frames later"),
                switch(
                    "fixed_position",
                    "Fixed Position",
                    false,
                    "Stands at one place of the curve, whatever the frame",
                ),
                number(
                    "offset_factor",
                    "Offset Factor",
                    "",
                    0.0,
                    -BIG,
                    BIG,
                    "How far along: 0 its start, 1 its end",
                ),
                switch("clamp", "Clamp", true, "Stops at the end instead of starting again"),
                switch("follow_curve", "Follow Curve", true, "Turns the way the curve goes"),
                choice("forward_axis", "Forward Axis", &SIDES, "-y", "The side that goes ahead"),
                up(),
                switch(
                    "curve_radius",
                    "Curve Radius",
                    false,
                    "As large as the curve is wide there",
                ),
                three(
                    "place_offset",
                    "Beside It",
                    "m",
                    [0.0; 3],
                    "Right, ahead and up from the curve",
                ),
            ],
        ),
        (
            "lag",
            "Lag",
            "Comes after, without swinging over",
            vec![
                number(
                    "frames",
                    "Frames",
                    "frames",
                    6.0,
                    0.0,
                    1e4,
                    "After so many it is nearly there",
                ),
                place(),
                turn(),
            ],
        ),
        (
            "spring",
            "Spring",
            "Comes after, and swings",
            vec![
                number("frames", "Frames", "frames", 12.0, 0.1, 1e4, "How long one swing takes"),
                number(
                    "damping",
                    "Damping",
                    "",
                    0.2,
                    0.01,
                    1.0,
                    "How soon it rests. At 1 it doesn't swing over",
                ),
                place(),
                turn(),
            ],
        ),
        (
            "joint",
            "Joint",
            "Moves on its parent like a hinge, a slider, a piston or a ball",
            vec![
                choice("moves", "Type", &["hinge", "slider", "piston", "ball"], "hinge", ""),
                number(
                    "value",
                    "Value",
                    "",
                    0.0,
                    -BIG,
                    BIG,
                    "Degrees, or meters along a slider or piston",
                ),
                number(
                    "value_2",
                    "Value 2",
                    "",
                    0.0,
                    -BIG,
                    BIG,
                    "Degrees a piston turns, or a ball leans",
                ),
                number(
                    "value_3",
                    "Value 3",
                    "",
                    0.0,
                    -BIG,
                    BIG,
                    "Degrees a ball leans to the other side",
                ),
                switch("limited", "Limits", false, ""),
                number("lower", "Minimum", "", 0.0, -BIG, BIG, ""),
                number("upper", "Maximum", "", 90.0, -BIG, BIG, ""),
                number("lower_2", "Minimum 2", "", -45.0, -BIG, BIG, ""),
                number("upper_2", "Maximum 2", "", 45.0, -BIG, BIG, ""),
                three(
                    "anchor",
                    "Anchor",
                    "m",
                    [0.0; 3],
                    "The point it moves about, beside its parent",
                ),
                three(
                    "axis",
                    "Axis",
                    "",
                    [0.0, 0.0, 1.0],
                    "Which way the joint points, beside its parent",
                ),
            ],
        ),
    ];
    let influence = || number("influence", "Influence", "", 1.0, 0.0, 1.0, "How much it counts");
    let one = |(id, name, help, mut settings): (_, _, _, Vec<Setting>)| {
        settings.push(influence());
        ConstraintKind {
            id,
            name,
            help,
            settings,
        }
    };
    all.into_iter().map(one).collect()
});

/// One constraint of an object, as the file has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Constraint(pub Map);

impl Constraint {
    pub fn id(&self) -> &str {
        self.0.text("id").map_or("", |i| i)
    }

    /// None for one that this Orrastra doesn't know. It does nothing, and stays in the file.
    pub fn kind(&self) -> Option<&'static ConstraintKind> {
        constraint_kind(self.0.text("type")?)
    }

    /// Switched off by hand.
    pub fn muted(&self) -> bool {
        self.0.get("mute") == Some(&Value::Bool(true))
    }

    /// What a setting is: what the file says, or the default.
    pub fn setting(&self, id: &str) -> Option<&Value> {
        self.0.get(id).or_else(|| Some(&self.kind()?.setting(id)?.default))
    }

    pub fn number(&self, id: &str) -> f64 {
        self.setting(id).and_then(Value::number).unwrap_or_default()
    }

    pub fn word(&self, id: &str) -> &str {
        self.setting(id).and_then(Value::text).unwrap_or_default()
    }

    pub fn on(&self, id: &str) -> bool {
        self.setting(id) == Some(&Value::Bool(true))
    }

    fn three(&self, id: &str) -> V3 {
        self.setting(id).and_then(Value::numbers).unwrap_or_default()
    }

    /// The object it goes by, if it goes by one. A joint or a point of one isn't worked out yet.
    pub fn target(&self) -> Option<&Name> {
        let target = self.0.text("target").filter(|t| !t.is_empty())?;
        self.kind()?.setting("target")?;
        self.0.text("part").is_none_or(|p| p.is_empty()).then_some(target)
    }

    /// A Lag or a Spring.
    pub(crate) fn can_trail(&self) -> bool {
        self.0.text("type").is_some_and(|t| matches!(&**t, "lag" | "spring"))
    }

    /// One that has time to.
    pub(crate) fn trails(&self) -> bool {
        self.can_trail() && self.number("frames") > 1e-6
    }

    pub(crate) fn curve(&self) -> bool {
        self.0.text("type").is_some_and(|t| **t == *"follow_path")
    }
}

impl Object {
    /// Its constraints in the order they work, those that are switched off too.
    pub fn constraints(&self) -> impl Iterator<Item = Constraint> {
        let all = self.all().get("constraints").and_then(Value::list).unwrap_or_default();
        all.iter().filter_map(|c| match c {
            Value::Map(c) => Some(Constraint(c.clone())),
            _ => None,
        })
    }
}

/// Where the thing it goes by stands.
pub(crate) struct There<'a> {
    pub frame: Matrix,
    /// Before its own place: its parent.
    pub held: Matrix,
    pub path: Option<&'a CurvePath>,
}

/// Where it goes to from where it is, how it is turned on, and how much larger it gets.
pub(crate) struct Change {
    pub to: V3,
    pub turn: Turn,
    pub size: f64,
}

impl Change {
    /// The whole change in the world, for something that stands at `from`.
    pub fn matrix(&self, from: V3, influence: f64) -> Matrix {
        let turn = if influence < 1.0 {
            share(&self.turn, influence)
        } else {
            self.turn
        };
        let turn = after(&turn, &sized([1.0 + (self.size - 1.0) * influence; 3]));
        let to: V3 = std::array::from_fn(|i| from[i] + (self.to[i] - from[i]) * influence);
        Matrix {
            at: minus(to, way(&turn, from)),
            turn,
        }
    }
}

/// What a Child Of takes from its target.
pub(crate) fn child_of(c: &Constraint, target: &Matrix) -> Matrix {
    let takes = ["location", "rotation", "scale"].map(|p| Value::from(c.on(&format!("use_{p}"))));
    let mut child = Object::default();
    child.set("parent_takes", Value::List(takes.into()));
    crate::places::taken(target, &child)
}

/// What a constraint does to an object that stands at `now`: to be put before it. `held` is what carried it so far, `parent` its
/// parent alone. None when there is nothing to do.
pub(crate) fn ruled(
    c: &Constraint,
    now: &Matrix,
    held: &Matrix,
    parent: &Matrix,
    there: Option<There>,
    frame: f64,
) -> Option<Matrix> {
    let kind = c.kind()?.id;
    let influence = c.number("influence").clamp(0.0, 1.0);
    if influence <= 0.0 {
        return None;
    }
    if kind == "child_of" {
        let there = there?;
        let kept = c.0.get("inverse").and_then(Matrix::read).unwrap_or(Matrix::NONE);
        let whole = child_of(c, &there.frame).of(&kept);
        if influence >= 1.0 {
            return Some(whole);
        }
        let ((_, turn, size), (_, own, was)) = (split(&whole.of(now)), split(now));
        let change = Change {
            to: whole.point(now.at),
            turn: after(&turn, &flipped(&own)),
            size: size / was,
        };
        return Some(change.matrix(now.at, influence));
    }
    let local = |id: &str| c.0.text(id).is_some_and(|s| **s == *"local");
    let there = match there {
        Some(there) => Some(target_seen(there, local("target_space"))?),
        None => None,
    };
    if !local("space") {
        return Some(change(kind, c, now, held, there.as_ref(), frame)?.matrix(now.at, influence));
    }
    // beside its parent instead of in the world
    let back = parent.back()?;
    let now = back.of(now);
    let inside = change(kind, c, &now, &back.of(held), there.as_ref(), frame)?;
    Some(parent.of(&inside.matrix(now.at, influence)).of(&back))
}

fn target_seen(there: There, local: bool) -> Option<There> {
    if !local {
        return Some(there);
    }
    let frame = there.held.back()?.of(&there.frame);
    Some(There { frame, ..there })
}

fn change(
    kind: &str,
    c: &Constraint,
    now: &Matrix,
    held: &Matrix,
    there: Option<&There>,
    frame: f64,
) -> Option<Change> {
    let still = |to| Change {
        to,
        turn: STILL,
        size: 1.0,
    };
    let turned_by = |turn| Change {
        to: now.at,
        turn,
        size: 1.0,
    };
    let axes = |what: &str| AXES.map(|a| c.on(&format!("{what}_{a}")));
    let p = now.at;
    match kind {
        "limit_location" => Some(still(limited(c, p))),
        "limit_rotation" => {
            let own = split(now).1;
            let to = turned(limited(c, degrees(&own, Order::XYZ, [0.0; 3])));
            Some(turned_by(after(&to, &flipped(&own))))
        }
        "limit_scale" => {
            let own = split(now).2;
            let least = if c.on("use_min") {
                own.max(c.number("least"))
            } else {
                own
            };
            let size = if c.on("use_max") {
                least.min(c.number("most"))
            } else {
                least
            };
            Some(Change {
                size: size / own,
                ..still(p)
            })
        }
        "joint" => {
            let (turn, along) = joint(c);
            let size = volume(&held.turn).abs().cbrt();
            let size = if size > 0.0 { size } else { 1.0 };
            let axes: Turn = held.turn.map(|r| r.map(|x| x / size));
            let turn = after(&after(&axes, &turn), &flipped(&axes));
            let pivot = held.point(c.three("anchor"));
            Some(Change {
                to: plus(plus(way(&turn, minus(p, pivot)), pivot), held.way(along)),
                turn,
                size: 1.0,
            })
        }
        "pivot" => {
            let from = there.map_or(p, |t| t.frame.at);
            let pivot = plus(from, c.three("pivot_offset"));
            Some(still(plus(pivot, way(&split(now).1, minus(p, pivot)))))
        }
        _ => {
            let there = there?;
            let q = there.frame.at;
            Some(match kind {
                "copy_location" => {
                    let (uses, turns, add) = (axes("use"), axes("invert"), c.on("add_own"));
                    still(std::array::from_fn(|i| match uses[i] {
                        true => (if turns[i] { -q[i] } else { q[i] }) + if add { p[i] } else { 0.0 },
                        false => p[i],
                    }))
                }
                "copy_rotation" => {
                    let (uses, turns, add) = (axes("use"), axes("invert"), c.on("add_own"));
                    let own = split(now).1;
                    let before = degrees(&own, Order::XYZ, [0.0; 3]);
                    let to = degrees(&split(&there.frame).1, Order::XYZ, before);
                    let to = std::array::from_fn(|i| match uses[i] {
                        true => (if turns[i] { -to[i] } else { to[i] }) + if add { before[i] } else { 0.0 },
                        false => before[i],
                    });
                    turned_by(after(&turned(to), &flipped(&own)))
                }
                "copy_scale" => {
                    let size = split(&there.frame).2.powf(c.number("power"));
                    let own = if c.on("add_own") { 1.0 } else { split(now).2 };
                    Change {
                        size: size / own,
                        ..still(p)
                    }
                }
                "copy_transforms" => {
                    let ((_, turn, size), (_, own, was)) = (split(&there.frame), split(now));
                    Change {
                        to: q,
                        turn: after(&turn, &flipped(&own)),
                        size: size / was,
                    }
                }
                "limit_distance" => {
                    let (most, away) = (c.number("distance"), minus(p, q));
                    let far = dot(away, away).sqrt();
                    let fits = match c.word("clamp_region") {
                        "inside" => far <= most,
                        "outside" => far >= most,
                        _ => false,
                    };
                    if fits || far < 1e-12 || most <= 0.0 {
                        return None;
                    }
                    still(plus(q, away.map(|x| x * most / far)))
                }
                "floor" => {
                    let (i, up) = axis(c.word("side"));
                    let level = q[i] + c.number("gap") * up;
                    let mut to = p;
                    to[i] = if up > 0.0 { p[i].max(level) } else { p[i].min(level) };
                    still(to)
                }
                "follow_path" => along_path(c, there.path?, frame),
                _ => turned_by(track(kind, c, now, &there.frame)?),
            })
        }
    }
}

fn limited(c: &Constraint, mut v: V3) -> V3 {
    for (v, a) in v.iter_mut().zip(AXES) {
        if c.on(&format!("use_min_{a}")) {
            *v = v.max(c.number(&format!("min_{a}")));
        }
        if c.on(&format!("use_max_{a}")) {
            *v = v.min(c.number(&format!("max_{a}")));
        }
    }
    v
}

/// Its place, its rotation and its scale as one number: what a rigid thing takes from a matrix.
pub(crate) fn split(m: &Matrix) -> (V3, Turn, f64) {
    let size = volume(&m.turn).abs().cbrt();
    if size < 1e-9 {
        return (m.at, STILL, 1.0);
    }
    let turn = match volume(&m.turn) > 0.0 {
        true => nearest(&m.turn.map(|r| r.map(|x| x / size))),
        false => rotation_in(&m.turn),
    };
    (m.at, turn, size)
}

/// Which axis a side is on, and which way it points.
fn axis(side: &str) -> (usize, f64) {
    let i = AXES.iter().position(|a| side.ends_with(a)).unwrap_or(2);
    (i, if side.starts_with('-') { -1.0 } else { 1.0 })
}

fn side(name: &str) -> V3 {
    let (i, s) = axis(name);
    std::array::from_fn(|k| if k == i { s } else { 0.0 })
}

/// Axes from two ways that are square to each other.
fn axes_of(a: V3, b: V3) -> Turn {
    flipped(&[a, b, across(b, a)])
}

/// The part of a way that is square to another.
fn beside(v: V3, by: V3) -> Option<V3> {
    let along = dot(v, by);
    let w: V3 = std::array::from_fn(|i| v[i] - by[i] * along);
    unit(w).filter(|_| dot(w, w).sqrt() > 1e-6 * dot(v, v).sqrt().max(1e-12))
}

fn about(axis: V3, radians: f64) -> Turn {
    let [x, y, z] = axis;
    Rotation::AxisAngle([radians.to_degrees(), x, y, z]).turn()
}

/// A part of a turn, by the shortest way.
pub fn share(turn: &Turn, w: f64) -> Turn {
    let [c, v @ ..] = quaternion(turn);
    let sin = dot(v, v).sqrt();
    let Some(axis) = unit(v) else { return STILL };
    let angle = 2.0 * sin.atan2(c);
    let angle = if angle > PI { angle - 2.0 * PI } else { angle };
    about(axis, angle * w)
}

/// How it is turned, by the axis that is to be aimed: its scale may be uneven, or it may be slanted.
fn turned_as(now: &Matrix, first: &str, second: &str) -> Turn {
    let (e, f) = (side(first), side(second));
    let found = unit(now.way(e)).and_then(|a| Some((a, beside(now.way(f), a)?)));
    match found {
        Some((a, b)) => after(&axes_of(a, b), &flipped(&axes_of(e, f))),
        None => split(now).1,
    }
}

/// The shortest turn from one way to another.
fn between(a: V3, b: V3) -> Turn {
    let (cos, v) = (dot(a, b), across(a, b));
    if cos < -1.0 + 1e-12 {
        let least = (0..3).min_by(|x, y| a[*x].abs().total_cmp(&a[*y].abs())).unwrap_or(0);
        let n = beside(STILL[least], a).unwrap_or([0.0, 0.0, 1.0]);
        return std::array::from_fn(|r| std::array::from_fn(|c| 2.0 * n[r] * n[c] - STILL[r][c]));
    }
    let k: Turn = [[0.0, -v[2], v[1]], [v[2], 0.0, -v[0]], [-v[1], v[0], 0.0]];
    let kk = after(&k, &k);
    std::array::from_fn(|r| std::array::from_fn(|c| STILL[r][c] + k[r][c] + kk[r][c] / (1.0 + cos)))
}

fn track(kind: &str, c: &Constraint, now: &Matrix, there: &Matrix) -> Option<Turn> {
    let v = unit(minus(there.at, now.at))?;
    let first = c.word("track_axis");
    let e = side(first);
    match kind {
        "damped_track" => {
            let next = AXES[(axis(first).0 + 1) % 3];
            Some(between(way(&turned_as(now, first, next), e), v))
        }
        "locked_track" => {
            let turn = turned_as(now, c.word("lock_axis"), AXES[axis(first).0]);
            let lock = way(&turn, side(c.word("lock_axis")));
            let a = way(&turn, e);
            let b = beside(v, lock)?; // straight along the locked axis no turn about it helps
            Some(about(lock, dot(across(a, b), lock).atan2(dot(a, b))))
        }
        "track_to" => {
            let (turn, f) = (turned_as(now, first, c.word("up_axis")), side(c.word("up_axis")));
            let up = c.on("target_z").then(|| unit(there.way([0.0, 0.0, 1.0]))).flatten();
            let up = up.unwrap_or([0.0, 0.0, 1.0]);
            // straight up or down: its own up, or whatever is left
            let up = beside(up, v)
                .or_else(|| beside(way(&turn, f), v))
                .or_else(|| beside(way(&turn, e), v))?;
            let to = after(&axes_of(v, up), &flipped(&axes_of(e, f)));
            Some(after(&to, &flipped(&turn)))
        }
        _ => None,
    }
}

/// How far along the whole curve something is at a frame: 0 at its start, 1 at its end.
fn along(c: &Constraint, frame: f64) -> f64 {
    let fixed = c.on("fixed_position");
    let u = match fixed {
        true => c.number("offset_factor"),
        false => (frame - c.number("start_frame") - c.number("offset")) / c.number("frames").max(1e-3),
    };
    let u = if c.on("clamp") { u.clamp(0.0, 1.0) } else { u };
    let (laps, x) = if (0.0..=1.0).contains(&u) {
        (0.0, u)
    } else {
        (u.floor(), u - u.floor())
    };
    laps + match c.word("ease") {
        "ease" if !fixed => x * x * (3.0 - 2.0 * x),
        "ease_in" if !fixed => x * x,
        "ease_out" if !fixed => x * (2.0 - x),
        _ => x,
    }
}

fn along_path(c: &Constraint, path: &CurvePath, frame: f64) -> Change {
    let u = along(c, frame);
    // past the end of an open curve it starts again
    let u = if path.closed || (0.0..=1.0).contains(&u) {
        u
    } else {
        u - u.floor()
    };
    let spot = path.at(u * path.length());
    let axes = spot.turn();
    let turn = match c.on("follow_curve") {
        true => {
            let own = axes_of(side(c.word("forward_axis")), side(c.word("up_axis")));
            after(&after(&axes, &axes_of(side("x"), side("z"))), &flipped(&own))
        }
        false => STILL,
    };
    let size = if c.on("curve_radius") {
        spot.radius.max(1e-6)
    } else {
        1.0
    };
    let [right, ahead, up] = c.three("place_offset");
    Change {
        to: plus(spot.at, way(&axes, [ahead, -right, up].map(|x| x * size))),
        turn,
        size,
    }
}

/// How a joint turns and moves what hangs on it, in the axes of what carries it.
fn joint(c: &Constraint) -> (Turn, V3) {
    let [mut a, mut b, mut d] = ["value", "value_2", "value_3"].map(|id| c.number(id));
    let axis = unit(c.three("axis")).unwrap_or([0.0, 0.0, 1.0]);
    let moves = c.word("moves");
    if c.on("limited") {
        a = a.min(c.number("upper")).max(c.number("lower"));
        if moves == "piston" {
            b = b.min(c.number("upper_2")).max(c.number("lower_2"));
        }
        let (lean, most) = (b.hypot(d), c.number("upper_2").max(0.0));
        if moves == "ball" && lean > most {
            (b, d) = (b * most / lean, d * most / lean);
        }
    }
    let along = axis.map(|x| x * a);
    match moves {
        "slider" => (STILL, along),
        "piston" => (about(axis, b.to_radians()), along),
        "ball" if b.hypot(d) > 1e-9 => {
            // round about its axis, then over to a side
            let least = (0..3)
                .min_by(|x, y| axis[*x].abs().total_cmp(&axis[*y].abs()))
                .unwrap_or(0);
            let u = unit(across(axis, STILL[least])).unwrap_or([1.0, 0.0, 0.0]);
            let (w, lean) = (across(axis, u), b.hypot(d));
            let over = std::array::from_fn(|i| (b * u[i] + d * w[i]) / lean);
            (
                after(&about(over, lean.to_radians()), &about(axis, a.to_radians())),
                [0.0; 3],
            )
        }
        _ => (about(axis, a.to_radians()), [0.0; 3]),
    }
}
