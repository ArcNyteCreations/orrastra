// SPDX-License-Identifier: GPL-3.0-or-later
//! New edges on the faces of a free shape. What hung on a face that has several pieces now hangs on the piece it lies on.

use std::sync::Arc;

use anyhow::{Context, Result, bail, ensure};
use orrastra_field::{Belt, Face, Handle, HandleKind, Parted, add, long, off_line, scale, sub};
use orrastra_nodes::{Anchor, read_cage, write_cage};
use orrastra_scene::{Kind, Matrix, Name, Range, Setting, V3, Value, after, flipped, kinds, neat, turned, way};

use super::super::{Args, Command, Run, Where, maybe, parts, plain, switch, text};
use super::cages::{CAGE, freed, written};
use crate::{Edit, State};

/// More loops than these are not cut at once.
pub const MOST_CUTS: f64 = 100.0;
/// So much of the way between two edges stays at the least, so that no face has no size.
const LEAST: f64 = 1e-3;

pub(super) fn list() -> Vec<Command> {
    let number = |id: &str, name: &str, range: Range, usual: Value, help: &str| Setting {
        kind: Kind::Number(range),
        default: usual,
        ..text(id, name, help)
    };
    let cuts = Range {
        min: 1.0,
        max: MOST_CUTS,
        usual: Some([1.0, 10.0]),
        step: 1.0,
        decimals: 0,
        whole: true,
    };
    let slide = Setting {
        unit: "m".into(),
        ..number(
            "slide",
            "Slide",
            Range {
                min: -1e6,
                max: 1e6,
                usual: Some([-1.0, 1.0]),
                step: 0.001,
                decimals: 4,
                whole: false,
            },
            0.0.into(),
            "How far from the middle the loops are, along the edge they were begun on. They stop before the next edge",
        )
    };
    vec![Command {
        keys: &["Ctrl+R"],
        at: Where::View,
        words: "edge ring subdivide split insert segment topology",
        inputs: vec![
            maybe(Setting {
                kind: Kind::Parts,
                ..text(
                    "parts",
                    "Edge",
                    "The edge that the loops go across, in a list, as app.get_parts() gives it; the last one that is picked when left out",
                )
            }),
            number("cuts", "Cuts", cuts, 1i64.into(), "How many loops side by side"),
            slide,
            switch(
                "even",
                "Even",
                "As far from the one end on every edge, in meters. Off: the same part of each edge",
            ),
            switch("flip", "Flip", "Even goes by the other end"),
        ],
        ..plain(
            "loop_cut",
            "Loop Cut",
            ("Object", 4),
            "Cut new edges all the way round through faces of four corners. The form stays, and the new edges can be pulled. A box becomes \
             a free shape for that",
            Run::Change(loop_cut),
        )
    }]
}

/// Where the own axes of a free shape are in the shape it is part of, as far as a part of it says.
pub(super) struct Lies {
    /// To the shape from there.
    pub there: Matrix,
    /// To the world from there, without the place.
    pub world: [V3; 3],
}

impl Lies {
    pub fn of(edit: &Edit, object: &Name, step: &Name, part: &Anchor) -> Result<Lies> {
        let turn = match part.axes {
            Some(axes) => flipped(&axes),
            None => turned(
                edit.node(step)?
                    .setting("rotation")
                    .and_then(Value::numbers)
                    .unwrap_or_default(),
            ),
        };
        let at = sub(part.at, way(&turn, part.rest));
        let world = after(&edit.world(object).turn, &turn);
        Ok(Lies {
            there: Matrix { turn, at },
            world,
        })
    }

    fn long(&self, v: V3) -> f64 {
        long(way(&self.world, v))
    }
}

/// A solid with new edges, and what a hand wants to know of it.
struct Cut {
    step: Name,
    object: Name,
    part: Anchor,
    lies: Lies,
    made: Parted,
    /// The new edges, by the numbers of their points.
    lines: Vec<[u32; 2]>,
    /// From one end to the other.
    held: [V3; 2],
}

/// What loops would be cut, before they are: for a hand that looks for the edge to begin on.
#[derive(Clone, Debug)]
pub struct LoopLines {
    /// The new edges, in the space of the shape.
    pub lines: Vec<[V3; 2]>,
    /// The edge they go across, in the way that *Slide* goes.
    pub edge: [V3; 2],
}

/// See [`LoopLines`].
pub fn loop_lines(state: &State, args: &Args) -> Result<LoopLines> {
    let mut edit = Edit::new(state.clone());
    let cut = loops(&mut edit, args)?;
    let there = |p: V3| cut.lies.there.point(p);
    let at = |i: u32| there(cut.made.points[i as usize].at);
    Ok(LoopLines {
        lines: cut.lines.iter().map(|line| line.map(at)).collect(),
        edge: cut.held.map(there),
    })
}

fn loop_cut(edit: &mut Edit, args: &Args) -> Result<()> {
    let cut = loops(edit, args)?;
    let mut node = edit.node(&cut.step)?;
    node.set("cage", write_cage(&cut.made.points, &cut.made.faces));
    edit.put_node(&cut.step, node);
    moves_over(edit, &cut.step, &cut.made, &cut.lies.there);
    // the new edges are picked, for the hand to go on with
    let parts = cut.lines.iter().filter_map(|line| edge_of(&cut, *line));
    edit.state.parts = parts.collect();
    Ok(())
}

/// The part of a shape that is given, or the last one that is picked.
fn given(edit: &Edit, args: &Args) -> Result<Anchor> {
    let none = "Pick an edge first: with the Shape tool, 2 lights up only edges";
    match args.0.get("parts").filter(|p| **p != Value::Null) {
        None => edit.state.parts.last().cloned().context(none),
        Some(all) => Anchor::read(all.list().and_then(<[_]>::last).context(none)?),
    }
}

/// Works out the cut. The solid is a free shape then, and nothing else is changed yet.
fn loops(edit: &mut Edit, args: &Args) -> Result<Cut> {
    let part = given(edit, args)?;
    ensure!(
        part.handle.kind == HandleKind::Edge,
        "A loop cut begins on an edge, and goes across it"
    );
    let object = part.object.clone().or_else(|| edit.state.active.clone());
    let object = object.context("Say which object the edge is on")?;
    let step: Name = part.handle.of[part.on].by.clone();
    let sides: Vec<&str> = part.handle.of.iter().map(|f| f.side.as_str()).collect();
    let first = &part.handle.of[part.on];
    ensure!(
        sides.len() == 2
            && part
                .handle
                .of
                .iter()
                .all(|f| (&f.by, &f.copies) == (&first.by, &first.copies)),
        "A cut or a block made this edge with another solid, and a loop goes through the faces of one. Begin on an edge of the solid itself"
    );
    freed(edit, &part)?;
    let node = edit.node(&step)?;
    let title = edit.state.scene.title(&step);
    ensure!(*node.kind == *CAGE, "{title} can't have loops");
    ensure!(!node.locked("cage"), "{title} is locked. Right-click it to unlock it");
    let (points, faces) = read_cage(&written(&node)).with_context(|| format!("{title} can't be cut"))?;
    let at = |i: u32| points[i as usize].at;
    let face = faces.iter().find(|f| *f.id == *sides[0]);
    let other = faces.iter().find(|f| *f.id == *sides[1]);
    let both = face
        .zip(other)
        .with_context(|| format!("{title} has no such edge any more"))?;
    let shared = both
        .0
        .edges()
        .filter(|[a, b]| both.1.around.contains(a) && both.1.around.contains(b));
    let far = |[a, b]: [u32; 2]| off_line(part.rest, [at(a), at(b)]);
    let edge = shared.min_by(|a, b| far(*a).total_cmp(&far(*b)));
    let mut edge = edge.with_context(|| format!("{title} has no such edge any more"))?;
    // the same way from whichever face it is seen: up along the axis that it goes along most
    let to = sub(at(edge[1]), at(edge[0]));
    let most =
        (0..3).max_by(|a, b| (to[*a].abs() + 1e-9 * (3 - a) as f64).total_cmp(&(to[*b].abs() + 1e-9 * (3 - b) as f64)));
    if to[most.unwrap_or(0)] < 0.0 {
        edge.reverse();
    }
    let belt = Belt::of(&faces, edge).filter(|belt| !belt.faces.is_empty());
    let Some(belt) = belt else {
        bail!("The faces on both sides of this edge don't have four corners, so no loop goes through them");
    };
    let lies = Lies::of(edit, &object, &step, &part)?;
    let long = |[a, b]: [u32; 2]| lies.long(sub(at(b), at(a)));
    let whole = long(edge);
    ensure!(whole > 0.0, "This edge has no length");
    let many = args.number("cuts").clamp(1.0, MOST_CUTS) as usize;
    let gap = 1.0 / (many + 1) as f64;
    let most = gap * (1.0 - LEAST);
    let slide = (args.number("slide") / whole).clamp(-most, most);
    let (even, flip) = (args.is("even"), args.is("flip"));
    let shares = belt.edges.iter().map(|edge| {
        let times = if even { whole / long(*edge) } else { 1.0 };
        let share = |i: usize| {
            let share = (i + 1) as f64 * gap + slide;
            // each at its place as long as the edge is that long, and then close behind each other
            let room = |before: usize| 1.0 - LEAST * gap * (before + 1) as f64;
            match flip {
                false => (share * times).min(room(many - 1 - i)),
                true => 1.0 - ((1.0 - share) * times).min(room(i)),
            }
        };
        (0..many).map(share).collect::<Vec<f64>>()
    });
    let shares: Vec<_> = shares.collect();
    let held = edge.map(at);
    let mut made = Parted::new(points, faces);
    let lines = made.loops(&belt, &shares);
    Ok(Cut {
        step,
        object,
        part,
        lies,
        made,
        lines,
        held,
    })
}

/// A new edge as a part that can be picked.
fn edge_of(cut: &Cut, [a, b]: [u32; 2]) -> Option<Anchor> {
    let beside = |f: &&orrastra_field::CageFace| f.edges().any(|e| e == [a, b] || e == [b, a]);
    let first = &cut.part.handle.of[cut.part.on];
    let mut of: Vec<_> = cut
        .made
        .faces
        .iter()
        .filter(beside)
        .map(|f| Face {
            side: f.id.to_string(),
            ..first.clone()
        })
        .collect();
    of.sort();
    let at = |i: u32| cut.made.points[i as usize].at;
    let rest = scale(add(at(a), at(b)), 0.5);
    (of.len() == 2).then(|| Anchor {
        object: Some(cut.object.clone()),
        handle: Handle {
            kind: HandleKind::Edge,
            of,
        },
        on: 0,
        rest,
        at: cut.lies.there.point(rest),
        axes: cut.part.axes,
        out: None,
    })
}

/// Everything that names a face of this step goes by the piece it lies on now. Steps that take several faces or edges take all pieces.
pub(super) fn moves_over(edit: &mut Edit, step: &Name, made: &Parted, there: &Matrix) {
    if made.came.is_empty() && made.walls.is_empty() {
        return;
    }
    let inward = there.back();
    let others = |was: &Value| -> Option<Vec<Value>> {
        let is_part = was
            .map()
            .is_some_and(|m| m.get("of").is_some() && m.get("kind").is_some());
        let part = Anchor::read(was).ok().filter(|_| is_part)?;
        let own = |f: &Face| *f.by == **step;
        let sides: Vec<&str> = part
            .handle
            .of
            .iter()
            .filter(|f| own(f))
            .map(|f| f.side.as_str())
            .collect();
        let mut pieces = (0..sides.len()).map(|i| made.instead(&sides, i)).collect::<Vec<_>>();
        if pieces
            .iter()
            .zip(&sides)
            .all(|(now, was)| now.len() == 1 && *now[0] == **was)
        {
            return None;
        }
        pieces.reverse();
        // what another solid says the place of is known by where it was
        let is_own = own(&part.handle.of[part.on]);
        let near = if is_own {
            part.rest
        } else {
            inward.as_ref()?.point(part.at)
        };
        let mut ways: Vec<Vec<String>> = vec![vec![]];
        for face in &part.handle.of {
            let all = if own(face) { pieces.pop() } else { None };
            let all = all.unwrap_or_else(|| vec![face.side.as_str().into()]);
            ways = ways
                .iter()
                .flat_map(|way| all.iter().map(|side| [&way[..], &[side.to_string()]].concat()))
                .collect();
        }
        let mut found: Vec<(f64, V3, Vec<String>)> = ways
            .into_iter()
            .filter_map(|way| {
                let sides = part.handle.of.iter().zip(&way).filter(|(f, _)| own(f));
                let sides: Vec<&str> = sides.map(|(_, side)| side.as_str()).collect();
                let (far, middle) = made.place(&sides, near)?;
                Some((far, middle, way))
            })
            .collect();
        if found.is_empty() {
            return None;
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0));
        if !is_own {
            found.truncate(1);
        }
        let one = |(i, (_, middle, way)): (usize, (f64, V3, Vec<String>))| {
            let of = part.handle.of.iter().zip(way);
            let of: Vec<_> = of.map(|(f, side)| Face { side, ..f.clone() }).collect();
            let on = of[part.on].clone();
            let mut sorted = of;
            sorted.sort();
            let mut now = Anchor {
                on: sorted.iter().position(|f| *f == on).unwrap_or(0),
                handle: Handle {
                    kind: part.handle.kind,
                    of: sorted,
                },
                ..part.clone()
            };
            if i > 0 {
                (now.rest, now.at) = (middle.map(neat), there.point(middle).map(neat));
            }
            // what this version doesn't know of it stays
            let mut all = was.map().expect("it is a part").clone();
            now.write()
                .map()
                .expect("it is a part")
                .iter()
                .for_each(|(k, v)| all.set(k, v.clone()));
            if now.on == 0 {
                all.take("on");
            }
            Value::Map(all)
        };
        Some(found.into_iter().enumerate().map(one).collect())
    };
    let nearest = |was: &Value| others(was)?.into_iter().next();
    let scene = edit.state.scene.clone();
    let takes = kinds().iter().chain(scene.assets().into_iter().map(|a| &a.kind));
    for kind in takes {
        let parts = kind.settings.iter().filter(|s| matches!(s.kind, Kind::Parts));
        for (setting, id) in parts.flat_map(|s| scene.nodes_typed(&kind.id).map(move |id| (s, id))) {
            let Some(was) = scene.nodes().get(id).and_then(|n| n.setting(&setting.id)) else {
                continue;
            };
            let takes_all = ["edges", "faces"].contains(&&*setting.id);
            let now = was.changed(&[], &mut |v| match v {
                Value::List(all) if takes_all && all.iter().any(|v| others(v).is_some()) => {
                    let all = all.iter().flat_map(|v| others(v).unwrap_or_else(|| vec![v.clone()]));
                    Some(Value::List(all.collect()))
                }
                v @ Value::Map(_) => nearest(v),
                _ => None,
            });
            if let (Some(now), Ok(mut node)) = (now, edit.node(id)) {
                node.set(&setting.id, now);
                edit.put_node(id, node);
            }
        }
    }
    parts::change_hidden(edit, nearest);
    crate::rulers::change_parts(edit, nearest);
    let picked: Arc<[Anchor]> = edit
        .state
        .parts
        .iter()
        .map(|p| {
            nearest(&p.write())
                .and_then(|now| Anchor::read(&now).ok())
                .unwrap_or_else(|| p.clone())
        })
        .collect();
    edit.state.parts = picked;
}
