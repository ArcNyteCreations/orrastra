// SPDX-License-Identifier: GPL-3.0-or-later
// Fresnel and Layer Weight follow Cycles (kernel/svm: fresnel.h; closure: bsdf_util.h), SPDX-FileCopyrightText: 2011-2026 Blender
// Foundation, Apache-2.0.
//! Nodes of materials. What only a picture knows, such as where a ray came from, is read as attributes named `sh_`, `obj_` and `cam_`
//! (`render::KNOWN`). On points these have the plain answer: seen straight on, from the front, with nothing around.

mod drawn;
mod energy;
mod room;

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Result, bail, ensure};
use orrastra_geometry::{Column, ColumnKind, Compare, Domain, Formula, Geometry, MathTwo, ValueKind};

use crate::points::only;
use crate::values::{clamped, color, mixed, quick, values};
use crate::{Call, Data, NodeCode, Reads, Sort};

pub use drawn::{Lines, RAYS, TOGETHER, Unseen};

/// Which way along a surface each of the two numbers of its UV map grows, and how much by the meter. Whoever shows faces works it out.
pub const UPWARD: [&str; 2] = ["sh_uv_u", "sh_uv_v"];

/// What the faces of a geometry are made of.
const MATERIAL: &str = "material";

pub(crate) const MORE: [&[NodeCode]; 3] = [drawn::CODES, energy::CODES, room::CODES];

/// What runs through a wire of a material: all that together answers light, however it was mixed.
#[derive(Clone, Debug, Default)]
pub struct Shader {
    pub parts: Vec<Part>,
    /// Light it gives by itself.
    pub glow: Option<Formula>,
    /// Light that goes straight on.
    pub open: Option<Formula>,
    /// By what the way of that changes: a vector in the world, beside a way of length 1.
    pub bend: Option<Formula>,
    /// How much of a hole in the picture it is, one number.
    pub hole: Option<Formula>,
    /// What fills it, by the names of [`FILLING`].
    pub filling: Vec<(&'static str, Formula)>,
    /// Numbers that go into layers of the picture.
    pub layers: Vec<(Arc<str>, Formula)>,
    /// These two stand for the whole of it, however it was mixed, and [`Shader::drawn`] works them in.
    pub lines: Option<Lines>,
    pub unseen: Unseen,
}

/// One surface among those that are mixed.
#[derive(Clone, Debug)]
pub struct Part {
    /// How much of it there is, for each color.
    pub much: Formula,
    pub lobe: Lobe,
    /// A pane or a leaf, without an inside.
    pub thin: bool,
    /// Numbers of the Principled BSDF by their names in a [`scene::Material`](orrastra_scene::Material), and "normal" and "tangent" in the
    /// world. What isn't there is as usual.
    pub has: Vec<(&'static str, Formula)>,
}

/// As `render::Lobe`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lobe {
    All,
    Refraction,
    Toon,
    ToonShine,
}

/// What [`Shader::filling`] has, all of it or nothing.
pub const FILLING: [&str; 5] = ["density", "color", "absorption", "anisotropy", "emission"];

impl Shader {
    /// So many surfaces can be mixed, as in the old app.
    pub const PARTS_MOST: usize = 24;

    fn times(&self, much: &Formula) -> Shader {
        let by = |f: &Option<Formula>| f.as_ref().map(|f| f * much);
        let part = |p: &Part| Part {
            much: (&p.much * much).named(p.much.kind()),
            ..p.clone()
        };
        let mut filling = self.filling.clone();
        if let Some((_, density)) = filling.first_mut() {
            *density = &*density * much;
        }
        Shader {
            parts: self.parts.iter().map(part).collect(),
            glow: by(&self.glow),
            open: by(&self.open),
            bend: by(&self.bend),
            hole: by(&self.hole),
            filling,
            layers: self.layers.clone(),
            lines: self.lines.clone(),
            unseen: self.unseen.clone(),
        }
    }

    /// Both at once: all the light of one and of the other.
    fn plus(mut self, other: Shader) -> Result<Shader> {
        let both = |a: Option<Formula>, b: Option<Formula>| match (a, b) {
            (Some(a), Some(b)) => Some(a + b),
            (a, b) => a.or(b),
        };
        self.parts.extend(other.parts);
        ensure!(
            self.parts.len() <= Self::PARTS_MOST,
            "A material can be mixed of {} surfaces at most, and this one would be of {}",
            Self::PARTS_MOST,
            self.parts.len()
        );
        if self.filling.is_empty() {
            self.filling = other.filling;
        } else if !other.filling.is_empty() {
            let density = &self.filling[0].1 + &other.filling[0].1;
            let share = &other.filling[0].1 / &density;
            let rest = self.filling.iter_mut().zip(&other.filling).skip(1);
            rest.for_each(|((_, a), (_, b))| *a = mixed(a, b, &share).named(a.kind()));
            self.filling[0].1 = density;
        }
        for (name, f) in other.layers {
            self.layers.retain(|(n, _)| *n != name);
            self.layers.push((name, f));
        }
        self.glow = both(self.glow, other.glow);
        self.open = both(self.open, other.open);
        self.bend = both(self.bend, other.bend);
        self.hole = both(self.hole, other.hole);
        self.lines = self.lines.or(other.lines);
        self.unseen = self.unseen.with(other.unseen);
        Ok(self)
    }

    /// Every formula in it.
    pub fn formulas(&self) -> impl Iterator<Item = &Formula> {
        let parts = self
            .parts
            .iter()
            .flat_map(|p| p.has.iter().map(|(_, f)| f).chain([&p.much]));
        let alone = [&self.glow, &self.open, &self.bend, &self.hole].into_iter().flatten();
        let named = self.filling.iter().map(|(_, f)| f);
        parts
            .chain(alone)
            .chain(named)
            .chain(self.layers.iter().map(|(_, f)| f))
    }

    /// The same on a surface that is moved by this, in the world: it shines as if it was moved, but its edge stays where it is.
    pub fn moved(&self, by: &Formula) -> Shader {
        let bent = bent_by(by);
        let mut made = self.filled(&HashMap::from([(Arc::from("N"), bent.clone())]));
        for part in &mut made.parts {
            if part.has.iter().all(|(name, _)| *name != "normal") {
                part.has.push(("normal", bent.clone()));
            }
        }
        made.filling = self.filling.clone();
        made
    }

    /// With these formulas in place of the attributes of those names.
    fn filled(&self, given: &HashMap<Arc<str>, Formula>) -> Shader {
        let one = |f: &Formula| Formula::filled(std::slice::from_ref(f), given).remove(0);
        let part = |p: &Part| Part {
            much: one(&p.much),
            has: p.has.iter().map(|(name, f)| (*name, one(f))).collect(),
            ..p.clone()
        };
        let alone = |f: &Option<Formula>| f.as_ref().map(one);
        Shader {
            parts: self.parts.iter().map(part).collect(),
            glow: alone(&self.glow),
            open: alone(&self.open),
            bend: alone(&self.bend),
            hole: alone(&self.hole),
            filling: self.filling.iter().map(|(name, f)| (*name, one(f))).collect(),
            layers: self.layers.iter().map(|(name, f)| (name.clone(), one(f))).collect(),
            lines: self.lines.clone(),
            unseen: self.unseen.clone(),
        }
    }

    fn data(self) -> Result<Vec<Data>> {
        self.formulas().try_for_each(Formula::check)?;
        Ok(vec![Data::Shader(self.into())])
    }
}

pub(crate) const CODES: &[NodeCode] = &[
    quick("look_bump", bump),
    quick("look_normal_map", normal_map),
    quick("look_camera", |_| {
        let c = by_camera();
        values([c.unit(), c.pick(2), c.length()])
    }),
    quick("look_displace", displace),
    quick("look_edge", |call| {
        // how far it is to each side of the triangle it is on, in the object's own meters
        let [a, b, c] = attribute("sh_edges", [1e30; 3]).picks();
        let near = a.min(b.min(c)) * attribute("obj_back_x", [1.0, 0.0, 0.0]).length();
        let half = call.value("size") * 0.5;
        let half = if call.on("pixels") {
            half * number("sh_step", 1e-3)
        } else {
            half
        };
        values([near.is(Compare::Less, half).named(ValueKind::Number)])
    }),
    quick("look_face", |_| {
        values([
            view(),
            attribute("sh_ng", [0.0, 0.0, 1.0]),
            along(&normal()),
            attribute("sh_bary", [0.0; 3]),
            number("sh_back", 0.0),
            number("sh_pointiness", 0.5),
            number("sh_island", 0.0),
        ])
    }),
    quick("look_falloff", |call| {
        let (far, smooth) = (number("sh_dist", 1.0), call.value("smooth"));
        let square = &far * &far;
        let less = &square / (&smooth + &square);
        let much = call.value("strength") * smooth.is(Compare::Greater, 0.0).choose(&less, &1.0.into());
        values([much.clone(), &much * far, much * square])
    }),
    quick("look_fresnel", |call| {
        let (cos, back) = (
            faces(call).dot(&view()),
            number("sh_back", 0.0).is(Compare::Greater, 0.5),
        );
        let ior = call.value("ior").max(1e-5);
        let blend = call.value("blend");
        let thick = (1.0 - &blend).max(1e-5);
        let k = blend.max(0.0).min(1.0 - 1e-5);
        let k = k.is(Compare::Less, 0.5).choose(&(&k * 2.0), &(0.5 / (1.0 - &k)));
        values([
            reflected(&cos, &back.choose(&(1.0 / &ior), &ior)),
            reflected(&cos, &back.choose(&thick, &(1.0 / &thick))),
            1.0 - cos.abs().with(MathTwo::Power, k),
        ])
    }),
    quick("look_gas", |_| {
        values([
            Formula::attribute("Cd", ValueKind::Color, [1.0; 3]),
            number("density", 0.0),
            number("flame", 0.0),
            number("temperature", 293.15),
        ])
    }),
    NodeCode {
        version: 2,
        ..quick("look_lobe", lobe)
    },
    quick("look_mix", |call| {
        let [a, b] = ["a", "b"].map(|id| shader(call, id));
        if call.word("mode") == "add" {
            return a.plus(b)?.data();
        }
        let much = clamped(&call.value("factor"));
        a.times(&(1.0 - &much)).plus(b.times(&much))?.data()
    }),
    quick("look_object", |_| {
        values([
            attribute("obj_place", [0.0; 3]),
            Formula::attribute("obj_color", ValueKind::Color, [1.0; 3]),
            Formula::attribute("obj_index", ValueKind::Whole, [0.0; 3]),
            number("obj_random", 0.5),
        ])
    }),
    NodeCode {
        sort: Sort::Rows,
        version: 2,
        reads: &[Reads::Id, Reads::Not("shader")],
        ..quick("look_output", output)
    },
    quick("look_pass", |call| {
        let name = call.word("name").trim();
        let is_word =
            !name.starts_with(|c: char| c.is_numeric()) && name.chars().all(|c| c.is_alphanumeric() || c == '_');
        ensure!(
            is_word && !name.is_empty(),
            "The name of a layer is one word of letters and numbers"
        );
        let much = call.any("value").unwrap_or_else(|| 1.0.into());
        let mut made = shader(call, "shader");
        made.layers.retain(|(n, _)| **n != *name);
        made.layers.push((name.into(), spread(&much)));
        made.data()
    }),
    quick("look_path", |_| {
        let is = |name, usual: f32| Formula::attribute(name, ValueKind::Yes, [usual; 3]);
        let many = |name| Formula::attribute(name, ValueKind::Whole, [0.0; 3]);
        values([
            is("sh_camera", 1.0),
            is("sh_shadow", 0.0),
            is("sh_diffuse", 0.0),
            is("sh_glossy", 0.0),
            is("sh_sharp", 0.0),
            is("sh_transmission", 0.0),
            is("sh_volume", 0.0),
            number("sh_dist", 1.0),
            many("sh_depth"),
            many("sh_diffuse_depth"),
            many("sh_glossy_depth"),
            many("sh_transmission_depth"),
            many("sh_passed"),
        ])
    }),
    quick("look_place", |_| {
        let (n, eye, c) = (normal(), view(), by_camera());
        let deep = c.pick(2).abs().max(1e-9);
        let [x, y] = [0, 1].map(|k| c.pick(k) / &deep * 0.5 + 0.5);
        let window = Formula::attribute_or("cam_window", &vector([x, y, 0.0.into()]));
        let low = attribute("obj_low", [0.0; 3]);
        values([
            ((own() - low) / attribute("obj_size", [1.0; 3])).named(ValueKind::Vector),
            own(),
            attribute("uv", [0.0; 3]),
            into(&n, Of::Normal, Space::Object),
            c,
            window,
            (&n * (2.0 * n.dot(&eye)) - eye).named(ValueKind::Vector),
        ])
    }),
    quick("look_space", |call| {
        let v = call.place("vector");
        let of = match call.word("kind") {
            "point" => Of::Place,
            "normal" => Of::Normal,
            _ => Of::Way,
        };
        let space = |id| match call.word(id) {
            "object" => Space::Object,
            "camera" => Space::Camera,
            _ => Space::World,
        };
        let (from, to) = (space("from"), space("to"));
        if from == to {
            return values([v]);
        }
        let v = into(&out_of(&v, of, from), of, to);
        values([if of == Of::Normal { v.unit() } else { v }])
    }),
    quick("look_surface", surface),
    quick("look_volume", |call| {
        let glow = call.color("glow_colour") * call.value("glow");
        let all = [
            call.value("density"),
            call.color("colour"),
            call.color("absorb"),
            call.value("anisotropy"),
            color(glow),
        ];
        let filling = FILLING.into_iter().zip(all).collect();
        Shader {
            filling,
            ..Default::default()
        }
        .data()
    }),
];

pub(crate) fn number(name: &str, usual: f32) -> Formula {
    Formula::attribute(name, ValueKind::Number, [usual; 3])
}

pub(crate) fn attribute(name: &str, usual: [f32; 3]) -> Formula {
    Formula::attribute(name, ValueKind::Vector, usual)
}

pub(crate) fn vector(of: [Formula; 3]) -> Formula {
    Formula::join(of).named(ValueKind::Vector)
}

pub(crate) fn normal() -> Formula {
    attribute("N", [0.0, 0.0, 1.0])
}

/// The way to the eye, or to wherever the ray came from.
fn view() -> Formula {
    Formula::attribute_or("sh_view", &normal())
}

/// Which way the surface faces in the object's own space.
pub(crate) fn own_normal() -> Formula {
    into(&normal(), Of::Normal, Space::Object)
}

/// The place in the object's own space.
pub(crate) fn own() -> Formula {
    Formula::attribute_or("obj_own", &Formula::place())
}

/// The place as the camera has it: right, up and forward. Without one, from a meter in front of the middle.
fn by_camera() -> Formula {
    let [x, y, z] = Formula::place().picks();
    Formula::attribute_or("cam_own", &vector([x, z, y + 1.0]))
}

/// The normal that is wired in, else that of the surface.
fn faces(call: &Call) -> Formula {
    call.wired("normal", ValueKind::Vector).unwrap_or_else(normal)
}

fn shader(call: &Call, input: &str) -> Shader {
    let found = call.all(input).find_map(|data| match data {
        Data::Shader(shader) => Some(Shader::clone(shader)),
        _ => None,
    });
    found.unwrap_or_default()
}

/// One number for each color.
fn spread(f: &Formula) -> Formula {
    if f.size() == 3 {
        f.clone()
    } else {
        f.to(ValueKind::Vector)
    }
}

/// How much of the light comes back from between two clear things, straight and across taken together.
fn reflected(cos: &Formula, ior: &Formula) -> Formula {
    let c = cos.abs();
    let square = ior * ior - 1.0 + &c * &c;
    let g = square.max(0.0).math(orrastra_geometry::Math::Root);
    let (less, more) = (&g - &c, &g + &c);
    let a = &less / &more;
    let b = (&c * more - 1.0) / (&c * less + 1.0);
    let part = 0.5 * (&a * &a) * (1.0 + &b * &b);
    square.is(Compare::Greater, 0.0).choose(&part, &1.0.into())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Space {
    World,
    Object,
    Camera,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Of {
    Place,
    Way,
    Normal,
}

const AXES: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// The rows that bring a way from the world to a space.
fn rows(names: [&str; 3], usual: [[f32; 3]; 3]) -> [Formula; 3] {
    std::array::from_fn(|k| attribute(names[k], usual[k]))
}

fn to_object() -> [Formula; 3] {
    rows(["obj_x", "obj_y", "obj_z"], AXES)
}

pub(crate) fn from_object() -> [Formula; 3] {
    rows(["obj_back_x", "obj_back_y", "obj_back_z"], AXES)
}

fn camera() -> [Formula; 3] {
    rows(["cam_right", "cam_up", "cam_forward"], [AXES[0], AXES[2], AXES[1]])
}

fn by_rows(rows: &[Formula; 3], v: &Formula) -> Formula {
    vector(rows.each_ref().map(|row| row.dot(v)))
}

/// By the same rows, standing up: back, where they only turn, and so a normal goes to where a way goes by them.
fn by_columns(rows: &[Formula; 3], v: &Formula) -> Formula {
    let [x, y, z] = v.picks();
    (&rows[0] * x + &rows[1] * y + &rows[2] * z).named(ValueKind::Vector)
}

/// From the world to a space.
pub(crate) fn into(v: &Formula, of: Of, to: Space) -> Formula {
    match (to, of) {
        (Space::World, _) => v.clone(),
        (Space::Object, Of::Normal) => by_columns(&from_object(), v).unit(),
        (Space::Object, Of::Way) => by_rows(&to_object(), v),
        (Space::Object, Of::Place) => by_rows(&to_object(), &(v - attribute("obj_place", [0.0; 3]))),
        (Space::Camera, Of::Place) => by_rows(&camera(), &(v - eye())),
        (Space::Camera, _) => by_rows(&camera(), v),
    }
}

/// Where the camera is: from the place, back along what lies between.
fn eye() -> Formula {
    Formula::place() - by_columns(&camera(), &by_camera())
}

/// From a space to the world.
pub(crate) fn out_of(v: &Formula, of: Of, from: Space) -> Formula {
    match (from, of) {
        (Space::World, _) => v.clone(),
        (Space::Object, Of::Normal) => by_columns(&to_object(), v).unit(),
        (Space::Object, Of::Way) => by_rows(&from_object(), v),
        (Space::Object, Of::Place) => {
            let there = by_rows(&from_object(), v) + attribute("obj_place", [0.0; 3]);
            there.named(ValueKind::Vector)
        }
        (Space::Camera, Of::Place) => (by_columns(&camera(), v) + eye()).named(ValueKind::Vector),
        (Space::Camera, _) => by_columns(&camera(), v),
    }
}

/// The way along the surface, as Blender's radial tangent: round the z axis of the object.
pub(crate) fn along(n: &Formula) -> Formula {
    let middle = attribute("obj_low", [0.0; 3]) + attribute("obj_size", [0.0; 3]) * 0.5;
    let [x, y, _] = (own() - middle).picks();
    let round = into_world(&vector([-y, x, 0.0.into()]));
    let round = Formula::attribute_or("sh_tangent", &round);
    n.cross(&round.cross(n).unit()).unit()
}

fn into_world(way: &Formula) -> Formula {
    out_of(way, Of::Way, Space::Object)
}

/// Numbers of a part that say it takes no light by reflection: only what is scattered.
fn matt() -> [(&'static str, Formula); 2] {
    [("specular_ior_level", 0.0.into()), ("ior", 1.0.into())]
}

/// Numbers of a look, and what the Principled BSDF node calls them.
const NUMBERS: [(&str, &str); 19] = [
    ("metallic", "metallic"),
    ("roughness", "roughness"),
    ("ior", "ior"),
    ("diffuse_roughness", "diffuse_roughness"),
    ("subsurface_weight", "subsurface"),
    ("specular_ior_level", "specular"),
    ("anisotropic", "anisotropy"),
    ("anisotropic_rotation", "anisotropy_rotation"),
    ("transmission_weight", "transmission"),
    ("coat_weight", "coat"),
    ("coat_roughness", "coat_roughness"),
    ("coat_ior", "coat_ior"),
    ("sheen_weight", "sheen"),
    ("sheen_roughness", "sheen_roughness"),
    ("thin_film_thickness", "film_thickness"),
    ("thin_film_ior", "film_ior"),
    ("alpha", "opacity"),
    ("subsurface_scale", "subsurface_scale"),
    ("subsurface_anisotropy", "subsurface_anisotropy"),
];
/// The same for its colors.
const COLORS: [(&str, &str); 5] = [
    ("base_color", "colour"),
    ("specular_tint", "specular_tint"),
    ("coat_tint", "coat_tint"),
    ("sheen_tint", "sheen_tint"),
    ("subsurface_radius", "subsurface_radius"),
];

/// The setting of the Principled BSDF node that stands for a number of a look.
pub fn on_principled(name: &str) -> Option<&'static str> {
    let others = [
        ("emission_color", "glow_colour"),
        ("emission_strength", "glow"),
        ("thin_wall", "thin"),
    ];
    let mut all = NUMBERS.iter().chain(&COLORS).copied().chain(others);
    all.find(|(ours, _)| *ours == name).map(|(_, id)| id)
}

fn surface(call: &Call) -> Result<Vec<Data>> {
    let mut has: Vec<_> = COLORS.iter().map(|(name, id)| (*name, call.color(id))).collect();
    has.extend(NUMBERS.iter().map(|(name, id)| (*name, call.value(id))));
    has.extend(ways(call));
    has.push(("emission_color", color(call.color("glow_colour") * call.value("glow"))));
    has.push(("emission_strength", 1.0.into()));
    let part = Part {
        much: spread(&1.0.into()),
        lobe: Lobe::All,
        thin: call.on("thin"),
        has,
    };
    Shader {
        parts: vec![part],
        ..Default::default()
    }
    .data()
}

/// The normal and the way it is brushed, where they are wired in.
fn ways(call: &Call) -> impl Iterator<Item = (&'static str, Formula)> {
    ["normal", "tangent"]
        .into_iter()
        .filter_map(|id| Some((id, call.wired(id, ValueKind::Vector)?)))
}

fn lobe(call: &Call) -> Result<Vec<Data>> {
    let (kind, own, white) = (
        call.word("kind"),
        call.color("colour"),
        Formula::fixed(&[1.0; 3], ValueKind::Color),
    );
    let mut made = Shader::default();
    match kind {
        "holdout" => made.hole = Some(1.0.into()),
        "transparent" => made.open = Some(own.clone()),
        "glow" => made.glow = Some(color(&own * call.value("strength"))),
        _ => {}
    }
    if made.formulas().next().is_some() {
        return made.data();
    }
    let one = || Formula::number(1.0);
    let rough = || ("roughness", call.value("roughness"));
    let (mut much, mut lobe, mut thin) = (white.clone(), Lobe::All, false);
    let brushed = matches!(kind, "glossy" | "metal");
    let mut has: Vec<(&'static str, Formula)> = ways(call).filter(|(id, _)| brushed || *id == "normal").collect();
    if brushed {
        has.extend([("metallic", one()), rough(), ("anisotropic", call.value("anisotropy"))]);
    }
    match kind {
        "matt" => {
            has.extend([("base_color", own), ("diffuse_roughness", call.value("roughness"))]);
            has.extend(matt());
        }
        "glossy" => {
            much = own;
            has.push(("base_color", white));
        }
        "metal" => {
            let [straight, edge] = match call.word("metal_by") {
                "ior" => metal(call),
                _ => [own, call.color("edge")],
            };
            has.extend([("base_color", straight), ("specular_tint", edge)]);
            if call.wired("film_thickness", ValueKind::Number).is_some() || call.number("film_thickness") > 0.0 {
                has.extend([
                    ("thin_film_thickness", call.value("film_thickness")),
                    ("thin_film_ior", call.value("film_ior")),
                ]);
            }
        }
        "glass" | "refraction" => {
            much = own;
            if kind == "refraction" {
                lobe = Lobe::Refraction;
            }
            has.extend([
                ("base_color", white),
                ("transmission_weight", one()),
                rough(),
                ("ior", call.value("ior")),
            ]);
        }
        "translucent" => {
            thin = true;
            has.extend([
                ("base_color", own),
                ("subsurface_weight", one()),
                ("subsurface_anisotropy", one()),
            ]);
            has.extend(matt());
        }
        "sheen" => {
            let black = Formula::fixed(&[0.0; 3], ValueKind::Color);
            let rough = ("sheen_roughness", call.value("roughness"));
            has.extend([
                ("base_color", black),
                ("sheen_tint", own),
                ("sheen_weight", one()),
                rough,
            ]);
            has.extend(matt());
        }
        "subsurface" => has.extend([
            ("base_color", own),
            ("subsurface_weight", one()),
            ("subsurface_radius", call.color("radius")),
            ("subsurface_scale", call.value("scale")),
            ("subsurface_anisotropy", call.value("anisotropy")),
            ("specular_ior_level", 0.0.into()),
            ("ior", call.value("ior")),
        ]),
        "toon" | "toon_glossy" => {
            much = own;
            lobe = if kind == "toon" { Lobe::Toon } else { Lobe::ToonShine };
            let sizes = [
                ("roughness", call.value("size")),
                ("coat_roughness", call.value("smooth")),
            ];
            has.push(("base_color", white));
            has.extend(sizes);
            has.extend(matt());
        }
        _ => bail!("{kind} is no kind of surface known here"),
    }
    made.parts.push(Part { much, lobe, thin, has });
    made.data()
}

/// How metals refract red, green and blue, and how they absorb them, as renderers have used them for long.
const METALS: [(&str, [f64; 3], [f64; 3]); 7] = [
    ("aluminum", [1.657, 0.880, 0.521], [9.224, 6.270, 4.837]),
    ("chromium", [4.370, 2.917, 1.655], [5.206, 4.231, 3.755]),
    ("copper", [0.200, 0.924, 1.102], [3.913, 2.453, 2.142]),
    ("gold", [0.143, 0.375, 1.442], [3.983, 2.386, 1.603]),
    ("silver", [0.155, 0.117, 0.138], [4.828, 3.122, 2.147]),
    ("titanium", [2.757, 2.513, 2.231], [3.867, 3.404, 3.009]),
    ("tungsten", [4.371, 3.300, 2.998], [3.501, 2.605, 2.273]),
];

/// The color of a metal straight on, and by how much it differs at the edge from what is usual: two numbers of a metal by its colors that
/// give the light of this one straight on and at 82 degrees, and nearly so in between.
fn metal(call: &Call) -> [Formula; 2] {
    let known = METALS.iter().find(|(name, ..)| *name == call.word("metal"));
    let [n, k] = match known {
        Some((_, n, k)) => [n, k].map(|x| Formula::fixed(x, ValueKind::Color)),
        None => [call.color("metal_ior"), call.color("extinction")],
    };
    let (nn, kk) = (&n * &n, &k * &k);
    let part = |by: f64| {
        let off = &n + by;
        &off * &off + &kk
    };
    let straight = color(part(-1.0) / part(1.0));
    let cos = 1.0 / 7.0;
    let (cc, ss) = (cos * cos, 1.0 - cos * cos);
    let root = |f: Formula| f.max(0.0).math(orrastra_geometry::Math::Root);
    let less = &nn - &kk - ss;
    let long = root(&less * &less + 4.0 * nn * kk);
    let turned = 2.0 * cos * root(0.5 * (&long + less));
    let across = (&long + cc - &turned) / (&long + cc + &turned);
    let (a, b) = (cc * long + ss * ss, turned * ss);
    let along = &across * (&a - &b) / (a + b);
    let usual = &straight + (1.0 - &straight) * (1.0 - cos).powi(5);
    let edge = color((0.5 * (across + along) / usual).min(1.0));
    [straight, edge]
}

/// Two ways along the surface, square to each other.
fn across() -> [Formula; 2] {
    let n = normal();
    let axis = |v: [f64; 3]| Formula::vector(v);
    let any = n.pick(2).abs().is(Compare::Less, 0.9);
    let first = any
        .choose(&axis([0.0, 0.0, 1.0]), &axis([1.0, 0.0, 0.0]))
        .cross(&n)
        .unit();
    let second = n.cross(&first);
    [first, second]
}

/// How far to the side a height is read again: so much of what the ray sees as one, and never so little that the numbers of a place can't
/// tell.
fn step(pixels: Formula) -> Formula {
    let [x, y, z] = Formula::place().abs().picks();
    let far = x.max(y).max(z);
    (number("sh_step", 1e-2) * pixels).max(1e-4).max(far * 2e-5)
}

/// How far the UV map goes on to the side: by how much its two numbers grow along the surface, in the object's own space.
fn on_the_map(way: &Formula, far: &Formula) -> Formula {
    let way = into(way, Of::Way, Space::Object);
    let [u, v] = UPWARD.map(|name| attribute(name, [0.0; 3]).dot(&way) * far);
    vector([u, v, 0.0.into()])
}

/// The same formula a little to the side: whatever place it reads is read there.
fn beside(f: &Formula, way: &Formula, far: &Formula) -> Formula {
    let there = |place: Formula, way: Formula| (place + way * far).named(ValueKind::Vector);
    let given = [
        ("P", there(Formula::place(), way.clone())),
        ("obj_own", there(own(), into(way, Of::Way, Space::Object))),
        ("cam_own", there(by_camera(), into(way, Of::Way, Space::Camera))),
    ];
    let given: HashMap<Arc<str>, Formula> = given.into_iter().map(|(name, f)| (name.into(), f)).collect();
    Formula::moved(std::slice::from_ref(f), &given, "uv", &on_the_map(way, far)).remove(0)
}

/// Blender's Filter Width, in pixels.
const FILTER: f64 = 0.1;

/// So far out of the surface, in meters, as a way in the world.
pub fn along_normal(far: &Formula) -> Formula {
    (normal() * far).named(ValueKind::Vector)
}

/// Which way the surface faces once it is moved by this.
fn bent_by(by: &Formula) -> Formula {
    let far = step(FILTER.into());
    let [a, b] = across().map(|way| &way + (beside(by, &way, &far) - by) / &far);
    let bent = a.cross(&b).unit();
    // one that is turned over still faces the eye's side
    let same = bent.dot(&normal()).is(Compare::GreaterEqual, 0.0);
    same.choose(&bent, &-&bent).named(ValueKind::Vector)
}

/// How steeply a height rises, and which way along the surface.
fn rises(height: &Formula, far: &Formula) -> Formula {
    let [a, b] = across().map(|way| &way * ((beside(height, &way, far) - height) / far));
    a + b
}

/// Which way a surface faces with a relief of this height on it, in meters.
pub(crate) fn raised(n: &Formula, height: &Formula) -> Formula {
    let bent = n - rises(height, &step(FILTER.into()));
    bent.unit().named(ValueKind::Vector)
}

fn bump(call: &Call) -> Result<Vec<Data>> {
    let mut n = faces(call);
    if let Some(map) = call.wired("normal_map", ValueKind::Color) {
        let c = map * 2.0 - 1.0;
        let to = match call.word("map_space") {
            "object" => out_of(&c, Of::Normal, Space::Object),
            "world" => c,
            _ => {
                let [x, y, z] = c.picks();
                let t = along(&n);
                let other = n.cross(&t) * (y * number("sh_tangent_sign", 1.0));
                t * x + other + &n * z
            }
        };
        let much = call.value("strength").max(0.0);
        n = (&n + (to.unit() - &n) * much).unit().named(ValueKind::Vector);
    }
    let Some(height) = call.wired("height", ValueKind::Number) else {
        return values([n]);
    };
    let far = step(call.value("width"));
    let much = call.value("strength").max(0.0);
    let high = call.value("distance") * if call.on("invert") { -1.0 } else { 1.0 };
    let bent = (&n - rises(&height, &far) * high).unit();
    values([(bent * &much + n * (1.0 - &much)).unit().named(ValueKind::Vector)])
}

/// As Cycles does it (kernel/svm/tex_coord.h), but where a shape has no UV map the tangent goes round the object's axis.
fn normal_map(call: &Call) -> Result<Vec<Data>> {
    let [x, y, z] = (call.color("colour") * 2.0 - 1.0).picks();
    let y = if call.word("convention") == "directx" { -y } else { y };
    let much = call.value("strength").max(0.0);
    let n = normal();
    let space = call.word("space");
    if space == "tangent" {
        let along = along(&n);
        let other = n.cross(&along) * (y * number("sh_tangent_sign", 1.0));
        let z = 1.0 + (z - 1.0) * much.min(1.0);
        return values([(along * (x * &much) + other * much + n * z)
            .unit()
            .named(ValueKind::Vector)]);
    }
    let c = match space.starts_with("blender_") {
        true => vector([x, -y, -z]),
        false => vector([x, y, z]),
    };
    let to = match space.ends_with("object") {
        true => out_of(&c, Of::Normal, Space::Object),
        false => c.unit(),
    };
    // on the back of a sheet it turns with the side that is seen
    let back = number("sh_back", 0.0).is(Compare::NotEqual, 0.0);
    let to = back.choose(&-&to, &to);
    values([(&n + (to - &n) * much).unit().named(ValueKind::Vector)])
}

fn displace(call: &Call) -> Result<Vec<Data>> {
    let (n, middle, scale) = (faces(call), call.value("middle"), call.value("scale"));
    let Some(v) = call.wired("vector", ValueKind::Vector) else {
        let high = (call.value("height") - middle) * scale;
        let way = match call.word("space") {
            // as much larger as the object is
            "object" => into_world(&into(&n, Of::Normal, Space::Object)),
            _ => n,
        };
        return values([(way * high).named(ValueKind::Vector)]);
    };
    call.value("height").check()?; // wrong is wrong, though the vector wins
    let v = ((v - middle) * scale).named(ValueKind::Vector);
    let moved = match call.word("space") {
        "object" => into_world(&v),
        "world" => v,
        _ => {
            let ([x, y, z], t) = (v.picks(), along(&n));
            &t * x + &n * y + n.cross(&t) * z
        }
    };
    values([moved.named(ValueKind::Vector)])
}

/// Moves the points, and has the faces say that they are of this node: whoever draws them finds what comes into `shader` by that.
fn output(call: &Call) -> Result<Vec<Data>> {
    if let Some(of) = call.any("where") {
        of.check()?;
    }
    let Some(geometry) = call.geometries("geometry").next() else {
        return Ok(vec![Geometry::empty().into()]);
    };
    let moved = call.wired("move", ValueKind::Vector);
    // copies stay copies where all of them are meant
    let one_by_one = moved.is_some() || call.any("where").is_some();
    let mut geometry = match one_by_one && geometry.may_have_copies() {
        true => geometry.real(call.bench)?,
        false => Geometry::clone(geometry),
    };
    if let Some(moved) = moved {
        let place = (Formula::place() + moved).named(ValueKind::Vector);
        geometry = geometry.set(call.bench, Domain::Point, &[("P", place)], None)?;
    }
    let only = only(call, &geometry, Domain::Face)?;
    Ok(vec![of_this(call, geometry, only)?.into()])
}

fn of_this(call: &Call, mut geometry: Geometry, only: Option<Column>) -> Result<Geometry> {
    let id: Arc<str> = call.id().clone();
    let of_none = geometry.faces.many() == 0;
    // dots have no faces that could say it
    let rows = if of_none {
        &mut geometry.whole
    } else {
        &mut geometry.faces
    };
    let had = rows.get(MATERIAL).filter(|c| c.kind == ColumnKind::Text).cloned();
    let made = Column::texts_each(call.bench, &rows.cuts.clone(), move |i, rows| {
        let many = (rows.end - rows.start) as usize;
        let Some(only) = &only else {
            return Ok(vec![id.clone(); many]);
        };
        let mut all = had
            .as_ref()
            .map_or_else(|| Ok(vec!["".into(); many]), |had| had.text_block(i))?;
        let only = only.block(i, |only: &[u8]| only.to_vec())?;
        let chosen = all.iter_mut().zip(only).filter(|(_, only)| *only != 0);
        chosen.for_each(|(text, _)| *text = id.clone());
        Ok(all)
    })?;
    rows.set(MATERIAL, made);
    let things = geometry.things.iter();
    let things = things.map(|thing| Ok(Arc::new(of_this(call, Geometry::clone(thing), None)?)));
    geometry.things = things.collect::<Result<_>>()?;
    Ok(geometry)
}
