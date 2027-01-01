// SPDX-License-Identifier: GPL-3.0-or-later
//! Two picked faces joined along a curve. Each use is one step of its object.

use anyhow::{Result, ensure};
use orrastra_field::HandleKind;
use orrastra_scene::{Name, Setting, Value, kind, neat};

use super::extrude::{one_step, picked, size};
use super::move_faces::MOVE;
use super::{Args, Command, Run, Where, maybe, new, plain, text};
use crate::Edit;

/// The type of node that is one use of it.
pub(super) const BRIDGE: &str = "bridge_faces";

const TWO: &str = "Pick two flat faces first: a click takes one, and Shift and a click the other";

pub(super) fn list() -> Vec<Command> {
    let own = |id: &str| -> Setting {
        let all = kind(BRIDGE).expect("it is in our own list");
        all.setting(id).expect("it is one of its settings").clone()
    };
    let faces = maybe(text(
        "parts",
        "Faces",
        "Two faces, as app.get_parts() gives them; those that are picked when left out",
    ));
    vec![Command {
        words: "connect loft tube handle pipe arch curve join loops sweep",
        at: Where::View,
        keys: &["Ctrl+Shift+B"],
        inputs: vec![faces, own("height"), own("roundness"), new()],
        refuses: |s| {
            let faces = s.parts.iter().filter(|p| p.handle.kind == HandleKind::Face);
            (faces.count() != 2).then_some(TWO)
        },
        ..plain(
            BRIDGE,
            "Bridge Faces",
            ("Object", 4),
            "Join the two picked faces along a true curve, round at any distance. Everything else of the shape stays as it is. It stays a step",
            Run::Change(bridge),
        )
    }]
}

fn bridge(edit: &mut Edit, args: &Args) -> Result<()> {
    let on = picked(edit, args)?;
    ensure!(
        on.len() == 1,
        "These faces are on different objects. Make one of them first with Object > Join"
    );
    ensure!(on.values().all(|faces| faces.len() == 2), TWO);
    let number = |id: &str, without| args.0.get(id).and_then(Value::number).unwrap_or(without);
    let (height, roundness) = (number("height", 0.0), number("roundness", 1.0));
    one_step(edit, on, BRIDGE, |edit, object, faces| {
        for face in faces {
            let of = &face.handle.of[face.on];
            let flat = edit.node(&Name::from(&*of.by)).is_ok_and(|node| *node.kind == *MOVE);
            ensure!(
                flat || !of.side.contains("wall"),
                "A bridge goes from one flat face to another, and one of these is round"
            );
        }
        let height = match height == 0.0 {
            true => 0.0,
            false => neat(height / size(edit, object, faces, None)?),
        };
        Ok((vec![("height", height.into()), ("roundness", roundness.into())], vec![]))
    })
}
