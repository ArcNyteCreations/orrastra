// SPDX-License-Identifier: GPL-3.0-or-later
//! Picks edges of a shape and puts bevels on them, as the tool and the step do.

use std::sync::Arc;

use orrastra_field::{
    Bevel, Bevels, Eye, HandleKind, Kinds, Made, Operation, Pulled, Reached, Seam, Shape, ShapeKind, Twin, cross, long,
    scale, sub, unit,
};

use crate::dice::block;

pub type P3 = [f64; 3];

pub fn named(kind: ShapeKind, by: &str) -> Arc<Shape> {
    Shape::new(kind, &by.into())
}

pub fn cube(at: P3, half: P3, by: &str) -> Arc<Shape> {
    named(ShapeKind::Pulled(Pulled { at, ..block(half) }), by)
}

pub fn joined(a: &Arc<Shape>, b: Vec<Arc<Shape>>, how: Operation, by: &str) -> Arc<Shape> {
    let (a, seam) = (a.clone(), Seam::SHARP);
    named(ShapeKind::Joined { a, b, how, seam }, by)
}

/// The edge at a place, looked at from outside of it.
pub fn edge(twin: &Twin, at: P3, from: P3) -> Reached {
    let ahead = unit(sub(at, from));
    let right = unit(cross(ahead, [0.31, 0.2, 0.9]));
    let eye = Eye {
        from,
        right: scale(right, 1e3),
        up: scale(cross(right, ahead), 1e3),
        ahead,
        flat: false,
    };
    let kinds = Kinds {
        points: false,
        edges: true,
        faces: false,
    };
    let all = twin.under(&eye, [0.0; 2], 4.0, kinds);
    let near = |r: &Reached| long(sub(r.at, at));
    let found = all.into_iter().filter(|r| r.handle.kind == HandleKind::Edge);
    found
        .min_by(|a, b| near(a).total_cmp(&near(b)))
        .expect("an edge is there")
}

pub fn round(size: f64) -> Bevels {
    Bevels {
        size,
        flat: false,
        ratio: 1.0,
        held: true,
        follow: false,
    }
}

pub fn flat(size: f64) -> Bevels {
    Bevels {
        flat: true,
        ..round(size)
    }
}

/// The shape with its bevels, as the step does it.
pub fn put_on(shape: &Arc<Shape>, made: &Made, by: &str) -> Arc<Shape> {
    let some = |outside: bool| -> Vec<Arc<Shape>> {
        let all = made.all.iter().filter(|b| b.outside == outside);
        all.map(|b: &Bevel| named(ShapeKind::Bevel(Box::new(b.clone())), by))
            .collect()
    };
    let mut shape = shape.clone();
    for (outside, how) in [(false, Operation::Union), (true, Operation::Subtract)] {
        let b = some(outside);
        if !b.is_empty() {
            shape = joined(&shape, b, how, by);
        }
    }
    shape
}

pub fn beveled(shape: &Arc<Shape>, at: &[(P3, P3)], want: Bevels, by: &str) -> (Arc<Shape>, Made) {
    let twin = Twin::new(shape);
    let edges: Vec<Reached> = at.iter().map(|(at, from)| edge(&twin, *at, *from)).collect();
    let names: Vec<_> = edges.iter().map(|e| (&e.handle, e.on, e.rest)).collect();
    let made = twin.bevels(&names, want);
    assert!(made.without.is_empty(), "{:?}", made.without);
    (put_on(shape, &made, by), made)
}
