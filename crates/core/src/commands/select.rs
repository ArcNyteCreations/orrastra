// SPDX-License-Identifier: GPL-3.0-or-later
//! What is picked: objects, in the order they were picked, and the active one among them.

use std::collections::HashSet;
use std::sync::Arc;

use anyhow::{Result, ensure};
use orrastra_scene::{Name, Value};

use super::{Args, Command, Run, Unseen, how, maybe, objects, plain, text};
use crate::Edit;

pub(super) fn list() -> Vec<Command> {
    let (change, answer) = (Run::Change, Run::Answer);
    vec![
        Command {
            keys: &["A"],
            words: "everything",
            long: true,
            ..plain(
                "select_all",
                "All",
                ("Select", 0),
                "Pick every object that is shown and can be picked",
                change(|e, _| {
                    let (scene, active) = (&e.state.scene, e.state.active.clone());
                    let shown = |o: &orrastra_scene::Object| scene.shows(o, "view") && scene.shows(o, "selectable");
                    let all = scene
                        .objects()
                        .iter()
                        .filter(|(_, o)| shown(o))
                        .map(|(id, _)| id.clone());
                    let all: Vec<Name> = all.collect();
                    let stays = active.filter(|a| scene.objects().get(a).is_some_and(|o| shown(o)));
                    e.pick(all);
                    if stays.is_some() {
                        make_active(e, stays);
                    }
                    Ok(())
                }),
            )
        },
        Command {
            keys: &["Alt+A"],
            words: "deselect nothing",
            ..plain(
                "select_none",
                "None",
                ("Select", 0),
                "Pick nothing",
                change(|e, _| {
                    e.pick(vec![]);
                    Ok(())
                }),
            )
        },
        Command {
            words: "pick",
            inputs: vec![
                objects(),
                how(),
                maybe(text(
                    "active",
                    "Active",
                    "The one other tools go by; the last when left out",
                )),
            ],
            unseen: Unseen::Changed,
            ..plain(
                "select",
                "By Name...",
                ("Select", 1),
                "Pick objects by name",
                change(select),
            )
        },
        Command {
            menu: None,
            ..plain(
                "get_picked",
                "Picked",
                ("", 0),
                "The ids of the objects that are picked",
                answer(|s, _| Ok(Value::List(s.picked.iter().map(|n| Value::Text(n.clone())).collect()))),
            )
        },
        Command {
            menu: None,
            ..plain(
                "get_active",
                "Active",
                ("", 0),
                "The id of the active object",
                answer(|s, _| Ok(s.active.clone().map_or(Value::Null, Value::Text))),
            )
        },
    ]
}

/// What is picked after these are picked too, alone, or turned around.
pub(super) fn picked(before: &Arc<[Name]>, given: Vec<Name>, how: &str) -> Arc<[Name]> {
    let before = if how == "new" { &[][..] } else { before };
    let old: HashSet<&Name> = before.iter().collect();
    let new: HashSet<&Name> = given.iter().collect();
    let stay = before.iter().filter(|n| !new.contains(n));
    let come = given.iter().filter(|n| how != "toggle" || !old.contains(n));
    stay.chain(come).cloned().collect()
}

pub(super) fn make_active(edit: &mut Edit, object: Option<Name>) {
    let node = object
        .as_ref()
        .and_then(|o| edit.state.scene.objects().get(o)?.node().cloned());
    edit.state.nodes = node.into_iter().collect();
    edit.state.active = object;
}

fn select(edit: &mut Edit, args: &Args) -> Result<()> {
    let given = args.given("objects")?.unwrap_or_default();
    let all = picked(&edit.state.picked, given, args.text("how"));
    edit.pick(all.to_vec());
    let active = args.text("active");
    if !active.is_empty() {
        let scene = &edit.state.scene;
        let id = scene
            .objects()
            .name(active)
            .or_else(|| scene.called(active).next())
            .cloned();
        ensure!(id.is_some(), "There is no object {active}");
        make_active(edit, id);
    }
    Ok(())
}
