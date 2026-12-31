// SPDX-License-Identifier: GPL-3.0-or-later
//! What a render shows, as plain numbers: whoever has a scene makes one of these from it.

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
    /// The steps of a recipe with their points ([`Recipe::packed`]), or the one that says what a cone or a torus is like.
    pub steps: Arc<[Packed]>,
    /// How many of them are steps.
    pub many: u32,
    pub cells: Cells,
    /// The box around it. It should be 100 to 1,000 units long: then the card's numbers are fine enough for it.
    pub low: V3,
    pub high: V3,
    /// Of triangles, lines and dots, which have no steps: [`Form::plain`].
    pub plain: Option<Plain>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Recipe,
    Cone,
    Torus,
    Triangles,
    Lines,
    Dots,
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
            kind: Kind::Recipe,
            steps: steps.into(),
            many: recipe.steps.len() as u32,
            cells,
            low,
            high,
            plain: None,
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
    /// What falls on a surface that faces it.
    pub light: V3,
    /// How wide it is in the sky, in degrees. The real one is 0.53.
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
