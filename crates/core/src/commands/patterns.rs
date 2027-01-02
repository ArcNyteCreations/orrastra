// SPDX-License-Identifier: GPL-3.0-or-later
//! Steps of a shape made again in rows and rings, and the copies that are left out of that or unlike the others. A pattern is one step
//! of its object, so its count and spacing can be changed later.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_field::{Which, face_axes};
use orrastra_nodes::Anchor;
use orrastra_scene::{
    Map, Name, Node, Rotation, Scene, Setting, Turn, V3, Value, flipped, kind, turned, write_outline,
};

use super::cut::{even_size, shown};
use super::mirrored::Image;
use super::nodes::{STEP, insert};
use super::step_list::{home, in_order};
use super::steps::put_on;
use super::{Args, Command, Run, maybe, new, nodes, one_of, places, plain, text, three};
use crate::commands::bridge::BRIDGE;
use crate::commands::command;
use crate::cutters::read_lines;
use crate::picks::unit;
use crate::steps::{Steps, main_wire};
use crate::{Edit, State};

/// The type of node that is one pattern.
const PATTERN: &str = "pattern";
/// Steps that only join something to the shape or cut it out, so it can be done again elsewhere, and others after them change nothing
/// of that.
const JOINS: [&str; 7] = [
    "cut",
    "extrude_faces",
    BRIDGE,
    "field_boolean",
    "hardware",
    super::kit::KIND,
    PATTERN,
];

pub(super) fn list() -> Vec<Command> {
    let own = kind(PATTERN).expect("it is in our own list");
    let told = ["steps", "changes", "center", "rotation", "on", "stays"];
    let settings = own.settings.iter().filter(|s| !told.contains(&&*s.id)).cloned();
    let object = || {
        let help = "Whose steps they are; the active one when left out";
        maybe(text("object", "Object", help))
    };
    let makes = Command {
        words: "array radial linear grid circular repeat copies duplicate multiply row ring holes vent rivets bolts",
        inputs: [
            nodes(),
            object(),
            one_of(
                "square_to",
                "Square to",
                "Which way a ring faces, and rows lie flat to: out of the face the step is on, or an axis of the object",
                &["face", "X", "Y", "Z"],
            ),
            maybe(Setting {
                help: "The middle of a ring. Left out: the middle of the face, or the object's own middle when it goes round an axis"
                    .into(),
                ..three("location", "Location", "m", 10.0)
            }),
            maybe(Setting {
                help: "How far the hand went from the first: to the next copy in a row, to the last one when a length is given, or to \
                       the middle of a ring. It counts before spacing, length and direction"
                    .into(),
                ..three("by", "By", "m", 10.0)
            }),
            maybe(Setting {
                help: "Where the hand has the first. On a mirrored part that can be on the other side: then By goes along there".into(),
                ..three("seen_at", "Seen At", "m", 10.0)
            }),
            places::orientation(&["GLOBAL", "AXES"]),
            places::axes(),
            maybe(Setting {
                help: "How the line that copies stand along lies in the world: in its X and Y, from Location. Left out: as the first does"
                    .into(),
                ..three("rotation", "Rotation", "°", 180.0)
            }),
            maybe(Setting {
                help: "The face that the line is on, as app.get_parts() gives it. Left out: that of the first".into(),
                ..own.setting("on").expect("it has one").clone()
            }),
        ]
        .into_iter()
        .chain(settings)
        .chain([new()])
        .collect(),
        refuses: makes_copies,
        long: true,
        ..plain(
            PATTERN,
            "Pattern",
            ("Steps", 0),
            "Do a step again in a row, a grid or a ring. It stays one step: change the first, and all change. Each goes as deep as the first",
            Run::Change(make),
        )
    };
    let which = || {
        [
            maybe(text(
                "node",
                "Pattern",
                "The pattern's step. Left out: that of the faces that are picked",
            )),
            maybe(text(
                "copies",
                "Copies",
                "Their numbers in a list. The first is 0, and the second row begins at 10000. Left out: those whose faces are picked",
            )),
        ]
    };
    let on_copies = |id, name, words, help, more: Vec<Setting>, run| Command {
        words,
        inputs: which().into_iter().chain(more).collect(),
        refuses: |s| {
            copies_picked(s).is_empty().then_some(
                "Pick a face of a copy first: with the Shape tool (Tab) faces light up, and a click picks one",
            )
        },
        ..plain(id, name, ("Object", 4), help, Run::Change(run))
    };
    // what isn't said of a copy stays as it is
    let number = |id: &str, name: &str, like: &str, help: &str| {
        let like = own.setting(like).expect("it is one of its settings").clone();
        maybe(Setting {
            id: id.into(),
            name: name.into(),
            help: help.into(),
            ..like
        })
    };
    let size = {
        let mut size = number("size", "Size", "spacing", "How many times as large as the others");
        size.unit = "".into();
        if let orrastra_scene::Kind::Number(range) = &mut size.kind {
            (range.min, range.usual, range.step) = (1e-6, Some([0.0, 4.0]), 0.01);
        }
        size
    };
    vec![
        makes,
        on_copies(
            "leave_out_copies",
            "Leave Out of Pattern",
            "pattern array skip suppress remove single instance",
            "Take what a pattern made out where its faces are picked. It stays out when the count changes",
            vec![],
            |e, a| each_copy(e, a, |own, _| own.set("skip", true.into())),
        ),
        on_copies(
            "change_copies",
            "Change in Pattern...",
            "pattern array single instance differ deeper",
            "Make what a pattern made unlike the others where its faces are picked: moved, turned, larger or deeper",
            vec![
                number("x", "X", "spacing", "Along the width of what is repeated"),
                number("y", "Y", "spacing", "Along its height"),
                number("turn", "Turn", "turn", "On the face, about its own middle"),
                size,
                number(
                    "deeper",
                    "Deeper",
                    "spacing",
                    "How much farther it goes than the others. Below 0 less far",
                ),
            ],
            change,
        ),
        Command {
            words: "pattern array unskip restore reset instance",
            inputs: which().into(),
            refuses: |s| {
                let has = |n: &Name| s.scene.nodes().get(n).is_some_and(|n| !written(n).is_empty());
                (!s.nodes.iter().any(has)).then_some("Pick a pattern that has copies left out or changed")
            },
            ..plain(
                "bring_back_copies",
                "Bring Back in Pattern",
                ("Steps", 0),
                "All that was left out of a pattern or changed in it is as the others again",
                Run::Change(bring_back),
            )
        },
    ]
}

/// Why nothing that is picked can be repeated.
pub(super) fn makes_copies(state: &State) -> Option<&'static str> {
    let can = |n: &Name| state.scene.nodes().get(n).is_some_and(|n| JOINS.contains(&&*n.kind));
    let some = state.nodes.iter().any(can);
    (!some).then_some("Pick a cut in the step list first, or something else that was put on or cut out")
}

/// The first of the steps that are to be repeated.
pub(super) struct First {
    pub object: Name,
    /// The face it is on, if it goes along with one.
    pub on: Option<Anchor>,
    step: Name,
    center: V3,
    state: State,
}

pub(super) fn first_of(state: &State, args: &Args) -> Result<First> {
    let edit = Edit::new(state.clone());
    let (_, sources, object) = meant_steps(&edit, args)?;
    let step = sources[0].clone();
    let stands = stands(&state.scene, &step);
    let stands = stands.ok_or_else(|| anyhow!("{} stands on no face", state.scene.title(&step)))?;
    Ok(First {
        object,
        on: stands.on.and_then(|on| Anchor::read(&on).ok()),
        step,
        center: stands.center,
        state: state.clone(),
    })
}

impl First {
    /// Where it is in the world: on a mirrored part, on the side that is nearer to this place.
    pub fn seen(&self, near: V3) -> V3 {
        let edit = Edit::new(self.state.clone());
        let image = image(&edit, &self.object, &self.step, self.center, Some(near));
        edit.world(&self.object).point(image.point(self.center))
    }
}

/// Where a step stands in its shape: the place, its axes, the face it is on, and the middle of that face.
struct Stands {
    center: V3,
    turn: Turn,
    on: Option<Value>,
    stays: bool,
    middle: V3,
}

fn stands(scene: &Scene, id: &Name) -> Option<Stands> {
    let node = scene.nodes().get(id)?;
    let list = |name: &str| node.setting(name).and_then(Value::list).and_then(<[_]>::first);
    let three = |name: &str| node.setting(name).and_then(Value::numbers::<3>).unwrap_or_default();
    match &*node.kind {
        "cut" | "hardware" | super::kit::KIND | PATTERN => {
            let on = list("on");
            let center = three("center");
            let face = on.and_then(|on| Anchor::read(on).ok());
            Some(Stands {
                center,
                turn: turned(three("rotation")),
                on: on.cloned(),
                stays: node.setting("stays") == Some(&Value::Bool(true)),
                middle: match *node.kind == *PATTERN {
                    true => center,
                    false => face.and_then(|face| middle(&face)).unwrap_or(center),
                },
            })
        }
        "extrude_faces" => {
            let face = Anchor::read(list("faces")?).ok()?;
            let axes = face_axes(face.axes?, face.out?)?;
            Some(Stands {
                center: face.at,
                turn: flipped(&axes),
                middle: middle(&face).unwrap_or(face.at),
                on: list("faces").cloned(),
                stays: false,
            })
        }
        _ => None,
    }
}

/// The middle of a face: where the solid's own axis goes through it. None of a round wall.
fn middle(face: &Anchor) -> Option<V3> {
    let (axes, side) = (face.axes?, &face.handle.of[0].side);
    let out = ["x", "y", "z"]
        .iter()
        .position(|a| side.len() == 2 && side.ends_with(a))?;
    let along = (0..3).filter(|k| *k != out);
    Some(along.fold(face.at, |at, k| {
        std::array::from_fn(|i| at[i] - axes[k][i] * face.rest[k])
    }))
}

/// What a pattern is to repeat, first to last, and the object whose steps these are.
fn meant_steps(edit: &Edit, args: &Args) -> Result<(Steps, Vec<Name>, Name)> {
    let (last, steps) = home(edit, args)?;
    let scene = edit.state.scene.clone();
    let mut sources = args.nodes(&edit.state)?;
    // what a pattern repeats is one of its copies too
    for id in sources.clone() {
        let more = scene.nodes().get(&id).map(|n| repeated(n)).unwrap_or_default();
        sources.extend(more.into_iter().filter(|id| steps.has(id)));
    }
    let mut seen = HashSet::new();
    sources.retain(|id| seen.insert(id.clone()));
    let sources = in_order(&scene, &steps, &sources)?;
    for id in &sources {
        let node = edit.node(id)?;
        let (title, word) = (scene.title(id), |name| {
            node.setting(name).and_then(Value::text).unwrap_or_default()
        });
        ensure!(
            JOINS.contains(&&*node.kind),
            "{title} makes or changes the whole shape, so it can't be repeated. Cuts can, and what was put on or pulled out"
        );
        ensure!(
            word("mode") != "intersect",
            "{title} keeps only what is inside it. Made again elsewhere, nothing would be left"
        );
        ensure!(
            !["extract", "make"].contains(&word("mode")),
            "{title} leaves the shape as it is, and its piece is an object of its own. Duplicate that instead"
        );
    }
    let first = sources.first().ok_or_else(|| anyhow!("No step is picked"))?;
    let (chain, _) = steps.place(first).ok_or_else(|| anyhow!("No step is picked"))?;
    ensure!(
        chain == 0,
        "{} goes into another step. Repeat that one",
        scene.title(first)
    );
    let object = args.given("object")?.and_then(|o| o.first().cloned());
    let object = object
        .or_else(|| edit.state.active.clone())
        .filter(|o| scene.objects().get(o).is_some_and(|o| o.node() == Some(&last)))
        .or_else(|| scene.objects_of(&last).next().cloned())
        .ok_or_else(|| anyhow!("No object shows {}", scene.title(first)))?;
    Ok((steps, sources, object))
}

/// Where the hand has hold of what it repeats, in the world.
pub struct Repeats {
    pub object: Name,
    pub at: V3,
    /// By columns: two that lie flat on the face, and the way out of it.
    pub axes: Turn,
    /// The face it is on, as it was when the step was made.
    pub on: Option<Anchor>,
    image: Image,
}

impl Repeats {
    /// How far something went on the part itself, as it goes where the hand is: a mirrored part shows it the other way round. Both are
    /// in the space of the shape.
    pub fn seen(&self) -> impl Fn(V3) -> V3 + Send + use<> {
        let image = self.image.clone();
        move |by| image.way(by)
    }
}

/// That of the steps that are picked, `near` to a place in the world: a mirrored part shows them on both sides. Fails as the command
/// would.
pub fn repeats(state: &State, near: Option<V3>) -> Result<Repeats> {
    let edit = Edit::new(state.clone());
    let args = command(PATTERN).expect("it is in the list").ready(&Args::default());
    let (_, sources, object) = meant_steps(&edit, &args)?;
    even_size(&edit, &object)?;
    let stands = stands(&state.scene, &sources[0]);
    let world = edit.world(&object);
    let (center, turn) = stands
        .as_ref()
        .map_or(([0.0; 3], turned([0.0; 3])), |s| (s.center, s.turn));
    let on = stands.filter(|s| !s.stays).and_then(|s| Anchor::read(&s.on?).ok());
    let image = image(&edit, &object, &sources[0], center, near);
    let [mut x, y, _] = flipped(&turn).map(|way| unit(world.way(image.way(way))));
    if image.turns_around() {
        x = x.map(|x| -x); // so that they are no mirror image, as on the other side
    }
    // the way out of a mirrored object is still that of its face, which is across both
    let across: V3 = std::array::from_fn(|i| x[(i + 1) % 3] * y[(i + 2) % 3] - x[(i + 2) % 3] * y[(i + 1) % 3]);
    Ok(Repeats {
        object,
        at: world.point(image.point(center)),
        axes: flipped(&[x, y, across]),
        on,
        image,
    })
}

/// How a mirrored part shows this step nearest to a place in the world.
fn image(edit: &Edit, object: &Name, step: &Name, own: V3, near: Option<V3>) -> Image {
    let shape = edit.state.scene.objects().get(object).and_then(|o| o.node().cloned());
    let near = near.zip(edit.world(object).back()).map(|(near, back)| back.point(near));
    let shown = shape
        .zip(near)
        .map(|(shape, near)| Image::of(edit, &shape, step, own, near));
    shown.unwrap_or_default()
}

fn make(edit: &mut Edit, args: &Args) -> Result<()> {
    let (steps, sources, object) = meant_steps(edit, args)?;
    let scene = edit.state.scene.clone();
    let first = &sources[0];
    let size = even_size(edit, &object)?;

    let mut one = Map::default();
    one.set("steps", Value::List(sources.iter().map(entry).collect()));
    for setting in &kind(PATTERN).expect("it is in our own list").settings {
        let Some(value) = args.0.get(&setting.id) else { continue };
        let real = *setting.unit == *"m";
        let value = value
            .number()
            .filter(|_| real)
            .map_or(value.clone(), |x| (x / size).into());
        one.set(&setting.id, value);
    }
    let axis = ["X", "Y", "Z"].iter().position(|a| *a == args.text("square_to"));
    let stands = stands(&scene, first).filter(|_| axis.is_none());
    let (mut center, mut turn) = ([0.0; 3], turned([0.0; 3]));
    let first_center = stands.as_ref().map(|s| s.center);
    if let Some(stands) = stands {
        let is_ring = args.text("layout") == "ring";
        (center, turn) = (if is_ring { stands.middle } else { stands.center }, stands.turn);
        one.set("stays", stands.stays.into());
        one.set("on", Value::List(stands.on.into_iter().collect()));
    } else if let Some(axis) = axis {
        // the next two axes are its X and Y
        turn = std::array::from_fn(|r| std::array::from_fn(|c| f64::from(u8::from(r == (axis + 1 + c) % 3))));
    }
    // the hand says where the next copy goes, or the middle of a ring
    if let Some(by) = args.0.get("by").and_then(Value::numbers::<3>) {
        let axes = places::axes_of(args).expect("these two are the same for all");
        let way: V3 = std::array::from_fn(|i| (0..3).map(|k| axes[i][k] * by[k]).sum());
        let back = edit.world(&object).back();
        let back = back.ok_or_else(|| anyhow!("The scale of {} is zero", edit.label(&object)))?;
        let near = args.0.get("seen_at").and_then(Value::numbers::<3>);
        let seen = image(edit, &object, first, first_center.unwrap_or(center), near);
        let own = seen.back(back.way(way));
        let [x, y] = [0, 1].map(|k| (0..3).map(|i| turn[i][k] * own[i]).sum::<f64>());
        let far = x.hypot(y);
        if args.text("layout") != "ring" {
            one.set("turn", y.atan2(x).to_degrees().into());
            match args.text("fit") {
                "spacing" => one.set("spacing", far.into()),
                _ => one.set("length", far.into()),
            }
        } else if far > 1e-9 / size {
            let first = first_center.unwrap_or(center);
            center = std::array::from_fn(|i| first[i] + turn[i][0] * x + turn[i][1] * y);
        }
    }
    let lies = args.0.get("rotation").and_then(Value::numbers::<3>);
    let on_line = ["along", "area"].contains(&args.text("layout"));
    if let Some(lies) = lies.filter(|_| on_line) {
        // the line has a place of its own
        let on = args.0.get("on").and_then(Value::list).and_then(<[_]>::first);
        let on = on.map(Anchor::read).transpose()?;
        let at = args.three("location");
        let placed = super::cut::stands(edit, &object, at, &turned(lies), on.as_ref(), false)?;
        placed.all.iter().for_each(|(name, value)| one.set(name, value.clone()));
        one.set("stays", on.is_none().into());
        let mut lines = read_lines(args.text("path")).ok_or_else(|| anyhow!("The line can't be read"))?;
        for p in lines.iter_mut().flatten() {
            p.at = [placed.side * p.at[0] / size, p.at[1] / size];
            p.bend *= placed.side;
        }
        let numbers = |id| placed.all.get(id).and_then(Value::numbers::<3>).unwrap_or_default();
        let far = lines
            .iter()
            .flatten()
            .flat_map(|p| p.at)
            .fold(0.0, |far: f64, x| far.max(x.abs()));
        let turn = turned(numbers("rotation"));
        lines.extend(placed.under.middle_lines(numbers("center"), &turn, 4.0 * far));
        one.set("path", write_outline(&lines).write_short().as_str().into());
    } else if let Some(at) = args.0.get("location").and_then(Value::numbers::<3>) {
        let world = edit.world(&object);
        let back = world
            .back()
            .ok_or_else(|| anyhow!("The scale of {} is zero", edit.label(&object)))?;
        center = back.point(at);
    }
    let round_itself = |first: V3| (0..3).all(|i| (center[i] - first[i]).abs() < 1e-6 / size);
    if args.text("layout") == "ring" && first_center.is_some_and(round_itself) {
        let title = scene.title(first);
        edit.say(format!(
            "The ring goes round {title} itself. Say with Location where its middle is, or with Square to which axis it goes round"
        ));
    }
    if !(on_line && lies.is_some()) {
        one.set("center", center.into());
        one.set("rotation", Rotation::of(&turn).into());
    }

    // after all that only cuts and adds, so what was put on since is cut by the copies too. A bend or a mirror comes after it
    let all = &steps.chains[0].steps;
    let from = sources
        .last()
        .and_then(|s| all.iter().position(|a| a == s))
        .unwrap_or(0);
    let joins = |id: &&Name| scene.nodes().get(id).is_some_and(|n| JOINS.contains(&&*n.kind));
    let at = from + all[from + 1..].iter().take_while(joins).count();
    let before = &all[at];
    let [x, y] = edit.place(before);
    let node = edit.add_node(PATTERN, [x + STEP, y])?;
    let mut made = edit.node(&node)?;
    one.iter().for_each(|(name, value)| made.set(name, value.clone()));
    edit.put_node(&node, made);
    match all.get(at + 1).and_then(|next| main_wire(&scene, next)) {
        Some(wire) => insert(edit, &node, &wire)?,
        None => put_on(edit, &object, &node, &node)?,
    }
    edit.state.nodes = [node].into();
    Ok(())
}

/// The steps that a pattern repeats.
pub(crate) fn repeated(node: &Node) -> Vec<Name> {
    let steps = node.setting("steps").filter(|_| *node.kind == *PATTERN);
    let steps = steps.and_then(Value::list).unwrap_or_default();
    steps.iter().filter_map(|s| s.map()?.text("step").cloned()).collect()
}

/// Takes steps that go out of the patterns that repeat them. Gives one that does without.
pub(crate) fn forget(edit: &mut Edit, gone: &HashSet<&Name>) -> Option<Name> {
    let scene = edit.state.scene.clone();
    let mut first = None;
    for (id, node) in scene.nodes().iter().filter(|(id, _)| !gone.contains(id)) {
        let steps = repeated(node);
        if steps.iter().any(|s| gone.contains(s)) {
            let mut node = Node::clone(node);
            let left = steps.iter().filter(|s| !gone.contains(s)).map(entry);
            node.set("steps", Value::List(left.collect()));
            edit.put_node(id, node);
            first.get_or_insert(id.clone());
        }
    }
    first
}

/// How a pattern names a step.
fn entry(step: &Name) -> Value {
    Value::Map([("step".into(), Value::Text(step.clone()))].into_iter().collect())
}

/// What is written of copies that are unlike the others.
fn written(node: &Node) -> &[Value] {
    let all = node.setting("changes").filter(|_| *node.kind == *PATTERN);
    all.and_then(Value::list).unwrap_or_default()
}

/// The patterns whose copies have a face picked, and the numbers of these copies. Of a pattern of a pattern the outer one counts.
fn copies_picked(state: &State) -> BTreeMap<Name, Vec<i64>> {
    copies_of(&state.scene, state.parts.iter())
}

/// The copies that these parts are of, by their patterns.
pub(super) fn copies_of<'a>(scene: &Scene, parts: impl IntoIterator<Item = &'a Anchor>) -> BTreeMap<Name, Vec<i64>> {
    let mut all: BTreeMap<Name, Vec<i64>> = BTreeMap::new();
    let is = |id: &Arc<str>| scene.nodes().get(id).is_some_and(|n| *n.kind == *PATTERN);
    for part in parts {
        let face = &part.handle.of[part.on];
        if let Some((id, Which::Copy(copy))) = face.copies.iter().rev().find(|(id, _)| is(id)) {
            let copies = all.entry((**id).into()).or_default();
            if !copies.contains(copy) {
                copies.push(*copy);
            }
        }
    }
    all
}

/// The copies a command is about: those that are said, else those picked.
fn meant(edit: &Edit, args: &Args) -> Result<BTreeMap<Name, Vec<i64>>> {
    let picked = copies_picked(&edit.state);
    let given = args.0.get("copies").filter(|v| **v != Value::Null);
    let Some(given) = given else { return Ok(picked) };
    let node = args.0.get("node").and_then(Value::text).map(Name::from);
    let pattern = |id: &Name| edit.state.scene.nodes().get(id).is_some_and(|n| *n.kind == *PATTERN);
    let node = node.or_else(|| edit.state.nodes.iter().rev().find(|id| pattern(id)).cloned());
    let node = node.ok_or_else(|| anyhow!("Say which pattern they are copies of"))?;
    ensure!(pattern(&node), "{} is no pattern", edit.state.scene.title(&node));
    let given = match given {
        Value::Text(text) => Value::read(&format!("[{}]", text.trim_matches(['[', ']'])))?,
        other => other.clone(),
    };
    let one = |v: &Value| v.number().filter(|x| x.fract() == 0.0).map(|x| x as i64);
    let copies = match &given {
        Value::List(all) => all.iter().map(one).collect::<Option<Vec<i64>>>(),
        other => one(other).map(|x| vec![x]),
    };
    let copies = copies.ok_or_else(|| anyhow!("Copies go by whole numbers, in a list"))?;
    ensure!(
        !copies.contains(&0),
        "Copy 0 is the step itself that is repeated. Change that, or switch it off"
    );
    Ok([(node, copies)].into())
}

/// Changes what is written of each of these copies. It gets how many meters of the world one of the shape is.
fn each_copy(edit: &mut Edit, args: &Args, change: impl Fn(&mut Map, f64)) -> Result<()> {
    let all = meant(edit, args)?;
    if all.is_empty() {
        bail!("Pick a face of a copy first: with the Shape tool (Tab) faces light up, and a click picks one");
    }
    change_all(edit, all, change)
}

/// These copies are gone, and the others stay.
pub(super) fn leave_out(edit: &mut Edit, all: BTreeMap<Name, Vec<i64>>) -> Result<()> {
    change_all(edit, all, |own, _| own.set("skip", true.into()))
}

fn change_all(edit: &mut Edit, all: BTreeMap<Name, Vec<i64>>, change: impl Fn(&mut Map, f64)) -> Result<()> {
    let scene = edit.state.scene.clone();
    for (id, copies) in &all {
        let object = shown(&scene, id.clone());
        let size = object.map_or(Ok(1.0), |object| even_size(edit, &object))?;
        let mut node = edit.node(id)?;
        let mut list = written(&node).to_vec();
        for copy in copies {
            let is = |v: &Value| v.map().is_some_and(|own| is_copy(own, *copy));
            let at = list.iter().position(is).unwrap_or_else(|| {
                list.push(Value::Map([("copy".into(), Value::Int(*copy))].into_iter().collect()));
                list.len() - 1
            });
            if let Value::Map(own) = &mut list[at] {
                change(own, size);
            }
        }
        node.set("changes", Value::List(list.into()));
        edit.put_node(id, node);
    }
    // what is gone can't stay picked
    let is_out = |part: &Anchor| {
        let face = &part.handle.of[part.on];
        face.copies.iter().any(|(id, which)| {
            let node = edit.state.scene.nodes().get(id);
            let out = |v: &Value| {
                let own = v.map()?;
                let same = matches!(which, Which::Copy(copy) if own.get("copy")?.number()? == *copy as f64);
                Some(same && own.get("skip") == Some(&Value::Bool(true)))
            };
            node.is_some_and(|n| written(n).iter().any(|v| out(v) == Some(true)))
        })
    };
    let left: Vec<Anchor> = edit.state.parts.iter().filter(|p| !is_out(p)).cloned().collect();
    edit.state.parts = left.into();
    edit.state.nodes = all.into_keys().collect();
    Ok(())
}

fn change(edit: &mut Edit, args: &Args) -> Result<()> {
    let given = |id: &str| args.0.get(id).and_then(Value::number);
    each_copy(edit, args, |own, size| {
        let mut moved: [f64; 2] = own.get("move").and_then(Value::numbers).unwrap_or_default();
        for (at, id) in moved.iter_mut().zip(["x", "y"]) {
            *at = given(id).map_or(*at, |x| x / size);
        }
        for (id, x) in [
            ("turn", given("turn")),
            ("size", given("size")),
            ("deeper", given("deeper").map(|x| x / size)),
        ] {
            if let Some(x) = x {
                own.set(id, x.into());
            }
        }
        own.set("move", moved.into());
    })?;
    // the steps of which a copy can go deeper than the first
    let scene = &edit.state.scene;
    let deep = |id: &Name| {
        scene
            .nodes()
            .get(id)
            .is_some_and(|n| ["cut", "extrude_faces"].contains(&&*n.kind))
    };
    let steps = edit
        .state
        .nodes
        .iter()
        .filter_map(|id| scene.nodes().get(id))
        .flat_map(|n| repeated(n));
    let shallow = steps
        .into_iter()
        .find(|id| !deep(id))
        .map(|id| scene.title(&id).to_string());
    if let Some(title) = shallow.filter(|_| given("deeper").is_some_and(|x| x != 0.0)) {
        edit.say(format!("Deeper counts for cuts and pulled faces, and not for {title}"));
    }
    Ok(())
}

/// What [`change_copies`](list) would change, as it is now: of several copies what they have in common, in meters of the world.
pub fn copies_now(state: &State) -> Map {
    let edit = Edit::new(state.clone());
    let mut all = vec![];
    for (id, copies) in copies_picked(state) {
        let object = shown(&state.scene, id.clone());
        let size = object.and_then(|o| even_size(&edit, &o).ok()).unwrap_or(1.0);
        let node = state.scene.nodes().get(&id);
        for copy in copies {
            let own = node.and_then(|n| written(n).iter().filter_map(Value::map).find(|m| is_copy(m, copy)));
            let number = |id: &str, usual: f64| own.and_then(|m| m.get(id)).and_then(Value::number).unwrap_or(usual);
            let [x, y]: [f64; 2] = own
                .and_then(|m| m.get("move"))
                .and_then(Value::numbers)
                .unwrap_or_default();
            all.push([
                x * size,
                y * size,
                number("turn", 0.0),
                number("size", 1.0),
                number("deeper", 0.0) * size,
            ]);
        }
    }
    let same = ["x", "y", "turn", "size", "deeper"].into_iter().enumerate();
    let same = same.filter_map(|(i, id)| {
        let first = all.first()?[i];
        all.iter().all(|one| one[i] == first).then(|| (id.into(), first.into()))
    });
    same.collect()
}

fn is_copy(own: &Map, copy: i64) -> bool {
    own.get("copy").and_then(Value::number) == Some(copy as f64)
}

fn bring_back(edit: &mut Edit, args: &Args) -> Result<()> {
    let only = args.0.get("copies").filter(|v| **v != Value::Null);
    let only = only.map(|_| meant(edit, args)).transpose()?;
    let node = args.0.get("node").and_then(Value::text).map(|id| vec![Name::from(id)]);
    let nodes = node.unwrap_or_else(|| edit.state.nodes.to_vec());
    let nodes = only.as_ref().map_or(nodes, |all| all.keys().cloned().collect());
    let mut any = false;
    for id in nodes {
        let mut node = edit.node(&id)?;
        let stays = |v: &&Value| {
            let copy = v.map().and_then(|m| m.get("copy")).and_then(Value::number);
            let mut meant = only.iter().flat_map(|all| &all[&id]);
            only.is_some() && !meant.any(|c| copy == Some(*c as f64))
        };
        let left: Vec<Value> = written(&node).iter().filter(stays).cloned().collect();
        if left.len() != written(&node).len() {
            node.set("changes", Value::List(left.into()));
            edit.put_node(&id, node);
            any = true;
        }
    }
    ensure!(any, "No copies are left out or changed");
    Ok(())
}
