// SPDX-License-Identifier: GPL-3.0-or-later
//! What a cut shows inside. A step says that the layers of a material lie on the shape as it is there ([`Change::Coat`]). Whatever takes
//! something off after it bares them: at each place they are as deep as it lies under the shape as it was.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::deform::Deform;
use crate::shape::{Change, Operation, Shape, ShapeKind};

impl Shape {
    /// The shape as if nothing had been taken off or worn away since its layers were put on, where it is now: turned, bent and copied as
    /// it is. What was put on later counts as if it had layers of its own. None: no step says where they lie.
    pub(crate) fn uncut(self: &Arc<Shape>) -> Option<Arc<Shape>> {
        let key = |s: &Arc<Shape>| Arc::as_ptr(s);
        let mut known = HashMap::<_, Option<Arc<Shape>>>::new();
        let (mut stack, mut seen) = (vec![(self, false)], HashSet::new());
        while let Some((shape, done)) = stack.pop() {
            if !shape.coated {
                continue;
            }
            if done {
                known.insert(key(shape), shape.before(&|s| known.get(&key(s)).cloned().flatten()));
            } else if seen.insert(key(shape)) {
                stack.push((shape, true));
                stack.extend(shape.from().into_iter().map(|s| (s, false)));
            }
        }
        known.remove(&key(self))?
    }

    fn before(&self, of: &dyn Fn(&Arc<Shape>) -> Option<Arc<Shape>>) -> Option<Arc<Shape>> {
        let kind = match &self.kind {
            ShapeKind::Changed {
                of: a,
                change: Change::Coat,
            } => return Some(a.clone()), // the last one counts: it was painted again
            ShapeKind::Placed(spot, a) => ShapeKind::Placed(*spot, of(a)?),
            ShapeKind::Changed { of: a, change } if moves(change) => ShapeKind::Changed {
                of: of(a)?,
                change: change.clone(),
            },
            ShapeKind::Changed { of: a, .. } => return of(a),
            ShapeKind::Joined { a, b, how, seam } if *how == Operation::Union && !seam.kind.marks() => {
                let own = |s: &Arc<Shape>| of(s).unwrap_or_else(|| s.clone());
                ShapeKind::Joined {
                    a: own(a),
                    b: b.iter().map(own).collect(),
                    how: *how,
                    seam: *seam,
                }
            }
            ShapeKind::Joined { a, .. } => return of(a),
            ShapeKind::Between { a, b, .. } => return of(a).or_else(|| of(b)),
            _ => return None,
        };
        Some(Shape::new(kind, &self.by))
    }
}

/// Whether it takes the layers along. All else wears them or digs into them.
fn moves(change: &Change) -> bool {
    match change {
        Change::Deform(deform) => !matches!(deform, Deform::Noise { .. } | Deform::Picture { .. }),
        Change::Mirror(_)
        | Change::Array { .. }
        | Change::Radial { .. }
        | Change::Copies(_)
        | Change::Matrix(_)
        | Change::Material(_)
        | Change::Inside(_) => true,
        Change::Shell(_) | Change::Offset(_) | Change::Relief { .. } | Change::Tiles { .. } | Change::Coat => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shape::{Seam, SeamKind, Spot};
    use crate::{Bend, Contour, Ends, Gauge, Lean, Pulled};

    fn made(kind: ShapeKind) -> Arc<Shape> {
        Shape::new(kind, &"test".into())
    }

    fn changed(of: &Arc<Shape>, change: Change) -> Arc<Shape> {
        made(ShapeKind::Changed { of: of.clone(), change })
    }

    fn joined(a: &Arc<Shape>, b: &Arc<Shape>, how: Operation, kind: SeamKind) -> Arc<Shape> {
        let seam = Seam { kind, ..Seam::SHARP };
        made(ShapeKind::Joined {
            a: a.clone(),
            b: vec![b.clone()],
            how,
            seam,
        })
    }

    /// What takes something off is as if it had never been, and what moves the shape moves its layers too.
    #[test]
    fn layers_lie_where_the_shape_was() {
        let block = |at: [f64; 3], half: f64| {
            made(ShapeKind::Pulled(Pulled {
                at,
                degrees: [0.0; 3],
                off: [0.0; 3],
                outline: Contour::Box,
                half: [half; 2],
                tall: half,
                corner: Bend::default(),
                low: Bend::default(),
                high: Bend::default(),
                turn: 0.0,
                lean: Lean::default(),
                ends: Ends::Edged,
                wall: 0.0,
                names: vec![],
                points: vec![],
                along: 2,
            }))
        };
        let whole = block([0.0; 3], 1.0);
        assert!(whole.uncut().is_none());
        let coated = changed(&whole, Change::Coat);
        let cut = joined(
            &coated,
            &block([0.0, 0.0, 2.0], 2.0),
            Operation::Subtract,
            SeamKind::Sharp,
        );
        let worn = changed(&changed(&cut, Change::Offset(-0.1)), Change::Shell(0.05));
        let here = Spot::new([5.0, 0.0, 0.0], [0.0; 3], 2.0);
        let moved = made(ShapeKind::Placed(here, worn.clone()));
        let depth = |shape: &Arc<Shape>, p: [f64; 3]| -Gauge::new(&shape.uncut().unwrap()).probe().value(p);
        // a place in the middle of the cut, a quarter under a side
        assert!((depth(&worn, [0.75, 0.0, 0.0]) - 0.25).abs() < 1e-9);
        assert!((depth(&moved, [6.5, 0.0, 0.0]) - 0.5).abs() < 1e-9);
        // what is put on after it has a side of its own, and a second coat covers the cut
        let more = joined(&cut, &block([3.0, 0.0, 0.0], 0.5), Operation::Union, SeamKind::Sharp);
        assert!((depth(&more, [3.0, 0.0, 0.4]) - 0.1).abs() < 1e-9);
        assert!(depth(&changed(&cut, Change::Coat), [0.0; 3]).abs() < 1e-9);
    }
}
