// SPDX-License-Identifier: GPL-3.0-or-later
use std::sync::Arc;

use crate::Join;

/// What runs through a wire that carries a shape: how it is made, step by step, in meters and 64 bits. Nothing is worked out
/// here and nothing has a limit; whoever draws or measures it makes [`crate::Recipe`]s from it.
#[derive(Debug)]
pub struct Shape {
    pub kind: ShapeKind,
    /// Something its node does is left out or simpler here than it should be.
    pub partly: bool,
}

#[derive(Debug)]
pub enum ShapeKind {
    Pulled(Pulled),
    /// Bottom and top radius, half the height.
    Cone {
        at: [f64; 3],
        degrees: [f64; 3],
        size: [f64; 3],
    },
    /// Ring and tube.
    Torus {
        at: [f64; 3],
        degrees: [f64; 3],
        size: [f64; 2],
    },
    /// Scaled, turned about X, then Y, then Z, then moved.
    Placed {
        at: [f64; 3],
        degrees: [f64; 3],
        size: f64,
        of: Arc<Shape>,
    },
    /// All of `b`, one after the other, joined to `a` or cut out of it.
    Joined {
        a: Arc<Shape>,
        b: Vec<Arc<Shape>>,
        how: Join,
        seam: Bend,
    },
    /// Made by a node that Orrastra can't work out yet.
    Unknown,
}

/// An outline pulled along Z, up and down from its middle.
#[derive(Debug)]
pub struct Pulled {
    pub at: [f64; 3],
    pub degrees: [f64; 3],
    pub outline: Contour,
    /// Half the width and height of a box. The others use the first, from the middle to a corner.
    pub half: [f64; 2],
    pub tall: f64,
    pub corner: Bend,
    pub low: Bend,
    pub high: Bend,
    /// Radians round Z, of the outline alone.
    pub turn: f64,
    /// Every edge has the same flat bevel, so three of them meet at a corner.
    pub block: bool,
}

#[derive(Debug)]
pub enum Contour {
    Box,
    Circle,
    Sides(u32),
    Drawn(Vec<[f64; 2]>),
    /// Not an outline, but a round tube through these places, each with its radius.
    Tube(Vec<([f64; 3], f64)>),
}

/// How an edge is taken off: sharp at size 0, else rounded, or with a flat bevel.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bend {
    pub size: f64,
    pub flat: bool,
}

impl Shape {
    /// How many solids it is made of, those that cut too. Counts no further than a million.
    pub fn many(&self) -> u64 {
        let (mut left, mut many) = (vec![self], 0u64);
        while let Some(shape) = left.pop().filter(|_| many < 1_000_000) {
            match &shape.kind {
                ShapeKind::Placed { of, .. } => left.push(of),
                ShapeKind::Joined { a, b, .. } => {
                    left.push(a);
                    left.extend(b.iter().map(|b| &**b));
                }
                _ => many = many.saturating_add(1),
            }
        }
        many
    }

    pub fn new(kind: ShapeKind, partly: bool) -> Arc<Shape> {
        Arc::new(Shape { kind, partly })
    }
}

impl ShapeKind {
    fn take(&mut self) -> Vec<Arc<Shape>> {
        match std::mem::replace(self, ShapeKind::Unknown) {
            ShapeKind::Placed { of, .. } => vec![of],
            ShapeKind::Joined { a, mut b, .. } => {
                b.push(a);
                b
            }
            _ => vec![],
        }
    }
}

impl Drop for Shape {
    /// Without calling itself for each shape inside another, for which a long chain has too many.
    fn drop(&mut self) {
        let mut left = self.kind.take();
        while let Some(shape) = left.pop() {
            if let Some(mut shape) = Arc::into_inner(shape) {
                left.extend(shape.kind.take());
            }
        }
    }
}

/// Where X, Y and Z point after turning about X, then Y, then Z. To the bit the same on every PC.
pub fn turned(degrees: [f64; 3]) -> [[f64; 3]; 3] {
    let [(sx, cx), (sy, cy), (sz, cz)] = degrees.map(|d| match d {
        d if d % 90.0 == 0.0 => [(0.0, 1.0), (1.0, 0.0), (0.0, -1.0), (-1.0, 0.0)][(d / 90.0).rem_euclid(4.0) as usize],
        d => libm::sincos(d.to_radians()),
    });
    [
        [cz * cy, sz * cy, -sy],
        [cz * sy * sx - sz * cx, sz * sy * sx + cz * cx, cy * sx],
        [cz * sy * cx + sz * sx, sz * sy * cx - cz * sx, cy * cx],
    ]
}
