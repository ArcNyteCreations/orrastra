// SPDX-License-Identifier: GPL-3.0-or-later
//! What the Project brush takes the surface onto.

use std::sync::Arc;

use anyhow::{Result, ensure};
use orrastra_field::{Change, Operation, Seam, SeamKind, Shape, ShapeKind, long as norm, scale, sub};
use orrastra_scene::{Matrix, Turn, flipped, lengths};
use orrastra_strokes::{Brush, Point, Stroke};

use crate::Below;
use crate::clay::{Clay, Ground};
use crate::sculpting::TooMuch;

/// Its brush's `does`.
pub(crate) const PROJECTS: &str = "project";

/// Whether a brush needs something to go onto.
pub fn projects(brush: &Brush) -> bool {
    brush.has("does", PROJECTS)
}

/// A stroke that takes all of an object onto others, as far as `distance` in meters of the world. It has no points, and its radius is
/// that distance.
pub fn project_all(world: &Turn, distance: f64, sides: &str) -> Stroke {
    let mut brush = Brush::default();
    let settings = [
        ("does", PROJECTS.into()),
        ("radius", distance.into()),
        ("sides", sides.into()),
    ];
    for (id, value) in settings {
        brush.set(id, value).expect("it takes these");
    }
    Stroke {
        world: *world,
        ..Stroke::new(brush)
    }
}

/// Cells from the middle of the object to its rim. Where finer ones are, or the surface bends, they are finer.
const DETAIL: f64 = 100.0;

/// Lays such a stroke, with coarser cells where the finer ones are too many.
pub(crate) fn as_fine_as_goes(mut whole: Stroke, lay: impl Fn(&Stroke) -> Result<Clay>) -> Result<Clay> {
    const LEAST: f64 = 10.0;
    let mut detail = DETAIL;
    loop {
        match lay(&whole) {
            Err(why) if why.is::<TooMuch>() => {
                detail /= 2.0;
                ensure!(
                    detail >= LEAST,
                    "This shape has too many small parts to go onto others all at once. Use the Project brush, one part after the other"
                );
                whole.brush.set("detail", detail.into())?;
            }
            done => return done,
        }
    }
}

/// Such a stroke as one dab around everything there is. None for any other.
pub(crate) fn over_all(below: &Arc<Below>, clay: &Clay, stroke: &Stroke) -> Result<Option<Stroke>> {
    if !projects(&stroke.brush) || !stroke.points.is_empty() {
        return Ok(None);
    }
    ensure!(
        !below.is_endless(),
        "This shape has no end, so all of it can't go onto another. Cut it to a size first, or use the Project brush"
    );
    let ground = Ground {
        below: below.clone(),
        clay: clay.clone(),
        whole: clay.clone(),
    };
    let [low, high] = ground.whole();
    let size = sub(high, low);
    let long = lengths(&stroke.world).into_iter().fold(0.0, f64::max);
    let far = stroke.brush.number("radius");
    let radius = 1.05 * norm(size) / 2.0 * long + far;
    if below.is_empty() {
        return Ok(Some(stroke.clone()));
    }
    let mut whole = stroke.clone();
    let settings = [
        ("radius", radius.into()),
        ("distance", (far / radius).into()),
        ("strength", 1.0.into()),
        ("falloff", "constant".into()),
        ("detail", DETAIL.into()),
    ];
    for (id, value) in settings {
        whole.brush.set(id, value)?;
    }
    whole.points = vec![Point {
        at: std::array::from_fn(|k| (low[k] + high[k]) / 2.0),
        out: [0.0, 0.0, 1.0],
        radius,
        apart: radius,
        pressure: 1.0,
        tilt: [0.0; 2],
        turn: 0.0,
        time: 0.0,
    }];
    Ok(Some(whole))
}

/// Shapes of other objects, each where it stands in the space of the one that is sculpted.
#[derive(Clone, Debug, Default)]
pub struct Onto(Vec<There>);

type There = (Matrix, Arc<Shape>);

/// The same shapes at the same places: whoever reads them from a node finds what was there for the hand.
impl PartialEq for Onto {
    fn eq(&self, other: &Onto) -> bool {
        /// In meters. Farther out a turn is known no better.
        const FAR: f64 = 10.0;
        let same = |((a, one), (b, two)): (&There, &There)| Arc::ptr_eq(one, two) && a.same(b, FAR);
        self.0.len() == other.0.len() && self.0.iter().zip(&other.0).all(same)
    }
}

impl Onto {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// One more at a place. What puts a shape in its place counts as that, as a node has other objects' shapes.
    pub fn add(&mut self, at: Matrix, shape: &Arc<Shape>) {
        let (turn, more, of) = match &shape.kind {
            ShapeKind::Placed(spot, of) => (flipped(&spot.axes.map(|a| scale(a, spot.size))), spot.at, of),
            ShapeKind::Changed {
                of,
                change: Change::Matrix([x, y, z, at]),
            } => (flipped(&[*x, *y, *z]), *at, of),
            _ => return self.0.push((at, shape.clone())),
        };
        self.add(at.of(&Matrix { turn, at: more }), of);
    }

    /// All of them as one.
    pub(crate) fn shape(&self) -> Option<Arc<Shape>> {
        let name = "".into();
        let mut all = self.0.iter().map(|(there, of)| {
            let [x, y, z] = flipped(&there.turn);
            let change = Change::Matrix([x, y, z, there.at]);
            match *there == Matrix::NONE {
                true => of.clone(),
                false => Shape::new(ShapeKind::Changed { of: of.clone(), change }, &name),
            }
        });
        let a = all.next()?;
        let b: Vec<Arc<Shape>> = all.collect();
        if b.is_empty() {
            return Some(a);
        }
        let seam = Seam {
            kind: SeamKind::Sharp,
            size: 0.0,
            steps: 1,
        };
        let how = Operation::Union;
        Some(Shape::new(ShapeKind::Joined { a, b, how, seam }, &name))
    }
}
