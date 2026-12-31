// SPDX-License-Identifier: GPL-3.0-or-later
//! What the picture engine gets of what the view shows.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use orrastra_nodes::{Results, Time, Want};
use orrastra_render::{Object, Rows, Subject, Thing};
use orrastra_scene::{Material, Matrix, Name, Scene, matter};

use crate::body::Body;
use crate::materials::{Materials, Of};
use crate::parts::{self, MM, Parts};

impl Parts {
    /// All shapes that are recipes, as the engine knows them, by the light of an even sky, each made of what `scene` says. A
    /// thing's id is its place in [`Parts::all`]. Geometry, which has levels, is not in it yet.
    ///
    /// `results` has what [`Parts::looks`] wants. What of the materials can't be drawn as it says comes beside it, in words.
    pub fn subject(&self, scene: &Scene, results: &Results) -> (Subject, Vec<String>) {
        let (mut forms, mut known) = (vec![], HashMap::<*const Body, u32>::new());
        let mut things = vec![];
        let (mut objects, mut materials) = (vec![], Materials::new(results));
        for (id, part) in self.all.iter().enumerate() {
            let object = scene.objects().get(&part.object);
            let own = object.is_some_and(|o| scene.has_material(o));
            let boxes = part.shape.bodies.iter().map(|b| b.bounds);
            let around = boxes.reduce(|[a, b], [c, d]| {
                [
                    std::array::from_fn(|k| a[k].min(c[k])),
                    std::array::from_fn(|k| b[k].max(d[k])),
                ]
            });
            let [low, high] = around.unwrap_or_default().map(|p| p.map(|x| x as f32));
            objects.push(Object {
                place: rows(&part.place, [0.0; 3], 1.0),
                low,
                high,
                random: chance(&part.object),
                ..Object::default()
            });
            for placed in &part.shape.bodies {
                let parts::Look::Recipe(body, at) = &placed.look else {
                    continue;
                };
                // where the object names none, its shape may say what its parts are of
                let said = placed.made_of.as_ref().filter(|_| !own);
                let material = match said.and_then(|said| matter(said)) {
                    Some(of) => materials.index(Of::Matter(of.id), || Material::new(of.name, of)),
                    None => {
                        let usual = || (None, Material::usual());
                        let (id, material) = object.map_or_else(usual, |o| scene.material_of(o));
                        materials.index(Of::Scene(id.cloned()), || material.clone())
                    }
                };
                let form = *known.entry(Arc::as_ptr(body)).or_insert_with(|| {
                    forms.push(Arc::new(body.form()));
                    forms.len() as u32 - 1
                });
                let unit = f64::from(body.unit) / MM;
                things.push(Thing {
                    form,
                    place: rows(&part.place, *at, unit),
                    material,
                    id: id as u32,
                    object: id as u32,
                });
            }
        }
        let subject = Subject {
            forms,
            things,
            objects,
            materials: materials.all,
            sun: None,
            sky: [1.0; 3],
        };
        (subject, materials.wrong)
    }

    /// What has to be worked out to know how the materials look, beside [`Parts::wants`]. Only the picture engine asks for it.
    pub fn looks(scene: &Scene, time: Time) -> Vec<Want> {
        let used = crate::parts::seen(scene, time).map(|(_, object)| scene.material_of(object));
        let used: HashMap<_, _> = used.collect(); // each once, of a thousand objects
        let feeds = used.values().flat_map(|m| m.feeds());
        let nodes = feeds.filter_map(|(_, node, _)| Some(scene.nodes().full(node)?.0));
        let nodes: BTreeSet<&Name> = nodes.collect();
        let want = |node: &Name| Want {
            node: node.clone(),
            facts: false,
        };
        nodes.into_iter().map(want).collect()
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

/// A number from 0 to 1 that an object keeps, so that no two look the same.
fn chance(object: &Name) -> f32 {
    let sum = blake3::hash(object.as_bytes());
    let [a, b, c, ..] = *sum.as_bytes();
    f32::from(a) / 256.0 + f32::from(b) / 65536.0 + f32::from(c) / 16_777_216.0
}
