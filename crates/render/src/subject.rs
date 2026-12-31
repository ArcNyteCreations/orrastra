// SPDX-License-Identifier: GPL-3.0-or-later
//! What a render shows, as plain numbers: whoever has a scene makes one of these from it.
//!
//! **Light and color.** All colors and lights are linear, with the primaries of Rec. 709 and D65 as white. Light along a ray is in watts for
//! each square meter and unit of solid angle, as in Blender, and 1.0 is what a screen shows as white at exposure 0. So a white matte surface
//! under a [`Subject::sky`] of 1 comes out as 1, and so does one that faces a [`Sun`] of pi. Middle gray is 0.18. Nothing is held to what a
//! screen can show: light may be any number from 0 up, and a color outside of Rec. 709 has parts below 0, which light in the engine can't
//! have (`give` in shaders/engine.slang counts it as bad), so a wider space would be a change of these primaries here and in the step to the
//! screen. Sums count in steps of a millionth of 1.0 (rounded by chance, so nothing dimmer is lost), and one path gives 16 million at most.

use std::sync::Arc;

use anyhow::Result;
use orrastra_field::{Cells, Packed, Recipe, V3};

use crate::plain::Plain;

/// A place: three rows that bring a point of a form's own space to the world, in meters.
pub type Rows = [[f64; 4]; 3];

/// One shape in a space and a unit of its own. Many [`Thing`]s can share it.
#[derive(Clone, Debug)]
pub struct Form {
    pub kind: Kind,
    /// The box around it. It should be 100 to 1,000 units long: then the card's numbers are fine enough for it.
    pub low: V3,
    pub high: V3,
}

/// Each with what it alone needs.
#[derive(Clone, Debug)]
pub enum Kind {
    Recipe {
        /// The steps with their points ([`Recipe::packed`]), and how many of them are steps.
        steps: Arc<[Packed]>,
        many: u32,
        cells: Cells,
    },
    Cone(Packed),
    Torus(Packed),
    /// These three come from [`Form::plain`].
    Triangles(Plain),
    Lines(Plain),
    Dots(Plain),
}

impl Form {
    /// From a recipe, with so many cells along its longest side. `None` when there is nothing of it.
    pub fn recipe(recipe: &Recipe, cells: u32) -> Result<Option<Form>> {
        let (Some((low, high)), Some(cells)) = (recipe.bounds(), recipe.cells(cells)) else {
            return Ok(None);
        };
        let mut steps = recipe.packed()?;
        recipe.speed_up(&mut steps);
        Ok(Some(Form {
            kind: Kind::Recipe {
                steps: steps.into(),
                many: recipe.steps.len() as u32,
                cells,
            },
            low,
            high,
        }))
    }
}

/// A form in its place.
#[derive(Clone, Copy, Debug)]
pub struct Thing {
    /// Which of the subject's forms.
    pub form: u32,
    pub place: Rows,
    /// Which of its materials.
    pub material: u32,
    /// Whatever tells the caller which one it is. Given out for each pixel.
    pub id: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    /// How much of each color it gives back, 0 to 1.
    pub color: V3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sun {
    /// The way to it.
    pub to: [f64; 3],
    /// What falls on a surface that faces it, in watts for each square meter.
    pub light: V3,
    /// How wide it is in the sky, in degrees. The real one is 0.53. Never less than a hundredth.
    pub wide: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Subject {
    pub forms: Vec<Arc<Form>>,
    pub things: Vec<Thing>,
    pub materials: Vec<Material>,
    pub sun: Option<Sun>,
    /// Light that comes from everywhere alike.
    pub sky: V3,
}

/// Where a picture is taken from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub at: [f64; 3],
    /// To the right, up and back, each of length 1.
    pub axes: [[f64; 3]; 3],
    /// Half the picture's height, at distance 1 or, when flat, everywhere.
    pub half: f64,
    /// Without perspective. Its rays start so far before `at`.
    pub flat: Option<f64>,
}

impl View {
    /// The eye is no farther from [`View::middle`].
    pub(crate) const OFF_MIDDLE: f32 = 56.0;

    /// The point the card counts from. It is near the eye, where its numbers have to be finest, and stays the same for small moves.
    pub(crate) fn middle(&self) -> [f64; 3] {
        self.at.map(|x| (x / 64.0).round() * 64.0)
    }
}
