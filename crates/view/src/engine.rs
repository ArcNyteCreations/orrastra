// SPDX-License-Identifier: GPL-3.0-or-later
//! What the picture engine gets of what the view shows.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use anyhow::Result;
use orrastra_field::Written;
use orrastra_geometry::{Bench, Geometry};
use orrastra_levels::{Levels, MeshKind};
use orrastra_nodes::{Results, Time, Want};
use orrastra_render::{Column, Form, Kind, Object, Point, Rows, Subject, Thing};
use orrastra_scene::{Matrix, Name, Scene};

use crate::columns;
use crate::materials::{Asks, Materials};
use crate::meet::copy_place;
use crate::parts::{self, Bodies, MM, Parts, Source};
use crate::surfaces::Surface;

impl Parts {
    /// All that is drawn of a scene, as the engine knows it, by the light of an even sky, each made of what `scene` says. A thing's id
    /// is its place in [`Parts::all`], the same for all copies in it. Geometry comes as it is, without its plainer patches, and so does the
    /// mesh of a shape that the engine has no steps for. It may be read from the disk: for jobs only.
    ///
    /// `results` has what [`Parts::looks`] wants. What of the materials can't be drawn as it says comes beside it, in words.
    pub fn subject(&self, scene: &Scene, results: &Results, bench: &Bench) -> Result<(Subject, Vec<String>)> {
        let mut all = Gathered::default();
        let (mut objects, mut materials) = (vec![], Materials::new(results));
        for (id, part) in self.all.iter().enumerate() {
            let object = scene.objects().get(&part.object).map(|o| &**o);
            let id = id as u32;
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
            let own = part.shape.drawn();
            let first = all.recipes(&part.shape, &own.recipes);
            for (form, (what, places)) in (first..).zip(&own.recipes) {
                let Kind::Recipe(written) = &what.kind else { continue };
                let material = materials.of(scene, object, written.made_of.as_deref());
                all.things.extend(places.iter().map(|own| Thing {
                    form,
                    place: rows(&part.place, own),
                    material,
                    id,
                    object: id,
                }));
            }
            for i in &own.meshes {
                let placed = &part.shape.bodies[*i];
                let parts::Look::Levels(levels, inner) = &placed.look else {
                    continue;
                };
                let place = inner.as_ref().map_or(part.place, |inner| part.place.of(inner));
                let asks = materials.asks(scene, object, placed.made_of.as_deref());
                let mut of = |columns: &[Column]| materials.with(scene, object, placed.made_of.as_deref(), columns);
                match &part.shape.from {
                    Source::Geometry(geometry) => {
                        all.geometry(levels, Some((geometry, &asks)), &place, id, &mut of, bench)?;
                    }
                    Source::Shape(_) => all.geometry(levels, None, &place, id, &mut of, bench)?,
                }
            }
        }
        let subject = Subject {
            forms: all.forms,
            things: all.things,
            objects,
            materials: materials.all,
            sun: None,
            sky: [1.0; 3],
        };
        Ok((subject, materials.wrong.into_iter().collect()))
    }

    /// What has to be worked out to know how the materials look, beside [`Parts::all_wanted`]. Only the picture engine asks for it.
    pub fn looks(&self, scene: &Scene, time: Time) -> Vec<Want> {
        let used = crate::parts::seen(scene, time, self.renders).map(|(_, object)| scene.material_of(object));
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

/// What the engine draws of a shape or a geometry.
pub(crate) struct Drawn {
    /// Each with where it stands in the shape's space.
    recipes: Vec<(Arc<Form>, Vec<Rows>)>,
    /// Which of [`Bodies::bodies`] it draws as the mesh that the view has: geometry, and what of a shape it has no steps for.
    meshes: Vec<usize>,
}

impl Bodies {
    fn drawn(&self) -> &Drawn {
        self.drawn.get_or_init(|| {
            let meshes = self.bodies.iter().enumerate();
            let Source::Shape(shape) = &self.from else {
                return Drawn {
                    recipes: vec![],
                    meshes: meshes.map(|(i, _)| i).collect(),
                };
            };
            let needed = |surface: &Surface| !Written::all(&surface.gauge).1.is_empty();
            let needed: Vec<(usize, &Surface)> = meshes
                .filter_map(|(i, placed)| Some((i, placed.surface()?)))
                .filter(|(_, surface)| needed(surface))
                .collect();
            // one mesh can stand for all of it: then no part of it is there a second time
            let all = needed.iter().any(|(_, surface)| Arc::ptr_eq(&surface.shape, shape));
            Drawn {
                recipes: if all { vec![] } else { Form::all_of(shape) },
                meshes: needed.into_iter().map(|(i, _)| i).collect(),
            }
        })
    }
}

/// From the millimeters of a form to meters.
const METERS: Rows = [
    [1.0 / MM, 0.0, 0.0, 0.0],
    [0.0, 1.0 / MM, 0.0, 0.0],
    [0.0, 0.0, 1.0 / MM, 0.0],
];

/// Each form is there once, however often it is seen.
#[derive(Default)]
struct Gathered {
    forms: Vec<Arc<Form>>,
    things: Vec<Thing>,
    recipes: HashMap<*const Bodies, u32>,
    geometries: HashMap<(*const Levels, Vec<Column>), Arc<Drawable>>,
}

/// What is said of a part: what it is made of, and its number.
#[derive(Clone, Copy)]
struct What {
    material: u32,
    id: u32,
}

/// What a geometry is for the engine.
struct Drawable {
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

    /// The number of the first of a shape's recipes. Objects of the same shape share them.
    fn recipes(&mut self, shape: &Arc<Bodies>, recipes: &[(Arc<Form>, Vec<Rows>)]) -> u32 {
        *self.recipes.entry(Arc::as_ptr(shape)).or_insert_with(|| {
            self.forms.extend(recipes.iter().map(|(form, _)| form.clone()));
            (self.forms.len() - recipes.len()) as u32
        })
    }

    fn thing(&mut self, form: u32, place: &Matrix, what: What) {
        self.things.push(Thing {
            form,
            place: rows(place, &METERS),
            material: what.material,
            id: what.id,
            object: what.id,
        });
    }

    /// `of`: the geometry itself, and what the material asks of it beside what every surface has. `material`: the number of the one that
    /// reads these columns.
    fn geometry(
        &mut self,
        levels: &Arc<Levels>,
        of: Option<(&Arc<Geometry>, &Asks)>,
        place: &Matrix,
        id: u32,
        material: &mut dyn FnMut(&[Column]) -> u32,
        bench: &Bench,
    ) -> Result<()> {
        // of one that is flat there is nothing to see, as in the view
        if levels.patches.is_empty() || place.back().is_none() {
            return Ok(());
        }
        let columns = of.map_or(vec![], |(geometry, asks)| columns::columns(geometry, asks));
        let key = (Arc::as_ptr(levels), columns);
        let drawable = match self.geometries.get(&key) {
            Some(drawable) => drawable.clone(),
            None => {
                let forms = match of.filter(|_| !key.1.is_empty()) {
                    Some((geometry, _)) => columns::forms(geometry, levels.patches[0].middle, &key.1, bench)?,
                    None => whole(levels)?,
                };
                let drawable = Arc::new(Drawable {
                    forms: forms.into_iter().map(|form| self.form(form)).collect(),
                    copies: copies(levels)?,
                });
                self.geometries.insert(key.clone(), drawable.clone());
                drawable
            }
        };
        // what is made of copies alone has no surface that could lack anything
        if !drawable.forms.is_empty() {
            let what = What {
                material: material(&key.1),
                id,
            };
            let own = place.of(&Matrix::moved(levels.patches[0].middle));
            for form in &drawable.forms {
                self.thing(*form, &own, what);
            }
        }
        for (thing, at) in &drawable.copies {
            let of = of.and_then(|(geometry, asks)| Some((geometry.things.get(*thing)?, asks)));
            self.geometry(&levels.things[*thing], of, &place.of(at), id, material, bench)?;
        }
        Ok(())
    }
}

/// All that the view has of its own triangles, lines and dots, in one form each.
fn whole(levels: &Levels) -> Result<Vec<Form>> {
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
        forms.extend(form?);
    }
    Ok(forms)
}

fn copies(levels: &Levels) -> Result<Vec<(usize, Matrix)>> {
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
    Ok(copies)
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
