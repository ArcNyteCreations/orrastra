// SPDX-License-Identifier: GPL-3.0-or-later
//! Curves by hand: new ones, and what is done to their points.

use std::collections::HashMap;

use anyhow::{Context, Result, anyhow, bail, ensure};
use orrastra_nodes::{CURVE_KINDS, ControlPoint, HANDLE_KINDS, HandleSide, Sample, Spline, fit_curve};
use orrastra_scene::{
    Kind, Map, Name, Node, Object, Scene, Setting, V3, Value, across, dot, minus, neat, turned, unit,
};

use super::objects::{copy_shape, delete_all, paint_goes_along};
use super::planes::{stand_new, standing};
use super::{Args, Command, Run, TWO, Where, maybe, new, number, objects, one_of, plain, switch, text, three};
use crate::edit::checked;
use crate::{Edit, State};

/// The type of node that gives one.
const SPLINE: &str = "field_spline";
/// What can be done to one. The first twelve are the old app's.
const OPS: [&str; 20] = [
    "add",
    "extrude",
    "move",
    "subdivide",
    "delete",
    "cyclic",
    "handle",
    "reverse",
    "draw",
    "set",
    "type",
    "insert",
    "bend",
    "dissolve",
    "simplify",
    "smooth",
    "clear_tilt",
    "flatten",
    "draw_on",
    "cut_out",
];
/// Where a drawn line turns by more than this, in degrees, it keeps a corner.
const CORNER: f64 = 70.0;
/// The steps that put a shape elsewhere: the points below one aren't where the object shows them.
const MOVERS: [&str; 3] = ["field_transform", "field_stretch", "field_move"];

pub(super) fn list() -> Vec<Command> {
    let any = |id, name, help| maybe(text(id, name, help));
    let node = || {
        any(
            "node",
            "Curve",
            "The Spline, or the object that shows it. The active object when left out",
        )
    };
    let place = |id: &str, name: &str, help: &str| {
        maybe(Setting {
            help: help.into(),
            ..three(id, name, "m", 10.0)
        })
    };
    let maybe_number = |id: &str, name: &str, help: &str| maybe(number(id, name, help, 0.0));
    vec![
        Command {
            words: "spline bezier path line tube pipe wire draw pen nurbs",
            inputs: [
                vec![
                    text("name", "Name", "What the object is called"),
                    any(
                        "points",
                        "Points",
                        "A list of places [x, y, z] in the space of the new object, or of points as curve_points gives them. Two when left out",
                    ),
                    one_of(
                        "profile",
                        "Profile",
                        "The outline that is carried along it",
                        &["circle", "rect", "custom"],
                    ),
                    Setting {
                        unit: "m".into(),
                        ..number("radius", "Radius", "How thick it is", 0.01)
                    },
                    switch("cyclic", "Closed", "It ends where it began"),
                ],
                standing(),
                vec![new()],
            ]
            .concat(),
            ..plain(
                "curve_new",
                "Curve",
                ("Add", 3),
                "Add a curve with handles, as a round wire. Draw Curve makes one by hand",
                Run::Change(new_curve),
            )
        },
        Command {
            at: Where::View,
            inputs: vec![
                node(),
                one_of("op", "What", "What is done to the curve", &OPS),
                any(
                    "indices",
                    "Points",
                    "Which points, as numbers from 0. For most, all of them when left out",
                ),
                place("co", "Place", "Where the point goes, in the space of the curve"),
                place("left", "Left Handle", "Where the handle before the point goes"),
                place("right", "Right Handle", "Where the handle after the point goes"),
                place("by", "Move", "How far the points, or the stretch of the curve, go"),
                maybe(Setting {
                    unit: "°".into(),
                    ..three("turn", "Rotate", "°", 180.0)
                }),
                maybe(three("times", "Scale", "", 3.0)),
                place("about", "About", "What they turn and grow about. Their middle when left out"),
                Setting {
                    kind: Kind::Choice(
                        std::iter::once("")
                            .chain(HANDLE_KINDS)
                            .map(Name::from)
                            .collect(),
                    ),
                    ..text(
                        "handle",
                        "Handles",
                        "Auto follows the points beside it, vector points at them, aligned keeps both sides on one line, free does neither",
                    )
                },
                number("end", "End", "0: the first point, -1: the last", -1.0),
                any(
                    "samples",
                    "Line",
                    "Where a hand went: a list of places [x, y, z], each with how thick it is there as a fourth number if you like",
                ),
                Setting {
                    unit: "m".into(),
                    ..number(
                        "tolerance",
                        "Tolerance",
                        "So far the curve may be from the line that was drawn, or from what it was",
                        0.005,
                    )
                },
                Setting {
                    unit: "°".into(),
                    ..number(
                        "corner",
                        "Corner",
                        "Where a drawn line turns by more than this it keeps a corner",
                        CORNER,
                    )
                },
                maybe_number("radius", "Radius", "How many times as thick as the curve says"),
                maybe_number("tilt", "Tilt", "How far the outline is turned there, in degrees"),
                maybe_number(
                    "at",
                    "Before",
                    "The point that a new one goes before. The end when left out",
                ),
                number("t", "Share", "How far along the stretch, from 0 to 1", 0.5),
                Setting {
                    kind: Kind::Choice(
                        std::iter::once("")
                            .chain(CURVE_KINDS)
                            .map(Name::from)
                            .collect(),
                    ),
                    ..text(
                        "kind",
                        "Type",
                        "With handles, straight from point to point, or only pulled toward its points",
                    )
                },
                maybe_number("weight", "Weight", "Of a NURBS curve: how much the point pulls"),
                maybe_number("factor", "Times", "So many times the weight that each point has"),
            ],
            menu: None,
            refuses: no_curve,
            ..plain(
                "curve_edit",
                "Edit Curve",
                ("", 0),
                "Change the points of a curve: add, extrude, insert, move, bend, subdivide, delete, dissolve, simplify, smooth, and more",
                Run::Change(edit_curve),
            )
        },
        Command {
            menu: None,
            inputs: vec![node()],
            refuses: no_curve,
            ..plain(
                "curve_points",
                "Points of a Curve",
                ("", 0),
                "The points of a curve with their handles, its type, whether it is closed, its order and knots, and its length in meters",
                Run::Answer(points),
            )
        },
        Command {
            at: Where::View,
            words: "cut break open separate",
            inputs: vec![
                node(),
                number("point", "Point", "Where it is cut, as a number from 0", 1.0),
                switch(
                    "gap",
                    "Leave Out",
                    "Take away the stretch after the point, instead of only parting it there",
                ),
                new(),
            ],
            menu: None,
            refuses: no_curve,
            ..plain(
                "curve_split",
                "Split Curve",
                ("", 0),
                "Cut a curve in two at a point, as two objects with the same steps. A closed one is opened there",
                Run::Change(split),
            )
        },
        Command {
            at: Where::View,
            words: "connect weld segment bridge ends",
            inputs: vec![
                objects(),
                one_of(
                    "ends",
                    "Ends",
                    "Which end of the active curve, picked last, goes on to which end of the other",
                    &["nearest", "end to start", "end to end", "start to start", "start to end"],
                ),
            ],
            refuses: TWO,
            ..plain(
                "curve_join",
                "Join Curve Ends",
                ("Object", 4),
                "Make one curve of two: the other goes on from the one picked last, which keeps its name, its outline and its steps",
                Run::Change(join),
            )
        },
    ]
}

fn no_curve(state: &State) -> Option<&'static str> {
    let active = state.active.as_ref().filter(|a| state.picked.contains(a));
    let has = active.is_some_and(|a| curve_of(&state.scene, a).is_some());
    (!has).then_some("Pick a curve first")
}

/// The curve that an object is made of, below the steps that were done to it. None when it has none, or a step puts it elsewhere.
pub fn curve_of(scene: &Scene, object: &Name) -> Option<Name> {
    let mut at = scene.objects().get(object)?.node()?.clone();
    for _ in 0..1000 {
        let node = scene.nodes().get(&at)?;
        if *node.kind == *SPLINE {
            return Some(at);
        }
        let kind = scene.kind(node)?;
        if MOVERS.contains(&&*node.kind) && !node.muted() {
            return None;
        }
        // the first input is what the step works on
        let first = kind.inputs.first()?;
        let next = scene.wires_in(&at).find(|w| w.into == first.id)?.from.clone();
        at = next;
    }
    None
}

/// The curve that a Spline is, as it is now.
pub fn read_curve(scene: &Scene, node: &Node) -> Result<Spline> {
    let kind = scene.kind(node).context("There is no such type of node")?;
    Spline::read(|id| {
        let usual = kind.setting(id).map_or(&Value::Null, |s| &s.default);
        node.setting(id).unwrap_or(usual)
    })
}

/// The Spline that is meant.
fn meant(state: &State, args: &Args) -> Result<Name> {
    let given = Some(Name::from(args.text("node"))).filter(|n| !n.is_empty());
    let Some(id) = given else {
        let active = state.active.as_ref().ok_or_else(|| anyhow!("No object is active"))?;
        let label = state.scene.label(active);
        return curve_of(&state.scene, active).ok_or_else(|| anyhow!("{label} is no curve"));
    };
    let node = state
        .scene
        .nodes()
        .get(&id)
        .ok_or_else(|| anyhow!("There is no node {id}"))?;
    if *node.kind == *SPLINE {
        return Ok(id);
    }
    let object = state.scene.objects_of(&id).next();
    let below = object.and_then(|o| curve_of(&state.scene, o));
    below.ok_or_else(|| anyhow!("{} is no Spline", state.scene.title(&id)))
}

fn curve(edit: &Edit, node: &Name) -> Result<Spline> {
    read_curve(&edit.state.scene, &edit.node(node)?)
}

/// Writes down what is another than before.
fn put(edit: &mut Edit, id: &Name, was: &Spline, now: &Spline) -> Result<()> {
    let mut node = edit.node(id)?;
    let kind = edit.state.scene.kind(&node).context("There is no such type of node")?;
    for ((setting, value), (_, before)) in now.write().into_iter().zip(was.write()) {
        if value == before {
            continue;
        }
        if node.locked(setting) {
            bail!("{} is locked. Right-click it to unlock it", edit.state.scene.title(id));
        }
        let known = kind.setting(setting).context("A Spline has all of these")?;
        node.set(setting, checked(known, value)?);
    }
    edit.put_node(id, node);
    Ok(())
}

/// A list that came as text or as it is.
fn listed(value: Option<&Value>) -> Result<Option<Value>> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Text(t)) if t.trim().is_empty() => Ok(None),
        Some(Value::Text(t)) => Ok(Some(Value::read(t).context("The list can't be read")?)),
        Some(other) => Ok(Some(other.clone())),
    }
}

fn new_curve(edit: &mut Edit, args: &Args) -> Result<()> {
    let given = listed(args.0.get("points"))?;
    let mut made = match &given {
        Some(points) => {
            let mut made = Spline::through(&[]);
            made.points = orrastra_nodes::read_points(&points.write_short())?;
            made
        }
        None => Spline::through(&[[-0.15, 0.0, 0.0], [0.15, 0.0, 0.0]]),
    };
    ensure!(made.points.len() >= 2, "A curve needs at least two points");
    made.closed = args.is("cyclic");
    made.settle();
    let object = edit.id()?;
    let below = edit.state.scene.nodes().len() as f64 * 62.0; // a free spot in the node editor, without looking at all
    let node = edit.add_node(SPLINE, [0.0, below])?;
    let was = curve(edit, &node)?;
    put(edit, &node, &was, &made)?;
    edit.set(&node, "profile", args.text("profile").into())?;
    edit.set(&node, "radius", args.number("radius").into())?;
    let name = Some(args.text("name").trim()).filter(|n| !n.is_empty());
    let mut record = Object::new(&edit.state.scene.free_label(name.unwrap_or("Curve")), Some(&node));
    // points that were given are where they say, unless the object is told to stand elsewhere
    let stays = given.is_some()
        && ["location", "rotation"]
            .iter()
            .all(|id| args.0.get(id) == Some(&Value::Null));
    if !stays {
        stand_new(&edit.state.scene, &mut record, 0.0, args);
    }
    super::collections::into_active(edit, &mut record);
    edit.put_object(&object, record);
    edit.pick(vec![object]);
    Ok(())
}

fn points(state: &State, args: &Args) -> Result<Value> {
    let edit = Edit::new(state.clone());
    let made = curve(&edit, &meant(state, args)?)?;
    let mut all: Map = made.write().into_iter().map(|(id, v)| (Name::from(id), v)).collect();
    all.set(
        "points",
        Value::List(made.points.iter().map(ControlPoint::write).collect()),
    );
    all.set("length", made.length()?.into());
    Ok(Value::Map(all))
}

fn edit_curve(edit: &mut Edit, args: &Args) -> Result<()> {
    let node = meant(&edit.state, args)?;
    let was = curve(edit, &node)?;
    let mut now = was.clone();
    let many = was.points.len();
    let numbers = |id: &str| args.0.get(id).and_then(Value::numbers::<3>);
    let maybe = |id: &str| args.0.get(id).and_then(Value::number);
    let (op, co) = (args.text("op"), numbers("co"));
    let given = listed(args.0.get("indices"))?;
    let which: Vec<usize> = match given.as_ref().and_then(Value::list) {
        None => vec![],
        Some(all) => {
            let index = |v: &Value| {
                let i = v.number().filter(|i| i.fract() == 0.0)?;
                let i = if i < 0.0 { i + many as f64 } else { i };
                (i >= 0.0 && i < many as f64).then_some(i as usize)
            };
            let all: Option<Vec<usize>> = all.iter().map(index).collect();
            all.ok_or_else(|| anyhow!("The points of this curve are 0 to {}", many.saturating_sub(1)))?
        }
    };
    let or_all = || match which.is_empty() {
        true => (0..many).collect(),
        false => which.clone(),
    };
    let first = || which.first().copied().ok_or_else(|| anyhow!("Say which point"));
    let needs_place = || co.ok_or_else(|| anyhow!("Say where, in `co`"));
    match op {
        "add" => now.add(
            ControlPoint::new(needs_place()?),
            maybe("at").map(|i| i.max(0.0) as usize),
        )?,
        "extrude" => {
            now.extend(needs_place()?, args.number("end") == 0.0)?;
        }
        "insert" => {
            now.insert(first()?, args.number("t"))?;
        }
        "bend" => now.bend(first()?, args.number("t"), numbers("by").unwrap_or_default())?,
        "move" => shift(&mut now, &which, args)?,
        "subdivide" => now.subdivide(&or_all())?,
        "delete" => {
            first()?;
            ensure!(
                many > which.len() + 1,
                "A curve needs at least two points. Delete the object instead"
            );
            now.remove(&which)?;
        }
        "dissolve" => {
            first()?;
            ensure!(
                many > which.len() + 1,
                "A curve needs at least two points. Delete the object instead"
            );
            now.dissolve(&which)?;
        }
        "simplify" => {
            let gone = now.simplify(args.number("tolerance"))?;
            edit.say_done(format!("{gone} of {many} points were not needed"));
        }
        "smooth" => now.smooth(&or_all(), true, true)?,
        "clear_tilt" => or_all().into_iter().for_each(|i| now.points[i].tilt = 0.0),
        "flatten" => flatten(&mut now, &or_all())?,
        "cyclic" => now.toggle_closed()?,
        "handle" => now.set_handle(&or_all(), args.text("handle"))?,
        "reverse" => now.reverse()?,
        "draw" | "draw_on" => {
            let drawn = drawn(args)?;
            if op == "draw" {
                (now.points, now.kind) = (drawn, "bezier".into());
                now.settle();
            } else {
                let mut more = Spline::through(&[]);
                more.points = drawn;
                let from_start = args.number("end") == 0.0;
                more.settle();
                now.join(from_start, more, true)?;
            }
        }
        "cut_out" => {
            let rest = now.split_after(first()?)?;
            ensure!(rest.is_none(), "That makes two curves of it. Use curve_split with gap");
        }
        "set" => {
            for i in or_all() {
                let p = &mut now.points[i];
                let weight = maybe("weight").unwrap_or(p.weight * maybe("factor").unwrap_or(1.0));
                ensure!((1e-6..=1e6).contains(&weight), "A weight is 0.000001 to 1000000");
                p.weight = weight;
                p.radius = maybe("radius").unwrap_or(p.radius);
                ensure!(p.radius >= 0.0, "A radius can't be below 0");
                p.tilt = maybe("tilt").unwrap_or(p.tilt);
            }
        }
        "type" => {
            let kind = args.text("kind");
            if !now.set_kind(kind)? {
                edit.say(match kind {
                    "poly" => "It goes straight from point to point now, so its form changed".into(),
                    _ => "It still goes through its points, but a little differently between them".into(),
                });
            }
        }
        _ => bail!("There is nothing called {op} to do to a curve"),
    }
    put(edit, &node, &was, &now)
}

/// Points to a place, or along, around and away from one, or one handle of a point.
fn shift(now: &mut Spline, which: &[usize], args: &Args) -> Result<()> {
    let numbers = |id: &str| args.0.get(id).and_then(Value::numbers::<3>);
    let first = *which.first().ok_or_else(|| anyhow!("Say which point"))?;
    let at = now.points[first].at;
    let (by, turn, times) = (numbers("by"), numbers("turn"), numbers("times"));
    if let Some(co) = numbers("co") {
        now.change(which, |p| std::array::from_fn(|k| p[k] + co[k] - at[k]))?;
    } else if by.is_some() || turn.is_some() || times.is_some() {
        let by = by.unwrap_or_default();
        let (turn, times) = (turned(turn.unwrap_or_default()), times.unwrap_or([1.0; 3]));
        let middle = || -> V3 {
            let sum = |k: usize| which.iter().map(|i| now.points[*i].at[k]).sum::<f64>();
            std::array::from_fn(|k| sum(k) / which.len() as f64)
        };
        let about = numbers("about").unwrap_or_else(middle);
        now.change(which, |p| {
            let to: V3 = std::array::from_fn(|k| (p[k] - about[k]) * times[k]);
            std::array::from_fn(|k| about[k] + by[k] + (0..3).map(|j| turn[k][j] * to[j]).sum::<f64>())
        })?;
    }
    for (id, side) in [("left", HandleSide::Left), ("right", HandleSide::Right)] {
        if let Some(to) = numbers(id) {
            now.move_handle(first, side, to)?;
        }
    }
    Ok(())
}

/// The points that fit a drawn line.
fn drawn(args: &Args) -> Result<Vec<ControlPoint>> {
    let samples = listed(args.0.get("samples"))?;
    let samples = samples.as_ref().and_then(Value::list).unwrap_or_default();
    let sample = |v: &Value| {
        let all = v.list()?;
        let at = Value::List(all.get(..3)?.into()).numbers::<3>()?;
        let radius = all.get(3).map_or(Some(1.0), Value::number)?;
        Some(Sample {
            at,
            radius: radius.max(0.0),
            tilt: 0.0,
        })
    };
    let samples: Option<Vec<Sample>> = samples.iter().map(sample).collect();
    let samples = samples.ok_or_else(|| anyhow!("The line is a list of places [x, y, z]"))?;
    let made = fit_curve(
        &samples,
        args.number("tolerance"),
        args.number("corner"),
        args.is("cyclic"),
    );
    ensure!(made.len() >= 2, "Draw a line: one place is no curve");
    Ok(made)
}

/// Puts points onto the plane that lies nearest to all of them.
fn flatten(now: &mut Spline, which: &[usize]) -> Result<()> {
    let (at, out) = plane_of(&which.iter().map(|i| now.points[*i].at).collect::<Vec<_>>())
        .ok_or_else(|| anyhow!("These points lie on one line, so no plane is nearer to them than others"))?;
    now.change(which, |p| {
        let off = dot(minus(p, at), out);
        std::array::from_fn(|k| p[k] - out[k] * off)
    })
}

/// The middle of some places, and the way out of the plane through it that lies nearest to them.
fn plane_of(places: &[V3]) -> Option<(V3, V3)> {
    let many = places.len() as f64;
    let middle: V3 = std::array::from_fn(|k| places.iter().map(|p| p[k]).sum::<f64>() / many);
    let spread = |i: usize, j: usize| -> f64 { places.iter().map(|p| (p[i] - middle[i]) * (p[j] - middle[j])).sum() };
    let all: [V3; 3] = std::array::from_fn(|i| std::array::from_fn(|j| spread(i, j)));
    // the longest direction by going that way again and again, then the longest across it
    let longest = |across: Option<V3>| -> Option<V3> {
        let flat = |v: V3| across.map_or(v, |a| std::array::from_fn(|k| v[k] - a[k] * dot(v, a)));
        let starts = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(flat);
        let size = |v: &V3| dot(*v, all.map(|row| dot(row, *v)));
        let mut way = unit(starts.into_iter().max_by(|a, b| size(a).total_cmp(&size(b)))?)?;
        for _ in 0..200 {
            way = unit(flat(all.map(|row| dot(row, way))))?;
        }
        Some(way)
    };
    let first = longest(None)?;
    let second = longest(Some(first))?;
    let long = |way: V3| {
        places
            .iter()
            .map(|p| dot(minus(*p, middle), way).abs())
            .fold(0.0, f64::max)
    };
    if long(second) <= 1e-9 * long(first) {
        return None;
    }
    Some((middle, unit(across(first, second))?))
}

fn split(edit: &mut Edit, args: &Args) -> Result<()> {
    let node = meant(&edit.state, args)?;
    let was = curve(edit, &node)?;
    let mut now = was.clone();
    let at = args.number("point");
    ensure!(at >= 0.0 && at.fract() == 0.0, "A point is a whole number from 0");
    let rest = match args.is("gap") {
        true => now.split_after(at as usize)?,
        false => now.split(at as usize)?,
    };
    if let Some(rest) = rest {
        let object = match &edit.state.active {
            Some(active) if curve_of(&edit.state.scene, active).as_ref() == Some(&node) => active.clone(),
            _ => (edit.state.scene.objects().iter().map(|(id, _)| id))
                .find(|id| curve_of(&edit.state.scene, id).as_ref() == Some(&node))
                .ok_or_else(|| anyhow!("No object shows this curve, so there is nothing to make a second one of"))?
                .clone(),
        };
        let top = edit.object(&object)?.node().cloned().context("It has a shape")?;
        let mut copies = HashMap::new();
        let second = edit.id()?;
        let shape = copy_shape(edit, &top, &mut copies)?;
        put(edit, &copies[&node], &was, &rest)?;
        let mut record = edit.bare_object(&object)?;
        edit.own_action(&second, &mut record);
        let label = edit.state.scene.free_label(&edit.label(&object));
        record.set("label", label.as_str().into());
        record.set("node", Value::Text(shape));
        paint_goes_along(edit, &mut record, &copies)?;
        edit.put_object(&second, record);
        put(edit, &node, &was, &now)?;
        edit.pick(vec![second, object]);
        return Ok(());
    }
    put(edit, &node, &was, &now)
}

fn join(edit: &mut Edit, args: &Args) -> Result<()> {
    let all = args.objects(&edit.state)?;
    let [other, mine] = &all[..] else {
        bail!("Pick two curves, the one that stays last")
    };
    let of = |id: &Name| {
        let node = curve_of(&edit.state.scene, id).ok_or_else(|| anyhow!("{} is no curve", edit.label(id)))?;
        Ok::<_, anyhow::Error>((curve(edit, &node)?, node))
    };
    let ((was, node), (mut that, that_node)) = (of(mine)?, of(other)?);
    ensure!(node != that_node, "Both show the same curve. Make them single first");
    let label = edit.label(other);
    ensure!(
        edit.object(other)?.node() == Some(&that_node),
        "{label} has steps on its curve, which the joined one couldn't keep. Pick it last, so that it is the one that stays"
    );
    let back = edit.world(mine).back();
    let back = back.ok_or_else(|| anyhow!("{} has no size in one direction", edit.label(mine)))?;
    let to = back.of(&edit.world(other));
    let thick = |node: &Name| -> Result<f64> {
        let node = edit.node(node)?;
        let round = node.setting("profile").and_then(Value::text) != Some("rect");
        let number = |id: &str| node.setting(id).and_then(Value::number);
        Ok(number(if round { "radius" } else { "height" }).unwrap_or(1.0))
    };
    let size = orrastra_scene::volume(&to.turn).abs().cbrt() * thick(&that_node)? / thick(&node)?;
    let every: Vec<usize> = (0..that.points.len()).collect();
    that.points.iter_mut().for_each(|p| p.radius = neat(p.radius * size));
    that.change(&every, |p| to.point(p))?;
    let ends = |c: &Spline| Some([c.points.first()?.at, c.points.last()?.at]);
    let (a, b) = ends(&was).zip(ends(&that)).context("One of them has no points")?;
    let far = |i: usize, j: usize| (0..3).map(|k| (a[i][k] - b[j][k]).powi(2)).sum::<f64>();
    let (from, to) = match args.text("ends") {
        "end to start" => (1, 0),
        "end to end" => (1, 1),
        "start to start" => (0, 0),
        "start to end" => (0, 1),
        _ => [(1, 0), (1, 1), (0, 0), (0, 1)]
            .into_iter()
            .min_by(|x, y| far(x.0, x.1).total_cmp(&far(y.0, y.1)))
            .expect("there are four"),
    };
    let mut now = was.clone();
    now.join(from == 0, that, to == 0)?;
    put(edit, &node, &was, &now)?;
    let (mine, other) = (mine.clone(), other.clone());
    delete_all(edit, &[other])?;
    edit.pick(vec![mine]);
    Ok(())
}
