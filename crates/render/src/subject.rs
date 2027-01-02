// SPDX-License-Identifier: GPL-3.0-or-later
//! What a render shows, as plain numbers: whoever has a scene makes one of these from it.
//!
//! **Light and color.** All colors and lights are linear, with the primaries of Rec. 709 and D65 as white. Light along a ray is in watts for
//! each square meter and unit of solid angle, as in Blender, and 1.0 is what a screen shows as white at exposure 0. So a white matte surface
//! under a [`Subject::sky`] of 1 comes out as 1, and so does one that faces a sun of pi. Middle gray is 0.18. Nothing is held to what a
//! screen can show: light may be any number from 0 up, and a color outside of Rec. 709 has parts below 0, which light in the engine can't
//! have (`give` in shaders/engine.slang counts it as bad), so a wider space would be a change of these primaries here and in the step to the
//! screen. Sums count in steps of a millionth of 1.0 (rounded by chance, so nothing dimmer is lost), and one path gives 16 million at most.

use std::sync::Arc;

use orrastra_field::{Gauge, Shape, Spot, V3, Written};
use orrastra_geometry::LightPicture;

use crate::detail::Detail;
use crate::fog::Fog;
use crate::lights::Lamp;
use crate::material::Material;
use crate::plain::Plain;
use crate::smoke::Smoke;

/// A place: three rows that bring a point of a form's own space to the world, in meters.
pub type Rows = [[f64; 4]; 3];

/// One shape in a space and a unit of its own. Many [`Thing`]s can share it.
#[derive(Clone, Debug)]
pub struct Form {
    pub kind: Kind,
    /// The box around it. It should be 100 to 1,000 units long: then the card's numbers are fine enough for it.
    pub low: V3,
    pub high: V3,
    /// What it was written from.
    pub(crate) shape: Option<Arc<Shape>>,
}

/// Each with what it alone needs.
#[derive(Clone, Debug)]
pub enum Kind {
    Recipe(Arc<Written>),
    /// These come from [`Form::plain`].
    Triangles(Plain),
    Lines(Plain),
    Dots(Plain),
    /// Points with a size: see [`crate::Point::ball`].
    Balls(Plain),
    /// Hair and tubes, from [`Form::strands`].
    Strands(Plain),
}

impl Form {
    /// Whether it is the same form, be it made a second time.
    pub(crate) fn same(self: &Arc<Form>, other: &Arc<Form>) -> bool {
        Arc::ptr_eq(self, other)
            || (self.low, self.high) == (other.low, other.high)
                && match (&self.kind, &other.kind) {
                    (Kind::Recipe(a), Kind::Recipe(b)) => a == b,
                    (Kind::Triangles(a), Kind::Triangles(b)) => a.same(b),
                    (Kind::Lines(a), Kind::Lines(b)) => a.same(b),
                    (Kind::Dots(a), Kind::Dots(b)) | (Kind::Balls(a), Kind::Balls(b)) => a.same(b),
                    (Kind::Strands(a), Kind::Strands(b)) => a.same(b),
                    _ => false,
                }
    }

    fn recipe(written: Written, shape: &Arc<Shape>) -> Form {
        Form {
            low: written.low,
            high: written.high,
            kind: Kind::Recipe(Arc::new(written)),
            shape: Some(shape.clone()),
        }
    }

    /// What is drawn of a shape, each with all its places in the shape's space. What the card has no steps for is left out:
    /// [`Written::all`] says why.
    pub fn all_of(shape: &Arc<Shape>) -> Forms {
        Form::all_in(&Gauge::new(shape)).0
    }

    /// The same, and whether nothing is left out.
    pub fn all_in(gauge: &Gauge) -> (Forms, bool) {
        let (all, left_out) = Written::all(gauge);
        let form = |(written, spots): (Written, Vec<Spot>)| {
            let places = spots.iter().map(|spot| written.place(spot)).collect();
            (Arc::new(Form::recipe(written, gauge.shape())), places)
        };
        (all.into_iter().map(form).collect(), left_out.is_empty())
    }
}

/// Forms, each with all its places.
pub type Forms = Vec<(Arc<Form>, Vec<Rows>)>;

/// A form in its place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Thing {
    /// Which of the subject's forms.
    pub form: u32,
    pub place: Rows,
    /// Which of its materials.
    pub material: u32,
    /// Whatever tells the caller which one it is. Given out for each pixel.
    pub id: u32,
    /// Which of the subject's objects it is a part of. Only materials ask for that.
    pub object: u32,
}

/// Many things that stay as they are to each other, such as the copies in one geometry. They are made ready on the card once, and stay so
/// wherever the crowd stands, whoever it belongs to and whatever changes beside it. Lines and dots can't be in one.
#[derive(Clone, Debug, Default)]
pub struct Crowd {
    pub forms: Vec<Arc<Form>>,
    /// In the crowd's own space. `form` is one of its own forms, `material` a place in [`CrowdPlaced::materials`], and the other numbers come
    /// on top of the crowd's.
    pub things: Vec<Thing>,
}

/// A crowd in its place. A ray goes through each alone, so a subject should have only a few, of thousands of things.
#[derive(Clone, Debug)]
pub struct CrowdPlaced {
    pub crowd: Arc<Crowd>,
    pub place: Rows,
    pub materials: Vec<u32>,
    pub id: u32,
    pub object: u32,
}

impl PartialEq for CrowdPlaced {
    /// By where the crowd is kept.
    fn eq(&self, o: &CrowdPlaced) -> bool {
        Arc::ptr_eq(&self.crowd, &o.crowd)
            && (self.place, self.id, self.object) == (o.place, o.id, o.object)
            && self.materials == o.materials
    }
}

/// A geometry that is too large to be on the card at its finest, in its place. Only plain views draw it.
#[derive(Clone)]
pub struct Large {
    pub detail: Arc<dyn Detail>,
    pub place: Rows,
    pub material: u32,
    pub id: u32,
    pub object: u32,
}

impl PartialEq for Large {
    /// By where the geometry is kept.
    fn eq(&self, o: &Large) -> bool {
        std::ptr::addr_eq(Arc::as_ptr(&self.detail), Arc::as_ptr(&o.detail))
            && (self.place, self.material, self.id, self.object) == (o.place, o.material, o.id, o.object)
    }
}

impl std::fmt::Debug for Large {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("Large").field("id", &self.id).finish_non_exhaustive()
    }
}

/// What the formulas of a material can ask of an object: see [`crate::KNOWN`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Object {
    /// From its own space to the world.
    pub place: Rows,
    /// The box around all of it, in its own space: from 0 to 1 in here are generated coordinates.
    pub low: V3,
    pub high: V3,
    /// Red, green, blue and alpha.
    pub color: [f32; 4],
    pub index: f32,
    /// 0 to 1, another one for each object.
    pub random: f32,
    /// Lamps that are chosen for it send light by way of this one: see [`crate::Lamp::throws`].
    pub throws: bool,
}

impl Default for Object {
    fn default() -> Object {
        Object {
            place: std::array::from_fn(|r| std::array::from_fn(|c| if r == c { 1.0 } else { 0.0 })),
            low: [0.0; 3],
            high: [1.0; 3],
            color: [1.0; 4],
            index: 0.0,
            random: 0.0,
            throws: false,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Subject {
    pub forms: Vec<Arc<Form>>,
    pub things: Vec<Thing>,
    pub crowds: Vec<CrowdPlaced>,
    pub larges: Vec<Large>,
    /// Those that aren't here are as [`Object::default`] says.
    pub objects: Vec<Object>,
    pub materials: Vec<Material>,
    pub lamps: Vec<Lamp>,
    /// What its [`crate::LampKind::Sky`]s show, and what stands in front of other lamps.
    pub light_pictures: Vec<Arc<LightPicture>>,
    /// Light that comes from everywhere alike.
    pub sky: V3,
    pub smokes: Vec<Smoke>,
    pub fogs: Vec<Fog>,
    /// What of it moves while the shutter is open.
    pub moves: Moves,
    pub strands: Strands,
}

/// How strands are drawn: the three curve shapes of Blender.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Strands {
    /// Round, and a smooth curve through their points.
    #[default]
    Round,
    /// Round, and straight from point to point.
    Straight,
    /// Flat, always turned to who looks, and shaded as if they were round. Quicker.
    Ribbons,
}

impl Strands {
    /// As shaders/strands.slang has it.
    pub(crate) fn on_card(self) -> u32 {
        match self {
            Strands::Round => 0,
            Strands::Straight => 1,
            Strands::Ribbons => 2,
        }
    }
}

impl Subject {
    /// Some of its shapes are of many pieces, or have bevels.
    pub(crate) fn has_pieces(&self) -> bool {
        let has = |f: &Arc<Form>| matches!(&f.kind, Kind::Recipe(written) if written.has_pieces());
        self.forms.iter().any(has) || self.crowds.iter().any(|c| c.crowd.forms.iter().any(has))
    }

    /// None of them is of many pieces, but some have bevels.
    pub(crate) fn has_only_bevels(&self) -> bool {
        let many = |f: &Arc<Form>| matches!(&f.kind, Kind::Recipe(written) if written.has_many_pieces());
        self.has_pieces() && !self.forms.iter().any(many)
    }

    pub(crate) fn has_strands(&self) -> bool {
        self.forms.iter().any(|f| matches!(f.kind, Kind::Strands(_)))
    }

    /// Or light that goes under a surface: the programs are the same.
    pub(crate) fn has_glass(&self) -> bool {
        self.materials.iter().any(|m| m.clear().is_some() || m.goes_under())
    }
}

/// Where things, objects and lamps are while the shutter is open, each by its number in the subject: at moments that are evenly apart, two
/// at least, the first as it opens and the last as it closes. In between it goes straight from one to the next, so what turns needs a moment
/// every few degrees. What isn't here stands still. One that is flat at some moment, or turned inside out on the way, counts as standing still.
/// Crowds stand still: they are for plain views, which have no shutter.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Moves {
    pub things: Vec<(u32, Vec<Rows>)>,
    pub objects: Vec<(u32, Vec<Rows>)>,
    /// They keep their kind.
    pub lamps: Vec<(u32, Vec<Lamp>)>,
    /// Things that are there from one time to another alone, counted from 0 as it opens to 1 as it closes. What changes its shape is one of these for
    /// each of many moments.
    pub whiles: Vec<(u32, [f32; 2])>,
}

impl Moves {
    pub fn is_empty(&self) -> bool {
        self.things.is_empty() && self.objects.is_empty() && self.lamps.is_empty() && self.whiles.is_empty()
    }
}

impl Subject {
    /// Whether a picture of this is a picture of the other, too, for a plain view or for one that is `lit` by what is there. Forms are only compared by where they are kept.
    pub fn same(&self, other: &Subject, lit: bool) -> bool {
        let forms = |(a, b): (&Arc<Form>, &Arc<Form>)| Arc::ptr_eq(a, b);
        self.forms.len() == other.forms.len()
            && self.forms.iter().zip(&other.forms).all(forms)
            && (!lit || (&self.lamps, self.sky, &self.fogs) == (&other.lamps, other.sky, &other.fogs))
            && (!lit
                || self.light_pictures.len() == other.light_pictures.len()
                    && self
                        .light_pictures
                        .iter()
                        .zip(&other.light_pictures)
                        .all(|(a, b)| Arc::ptr_eq(a, b)))
            && (!lit
                || self.smokes.len() == other.smokes.len()
                    && self.smokes.iter().zip(&other.smokes).all(|(a, b)| a.same(b)))
            && self.things == other.things
            && self.crowds == other.crowds
            && self.larges == other.larges
            && self.objects == other.objects
            && self.materials == other.materials
            && self.moves == other.moves
            && self.strands == other.strands
    }
}
