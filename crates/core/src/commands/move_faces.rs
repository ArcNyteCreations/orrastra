// SPDX-License-Identifier: GPL-3.0-or-later
//! Moving and tilting picked faces as a whole, with the faces beside them carried on. Each use is one step of its object.

use anyhow::Result;
use orrastra_field::dot;
use orrastra_nodes::Anchor;
use orrastra_scene::{Setting, V3, Value, kind, neat};

use super::extrude::{end, one_step, picked, size};
use super::mirrored::one_side;
use super::{Args, Command, Run, Where, maybe, new, plain, text};
use crate::Edit;

/// The type of node that is one use of it.
pub(super) const MOVE: &str = "move_faces";

pub(super) fn list() -> Vec<Command> {
    let own = |id: &str| -> Setting {
        let all = kind(MOVE).expect("it is in our own list");
        all.setting(id).expect("it is one of its settings").clone()
    };
    let faces = || {
        maybe(text(
            "parts",
            "Faces",
            "A list of faces, as app.get_parts() gives it; those that are picked when left out",
        ))
    };
    let tool = |id, name, help, words, run| Command {
        words,
        at: Where::View,
        ..plain(id, name, ("Object", 4), help, Run::Change(run))
    };
    vec![
        Command {
            inputs: vec![faces(), own("distance"), one_side(), new()],
            ..tool(
                "offset_faces",
                "Offset Faces",
                "Move the picked faces out or in, all equally far. The faces beside them go on until they meet. It stays a step",
                "push pull thicken shrink fatten move",
                offset,
            )
        },
        Command {
            inputs: vec![faces(), own("tilt_x"), own("tilt_y"), own("hinge"), one_side(), new()],
            ..tool(
                "tilt_faces",
                "Tilt Faces",
                "Turn the picked faces in their place. The faces beside them go on until they meet. It stays a step",
                "rotate slant draft angle slope wedge taper turn",
                tilt,
            )
        },
    ]
}

fn offset(edit: &mut Edit, args: &Args) -> Result<()> {
    let on = picked(edit, args)?;
    let distance = args.0.get("distance").and_then(Value::number).unwrap_or_default();
    if distance == 0.0 {
        return Ok(());
    }
    one_step(edit, on, MOVE, args.is("one_side"), |edit, object, faces, _| {
        let distance = neat(distance / size(edit, object, faces, None)?);
        Ok((vec![("distance", distance.into())], ends(faces, distance, [0.0; 2])))
    })
}

fn tilt(edit: &mut Edit, args: &Args) -> Result<()> {
    let on = picked(edit, args)?;
    let number = |id: &str| args.0.get(id).and_then(Value::number).unwrap_or_default();
    let [x, y] = ["tilt_x", "tilt_y"].map(|id| neat(number(id)));
    if [x, y] == [0.0; 2] {
        return Ok(());
    }
    one_step(edit, on, MOVE, args.is("one_side"), |edit, object, faces, turned| {
        size(edit, object, faces, Some("the angle would not be what it says"))?;
        // seen in a mirror it goes the other way about X: Y is turned around there
        let turn = edit.world(object).turn;
        let column = |i: usize| -> V3 { std::array::from_fn(|k| turn[k][i]) };
        let [a, b, c] = [0, 1, 2].map(column);
        let across = std::array::from_fn(|i| a[(i + 1) % 3] * b[(i + 2) % 3] - a[(i + 2) % 3] * b[(i + 1) % 3]);
        let x = if (dot(across, c) < 0.0) != turned { -x } else { x };
        let settings = vec![
            ("tilt_x", x.into()),
            ("tilt_y", y.into()),
            ("hinge", args.text("hinge").into()),
        ];
        let [about_x, about_y] = [x, y].map(|t| t.to_radians().tan());
        Ok((settings, ends(faces, 0.0, [-about_y, about_x])))
    })
}

/// The new face, picked for the next tool. Of several nobody knows here which solid of the step makes which.
fn ends(faces: &[Anchor], distance: f64, slope: [f64; 2]) -> Vec<Anchor> {
    match faces {
        [one] => end(0, one, "wall", distance, slope).into_iter().collect(),
        _ => vec![],
    }
}

/// The setting of such a step that pulling its face changes, and by how much. `goes`, and `out` of the shape, as [`super::extrude::pulled`].
pub(super) fn pulled(goes: V3, out: V3) -> Option<(&'static str, f64)> {
    (out[2] > 1e-6).then(|| ("distance", dot(goes, out) / out[2]))
}
