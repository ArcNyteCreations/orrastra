// SPDX-License-Identifier: GPL-3.0-or-later
//! Pulling the points of a free shape: each goes alone, nothing stops it, and a face that isn't flat any more folds.

use std::collections::{BTreeSet, HashMap, HashSet};

use anyhow::{Context, Result, anyhow, bail, ensure};
use orrastra_field::{Cage, CageFace, CagePoint, HandleKind, add, dot, long, scale, sub};
use orrastra_nodes::{Anchor, drawn_outline, read_cage, write_cage};
use orrastra_scene::{Name, Node, V3, Value, neat, unit};

use super::super::Args;
use super::{Solid, free};
use crate::Edit;
use crate::steps::Steps;

/// The type of node that is one.
pub(super) const CAGE: &str = "cage";

/// What is held of one, and how far it goes along the solid's own axes.
pub(super) struct Held {
    pub kind: HandleKind,
    /// The faces that meet there.
    pub sides: Vec<String>,
    pub rest: V3,
    pub goes: V3,
}

/// The solid that a corner or an edge is of becomes a free shape in the same step, so that it can go alone. All names stay.
pub(super) fn frees(edit: &mut Edit, part: &Anchor, by: V3) -> Result<()> {
    let id = part.handle.of[part.on].by.clone();
    if part.handle.kind == HandleKind::Face || by == [0.0; 3] || id.contains('/') {
        return Ok(());
    }
    let Ok(mut node) = edit.node(&id) else { return Ok(()) };
    if *node.kind == *CAGE {
        return Ok(());
    }
    let solid = Solid::new(edit, &mut node, part)?;
    let (points, faces) = made_from(&solid)?;
    let (title, sleeps) = (
        solid.title.clone(),
        solid.driven.iter().any(|s| ["size", "off"].contains(&&**s)),
    );
    node.set_kind(CAGE);
    node.set("cage", write_cage(&points, &faces));
    edit.put_node(&id, node);
    let sleeps = if sleeps {
        " What changes its size by itself sleeps until it goes Back to a Box."
    } else {
        ""
    };
    edit.say(format!(
        "{title} is now a free shape. Its size is under Dimensions.{sleeps}"
    ));
    Ok(())
}

/// The points and faces of a box or an outline as it is now.
fn made_from(solid: &Solid) -> Result<(Vec<CagePoint>, Vec<CageFace>)> {
    let title = &solid.title;
    let is_box = *solid.node.kind == *"field_box";
    ensure!(
        is_box || *solid.node.kind == *"field_outline",
        "Only corners and edges of a box or of an outline can go alone yet, and {title} is neither"
    );
    let rounds = ["corner_radius", "corner", "cap"];
    ensure!(
        rounds.iter().all(|id| solid.number(id) == 0.0),
        "{title} has round or beveled edges of its own, and a corner can't go alone then. Set them to 0, and bevel it in a step after it"
    );
    ensure!(
        is_box
            || ["wall", "turn"].iter().all(|id| solid.number(id) == 0.0)
                && ["copies", "mirror"].iter().all(|id| solid.word(id) == "none"),
        "{title} has a wall, a turn, copies or a mirror, and a corner can't go alone then"
    );
    free(
        title,
        "Size",
        solid.node.locked("size") || solid.node.locked("off"),
        false,
    )?;
    let read = |name: &str| <V3>::try_from(solid.list(name)).map_err(|_| anyhow!("{title} has no {name}"));
    let (half, off) = (read("size")?.map(|x| 0.5 * x), read("off")?);
    match solid.outline() {
        None | Some("box") => Ok(Cage::block(half, off)),
        Some("drawn") => {
            let lines = drawn_outline(&solid.word("points"))?;
            let [line] = lines.as_slice() else {
                bail!("{title} has a hole in its outline, and a corner can't go alone then");
            };
            ensure!(
                line.points.iter().all(|p| p[2] == 0.0),
                "{title} has a round side, and a corner can't go alone then"
            );
            let (at, names) = (&line.points, &line.names);
            let (n, along) = (at.len() as u32, solid.ways()[2]);
            let ends = [-half[along], half[along]];
            let places = ends
                .iter()
                .flat_map(|end| at.iter().map(|[u, v, _]| solid.own([*u, *v, *end])));
            let points = places.enumerate().map(|(i, place)| CagePoint {
                id: i.to_string().into(),
                at: add(place, off).map(neat),
            });
            let face = |id: String, around: Vec<u32>| CageFace {
                id: id.into(),
                around,
                flats: vec![],
            };
            let axis = ["x", "y", "z"][along];
            let sides = (0..n).map(|i| {
                let k = (i + 1) % n;
                let id = match names.get(i as usize) {
                    Some(way) if way.starts_with(['+', '-']) => way.to_string(),
                    Some(id) => format!("s{id}"),
                    None => format!("s{i}"),
                };
                face(id, vec![i, k, k + n, i + n])
            });
            let ends = [
                face(format!("+{axis}"), (n..2 * n).collect()),
                face(format!("-{axis}"), (0..n).rev().collect()),
            ];
            Ok((points.collect(), sides.chain(ends).collect()))
        }
        _ => bail!("{title} is round or has equal sides, and a corner can't go alone then"),
    }
}

/// Its points and faces as they are in the scene.
fn written(node: &Node) -> Value {
    let usual = || Some(orrastra_scene::kind(CAGE)?.setting("cage")?.default.clone());
    node.setting("cage").cloned().or_else(usual).unwrap_or(Value::Null)
}

/// The way a face of it faces, along its own axes.
pub(super) fn faces(solid: &Solid, side: &str) -> Result<V3> {
    let (points, faces) = read_cage(&written(solid.node))?;
    let face = faces.iter().find(|f| *f.id == *side);
    let face = face.with_context(|| format!("{} has no face {side} any more", solid.title))?;
    unit(face.normal(&points)).with_context(|| format!("This face of {} has no size, so it faces nowhere", solid.title))
}

pub(super) fn pull(edit: &mut Edit, step: &Name, held: &[Held], turn: bool) -> Result<()> {
    let mut node = edit.node(step)?;
    let title = edit.state.scene.title(step);
    ensure!(!node.locked("cage"), "{title} is locked. Right-click it to unlock it");
    let (mut points, mut faces) = read_cage(&written(&node)).with_context(|| format!("{title} can't be pulled"))?;
    let was = points.clone();
    // points and edges go with the hand. What only a face holds goes as far as each of its faces does, out of it
    let mut goes: HashMap<u32, V3> = HashMap::new();
    let mut asks: HashMap<u32, Vec<(V3, f64)>> = HashMap::new();
    for one in held {
        let all = points_of(one, &was, &faces).with_context(|| {
            format!("{title} goes through itself here, and has no point to hold. Pull a corner of it beside this")
        })?;
        for i in all {
            match one.sides.as_slice() {
                [face] => {
                    let face = faces.iter().find(|f| *f.id == **face).expect("it has points");
                    let out = unit(face.normal(&was)).unwrap_or_default();
                    asks.entry(i).or_default().push((out, dot(out, one.goes)));
                }
                _ => {
                    goes.entry(i).or_insert(one.goes);
                }
            }
        }
    }
    for (i, asks) in asks {
        goes.entry(i).or_insert_with(|| meets(&asks));
    }
    for (i, by) in &goes {
        let at = &mut points[*i as usize].at;
        *at = add(*at, *by).map(neat);
    }
    ensure!(points.iter().flat_map(|p| p.at).all(f64::is_finite), "That is too far");
    for face in &mut faces {
        let moved = face.around.iter().filter(|i| goes.contains_key(i)).count();
        let first = goes.get(&face.around[0]);
        let as_one = moved == face.around.len() && face.around.iter().all(|i| goes.get(i) == first);
        if moved > 0 && !(as_one && !turn) {
            let out = folds(face, &was, &points, &goes.keys().copied().collect()) != turn;
            face.fold(&points, out);
        }
    }
    node.set("cage", write_cage(&points, &faces));
    edit.put_node(step, node);
    Ok(())
}

/// The points that are held. None where its faces only cross.
fn points_of(held: &Held, points: &[CagePoint], faces: &[CageFace]) -> Option<BTreeSet<u32>> {
    let sides: Vec<&CageFace> = faces
        .iter()
        .filter(|f| held.sides.iter().any(|s| **s == *f.id))
        .collect();
    let (first, others) = sides.split_first()?;
    let all = || first.around.iter().copied();
    if others.is_empty() {
        return Some(all().collect());
    }
    let common = |i: &u32| others.iter().all(|f| f.around.contains(i));
    let at = |i: u32| points[i as usize].at;
    let off_line = |a: V3, b: V3| {
        let (along, to) = (sub(b, a), sub(held.rest, a));
        let part = (dot(to, along) / dot(along, along).max(f64::MIN_POSITIVE)).clamp(0.0, 1.0);
        long(sub(to, scale(along, part)))
    };
    // where it only crosses itself the same faces meet, and their common point lies elsewhere. What was held before others pulled it
    // may lie off as well, but not on such a line
    let fine = 1e-6 * points.iter().map(|p| long(sub(p.at, points[0].at))).fold(0.0, f64::max);
    let is_there = |far: f64| {
        let crossings = || Cage::new(points.to_vec(), faces.to_vec()).crossings;
        far <= fine || !crossings().iter().any(|[a, b]| off_line(*a, *b) <= fine)
    };
    if held.kind == HandleKind::Point {
        let far = |i: &u32| long(sub(at(*i), held.rest));
        let nearest = all().filter(common).min_by(|a, b| far(a).total_cmp(&far(b)))?;
        return is_there(far(&nearest)).then(|| [nearest].into());
    }
    let n = first.around.len();
    let edges = (0..n).map(|i| [first.around[i], first.around[(i + 1) % n]]);
    let far = |[a, b]: &[u32; 2]| off_line(at(*a), at(*b));
    let edges = edges.filter(|edge| edge.iter().all(common));
    let nearest = edges.min_by(|a, b| far(a).total_cmp(&far(b)))?;
    is_there(far(&nearest)).then(|| nearest.into())
}

/// The shortest way that goes as far as each of these asks, out of its face.
fn meets(asks: &[(V3, f64)]) -> V3 {
    let mut by = [0.0; 3];
    // faces that stand square to each other are done in one round
    for _ in 0..64 {
        for (out, far) in asks {
            by = add(by, scale(*out, far - dot(*out, by)));
        }
    }
    by
}

/// Whether a face is to fold out of the solid: when what was moved lies over the others, and the other way once a person turned it.
fn folds(face: &CageFace, was: &[CagePoint], now: &[CagePoint], moved: &HashSet<u32>) -> bool {
    let before = face.folds_out(was);
    let out = face.normal(was);
    let stays: Vec<u32> = face.around.iter().copied().filter(|i| !moved.contains(i)).collect();
    let goes = face.around.iter().filter(|i| moved.contains(i));
    if stays.len() < 3 {
        let by: f64 = goes
            .map(|i| dot(out, sub(now[*i as usize].at, was[*i as usize].at)))
            .sum();
        return before.unwrap_or(by > 0.0);
    }
    let plane = CageFace {
        id: face.id.clone(),
        around: stays,
        flats: vec![],
    };
    let first = plane.around[0] as usize;
    let normal = plane.normal(was);
    let normal = if dot(normal, out) < 0.0 {
        scale(normal, -1.0)
    } else {
        normal
    };
    let over = |points: &[CagePoint]| -> bool {
        let goes = face.around.iter().filter(|i| moved.contains(i));
        goes.map(|i| dot(normal, sub(points[*i as usize].at, points[first].at)))
            .sum::<f64>()
            > 0.0
    };
    over(now) != before.is_some_and(|before| before != over(was))
}

/// See the command.
pub(super) fn back_to_box(edit: &mut Edit, args: &Args) -> Result<()> {
    let scene = &edit.state.scene;
    let is_cage = |id: &Name| scene.nodes().get(id).is_some_and(|n| *n.kind == *CAGE);
    let given = args.given("nodes")?;
    let steps: Vec<Name> = match given {
        Some(all) => all,
        None => {
            let last = edit
                .state
                .picked
                .iter()
                .filter_map(|o| scene.objects().get(o)?.node().cloned());
            let all = last.flat_map(|last| Steps::of(scene, &last).rows).map(|row| row.id);
            let mut seen = HashSet::new();
            all.filter(|id| is_cage(id) && seen.insert(id.clone())).collect()
        }
    };
    ensure!(!steps.is_empty(), "No free shape is picked");
    if let Some(other) = steps.iter().find(|id| !is_cage(id)) {
        bail!("{} is not a free shape", scene.title(other));
    }
    for step in steps {
        let mut node = edit.node(&step)?;
        let title = edit.state.scene.title(&step);
        ensure!(!node.locked("cage"), "{title} is locked. Right-click it to unlock it");
        let (points, _) = read_cage(&written(&node))?;
        let wide =
            |k: usize, most: fn(f64, f64) -> f64| points.iter().map(|p| p.at[k]).reduce(most).unwrap_or_default();
        let low: V3 = std::array::from_fn(|k| wide(k, f64::min));
        let high: V3 = std::array::from_fn(|k| wide(k, f64::max));
        // what an expression says is said by it again
        let said = ["size", "off"].map(|name| node.has_expression(name));
        node.set_kind("field_box");
        node.unset("cage");
        edit.put_node(&step, node);
        let size: V3 = std::array::from_fn(|k| neat(high[k] - low[k]));
        let off: V3 = std::array::from_fn(|k| neat(0.5 * (low[k] + high[k])));
        for ((name, value), said) in [("size", size), ("off", off)].into_iter().zip(said) {
            if !said {
                edit.set(&step, name, value.into())?;
            }
        }
        edit.say(format!("{title} is a box again, as large as it was"));
    }
    Ok(())
}
