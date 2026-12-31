// SPDX-License-Identifier: GPL-3.0-or-later
//! Works out where dropped objects come to rest, for the window and for scripts, with or without a window.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_core::{Desk, Falling, Urgency};
use orrastra_nodes::places;
use orrastra_scene::{Matrix, Name, V3, Value, plus, turned, unit};
use orrastra_view::{Fall, Faller, Parts, Surfaces, Toward};

use crate::worked_out::{Called, Patient};

/// How long shapes may take that are not worked out yet.
const PATIENCE: Duration = Duration::from_secs(60);

/// What a window has worked out already, so that a drop has little left to do. Without one it is empty.
#[derive(Clone, Default)]
pub struct Known {
    pub(crate) surfaces: Arc<Mutex<Arc<Surfaces>>>,
    pub(crate) parts: Arc<Mutex<Arc<Parts>>>,
}

const UP: V3 = [0.0, 0.0, 1.0];

/// Lets objects be dropped.
pub fn open(desk: &Desk, known: Known) {
    desk.drops(move |desk, drop| work_out(desk, drop, &known));
}

fn work_out(desk: &Desk, drop: &Falling, known: &Known) -> Result<Vec<Option<Matrix>>> {
    let inputs = &drop.args.0;
    let is = |name: &str| inputs.get(name) == Some(&Value::Bool(true));
    let three = |name: &str| inputs.get(name).and_then(Value::numbers::<3>);
    let plane = drop.scene.plane();
    let (zero, up) = plane.map_or(([0.0; 3], UP), |(at, rotation)| {
        (at, turned(rotation).map(|row| row[2]))
    });
    let (toward, floor) = match inputs.text("toward").map(|t| &**t) {
        Some("PLANE") => (Toward::Way(up.map(|x| -x)), [zero, up]),
        Some("VIEW") => {
            let way = three("seen_along").map(|look| unit(look).ok_or_else(|| anyhow!("seen_along has no length")));
            let toward = match (way, three("seen_from")) {
                (Some(way), _) => Toward::Way(way?),
                (_, Some(eye)) => Toward::Away(eye),
                _ => return Err(anyhow!("From where does one look? Give it as seen_from=[x, y, z]")),
            };
            (toward, [zero, up])
        }
        Some("NEAREST") => (Toward::Nearest, [zero, up]),
        _ => (Toward::Way([0.0, 0.0, -1.0]), [[0.0; 3], UP]),
    };
    let fall = Fall {
        toward,
        floor: Some(floor),
        lands: !is("only_floor"),
        tilts: is("align"),
    };
    let mut places = places(&drop.scene, drop.time);
    let as_one = is("together");
    let mut one = |group: &Vec<Name>| -> Result<Faller> {
        let frame = places
            .frame(&group[0])
            .ok_or_else(|| anyhow!("There is no object {}", group[0]))?;
        let own = frame.apart().map(|(turn, ..)| turn.map(|row| row[2]));
        let mut origin = frame.at;
        if as_one {
            let all = group
                .iter()
                .filter_map(|id| places.frame(id))
                .fold([0.0; 3], |sum, f| plus(sum, f.at));
            origin = all.map(|x| x / group.len() as f64);
        }
        Ok(Faller {
            objects: group.clone(),
            origin,
            up: own.filter(|_| !as_one).unwrap_or(UP),
        })
    };
    let fallers = drop.groups.iter().map(&mut one).collect::<Result<Vec<_>>>()?;
    let called = Called::new("drop");
    let waits = Patient {
        engine: desk.engine(),
        jobs: desk.jobs(),
        who: &called,
        what: "Dropping",
        urgency: Urgency::Hand,
        patience: PATIENCE,
        given_up: &*drop.given_up,
    };
    let surfaces = known.surfaces.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let parts = known.parts.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let (parts, results) = waits.parts(&drop.scene, drop.time, (surfaces, Parts::clone(&parts)), false)?;
    ensure!(
        results.done,
        "The shapes of this scene take long to work out, so nobody knows yet where things land. Try again in a moment"
    );
    for one in &fallers {
        let has_node = |id: &&Name| drop.scene.objects().get(id).is_some_and(|o| o.node().is_some());
        let is_seen = one.objects.iter().any(|id| parts.places.contains_key(id));
        if let Some(id) = one.objects.iter().find(has_node).filter(|_| !is_seen) {
            bail!(
                "The shape of {} can't be seen, so nobody knows where it lands",
                drop.scene.label(id)
            );
        }
    }
    waits.worked(move |bench| {
        let rests = fall.all(&parts, &fallers, bench)?;
        Ok(rests
            .iter()
            .zip(&fallers)
            .map(|(rest, one)| Some(rest.as_ref()?.matrix(one)))
            .collect())
    })
}
