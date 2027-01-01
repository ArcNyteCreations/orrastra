// SPDX-License-Identifier: GPL-3.0-or-later
//! The shape below the strokes, seen as it lies in the world.

use std::ops::Deref;
use std::sync::Arc;

use orrastra_field::{Change, Gauge, Shape, ShapeKind};
use orrastra_scene::{Turn, lengths, sized};
use orrastra_strokes::Dab;

use crate::clay::P3;

/// The shape that strokes lie on, as the brushes see it: an object that was scaled unevenly is as long along each axis as it is in
/// the world. So a cube made flat takes a stroke as a plate does that was made flat, and no cell is a thousand times as fine along
/// one axis as a brush needs.
pub struct Below {
    pub shape: Arc<Shape>,
    /// So many times as long as the shape's own axes.
    pub(crate) stretch: P3,
    gauge: Gauge,
}

/// An object whose axes differ less than this, as a part of the longest, was scaled evenly.
const EVEN: f64 = 0.01;

impl Below {
    /// `world` is what a step in the shape is in the world when the first stroke begins. Later ones go by the same cells.
    pub fn new(shape: &Arc<Shape>, world: &Turn) -> Below {
        let long = lengths(world);
        let [least, most] = [
            long.into_iter().fold(f64::INFINITY, f64::min),
            long.into_iter().fold(0.0, f64::max),
        ];
        let uneven = least > 0.0 && most.is_finite() && most - least > EVEN * most;
        let stretch = if uneven { long } else { [1.0; 3] };
        let gauge = if uneven {
            let [x, y, z] = sized(stretch);
            let change = Change::Matrix([x, y, z, [0.0; 3]]);
            let seen = ShapeKind::Changed {
                of: shape.clone(),
                change,
            };
            Gauge::new(&Shape::new(seen, &"".into()))
        } else {
            Gauge::new(shape)
        };
        Below {
            shape: shape.clone(),
            stretch,
            gauge,
        }
    }

    /// What a value here is multiplied with to be one of the shape's.
    pub(crate) fn times(&self) -> f64 {
        1.0 / self.stretch.into_iter().fold(f64::INFINITY, f64::min)
    }

    /// A dab in the shape's space as it lies here.
    pub(crate) fn here(&self, mut dab: Dab) -> Dab {
        if self.stretch != [1.0; 3] {
            dab.at = std::array::from_fn(|k| dab.at[k] * self.stretch[k]);
            dab.frame = self.world(&dab.frame);
        }
        dab
    }

    /// A turn of the shape's space as one of this.
    pub(crate) fn world(&self, turn: &Turn) -> Turn {
        turn.map(|row| std::array::from_fn(|k| row[k] / self.stretch[k]))
    }
}

/// How far places here are from it.
impl Deref for Below {
    type Target = Gauge;

    fn deref(&self) -> &Gauge {
        &self.gauge
    }
}
