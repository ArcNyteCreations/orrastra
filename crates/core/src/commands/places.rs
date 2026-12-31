// SPDX-License-Identifier: GPL-3.0-or-later
//! Where objects are: move, turn, scale, the origin, and Apply. The formula is in `scene/places.rs`.

use std::cell::Cell;
use std::collections::HashSet;

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_scene::{
    Delta, Kind, Matrix, Name, Object, Order, Range, Rotation, Scene, Setting, Socket, Transform, Turn, V3, Value,
    after, flipped, neat, stretch_of, turned,
};

use super::{Args, Command, PICKED, Run, Where, maybe, new, objects, one_of, parents, plain, switch, three};
use crate::Edit;

pub(super) fn list() -> Vec<Command> {
    let change = Run::Change;
    let about = || {
        let help = "The point it goes about; each one's own origin when left out";
        maybe(Setting {
            help: help.into(),
            ..three("about", "About", "m", 10.0)
        })
    };
    let clear = |id, name, keys, help, run| Command {
        keys,
        at: Where::View,
        words: "reset zero",
        inputs: vec![objects(), switch("deltas", "Deltas Too", "Also what is added on top")],
        refuses: PICKED,
        long: true,
        ..plain(id, name, ("Object", 1), help, change(run))
    };
    let applies = |id, name, keys, help, run| Command {
        keys,
        at: Where::View,
        words: "freeze reset",
        inputs: vec![
            objects(),
            switch(
                "single_user",
                "Own Copy",
                "Where several objects share a shape, give these a shape of their own first",
            ),
            bake(),
            new(),
        ],
        refuses: PICKED,
        long: true,
        ..plain(id, name, ("Object", 1), help, change(run))
    };
    let origin = |id, name, help, more: Vec<Setting>, run| Command {
        words: "pivot center middle",
        inputs: [vec![objects()], more, vec![bake()]].concat(),
        refuses: PICKED,
        long: true,
        ..plain(id, name, ("Object", 3), help, change(run))
    };
    vec![
        Command {
            inputs: vec![objects(), three("by", "By", "m", 2.0), orientation()],
            keys: &["G"],
            at: Where::View,
            words: "translate location",
            refuses: PICKED,
            ..plain("move", "Move", ("Object", 0), "Move what is picked", change(moved))
        },
        Command {
            inputs: vec![objects(), three("by", "By", "°", 180.0), orientation(), about()],
            keys: &["R"],
            at: Where::View,
            words: "turn",
            refuses: PICKED,
            ..plain("rotate", "Rotate", ("Object", 0), "Turn what is picked", change(rotate))
        },
        Command {
            inputs: vec![objects(), factor("by", "By"), about()],
            keys: &["S"],
            at: Where::View,
            words: "size bigger smaller mirror",
            refuses: PICKED,
            ..plain(
                "scale",
                "Scale",
                ("Object", 0),
                "Size what is picked along its own axes. -1 mirrors",
                change(scale),
            )
        },
        clear(
            "clear_location",
            "Clear Location",
            &["Alt+G"],
            "Set the location to zero",
            |e, a| clear_some(e, a, [true, false, false]),
        ),
        clear(
            "clear_rotation",
            "Clear Rotation",
            &["Alt+R"],
            "Set the rotation to zero",
            |e, a| clear_some(e, a, [false, true, false]),
        ),
        clear(
            "clear_scale",
            "Clear Scale",
            &["Alt+S"],
            "Set the scale to one",
            |e, a| clear_some(e, a, [false, false, true]),
        ),
        applies(
            "apply_rotation_scale",
            "Apply Rotation & Scale",
            &["Ctrl+A"],
            "Take rotation and scale into the shape. Nothing moves",
            |e, a| apply_some(e, a, [false, true, true]),
        ),
        applies(
            "apply_location",
            "Apply Location",
            &[],
            "Put the origin on the zero point of the world, or of the parent. Nothing moves",
            |e, a| apply_some(e, a, [true, false, false]),
        ),
        applies(
            "apply_rotation",
            "Apply Rotation",
            &[],
            "Take the rotation into the shape. Nothing moves",
            |e, a| apply_some(e, a, [false, true, false]),
        ),
        applies(
            "apply_scale",
            "Apply Scale",
            &[],
            "Take the scale into the shape, so its lengths are real again. Nothing moves",
            |e, a| apply_some(e, a, [false, false, true]),
        ),
        applies(
            "apply_all",
            "Apply All",
            &[],
            "Take location, rotation and scale into the shape. Nothing moves",
            |e, a| apply_some(e, a, [true; 3]),
        ),
        Command {
            words: "delta offset",
            inputs: vec![
                objects(),
                one_of(
                    "what",
                    "What",
                    "Which of them",
                    &["ALL", "LOCATION", "ROTATION", "SCALE"],
                ),
                bake(),
            ],
            refuses: PICKED,
            long: true,
            ..plain(
                "to_deltas",
                "Transforms to Deltas",
                ("Object", 1),
                "Move the numbers to the deltas, so location, rotation and scale start from zero. Nothing moves",
                change(to_deltas),
            )
        },
        origin(
            "origin_to_geometry",
            "Origin to Geometry",
            "Put the origin in the middle of the box around the shape. The shape stays",
            vec![],
            |e, a| {
                each(e, a, |e, id| {
                    let middle = middle(e, id)?;
                    set_origin(
                        e,
                        id,
                        middle,
                        e.object(id)?.transform().origin_rotation,
                        a.is("bake_keys"),
                    )
                })
            },
        ),
        origin(
            "geometry_to_origin",
            "Geometry to Origin",
            "Put the middle of the shape on its origin. The origin stays",
            vec![new()],
            geometry_to_origin,
        ),
        origin(
            "origin_to_cursor",
            "Origin to 3D Cursor",
            "Put the origin where the 3D cursor is. The shape stays",
            vec![switch(
                "align",
                "Align to Cursor",
                "Turn the origin's axes as the cursor's are",
            )],
            |e, a| {
                let (at, turned_by) = e.state.scene.cursor().unwrap_or_default();
                let axes = a.is("align").then(|| turned(turned_by));
                each(e, a, |e, id| origin_at(e, id, at, axes.as_ref(), a.is("bake_keys")))
            },
        ),
        origin(
            "set_origin",
            "Set Origin...",
            "Put the origin at a point of the world. The shape stays",
            vec![
                three("at", "At", "m", 10.0),
                maybe(Setting {
                    help: "Which way its axes point in the world; as they are when left out".into(),
                    ..three("rotation", "Rotation", "°", 180.0)
                }),
            ],
            |e, a| {
                let axes = a.0.get("rotation").and_then(Value::numbers).map(turned);
                each(e, a, |e, id| {
                    origin_at(e, id, a.three("at"), axes.as_ref(), a.is("bake_keys"))
                })
            },
        ),
        Command {
            words: "3d cursor place",
            inputs: vec![
                three("location", "Location", "m", 10.0),
                three("rotation", "Rotation", "°", 180.0),
            ],
            ..plain(
                "set_cursor",
                "Set 3D Cursor...",
                ("View", 3),
                "Put the 3D cursor somewhere: new objects start there",
                change(|e, a| {
                    let new = [("location", a.three("location")), ("rotation", a.three("rotation"))];
                    let new = Value::Map(new.into_iter().map(|(n, v)| (n.into(), v.into())).collect());
                    if e.state.scene.top("cursor") != Some(&new) {
                        e.scene().set_top("cursor", new);
                    }
                    Ok(())
                }),
            )
        },
    ]
}

/// Along which axes the numbers of a tool go.
pub(super) fn orientation() -> Setting {
    let help = "Global: along the world's axes. Local: each object along its own";
    one_of("orientation", "Orientation", help, &["GLOBAL", "LOCAL"])
}

pub(super) fn bake() -> Setting {
    let help = "Where keys can't simply be moved along, make one for each frame";
    switch("bake_keys", "A Key on Each Frame", help)
}

fn factor(id: &str, name: &str) -> Setting {
    let one = three(id, name, "", 2.0);
    let Kind::Numbers(range) = one.kind else { return one };
    Setting {
        kind: Kind::Numbers(Range {
            usual: None,
            min: -1e6,
            max: 1e6,
            ..range
        }),
        default: [1.0; 3].into(),
        ..one
    }
}

/// Does it with each, or with none: then it says which ones are in the way.
fn each(edit: &mut Edit, args: &Args, run: impl Fn(&mut Edit, &Name) -> Result<()>) -> Result<()> {
    let mut why: Vec<String> = vec![];
    for id in args.objects(&edit.state)? {
        if let Err(e) = run(edit, &id) {
            why.push(format!("{e:#}"));
        }
    }
    match why.len() {
        0 => Ok(()),
        1..=3 => bail!(why.join(". ")),
        more => bail!("{}. And {} more. Nothing was done", why[..2].join(". "), more - 2),
    }
}

/// Without those whose parent, or its parent, is there too: they go along already.
pub(super) fn tops(scene: &Scene, all: Vec<Name>) -> Vec<Name> {
    let set: HashSet<&Name> = all.iter().collect();
    let goes_along = |id: &Name| scene.line(id).iter().skip(1).any(|(n, _)| set.contains(n));
    all.iter().filter(|id| !goes_along(id)).cloned().collect()
}

/// Refuses an object whose place has keys or expressions: its numbers would be back at the next frame.
pub(super) fn free(edit: &Edit, id: &Name) -> Result<()> {
    let driven = edit.driven_place(&edit.bare_object(id)?).join(", ").replace('_', " ");
    ensure!(
        driven.is_empty(),
        "{} has keys or an expression on its {driven}. Take them away first",
        edit.label(id),
    );
    Ok(())
}

/// Puts in an object that is written another way now, and whose shape stands `way` in its own space. Its children stay where they
/// are, and it does too, at every frame.
fn place(edit: &mut Edit, id: &Name, object: Object, way: &Matrix, every: bool) -> Result<()> {
    let children: Vec<Name> = edit.state.scene.children(id).cloned().collect();
    let held = |edit: &Edit| -> Vec<Matrix> {
        let mut places = edit.places(); // one for all of them: the parent is looked at once
        children.iter().map(|c| places.held(c)).collect()
    };
    let before_all = held(edit);
    let ruled = object.constraints().any(|c| !c.muted());
    let before = ruled.then(|| edit.world(id));
    let free = !edit.is_driven(object.all()) || edit.driven_place(&edit.bare_object(id)?).is_empty();
    if free {
        edit.put_object(id, object);
    } else {
        let object = edit.remake(id, &object, way, every)?;
        edit.put_bare_object(id, object);
    }
    if let Some(before) = before
        && !edit.world(id).of(way).same(&before, 1.0)
    {
        let label = edit.label(id);
        edit.say(format!(
            "{label} moved: its constraints stay as they are, and go by its new origin, rotation and scale"
        ));
    }
    if children.is_empty() {
        return Ok(());
    }
    let frame = edit.leads(id);
    for ((child, now), before) in children.iter().zip(held(edit)).zip(before_all) {
        if now.same(&before, 1.0) {
            continue;
        }
        let mut one = edit.object(child)?;
        parents::hold(&mut one, &frame, &before)
            .ok_or_else(|| anyhow!("The scale of {} is zero, and it has children", edit.label(id)))?;
        edit.put_object(child, one);
    }
    Ok(())
}

fn moved(edit: &mut Edit, args: &Args) -> Result<()> {
    let all = args.objects(&edit.state)?;
    move_all(edit, all, args)
}

/// Moves these by what the inputs say.
pub(super) fn move_all(edit: &mut Edit, all: Vec<Name>, args: &Args) -> Result<()> {
    let (by, local) = (args.three("by"), args.text("orientation") == "LOCAL");
    let mut held = 0;
    for id in tops(&edit.state.scene, all) {
        let by = if local { along_own(edit, &id, by) } else { by };
        held += usize::from(shift(edit, &id, by, |t| t)?);
    }
    say_held(edit, held);
    Ok(())
}

/// The axes an object's own numbers go along, in the world.
fn own_axes(edit: &Edit, id: &Name) -> Turn {
    let apart = edit.frame_of(id).apart();
    apart.map_or(Matrix::NONE.turn, |a| a.0)
}

fn along_own(edit: &Edit, id: &Name, by: V3) -> V3 {
    let turn = own_axes(edit, id);
    Matrix { turn, at: [0.0; 3] }.way(by)
}

fn say_held(edit: &mut Edit, held: usize) {
    match held {
        0 => {}
        1 => edit.say("One object is locked, so it stayed or went only part of the way".into()),
        many => edit.say(format!(
            "{many} objects are locked, so they stayed or went only part of the way"
        )),
    }
}

/// Moves an object in the world, after `more` was done to its place. Locks are minded: true when one held it back.
fn shift(edit: &mut Edit, id: &Name, by: V3, more: impl Fn(Transform) -> Transform) -> Result<bool> {
    let mut object = edit.object(id)?;
    let was = object.transform();
    let mut to = more(was);
    if by != [0.0; 3] {
        let held = edit.carried(id);
        let back = held.back().ok_or_else(|| parent_flat(edit, id))?;
        let by = back.way(by);
        to.location = std::array::from_fn(|i| neat(to.location[i] + by[i]));
    }
    let let_go = object.unlocked(&was, to);
    let differs = |a: V3, b: V3| (0..3).any(|i| (a[i] - b[i]).abs() > 1e-9);
    let held = differs(let_go.location, to.location)
        || differs(let_go.scale, to.scale)
        || differs(let_go.rotation.degrees().1, to.rotation.degrees().1);
    object.set_transform(&let_go);
    edit.put_object(id, object);
    Ok(held)
}

fn parent_flat(edit: &Edit, id: &Name) -> anyhow::Error {
    anyhow!("The scale of the parent of {} is zero", edit.label(id))
}

fn less(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] - b[i])
}

fn rotate(edit: &mut Edit, args: &Args) -> Result<()> {
    let (by, about) = (args.three("by"), args.0.get("about").and_then(Value::numbers::<3>));
    let local = args.text("orientation") == "LOCAL";
    let world = turned(by);
    let locked = Cell::new(0);
    for id in tops(&edit.state.scene, args.objects(&edit.state)?) {
        let held = edit.carried(&id);
        let apart = held.apart().ok_or_else(|| parent_flat(edit, &id))?;
        let at = edit.frame_of(&id).at;
        let object = edit.object(&id)?;
        let turn = if local {
            let own = own_axes(edit, &id);
            after(&own, &after(&world, &flipped(&own)))
        } else {
            world
        };
        let turn = Matrix { turn, at: [0.0; 3] };
        let shift_by = about.map_or([0.0; 3], |about| {
            let from = less(at, about);
            less(turn.point(from), from)
        });
        let straight = apart.0 == Matrix::NONE.turn;
        shift(edit, &id, shift_by, |was| {
            let delta = turned(was.delta.rotation);
            let plain = straight && !local && was.delta.rotation == [0.0; 3];
            // as the parent, and what is added on top, see this turn
            let seen = after(&flipped(&apart.0), &after(&turn.turn, &apart.0));
            let own = after(&flipped(&delta), &after(&seen, &delta));
            let rotation = if plain {
                was.rotation.on(by)
            } else {
                was.rotation.with(&after(&own, &was.rotation.turn()))
            };
            let mut to = object.unlocked(&was, Transform { rotation, ..was });
            if to.rotation != rotation {
                locked.set(locked.get() + 1);
            }
            // what is slanted turns along, by as much as the locks let it
            let went = after(
                &delta,
                &after(
                    &after(&to.rotation.turn(), &flipped(&was.rotation.turn())),
                    &flipped(&delta),
                ),
            );
            to.slant = after(&went, &after(&was.slant, &flipped(&went)));
            to
        })?;
    }
    say_held(edit, locked.get());
    Ok(())
}

fn scale(edit: &mut Edit, args: &Args) -> Result<()> {
    let (by, about) = (args.three("by"), args.0.get("about").and_then(Value::numbers::<3>));
    let mut held = 0;
    for id in tops(&edit.state.scene, args.objects(&edit.state)?) {
        let at = edit.frame_of(&id).at;
        let shift_by = about.map_or([0.0; 3], |about| {
            let from = less(at, about);
            std::array::from_fn(|i| from[i] * (by[i] - 1.0))
        });
        held += usize::from(shift(edit, &id, shift_by, |was| Transform {
            scale: std::array::from_fn(|i| neat(was.scale[i] * by[i])),
            ..was
        })?);
    }
    say_held(edit, held);
    Ok(())
}

/// No rotation, written the same way.
fn unturned(rotation: Rotation) -> Rotation {
    match rotation {
        Rotation::Euler(order, _) => Rotation::Euler(order, [0.0; 3]),
        Rotation::Quaternion(_) => Rotation::Quaternion([1.0, 0.0, 0.0, 0.0]),
        Rotation::AxisAngle(_) => Rotation::AxisAngle([0.0, 0.0, 1.0, 0.0]),
    }
}

fn clear_some(edit: &mut Edit, args: &Args, [location, rotation, scale]: [bool; 3]) -> Result<()> {
    for id in args.objects(&edit.state)? {
        let mut object = edit.object(&id)?;
        let was = object.transform();
        let mut to = was;
        if location {
            to.location = [0.0; 3];
        }
        if rotation {
            to.rotation = unturned(was.rotation);
        }
        if scale {
            to.scale = [1.0; 3];
            to.slant = Matrix::NONE.turn;
        }
        let mut to = object.unlocked(&was, to);
        if args.is("deltas") {
            let none = Delta::NONE;
            to.delta = Delta {
                location: if location { none.location } else { was.delta.location },
                rotation: if rotation { none.rotation } else { was.delta.rotation },
                scale: if scale { none.scale } else { was.delta.scale },
            };
        }
        object.set_transform(&to);
        edit.put_object(&id, object);
    }
    Ok(())
}

fn to_deltas(edit: &mut Edit, args: &Args) -> Result<()> {
    let what = args.text("what");
    let takes = |one: &str| what == "ALL" || what == one;
    let every = args.is("bake_keys");
    each(edit, args, |edit, id| {
        let mut object = edit.object(id)?;
        let mut to = object.transform();
        if takes("LOCATION") {
            to.delta.location = std::array::from_fn(|i| neat(to.delta.location[i] + to.location[i]));
            to.location = [0.0; 3];
        }
        if takes("ROTATION") {
            let whole = after(&turned(to.delta.rotation), &to.rotation.turn());
            to.delta.rotation = degrees(&whole, to.rotation.degrees().1);
            to.rotation = unturned(to.rotation);
        }
        if takes("SCALE") {
            to.delta.scale = std::array::from_fn(|i| neat(to.delta.scale[i] * to.scale[i]));
            to.scale = [1.0; 3];
        }
        object.set_transform(&to);
        place(edit, id, object, &Matrix::NONE, every)
    })
}

/// About X, then Y, then Z, as near to these as can be.
pub(super) fn degrees(turn: &Turn, near: V3) -> V3 {
    Rotation::Euler(Order::XYZ, near).with(turn).degrees().1
}

/// The middle of the box around a shape, in the shape's own space.
fn middle(edit: &Edit, id: &Name) -> Result<V3> {
    let (label, object) = (edit.label(id), edit.object(id)?);
    let node = object.node().ok_or_else(|| anyhow!("{label} has no shape"))?;
    let (low, high) = edit.state.scene.bounds(node).ok_or_else(|| {
        anyhow!(
            "The box around {label} isn't known before its shape is worked out. Use Origin to Center of Mass (Volume)"
        )
    })?;
    Ok(std::array::from_fn(|i| neat((low[i] + high[i]) / 2.0)))
}

/// Puts the origin at this point of the shape, with its axes turned so. Nothing moves.
pub(super) fn set_origin(edit: &mut Edit, id: &Name, origin: V3, axes: V3, every: bool) -> Result<()> {
    let mut object = edit.object(id)?;
    let was = object.transform();
    if (was.origin, was.origin_rotation) == (origin, axes) {
        return Ok(());
    }
    let whole = was.frame().of(&was.from_shape());
    let mut to = Transform {
        origin,
        origin_rotation: axes,
        ..was
    };
    if axes == was.origin_rotation {
        let at = less(whole.point(origin), was.delta.location);
        to.location = at.map(neat);
    } else {
        let back = to
            .from_shape()
            .back()
            .ok_or_else(|| anyhow!("Those axes can't be used"))?;
        to = to
            .at(&whole.of(&back))
            .ok_or_else(|| anyhow!("The scale of {} is zero, so its axes can't be turned", edit.label(id)))?;
    }
    object.set_transform(&to);
    place(edit, id, object, &Matrix::NONE, every)
}

/// The same for a point and axes of the world.
fn origin_at(edit: &mut Edit, id: &Name, at: V3, axes: Option<&Turn>, every: bool) -> Result<()> {
    let was = edit.object(id)?.transform();
    let world = edit.world(id);
    let back = world.back();
    let back = back.ok_or_else(|| {
        anyhow!(
            "The scale of {} is zero, so points can't be found on it",
            edit.label(id)
        )
    })?;
    let turn = axes.and_then(|axes| {
        let seen = Matrix {
            turn: after(&back.turn, axes),
            at: [0.0; 3],
        };
        Some(degrees(&seen.apart()?.0, was.origin_rotation))
    });
    set_origin(
        edit,
        id,
        back.point(at).map(neat),
        turn.unwrap_or(was.origin_rotation),
        every,
    )
}

fn geometry_to_origin(edit: &mut Edit, args: &Args) -> Result<()> {
    let mut also = 0;
    let all = args.objects(&edit.state)?;
    let mut done = HashSet::new();
    for id in &all {
        let object = edit.object(id)?;
        let label = edit.label(id);
        let node = object.node().cloned().ok_or_else(|| anyhow!("{label} has no shape"))?;
        if !done.insert(node.clone()) {
            continue; // it moved with another object of the same shape
        }
        let (origin, middle) = (object.transform().origin, middle(edit, id)?);
        let users: Vec<Name> = edit.state.scene.objects_of(&node).cloned().collect();
        also += users.iter().filter(|u| !all.contains(u)).count();
        let out = carries(edit, &node)?;
        let (new, _) = put_shape(edit, &node, &out, &Matrix::moved(less(origin, middle)), &label)?;
        done.insert(new.clone());
        for user in users {
            let mut one = edit.object(&user)?;
            one.set("node", Value::Text(new.clone()));
            edit.put_object(&user, one);
        }
    }
    if also > 0 {
        edit.say(format!("{also} more with the same shape changed too"));
    }
    Ok(())
}

/// The output of a node that gives a shape: a solid, or points and faces.
fn carries(edit: &Edit, node: &Name) -> Result<Name> {
    let kind = edit.state.scene.kind(&edit.node(node)?);
    let shape = |o: &&Socket| ["field", "geometry"].contains(&&*o.carries);
    let out = kind.and_then(|k| k.outputs.iter().find(shape));
    out.map(|o| o.id.clone())
        .ok_or_else(|| anyhow!("Orrastra can't change this kind of shape yet"))
}

fn apply_some(edit: &mut Edit, args: &Args, what: [bool; 3]) -> Result<()> {
    let (own, every) = (args.is("single_user"), args.is("bake_keys"));
    each(edit, args, |edit, id| {
        if own {
            super::objects::single(edit, std::slice::from_ref(id))?;
        }
        apply(edit, id, what, every)
    })
}

/// Takes parts of an object's place into its shape. Nothing moves.
fn apply(edit: &mut Edit, id: &Name, [location, rotation, scale]: [bool; 3], every: bool) -> Result<()> {
    let label = edit.label(id);
    let mut object = edit.object(id)?;
    let was = object.transform();
    ensure!(
        was.frame().back().is_some(),
        "{label} has a scale of zero. Give it a size first"
    );
    let mut to = was;
    if rotation {
        to.rotation = unturned(was.rotation);
        to.delta.rotation = [0.0; 3];
        to.origin_rotation = [0.0; 3];
    }
    if scale {
        (to.scale, to.delta.scale, to.slant) = ([1.0; 3], [1.0; 3], Matrix::NONE.turn);
    }
    // what the shape has to do now, around the origin, which stays the same point of it
    let around = |t: &Transform| after(&t.frame().turn, &t.from_shape().turn);
    let back = Matrix {
        turn: around(&to),
        at: [0.0; 3],
    }
    .back();
    let back = back.ok_or_else(|| anyhow!("{label} has a scale of zero. Give it a size first"))?;
    let turn = after(&back.turn, &around(&was));
    let there = Matrix { turn, at: was.origin };
    let way = there.of(&Matrix::moved(was.origin.map(|x| 0.0 - x)));
    if !way.same(&Matrix::NONE, 1.0)
        && let Some(node) = object.node().cloned()
    {
        let users = edit.state.scene.objects_of(&node).count();
        ensure!(
            users == 1,
            "{users} objects share the shape of {label}. Use Make Single User first, or Own Copy here"
        );
        let out = carries(edit, &node)?;
        let (node, _) = put_shape(edit, &node, &out, &way, &label)?;
        object.set("node", Value::Text(node));
    }
    if location {
        let whole = to.frame().of(&to.from_shape());
        let back = whole.back().ok_or_else(|| anyhow!("{label} has a scale of zero"))?;
        to.origin = back.at.map(neat);
        (to.location, to.delta.location) = ([0.0; 3], [0.0; 3]);
    }
    object.set_transform(&to);
    place(edit, id, object, &way, every)
}

/// Makes a shape stand another way in its own space: a plain solid by its own numbers, others by one more step. Gives the
/// node that makes it now, and its output.
pub(super) fn put_shape(edit: &mut Edit, node: &Name, out: &Name, way: &Matrix, label: &str) -> Result<(Name, Name)> {
    if way.same(&Matrix::NONE, 1.0) {
        return Ok((node.clone(), out.clone()));
    }
    let whole = edit.node(node)?;
    if edit.state.scene.wires_out(node).next().is_none() && into_solid(edit, node, way)? {
        return Ok((node.clone(), out.clone()));
    }
    let (rotation, scale, shear) = stretch_of(&way.turn).ok_or_else(|| anyhow!("{label} has a scale of zero"))?;
    let straight = shear.iter().all(|x| x.abs() < 1e-9);
    let is_solid = edit
        .state
        .scene
        .kind(&whole)
        .is_some_and(|k| k.outputs.iter().any(|o| o.id == *out && *o.carries == *"field"));
    let (step, size, through) = match is_solid {
        true if straight && even(scale) && scale[0] > 0.0 => ("field_transform", neat(scale[0]).into(), "field"),
        true => ("field_stretch", scale.map(neat).into(), "field"),
        false => ("transform_geometry", scale.map(neat).into(), "geometry"),
    };
    ensure!(
        is_solid || straight,
        "{label} leans in a way its points can't take in yet"
    );
    let [x, y] = whole.at();
    let after = edit.add_node(step, [x + 220.0, y])?;
    edit.set(&after, "translate", way.at.map(neat).into())?;
    edit.set(&after, "rotate", degrees(&rotation, [0.0; 3]).into())?;
    edit.set(&after, "scale", size)?;
    if step == "field_stretch" {
        edit.set(&after, "shear", shear.map(neat).into())?;
    }
    edit.connect(node, out, &after, through)?;
    Ok((after, through.into()))
}

fn even(s: V3) -> bool {
    let size = s[0].abs();
    s.iter().all(|x| (x.abs() - size).abs() <= 1e-9 * size)
}

fn is_straight(slant: &Turn) -> bool {
    let still = Matrix::NONE.turn;
    (0..9).all(|i| (slant[i / 3][i % 3] - still[i / 3][i % 3]).abs() < 1e-9)
}

/// Tries to take it into the numbers of a plain solid. All of them look the same from both sides, so mirroring them is only
/// a matter of where they stand. Numbers with keys, an expression or a wire are left alone: they would be back at the next frame.
fn into_solid(edit: &mut Edit, node: &Name, way: &Matrix) -> Result<bool> {
    let solid = edit.node(node)?;
    if !edit.state.scene.driven(solid.all()).is_empty() || edit.state.scene.wires_in(node).next().is_some() {
        return Ok(false);
    }
    let kind = edit.state.scene.kind(&solid);
    let setting = |name: &str| {
        let own = solid.setting(name).cloned();
        own.or_else(|| Some(kind?.setting(name)?.default.clone()))
    };
    let number = |name: &str| setting(name).as_ref().and_then(Value::number).unwrap_or_default();
    let three = |name: &str| setting(name).as_ref().and_then(Value::numbers::<3>).unwrap_or_default();
    // lengths across, lengths along Z, and those that only an even scale leaves right
    let (across, along, round): (&[&str], &[&str], &[&str]) = match &*solid.kind {
        "field_box" => (&[], &[], &["corner_radius"]),
        "field_cylinder" => (&["radius"], &["height"], &["edge_radius"]),
        "field_cone" => (&["bottom_radius", "top_radius"], &["height"], &[]),
        "field_sphere" => (&[], &[], &["radius"]),
        "field_torus" => (&[], &[], &["major_radius", "minor_radius"]),
        "field_capsule" => (&[], &[], &["length", "radius"]),
        _ => return Ok(false),
    };
    let was = three("rotation");
    let whole = Matrix {
        turn: after(&way.turn, &turned(was)),
        at: [0.0; 3],
    };
    let Some((rotation, scale, slant)) = whole.apart() else {
        return Ok(false);
    };
    let scale = scale.map(f64::abs);
    let fits = is_straight(&slant)
        && (across.is_empty() || (scale[0] - scale[1]).abs() <= 1e-9 * scale[0])
        && (round.iter().all(|name| number(name) == 0.0) || even(scale));
    if !fits {
        return Ok(false);
    }
    for (names, by) in [(across, scale[0]), (along, scale[2]), (round, scale[0])] {
        for name in names {
            edit.set(node, name, neat(number(name) * by).into())?;
        }
    }
    if &*solid.kind == "field_box" {
        let size = three("size");
        let size: V3 = std::array::from_fn(|i| neat(size[i] * scale[i]));
        edit.set(node, "size", size.into())?;
    }
    edit.set(node, "rotation", degrees(&rotation, was).into())?;
    edit.set(node, "center", way.point(three("center")).map(neat).into())?;
    Ok(true)
}
