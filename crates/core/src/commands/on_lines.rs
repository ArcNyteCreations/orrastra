// SPDX-License-Identifier: GPL-3.0-or-later
//! Steps made again along the edges of a face, or over all of it. The line is found beside the window, and the pattern that comes of it
//! is a step as any other.

use anyhow::{Result, anyhow, ensure};
use orrastra_field::outline::{LinePoint, area, from_side, is_inside};
use orrastra_field::{HandleKind, dot, sub};
use orrastra_nodes::Anchor;
use orrastra_scene::{Name, OutlinePoint, Rotation, Setting, V3, Value, kind, write_outline};

use super::patterns::{first_of, makes_copies};
use super::{Args, Command, Run, face_lines, maybe, nodes, plain, text};
use crate::picks::{Among, Item};
use crate::{Ask, Desk, State};

pub(super) fn list() -> Vec<Command> {
    let own = kind("pattern").expect("it is in our own list");
    let setting = |id: &str| own.setting(id).expect("it is one of its settings").clone();
    let object = || {
        maybe(text(
            "object",
            "Object",
            "Whose steps they are; the active one when left out",
        ))
    };
    let one = |id, name, words, help, inputs: Vec<Setting>, run| Command {
        words,
        inputs: [nodes(), object()].into_iter().chain(inputs).collect(),
        refuses: |s| makes_copies(s),
        ..plain(id, name, ("Steps", 0), help, Run::Outside(run))
    };
    vec![
        one(
            "pattern_along",
            "Repeat along Edges...",
            "pattern array curve path follow border rim holes bolts spacing",
            "Do a step again along the edges that are picked, or round the face that is picked; with neither, round the face the step is \
             on. Each is as far inside as the first, and turns along. It stays one step",
            vec![
                Setting {
                    default: "fill".into(),
                    ..setting("fit")
                },
                setting("spacing"),
                setting("count"),
                setting("turns"),
            ],
            |desk, state, args| begin(desk, state, args, false),
        ),
        one(
            "pattern_over",
            "Fill a Face with Copies...",
            "pattern array grid grille perforated holes flood mesh vent",
            "Do a step again all over the face that is picked, or the one the step is on, as many as have room. It stays one step",
            vec![
                setting("spacing"),
                setting("row_spacing"),
                setting("stagger"),
                setting("turn"),
                setting("margin"),
                setting("clipped"),
            ],
            |desk, state, args| begin(desk, state, args, true),
        ),
    ]
}

fn begin(desk: &Desk, state: &State, args: &Args, fills: bool) -> Result<()> {
    for id in ["spacing", "row_spacing"] {
        let zero = args.0.get(id).and_then(Value::number) == Some(0.0);
        ensure!(!zero, "With a spacing of 0 any number has room: give it a spacing");
    }
    let first = first_of(state, args)?;
    let mut state = state.clone();
    let fits = |p: &Anchor| p.handle.kind == HandleKind::Face || p.handle.kind == HandleKind::Edge && !fills;
    let of_it = |p: &&Anchor| fits(p) && p.object.as_ref().is_none_or(|o| *o == first.object);
    let mut parts: Vec<Anchor> = state.parts.iter().filter(of_it).cloned().collect();
    if parts.is_empty() {
        let on = first.on.clone();
        let on = on.ok_or_else(|| anyhow!("The step is on no face. Pick a flat face first, or some of its edges"))?;
        parts.push(Anchor {
            object: Some(first.object.clone()),
            ..on
        });
    }
    let near = edit_point(&state, &first.object, parts[0].at);
    let at = first.seen(near);
    state.parts = parts.into();
    let (tell, args) = (desk.clone(), args.clone());
    let title = if fills {
        "Fill a Face with Copies"
    } else {
        "Repeat along Edges"
    };
    super::parts::look(desk, &state, &args.clone(), title, move |among| {
        let ask = match fills {
            true => over(among, at, &first.object, &args)?,
            false => beside(among, at, &first.object, &args)?,
        };
        tell.ask(ask);
        Ok(())
    })
}

fn edit_point(state: &State, object: &Name, at: V3) -> V3 {
    crate::Edit::new(state.clone()).world(object).point(at)
}

fn on_plane([at, right, up, _]: [V3; 4], p: V3) -> [f64; 2] {
    let by = sub(p, at);
    [dot(by, right), dot(by, up)]
}

fn far(line: &[LinePoint], p: [f64; 2]) -> f64 {
    let sides = 0..line.len() - 1;
    sides.map(|i| from_side(p, line, i)[0]).fold(f64::INFINITY, f64::min)
}

/// What the step itself has cut into the face is no edge to go along.
fn is_own(line: &[LinePoint], first: [f64; 2]) -> bool {
    let n = line.len() - 1;
    let closed = (0..2).all(|k| line[0][k] == line[n][k]);
    closed && area(&line[..n]) < 0.0 && is_inside(&line[..n], first)
}

fn beside(among: &Among, at: V3, object: &Name, args: &Args) -> Result<Ask> {
    let mut best: Option<(f64, Item, Vec<LinePoint>, [V3; 4])> = None;
    let edges = among.picked.iter().any(|i| i.kind == HandleKind::Edge);
    for (face, lines, plane) in face_lines::along(among, 0.0, Some(at), true)? {
        let first = on_plane(plane, at);
        for line in lines.into_iter().filter(|line| !is_own(line, first)) {
            let far = far(&line, first);
            if best.as_ref().is_none_or(|b| far < b.0) {
                best = Some((far, face, line, plane));
            }
        }
    }
    let (inset, face, mut line, plane) = best.ok_or_else(|| anyhow!("There is no edge to go along"))?;
    let first = on_plane(plane, at);
    // walking where the first stands, they are equally far apart round the corners too
    if inset > 1e-9 {
        let moved = match edges {
            true => face_lines::along(among, inset, Some(at), true)
                .ok()
                .and_then(|mut all| {
                    let lines = all.swap_remove(0).1.into_iter();
                    lines.min_by(|a, b| far(a, first).total_cmp(&far(b, first)))
                }),
            false => face_lines::beside(&line[..line.len() - 1], inset).ok(),
        };
        // one outside of the face stays beside the edge
        line = moved.filter(|new| far(new, first) < 1e-3 * inset).unwrap_or(line);
    }
    asks(among, face, &[line], plane, object, args, "along")
}

fn over(among: &Among, at: V3, object: &Name, args: &Args) -> Result<Ask> {
    let all = face_lines::along(among, 0.0, Some(at), true)?;
    let (face, lines, plane) = all
        .into_iter()
        .next()
        .ok_or_else(|| anyhow!("Pick a flat face first"))?;
    let first = on_plane(plane, at);
    let lines: Vec<_> = lines.into_iter().filter(|line| !is_own(line, first)).collect();
    asks(among, face, &lines, plane, object, args, "area")
}

fn asks(
    among: &Among,
    face: Item,
    lines: &[Vec<LinePoint>],
    plane: [V3; 4],
    object: &Name,
    args: &Args,
    layout: &str,
) -> Result<Ask> {
    let point = |p: &LinePoint| OutlinePoint {
        at: [p[0], p[1]],
        id: None,
        bend: p[2],
    };
    let lines: Vec<Vec<_>> = lines.iter().map(|line| line.iter().map(point).collect()).collect();
    let [at, right, up, out] = plane;
    let turn = std::array::from_fn(|i| [right[i], up[i], out[i]]);
    let mut all = args.clone();
    for (id, value) in [
        ("layout", layout.into()),
        ("object", Value::Text(object.clone())),
        ("location", at.into()),
        ("rotation", Rotation::of(&turn).into()),
        ("on", Value::List([among.anchor(face).write()].into())),
        ("path", write_outline(&lines).write_short().as_str().into()),
    ] {
        all.0.set(id, value);
    }
    Ok(Ask {
        id: "pattern".into(),
        args: all,
        drag: None,
    })
}
