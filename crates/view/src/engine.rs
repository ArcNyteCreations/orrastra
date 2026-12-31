// SPDX-License-Identifier: GPL-3.0-or-later
//! What the picture engine gets of what the view shows.

use std::collections::HashMap;
use std::sync::Arc;

use orrastra_render::{Form, Material, Rows, Subject, Thing};
use orrastra_scene::Matrix;

use crate::parts::{Bodies, Parts, Source};

impl Parts {
    /// All shapes, as the engine knows them, by the light of an even sky. A thing's id is its place in [`Parts::all`]. What the engine has
    /// no steps for, such as a smooth surface, is not in it yet, and neither are meshes and copies of them.
    pub fn subject(&self) -> Subject {
        let (mut forms, mut things) = (vec![], vec![]);
        // objects of the same shape share its forms
        let mut known = HashMap::<*const Bodies, u32>::new();
        for (id, part) in self.all.iter().enumerate() {
            let own = part.shape.forms();
            let first = *known.entry(Arc::as_ptr(&part.shape)).or_insert_with(|| {
                forms.extend(own.iter().map(|(form, _)| form.clone()));
                (forms.len() - own.len()) as u32
            });
            for (form, (_, places)) in (first..).zip(own) {
                things.extend(places.iter().map(|own| Thing {
                    form,
                    place: rows(&part.place, own),
                    material: id as u32,
                    id: id as u32,
                }));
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

impl Bodies {
    /// What the engine draws of it, and where each part stands in the shape's space.
    fn forms(&self) -> &[(Arc<Form>, Vec<Rows>)] {
        self.forms.get_or_init(|| {
            let Source::Shape(shape) = &self.from else {
                return vec![];
            };
            Form::all_of(shape)
        })
    }
}

/// From a form's own space to the world.
fn rows(place: &Matrix, own: &Rows) -> Rows {
    std::array::from_fn(|r| {
        let on = |c: usize| (0..3).map(|k| place.turn[r][k] * own[k][c]).sum::<f64>();
        [on(0), on(1), on(2), on(3) + place.at[r]]
    })
}
