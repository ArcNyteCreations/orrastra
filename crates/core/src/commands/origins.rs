// SPDX-License-Identifier: GPL-3.0-or-later
//! Origins that need the shape worked out first: a job measures it, and a command of its own then puts the origins there.

use anyhow::{Result, anyhow, bail};
use orrastra_nodes::{Center, Want, balance};
use orrastra_scene::{Name, V3, Value};

use super::{Args, Command, PICKED, Run, objects, places, plain, text};
use crate::{Ask, Desk, Edit, State, Urgency};

pub(super) fn list() -> Vec<Command> {
    let origin = |id, name, help, run| Command {
        words: "pivot center middle weight balance",
        inputs: vec![objects(), places::bake()],
        refuses: PICKED,
        ..plain(id, name, ("Object", 3), help, Run::Outside(run))
    };
    vec![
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

/// Has the middles worked out beside the window, then asks for the origins.
fn measure(desk: &Desk, state: &State, args: &Args, center: Center) -> Result<()> {
    let results = desk.engine().results("view");
    let mut all = vec![];
    for id in args.clone().by_id(state)?.objects(state)? {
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
        all.push((id, label, data));
    }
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
                let (ids, points): (Vec<_>, Vec<_>) =
                    made.into_iter().map(|(id, p)| (Value::Text(id), p.into())).unzip();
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

fn set(edit: &mut Edit, args: &Args) -> Result<()> {
    let all = args.objects(&edit.state)?;
    let points = match args.0.get("points") {
        Some(Value::Text(typed)) => Value::read(&format!("[{typed}]")).ok(),
        given => given.cloned(),
    };
    let points = points.unwrap_or(Value::Bool(false));
    let points = match points.numbers::<3>() {
        Some(one) => Some(vec![one; all.len()]),
        None => points
            .list()
            .and_then(|all| all.iter().map(Value::numbers).collect::<Option<Vec<V3>>>()),
    };
    let points = points.filter(|points| points.len() == all.len());
    let points = points.ok_or_else(|| anyhow!("A point is three numbers, like 0, 0, 1.5"))?;
    for (id, point) in all.iter().zip(points) {
        let axes = edit.object(id)?.transform().origin_rotation;
        places::set_origin(edit, id, point.map(orrastra_scene::neat), axes, args.is("bake_keys"))?;
    }
    Ok(())
}
