// SPDX-License-Identifier: GPL-3.0-or-later
//! Where one shape can have another surface than one it was made from: a part with hundreds of cuts changes at one of them, and what
//! hangs on the rest of its surface stays as it is.

use std::sync::Arc;

use crate::hang::mark;
use crate::shape::{Operation, Shape, ShapeKind};

type Box3 = [[f64; 3]; 2];

fn round(a: Box3, b: Box3) -> Box3 {
    [
        std::array::from_fn(|k| a[0][k].min(b[0][k])),
        std::array::from_fn(|k| a[1][k].max(b[1][k])),
    ]
}

fn wider([low, high]: Box3, by: f64) -> Box3 {
    [low.map(|x| x - by), high.map(|x| x + by)]
}

/// For a step: what changed of that alone, and where its seam can carry a change of what it is laid on, and how far.
type Step = (Option<Box3>, Option<(Box3, f64)>);

/// None where they don't meet.
fn inside(a: Box3, b: Box3) -> Option<Box3> {
    let low: [f64; 3] = std::array::from_fn(|k| a[0][k].max(b[0][k]));
    let high: [f64; 3] = std::array::from_fn(|k| a[1][k].min(b[1][k]));
    (0..3).all(|k| low[k] <= high[k]).then_some([low, high])
}

/// A box round every place where the surfaces of two shapes can differ. None when nowhere. It goes by which steps are the very same
/// things in memory, so it is quick, and for shapes that have nothing in common it is a box round both.
pub fn changed(old: &Arc<Shape>, new: &Arc<Shape>) -> Option<Box3> {
    let (mut old, mut new) = (old, new);
    let mut steps: Vec<Step> = vec![];
    let mut all = loop {
        if Arc::ptr_eq(old, new) {
            break None;
        }
        let has = |shape: &Shape, step: &Shape| shape.holds & mark(&step.by) == mark(&step.by);
        let (now, before) = (joined(new), joined(old));
        if let (Some(now), Some(before)) = (&now, &before)
            && new.by == old.by
            && now.how == before.how
        {
            let mut apart = None;
            for i in 0..now.b.len().max(before.b.len()) {
                let one = match (before.b.get(i), now.b.get(i)) {
                    (Some(a), Some(b)) => changed(a, b),
                    (Some(one), None) | (None, Some(one)) => Some(one.hold()),
                    (None, None) => None,
                };
                apart = [apart, one].into_iter().flatten().reduce(round);
            }
            // what is left over where all else is cut away can be anywhere
            if now.how == Operation::Intersect && now.b.len() != before.b.len() {
                break Some(round(old.hold(), new.hold()));
            }
            let reach = now.reach().max(before.reach());
            let solids = now.b.iter().chain(before.b).map(|b| b.hold()).reduce(round);
            if now.seam != before.seam {
                apart = solids;
            }
            steps.push((apart.map(|b| wider(b, reach)), solids.map(|b| (wider(b, reach), reach))));
            (old, new) = (before.a, now.a);
            continue;
        }
        // a step that only one of them has
        let (step, is_new) = match (now, before) {
            (Some(now), _) if !has(old, new) => (now, true),
            (_, Some(before)) if !has(new, old) => (before, false),
            _ => break Some(round(old.hold(), new.hold())),
        };
        if step.how == Operation::Intersect {
            break Some(round(old.hold(), new.hold()));
        }
        let (solids, reach) = (step.b.iter().map(|b| b.hold()).reduce(round), step.reach());
        steps.push((solids.map(|b| wider(b, reach)), None));
        *if is_new { &mut new } else { &mut old } = step.a;
    };
    for (apart, seam) in steps.into_iter().rev() {
        let carried = all.zip(seam).and_then(|(all, (b, reach))| inside(wider(all, reach), b));
        all = [all, apart, carried].into_iter().flatten().reduce(round);
    }
    all
}

/// The same steps on another shape: `of` stands on `old`, and then on `new`. None when it isn't made of `old` step by step.
pub fn moved_onto(of: &Arc<Shape>, old: &Arc<Shape>, new: &Arc<Shape>) -> Option<Arc<Shape>> {
    let (mut of, mut steps) = (of, vec![]);
    while !Arc::ptr_eq(of, old) {
        steps.push(of);
        of = match &of.kind {
            _ if of.partly => return None,
            ShapeKind::Joined { a, .. } => a,
            ShapeKind::Changed { of, .. } => of,
            _ => return None,
        };
    }
    Some(steps.into_iter().rev().fold(new.clone(), |on, step| {
        let kind = match &step.kind {
            ShapeKind::Joined { b, how, seam, .. } => ShapeKind::Joined {
                a: on,
                b: b.clone(),
                how: *how,
                seam: *seam,
            },
            ShapeKind::Changed { change, .. } => ShapeKind::Changed {
                of: on,
                change: change.clone(),
            },
            _ => unreachable!("only these two were gone through"),
        };
        Shape::new(kind, &step.by)
    }))
}

struct Joined<'a> {
    a: &'a Arc<Shape>,
    b: &'a [Arc<Shape>],
    how: Operation,
    seam: crate::shape::Seam,
}

impl Joined<'_> {
    /// How far from where two surfaces meet the seam changes them.
    fn reach(&self) -> f64 {
        2.0 * self.seam.size
    }
}

fn joined(shape: &Shape) -> Option<Joined<'_>> {
    match &shape.kind {
        ShapeKind::Joined { a, b, how, seam } => Some(Joined {
            a,
            b,
            how: *how,
            seam: *seam,
        }),
        _ => None,
    }
}
