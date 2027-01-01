// SPDX-License-Identifier: GPL-3.0-or-later
//! The 3D cursor, the work plane, and putting objects where one of them is.

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_scene::{Map, Matrix, Name, Object, Rotation, Scene, Setting, V3, Value, minus, neat, turned};

use super::places::{shift, tops};
use super::{Args, Command, PICKED, Run, Where, maybe, new, number, objects, one_of, plain, text, three};
use crate::near::meant;
use crate::tools::round_to;
use crate::{Edit, State};

/// What the scene calls the kept work planes.
const KEPT: &str = "planes";

pub(super) fn list() -> Vec<Command> {
    let change = Run::Change;
    let at = || three("location", "Location", "m", 10.0);
    let rotation = || three("rotation", "Rotation", "°", 180.0);
    let step = || Setting {
        id: "grid".into(),
        ..number(
            "",
            "Grid",
            "From one line of the grid to the next, in meters; the view's own grid from the menu",
            1.0,
        )
    };
    let cursor = |id, name, words, help, run| Command {
        words,
        at: Where::View,
        ..plain(id, name, ("Snap", 6), help, change(run))
    };
    let picked = |id, name, help, more: Vec<Setting>, run| Command {
        words: "move put place",
        at: Where::View,
        inputs: [vec![objects()], more].concat(),
        refuses: PICKED,
        long: true,
        ..plain(id, name, ("Snap", 7), help, change(run))
    };
    let plane = |id, name, help, inputs, run| Command {
        words: "construction workplane drawing surface",
        inputs,
        ..plain(id, name, ("Snap", 8), help, change(run))
    };
    let named = |help| text("name", "Name", help);
    vec![
        Command {
            words: "3d cursor place",
            inputs: vec![at(), rotation()],
            ..plain(
                "set_cursor",
                "Set 3D Cursor...",
                ("View", 3),
                "Put the 3D cursor somewhere: new objects start there",
                change(|e, a| {
                    set_stand(e, "cursor", a.three("location"), a.three("rotation"));
                    Ok(())
                }),
            )
        },
        Command {
            keys: &["Shift+C"],
            ..cursor(
                "cursor_to_zero",
                "Cursor to World Origin",
                "3d center reset home",
                "Put the 3D cursor back on the zero point of the world, not turned",
                |e, _| {
                    set_stand(e, "cursor", [0.0; 3], [0.0; 3]);
                    Ok(())
                },
            )
        },
        Command {
            refuses: PICKED,
            ..cursor(
                "cursor_to_selected",
                "Cursor to Selected",
                "3d middle",
                "Put the 3D cursor in the middle of the origins of what is picked",
                |e, _| {
                    let at = middle(e, &e.state.picked.clone()).ok_or_else(|| anyhow!("Nothing is picked"))?;
                    move_cursor(e, at);
                    Ok(())
                },
            )
        },
        Command {
            refuses: ACTIVE,
            ..cursor(
                "cursor_to_active",
                "Cursor to Active",
                "3d",
                "Put the 3D cursor on the origin of the active object",
                |e, _| {
                    let at = active(e)?.at;
                    move_cursor(e, at);
                    Ok(())
                },
            )
        },
        Command {
            inputs: vec![step()],
            ..cursor(
                "cursor_to_grid",
                "Cursor to Grid",
                "3d round",
                "Put the 3D cursor on the nearest crossing of the grid's lines",
                |e, a| {
                    let at = on_grid(e, e.state.scene.cursor().unwrap_or_default().0, a)?;
                    move_cursor(e, at);
                    Ok(())
                },
            )
        },
        picked(
            "selected_to_cursor",
            "Selection to Cursor",
            "Put the origin of each picked object on the 3D cursor",
            vec![],
            |e, a| {
                let to = e.state.scene.cursor().unwrap_or_default().0;
                all_to(e, a, false, |_, _| Ok(to))
            },
        ),
        picked(
            "selected_together",
            "Selection to Cursor, Together",
            "Put the middle of what is picked on the 3D cursor. The objects stay as they are beside each other",
            vec![],
            |e, a| {
                let to = e.state.scene.cursor().unwrap_or_default().0;
                all_to(e, a, true, |_, _| Ok(to))
            },
        ),
        picked(
            "selected_to_active",
            "Selection to Active",
            "Put the origin of each picked object on that of the active one",
            vec![],
            |e, a| {
                let to = active(e)?.at;
                all_to(e, a, false, |_, _| Ok(to))
            },
        ),
        picked(
            "selected_to_grid",
            "Selection to Grid",
            "Put the origin of each picked object on the nearest crossing of the grid's lines",
            vec![step()],
            |e, a| all_to(e, a, false, |e, at| on_grid(e, at, a)),
        ),
        plane(
            "set_work_plane",
            "Set Work Plane...",
            "Lay the work plane somewhere: the grid lies there, free moves stay in it, and new shapes stand on it",
            vec![at(), rotation()],
            |e, a| {
                set_stand(e, "plane", a.three("location"), a.three("rotation"));
                Ok(())
            },
        ),
        Command {
            keys: &["Ctrl+Shift+W"],
            at: Where::View,
            refuses: |s| {
                s.scene
                    .plane()
                    .is_none()
                    .then_some("The work plane is the floor already")
            },
            ..plane(
                "work_plane_to_floor",
                "Work Plane to Floor",
                "The floor is the work plane again",
                vec![],
                |e, _| {
                    e.scene().set_top("plane", Value::Null);
                    Ok(())
                },
            )
        },
        plane(
            "work_plane_to_cursor",
            "Work Plane to Cursor",
            "Lay the work plane where the 3D cursor is, turned as it is",
            vec![],
            |e, _| {
                let (at, rotation) = e.state.scene.cursor().unwrap_or_default();
                set_stand(e, "plane", at, rotation);
                Ok(())
            },
        ),
        Command {
            refuses: ACTIVE,
            ..plane(
                "work_plane_to_active",
                "Work Plane to Active",
                "Lay the work plane through the origin of the active object, turned as that is",
                vec![],
                |e, _| {
                    let frame = active(e)?;
                    let turn = frame.apart().map_or(Matrix::NONE.turn, |a| a.0);
                    set_stand(e, "plane", frame.at, Rotation::of(&turn));
                    Ok(())
                },
            )
        },
        Command {
            refuses: |s| {
                s.scene
                    .plane()
                    .is_none()
                    .then_some("The work plane is the floor, which is always there")
            },
            ..plane(
                "keep_work_plane",
                "Keep Work Plane...",
                "Give the work plane a name, to use it again: as a place to work on, and as axes to move along",
                vec![named("What it is called"), new()],
                |e, a| {
                    let label = super::objects::tidy(a.text("name")).unwrap_or_else(|| "Plane".into());
                    let Some(Value::Map(mut plane)) = e.state.scene.top("plane").cloned() else {
                        return Ok(());
                    };
                    if !matches!(e.state.scene.top(KEPT), None | Some(Value::Map(_) | Value::Null)) {
                        bail!(
                            "The kept work planes of this scene are written in a way this version doesn't know, so they are left as they are"
                        );
                    }
                    let mut all = kept(&e.state);
                    // the same name again is the same plane, in another place
                    let id = match find(&all, &label) {
                        Some(id) => id,
                        None => e.id()?,
                    };
                    plane.set("label", label.as_str().into());
                    all.set(&id, Value::Map(plane));
                    e.scene().set_top(KEPT, Value::Map(all));
                    Ok(())
                },
            )
        },
        Command {
            refuses: KEPT_ONES,
            ..plane(
                "use_work_plane",
                "Use Work Plane...",
                "Work on a plane that was kept",
                vec![named("Its name")],
                |e, a| {
                    let all = kept(&e.state);
                    let id = named_plane(&all, a.text("name"))?;
                    let mut plane = all.map(&id).cloned().unwrap_or_default();
                    plane.take("label");
                    e.scene().set_top("plane", Value::Map(plane));
                    Ok(())
                },
            )
        },
        Command {
            refuses: KEPT_ONES,
            ..plane(
                "forget_work_plane",
                "Forget Work Plane...",
                "Take a kept work plane out of the scene",
                vec![named("Its name")],
                |e, a| {
                    let mut all = kept(&e.state);
                    let id = named_plane(&all, a.text("name"))?;
                    all.take(&id);
                    e.scene().set_top(KEPT, Value::Map(all));
                    Ok(())
                },
            )
        },
    ]
}

const ACTIVE: fn(&State) -> Option<&'static str> = |s| s.active.is_none().then_some("No object is active");
const KEPT_ONES: fn(&State) -> Option<&'static str> =
    |s| (kept(s).iter().next().is_none()).then_some("No work plane is kept in this scene");

/// The kept work planes, by their ids.
fn kept(state: &State) -> Map {
    match state.scene.top(KEPT) {
        Some(Value::Map(all)) => all.clone(),
        _ => Map::default(),
    }
}

/// Their names, for a person to choose from.
pub fn kept_planes(state: &State) -> Vec<Name> {
    let all = kept(state);
    all.iter()
        .filter_map(|(id, _)| all.map(id)?.text("label").cloned())
        .collect()
}

fn find(all: &Map, name: &str) -> Option<Name> {
    let called = |id: &Name| all.map(id).and_then(|p| p.text("label")).is_some_and(|l| **l == *name);
    all.iter()
        .map(|(id, _)| id)
        .find(|id| ***id == *name || called(id))
        .cloned()
}

fn named_plane(all: &Map, name: &str) -> Result<Name> {
    find(all, name).ok_or_else(|| {
        let labels = all.iter().filter_map(|(id, _)| Some(&**all.map(id)?.text("label")?));
        anyhow!("There is no work plane {name}{}", meant(name, labels))
    })
}

/// Puts the cursor or the work plane somewhere, if it is not there already.
fn set_stand(edit: &mut Edit, what: &str, location: V3, rotation: V3) {
    let new = [("location", location), ("rotation", rotation)];
    let new = Value::Map(new.into_iter().map(|(n, v)| (n.into(), v.into())).collect());
    if edit.state.scene.top(what) != Some(&new) {
        edit.scene().set_top(what, new);
    }
}

fn move_cursor(edit: &mut Edit, to: V3) {
    let (_, rotation) = edit.state.scene.cursor().unwrap_or_default();
    set_stand(edit, "cursor", to, rotation);
}

fn active(edit: &Edit) -> Result<Matrix> {
    let id = edit
        .state
        .active
        .as_ref()
        .ok_or_else(|| anyhow!("No object is active"))?;
    Ok(edit.frame_of(id))
}

fn middle(edit: &Edit, all: &[Name]) -> Option<V3> {
    let mut places = edit.places();
    let sum = all
        .iter()
        .filter_map(|id| places.frame(id))
        .fold(([0.0; 3], 0.0), |(sum, many), f| {
            (orrastra_scene::plus(sum, f.at), many + 1.0)
        });
    (sum.1 > 0.0).then(|| sum.0.map(|x| x / sum.1))
}

/// The nearest crossing of the lines of the grid, which lies in the work plane.
fn on_grid(edit: &Edit, at: V3, args: &Args) -> Result<V3> {
    let step = args.0.get("grid").and_then(Value::number).unwrap_or(1.0);
    ensure!(step > 0.0, "The grid needs a size above 0");
    let (zero, rotation) = edit.state.scene.plane().unwrap_or_default();
    let turn = turned(rotation);
    let own = orrastra_scene::way(&orrastra_scene::flipped(&turn), minus(at, zero));
    Ok(Matrix { turn, at: zero }.point(own.map(|x| round_to(x, step))))
}

/// Moves each to where `to` says for its origin, or all as one by where their middle goes.
fn all_to(edit: &mut Edit, args: &Args, as_one: bool, to: impl Fn(&Edit, V3) -> Result<V3>) -> Result<()> {
    let all = tops(&edit.state.scene, args.objects(&edit.state)?);
    let one = match middle(edit, &all).filter(|_| as_one) {
        Some(middle) => Some(minus(to(edit, middle)?, middle)),
        None => None,
    };
    let mut held = 0;
    for id in all {
        let at = edit.frame_of(&id).at;
        let by = match one {
            Some(by) => by,
            None => minus(to(edit, at)?, at),
        };
        held += usize::from(shift(edit, &id, by, |t| t)?);
    }
    super::places::say_held(edit, held);
    Ok(())
}

/// The inputs that say where something new stands, for [`stand_new`].
pub(super) fn standing() -> Vec<Setting> {
    vec![
        maybe(Setting {
            help: "Where it goes. Left out: to the 3D cursor".into(),
            ..three("location", "Location", "m", 5.0)
        }),
        maybe(Setting {
            help: "How it is turned, instead of what Along says".into(),
            ..three("rotation", "Rotation", "°", 180.0)
        }),
        one_of(
            "stands_along",
            "Along",
            "Which axes it stands along: those of the work plane, or of the world when there is none; always the world's; those of the 3D \
             cursor; or facing the view",
            &["PLANE", "WORLD", "CURSOR", "VIEW"],
        ),
        maybe(Setting {
            help: "For VIEW: how the view is turned. From the menu it is the view you are in".into(),
            ..three("view_axes", "View", "°", 180.0)
        }),
    ]
}

/// Puts something new in its place. `low` is how high the lowest point of the shape is, which then lies on that place. With a work plane it
/// stands at the 3D cursor where that lies in the plane, and at the plane's own place where not.
pub(super) fn stand_new(scene: &Scene, object: &mut Object, low: f64, args: &Args) {
    let numbers = |name| args.0.get(name).and_then(Value::numbers::<3>);
    let cursor = scene.cursor().unwrap_or_default();
    let plane = scene.plane().filter(|_| args.text("stands_along") == "PLANE");
    let rotation = numbers("rotation").unwrap_or_else(|| match args.text("stands_along") {
        "CURSOR" => cursor.1,
        "VIEW" => numbers("view_axes").unwrap_or_default(),
        _ => plane.map_or([0.0; 3], |(_, rotation)| rotation),
    });
    let out = turned(rotation).map(|row| row[2]);
    let at = numbers("location").unwrap_or_else(|| match plane {
        Some((zero, _)) => {
            let off = (0..3).map(|i| (cursor.0[i] - zero[i]) * out[i]).sum::<f64>();
            if off.abs() < 1e-6 { cursor.0 } else { zero }
        }
        None => cursor.0,
    });
    let place: V3 = std::array::from_fn(|i| neat(at[i] - out[i] * low));
    object.set("location", place.into());
    if rotation != [0.0; 3] {
        object.set("rotation", rotation.into());
    }
}
