// SPDX-License-Identifier: GPL-3.0-or-later
//! Origins: moved by hand while the shape stays, put on a side of the box or on what is picked. Where that takes the shape itself, a
//! job works it out, and a command of its own then puts the origins there.

use std::collections::BTreeMap;
use std::sync::Arc;

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_field::{HandleKind, Shape, Standing, Twin};
use orrastra_nodes::{Anchor, Center, Data, Want, balance};
use orrastra_scene::{Matrix, Name, STILL, Setting, Turn, V3, Value, flipped, minus, neat, plus, unit};

use super::{Args, Command, PICKED, Run, maybe, objects, one_of, places, plain, text, three};
use crate::python::lacks;
use crate::{Ask, Desk, Edit, State, Urgency};

const SIDES: [&str; 3] = ["LOW", "MIDDLE", "HIGH"];

pub(super) fn list() -> Vec<Command> {
    let origin = |id, name, help, run| Command {
        words: "pivot center middle weight balance",
        inputs: vec![objects(), places::bake()],
        refuses: PICKED,
        ..plain(id, name, ("Object", 3), help, Run::Outside(run))
    };
    let side = |id: &str, name: &str, usual: &str, low: &str, high: &str| {
        let help = format!("Low: {low}. High: {high}");
        Setting {
            default: usual.into(),
            ..one_of(id, name, &help, &SIDES)
        }
    };
    let by_hand = |id, name, help, inputs: Vec<Setting>, run| Command {
        words: "pivot gizmo handle only",
        inputs: [vec![objects()], inputs, vec![places::bake()]].concat(),
        refuses: PICKED,
        ..plain(id, name, ("Object", 3), help, Run::Change(run))
    };
    let along = || places::orientation(&["GLOBAL", "LOCAL", "AXES"]);
    vec![
        by_hand(
            "move_origin",
            "Move Origin",
            "Move only the origin. The shape and all that hangs on the object stay",
            vec![
                three("by", "By", "m", 2.0),
                along(),
                places::axes(),
                places::facing(),
                places::base(),
            ],
            move_origins,
        ),
        by_hand(
            "rotate_origin",
            "Rotate Origin",
            "Turn only the axes of the origin. The shape and all that hangs on the object stay",
            vec![three("by", "By", "°", 180.0), along(), places::axes(), places::about()],
            turn_origins,
        ),
        Command {
            words: "pivot base floor top corner minimum maximum box",
            inputs: vec![
                objects(),
                side("x", "X", "MIDDLE", "left", "right"),
                side("y", "Y", "MIDDLE", "front", "back"),
                side("z", "Z", "LOW", "bottom", "top"),
                places::bake(),
            ],
            refuses: PICKED,
            long: true,
            ..plain(
                "origin_to_side",
                "Origin to Bottom or Side",
                ("Object", 3),
                "Put the origin in the middle of the bottom of the box around the shape, or on another side or corner of it. The shape stays",
                Run::Change(|e, a| {
                    places::each(e, a, |e, id| {
                        let (low, high) = places::bounds(e, id)?;
                        let at = [0, 1, 2].map(|i| match a.text(["x", "y", "z"][i]) {
                            "LOW" => low[i],
                            "HIGH" => high[i],
                            _ => (low[i] + high[i]) / 2.0,
                        });
                        let axes = e.object(id)?.transform().origin_rotation;
                        places::set_origin(e, id, at.map(neat), axes, a.is("bake_keys"))
                    })
                }),
            )
        },
        Command {
            words: "pivot vertex point edge face hole component center",
            inputs: vec![
                Setting {
                    help: "Points, edges and faces, as app.get_parts() gives them; those that are picked when left out"
                        .into(),
                    ..maybe(text("parts", "Parts", ""))
                },
                places::follow(),
                places::bake(),
            ],
            refuses: |s| {
                s.parts
                    .is_empty()
                    .then_some("Pick a point, an edge or a face with the Shape tool first")
            },
            ..plain(
                "origin_to_picked",
                "Origin to What Is Picked",
                ("Object", 3),
                "Put the origin on the picked point, edge or face: Z goes out of a face, X along an edge, and in a hole or on a round edge it \
                 is in the center with Z along the axis. Of several their middle. The shape stays",
                Run::Outside(to_picked),
            )
        },
        Command {
            words: "bake temporary",
            inputs: vec![
                objects(),
                maybe(Setting {
                    help: "Where that is; the window knows it when left out".into(),
                    ..three("pivot", "Pivot", "m", 10.0)
                }),
                places::bake(),
            ],
            refuses: PICKED,
            long: true,
            ..plain(
                "origin_to_pivot",
                "Origin to Pivot",
                ("Object", 3),
                "Put the origin where tools turn and scale about now. The shape stays",
                Run::Change(|e, a| {
                    let pivot = a.0.get("pivot").and_then(Value::numbers::<3>);
                    let pivot = pivot.ok_or_else(|| anyhow!("Say where the pivot is, as three numbers"))?;
                    places::each(e, a, |e, id| places::origin_at(e, id, pivot, None, a.is("bake_keys")))
                }),
            )
        },
        Command {
            words: "pivot undo clear original",
            inputs: vec![objects(), places::bake()],
            refuses: PICKED,
            long: true,
            ..plain(
                "reset_origin",
                "Reset Origin",
                ("Object", 3),
                "Put the origin and its axes back where they were when the shape was made or imported. The shape stays",
                Run::Change(|e, a| {
                    places::each(e, a, |e, id| {
                        places::set_origin(e, id, [0.0; 3], [0.0; 3], a.is("bake_keys"))
                    })
                }),
            )
        },
        origin(
            "origin_to_volume",
            "Origin to Center of Mass (Volume)",
            "Put the origin where the shape balances when it is solid. The shape stays",
            |d, s, a| measure(d, s, a, Center::Volume),
        ),
        origin(
            "origin_to_surface",
            "Origin to Center of Mass (Surface)",
            "Put the origin where the shape balances when it is only a skin. The shape stays",
            |d, s, a| measure(d, s, a, Center::Surface),
        ),
        origin(
            "origin_to_median",
            "Origin to Median Point",
            "Put the origin at the average of the points. The shape stays",
            |d, s, a| measure(d, s, a, Center::Median),
        ),
        Command {
            inputs: vec![
                objects(),
                text(
                    "points",
                    "Point",
                    "Three numbers in the shape's own space, like 0, 0, 1.5, or a list with a point for each object",
                ),
                maybe(text(
                    "rotations",
                    "Rotations",
                    "How the axes are turned in the shape's own space, written like the points; as they are when left out",
                )),
                maybe(Setting {
                    help:
                        "For each object the part of its shape that the origin can follow, as app.get_parts() gives it"
                            .into(),
                    ..text("parts", "Parts", "")
                }),
                places::follow(),
                places::bake(),
            ],
            ..plain(
                "set_origins",
                "Origin to a Point",
                ("Object", 3),
                "Put the origin at a point that you type. The shape stays",
                Run::Change(set),
            )
        },
    ]
}

/// An object, its name on screen and what it shows.
pub(super) type Shown = (Name, Name, Arc<[Data]>);

/// What each of these shows now.
pub(super) fn shown(desk: &Desk, state: &State, objects: Vec<Name>) -> Result<Vec<Shown>> {
    let results = desk.engine().results("view");
    let one = |id: Name| {
        let label = state.scene.label(&id).clone();
        let object = state.scene.objects().get(&id);
        let object = object.ok_or_else(|| anyhow!("There is no object {id}"))?;
        let node = object.node().ok_or_else(|| anyhow!("{label} has no shape"))?;
        let want = Want {
            node: node.clone(),
            facts: false,
        };
        let known = results.all.get(&want).filter(|known| !known.old);
        let Some(data) = known.and_then(|known| known.data.clone()) else {
            let why = results.wrong.get(node).map(|why| why.to_string());
            bail!(why.unwrap_or_else(|| format!("{label} isn't worked out yet. Show it, and try again in a moment")));
        };
        let outcome = &results.all[&want];
        ensure!(
            outcome.without.is_empty(),
            "{}",
            lacks(&state.scene, &results, outcome, &label)
        );
        Ok((id, label, data))
    };
    objects.into_iter().map(one).collect()
}

/// Whether an object was not deleted while something was worked out for it.
fn is_there(desk: &Desk, id: &Name) -> bool {
    desk.now().scene.objects().get(id).is_some()
}

/// Has the middles worked out beside the window, then asks for the origins.
fn measure(desk: &Desk, state: &State, args: &Args, center: Center) -> Result<()> {
    let all = shown(desk, state, args.clone().by_id(state)?.objects(state)?)?;
    let bake = Value::Bool(args.is("bake_keys"));
    let (to, engine, scene) = (desk.clone(), desk.engine().clone(), state.scene.clone());
    desk.jobs().start(
        "origins",
        "Center of Mass",
        Urgency::Hand,
        move |job| {
            let bench = engine.bench(job);
            let middles = all.into_iter().map(|(id, label, data)| -> Result<(Name, V3)> {
                let data = data.first().ok_or_else(|| anyhow!("{label} has no shape"))?;
                // steel in it pulls more than wood
                let object = scene.objects().get(&id).filter(|_| center == Center::Volume);
                let heavy = object.map_or(Ok(None), |object| balance(&scene, object, data, &bench));
                let middle = heavy.and_then(|heavy| heavy.map_or_else(|| center.of(data, &bench), Ok));
                Ok((id, middle.map_err(|why| anyhow!("{label} has no such middle: {why}"))?))
            });
            middles.collect::<Result<Vec<_>>>()
        },
        move |made| match made {
            Ok(made) => {
                let made = made.into_iter().filter(|(id, _)| is_there(&to, id));
                let (ids, points): (Vec<_>, Vec<_>) = made.map(|(id, p)| (Value::Text(id), p.into())).unzip();
                if ids.is_empty() {
                    return;
                }
                let list = |all: Vec<Value>| Value::List(all.into());
                to.ask(Ask {
                    id: "set_origins".into(),
                    args: [("objects", list(ids)), ("points", list(points)), ("bake_keys", bake)]
                        .map(|(name, value)| (name.into(), value))
                        .into_iter()
                        .collect(),
                    drag: None,
                });
            }
            Err(why) => to.tell(&format!("{why:#}"), true),
        },
    );
    Ok(())
}

/// One [`V3`] for each object, or the same for all. None when that is not what was given.
fn threes(given: Option<&Value>, many: usize) -> Option<Vec<V3>> {
    let given = match given? {
        Value::Text(typed) => Value::read(&format!("[{typed}]")).ok()?,
        given => given.clone(),
    };
    let all = match given.numbers::<3>() {
        Some(one) => vec![one; many],
        None => given.list()?.iter().map(Value::numbers).collect::<Option<_>>()?,
    };
    (all.len() == many).then_some(all)
}

fn set(edit: &mut Edit, args: &Args) -> Result<()> {
    let all = args.objects(&edit.state)?;
    let points = threes(args.0.get("points"), all.len());
    let points = points.ok_or_else(|| anyhow!("A point is three numbers, like 0, 0, 1.5"))?;
    let turns = match args.0.get("rotations") {
        None | Some(Value::Null) => None,
        given => Some(
            threes(given, all.len()).ok_or_else(|| anyhow!("A rotation is three numbers in degrees, like 0, 0, 90"))?,
        ),
    };
    for (i, (id, point)) in all.iter().zip(points).enumerate() {
        let axes = match &turns {
            Some(turns) => turns[i].map(neat),
            None => edit.object(id)?.transform().origin_rotation,
        };
        places::set_origin(edit, id, point.map(neat), axes, args.is("bake_keys"))?;
        if args.is("follow") {
            let part = args.0.get("parts").and_then(Value::list).and_then(|all| all.get(i));
            places::tie(edit, id, part.map(Anchor::read).transpose()?.as_ref())?;
        }
    }
    Ok(())
}

fn move_origins(edit: &mut Edit, args: &Args) -> Result<()> {
    let (by, axes) = (args.three("by"), places::axes_of(args));
    let numbers = |name| args.0.get(name).and_then(Value::numbers::<3>);
    let (facing, base) = (numbers("facing").and_then(unit), numbers("base"));
    places::each(edit, args, |edit, id| {
        let (at, own) = (edit.frame_of(id).at, places::own_axes(edit, id));
        let by = orrastra_scene::way(&axes.unwrap_or(own), by);
        let turn = facing.map(|facing| orrastra_scene::onto(own.map(|row| row[2]), facing));
        // what lands is `base`, and the origin turns about it
        let from = base.filter(|_| turn.is_some()).map_or([0.0; 3], |base| minus(at, base));
        let turned = turn.map_or([0.0; 3], |turn| minus(orrastra_scene::way(&turn, from), from));
        let axes = turn.map(|turn| orrastra_scene::after(&turn, &own));
        let to = plus(plus(at, by), turned);
        places::origin_at(edit, id, to, axes.as_ref(), args.is("bake_keys"))
    })
}

fn turn_origins(edit: &mut Edit, args: &Args) -> Result<()> {
    let about = args.0.get("about").and_then(Value::numbers::<3>);
    let (by, axes) = (orrastra_scene::turned(args.three("by")), places::axes_of(args));
    if by == STILL {
        return Ok(());
    }
    places::each(edit, args, |edit, id| {
        let (at, own) = (edit.frame_of(id).at, places::own_axes(edit, id));
        let along = axes.unwrap_or(own);
        let turn = orrastra_scene::after(&along, &orrastra_scene::after(&by, &flipped(&along)));
        let to = about.map_or(at, |about| plus(about, orrastra_scene::way(&turn, minus(at, about))));
        let axes = orrastra_scene::after(&turn, &own);
        places::origin_at(edit, id, to, Some(&axes), args.is("bake_keys"))
    })
}

/// Has it found out beside the window where the picked parts are, then asks for the origins.
fn to_picked(desk: &Desk, state: &State, args: &Args) -> Result<()> {
    let parts: Vec<Anchor> = match args.0.get("parts") {
        None | Some(Value::Null) => state.parts.to_vec(),
        Some(Value::List(all)) => all.iter().map(Anchor::read).collect::<Result<_>>()?,
        Some(_) => bail!("Parts are a list, as app.get_parts() gives them"),
    };
    let mut by_object: BTreeMap<Name, Vec<Anchor>> = BTreeMap::new();
    for part in parts {
        let object = part
            .object
            .as_ref()
            .ok_or_else(|| anyhow!("A part says which object it is on"))?;
        by_object
            .entry(super::find_object(state, object)?)
            .or_default()
            .push(part);
    }
    if by_object.is_empty() {
        bail!("Pick a point, an edge or a face with the Shape tool first");
    }
    let time = args.frame().map_or_else(
        || desk.time(&state.scene),
        |frame| orrastra_nodes::Time {
            frame,
            ..orrastra_nodes::Time::first(&state.scene)
        },
    );
    let mut places = orrastra_nodes::places(&state.scene, time);
    let all = shown(desk, state, by_object.keys().cloned().collect())?;
    let all = all.into_iter().map(|(id, label, data)| {
        let Some(Data::Field(shape)) = data.first() else {
            bail!("{label} has no points, edges and faces to go by. Only solids have them so far");
        };
        let world = places.world(&id).unwrap_or(Matrix::NONE);
        let near = state
            .scene
            .objects()
            .get(&id)
            .map_or([0.0; 3], |o| o.transform().origin_rotation);
        Ok((by_object[&id].clone(), id, label, shape.clone(), world, near))
    });
    let all = all.collect::<Result<Vec<_>>>()?;
    let (bake, follow) = (Value::Bool(args.is("bake_keys")), Value::Bool(args.is("follow")));
    let (to, frame) = (desk.clone(), time.frame);
    desk.jobs().start(
        "origins",
        "Origin to What Is Picked",
        Urgency::Hand,
        move |job| {
            let one = |(parts, id, label, shape, world, near): (Vec<Anchor>, Name, Name, Arc<Shape>, Matrix, V3)| {
                job.check()?;
                let (at, axes) = middle_of(&shape, &parts, &world)
                    .ok_or_else(|| anyhow!("What was picked on {label} is no longer there, so its origin stayed"))?;
                let axes = axes.and_then(|axes| places::seen_from(&world, &axes, near));
                let (axes, there) = axes.unwrap_or((near, true));
                let part = parts.last().map_or(Value::Null, Anchor::write);
                Ok((id, at, axes, there, part))
            };
            all.into_iter().map(one).collect::<Result<Vec<_>>>()
        },
        move |made| match made {
            Ok(mut made) => {
                made.retain(|m| is_there(&to, &m.0));
                if made.is_empty() {
                    return;
                }
                let now = to.now();
                for (id, ..) in made.iter().filter(|m| !m.3) {
                    to.note(&places::only_nearly(now.scene.label(id)));
                }
                let list = |all: Vec<Value>| Value::List(all.into());
                let args = [
                    ("objects", list(made.iter().map(|m| Value::Text(m.0.clone())).collect())),
                    ("points", list(made.iter().map(|m| m.1.into()).collect())),
                    ("rotations", list(made.iter().map(|m| m.2.into()).collect())),
                    ("parts", list(made.iter().map(|m| m.4.clone()).collect())),
                    ("follow", follow),
                    ("bake_keys", bake),
                    ("frame", frame.into()),
                ];
                to.ask(Ask {
                    id: "set_origins".into(),
                    args: args.into_iter().map(|(name, value)| (name.into(), value)).collect(),
                    drag: None,
                });
            }
            Err(why) => to.tell(&format!("{why:#}"), true),
        },
    );
    Ok(())
}

/// The middle of these parts of a shape, in its own space, and the axes a single one of them gives, in the world. None when one is gone.
fn middle_of(shape: &Arc<Shape>, parts: &[Anchor], world: &Matrix) -> Option<(V3, Option<Turn>)> {
    let twin = Twin::new(shape);
    let all: Option<Vec<_>> = parts.iter().map(|part| place_of(&twin, part, world)).collect();
    let all = all?;
    let sum = all.iter().fold([0.0; 3], |sum, (at, _)| plus(sum, *at));
    let axes = all.first().filter(|_| all.len() == 1).and_then(|(_, axes)| *axes);
    Some((sum.map(|x| x / all.len() as f64), axes))
}

fn place_of(twin: &Twin, part: &Anchor, world: &Matrix) -> Option<(V3, Option<Turn>)> {
    let is = match twin.stands(&part.handle, part.on, part.rest) {
        Standing::Here(is) => *is,
        Standing::Several(all) => {
            let far = |at: V3| minus(at, part.at).iter().map(|x| x * x).sum::<f64>();
            all.into_iter().min_by(|a, b| far(a.at).total_cmp(&far(b.at)))?
        }
        Standing::Covered(_) | Standing::Gone(_) => return None,
    };
    // the way out of a face stays square to it when the object is sized unevenly
    let square = flipped(&world.back()?.turn);
    let out = is.out.iter().fold([0.0; 3], |sum, n| plus(sum, *n));
    let out = unit(orrastra_scene::way(&square, out));
    let stands = |z: Option<V3>, x: Option<V3>| orrastra_scene::standing(z?, x);
    Some(match part.handle.kind {
        HandleKind::Point => (is.at, None),
        HandleKind::Edge => {
            let course = twin.course(&is);
            match course.center.zip(course.arms()) {
                Some((center, arms)) => {
                    // toward the open side, as the faces beside it look
                    let [a, b] = arms.map(|arm| world.way(arm));
                    let axis = orrastra_scene::across(a, b);
                    let up = out.is_none_or(|out| orrastra_scene::dot(out, axis) >= 0.0);
                    (center, stands(Some(if up { axis } else { axis.map(|x| -x) }), Some(a)))
                }
                None => {
                    let along = course.ends.map(|[a, b]| world.way(minus(b, a)));
                    (course.middle.unwrap_or(is.at), stands(out, along))
                }
            }
        }
        HandleKind::Face => match twin.axis(&is) {
            Some([center, axis]) => (center, stands(Some(world.way(axis)), None)),
            None => {
                let dot = orrastra_scene::dot;
                let lies = |v: &V3| dot(*v, is.out[0]).abs() < 0.5 * dot(*v, *v).sqrt();
                let along = is.axes.into_iter().find(lies).map(|v| world.way(v));
                (twin.middle(&is).unwrap_or(is.at), stands(out, along))
            }
        },
    })
}
