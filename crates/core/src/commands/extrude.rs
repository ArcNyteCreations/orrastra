// SPDX-License-Identifier: GPL-3.0-or-later
//! Pulling the whole of picked faces out of a shape or into it, and leaving a rim around them. Each use is one step of its object.

use std::collections::BTreeMap;

use anyhow::{Result, anyhow, ensure};
use orrastra_field::{Face, HandleKind, add, dot, face_axes, scale};
use orrastra_nodes::Anchor;
use orrastra_scene::{Kind, Map, Name, Range, Setting, V3, Value, back, flipped, kind, lengths, neat, way};

use super::mirrored::{Under, one_side};
use super::move_faces::MOVE;
use super::nodes::STEP;
use super::pull::{Asked, raise};
use super::steps::put_on;
use super::{Args, Command, Run, Where, find_object, maybe, new, plain, switch, text};
use crate::Edit;

/// The type of node that is one use of it.
pub(super) const EXTRUDE: &str = "extrude_faces";

pub(super) fn list() -> Vec<Command> {
    let own = |id: &str| -> Setting {
        let all = kind(EXTRUDE).expect("it is in our own list");
        all.setting(id).expect("it is one of its settings").clone()
    };
    let faces = || {
        maybe(text(
            "parts",
            "Faces",
            "A list of faces, as app.get_parts() gives it; those that are picked when left out",
        ))
    };
    let width = Setting {
        id: "width".into(),
        name: "Width".into(),
        help: "How wide the rim is, the same everywhere. It stops where its lines would cross".into(),
        kind: match own("inset").kind {
            Kind::Number(range) => Kind::Number(Range {
                min: 0.0,
                usual: range.usual.map(|[_, most]| [0.0, most]),
                ..range
            }),
            other => other,
        },
        ..own("inset")
    };
    let depth = Setting {
        id: "depth".into(),
        name: "Depth".into(),
        help: "How far the faces inside the rim go out. Below 0 they go in".into(),
        default: (-0.01).into(),
        ..own("distance")
    };
    let tool = |id, name, help, words, run| Command {
        words,
        at: Where::View,
        ..plain(id, name, ("Object", 4), help, Run::Change(run))
    };
    vec![
        Command {
            keys: &["E"],
            inputs: vec![
                faces(),
                own("distance"),
                own("inset"),
                own("together"),
                one_side(),
                new(),
            ],
            ..tool(
                "extrude",
                "Extrude Faces",
                "Pull the picked faces out into a block, or push them in for a pocket, and through for a hole. It stays a step; a free shape gets new points and faces",
                "push pull region block pocket hole boss",
                extrude,
            )
        },
        Command {
            inputs: vec![
                faces(),
                width,
                depth,
                switch(
                    "outset",
                    "Outset",
                    "The rim goes around the faces on the outside, and they get larger",
                ),
                own("together"),
                one_side(),
                new(),
            ],
            ..tool(
                "inset_faces",
                "Inset Faces",
                "Leave a rim around the picked faces and push in what is inside it, or pull it out. It stays a step; a free shape gets new points and faces",
                "border rim frame panel recess outset offset",
                inset,
            )
        },
    ]
}

fn extrude(edit: &mut Edit, args: &Args) -> Result<()> {
    makes(edit, args, number(args, "distance"), number(args, "inset"), false)
}

fn inset(edit: &mut Edit, args: &Args) -> Result<()> {
    let side = if args.is("outset") { -1.0 } else { 1.0 };
    makes(edit, args, number(args, "depth"), side * number(args, "width"), true)
}

fn number(args: &Args, id: &str) -> f64 {
    args.0.get(id).and_then(Value::number).unwrap_or_default()
}

fn makes(edit: &mut Edit, args: &Args, distance: f64, inset: f64, rim: bool) -> Result<()> {
    let mut on = picked(edit, args)?;
    let (together, one_side) = (args.is("together"), args.is("one_side"));
    // a free shape gets new points and faces, and what comes of that is as free
    let asked = Asked {
        distance,
        inset,
        together,
        one_side,
        rim,
    };
    let (mut freed, mut done): (Vec<Anchor>, Vec<Name>) = (vec![], vec![]);
    if distance != 0.0 || inset != 0.0 {
        let all = std::mem::take(&mut on);
        for (object, faces) in all {
            let steps = || faces.iter().map(|f| Name::from(&*f.handle.of[0].by));
            if steps().any(|step| done.contains(&step)) {
                continue; // it is the same shape as that of another picked object
            }
            match raise(edit, &object, &faces, asked)? {
                Some(now) => {
                    done.extend(steps());
                    freed.extend(now.into_iter().map(|part| Anchor {
                        object: Some(object.clone()),
                        ..part
                    }));
                }
                None => drop(on.insert(object, faces)),
            }
        }
    }
    // nothing for nothing: a drag that is given up, or comes back to where it began, leaves no step
    if distance == 0.0 || on.is_empty() {
        if !freed.is_empty() {
            edit.state.parts = freed.into();
        }
        return Ok(());
    }
    one_step(edit, on, EXTRUDE, one_side, |edit, object, faces, _| {
        let even = "a rim would not be as wide everywhere";
        let size = size(edit, object, faces, (inset != 0.0).then_some(even))?;
        let (distance, inset) = (neat(distance / size), neat(inset / size));
        let settings = vec![
            ("distance", distance.into()),
            ("inset", inset.into()),
            ("together", together.into()),
        ];
        // the new faces are picked, so the next one goes on from there
        let side = if distance > 0.0 { "+z" } else { "-z" };
        let end = |(i, face)| end(i, face, side, distance, [0.0; 2]);
        Ok((settings, (0..).zip(faces).filter_map(end).collect()))
    })?;
    freed.extend(edit.state.parts.iter().cloned());
    edit.state.parts = freed.into();
    Ok(())
}

/// The faces that are given or picked, by their objects.
pub(super) fn picked(edit: &Edit, args: &Args) -> Result<BTreeMap<Name, Vec<Anchor>>> {
    let mut on: BTreeMap<Name, Vec<Anchor>> = BTreeMap::new();
    let given = args.0.get("parts").filter(|p| **p != Value::Null);
    let parts: Vec<Anchor> = match given {
        None => edit.state.parts.to_vec(),
        Some(all) => {
            let all = all.list();
            let all = all.ok_or_else(|| anyhow!("Faces are a list, as app.get_parts() gives it"))?;
            all.iter().map(Anchor::read).collect::<Result<_>>()?
        }
    };
    let faces = parts.into_iter().filter(|p| p.handle.kind == HandleKind::Face);
    for mut face in faces {
        let object = face.object.take().or(edit.state.active.clone());
        let object = object.ok_or_else(|| anyhow!("Say which object the face is on"))?;
        on.entry(find_object(&edit.state, &object)?).or_default().push(face);
    }
    ensure!(
        !on.is_empty(),
        "Pick a flat face first: with the Shape tool (Tab) faces light up, and a click picks one"
    );
    Ok(on)
}

/// The settings of a step, and the faces that it makes, which still have to be told the step and the object.
pub(super) type Made = (Vec<(&'static str, Value)>, Vec<Anchor>);

/// One new step for each object, about these of its faces.
pub(super) fn one_step(
    edit: &mut Edit,
    on: BTreeMap<Name, Vec<Anchor>>,
    kind: &str,
    one_side: bool,
    made: impl Fn(&Edit, &Name, &[Anchor], bool) -> Result<Made>,
) -> Result<()> {
    let (mut done, mut nodes, mut parts): (Vec<Name>, Vec<Name>, Vec<Anchor>) = (vec![], vec![], vec![]);
    for (object, faces) in on {
        let shape = edit.object(&object)?.node().cloned();
        let shape = shape.ok_or_else(|| anyhow!("{} has no shape", edit.label(&object)))?;
        if done.contains(&shape) {
            let label = edit.label(&object);
            edit.say(format!(
                "{label} shares its shape with another picked object, so only the faces of that one were used"
            ));
            continue;
        }
        // of a mirrored part the faces that these are images of
        let under = if one_side {
            Under::default()
        } else {
            Under::moving(edit, &shape, &faces)
        };
        let (mut own, mut seen, mut turned): (Vec<Anchor>, Vec<Anchor>, bool) = (vec![], vec![], false);
        for face in faces {
            let (source, is_turned) = under.source(&face);
            if !own.iter().any(|f| f.handle == source.handle) {
                turned |= is_turned && own.is_empty();
                own.push(source);
                seen.push(face);
            }
        }
        let faces = own;
        let (settings, ends) = made(edit, &object, &faces, turned)?;
        let ends = match ends.len() == seen.len() {
            true => ends.iter().zip(&seen).map(|(end, of)| under.image(end, of)).collect(),
            false => ends,
        };
        let [x, y] = edit.place(&shape);
        let node = edit.add_node(kind, [x + STEP, y])?;
        let mut one = edit.node(&node)?;
        one.set("faces", Value::List(faces.iter().map(Anchor::write).collect()));
        settings.into_iter().for_each(|(name, value)| one.set(name, value));
        edit.put_node(&node, one);
        put_on(edit, &object, &node, &node)?;
        under.put(edit, &node, &object)?;
        parts.extend(ends.into_iter().map(|mut end| {
            end.object = Some(object.clone());
            end.handle.of[0].by = (&*node).into();
            end
        }));
        done.push(shape);
        nodes.push(node);
    }
    edit.state.nodes = nodes.into();
    edit.state.parts = parts.into();
    Ok(())
}

/// What the face `of` becomes, so far out of its place and with such a slope along its own X and Y.
pub(super) fn end(solid: u32, of: &Anchor, side: &str, distance: f64, slope: [f64; 2]) -> Option<Anchor> {
    let axes = face_axes(of.axes?, of.out?)?;
    let long = (1.0 + slope[0] * slope[0] + slope[1] * slope[1]).sqrt();
    let way = [-slope[0], -slope[1], 1.0].map(|x| x / long);
    Some(Anchor {
        object: None,
        handle: orrastra_field::Handle {
            kind: HandleKind::Face,
            of: vec![Face {
                by: "".into(),
                solid,
                side: side.into(),
                copies: vec![],
            }],
        },
        on: 0,
        rest: [0.0, 0.0, distance],
        at: add(of.at, scale(axes[2], distance)),
        axes: Some(axes),
        out: Some(std::array::from_fn(|k| (0..3).map(|i| axes[i][k] * way[i]).sum())),
    })
}

/// How many meters of the world one of the shape is, out of these faces. And along them too, when it is said what would come of it
/// otherwise.
pub(super) fn size(edit: &Edit, object: &Name, faces: &[Anchor], along: Option<&str>) -> Result<f64> {
    let label = edit.label(object);
    for face in faces {
        let of = &face.handle.of[face.on];
        // the one side of a plane is called so too
        let flat = edit.node(&Name::from(&*of.by)).is_ok_and(|node| *node.kind == *MOVE);
        ensure!(
            flat || !of.side.contains("wall"),
            "A round face of {label} can't go as a whole. Pull it instead: that changes its radius"
        );
    }
    let turn = edit.world(object).turn;
    let long = lengths(&turn);
    let own = back(&turn).filter(|_| long.iter().all(|x| *x > 1e-9));
    let own = own.ok_or_else(|| anyhow!("{label} is scaled flat, so nothing can be made out of its faces"))?;
    // a plane keeps the way it faces only when all is scaled alike, and then so does what is pulled out of it
    let out_of = |face: &Anchor| -> f64 {
        let out = face.out.unwrap_or([0.0, 0.0, 1.0]);
        let faces: V3 = way(&flipped(&own), out);
        (dot(out, out) / dot(faces, faces)).sqrt()
    };
    let size = faces.first().map_or(1.0, out_of);
    let across = |a: usize, b: usize| turn.iter().map(|row| row[a] * row[b]).sum::<f64>().abs();
    let same = |x: f64| (x / size - 1.0).abs() < 1e-6;
    let even = long.iter().all(|x| same(*x))
        && [(0, 1), (0, 2), (1, 2)]
            .iter()
            .all(|(a, b)| across(*a, *b) < 1e-6 * size * size);
    ensure!(
        even || along.is_none() && faces.iter().all(|f| same(out_of(f))),
        "{label} is scaled unevenly, so {}. Use Apply > Scale first",
        along.unwrap_or("these faces would not go equally far")
    );
    Ok(size)
}

/// The settings of a step that pulling a part of it changes, and by how much. `goes` and `out`, which is the way out of the shape, are
/// along the axes of the step. None for what has no number of its own.
pub(super) fn pulled(settings: &Map, side: &str, goes: V3, out: V3) -> Option<(&'static str, f64)> {
    let far = dot(goes, out);
    let distance = settings.get("distance").and_then(Value::number).unwrap_or_default();
    match side {
        "+z" | "-z" => (out[2] > 0.0).then_some(("distance", far)),
        _ if distance > 0.0 => Some(("inset", -far)),
        _ => Some(("inset", far)),
    }
}
