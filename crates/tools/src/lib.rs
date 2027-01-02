// SPDX-License-Identifier: GPL-3.0-or-later
//! The frame around every tool. A tool is data: a command, and which of its numbers the hand moves in what way. All the rest is
//! here and the same for all: typed numbers, locks, round and fine steps, the arrows, cancel, one undo step, what is remembered
//! for the next time, the strip and the ring. Knows no window and no card: a test or a script has the same hand.

mod bevel;
mod drag;
mod gizmo;
mod held;
mod keys;
mod outline;
mod pick;
pub mod plane;
mod ring;
mod snap;
mod strip;
mod vectors;

use std::sync::{Arc, LazyLock};

use orrastra_core::{Command, command};
use orrastra_scene::Value;

pub use drag::{Around, Drag, End, Guide, Hold, Input, Lock, Speaks, Told};
pub use gizmo::{Grip, Shown, TRANSFORM, grip_at, grips};
pub use held::{Held, Let};
pub use keys::as_in_boxcutter;
pub use pick::PART_KEYS;
pub use ring::Ring;
pub use snap::{Found, Landing, Plane, Search, eye_in};
pub use strip::{Control, Of, Strip, Turned, counts};
pub use vectors::{column, dot, long};

/// A command that is used with the hand.
#[derive(Clone)]
pub struct Tool {
    /// That of its command, but where several tools give the same one.
    pub id: &'static str,
    /// Its name, help, icon and settings, and why it can't be used now, are the command's.
    pub command: &'static Command,
    /// What the hand moves, in this order: a click goes on to the next.
    pub numbers: Vec<Number>,
    /// Settings that are always the same with this tool.
    pub always: Vec<(&'static str, &'static str)>,
    /// What these settings are the first time, where that isn't what the command begins with.
    pub first: Vec<(&'static str, Value)>,
    /// Keys that change a setting while the tool runs, which one, and the choices they go through. A switch has none, nor has a
    /// number that has a second key here.
    pub keys: Vec<(&'static str, &'static str, &'static [&'static str])>,
    /// Settings that are remembered for the next time. Never the size of an outline, a mirror or a pattern: these would come as a
    /// surprise. A number with a key of its own waits for that key.
    pub keeps: Vec<&'static str>,
    /// What it makes is made at once and stays when the tool is given up, where it was made.
    pub leaves: bool,
}

impl Tool {
    /// What its settings are remembered under: those of its command, but a thin line is nothing like the other cuts.
    pub fn kept_as(&self) -> &'static str {
        match self.always.contains(&("shape", "line")) || self.command.id == "put_hardware" {
            true => self.id,
            false => self.command.id,
        }
    }
}

/// A setting that the hand moves.
#[derive(Clone, Copy, Debug)]
pub struct Number {
    pub input: &'static str,
    pub follows: Follows,
    /// What it is before the hand did anything, when the tool wasn't told.
    pub from: f64,
    /// It is not in the row: this key gives it to the hand, and gives the hand back.
    pub key: Option<&'static str>,
}

/// How a number goes with the hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Follows {
    /// Out of the held face, in meters.
    Out,
    /// The other way, into the face.
    In,
    /// Along one of the held axes, in meters.
    Along(usize),
    /// Both ways in the plane of the face, in meters along the first two held axes. Its setting has two numbers.
    Across,
    /// An outline in that plane, as points. Drawn in one go with the button held down, or click by click.
    Drawn { free: bool },
    /// A line in that plane. The outline is all that lies on one side of it.
    Side,
    /// Degrees about one of the held axes: of a face, the third is the way out.
    Around(usize),
    /// Meters away from the held place, as they look there.
    Away,
    /// Meters from where the hand began, whichever way it goes, as they look at the held place.
    Apart,
    /// Three numbers, with the hand wherever it goes or along locked axes.
    Place,
    /// Degrees about three axes, of which one counts: the locked one, or that which points most toward the person.
    Turn,
    /// How many times the size along the three held axes.
    Times,
    /// The mouse wheel, by the step of the setting. The pointer doesn't move it.
    Wheel,
    /// Meters around the held places, by the mouse wheel too: each notch makes it a tenth larger or smaller.
    Reach,
    /// How many times as large, by the mouse wheel: each notch makes it a tenth larger or smaller.
    Larger,
}

impl Follows {
    /// Whether it is the outline itself.
    pub fn draws(self) -> bool {
        matches!(self, Follows::Drawn { .. } | Follows::Side)
    }

    /// Whether the mouse wheel moves it, not the pointer.
    fn by_wheel(self) -> bool {
        matches!(self, Follows::Wheel | Follows::Reach | Follows::Larger)
    }

    /// How many numbers the setting has.
    fn many(self) -> usize {
        match self {
            Follows::Place | Follows::Turn | Follows::Times => 3,
            Follows::Across => 2,
            Follows::Drawn { .. } | Follows::Side => 0,
            _ => 1,
        }
    }
}

const ROUND: &[&str] = &["round", "flat"];
/// Across one plane of the part, then across more at once.
const MIRRORS: &[&str] = &["x", "y", "z", "xy", "xz", "yz", "xyz", "none"];
/// Of a line with two ends, also where the other keys are BoxCutter's.
const LINE_KEYS: &[(&str, &str, &[&str])] = &[
    ("E", "ends", ROUND),
    ("L", "profile", &["square", "v", "round"]),
    ("H", "follow", &[]),
    ("N", "around", &[]),
];
const FALLOFFS: &[&str] = &["smooth", "sphere", "sharp", "linear", "constant"];

/// Every tool there is, in the order they are shown.
static TOOLS: LazyLock<Vec<Arc<Tool>>> = LazyLock::new(|| {
    let of_objects = |id: &'static str, follows: Follows, from: f64| Tool {
        id,
        command: command(id).expect("it is in the list"),
        numbers: vec![Number {
            input: "by",
            follows,
            from,
            key: None,
        }],
        always: vec![],
        first: vec![],
        keys: vec![],
        keeps: vec![],
        leaves: false,
    };
    // what stands near can go along
    let with_near = |id: &'static str, follows: Follows, from: f64| {
        let mut tool = of_objects(id, follows, from);
        tool.numbers.push(Number {
            input: "reach",
            follows: Follows::Reach,
            from: 1.0,
            key: None,
        });
        tool.keys = vec![("O", "pull_along", &[]), ("Shift+O", "falloff", FALLOFFS)];
        // not whether it does: far more could move than one sees
        tool.keeps = vec!["reach", "falloff"];
        tool
    };
    let copies = |id: &'static str| {
        let mut tool = of_objects(id, Follows::Place, 0.0);
        tool.numbers.push(Number {
            input: "count",
            follows: Follows::Wheel,
            from: 1.0,
            key: None,
        });
        tool.leaves = true;
        tool
    };
    let cut = |id, shape, first: Vec<Number>| {
        let number = |input, follows, from, key| Number {
            input,
            follows,
            from,
            key,
        };
        let mut numbers = first;
        let is_line = shape == "line";
        if id == "cut_slot" {
            numbers.push(number("band", Follows::Apart, 0.0, Some("I")));
        }
        // what lies on one side of a line goes all the way
        if id != "cut_side" {
            numbers.extend([
                number(
                    "depth",
                    Follows::In,
                    0.02,
                    (is_line || id == "cut_again").then_some("D"),
                ),
                number("floor", Follows::Away, 0.0, Some("F")),
                number("turn", Follows::Around(2), 0.0, Some("R")),
                number("band", Follows::Away, 0.0, Some("I")),
                number("lift", Follows::Out, 0.0, Some("O")),
                number("taper", Follows::Around(2), 0.0, Some("P")),
                number("wedge", Follows::In, 0.0, Some("W")),
            ]);
        }
        if id == "cut_slot" {
            numbers.retain(|n| n.input != "band" || n.follows == Follows::Apart);
        }
        numbers.extend([
            number("bevel", Follows::Away, 0.0, Some("B")),
            number("gap", Follows::Away, 0.0, Some("G")),
        ]);
        let mut keeps = vec!["bevel", "bevel_style", "gap"];
        if id != "cut_side" {
            keeps.extend(["depth", "until", "floor", "floor_style", "band", "band_side"]);
            keeps.extend(["taper", "wedge", "wedge_side", "wrap"]);
        }
        if id == "cut_again" {
            // it is as it was, all of it
            keeps.extend(["mode", "shape", "size", "points", "lift", "past"]);
            keeps.extend(["ends", "profile", "follow", "around"]);
        }
        if !["cut_side", "cut_circle"].contains(&id) {
            numbers.push(number("corner", Follows::Away, 0.0, Some("Q")));
            keeps.extend(["corner", "corner_style"]);
        }
        let mut first = vec![];
        if is_line {
            keeps.extend(["ends", "profile", "follow"]);
            keeps.retain(|name| *name != "band_side");
        }
        if id == "cut_path" {
            first = vec![("band", 0.004.into()), ("depth", 0.002.into()), ("follow", true.into())];
        }
        if id == "cut_slot" {
            first = vec![("band", 0.01.into()), ("depth", 0.01.into())];
        }
        if shape == "ngon" || id == "cut_again" {
            numbers.push(number("sides", Follows::Wheel, 6.0, None));
            keeps.push("sides");
        }
        let mut keys: Vec<(&str, &str, &[&str])> = vec![
            (
                "C",
                "mode",
                &["cut", "add", "intersect", "slice", "extract", "make", "mark"],
            ),
            ("S", "mode", &["slice", "cut"]),
            ("K", "mode", &["face", "cut"]),
            ("T", "until", &["depth", "through", "both", "wall"]),
            ("Shift+B", "bevel_style", ROUND),
            ("Shift+F", "floor_style", ROUND),
            ("Shift+Q", "corner_style", ROUND),
            ("Shift+I", "band_side", &["inside", "middle", "outside"]),
            ("Shift+W", "wedge_side", &["+x", "+y", "-x", "-y"]),
            ("M", "mirror", MIRRORS),
        ];
        keys.extend(LINE_KEYS.iter().filter(|_| is_line));
        Tool {
            id,
            command: command("draw_cut").expect("it is in the list"),
            numbers,
            always: match id {
                "cut_side" => vec![("shape", shape), ("until", "through")],
                "cut_again" => vec![],
                _ => vec![("shape", shape)],
            },
            first,
            keys,
            keeps,
            leaves: false,
        }
    };
    // one click each: nothing of them follows the hand, unless its key is pressed
    let hardware = |id: &'static str, what, keys: &[(&'static str, &'static str, &'static [&'static str])]| Tool {
        id,
        command: command("put_hardware").expect("it is in the list"),
        numbers: [("depth", "D"), ("length", "L"), ("diameter", "A"), ("turn", "R")]
            .map(|(input, key)| Number {
                input,
                follows: match input {
                    "turn" => Follows::Around(2),
                    "diameter" => Follows::Away,
                    _ => Follows::In,
                },
                from: match input {
                    "depth" => 0.02,
                    "diameter" => 0.006,
                    _ => 0.0,
                },
                key: Some(key),
            })
            .into_iter()
            .filter(|n| what != "hole" || !["length", "turn"].contains(&n.input))
            .collect(),
        always: vec![("what", what)],
        first: vec![],
        keys: [
            ("Wheel", "size", ROUND),
            ("T", "until", &["through", "depth", "wall"][..]),
            ("F", "fit", &["close", "normal", "loose", "tapped"]),
        ]
        .into_iter()
        .chain(keys.iter().copied())
        .filter(|(key, ..)| what != "rivet" || *key != "F")
        .collect(),
        keeps: vec![
            "size",
            "diameter",
            "head",
            "sunk",
            "mouth",
            "fit",
            "until",
            "depth",
            "tip",
            "length",
            "nut",
            "thread",
            "by_chance",
        ],
        leaves: false,
    };
    type Keys = Vec<(&'static str, &'static str, &'static [&'static str])>;
    type Numbers = [(&'static str, Follows, f64, Option<&'static str>)];
    // drawn as a box
    let plate = |id: &'static str, what, numbers: &Numbers, keys: Keys| {
        let number = |&(input, follows, from, key): &(&'static str, Follows, f64, Option<&'static str>)| Number {
            input,
            follows,
            from,
            key,
        };
        let others: Vec<&str> = numbers.iter().map(|n| n.0).chain(keys.iter().map(|k| k.1)).collect();
        Tool {
            numbers: [number(&("span", Follows::Across, 0.0, None))]
                .into_iter()
                .chain(numbers.iter().map(number))
                .collect(),
            keys,
            keeps: others,
            ..hardware(id, what, &[])
        }
    };
    let drawn = |input, follows| {
        let (from, key) = (0.0, None);
        vec![Number {
            input,
            follows,
            from,
            key,
        }]
    };
    let pull = |id, input, follows| Tool {
        id,
        command: command("pull").expect("it is in the list"),
        numbers: drawn(input, follows),
        keys: vec![(ALONE, "alone", &[]), ("F", "turn_fold", &[])],
        ..of_objects("move", follows, 0.0)
    };
    let of_faces = |id, numbers: &[(&'static str, Follows, f64, Option<&'static str>)], keys, keeps| Tool {
        id,
        command: command(id).expect("it is in the list"),
        numbers: numbers
            .iter()
            .map(|&(input, follows, from, key)| Number {
                input,
                follows,
                from,
                key,
            })
            .collect(),
        keys,
        keeps,
        ..of_objects("move", Follows::Place, 0.0)
    };
    const SWITCH: &[&str] = &[];
    let pattern = Tool {
        // the wheel has its count
        numbers: vec![
            Number {
                input: "by",
                follows: Follows::Place,
                from: 0.0,
                key: None,
            },
            Number {
                input: "count",
                follows: Follows::Wheel,
                from: 3.0,
                key: None,
            },
        ],
        keys: vec![
            ("V", "layout", &["row", "ring"]),
            ("T", "fit", &["spacing", "length", "fill"]),
            ("C", "centered", SWITCH),
            ("R", "turns", SWITCH),
        ],
        ..of_objects("pattern", Follows::Place, 0.0)
    };
    let mirror = Tool {
        id: "move_mirror",
        command: command("move_mirror").expect("it is in the list"),
        numbers: drawn("by", Follows::Along(2)),
        ..of_objects("move", Follows::Along(2), 0.0)
    };
    let all = [
        pattern,
        mirror,
        of_faces(
            "extrude",
            &[
                ("distance", Follows::Out, 0.0, None),
                ("inset", Follows::Apart, 0.0, Some("I")),
            ],
            vec![("T", "together", SWITCH)],
            vec!["together"],
        ),
        of_faces(
            "inset_faces",
            &[
                ("width", Follows::Apart, 0.0, None),
                ("depth", Follows::Out, 0.0, Some("D")),
            ],
            vec![("O", "outset", SWITCH), ("T", "together", SWITCH)],
            vec!["depth", "together"],
        ),
        of_faces(
            "bridge_faces",
            &[
                ("height", Follows::Out, 0.0, None),
                ("roundness", Follows::Wheel, 1.0, None),
            ],
            vec![],
            vec!["roundness"],
        ),
        of_faces("offset_faces", &[("distance", Follows::Out, 0.0, None)], vec![], vec![]),
        of_faces(
            "tilt_faces",
            &[
                ("tilt_x", Follows::Around(0), 0.0, None),
                ("tilt_y", Follows::Around(1), 0.0, Some("Y")),
            ],
            vec![("H", "hinge", &["middle", "low", "high"])],
            vec![],
        ),
        of_faces(
            "loop_cut",
            &[
                ("slide", Follows::Along(0), 0.0, None),
                ("cuts", Follows::Wheel, 1.0, None),
            ],
            vec![("E", "even", SWITCH), ("F", "flip", SWITCH)],
            vec![],
        ),
        Tool {
            numbers: [
                ("size", Follows::Times, 1.0, None),
                ("moved", Follows::Across, 0.0, Some("G")),
                ("turn", Follows::Around(2), 0.0, Some("R")),
                ("slide", Follows::Along(2), 0.0, Some("D")),
                ("reach", Follows::Reach, 0.0, None),
            ]
            .map(|(input, follows, from, key)| Number {
                input,
                follows,
                from,
                key,
            })
            .into(),
            ..of_objects("add_section", Follows::Times, 1.0)
        },
        pull("pull_face", "distance", Follows::Out),
        pull("pull_part", "by", Follows::Place),
        cut("cut_box", "box", drawn("size", Follows::Across)),
        cut("cut_circle", "circle", drawn("size", Follows::Across)),
        cut("cut_sides", "ngon", drawn("size", Follows::Across)),
        cut("cut_line", "drawn", drawn("points", Follows::Drawn { free: false })),
        cut("cut_lasso", "drawn", drawn("points", Follows::Drawn { free: true })),
        cut("cut_side", "drawn", drawn("points", Follows::Side)),
        cut("cut_path", "line", drawn("points", Follows::Drawn { free: false })),
        cut("cut_slot", "line", drawn("points", Follows::Drawn { free: false })),
        cut("cut_again", "", vec![]),
        hardware(
            "cut_hole",
            "hole",
            &[
                ("B", "mouth", &["plain", "counterbore", "countersink"]),
                ("E", "thread", &["smooth", "real"]),
            ],
        ),
        hardware(
            "cut_screw",
            "screw",
            &[
                ("H", "head", &["socket", "hex", "countersunk", "round"]),
                ("S", "sunk", SWITCH),
                ("N", "nut", SWITCH),
                ("E", "thread", &["smooth", "real"]),
                ("C", "by_chance", SWITCH),
            ],
        ),
        hardware("cut_rivet", "rivet", &[("H", "head", &["round", "countersunk"])]),
        plate(
            "cut_vent",
            "vent",
            &[
                ("slots", Follows::Wheel, 5.0, None),
                ("slant", Follows::Around(2), 0.0, Some("S")),
                ("slot", Follows::Away, 0.0, Some("W")),
                ("high", Follows::In, 0.0, Some("V")),
                ("depth", Follows::In, 0.02, Some("D")),
                ("corner", Follows::Away, 0.002, Some("Q")),
            ],
            vec![("T", "until", &["through", "depth", "wall"])],
        ),
        plate(
            "cut_panel",
            "panel",
            &[
                ("high", Follows::Out, 0.0, Some("V")),
                ("corner", Follows::Away, 0.002, Some("Q")),
            ],
            vec![
                ("Wheel", "size", ROUND),
                ("H", "head", &["socket", "hex", "countersunk", "round"]),
                ("B", "held", &["screws", "holes", "nothing"]),
                ("S", "sunk", SWITCH),
            ],
        ),
        plate(
            "cut_handle",
            "handle",
            &[
                ("high", Follows::Out, 0.0, Some("V")),
                ("bar", Follows::Away, 0.0, Some("B")),
            ],
            vec![],
        ),
        Tool {
            numbers: [
                ("scale", Follows::Larger, 1.0, None),
                ("turn", Follows::Around(2), 0.0, Some("R")),
                ("lift", Follows::Out, 0.0, Some("O")),
                ("bevel", Follows::Away, 0.0, Some("B")),
            ]
            .map(|(input, follows, from, key)| Number {
                input,
                follows,
                from,
                key,
            })
            .into(),
            command: command("put_kit_piece").expect("it is in the list"),
            always: vec![],
            keys: vec![
                ("C", "mode", &["as kept", "join", "cut"]),
                ("F", "mirror", SWITCH),
                ("H", "wrap", SWITCH),
                ("Shift+B", "bevel_style", ROUND),
            ],
            keeps: vec!["scale", "mode", "wrap", "bevel", "bevel_style"],
            ..hardware("cut_kit", "", &[])
        },
        with_near("move", Follows::Place, 0.0),
        with_near("rotate", Follows::Turn, 0.0),
        with_near("scale", Follows::Times, 1.0),
        of_objects("move_on_face", Follows::Place, 0.0),
        of_objects("move_origin", Follows::Place, 0.0),
        of_objects("rotate_origin", Follows::Turn, 0.0),
        of_objects("sculpt_move", Follows::Place, 0.0),
        of_objects("sculpt_rotate", Follows::Turn, 0.0),
        of_objects("sculpt_scale", Follows::Times, 1.0),
        copies("duplicate"),
        copies("duplicate_linked"),
        bevel::tool(),
    ];
    all.map(Arc::new).into()
});

/// While a corner or an edge is pulled: it goes alone. Tapped it stays so, held it does until it is let go of.
pub const ALONE: &str = "G";

/// The tool of this id: for most, the command it gives. None when a hand can't use it.
pub fn tool(id: &str) -> Option<Arc<Tool>> {
    TOOLS.iter().find(|t| t.id == id).cloned()
}
