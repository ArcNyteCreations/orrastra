// SPDX-License-Identifier: GPL-3.0-or-later
//! What the picture engine gets of what the view shows.

use std::collections::HashMap;
use std::sync::Arc;

use orrastra_render::{Material, Rows, Subject, Thing};
use orrastra_scene::Matrix;

use crate::body::Body;
use crate::parts::{MM, Parts};

impl Parts {
    /// All shapes that are recipes, as the engine knows them, by the light of an even sky. A thing's id is its place in
    /// [`Parts::all`]. Meshes, and copies of them, are not in it yet.
    pub fn subject(&self) -> Subject {
        let (mut forms, mut known) = (vec![], HashMap::<*const Body, Option<u32>>::new());
        let mut things = vec![];
        for (id, part) in self.all.iter().enumerate() {
            for placed in &part.shape.bodies {
                let form = *known.entry(Arc::as_ptr(&placed.body)).or_insert_with(|| {
                    forms.push(Arc::new(placed.body.form()?));
                    Some(forms.len() as u32 - 1)
                });
                let Some(form) = form.filter(|_| placed.crowd.is_none()) else {
                    continue;
                };
                let unit = f64::from(placed.body.unit) / MM;
                things.push(Thing {
                    form,
                    place: rows(&part.place, placed.at, unit),
                    material: id as u32,
                    id: id as u32,
                });
            }
        }
        Subject {
            forms,
            things,
            materials: self.all.iter().map(|p| Material { color: p.color }).collect(),
            sun: None,
            sky: [1.0; 3],
        }
    }
}

/// From a body's own space to the world.
fn rows(place: &Matrix, at: [f64; 3], unit: f64) -> Rows {
    std::array::from_fn(|r| {
        let turn = place.turn[r];
        let there = place.at[r] + (0..3).map(|k| turn[k] * at[k]).sum::<f64>();
        [turn[0] * unit, turn[1] * unit, turn[2] * unit, there]
    })
}
