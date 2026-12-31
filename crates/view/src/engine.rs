// SPDX-License-Identifier: GPL-3.0-or-later
//! What the picture engine gets of what the view shows.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use orrastra_levels::{Levels, MeshKind};
use orrastra_render::{Form, Kind, Material, Point, Rows, Subject, Thing};
use orrastra_scene::Matrix;

use crate::body::Body;
use crate::meet::copy_place;
use crate::parts::{Look, MM, Parts};

impl Parts {
    /// All that is drawn of a scene, as the engine knows it, by the light of an even sky. A thing's id is its place in [`Parts::all`],
    /// the same for all copies in it. Geometry comes as it is, without its plainer patches, and may be read from the disk: for jobs
    /// only.
    pub fn subject(&self) -> Result<Subject> {
        let mut all = Gathered::default();
        for (id, part) in self.all.iter().enumerate() {
            for placed in &part.shape.bodies {
                match &placed.look {
                    Look::Recipe(body, at) => all.recipe(body, &part.place.of(&Matrix::moved(*at)), id as u32),
                    Look::Levels(levels, None) => all.levels(levels, &part.place, id as u32)?,
                    Look::Levels(levels, Some(inner)) => all.levels(levels, &part.place.of(inner), id as u32)?,
                }
            }
        }
        Ok(Subject {
            forms: all.forms,
            things: all.things,
            materials: self.all.iter().map(|p| Material { color: p.color }).collect(),
            sun: None,
            sky: [1.0; 3],
        })
    }
}

/// Each form is there once, however often it is seen.
#[derive(Default)]
struct Gathered {
    forms: Vec<Arc<Form>>,
    things: Vec<Thing>,
    recipes: HashMap<*const Body, u32>,
    geometries: HashMap<*const Levels, Arc<Geometry>>,
}

/// What a geometry is for the engine.
struct Geometry {
    /// Its own triangles, lines and dots.
    forms: Vec<u32>,
    /// Its copies: of which of its things, and where that stands in it.
    copies: Vec<(usize, Matrix)>,
}

impl Gathered {
    fn form(&mut self, form: Form) -> u32 {
        self.forms.push(Arc::new(form));
        self.forms.len() as u32 - 1
    }

    fn recipe(&mut self, body: &Arc<Body>, place: &Matrix, id: u32) {
        let form = match self.recipes.get(&Arc::as_ptr(body)) {
            Some(form) => *form,
            None => {
                let form = self.form(body.form());
                self.recipes.insert(Arc::as_ptr(body), form);
                form
            }
        };
        self.thing(form, place, f64::from(body.unit) / MM, id);
    }

    fn thing(&mut self, form: u32, place: &Matrix, unit: f64, id: u32) {
        self.things.push(Thing {
            form,
            place: rows(place, unit),
            material: id,
            id,
        });
    }

    fn levels(&mut self, levels: &Arc<Levels>, place: &Matrix, id: u32) -> Result<()> {
        // of one that is flat there is nothing to see, as in the view
        if levels.patches.is_empty() || place.back().is_none() {
            return Ok(());
        }
        let geometry = match self.geometries.get(&Arc::as_ptr(levels)) {
            Some(geometry) => geometry.clone(),
            None => {
                let geometry = Arc::new(self.geometry(levels)?);
                self.geometries.insert(Arc::as_ptr(levels), geometry.clone());
                geometry
            }
        };
        let own = place.of(&Matrix::moved(levels.patches[0].middle));
        for form in &geometry.forms {
            self.thing(*form, &own, 1.0 / MM, id);
        }
        for (thing, at) in &geometry.copies {
            self.levels(&levels.things[*thing], &place.of(at), id)?;
        }
        Ok(())
    }

    fn geometry(&mut self, levels: &Levels) -> Result<Geometry> {
        let mut forms = vec![];
        for whole in levels.whole()? {
            // in millimeters, as recipes are
            let mut points: Vec<Point> = bytemuck::allocation::cast_vec(whole.points);
            points.iter_mut().for_each(|p| p.at = p.at.map(|x| x * MM as f32));
            let corners = &whole.corners;
            let form = match whole.kind {
                MeshKind::Triangles => Form::plain(Kind::Triangles, &points, corners.as_chunks::<3>().0),
                MeshKind::Lines => Form::plain(Kind::Lines, &points, corners.as_chunks::<2>().0),
                MeshKind::Dots => Form::plain(Kind::Dots, &points, corners.as_chunks::<1>().0),
            };
            forms.extend(form?.map(|form| self.form(form)));
        }
        let mut copies = vec![];
        for (i, patch) in levels.patches.iter().enumerate() {
            if patch.copies == 0 || !patch.finer().is_empty() {
                continue;
            }
            let held = levels.read(i)?;
            for group in held.groups() {
                let thing = &levels.things[group.thing as usize];
                if thing.patches.is_empty() {
                    continue;
                }
                let spots = &held.spots()[group.first as usize..][..group.many as usize];
                copies.extend(
                    spots
                        .iter()
                        .map(|spot| (group.thing as usize, copy_place(patch, spot, thing))),
                );
            }
        }
        Ok(Geometry { forms, copies })
    }
}

/// From a body's own space to the world.
fn rows(place: &Matrix, unit: f64) -> Rows {
    std::array::from_fn(|r| {
        let [x, y, z] = place.turn[r].map(|x| x * unit);
        [x, y, z, place.at[r]]
    })
}
