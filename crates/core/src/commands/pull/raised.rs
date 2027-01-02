// SPDX-License-Identifier: GPL-3.0-or-later
//! Extrude and inset on a free shape: they change its points and faces, so what comes of them can be pulled like the rest of it.

use std::collections::BTreeMap;

use anyhow::{Context, Result, bail, ensure};
use orrastra_field::{Parted, Raise, dot};
use orrastra_nodes::{Anchor, read_cage, write_cage};
use orrastra_scene::{Name, Node, Turn, V3, Value, after, back, flipped, neat, sized, unit, volume, way};

use super::super::mirrored::parts_of;
use super::cages::{CAGE, written};
use super::parted::{Lies, moves_over};
use crate::steps::Steps;
use crate::{Edit, State};

/// What is asked of picked faces.
#[derive(Clone, Copy)]
pub(in crate::commands) struct Asked {
    pub distance: f64,
    pub inset: f64,
    pub together: bool,
    /// Only the picked side of a mirrored part.
    pub one_side: bool,
    /// A rim is meant, and as long as it has no width yet a face that can't go without one stays.
    pub rim: bool,
}

/// A free shape some of whose faces are picked, seen in meters of the world.
struct Free {
    step: Name,
    title: String,
    node: Node,
    lies: Lies,
    /// As it is written, and in the world.
    points: [Vec<V3>; 2],
    /// From the world back to its own axes.
    inward: Turn,
    made: Parted,
    faces: Vec<u32>,
    /// One of them is folded: a step on top of it can't take it as a whole.
    folds: bool,
}

impl Free {
    /// None when these aren't faces of one free shape.
    fn of(edit: &Edit, object: &Name, step: &Name, parts: &[Anchor]) -> Result<Option<Free>> {
        let Ok(node) = edit.node(step) else { return Ok(None) };
        if *node.kind != *CAGE {
            return Ok(None);
        }
        let title = edit.state.scene.title(step);
        let lies = Lies::of(edit, object, step, &parts[0])?;
        let turn = lies.world;
        // seen in a mirror all is as large, and its faces go round the way they should
        let turn = match volume(&turn) < 0.0 {
            true => after(&sized([-1.0, 1.0, 1.0]), &turn),
            false => turn,
        };
        let inward =
            back(&turn).with_context(|| format!("{title} is scaled flat, so nothing can be made out of its faces"))?;
        let (mut points, all) = read_cage(&written(&node)).with_context(|| format!("{title} can't be changed"))?;
        let own: Vec<V3> = points.iter().map(|p| p.at).collect();
        points.iter_mut().for_each(|p| p.at = way(&turn, p.at));
        let seen = points.iter().map(|p| p.at).collect();
        let mut faces = vec![];
        for part in parts {
            let side = &part.handle.of[0].side;
            let found = all.iter().position(|f| *f.id == **side);
            let found = found.with_context(|| format!("{title} has no face {side} any more"))? as u32;
            if !faces.contains(&found) {
                faces.push(found);
            }
        }
        let folds = faces.iter().any(|f| !all[*f as usize].flats.is_empty());
        Ok(Some(Free {
            step: step.clone(),
            title,
            node,
            lies,
            points: [own, seen],
            inward,
            made: Parted::new(points, all),
            faces,
            folds,
        }))
    }

    /// Whether a later step of the object hangs on one of the faces, or on an edge that ends at one, or cuts without saying where. Such a
    /// step does not go along with new points, and one on top of all goes around it.
    fn holds(&self, edit: &Edit, object: &Name) -> bool {
        let scene = &edit.state.scene;
        let Some(last) = scene.objects().get(object).and_then(|o| o.node().cloned()) else {
            return false;
        };
        let all = &self.made.faces;
        let beside = |side: &str, face: &orrastra_field::CageFace| {
            let other = all.iter().find(|f| *f.id == *side);
            other.is_some_and(|f| f.around.iter().any(|p| face.around.contains(p)))
        };
        let is_on = |part: &Anchor| {
            let own = part.handle.of.iter().filter(|f| *f.by == *self.step);
            let sides: Vec<&str> = own.map(|f| f.side.as_str()).collect();
            self.faces.iter().map(|f| &all[*f as usize]).any(|face| {
                sides.contains(&&*face.id) || sides.len() > 1 && sides.iter().all(|side| beside(side, face))
            })
        };
        let rows = Steps::of(scene, &last).rows;
        let nodes = rows.iter().filter(|row| row.id != self.step);
        let mut nodes = nodes
            .filter_map(|row| scene.nodes().get(&row.id))
            .filter(|n| !n.muted());
        nodes.any(|node| {
            let parts = parts_of(node);
            let cuts = match &*node.kind {
                "field_boolean" => node
                    .setting("mode")
                    .and_then(Value::text)
                    .is_some_and(|mode| *mode != *"union"),
                "cut" => parts.is_empty(),
                _ => false,
            };
            cuts || parts.iter().any(is_on)
        })
    }

    /// How far the faces go out of their side, in place of out of the shape.
    fn far(&self, part: &Anchor, distance: f64) -> f64 {
        let side = &part.handle.of[0].side;
        let face = self.made.faces.iter().find(|f| *f.id == **side);
        let points = || self.made.points.iter().zip(&self.points[0]);
        let own: Vec<_> = points()
            .map(|(p, at)| orrastra_field::CagePoint { at: *at, ..p.clone() })
            .collect();
        let out = face.map(|f| way(&self.lies.there.turn, f.normal(&own)));
        match out.zip(part.out) {
            Some((a, b)) if dot(a, b) < 0.0 => -distance,
            _ => distance,
        }
    }

    /// Where the places that were picked go with their faces, along its own axes.
    fn goes(&self, parts: &[Anchor], far: f64) -> Vec<V3> {
        let faces = &self.made.faces;
        let out = |part: &Anchor| {
            let face = faces.iter().find(|f| *f.id == *part.handle.of[0].side)?;
            unit(face.normal(&self.made.points))
        };
        let goes = parts.iter().map(|part| {
            let by = way(&self.inward, out(part).unwrap_or_default().map(|x| far * x));
            std::array::from_fn(|k| part.rest[k] + by[k])
        });
        goes.collect()
    }

    /// The new points go back into its own axes, and into the scene. `goes` is where the picked places of the faces are now.
    fn put(mut self, edit: &mut Edit, parts: &[Anchor], goes: &[V3]) -> Vec<Anchor> {
        for (i, point) in self.made.points.iter_mut().enumerate() {
            let stays = self.points[1].get(i).is_some_and(|was| *was == point.at);
            point.at = match stays {
                true => self.points[0][i],
                false => way(&self.inward, point.at).map(neat),
            };
        }
        self.node.set("cage", write_cage(&self.made.points, &self.made.faces));
        edit.put_node(&self.step, self.node);
        moves_over(edit, &self.step, &self.made, &self.lies.there);
        // the same faces are picked where they are now, so the next one goes on from there
        let now = parts.iter().zip(goes).map(|(part, goes)| {
            let goes = self.made.nearest(&part.handle.of[0].side, *goes).map(|rest| {
                let by: V3 = std::array::from_fn(|k| rest[k] - part.rest[k]);
                // each of several copies has axes of its own
                let by = part
                    .axes
                    .map_or_else(|| way(&self.lies.there.turn, by), |axes| way(&flipped(&axes), by));
                (rest, std::array::from_fn(|k| part.at[k] + by[k]))
            });
            let (rest, at) = goes.unwrap_or((part.rest, part.at));
            Anchor {
                rest,
                at,
                ..part.clone()
            }
        });
        now.collect()
    }
}

/// The picked faces of an object, by the step that made them.
fn by_step(faces: &[Anchor]) -> BTreeMap<Name, Vec<Anchor>> {
    let mut all: BTreeMap<Name, Vec<Anchor>> = BTreeMap::new();
    for face in faces {
        all.entry(Name::from(&*face.handle.of[0].by))
            .or_default()
            .push(face.clone());
    }
    all
}

/// Changes the free shapes that the faces are of, and gives these faces as they are then. None when a step on top of the object does it
/// better: nothing is changed then.
pub(in crate::commands) fn raise(
    edit: &mut Edit,
    object: &Name,
    faces: &[Anchor],
    asked: Asked,
) -> Result<Option<Vec<Anchor>>> {
    let Asked { distance, inset, .. } = asked;
    let mut all = vec![];
    for (step, parts) in by_step(faces) {
        if let Some(free) = Free::of(edit, object, &step, &parts)? {
            all.push((free, parts));
        }
    }
    let folds = all.iter().any(|(free, _)| free.folds);
    let is_all = all.iter().map(|(_, parts)| parts.len()).sum::<usize>() == faces.len();
    let one_side = asked.one_side && faces.iter().any(|f| !f.handle.of[0].copies.is_empty());
    let holds = |(free, _): &(Free, _)| free.node.locked("cage") || distance != 0.0 && free.holds(edit, object);
    if !folds && (!is_all || one_side || inset < 0.0 || all.iter().any(holds)) {
        return Ok(None);
    }
    for (free, _) in &all {
        let title = &free.title;
        ensure!(
            !free.node.locked("cage"),
            "{title} is locked. Right-click it to unlock it"
        );
    }
    ensure!(
        is_all,
        "A folded face goes only together with others of the same free shape. Pick them one after the other"
    );
    ensure!(
        !one_side,
        "This face is folded, and then both sides of a mirrored part change together"
    );
    ensure!(
        inset >= 0.0,
        "This face is folded, and can have a rim only on its inside"
    );
    let mut now = vec![];
    for (mut free, parts) in all {
        let how = Raise {
            far: free.far(&parts[0], distance),
            inset,
            together: asked.together,
        };
        let goes = free.goes(&parts, how.far);
        if !folds {
            if free.made.raise(&free.faces.clone(), how).is_none() {
                return Ok(None); // it comes out on the other side: a step makes a hole of it
            }
        } else {
            match free.made.raise_most(&free.faces.clone(), how) {
                Some(1.0) => {}
                Some(share) if share > 0.0 => {
                    edit.say(format!(
                        "{} stops here: a folded face makes no hole through it",
                        free.title
                    ));
                }
                _ if asked.rim && inset == 0.0 => return Ok(Some(faces.to_vec())),
                _ => bail!(
                    "This face is folded, and can't go in as a whole here. Leave a rim around it, or pull it with G"
                ),
            }
        }
        now.push((free, parts, goes));
    }
    let now = now
        .into_iter()
        .flat_map(|(free, parts, goes)| free.put(edit, &parts, &goes));
    Ok(Some(now.collect()))
}

/// How wide a rim there is room for around folded faces, of which the shape itself can't tell that. In the world.
pub fn folded_room(state: &State, faces: &[Anchor], together: bool) -> Option<f64> {
    let edit = Edit::new(state.clone());
    let object = faces.first()?.object.clone()?;
    let all = by_step(faces).into_iter().map(|(step, parts)| {
        let free = Free::of(&edit, &object, &step, &parts).ok()??;
        free.folds.then(|| free.made.room(&free.faces, together))
    });
    all.collect::<Option<Vec<f64>>>()?.into_iter().reduce(f64::min)
}
