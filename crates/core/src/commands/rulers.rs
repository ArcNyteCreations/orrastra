// SPDX-License-Identifier: GPL-3.0-or-later
//! Rulers that stay in the scene, and what they say. What a ruler is stands in [`crate::rulers`].

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, ensure};
use orrastra_field::{Shape, Twin};
use orrastra_nodes::{Data, Time, Want, places};
use orrastra_scene::{Map, Name, Scene, Setting, Value};

use super::{Args, Command, Run, find_object, maybe, new, plain, switch, text};
use crate::python::{Host, data::worked_out};
use crate::rulers::{Ruler, Standpoint, Tip, as_written, put_rulers, rulers, to_change};
use crate::{Desk, Edit, State, tools::MEASURE};

const NONE: fn(&State) -> Option<&'static str> = |s| {
    as_written(&s.scene)
        .is_empty()
        .then_some("There are no rulers in this scene. The Measure tool makes them")
};
const TIP: &str = "A part as app.get_parts() gives it, with \"spot\": \"middle\" or \"center\" for that place of it, or a map with \
                   object and at, or three numbers";

pub(super) fn list() -> Vec<Command> {
    let tip = |id: &str, name: &str, help: &str| maybe(text(id, name, &format!("{help}. {TIP}")));
    let tips = || {
        vec![
            tip("start", "Start", "Where it begins"),
            tip(
                "end",
                "End",
                "Where it ends. Left out: the length or the radius of the edge at the start",
            ),
            tip("corner", "Corner", "Makes it an angle, at this place"),
        ]
    };
    let straight = || {
        switch(
            "straight",
            "Place to Place",
            "Straight from one place to the other. Off: between faces and edges the shortest way, square to them",
        )
    };
    let which = |help| maybe(text("rulers", "Rulers", help));
    let ruler = |id, name, help, inputs: Vec<Setting>, run| Command {
        words: "ruler distance length angle dimension size tape",
        inputs,
        ..plain(id, name, ("Tools", 2), help, run)
    };
    vec![
        Command {
            icon: Some("measure"),
            ..ruler(
                "tool_measure",
                "Measure Tool",
                "Click two places, or drag from one to the other: the ruler between them stays and goes along. Click an edge and \
                 press Enter for its own size. With Shift: how thick it is there",
                vec![],
                Run::Window(|l, _| l.tool = Some(MEASURE)),
            )
        },
        Command {
            menu: None,
            ..ruler(
                "add_ruler",
                "Add Ruler",
                "Put a ruler between two places. It stays in the scene, holds on to what it was put on, and is never rendered",
                [tips(), vec![straight(), new()]].concat(),
                Run::Change(add),
            )
        },
        Command {
            menu: None,
            ..ruler(
                "change_ruler",
                "Change Ruler",
                "Put one end of a ruler elsewhere, or bend it into an angle. What is left out stays",
                [
                    vec![text("ruler", "Ruler", "Its id, as app.get_rulers() gives it")],
                    tips(),
                    vec![maybe(straight())],
                ]
                .concat(),
                Run::Change(change),
            )
        },
        Command {
            menu: None,
            ..ruler(
                "set_ruler",
                "Set Ruler",
                "Make a ruler say this. Between two objects the one at the end moves along it. On one object the setting changes that \
                 counts most for what is measured",
                vec![
                    text("ruler", "Ruler", "Its id, as app.get_rulers() gives it"),
                    super::number("value", "Value", "In meters, or degrees", 1.0),
                    super::one_of(
                        "moves",
                        "Moves",
                        "Which end moves, or whose step changes first",
                        &["END", "START"],
                    ),
                ],
                Run::Outside(super::fit::set_ruler),
            )
        },
        Command {
            refuses: NONE,
            ..ruler(
                "remove_rulers",
                "Remove All Rulers",
                "Take the rulers out of the scene",
                vec![which("Their ids, as a list; all when left out")],
                Run::Change(remove),
            )
        },
        Command {
            menu: None,
            ..ruler(
                "get_rulers",
                "Read Rulers",
                "What each ruler says: its kind, the value in meters or degrees, from where to where, and the parts along X, Y \
                 and Z. With why when it lost what it was put on",
                vec![which("Their ids, as a list; all when left out")],
                Run::Data(read_all),
            )
        },
        Command {
            menu: None,
            ..ruler(
                "measure_between",
                "Measure Between",
                "The same for a ruler that isn't there: measures between two parts or places and keeps nothing",
                [tips(), vec![straight()]].concat(),
                Run::Data(read_one),
            )
        },
    ]
}

/// An end as it was given, with the id of its object where a person wrote its name.
fn tip(scene: &State, args: &Args, name: &str) -> Result<Option<Tip>> {
    let Some(value) = args.0.get(name).filter(|v| **v != Value::Null) else {
        return Ok(None);
    };
    let mut tip = Tip::read(value).with_context(|| format!("The {name} can't be read"))?;
    if let Some(object) = &tip.object {
        let id = find_object(scene, object)?;
        if let Some(part) = &mut tip.part {
            part.object = Some(id.clone());
        }
        tip.object = Some(id);
    }
    Ok(Some(tip))
}

fn given(state: &State, args: &Args) -> Result<Ruler> {
    let ruler = Ruler {
        start: tip(state, args, "start")?.context("A ruler needs a start")?,
        end: tip(state, args, "end")?,
        corner: tip(state, args, "corner")?,
        straight: args.is("straight"),
    };
    ensure!(
        ruler.end.is_some() || ruler.corner.is_none(),
        "A ruler with a corner needs an end"
    );
    Ok(ruler)
}

fn put(edit: &mut Edit, all: Map) {
    edit.bytes += Value::Map(all.clone()).added(edit.state.scene.top("rulers"));
    put_rulers(edit.scene(), all);
}

fn add(edit: &mut Edit, args: &Args) -> Result<()> {
    let ruler = given(&edit.state, args)?;
    let mut all = to_change(&edit.state.scene)?;
    let id = edit.id()?;
    ensure!(all.get(&id).is_none(), "{id} is there already");
    all.set(&id, ruler.write(Map::default()));
    put(edit, all);
    Ok(())
}

fn known(all: &Map, id: &str) -> Result<Map> {
    let one = all.map(id).cloned();
    one.ok_or_else(|| anyhow!("There is no ruler {id}. app.get_rulers() gives their ids"))
}

fn change(edit: &mut Edit, args: &Args) -> Result<()> {
    let mut all = to_change(&edit.state.scene)?;
    let id = args.text("ruler");
    let was = known(&all, id)?;
    let mut ruler = Ruler::read(&was)?;
    if let Some(start) = tip(&edit.state, args, "start")? {
        ruler.start = start;
    }
    ruler.end = tip(&edit.state, args, "end")?.or(ruler.end);
    ruler.corner = tip(&edit.state, args, "corner")?.or(ruler.corner);
    if let Some(Value::Bool(straight)) = args.0.get("straight") {
        ruler.straight = *straight;
    }
    ensure!(
        ruler.end.is_some() || ruler.corner.is_none(),
        "A ruler with a corner needs an end"
    );
    let new = ruler.write(was.clone());
    if new != Value::Map(was) {
        all.set(id, new);
        put(edit, all);
    }
    Ok(())
}

fn remove(edit: &mut Edit, args: &Args) -> Result<()> {
    let mut all = to_change(&edit.state.scene)?;
    match args.given("rulers")? {
        None => all = Map::default(),
        Some(ids) => {
            for id in &ids {
                known(&all, id)?;
                all.take(id);
            }
        }
    }
    put(edit, all);
    Ok(())
}

/// The objects that rulers are held against, each worked out once.
struct Objects<'a> {
    desk: &'a Desk,
    scene: &'a Scene,
    time: Time,
    host: &'a Host,
    twins: HashMap<Name, Option<Twin>>,
}

impl Objects<'_> {
    fn says(&mut self, ruler: &Ruler) -> Result<Map> {
        for id in ruler.tips().filter_map(|(_, tip)| tip.part.as_ref()?.object.clone()) {
            if self.twins.contains_key(&id) {
                continue;
            }
            let shape = self.shape(&id)?;
            self.twins.insert(id, shape.map(|shape| Twin::new(&shape)));
        }
        let mut places = places(self.scene, self.time);
        let says = ruler.says(|tip| {
            let on = tip.object.as_ref().and_then(|id| {
                self.scene.objects().get(id)?;
                Some(Standpoint {
                    twin: self.twins.get(id).and_then(Option::as_ref),
                    place: places.world(id)?,
                    origin: places.frame(id)?.at,
                })
            });
            tip.stands(on.as_ref())
        })?;
        Ok(says.value())
    }

    fn shape(&self, id: &Name) -> Result<Option<Arc<Shape>>> {
        let node = self.scene.objects().get(id).and_then(|o| o.node().cloned());
        let Some(node) = node else { return Ok(None) };
        let want = Want { node, facts: false };
        let label = self.scene.label(id);
        Ok(
            match worked_out(self.desk, self.scene, self.time, want, label, self.host)? {
                Data::Field(shape) => Some(shape),
                _ => None,
            },
        )
    }
}

fn objects<'a>(desk: &'a Desk, scene: &'a Scene, args: &Args, host: &'a Host) -> Objects<'a> {
    let first = Time::first(scene);
    Objects {
        desk,
        scene,
        time: Time {
            frame: args.frame().unwrap_or(first.frame),
            ..first
        },
        host,
        twins: HashMap::new(),
    }
}

fn read_all(desk: &Desk, scene: &Scene, args: &Args, host: &Host) -> Result<Value> {
    let all = as_written(scene);
    let ids = args.given("rulers")?;
    for id in ids.iter().flatten() {
        known(&all, id)?;
    }
    let mut objects = objects(desk, scene, args, host);
    let mut said = vec![];
    for (id, ruler) in rulers(scene) {
        if ids.as_ref().is_some_and(|ids| !ids.contains(&id)) {
            continue;
        }
        let mut one = objects.says(&ruler).unwrap_or_else(|why| {
            let mut one = Map::default();
            one.set("why", format!("{why:#}").as_str().into());
            one
        });
        ensure!(!host.stopped(), "Stopped");
        one.set("id", Value::Text(id));
        said.push(Value::Map(one));
    }
    Ok(Value::List(said.into()))
}

fn read_one(desk: &Desk, scene: &Scene, args: &Args, host: &Host) -> Result<Value> {
    let state = State {
        scene: scene.clone(),
        ..State::default()
    };
    let ruler = given(&state, args)?;
    Ok(Value::Map(objects(desk, scene, args, host).says(&ruler)?))
}

/// The objects whose rulers a command looks at: what its answer comes from.
pub(crate) fn looked_at(scene: &Scene, args: &Args) -> Vec<Name> {
    let given = ["start", "end", "corner"].map(|name| args.0.get(name).and_then(|tip| Tip::read(tip).ok()));
    let kept = rulers(scene).into_iter();
    let kept = kept.flat_map(|(_, ruler)| ruler.tips().map(|(_, tip)| tip.clone()).collect::<Vec<_>>());
    let all = given.into_iter().flatten().chain(kept);
    let mut all: Vec<Name> = all.filter_map(|tip| tip.object).collect();
    all.sort_unstable();
    all.dedup();
    all
}
