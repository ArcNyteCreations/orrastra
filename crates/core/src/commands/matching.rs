// SPDX-License-Identifier: GPL-3.0-or-later
//! The place of one object for another: from the clipboard, or from the active one.

use anyhow::{Result, anyhow, ensure};
use orrastra_scene::{Matrix, Name, Setting, V3, after, sized};

use super::places::{put_at, say_held, tops};
use super::{Args, Command, PICKED, Run, Where, maybe, objects, one_of, plain, switch, text};
use crate::Edit;

pub(super) fn list() -> Vec<Command> {
    let which = || {
        [("location", "Location"), ("rotation", "Rotation"), ("scale", "Scale")].map(|(id, label)| Setting {
            default: true.into(),
            ..switch(id, label, "Take this over")
        })
    };
    let beside = |help: &str| maybe(text("beside", "Beside", help));
    let command = |id, name, words, help, inputs: Vec<Setting>, run| Command {
        at: Where::View,
        words,
        inputs,
        refuses: PICKED,
        long: true,
        ..plain(id, name, ("Object", 1), help, run)
    };
    vec![
        command(
            "copy_place",
            "Copy Place",
            "transform matrix clipboard location rotation scale",
            "Copy where the active object stands, how it is turned and its size, as Blender's Copy Global Transform does",
            vec![beside("An object: then it is copied as seen from that")],
            Run::Outside(|desk, state, args| {
                let edit = Edit::new(state.clone());
                let active = state.active.clone().ok_or_else(|| anyhow!("Nothing is active"))?;
                let there = seen_beside(&edit, args)?;
                let back = there
                    .back()
                    .ok_or_else(|| anyhow!("The scale of that object is zero"))?;
                desk.copied(written(&back.of(&edit.frame_of(&active))), String::new());
                desk.tell(&format!("Copied the place of {}", edit.label(&active)), false);
                Ok(())
            }),
        ),
        command(
            "paste_place",
            "Paste Place",
            "transform matrix clipboard location rotation scale mirror",
            "Put what is picked where the copied object stood, turned and sized as that",
            [
                vec![
                    objects(),
                    text("piece", "Place", "Sixteen numbers, as they were copied"),
                ],
                which().into(),
                vec![
                    one_of(
                        "mirrored",
                        "Mirrored",
                        "To the other side of the world's middle along this axis",
                        &["NO", "X", "Y", "Z"],
                    ),
                    beside("An object: then it is put as seen from that"),
                ],
            ]
            .concat(),
            Run::Change(|edit, args| {
                let place = read(args.text("piece"));
                let place = place.ok_or_else(|| anyhow!("What was copied is no place. Use Copy Place first"))?;
                let mut place = seen_beside(edit, args)?.of(&place);
                if let Some(axis) = ["X", "Y", "Z"].iter().position(|a| *a == args.text("mirrored")) {
                    // the object turns the other way and is not turned inside out
                    let mut over = [1.0; 3];
                    over[axis] = -1.0;
                    let over = Matrix {
                        turn: sized(over),
                        at: [0.0; 3],
                    };
                    place = over.of(&place).of(&over);
                }
                let all = args.objects(&edit.state)?;
                put_all(edit, args, &place, all)
            }),
        ),
        command(
            "match_active",
            "Match Active",
            "copy attributes transform same location rotation scale",
            "Give what is picked the location, rotation and scale of the active object",
            [vec![objects()], which().into()].concat(),
            Run::Change(|edit, args| {
                let active = edit.state.active.clone().ok_or_else(|| anyhow!("Nothing is active"))?;
                let mut all = args.objects(&edit.state)?;
                all.retain(|id| *id != active);
                ensure!(
                    !all.is_empty(),
                    "Pick what is to change first, and last what it is to match"
                );
                let place = edit.frame_of(&active);
                put_all(edit, args, &place, all)
            }),
        ),
    ]
}

/// The place of the object that `beside` names, or the world.
fn seen_beside(edit: &Edit, args: &Args) -> Result<Matrix> {
    match args.text("beside") {
        "" => Ok(Matrix::NONE),
        name => Ok(edit.frame_of(&super::find_object(&edit.state, &name.into())?)),
    }
}

fn put_all(edit: &mut Edit, args: &Args, place: &Matrix, all: Vec<Name>) -> Result<()> {
    let which = ["location", "rotation", "scale"].map(|which| args.is(which));
    let flat = |id: &str| anyhow!("The scale of {id} is zero");
    let to = place.apart().ok_or_else(|| flat("what was copied"))?;
    let mut held = 0;
    for id in tops(&edit.state.scene, all) {
        let was = edit.frame_of(&id);
        let own = was.apart().ok_or_else(|| flat(&edit.label(&id)))?;
        let near = edit.object(&id)?.transform();
        let turn = match which {
            [_, true, true] => place.turn,
            [_, false, false] => was.turn,
            [_, rotation, _] => {
                let (rotation, scale) = if rotation { (to.0, own.1) } else { (own.0, to.1) };
                after(&rotation, &sized(scale))
            }
        };
        let at: V3 = if which[0] { place.at } else { was.at };
        held += usize::from(put_at(edit, &id, &Matrix { turn, at }, near)?);
    }
    say_held(edit, held);
    Ok(())
}

/// As Blender writes one, so that a place goes from one program to the other.
fn written(place: &Matrix) -> String {
    let row = |r: usize| {
        let [a, b, c] = place.turn[r];
        format!("({a:?}, {b:?}, {c:?}, {:?})", place.at[r])
    };
    format!("Matrix(({}, {}, {}, (0.0, 0.0, 0.0, 1.0)))", row(0), row(1), row(2))
}

fn read(text: &str) -> Option<Matrix> {
    let numbers = text.trim().strip_prefix("Matrix")?;
    let numbers = numbers.split(|c: char| "(), \n".contains(c)).filter(|n| !n.is_empty());
    let all: Vec<f64> = numbers.map(|n| n.parse().ok()).collect::<Option<_>>()?;
    let fits = all.len() == 16 && all.iter().all(|x| x.is_finite());
    fits.then(|| Matrix {
        turn: std::array::from_fn(|r| std::array::from_fn(|c| all[4 * r + c])),
        at: std::array::from_fn(|r| all[4 * r + 3]),
    })
}
