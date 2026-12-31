// SPDX-License-Identifier: GPL-3.0-or-later
//! What the picture engine gets of what the view shows.

use std::collections::HashMap;
use std::sync::Arc;

use orrastra_render::{Form, Kind, Look, Material, OpenPbr, Principled, Rows, Subject, Thing};
use orrastra_scene::{MODELS, Matrix, Name, Scene, Value, material_setting, matter};

use crate::parts::{Bodies, Parts, Source};

impl Parts {
    /// All shapes, as the engine knows them, by the light of an even sky, each made of what `scene` says. A thing's id is its place in
    /// [`Parts::all`]. What the engine has no steps for, such as a smooth surface, is not in it yet, and neither is geometry, which has levels.
    pub fn subject(&self, scene: &Scene) -> Subject {
        let (mut forms, mut things) = (vec![], vec![]);
        // objects of the same shape share its forms
        let mut known = HashMap::<*const Bodies, u32>::new();
        let mut materials = Materials::default();
        for (id, part) in self.all.iter().enumerate() {
            let object = scene.objects().get(&part.object);
            let named = object.is_some_and(|o| scene.has_material(o));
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
                    Some(of) => {
                        materials.index(Of::Matter(of.id), || look(&orrastra_scene::Material::new(of.name, of)))
                    }
                    None => {
                        let usual = || (None, orrastra_scene::Material::usual());
                        let (id, material) = object.map_or_else(usual, |o| scene.material_of(o));
                        materials.index(Of::Scene(id.cloned()), || look(material))
                    }
                };
                things.extend(places.iter().map(|own| Thing {
                    form,
                    place: rows(&part.place, own),
                    material,
                    id: id as u32,
                }));
            }
        }
        Subject {
            forms,
            things,
            materials: materials.all,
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
