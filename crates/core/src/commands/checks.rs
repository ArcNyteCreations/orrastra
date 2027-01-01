// SPDX-License-Identifier: GPL-3.0-or-later
//! Has shapes looked through for thin walls, holes and the like. The search itself is [`crate::check`].

use std::sync::Arc;

use anyhow::{Result, bail, ensure};
use orrastra_nodes::{Data, Time, Want, places};
use orrastra_scene::{Kind, Map, Name, Range, Scene, Setting, Value};

use super::{Args, Command, Run, objects, plain, text};
use crate::check::{Checked, Fault, Limits, Report, check};
use crate::python::{
    Host,
    data::{measured, time, waited, worked_out},
};
use crate::{Desk, State, Urgency};

pub(super) fn list() -> Vec<Command> {
    let words = "analyze analysis 3d print toolbox manifold non-manifold watertight open edges holes thin walls slivers flipped normals \
                 loose pieces crumbs intersect overlap collide clearance gap distance";
    vec![
        Command {
            words,
            inputs: inputs(),
            refuses: |s| s.picked.is_empty().then_some("Pick the objects to check first"),
            ..plain(
                "check_shapes",
                "Check Shapes",
                ("Tools", 3),
                "Look for thin walls, slivers, loose pieces, holes and faces that look the wrong way, and for objects that reach into \
                 each other. A click on what is found goes there. With two objects picked it also says how far they are apart",
                Run::Outside(start),
            )
        },
        Command {
            menu: None,
            words,
            inputs: inputs(),
            ..plain(
                "get_faults",
                "Get Faults",
                ("", 0),
                "What Check Shapes finds, as a list: what it is, on which objects, how thick or wide or deep in meters, where, and \
                 the faces it is about for app.select_parts(). Two solids alone also get their gap, which is no fault",
                Run::Data(faults),
            )
        },
    ]
}

fn inputs() -> Vec<Setting> {
    let Limits { wall, sliver } = Limits::default();
    let limit = |id: &str, name: &str, help: &str, usual: f64| Setting {
        kind: Kind::Number(Range {
            min: 0.0,
            max: 1e6,
            usual: Some([0.0, 0.01]),
            step: 0.0001,
            decimals: 5,
            whole: false,
        }),
        unit: "m".into(),
        default: usual.into(),
        ..text(id, name, help)
    };
    vec![
        objects(),
        limit("wall", "Thinnest Wall", "A wall no thicker than this is listed", wall),
        limit(
            "sliver",
            "Narrowest Face",
            "A flat face no wider than this is listed",
            sliver,
        ),
    ]
}

fn limits(args: &Args) -> Limits {
    Limits {
        wall: args.number("wall"),
        sliver: args.number("sliver"),
    }
}

/// The shapes of these objects. Those without one are left out.
fn shapes(
    scene: &Scene,
    ids: Vec<Name>,
    time: Time,
    mut data: impl FnMut(&Name, &Name) -> Result<Option<Data>>,
) -> Result<Vec<Checked>> {
    let mut places = places(scene, time);
    let mut all = vec![];
    for object in ids {
        let label = scene.label(&object).clone();
        let Some(node) = scene.objects().get(&object).and_then(|o| o.node().cloned()) else {
            continue;
        };
        let data = data(&node, &label)?;
        let (Some(data), Some(place)) = (data, places.world(&object)) else {
            continue;
        };
        if matches!(data, Data::Field(_) | Data::Geometry(_)) {
            all.push(Checked {
                object,
                label,
                data,
                place,
            });
        }
    }
    ensure!(!all.is_empty(), "None of these objects has a shape that can be checked");
    Ok(all)
}

/// Beside the window. What it finds is [`Desk::report`] then.
fn start(desk: &Desk, state: &State, args: &Args) -> Result<()> {
    let results = desk.engine().results("view");
    let shapes = shapes(
        &state.scene,
        args.objects(state)?,
        desk.time(&state.scene),
        |node, label| {
            let want = Want {
                node: node.clone(),
                facts: false,
            };
            let known = results.all.get(&want).filter(|known| !known.old);
            let Some(data) = known.and_then(|known| known.data.clone()) else {
                let why = results.wrong.get(node).map(|why| why.to_string());
                bail!(
                    why.unwrap_or_else(|| format!("{label} isn't worked out yet. Show it, and try again in a moment"))
                );
            };
            Ok(data.first().cloned())
        },
    )?;
    let (limits, from) = (limits(args), Arc::new(state.clone()));
    let (engine, nets, to) = (desk.engine().clone(), desk.nets().clone(), desk.clone());
    desk.jobs().start(
        "check",
        "Check Shapes",
        Urgency::Panel,
        move |job| check(shapes, limits, &nets, &engine, from, job),
        move |done| match done {
            Ok(report) => to.put_report(Some(Arc::new(report))),
            Err(why) => to.tell(&format!("{why:#}"), true),
        },
    );
    Ok(())
}

/// The same for a script, which waits for it.
fn faults(desk: &Desk, scene: &Scene, args: &Args, host: &Host) -> Result<Value> {
    let time = time(scene, args);
    let shapes = shapes(scene, measured(args)?, time, |node, label| {
        let want = Want {
            node: node.clone(),
            facts: false,
        };
        worked_out(desk, scene, time, want, label, host).map(Some)
    })?;
    let from = Arc::new(State {
        scene: scene.clone(),
        ..State::default()
    });
    let (limits, engine, nets) = (limits(args), desk.engine().clone(), desk.nets().clone());
    let key = format!("check for {}", host.who());
    let report: Report = waited(desk, host, &key, "Check Shapes", move |job| {
        check(shapes, limits, &nets, &engine, from, job)
    })?;
    let mut said = Map::default();
    said.set("faults", Value::List(report.faults.iter().map(written).collect()));
    said.set(
        "notes",
        Value::List(report.notes.iter().map(|n| n.as_str().into()).collect()),
    );
    Ok(Value::Map(said))
}

fn written(fault: &Fault) -> Value {
    let mut one = Map::default();
    one.set("what", fault.kind.word().into());
    one.set(
        "objects",
        Value::List(fault.objects.iter().cloned().map(Value::Text).collect()),
    );
    if let Some(size) = fault.size {
        one.set("size", size.into());
    }
    one.set("many", (fault.many as f64).into());
    one.set("at", fault.at.into());
    one.set("low", fault.bounds[0].into());
    one.set("high", fault.bounds[1].into());
    if !fault.parts.is_empty() {
        one.set("parts", Value::List(fault.parts.iter().map(|p| p.write()).collect()));
    }
    Value::Map(one)
}
