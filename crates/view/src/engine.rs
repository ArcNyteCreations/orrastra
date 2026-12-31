// SPDX-License-Identifier: GPL-3.0-or-later
//! What the picture engine gets of what the view shows.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::{Context, Result};
use orrastra_color::Colors;
use orrastra_field::Written;
use orrastra_levels::{Levels, MeshKind};
use orrastra_render::{
    Form, Kind, Look, Material, OpenPbr, Point, Principled, Projection, Rows, Subject, Sun, Thing, View,
};
use orrastra_scene::{MODELS, Matrix, Name, Object, Scene, Value, material_setting, matter};

use crate::meet::copy_place;
use crate::parts::{self, Bodies, MM, Parts, Source};
use crate::surfaces::Surface;
use crate::viewer::Eye;

/// What the engine needs to draw a view.
#[derive(Clone)]
pub struct Rendering {
    /// The same one as before means that nothing in it changed.
    pub subject: Arc<Subject>,
    pub colors: Arc<Colors>,
}

impl Eye {
    /// The same for the engine.
    pub fn view(&self) -> View {
        let mut view = View::plain(self.at, self.axes, self.half);
        if self.flat {
            view.kind = Projection::Flat {
                half: self.half,
                before: self.before,
            };
        }
        view
    }
}

/// What the engine gets for each view, made for the last [`Parts`]. What stays the same from one to the next is the same for the engine.
#[derive(Default)]
pub struct Subjects {
    /// By what a view leaves out.
    all: Vec<(Arc<HashSet<Name>>, Arc<Subject>)>,
    geometries: Geometries,
}

impl Subjects {
    /// Those for views that leave these out. For jobs only, see [`Parts::subject`].
    pub fn next(&self, parts: &Parts, scene: &Scene, views: &[Arc<HashSet<Name>>]) -> Result<Subjects> {
        let mut geometries = Geometries::default();
        let mut all: Vec<(_, Arc<Subject>)> = vec![];
        for hidden in views {
            let gathered = Gathered {
                room: Some([THINGS, CORNERS]),
                old: self.geometries.clone(),
                geometries: std::mem::take(&mut geometries),
                ..Default::default()
            };
            let (subject, used) = parts.gathered(scene, hidden, gathered)?;
            geometries = used;
            let known = all.iter().chain(&self.all).map(|(_, s)| s).find(|s| s.same(&subject));
            let subject = known.cloned().unwrap_or_else(|| Arc::new(subject));
            all.push((hidden.clone(), subject));
        }
        Ok(Subjects { all, geometries })
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    /// The one for a view that leaves these out.
    pub fn get(&self, hidden: &Arc<HashSet<Name>>) -> Option<&Arc<Subject>> {
        let one = self.all.iter().find(|(h, _)| Arc::ptr_eq(h, hidden));
        one.map(|(_, subject)| subject)
    }
}

impl Parts {
    /// All that is drawn of a scene, as the engine knows it, by the same daylight for all until lamps come (piece 9), each made of what `scene` says. A thing's id
    /// is its place in [`Parts::all`], the same for all copies in it. Geometry comes as it is, without its plainer patches, and so does the
    /// mesh of a shape that the engine has no steps for. It may be read from the disk: for jobs only.
    pub fn subject(&self, scene: &Scene) -> Result<Subject> {
        Ok(self.gathered(scene, &HashSet::new(), Gathered::default())?.0)
    }

    fn gathered(&self, scene: &Scene, hidden: &HashSet<Name>, mut all: Gathered) -> Result<(Subject, Geometries)> {
        let mut materials = Materials::default();
        for (id, part) in self.all.iter().enumerate() {
            if hidden.contains(&part.object) {
                continue;
            }
            let object = scene.objects().get(&part.object).map(|o| &**o);
            let id = id as u32;
            let own = part.shape.drawn();
            let first = all.recipes(&part.shape, &own.recipes);
            for (form, (what, places)) in (first..).zip(&own.recipes) {
                let Kind::Recipe(written) = &what.kind else { continue };
                let material = materials.of(scene, object, written.made_of.as_deref());
                all.takes(0, places.len() as u64)?;
                all.things.extend(places.iter().map(|own| Thing {
                    form,
                    place: rows(&part.place, own),
                    material,
                    id,
                }));
            }
            for i in &own.meshes {
                let placed = &part.shape.bodies[*i];
                let parts::Look::Levels(levels, inner) = &placed.look else {
                    continue;
                };
                let material = materials.of(scene, object, placed.made_of.as_deref());
                let place = inner.as_ref().map_or(part.place, |inner| part.place.of(inner));
                all.levels(levels, &place, What { material, id })?;
            }
        }
        let subject = Subject {
            forms: all.forms,
            things: all.things,
            materials: materials.all,
            sun: Some(Sun {
                to: [0.4, -0.3, 0.85],
                light: [2.2; 3],
                wide: 3.0,
            }),
            sky: [0.25; 3],
        };
        Ok((subject, all.geometries))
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
    /// Where in `forms` those of geometries are.
    known: HashMap<*const Form, u32>,
    geometries: Geometries,
    /// Of the subject before.
    old: Geometries,
    /// How many more things and corners it takes. None: any number.
    room: Option<[u64; 2]>,
}

/// By where each lies, which is held so that no other can lie there.
type Geometries = HashMap<usize, (Arc<Levels>, Arc<Geometry>)>;

/// What is said of a part: what it is made of, and its number.
#[derive(Clone, Copy)]
struct What {
    material: u32,
    id: u32,
}

/// What a geometry is for the engine.
struct Geometry {
    /// Its own triangles, lines and dots.
    forms: Vec<Arc<Form>>,
    /// Its copies: of which of its things, and where that stands in it.
    copies: Vec<(usize, Matrix)>,
}

/// So many things and corners of triangles a view gives the engine at most, some 3 GB. There they are as fine as they come, and all at once;
/// what is far away can only be plainer once the engine picks levels of detail (piece 10).
const THINGS: u64 = 4 << 20;
const CORNERS: u64 = 64 << 20;

impl Gathered {
    /// Takes so many out of what there is room for.
    fn takes(&mut self, what: usize, many: u64) -> Result<()> {
        let Some(room) = &mut self.room else { return Ok(()) };
        let left = room[what].checked_sub(many);
        room[what] =
            left.context("This scene is too large for a rendered view. Hide a part of it, or go on in Solid")?;
        Ok(())
    }

    fn form(&mut self, form: &Arc<Form>) -> u32 {
        *self.known.entry(Arc::as_ptr(form)).or_insert_with(|| {
            self.forms.push(form.clone());
            self.forms.len() as u32 - 1
        })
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
        });
    }

    fn levels(&mut self, levels: &Arc<Levels>, place: &Matrix, what: What) -> Result<()> {
        // of one that is flat there is nothing to see, as in the view
        if levels.patches.is_empty() || place.back().is_none() {
            return Ok(());
        }
        let at = Arc::as_ptr(levels).addr();
        if !self.geometries.contains_key(&at) {
            self.takes(1, levels.whole_corners())?;
        }
        let geometry = match self.geometries.get(&at).or_else(|| self.old.get(&at)) {
            Some((_, geometry)) => geometry.clone(),
            None => Arc::new(Geometry::of(levels)?),
        };
        self.geometries.insert(at, (levels.clone(), geometry.clone()));
        self.takes(0, (geometry.forms.len() + geometry.copies.len()) as u64)?;
        let own = place.of(&Matrix::moved(levels.patches[0].middle));
        for form in &geometry.forms {
            let form = self.form(form);
            self.thing(form, &own, what);
        }
        for (thing, at) in &geometry.copies {
            self.levels(&levels.things[*thing], &place.of(at), what)?;
        }
        Ok(())
    }
}

impl Geometry {
    fn of(levels: &Levels) -> Result<Geometry> {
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
            forms.extend(form?.map(Arc::new));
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

/// Where a material comes from.
#[derive(PartialEq, Eq, Hash)]
enum Of {
    /// The scene, by its id. None is the usual one.
    Scene(Option<Name>),
    /// What a shape says it is made of.
    Matter(&'static str),
}

/// Each once, however many things are made of it.
#[derive(Default)]
struct Materials {
    all: Vec<Material>,
    known: HashMap<Of, u32>,
}

impl Materials {
    /// What a part of this object is made of. `said`: what its shape says of that part, which counts where the object names none.
    fn of(&mut self, scene: &Scene, object: Option<&Object>, said: Option<&str>) -> u32 {
        let said = said.filter(|_| !object.is_some_and(|o| scene.has_material(o)));
        match said.and_then(matter) {
            Some(of) => self.index(Of::Matter(of.id), || look(&orrastra_scene::Material::new(of.name, of))),
            None => {
                let usual = || (None, orrastra_scene::Material::usual());
                let (id, material) = object.map_or_else(usual, |o| scene.material_of(o));
                self.index(Of::Scene(id.cloned()), || look(material))
            }
        }
    }

    fn index(&mut self, of: Of, make: impl FnOnce() -> Material) -> u32 {
        *self.known.entry(of).or_insert_with(|| {
            self.all.push(make());
            self.all.len() as u32 - 1
        })
    }
}

/// What the engine makes of a material. A value that can't be is as if it wasn't there, and so is a model that isn't known.
fn look(material: &orrastra_scene::Material) -> Material {
    let known = MODELS.contains(&material.model());
    let shown = if known {
        material
    } else {
        orrastra_scene::Material::usual()
    };
    let look = match shown.model() {
        "openpbr" => Look::OpenPbr(open_pbr(shown)),
        _ => Look::Principled(principled(shown)),
    };
    let is = |name: &str| value(material, name).unwrap_or(false);
    Material {
        open_shadows: value(material, "transparent_shadow").unwrap_or(true),
        hidden_back: is("backface_culling"),
        hidden_back_shadows: is("backface_culling_shadow"),
        ..Material::new(look)
    }
}

trait Read: Sized {
    fn read(value: &Value) -> Option<Self>;
}

impl Read for f32 {
    fn read(value: &Value) -> Option<f32> {
        value.number().map(|x| x as f32)
    }
}

impl Read for [f32; 3] {
    fn read(value: &Value) -> Option<[f32; 3]> {
        value.numbers::<3>().map(|all| all.map(|x| x as f32))
    }
}

impl Read for bool {
    fn read(value: &Value) -> Option<bool> {
        match value {
            Value::Bool(on) => Some(*on),
            _ => None,
        }
    }
}

fn value<T: Read>(material: &orrastra_scene::Material, path: &str) -> Option<T> {
    let setting = material_setting(path)?;
    let value = material.setting(path)?;
    let value = if setting.refuses(value).is_some() {
        &setting.default
    } else {
        value
    };
    T::read(value)
}

/// Every number of a look by its name, which is the same in scenes and in the engine.
macro_rules! numbers {
    ($look:ident, $group:literal, $material:expr, $($name:ident)*) => {{
        let usual = $look::default();
        $look { $($name: value($material, concat!($group, ".", stringify!($name))).unwrap_or(usual.$name)),* }
    }};
}

fn principled(from: &orrastra_scene::Material) -> Principled {
    numbers!(Principled, "principled", from,
        base_color metallic roughness ior alpha thin_wall diffuse_roughness
        subsurface_weight subsurface_anisotropy
        specular_ior_level specular_tint anisotropic anisotropic_rotation transmission_weight
        coat_weight coat_roughness coat_ior coat_tint sheen_weight sheen_roughness sheen_tint
        emission_color emission_strength thin_film_thickness thin_film_ior)
}

fn open_pbr(from: &orrastra_scene::Material) -> OpenPbr {
    numbers!(OpenPbr, "openpbr", from,
        base_weight base_color base_metalness base_diffuse_roughness
        specular_weight specular_color specular_roughness specular_roughness_anisotropy specular_ior
        transmission_weight transmission_color subsurface_weight subsurface_color subsurface_scatter_anisotropy
        coat_weight coat_color coat_roughness coat_roughness_anisotropy coat_ior coat_darkening
        fuzz_weight fuzz_color fuzz_roughness thin_film_weight thin_film_thickness thin_film_ior
        emission_luminance emission_color geometry_opacity geometry_thin_walled)
}

/// From a form's own space to the world.
fn rows(place: &Matrix, own: &Rows) -> Rows {
    std::array::from_fn(|r| {
        let on = |c: usize| (0..3).map(|k| place.turn[r][k] * own[k][c]).sum::<f64>();
        [on(0), on(1), on(2), on(3) + place.at[r]]
    })
}

/// The names, the defaults and their number are the same in scenes and in the engine, so nothing is lost between them.
#[test]
fn a_look_is_the_same_on_both_sides() {
    use orrastra_scene::{Kind, Material as Kept, material_settings};
    let usual = look(Kept::usual());
    assert_eq!(usual.look, Look::Principled(Principled::default()));
    let mut open = Kept::usual().clone();
    open.set("look.model", "openpbr".into());
    assert_eq!(look(&open).look, Look::OpenPbr(OpenPbr::default()));
    for (model, start) in [("principled", Kept::usual().clone()), ("openpbr", open)] {
        for s in material_settings(model).flat_map(|(_, all)| all) {
            let other: Value = match (&s.kind, &s.default) {
                (Kind::Switch, now) => (*now != Value::Bool(true)).into(),
                (Kind::Color(_), _) => [0.1, 0.2, 0.3].into(),
                (Kind::Number(range), now) => {
                    let other: f64 = if now.number() == Some(0.25) { 0.5 } else { 0.25 };
                    other.max(range.min).into()
                }
                _ => continue,
            };
            let drawn = ["principled.", "openpbr.", "backface", "transparent"];
            if !drawn.iter().any(|d| s.id.starts_with(d)) || other == s.default {
                continue;
            }
            let mut changed = start.clone();
            changed.set(&s.id, other);
            assert!(look(&changed) != look(&start), "{} does nothing", s.id);
            // and what makes no sense does no harm
            changed.set(&s.id, "nonsense".into());
            assert!(look(&changed) == look(&start), "{}", s.id);
        }
    }
}
