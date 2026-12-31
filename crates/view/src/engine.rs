// SPDX-License-Identifier: GPL-3.0-or-later
//! What the picture engine gets of what the view shows.

use std::collections::HashMap;
use std::sync::Arc;

use orrastra_render::{Material, Rows, Subject, Thing};
use orrastra_scene::Matrix;

use crate::body::Body;
use crate::parts::{Look, MM, Parts};

impl Parts {
    /// All shapes that are recipes, as the engine knows them, by the light of an even sky. A thing's id is its place in
    /// [`Parts::all`]. Geometry, which has levels, is not in it yet.
    pub fn subject(&self) -> Subject {
        let (mut forms, mut known) = (vec![], HashMap::<*const Body, u32>::new());
        let mut things = vec![];
        for (id, part) in self.all.iter().enumerate() {
            for placed in &part.shape.bodies {
                let Look::Recipe(body, at) = &placed.look else {
                    continue;
                };
                let form = *known.entry(Arc::as_ptr(body)).or_insert_with(|| {
                    forms.push(Arc::new(body.form()));
                    forms.len() as u32 - 1
                });
                let unit = f64::from(body.unit) / MM;
                things.push(Thing {
                    form,
                    place: rows(&part.place, *at, unit),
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
