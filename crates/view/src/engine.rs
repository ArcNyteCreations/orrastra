// SPDX-License-Identifier: GPL-3.0-or-later
//! What the picture engine gets of what the view shows.

use std::collections::HashMap;
use std::sync::Arc;

use orrastra_render::{Material, Rows, Subject, Thing};
use orrastra_scene::Matrix;

use crate::body::Body;
use crate::parts::{MM, Parts};

impl Parts {
    /// All that is drawn of a scene, as the engine knows it, by the light of an even sky. A thing's id is its place in [`Parts::all`],
    /// the same for all copies in it.
    pub fn subject(&self) -> Subject {
        let (mut forms, mut known) = (vec![], HashMap::<*const Body, Option<u32>>::new());
        let mut things = vec![];
        for (id, part) in self.all.iter().enumerate() {
            for placed in &part.shape.bodies {
                let form = *known.entry(Arc::as_ptr(&placed.body)).or_insert_with(|| {
                    forms.push(Arc::new(placed.body.form()?));
                    Some(forms.len() as u32 - 1)
                });
                let Some(form) = form else { continue };
                let unit = f64::from(placed.body.unit) / MM;
                let thing = |place: &Matrix| Thing {
                    form,
                    place: rows(place, unit),
                    material: id as u32,
                    id: id as u32,
                };
                match &placed.crowd {
                    Some(crowd) => {
                        let copies = 0..crowd.spots.len() as u32;
                        things.extend(copies.map(|i| thing(&part.place.of(&crowd.place(i, placed.at)))));
                    }
                    None => things.push(thing(&part.place.of(&Matrix::moved(placed.at)))),
                }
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
fn rows(place: &Matrix, unit: f64) -> Rows {
    std::array::from_fn(|r| {
        let [x, y, z] = place.turn[r].map(|x| x * unit);
        [x, y, z, place.at[r]]
    })
}
