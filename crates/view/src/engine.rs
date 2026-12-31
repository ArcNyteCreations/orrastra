// SPDX-License-Identifier: GPL-3.0-or-later
//! What the picture engine gets of what the view shows.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use orrastra_nodes::{Results, Time, Want};
use orrastra_render::{Form, Kind, Object, Rows, Subject, Thing};
use orrastra_scene::{Material, Matrix, Name, Scene, matter};

use crate::materials::{Materials, Of};
use crate::parts::{Bodies, Parts, Source};

impl Parts {
    /// All shapes, as the engine knows them, by the light of an even sky, each made of what `scene` says. A thing's id is its place in
    /// [`Parts::all`]. What the engine has no steps for, such as a smooth surface, is not in it yet, and neither is geometry, which has levels.
    ///
    /// `results` has what [`Parts::looks`] wants. What of the materials can't be drawn as it says comes beside it, in words.
    pub fn subject(&self, scene: &Scene, results: &Results) -> (Subject, Vec<String>) {
        let (mut forms, mut things) = (vec![], vec![]);
        // objects of the same shape share its forms
        let mut known = HashMap::<*const Bodies, u32>::new();
        let (mut objects, mut materials) = (vec![], Materials::new(results));
        for (id, part) in self.all.iter().enumerate() {
            let object = scene.objects().get(&part.object);
            let named = object.is_some_and(|o| scene.has_material(o));
            let boxes = part.shape.bodies.iter().map(|b| b.bounds);
            let around = boxes.reduce(|[a, b], [c, d]| {
                [
                    std::array::from_fn(|k| a[k].min(c[k])),
                    std::array::from_fn(|k| b[k].max(d[k])),
                ]
            });
            let [low, high] = around.unwrap_or_default().map(|p| p.map(|x| x as f32));
            objects.push(Object {
                place: std::array::from_fn(|r| {
                    let [x, y, z] = part.place.turn[r];
                    [x, y, z, part.place.at[r]]
                }),
                low,
                high,
                random: chance(&part.object),
                ..Object::default()
            });
            let own = part.shape.forms();
            let first = *known.entry(Arc::as_ptr(&part.shape)).or_insert_with(|| {
                forms.extend(own.iter().map(|(form, _)| form.clone()));
                (forms.len() - own.len()) as u32
            });
            for (form, (what, places)) in (first..).zip(own) {
                let Kind::Recipe(written) = &what.kind;
                // where the object names none, its shape may say what its parts are of
                let said = written.made_of.as_ref().filter(|_| !named);
                let material = match said.and_then(|said| matter(said)) {
                    Some(of) => materials.index(Of::Matter(of.id), || Material::new(of.name, of)),
                    None => {
                        let usual = || (None, Material::usual());
                        let (id, material) = object.map_or_else(usual, |o| scene.material_of(o));
                        materials.index(Of::Scene(id.cloned()), || material.clone())
                    }
                };
                things.extend(places.iter().map(|own| Thing {
                    form,
                    place: rows(&part.place, own),
                    material,
                    id: id as u32,
                    object: id as u32,
                }));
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

/// A number from 0 to 1 that an object keeps, so that no two look the same.
fn chance(object: &Name) -> f32 {
    let sum = blake3::hash(object.as_bytes());
    let [a, b, c, ..] = *sum.as_bytes();
    f32::from(a) / 256.0 + f32::from(b) / 65536.0 + f32::from(c) / 16_777_216.0
}
