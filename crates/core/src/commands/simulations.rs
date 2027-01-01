// SPDX-License-Identifier: GPL-3.0-or-later
//! Simulating, stopping, and keeping what came of it.

use anyhow::{Result, bail, ensure};
use orrastra_nodes::BAKED;
use orrastra_scene::{Map, Name, Scene, Setting, Value};

use super::{Args, Command, Run, maybe, plain, switch, text};
use crate::python::Host;
use crate::{Desk, State};

fn ends() -> Setting {
    let help = "The start or end of each, by id; all of the scene when left out";
    maybe(text("nodes", "Simulations", help))
}

pub(super) fn list() -> Vec<Command> {
    let outside = Run::Outside;
    let menu = |group| ("Animation", group);
    vec![
        Command {
            words: "run calculate play physics solver go on continue cache",
            inputs: vec![ends()],
            ..plain(
                "simulate",
                "Simulate",
                menu(7),
                "Make all frames of the simulations that are not there yet. You can go on working meanwhile",
                outside(|d, s, a| simulate(d, s, a, false)),
            )
        },
        Command {
            words: "cancel pause end physics solver",
            ..plain(
                "stop_simulating",
                "Stop Simulating",
                menu(7),
                "Stop it where it is. The frames stay, and nothing is simulated by itself until you choose Simulate",
                outside(|d, _, _| {
                    d.shared.simulations.stop();
                    Ok(())
                }),
            )
        },
        Command {
            words: "keep freeze lock store physics solver cache",
            inputs: vec![ends()],
            ..plain(
                "bake_simulation",
                "Bake Simulation",
                menu(8),
                "Make all frames, and keep them as they are whatever changes in the scene",
                outside(|d, s, a| simulate(d, s, a, true)),
            )
        },
        Command {
            long: true, // looks through all nodes
            words: "unbake release physics solver cache",
            inputs: vec![ends()],
            refuses: |s| (!baked(&s.scene).any(|_| true)).then_some("Nothing is baked"),
            ..plain(
                "free_bake",
                "Free Bake",
                menu(8),
                "Let the simulations follow the scene again. Their baked frames stay on the disk until they are deleted",
                Run::Change(|e, a| {
                    let named = a.given("nodes")?;
                    let ends: Vec<Name> = baked(&e.state.scene).cloned().collect();
                    let starts = |end: &Name, named: &[Name]| {
                        let mut zones = e.state.scene.wires_in(end).filter(|wire| *wire.into == *"zone");
                        zones.any(|wire| named.contains(&wire.from))
                    };
                    let is_meant = |end: &Name| {
                        let named = named.as_ref().is_none_or(|n| n.contains(end) || starts(end, n));
                        named.then(|| end.clone())
                    };
                    let ends: Vec<Name> = ends.iter().filter_map(is_meant).collect();
                    ensure!(!ends.is_empty(), "That is not baked");
                    for end in ends {
                        let mut node = e.node(&end)?;
                        node.keep(BAKED, None);
                        e.put_node(&end, node);
                    }
                    Ok(())
                }),
            )
        },
        Command {
            words: "clear cache free disk space physics solver remove",
            ..plain(
                "delete_simulated_frames",
                "Delete Simulated Frames...",
                menu(8),
                "Delete from the disk all frames of this scene's simulations but the baked ones. That can't be undone",
                outside(|_, _, _| Ok(())), // the scene's thread does it: it knows what undo can bring back
            )
        },
        Command {
            menu: None,
            inputs: vec![text("bakes", "Bakes", "For each end of a simulation its bake")],
            ..plain(
                "keep_bakes",
                "Bake Simulation",
                menu(8),
                "Has simulations show a bake that was made of them",
                Run::Change(|e, a| {
                    let bakes = a.0.get("bakes").and_then(Value::map).into_iter().flat_map(Map::iter);
                    // one can be deleted while the frames are made
                    let bakes = bakes.filter(|(end, _)| e.state.scene.nodes().get(end).is_some());
                    let bakes: Vec<(Name, Value)> = bakes.map(|(end, bake)| (end.clone(), bake.clone())).collect();
                    ensure!(
                        !bakes.is_empty(),
                        "There is nothing to bake any more: the simulation was deleted"
                    );
                    for (end, bake) in &bakes {
                        ensure!(!end.contains('/'), "{IN_ASSET}");
                        let mut node = e.node(end)?;
                        node.keep(BAKED, Some(bake.clone()));
                        e.put_node(end, node);
                    }
                    e.say_done("Baked. It stays as it is until you free the bake".to_owned());
                    Ok(())
                }),
            )
        },
        Command {
            menu: None,
            inputs: vec![switch("wait", "Wait", "First wait until nothing is simulated any more")],
            ..plain(
                "simulated_frames",
                "Simulated Frames",
                ("", 0),
                "Which frames of each simulation that is not baked are there: for each end a list of the first and last of a row",
                Run::Data(frames),
            )
        },
    ]
}

pub(crate) const IN_ASSET: &str = "A simulation inside an asset can't be baked yet. Make its nodes a group";

fn baked(scene: &Scene) -> impl Iterator<Item = &Name> {
    scene
        .nodes()
        .iter()
        .filter(|(_, node)| &*node.kind == "sim_end" && node.all().get(BAKED).is_some())
        .map(|(id, _)| id)
}

fn simulate(desk: &Desk, state: &State, args: &Args, bake: bool) -> Result<()> {
    desk.shared
        .simulations
        .simulate(state.scene.clone(), args.given("nodes")?, bake);
    Ok(())
}

fn frames(desk: &Desk, scene: &Scene, args: &Args, host: &Host) -> Result<Value> {
    if args.is("wait") && !desk.shared.simulations.wait(|| !host.stopped()) {
        bail!("Stopped while it was simulating");
    }
    let simulations = desk.engine().simulations(scene, None);
    if !simulations.is_empty() {
        desk.wait_for_frames(|| !host.stopped());
    }
    let mut all = Map::default();
    for one in simulations {
        let wish = one.map_err(|(end, why)| anyhow::anyhow!("{}: {why}", scene.title(&end)))?;
        let runs = desk.engine().runs();
        if let Some((frame, why)) = runs.failure(&wish.run) {
            bail!(
                "{} comes no further than frame {}: {why}",
                scene.title(&wish.part),
                frame - 1
            );
        }
        let there = desk.frames_of(&wish.run).there;
        let there: Vec<Value> = there
            .iter()
            .map(|[from, to]| Value::List([*from, *to].map(Value::from).to_vec().into()))
            .collect();
        for end in wish.run.parts.iter() {
            all.set(end, Value::List(there.clone().into()));
        }
    }
    Ok(Value::Map(all))
}
