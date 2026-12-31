// SPDX-License-Identifier: GPL-3.0-or-later
//! What a ruler needs to know of a handle: whether it is flat or straight, exactly which way it goes, and where the middle of
//! something round is.

use super::{HandleKind, P3, Reached, Side, Twin, add, dot, long, scale, sub, unit};

/// What a handle is when it is taken as if it had no end. All ways have length 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bearing {
    /// A point, or something that is neither flat, straight nor round.
    Place,
    /// Along it.
    Line(P3),
    /// Out of it.
    Plane(P3),
    /// A place in the middle of a round wall, straight across from the one on it, along that middle, and the place on the wall a
    /// quarter of a turn on. Sized unevenly it is an oval, and only in the world maybe round again.
    Round(P3, P3, P3),
}

impl Twin {
    /// Straight through the material from a place on a face: where that ends, and on which face. The way there needs no length.
    pub fn through(&self, from: P3, way: P3) -> Option<Reached> {
        let (long, way) = (self.real.long(), unit(way));
        let mut probe = self.real.probe();
        let at = |far: f64| add(from, scale(way, far));
        let mut far = 1e-6 * long;
        for _ in 0..400 {
            let v = probe.value(at(far));
            if v >= -1e-9 * long {
                break;
            }
            far += 0.9 * v.abs();
            if far > 2.0 * long {
                return None;
            }
        }
        // it came to the middle of a thin wall, or never began in any material
        let ends = probe.value(at(far)).abs() <= 1e-6 * long && far > 2e-6 * long;
        let mut end = self.face(&mut probe, at(far), 1e-6 * long).filter(|_| ends)?;
        // the face was found square to it, and the way leans
        let lean = dot(way, end.out[0]);
        if lean > 1e-3 {
            let off = dot(sub(end.at, from), end.out[0]) / lean;
            end = self.face(&mut probe, at(off), 1e-6 * long)?;
        }
        Some(end)
    }

    /// For what [`Twin::stands`] or [`Twin::under`] gave.
    pub fn bearing(&self, of: &Reached) -> Bearing {
        let find = self.finder(1e-6 * self.real.long());
        // the value of a flat side grows evenly, so a wide look says exactly which way
        let wide = 0.25 * find.of.long();
        let flat = |s: &Side, out: P3| {
            let leaf = find.of.leaf(&s.route);
            let is_flat = leaf.is_flat(s.side) && find.of.is_straight(&s.route);
            is_flat.then(|| {
                let slope = std::array::from_fn(|k| {
                    let (mut a, mut b) = (of.at, of.at);
                    (a[k], b[k]) = (of.at[k] - wide, of.at[k] + wide);
                    find.value(s, b) - find.value(s, a)
                });
                let n = unit(slope);
                scale(n, dot(n, out).signum())
            })
        };
        match (of.handle.kind, &of.sides[..]) {
            (HandleKind::Face, [side]) => {
                if let Some(out) = flat(side, of.out[0]) {
                    return Bearing::Plane(out);
                }
                // the solid of a round wall has its middle along its own Z
                let middle = |z: f64| find.forth(&side.route, [0.0, 0.0, z]);
                let is_round = of.radius.is_some() && find.of.is_straight(&side.route);
                let (at, on) = (middle(of.rest[2]), middle(of.rest[2] + wide));
                let [x, y, z] = of.rest;
                let quarter = find.forth(&side.route, [-y, x, z]);
                match (at, on, quarter) {
                    (Some(at), Some(on), Some(quarter)) if is_round => Bearing::Round(at, unit(sub(on, at)), quarter),
                    _ => Bearing::Place,
                }
            }
            (HandleKind::Edge, [a, b]) => {
                if let Some((n, m)) = flat(a, of.out[0]).zip(flat(b, of.out[1])) {
                    return Bearing::Line(unit(super::cross(n, m)));
                }
                let course = self.course(of);
                match course.ends.filter(|_| course.is_straight()) {
                    Some([a, b]) if long(sub(b, a)) > 0.0 => Bearing::Line(unit(sub(b, a))),
                    _ => Bearing::Place,
                }
            }
            _ => Bearing::Place,
        }
    }
}
