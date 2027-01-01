// SPDX-License-Identifier: GPL-3.0-or-later
//! Where objects are: move, turn, scale, the origin, and Apply. The formula is in `scene/places.rs`.

use std::cell::Cell;
use std::collections::HashSet;

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_nodes::Anchor;
use orrastra_scene::{
    Delta, Kind, Matrix, Name, Object, Order, Range, Rotation, STILL, Scene, Setting, Socket, Transform, Turn, V3,
    Value, after, flipped, neat, onto, plus, share, sized, stretch_of, turned, unit, volume, way,
};

use super::{Args, Command, PICKED, Run, Where, maybe, nearby, new, objects, one_of, parents, plain, switch, three};
use crate::Edit;

pub(super) fn list() -> Vec<Command> {
    let change = Run::Change;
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
            inputs: [
                objects(),
                three("by", "By", "m", 2.0),
                orientation(&["GLOBAL", "LOCAL", "AXES"]),
                axes(),
                facing(),
                base(),
                only_parents(),
            ]
            .into_iter()
            .chain(nearby::settings())
            .collect(),
            keys: &["G"],
            at: Where::View,
            words: "translate location position grab drag",
            refuses: PICKED,
            ..plain("move", "Move", ("Object", 0), "Move what is picked", change(|e, a| leaving(e, a, moved)))
        },
        Command {
            inputs: [
                objects(),
                three("by", "By", "°", 180.0),
                orientation(&["GLOBAL", "LOCAL", "AXES", "GIMBAL"]),
                axes(),
                about(),
                only_places(),
                only_parents(),
            ]
            .into_iter()
            .chain(nearby::settings())
            .collect(),
            keys: &["R"],
            at: Where::View,
            words: "turn spin tilt orientation",
            refuses: PICKED,
            ..plain("rotate", "Rotate", ("Object", 0), "Turn what is picked", change(|e, a| leaving(e, a, rotate)))
        },
        Command {
            inputs: [
                objects(),
                factor("by", "By"),
                Setting {
                    help: "Global: the places go along the world's axes, each size along the object's own. Local: the place goes \
                           along those too. Axes: all along those given as axes, which can slant what is turned"
                        .into(),
                    ..orientation(&["GLOBAL", "LOCAL", "AXES"])
                },
                axes(),
                about(),
                only_places(),
                only_parents(),
            ]
            .into_iter()
            .chain(nearby::settings())
            .collect(),
            keys: &["S"],
            at: Where::View,
            words: "size resize bigger larger smaller mirror",
            refuses: PICKED,
            ..plain(
                "scale",
                "Scale",
                ("Object", 0),
                "Size what is picked. -1 mirrors",
                change(|e, a| leaving(e, a, scale)),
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
                parents::parts(),
                follow(),
            ],
            |e, a| {
                let axes = a.0.get("rotation").and_then(Value::numbers).map(turned);
                let part = parents::last_part(a)?;
                each(e, a, |e, id| {
                    origin_at(e, id, a.three("at"), axes.as_ref(), a.is("bake_keys"))?;
                    if a.is("follow") {
                        tie(e, id, part.as_ref())?;
                    }
                    Ok(())
                })
            },
        ),
    ]
}

/// For the commands that put an origin on a part of a shape.
pub(super) fn follow() -> Setting {
    let help =
        "From then on the origin goes along with that face, edge, point or hole when the steps of the shape change it";
    switch("follow", "Follow", help)
}

/// Has an origin go along with the part it was put on, when that is one of its own shape.
pub(super) fn tie(edit: &mut Edit, id: &Name, part: Option<&Anchor>) -> Result<()> {
    let own = |p: &&Anchor| p.object.as_ref().is_none_or(|o| o == id);
    let part = part.ok_or_else(|| {
        anyhow!("Put the origin on a point, an edge, a face or a hole by a click. It can follow that")
    })?;
    let tied = match Some(part).filter(own) {
        Some(part) => crate::follow::tie_origin(edit, id, part)?,
        None => false,
    };
    if !tied {
        let label = edit.label(id);
        edit.say(format!(
            "The origin of {label} follows nothing: it can only follow a part of its own solid"
        ));
    }
    Ok(())
}

pub(super) fn about() -> Setting {
    let help = "The point it goes about; each one's own origin when left out";
    maybe(Setting {
        help: help.into(),
        ..three("about", "About", "m", 10.0)
    })
}

/// Along which axes the numbers of a tool go.
pub(super) fn orientation(all: &[&str]) -> Setting {
    let help = "Global: along the world's axes. Local: each object along its own. Axes: along those given as axes. Gimbal: the \
                three numbers of its rotation, one by one";
    one_of("orientation", "Orientation", help, all)
}

/// Axes of any kind, as a rotation of the world's.
pub(super) fn axes() -> Setting {
    maybe(Setting {
        help: "How the axes are turned that the numbers go along, for the orientation Axes".into(),
        ..three("axes", "Axes", "°", 180.0)
    })
}

pub(super) fn facing() -> Setting {
    maybe(Setting {
        help: "Turned too, the shortest way, so that the own Z of each points this way in the world".into(),
        ..three("facing", "Facing", "", 1.0)
    })
}

pub(super) fn base() -> Setting {
    maybe(Setting {
        help: "The point it turns about when it is to face a way, as it stood before; its origin when left out".into(),
        ..three("base", "Base", "m", 10.0)
    })
}

/// The axes the numbers go along, the same ones for all objects. None: each its own.
pub(super) fn axes_of(args: &Args) -> Option<Turn> {
    match args.text("orientation") {
        "GLOBAL" => Some(Matrix::NONE.turn),
        "AXES" => Some(
            args.0
                .get("axes")
                .and_then(Value::numbers)
                .map_or(Matrix::NONE.turn, turned),
        ),
        _ => None,
    }
}

pub(super) fn bake() -> Setting {
    let help = "Where keys can't simply be moved along, make one for each frame";
    switch("bake_keys", "A Key on Each Frame", help)
}

pub(super) fn factor(id: &str, name: &str) -> Setting {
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
pub(super) fn each(edit: &mut Edit, args: &Args, run: impl Fn(&mut Edit, &Name) -> Result<()>) -> Result<()> {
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
    for ((child, now), before) in children.iter().zip(held(edit)).zip(before_all) {
        if now.same(&before, 1.0) {
            continue;
        }
        let mut one = edit.object(child)?;
        let frame = edit.leads_child(&one);
        parents::hold(&mut one, &frame, &before)
            .ok_or_else(|| anyhow!("The scale of {} is zero, and it has children", edit.label(id)))?;
        edit.put_object(child, one);
    }
    Ok(())
}

fn only_places() -> Setting {
    let help = "The objects go to where they would, but none turns or changes its size";
    switch("only_places", "Only Places", help)
}

fn only_parents() -> Setting {
    let help = "What hangs on them stays where it is";
    switch("only_parents", "Leave Children", help)
}

/// Does this to what is picked, and leaves its children where they were when asked to.
fn leaving(edit: &mut Edit, args: &Args, run: fn(&mut Edit, &Args) -> Result<()>) -> Result<()> {
    if !args.is("only_parents") {
        return run(edit, args);
    }
    let mut stay = vec![];
    for (id, _) in nearby::taken_along(edit, args)? {
        for child in edit.state.scene.children(&id).cloned().collect::<Vec<_>>() {
            let before = edit.held(&child);
            stay.push((id.clone(), child, before));
        }
    }
    run(edit, args)?;
    for (id, child, before) in stay {
        let mut one = edit.object(&child)?;
        let frame = edit.leads_child(&one);
        parents::hold(&mut one, &frame, &before)
            .ok_or_else(|| anyhow!("The scale of {} is zero, and it has children", edit.label(&id)))?;
        edit.put_object(&child, one);
    }
    Ok(())
}

fn moved(edit: &mut Edit, args: &Args) -> Result<()> {
    let all = nearby::taken_along(edit, args)?;
    move_each(edit, all, args)
}

/// Moves these by what the inputs say.
pub(super) fn move_all(edit: &mut Edit, all: Vec<Name>, args: &Args) -> Result<()> {
    let all = tops(&edit.state.scene, all);
    move_each(edit, all.into_iter().map(|id| (id, 1.0)).collect(), args)
}

/// Each by so much of it.
fn move_each(edit: &mut Edit, all: Vec<(Name, f64)>, args: &Args) -> Result<()> {
    let (by, axes) = (args.three("by"), axes_of(args));
    let numbers = |name| args.0.get(name).and_then(Value::numbers::<3>);
    let (facing, base) = (numbers("facing").and_then(unit), numbers("base"));
    let mut held = 0;
    for (id, much) in all {
        let by = way(&axes.unwrap_or_else(|| own_axes(edit, &id)), by).map(|x| x * much);
        let Some(facing) = facing else {
            held += usize::from(shift(edit, &id, by, |t| t)?);
            continue;
        };
        let (at, own) = (edit.frame_of(&id).at, own_axes(edit, &id));
        let turn = part_of(&onto(own.map(|row| row[2]), facing), much);
        let from = base.map_or([0.0; 3], |base| less(at, base));
        let turned = less(way(&turn, from), from);
        held += usize::from(turn_and_shift(edit, &id, &turn, plus(by, turned))?);
    }
    say_held(edit, held);
    Ok(())
}

/// The axes an object's own numbers go along, in the world.
pub(super) fn own_axes(edit: &Edit, id: &Name) -> Turn {
    let apart = edit.frame_of(id).apart();
    apart.map_or(Matrix::NONE.turn, |a| a.0)
}

pub(super) fn say_held(edit: &mut Edit, held: usize) {
    match held {
        0 => {}
        1 => edit.say("One object is locked, so it stayed or went only part of the way".into()),
        many => edit.say(format!(
            "{many} objects are locked, so they stayed or went only part of the way"
        )),
    }
}

/// Moves an object in the world, after `more` was done to its place. Locks are minded: true when one held it back.
pub(super) fn shift(edit: &mut Edit, id: &Name, by: V3, more: impl Fn(Transform) -> Transform) -> Result<bool> {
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

/// Puts an object's origin and axes where this says, in the world. True when a lock held it back.
pub(super) fn put_at(edit: &mut Edit, id: &Name, frame: &Matrix, near: Transform) -> Result<bool> {
    let back = edit.carried(id).back().ok_or_else(|| parent_flat(edit, id))?;
    let to = near.at(&back.of(frame));
    let to = to.ok_or_else(|| anyhow!("The scale of {} is zero", edit.label(id)))?;
    shift(edit, id, [0.0; 3], |_| to)
}

fn less(a: V3, b: V3) -> V3 {
    std::array::from_fn(|i| a[i] - b[i])
}

fn rotate(edit: &mut Edit, args: &Args) -> Result<()> {
    let (by, about) = (args.three("by"), args.0.get("about").and_then(Value::numbers::<3>));
    let (axes, world) = (axes_of(args), turned(by));
    let mut locked = 0;
    for (id, much) in nearby::taken_along(edit, args)? {
        let at = edit.frame_of(&id).at;
        let (turn, numbers) = match (args.text("orientation"), edit.object(&id)?.transform().rotation) {
            ("GIMBAL", Rotation::Euler(order, degrees)) => {
                let to = Rotation::Euler(order, plus(degrees, by.map(|x| x * much)).map(neat));
                (gimbal(edit, &id, &to)?, Numbers::These(to))
            }
            (orientation, _) => {
                let own = axes.unwrap_or_else(|| own_axes(edit, &id));
                let turn = after(&own, &after(&world, &flipped(&own)));
                let is_world = orientation == "GLOBAL" && much == 1.0;
                (
                    part_of(&turn, much),
                    if is_world { Numbers::On(by) } else { Numbers::Any },
                )
            }
        };
        let shift_by = about.map_or([0.0; 3], |about| {
            let from = less(at, about);
            less(way(&turn, from), from)
        });
        locked += usize::from(match args.is("only_places") {
            true => shift(edit, &id, shift_by, |t| t)?,
            false => turn_by(edit, &id, &turn, numbers, shift_by)?,
        });
    }
    say_held(edit, locked);
    Ok(())
}

/// So much of a turn, which is all of it for what is picked.
fn part_of(turn: &Turn, much: f64) -> Turn {
    if much == 1.0 { *turn } else { share(turn, much) }
}

/// The turn in the world that gives an object this rotation.
fn gimbal(edit: &Edit, id: &Name, to: &Rotation) -> Result<Turn> {
    let was = edit.object(id)?.transform();
    let parent = edit.carried(id).apart().ok_or_else(|| parent_flat(edit, id))?.0;
    let before = after(&parent, &turned(was.delta.rotation));
    let own = after(&to.turn(), &flipped(&was.rotation.turn()));
    Ok(after(&before, &after(&own, &flipped(&before))))
}

/// How a turn is to be written in an object. One place can be said by many numbers.
pub(super) enum Numbers {
    /// The nearest to those it had.
    Any,
    /// With these degrees about the world's axes added, as they were typed where that can be.
    On(V3),
    These(Rotation),
}

/// Turns an object about its origin and moves it, both in the world, its numbers as they come. True when a lock held it back.
pub(super) fn turn_and_shift(edit: &mut Edit, id: &Name, turn: &Turn, by: V3) -> Result<bool> {
    if *turn == STILL {
        return shift(edit, id, by, |t| t);
    }
    turn_by(edit, id, turn, Numbers::Any, by)
}

/// Turns an object about its origin and moves it, both in the world. True when a lock held it back.
pub(super) fn turn_by(edit: &mut Edit, id: &Name, turn: &Turn, numbers: Numbers, by: V3) -> Result<bool> {
    let locked = Cell::new(false);
    let held = edit.carried(id);
    let apart = held.apart().ok_or_else(|| parent_flat(edit, id))?;
    let object = edit.object(id)?;
    let straight = apart.0 == Matrix::NONE.turn;
    let moves = shift(edit, id, by, |was| {
        let delta = turned(was.delta.rotation);
        // as the parent, and what is added on top, see this turn
        let seen = after(&flipped(&apart.0), &after(turn, &apart.0));
        let own = after(&flipped(&delta), &after(&seen, &delta));
        let rotation = match numbers {
            Numbers::These(rotation) => rotation,
            Numbers::On(by) if straight && was.delta.rotation == [0.0; 3] => was.rotation.on(by),
            _ => was.rotation.with(&after(&own, &was.rotation.turn())),
        };
        let mut to = object.unlocked(&was, Transform { rotation, ..was });
        locked.set(to.rotation != rotation);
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
    Ok(moves || locked.get())
}

fn scale(edit: &mut Edit, args: &Args) -> Result<()> {
    let (by, about) = (args.three("by"), args.0.get("about").and_then(Value::numbers::<3>));
    let places = axes_of(args);
    let axes = places.filter(|_| args.text("orientation") != "GLOBAL");
    let mut held = 0;
    for (id, much) in nearby::taken_along(edit, args)? {
        let by = by.map(|x| 1.0 + (x - 1.0) * much);
        let at = edit.frame_of(&id).at;
        let own = places.unwrap_or_else(|| own_axes(edit, &id));
        // along these axes, as the world sees it
        let larger = after(&own, &after(&sized(by), &flipped(&own)));
        let shift_by = about.map_or([0.0; 3], |about| {
            let from = less(at, about);
            match by[0] == by[1] && by[1] == by[2] {
                true => from.map(|x| x * (by[0] - 1.0)),
                false => less(way(&larger, from), from),
            }
        });
        if args.is("only_places") {
            held += usize::from(shift(edit, &id, shift_by, |t| t)?);
            continue;
        }
        let parent = edit.carried(&id);
        let back = parent.back().ok_or_else(|| parent_flat(edit, &id))?;
        held += usize::from(shift(edit, &id, shift_by, |was| {
            let frame = was.frame();
            let other = axes.and_then(|_| {
                let turn = after(&back.turn, &after(&larger, &after(&parent.turn, &frame.turn)));
                was.at(&Matrix { turn, at: frame.at })
            });
            other.unwrap_or_else(|| Transform {
                scale: std::array::from_fn(|i| neat(was.scale[i] * by[i])),
                ..was
            })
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
    let (low, high) = bounds(edit, id)?;
    Ok(std::array::from_fn(|i| neat((low[i] + high[i]) / 2.0)))
}

/// The box around a shape, in the shape's own space.
pub(super) fn bounds(edit: &Edit, id: &Name) -> Result<(V3, V3)> {
    let (label, object) = (edit.label(id), edit.object(id)?);
    let node = object.node().ok_or_else(|| anyhow!("{label} has no shape"))?;
    edit.state.scene.bounds(node).ok_or_else(|| {
        anyhow!(
            "The box around {label} isn't known before its shape is worked out. Use Origin to Center of Mass (Volume)"
        )
    })
}

/// Puts the origin at this point of the shape, with its axes turned so. Nothing moves.
pub(crate) fn set_origin(edit: &mut Edit, id: &Name, origin: V3, axes: V3, every: bool) -> Result<()> {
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
    object.take("origin_part"); // it was put elsewhere by hand
    place(edit, id, object, &Matrix::NONE, every)
}

/// The same for a point and axes of the world.
pub(super) fn origin_at(edit: &mut Edit, id: &Name, at: V3, axes: Option<&Turn>, every: bool) -> Result<()> {
    let was = edit.object(id)?.transform();
    let world = edit.world(id);
    let back = world.back();
    let back = back.ok_or_else(|| {
        anyhow!(
            "The scale of {} is zero, so points can't be found on it",
            edit.label(id)
        )
    })?;
    let turn = axes.and_then(|axes| seen_from(&world, axes, was.origin_rotation));
    let (turn, there) = turn.unwrap_or((was.origin_rotation, true));
    set_origin(edit, id, back.point(at).map(neat), turn, every)?;
    if !there {
        let label = edit.label(id);
        edit.say(only_nearly(&label));
    }
    Ok(())
}

/// How the axes of an origin are turned in the space of a shape that stands so, for them to point along these in the world, and whether they
/// then do: where uneven sizes meet a turned parent, some ways can't be reached. None when the shape is flat.
pub(super) fn seen_from(world: &Matrix, axes: &Turn, near: V3) -> Option<(V3, bool)> {
    let of = |turn: Turn| Matrix { turn, at: [0.0; 3] }.apart().map(|a| a.0);
    let mirrored = volume(&world.turn) < 0.0;
    // from what is seen to what is meant, and how much that is
    let off = |turn: &Turn| -> Option<(Turn, f64)> {
        let mut off = after(&flipped(&of(after(&world.turn, turn))?), axes);
        let much = (0..9).map(|i| (off[i / 3][i % 3] - STILL[i / 3][i % 3]).abs()).sum();
        if mirrored {
            // the X axis is the one that shows it, see `Matrix::apart`
            for (r, c) in [(0, 1), (0, 2), (1, 0), (2, 0)] {
                off[r][c] = -off[r][c];
            }
        }
        Some((off, much))
    };
    let mut turn = of(after(&world.back()?.turn, axes))?;
    let (mut way, mut much) = off(&turn)?;
    // Uneven sizes bend a right angle, so what is seen isn't at once what was meant. A whole step can go too far, then less is taken.
    let mut step = 1.0;
    for _ in 0..400 {
        if much < 1e-13 || step < 1e-9 {
            break;
        }
        let part = std::array::from_fn(|r| std::array::from_fn(|c| STILL[r][c] + step * (way[r][c] - STILL[r][c])));
        let next = of(after(&turn, &part)).and_then(|next| Some((next, off(&next)?)));
        match next.filter(|(_, (_, now))| *now < much) {
            Some((next, now)) => {
                (turn, (way, much)) = (next, now);
                step = f64::min(1.0, 1.5 * step);
            }
            None => step /= 2.0,
        }
    }
    Some((degrees(&turn, near), much < 1e-4))
}

/// For one whose axes stand only near to where they were wanted.
pub(super) fn only_nearly(label: &str) -> String {
    format!(
        "The uneven sizes of {label} and its parents bend its axes, so they point only nearly there. Apply Scale first"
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
        let way = Matrix::moved(less(origin, middle));
        let (new, _) = put_shape(edit, &node, &out, &way, &label)?;
        done.insert(new.clone());
        for user in users {
            let mut one = edit.object(&user)?;
            one.set("node", Value::Text(new.clone()));
            edit.put_object(&user, one);
            crate::rulers::go_over(edit, &user, &user, &way);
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
        crate::rulers::go_over(edit, id, id, &way);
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
    if edit.state.scene.wires_out(node).next().is_none() && into_solid(edit, node, way)? {
        return Ok((node.clone(), out.clone()));
    }
    put_step(edit, node, out, way, label)
}

/// The same by one more step, for any shape: what hangs on its faces has its places in the numbers that the shape has now.
pub(super) fn put_step(edit: &mut Edit, node: &Name, out: &Name, way: &Matrix, label: &str) -> Result<(Name, Name)> {
    if way.same(&Matrix::NONE, 1.0) {
        return Ok((node.clone(), out.clone()));
    }
    let whole = edit.node(node)?;
    let (rotation, scale, shear) = stretch_of(&way.turn).ok_or_else(|| anyhow!("{label} has a scale of zero"))?;
    let straight = shear.iter().all(|x| x.abs() < 1e-9);
    let is_solid = edit
        .state
        .scene
        .kind(&whole)
        .is_some_and(|k| k.outputs.iter().any(|o| o.id == *out && *o.carries == *"field"));
    let (step, size, through) = match is_solid {
        true if straight && even(scale) && scale.iter().all(|x| *x > 0.0) => {
            ("field_transform", neat(scale[0]).into(), "field")
        }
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
    let signed = scale;
    // the solid looks the same from both sides, but where its middle lies from its axes does not
    let off = three("off");
    let off: V3 = std::array::from_fn(|i| neat(off[i] * scale[i]));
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
    if off != [0.0; 3] {
        edit.set(node, "off", off.into())?;
    }
    edit.set(node, "rotation", degrees(&rotation, was).into())?;
    edit.set(node, "center", way.point(three("center")).map(neat).into())?;
    crate::rulers::resized(edit, node, signed);
    Ok(true)
}
