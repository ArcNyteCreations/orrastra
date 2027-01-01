// SPDX-License-Identifier: GPL-3.0-or-later
//! Objects in line and spread out. Where a turned, cut or bent shape really ends is worked out beside the window, as for a drop.

use std::collections::BTreeSet;
use std::sync::Arc;

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_nodes::{Time, places};
use orrastra_scene::{Name, Scene, Setting, V3, Value, dot, minus, unit};

use super::drops::{Falling, GivenUp, family};
use super::places::tops;
use super::{Args, Command, PICKED, Run, Where, maybe, number, objects, one_of, plain, switch};
use crate::{Desk, State};

const SIDES: [&str; 4] = ["LOW", "CENTER", "ORIGIN", "HIGH"];

pub(super) fn list() -> Vec<Command> {
    let command = |id, name, words, help, inputs: Vec<Setting>| Command {
        at: Where::View,
        words,
        inputs: [vec![objects()], inputs].concat(),
        refuses: PICKED,
        long: true,
        ..plain(id, name, ("Object", 6), help, Run::Outside(|_, _, _| Ok(())))
    };
    let axis = |id, label| switch(id, label, "Move them along this axis of the world");
    vec![
        command(
            "align_objects",
            "Align Objects...",
            "line up flush side top bottom center row match",
            "Brings a side, the center or the origin of each picked object in line with one of the last picked, or of something else",
            vec![
                axis("x", "X"),
                axis("y", "Y"),
                axis("z", "Z"),
                Setting {
                    default: "CENTER".into(),
                    ..one_of(
                        "mine",
                        "This Side",
                        "What of each object comes in line. LOW is left, front or bottom, HIGH the other end",
                        &SIDES,
                    )
                },
                Setting {
                    default: "CENTER".into(),
                    ..one_of(
                        "side",
                        "With This Side",
                        "What of the other it comes in line with",
                        &SIDES,
                    )
                },
                one_of(
                    "with",
                    "Of",
                    "The last picked object, all that is picked taken together, the 3D cursor, or the middle of the world",
                    &["ACTIVE", "SELECTION", "CURSOR", "WORLD"],
                ),
            ],
        ),
        command(
            "spread_objects",
            "Spread Out Evenly",
            "distribute space gaps even row equal distance",
            "Puts the picked objects at equal distances from each other. The first and the last stay where they are",
            vec![
                one_of(
                    "along",
                    "Along",
                    "An axis of the world, or the line from the first object picked to the last",
                    &["X", "Y", "Z", "LINE"],
                ),
                one_of(
                    "evenly",
                    "Evenly",
                    "The empty space between them, or the way from center to center, or from origin to origin",
                    &["GAPS", "CENTERS", "ORIGINS"],
                ),
                maybe(Setting {
                    help: "So much each time, instead of what there is room for. Then only the first stays".into(),
                    ..number("distance", "Distance", "m", 2.0)
                }),
            ],
        ),
    ]
}

pub(super) fn has(id: &str) -> bool {
    ["align_objects", "spread_objects"].contains(&id)
}

/// Whether the inputs say enough to begin.
pub(super) fn check(id: &str, args: &Args) -> Result<()> {
    let has_way = ["x", "y", "z"].iter().any(|axis| args.is(axis));
    ensure!(
        id != "align_objects" || has_way,
        "Along which axis? Switch on X, Y or Z"
    );
    Ok(())
}

/// One object with all that hangs on it, along one way.
#[derive(Clone, Copy)]
struct Span {
    low: f64,
    high: f64,
    origin: f64,
}

impl Span {
    fn at(&self, side: &str) -> f64 {
        match side {
            "LOW" => self.low,
            "HIGH" => self.high,
            "ORIGIN" => self.origin,
            _ => (self.low + self.high) / 2.0,
        }
    }
}

/// Where each of these begins and ends along some ways. What has no shape, such as a lamp, is where its origin is.
fn spans(
    desk: &Desk,
    scene: &Scene,
    time: Time,
    all: &[Name],
    ways: &[V3],
    given_up: Arc<GivenUp>,
) -> Result<Vec<Vec<Span>>> {
    let groups = all.iter().map(|id| family(scene, id)).collect();
    let both: Vec<V3> = ways.iter().flat_map(|w| [*w, w.map(|x| -x)]).collect();
    let falling = Falling {
        scene: scene.clone(),
        time,
        groups,
        args: Args::default(),
        given_up,
    };
    let ends = desk.finished()?.ends(desk, &falling, &both)?;
    let mut places = places(scene, time);
    let span = |(id, ends): (&Name, &[f64])| {
        let at = places.frame(id).map_or([0.0; 3], |f| f.at);
        let one = |(way, ends): (&V3, &[f64])| Span {
            low: -ends[1],
            high: ends[0],
            origin: dot(at, *way),
        };
        ways.iter().zip(ends.chunks(2)).map(one).collect()
    };
    Ok(all.iter().zip(ends.chunks(2 * ways.len())).map(span).collect())
}

/// By how much each object goes.
pub(super) fn work_out(
    desk: &Desk,
    state: &State,
    id: &str,
    args: &Args,
    time: Time,
    given_up: Arc<GivenUp>,
) -> Result<Vec<(Name, V3)>> {
    check(id, args)?; // a script comes straight here
    let picked = args.objects(state)?;
    match id {
        "align_objects" => align(desk, state, args, time, picked, given_up),
        _ => spread(desk, state, args, time, picked, given_up),
    }
}

fn align(
    desk: &Desk,
    state: &State,
    args: &Args,
    time: Time,
    picked: Vec<Name>,
    given_up: Arc<GivenUp>,
) -> Result<Vec<(Name, V3)>> {
    let scene = &state.scene;
    let ways: Vec<V3> = [("x", [1.0, 0.0, 0.0]), ("y", [0.0, 1.0, 0.0]), ("z", [0.0, 0.0, 1.0])]
        .into_iter()
        .filter_map(|(id, way)| args.is(id).then_some(way))
        .collect();
    let mut all = tops(scene, picked.clone());
    let (mine, side, with) = (args.text("mine"), args.text("side"), args.text("with"));
    let mut still = None;
    if with == "ACTIVE" {
        let active = state
            .active
            .clone()
            .filter(|id| picked.contains(id))
            .or(picked.last().cloned());
        let active = active.ok_or_else(|| anyhow!("Nothing is picked"))?;
        // what it hangs on stays too, or it would not be where the others go
        let line: BTreeSet<Name> = scene.line(&active).into_iter().map(|(id, _)| id.clone()).collect();
        all.retain(|id| !line.contains(id));
        ensure!(
            !all.is_empty(),
            "Pick what is to move first, and last what it comes in line with"
        );
        all.push(active);
        still = Some(all.len() - 1);
    }
    let spans = spans(desk, scene, time, &all, &ways, given_up)?;
    let to: Vec<f64> = (0..ways.len())
        .map(|k| match (still, with) {
            (Some(i), _) => spans[i][k].at(side),
            (_, "SELECTION") => {
                let low = spans.iter().map(|s| s[k].low).fold(f64::MAX, f64::min);
                let high = spans.iter().map(|s| s[k].high).fold(f64::MIN, f64::max);
                let origin = spans.iter().map(|s| s[k].origin).sum::<f64>() / spans.len() as f64;
                Span { low, high, origin }.at(side)
            }
            (_, "CURSOR") => dot(scene.cursor().unwrap_or_default().0, ways[k]),
            _ => 0.0,
        })
        .collect();
    let go = |(i, id): (usize, &Name)| {
        let mut by = [0.0; 3];
        for (k, way) in ways.iter().enumerate() {
            let far = to[k] - spans[i][k].at(mine);
            by = std::array::from_fn(|a| by[a] + way[a] * far);
        }
        (still != Some(i)).then(|| (id.clone(), by))
    };
    Ok(all.iter().enumerate().filter_map(go).collect())
}

fn spread(
    desk: &Desk,
    state: &State,
    args: &Args,
    time: Time,
    picked: Vec<Name>,
    given_up: Arc<GivenUp>,
) -> Result<Vec<(Name, V3)>> {
    let scene = &state.scene;
    let all = tops(scene, picked);
    let distance = args.0.get("distance").and_then(Value::number);
    let least = if distance.is_some() { 2 } else { 3 };
    ensure!(
        all.len() >= least,
        "Pick three objects or more. With a distance of its own two are enough"
    );
    let way = match args.text("along") {
        "LINE" => {
            let mut places = places(scene, time);
            let mut at = |id: &Name| places.frame(id).map_or([0.0; 3], |f| f.at);
            let line = minus(at(&all[all.len() - 1]), at(&all[0]));
            unit(line).ok_or_else(|| anyhow!("The first and the last stand in the same place. Take an axis instead"))?
        }
        "Y" => [0.0, 1.0, 0.0],
        "Z" => [0.0, 0.0, 1.0],
        _ => [1.0, 0.0, 0.0],
    };
    let evenly = args.text("evenly");
    let from = if evenly == "ORIGINS" { "ORIGIN" } else { "CENTER" };
    let mut row: Vec<(Name, Span)> = spans(desk, scene, time, &all, &[way], given_up)?
        .into_iter()
        .zip(all)
        .map(|(span, id)| (id, span[0]))
        .collect();
    // those in one spot stay in the order they were picked
    row.sort_by(|a, b| a.1.at(from).total_cmp(&b.1.at(from)));
    let (first, last) = (row[0].1, row[row.len() - 1].1);
    let gaps = (row.len() - 1) as f64;
    let mut at = 0.0;
    let step = match (distance, evenly) {
        (Some(distance), _) => distance,
        (None, "GAPS") => {
            let filled: f64 = row.iter().map(|(_, s)| s.high - s.low).sum();
            (last.high - first.low - filled) / gaps
        }
        _ => (last.at(from) - first.at(from)) / gaps,
    };
    ensure!(step.is_finite(), "One of them has no end");
    let mut moves = vec![];
    for (i, (id, span)) in row.iter().enumerate() {
        let far = match evenly {
            "GAPS" if i == 0 => 0.0,
            "GAPS" => at - span.low,
            _ => first.at(from) + step * i as f64 - span.at(from),
        };
        at = span.high + far + step;
        // the ends stay to the last digit
        let stays = i == 0 || (distance.is_none() && i + 1 == row.len());
        if !stays {
            moves.push((id.clone(), way.map(|x| x * far)));
        }
    }
    if moves.iter().any(|(_, by)| by.iter().any(|x| !x.is_finite())) {
        bail!("One of them has no end");
    }
    Ok(moves)
}
