// SPDX-License-Identifier: GPL-3.0-or-later
//! Panel lines that run along the edges of a face, as far inside of it as one says.

use anyhow::{Context, Result, anyhow, ensure};
use orrastra_field::HandleKind;
use orrastra_field::outline::{LinePoint, NearSides, area, in_pieces, is_inside, moved, side};
use orrastra_scene::{OutlinePoint, Rotation, Setting, Value, write_outline};

use super::{Args, Command, Run, number, plain, switch};
use crate::Ask;
use crate::picks::{Among, Item};

type P2 = [f64; 2];

pub(super) fn list() -> Vec<Command> {
    let meters = |id, name, help, usual| Setting {
        unit: "m".into(),
        ..number(id, name, help, usual)
    };
    let line = Command {
        words: "groove seam gap inset border edge offset panel boxcutter meshmachine",
        inputs: vec![
            meters("inset", "Inside by", "How far the line lies from the edges", 0.01),
            meters("width", "Width", "How wide the line is", 0.004),
            meters("depth", "Depth", "How deep it goes into the face", 0.002),
            holes_too(),
        ],
        refuses: |s| {
            let fits = |p: &orrastra_nodes::Anchor| p.handle.kind != HandleKind::Point;
            (!s.parts.iter().any(fits)).then_some("Pick a flat face first, or some of its edges")
        },
        ..plain(
            "line_inside_face",
            "Panel Line along Edges...",
            ("Object", 4),
            "Cut a line just inside the edges of a face: round the outside of it when the face is picked, along those edges when edges are. It \
             stays a step",
            Run::Outside(|desk, state, args| {
                let [inset, width, depth] = ["inset", "width", "depth"].map(|name| args.number(name));
                ensure!(inset >= 0.0, "The line has to lie inside of the edges");
                ensure!(width > 0.0 && depth > 0.0, "Give the line a width and a depth");
                let (tell, holes) = (desk.clone(), args.0.get("holes") == Some(&true.into()));
                super::parts::look(desk, state, args, "Panel Line along Edges", move |among| {
                    let asks: Vec<_> = along(among, inset, holes)?
                        .into_iter()
                        .map(|(face, lines, plane)| cut(among, face, &lines, plane, width, depth))
                        .collect();
                    asks.into_iter().for_each(|ask| tell.ask(ask));
                    Ok(())
                })
            }),
        )
    };
    vec![line]
}

pub(super) fn holes_too() -> Setting {
    switch(
        "holes",
        "Around Holes Too",
        "With a face picked: also round each hole in it. Off: only along its outside",
    )
}

/// The lines for each face: of those that are picked the whole way round, its holes too when told so, else along the picked edges.
#[expect(clippy::type_complexity)]
pub(super) fn along(among: &Among, inset: f64, holes: bool) -> Result<Vec<(Item, Vec<Vec<LinePoint>>, [[f64; 3]; 4])>> {
    let of_kind = |kind| among.picked.iter().copied().filter(move |i: &Item| i.kind == kind);
    let faces: Vec<Item> = of_kind(HandleKind::Face).collect();
    if !faces.is_empty() {
        let of = |face: Item| {
            let outline = among.outline_of(face)?;
            let lines = turned(outline.lines);
            // the way round that has the face on its left goes against the clock outside, and with it around a hole
            let lines = lines.into_iter().filter(|line| holes || area(line) > 0.0);
            let lines = lines.map(|line| Ok(closed(inside_one(&line, inset)?)));
            Ok((face, lines.collect::<Result<_>>()?, outline.plane))
        };
        return faces.into_iter().map(of).collect();
    }
    let edges: Vec<Item> = of_kind(HandleKind::Edge).collect();
    let body = edges
        .first()
        .context("Pick a flat face first, or some of its edges")?
        .body;
    ensure!(
        edges.iter().all(|e| e.body == body),
        "These edges are on more than one object. Do one after the other"
    );
    // the face that has all of them, and of two the larger one
    let net = among.net(edges[0]);
    let has = |f: &u32| edges.iter().all(|e| net.edges[e.i as usize].faces.contains(f));
    let size = |f: &u32| net.faces[*f as usize].area.unwrap_or(0.0);
    let both = net.edges[edges[0].i as usize].faces;
    let flat = both.into_iter().filter(|f| net.faces[*f as usize].flat && has(f));
    let i = flat
        .max_by(|a, b| size(a).total_cmp(&size(b)))
        .ok_or_else(|| anyhow!("These edges are not all around one flat face"))?;
    let kind = HandleKind::Face;
    let face = Item { body, kind, i };
    let outline = among.outline_of(face)?;
    let place = &among.bodies[body].place;
    let [at, right, up, _] = outline.plane;
    let on_plane = |p: [f64; 3]| -> P2 {
        let by = orrastra_field::sub(place.point(p), at);
        [orrastra_field::dot(by, right), orrastra_field::dot(by, up)]
    };
    let picked: Vec<Vec<P2>> = edges
        .iter()
        .map(|e| net.edges[e.i as usize].line.iter().map(|p| on_plane(*p)).collect())
        .collect();
    let wide = in_pieces(&outline.lines[0], 1.0)
        .iter()
        .map(|p| p[0].hypot(p[1]))
        .fold(0.0, f64::max);
    let is_picked = |p: P2| {
        let beside = |line: &Vec<P2>| line.windows(2).any(|two| from_way(p, [two[0], two[1]]) < 1e-3 * wide);
        picked.iter().any(beside)
    };
    let mut lines = vec![];
    for line in turned(outline.lines) {
        let n = line.len();
        let takes: Vec<bool> = (0..n)
            .map(|i| {
                let (ends, bend) = side(&line, i);
                is_picked(orrastra_field::outline::along(ends, bend, 0.5)[0])
            })
            .collect();
        if takes.iter().all(|takes| !takes) {
            continue;
        }
        let new = inside_one(&line, inset)?;
        if takes.iter().all(|takes| *takes) {
            lines.push(closed(new));
            continue;
        }
        // each row of picked sides is a line with two ends
        for first in (0..n).filter(|i| takes[*i] && !takes[(i + n - 1) % n]) {
            let many = (0..n).take_while(|k| takes[(first + k) % n]).count();
            lines.push((0..=many).map(|k| new[(first + k) % n]).collect());
        }
    }
    ensure!(!lines.is_empty(), "These edges are not around that face");
    Ok(vec![(face, lines, outline.plane)])
}

fn from_way(p: P2, [a, b]: [P2; 2]) -> f64 {
    let (e, w) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let on = ((e[0] * w[0] + e[1] * w[1]) / (e[0] * e[0] + e[1] * e[1]).max(1e-300)).clamp(0.0, 1.0);
    (w[0] - on * e[0]).hypot(w[1] - on * e[1])
}

/// Each line the way round that has the face on its left.
fn turned(mut lines: Vec<Vec<LinePoint>>) -> Vec<Vec<LinePoint>> {
    let first = lines.clone();
    for (i, line) in lines.iter_mut().enumerate() {
        let at = [line[0][0], line[0][1]];
        let around = first
            .iter()
            .enumerate()
            .filter(|(k, other)| *k != i && is_inside(other, at));
        let is_hole = around.count() % 2 == 1;
        if (area(line) < 0.0) != is_hole {
            // a side begins at its other end now
            let mut bends: Vec<f64> = line.iter().rev().map(|p| -p[2]).collect();
            bends.rotate_left(1);
            line.reverse();
            line.iter_mut().zip(bends).for_each(|(p, bend)| p[2] = bend);
        }
    }
    lines
}

fn closed(mut line: Vec<LinePoint>) -> Vec<LinePoint> {
    line.extend(line.first().copied());
    line
}

fn inside_one(line: &[LinePoint], inset: f64) -> Result<Vec<LinePoint>> {
    let new = moved(line, inset);
    // where there is no room the sides cross, and something comes nearer to the edge than it should
    let near = NearSides::new(line);
    let fits = (area(&new) > 0.0) == (area(line) > 0.0)
        && in_pieces(&new, 0.1)
            .iter()
            .all(|p| near.all_beyond(*p, 0.99 * inset - 1e-9));
    ensure!(
        fits,
        "The face has no room for a line so far inside. Make Inside by smaller"
    );
    Ok(new)
}

fn cut(among: &Among, face: Item, lines: &[Vec<LinePoint>], plane: [[f64; 3]; 4], width: f64, depth: f64) -> Ask {
    let mut many = 0;
    let mut point = |p: &LinePoint| {
        many += 1;
        OutlinePoint {
            at: [p[0], p[1]],
            id: Some(format!("p{}", many - 1).into()),
            bend: p[2],
        }
    };
    let lines: Vec<Vec<_>> = lines.iter().map(|line| line.iter().map(&mut point).collect()).collect();
    let [at, right, up, out] = plane;
    let turn = std::array::from_fn(|i| [right[i], up[i], out[i]]);
    let on = among.anchor(face);
    let object = on.object.clone().unwrap_or_default();
    let args: [(&str, Value); 10] = [
        ("objects", Value::List([Value::Text(object)].into())),
        ("location", at.into()),
        ("rotation", Rotation::of(&turn).into()),
        ("shape", "line".into()),
        ("points", write_outline(&lines).write_short().as_str().into()),
        ("band", width.into()),
        ("depth", depth.into()),
        ("until", "depth".into()),
        ("mode", "cut".into()),
        ("on", Value::List([on.write()].into())),
    ];
    Ask {
        id: "draw_cut".into(),
        args: Args(args.into_iter().map(|(name, value)| (name.into(), value)).collect()),
        drag: None,
    }
}
