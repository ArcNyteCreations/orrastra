// SPDX-License-Identifier: GPL-3.0-or-later
//! Levels of detail as the picture engine asks for them: a patch is a branch, and so is each copy that one lists.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use orrastra_levels::{Levels, MeshKind, Spot};
use orrastra_render::trials::within;
use orrastra_render::{Branch, Detail, Form, Kind, Point, Rows};

use crate::parts::MM;

/// What a mesh takes on the card: for each point, and for each triangle with its box and its place in the trees.
const POINT: u64 = 16;
const TRIANGLE: u64 = 130;

pub(crate) struct Deep {
    /// The geometry and all things in it, each once.
    all: Vec<Arc<Levels>>,
    /// Of each, where its things are in `all`.
    things: Vec<Vec<u32>>,
}

impl Deep {
    pub fn new(levels: &Arc<Levels>) -> Deep {
        let (mut all, mut things) = (vec![levels.clone()], vec![]);
        let mut known = HashMap::from([(Arc::as_ptr(levels), 0)]);
        while let Some(levels) = all.get(things.len()).cloned() {
            let number = |thing: &Arc<Levels>| {
                *known.entry(Arc::as_ptr(thing)).or_insert_with(|| {
                    all.push(thing.clone());
                    all.len() as u32 - 1
                })
            };
            things.push(levels.things.iter().map(number).collect());
        }
        Deep { all, things }
    }

    /// How many corners all of it has, each thing counted once.
    pub fn corners(&self) -> u64 {
        self.all.iter().map(|levels| levels.whole_corners()).sum()
    }

    /// A patch whose middle stands here, with lengths in millimeters from there.
    fn branch(&self, which: u32, i: usize, place: Rows) -> Branch {
        let levels = &self.all[which as usize];
        let patch = &levels.patches[i];
        let (mut points, mut corners) = (0, 0);
        for mesh in patch.meshes() {
            points += u64::from(mesh.many_points);
            corners += u64::from(mesh.many_corners) / mesh.kind as u64;
        }
        Branch {
            place,
            low: patch.low.map(|x| x * MM as f32),
            high: patch.high.map(|x| x * MM as f32),
            off: patch.error * MM as f32,
            key: levels.block(i).sum().0,
            bytes: points * POINT + corners * TRIANGLE,
            own: [which, i as u32],
        }
    }
}

impl Detail for Deep {
    fn whole(&self) -> Option<Branch> {
        let [x, y, z] = self.all[0].patches.first()?.middle;
        let unit = 1.0 / MM;
        let place = [[unit, 0.0, 0.0, x], [0.0, unit, 0.0, y], [0.0, 0.0, unit, z]];
        Some(self.branch(0, 0, place))
    }

    fn finer(&self, branch: &Branch) -> Result<Vec<Branch>> {
        let [which, i] = branch.own;
        let levels = &self.all[which as usize];
        let patch = &levels.patches[i as usize];
        if patch.copies == 0 {
            let moved = |finer: usize| {
                let to: [f64; 3] = std::array::from_fn(|k| (levels.patches[finer].middle[k] - patch.middle[k]) * MM);
                let mut place = branch.place;
                place
                    .iter_mut()
                    .for_each(|row| row[3] += (0..3).map(|k| row[k] * to[k]).sum::<f64>());
                self.branch(which, finer, place)
            };
            return Ok(patch.finer().map(moved).collect());
        }
        let held = levels.read(i as usize)?;
        let mut all = Vec::with_capacity(patch.copies as usize);
        for group in held.groups() {
            let thing = self.things[which as usize][group.thing as usize];
            if self.all[thing as usize].patches.is_empty() {
                continue;
            }
            // a spot says where the middle of the thing's first patch stands
            let spots = &held.spots()[group.first as usize..][..group.many as usize];
            let stands = |spot: &Spot| within(&branch.place, &spot.map(|row| row.map(f64::from)));
            all.extend(spots.iter().map(|spot| self.branch(thing, 0, stands(spot))));
        }
        Ok(all)
    }

    fn forms(&self, branch: &Branch, bare: bool) -> Result<Vec<Form>> {
        let [which, i] = branch.own;
        let held = self.all[which as usize].read(i as usize)?;
        let mut forms = vec![];
        for mesh in held.patch.meshes() {
            let points = held.points(&mesh).iter().map(|p| {
                let mut point: Point = bytemuck::cast(*p);
                point.at = point.at.map(|x| x * MM as f32);
                point
            });
            let points: Vec<Point> = points.collect();
            let corners = if bare { held.surface(&mesh) } else { held.corners(&mesh) };
            let form = match mesh.kind {
                MeshKind::Triangles => Form::plain(Kind::Triangles, &points, corners.as_chunks::<3>().0),
                MeshKind::Lines => Form::plain(Kind::Lines, &points, corners.as_chunks::<2>().0),
                MeshKind::Dots => Form::plain(Kind::Dots, &points, corners.as_chunks::<1>().0),
            };
            forms.extend(form?);
        }
        Ok(forms)
    }
}
