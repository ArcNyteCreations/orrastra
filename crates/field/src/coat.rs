// SPDX-License-Identifier: GPL-3.0-or-later
//! What a cut shows inside. A step says that the layers of a material lie on the shape as it is there ([`Change::Coat`]). Whatever takes
//! something off after it bares them: at each place they are as deep as it lies under the shape as it was.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::deform::Deform;
use crate::shape::{Change, Operation, Seam, Shape, ShapeKind};

/// Where the layers of a shape lie.
#[derive(Clone)]
struct Lain {
    /// The shape they were put on, where it is now.
    on: Arc<Shape>,
    /// Something was joined since: what is there now counts as well, as it is.
    joined: bool,
    /// Something was taken off since.
    cut: bool,
}

impl Lain {
    fn whole(&self, now: &Arc<Shape>) -> Arc<Shape> {
        match self.joined {
            true => sharp(now.clone(), vec![self.on.clone()], Operation::Union),
            false => self.on.clone(),
        }
    }
}

fn sharp(a: Arc<Shape>, b: Vec<Arc<Shape>>, how: Operation) -> Arc<Shape> {
    let by = a.by.clone();
    let seam = Seam::SHARP;
    Shape::new(ShapeKind::Joined { a, b, how, seam }, &by)
}

impl Shape {
    /// The shape as if nothing had been taken off or worn away since its layers were put on, where it is now: turned, bent and copied as
    /// it is. What was put on later counts as if it had layers of its own, also where it stands in a hole: the hole stays cut out there.
    /// None: no step says where they lie.
    pub(crate) fn uncut(self: &Arc<Shape>) -> Option<Arc<Shape>> {
        let key = |s: &Arc<Shape>| Arc::as_ptr(s);
        let mut known = HashMap::<_, Option<Lain>>::new();
        let (mut stack, mut seen) = (vec![(self, false)], HashSet::new());
        while let Some((shape, done)) = stack.pop() {
            if !shape.coated {
                continue;
            }
            if done {
                known.insert(key(shape), shape.lain(&|s| known.get(&key(s)).cloned().flatten()));
            } else if seen.insert(key(shape)) {
                stack.push((shape, true));
                stack.extend(shape.from().into_iter().map(|s| (s, false)));
            }
        }
        Some(known.remove(&key(self))??.whole(self))
    }

    fn lain(self: &Arc<Shape>, of: &dyn Fn(&Arc<Shape>) -> Option<Lain>) -> Option<Lain> {
        let moved = |a: &Arc<Shape>, kind: &dyn Fn(Arc<Shape>) -> ShapeKind| {
            let lain = of(a)?;
            let on = Shape::new(kind(lain.on.clone()), &self.by);
            Some(Lain { on, ..lain })
        };
        let less = |a: &Arc<Shape>| {
            let (joined, cut) = (false, true);
            of(a).map(|lain| Lain {
                on: lain.whole(a),
                joined,
                cut,
            })
        };
        match &self.kind {
            // the last one counts: it was painted again
            ShapeKind::Changed {
                of: a,
                change: Change::Coat,
            } => Some(Lain {
                on: a.clone(),
                joined: false,
                cut: false,
            }),
            ShapeKind::Placed(spot, a) => moved(a, &|a| ShapeKind::Placed(*spot, a)),
            ShapeKind::Changed { of: a, change } if moves(change) => moved(a, &|of| ShapeKind::Changed {
                of,
                change: change.clone(),
            }),
            ShapeKind::Changed { of: a, .. } => less(a),
            ShapeKind::Joined { a, b, how, seam } if *how == Operation::Union && !seam.kind.marks() => {
                let parts: Vec<_> = std::iter::once(a).chain(b).collect();
                // what was cut from a part, without the places where the others stand now
                let bare = parts.iter().enumerate().filter_map(|(i, part)| {
                    let on = of(part).filter(|lain| lain.cut)?.whole(part);
                    let others = parts.iter().enumerate().filter(|(k, _)| *k != i);
                    let others: Vec<_> = others.map(|(_, other)| (*other).clone()).collect();
                    Some(match others.is_empty() {
                        true => on,
                        false => sharp(on, others, Operation::Subtract),
                    })
                });
                let mut bare: Vec<_> = bare.collect();
                let cut = !bare.is_empty();
                let on = match bare.len() {
                    0 => self.clone(),
                    1 => bare.remove(0),
                    _ => sharp(bare.remove(0), bare, Operation::Union),
                };
                Some(Lain { on, joined: cut, cut })
            }
            ShapeKind::Joined { a, .. } => less(a),
            ShapeKind::Between { a, b, .. } => less(a).or_else(|| less(b)),
            _ => None,
        }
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
    use crate::shape::{SeamKind, Spot};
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
        // what stands in the hole too, whichever comes first and however they meet, and the bottom of the hole stays as deep as it was
        let bolt = block([0.0, 0.0, 0.2], 0.3);
        for (a, b) in [(&cut, &bolt), (&bolt, &cut)] {
            for seam in [SeamKind::Sharp, SeamKind::Round] {
                let both = Seam {
                    kind: seam,
                    size: 0.05,
                    ..Seam::SHARP
                };
                let kind = ShapeKind::Joined {
                    a: a.clone(),
                    b: vec![b.clone()],
                    how: Operation::Union,
                    seam: both,
                };
                let both = made(kind);
                assert!(depth(&both, [0.0, 0.0, 0.5]).abs() < 1e-9, "{seam:?}");
                assert!((depth(&both, [0.7, 0.0, 0.0]) - 0.3).abs() < 1e-9, "{seam:?}");
                // one more cut, through both of them
                let again = joined(
                    &both,
                    &block([0.0, 1.0, 0.0], 1.0),
                    Operation::Subtract,
                    SeamKind::Sharp,
                );
                assert!((depth(&again, [0.0, 0.0, 0.4]) - 0.1).abs() < 1e-9, "{seam:?}");
                assert!((depth(&again, [0.9, 0.0, -0.5]) - 0.1).abs() < 1e-9, "{seam:?}");
            }
        }
    }
}
