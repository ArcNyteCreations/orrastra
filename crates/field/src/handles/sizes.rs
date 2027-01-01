// SPDX-License-Identifier: GPL-3.0-or-later
//! What a ruler needs to know of a handle: whether it is flat or straight, exactly which way it goes, and where the middle of
//! something round is.

use crate::gauge::Probe;

use super::{HandleKind, P3, Reached, Side, Twin, add, cross, dot, long, scale, sub, unit};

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

fn apart(a: P3, b: P3) -> f64 {
    long(sub(a, b))
}

/// Two ways square to this one and to each other.
pub(super) fn across(way: P3) -> [P3; 2] {
    let one = unit(cross(
        way,
        if way[0].abs() < 0.8 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        },
    ));
    [one, cross(way, one)]
}

impl Probe<'_> {
    /// How far it is through the material from a place on the surface. Where solids of a union lie on each other the value is 0 in
    /// the middle of the material, so there it looks a little farther on. `size` is how big the shape is.
    pub fn thick(&mut self, from: P3, way: P3, size: f64) -> Option<f64> {
        let (near, far_on) = (1e-9 * size, 2e-6 * size);
        let at = |far: f64| add(from, scale(way, far));
        let mut far = 1e-6 * size;
        let (mut slow, mut even) = (0, 1e-3 * size);
        for _ in 0..4000 {
            if far > 2.0 * size {
                return None;
            }
            let v = self.value(at(far));
            if v > near {
                break;
            }
            // beside a seam that runs along the way the steps would never end
            slow = if v.abs() < 1e-4 * size { slow + 1 } else { 0 };
            if slow > 40 {
                if even < 1e-11 * size {
                    break;
                }
                if self.is_material(at(far + even), way, even.min(far_on)) {
                    far += even;
                } else {
                    even *= 0.5;
                }
                continue;
            }
            if v < -near {
                far += 0.9 * v.abs();
            } else if self.is_material(at(far + far_on), way, far_on) {
                far += far_on;
            } else {
                break;
            }
        }
        // it came to the middle of a thin wall, or never began in any material
        (self.value(at(far)).abs() <= 1e-6 * size && far > 1.5e-6 * size).then_some(far)
    }

    /// Whether there is material around a place, also where the value is 0 because two solids meet there.
    fn is_material(&mut self, p: P3, way: P3, near: f64) -> bool {
        let v = self.value(p);
        if v.abs() > 0.1 * near {
            return v < 0.0;
        }
        let [one, other] = across(way);
        let around = [one, scale(one, -1.0), other, scale(other, -1.0)].map(|w| self.value(add(p, scale(w, near))));
        around.iter().any(|v| *v < -0.1 * near) && around.iter().all(|v| *v <= 0.1 * near)
    }
}

impl Twin {
    /// Straight through the material from a place on a face: where that ends, and on which face. The way there needs no length.
    pub fn through(&self, from: P3, way: P3) -> Option<Reached> {
        let (long, way) = (self.real.long(), unit(way));
        let mut probe = self.real.probe();
        let at = |far: f64| add(from, scale(way, far));
        let far = probe.thick(from, way, long)?;
        let mut end = self.face(&mut probe, at(far), 1e-6 * long)?;
        // the face was found square to it, and the way leans or the face is bent
        for _ in 0..8 {
            let lean = dot(way, end.out[0]);
            let off = dot(sub(end.at, from), end.out[0]) / lean;
            if lean <= 1e-3 || apart(end.at, at(off)) <= 1e-12 * long {
                break;
            }
            end = self.face(&mut probe, at(off), 1e-6 * long)?;
        }
        Some(end)
    }

    /// Where a place of a face is on the shape as it is drawn, and which way that faces there, when a round or a bevel took the sharp
    /// shape away around it. None where the two are the same.
    pub fn drawn(&self, part: &Reached) -> Option<[P3; 2]> {
        let mut sharp = self.sharp.as_ref()?.probe();
        let near = 1e-6 * self.real.long();
        let mut real = self.real.probe();
        if part.handle.kind != HandleKind::Face {
            return None;
        }
        // the top of a ball is on both, and around it they part
        let [one, other] = across(part.out[0]);
        let ways =
            [[1.0, 0.0], [1.0, 1.0], [0.0, 1.0], [-1.0, 1.0]].map(|[x, y]| unit(add(scale(one, x), scale(other, y))));
        let ways = ways.into_iter().flat_map(|w| [w, scale(w, -1.0)]);
        let alike = ways.filter(|w| {
            let p = add(part.at, scale(*w, 0.01 * self.real.long()));
            (real.value(p) - sharp.value(p)).abs() <= near
        });
        if alike.count() > 2 && real.value(part.at).abs() <= near {
            return None;
        }
        let route = &part.sides.get(part.on)?.route;
        let find = self.finder(near);
        let mut p = find.forth(route, find.of.lies_at(route, part.rest), Some(part.at))?;
        for _ in 0..40 {
            let v = real.value(p);
            if v.abs() <= 1e-6 * near {
                break;
            }
            let out = real.normal(p, 0.1 * near);
            p = sub(p, scale(out, v));
        }
        let out = real.normal(p, 0.1 * near);
        (real.value(p).abs() <= near).then_some([p, out])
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
                // the solid of a round wall has its middle line along its own Z
                let [u, v] = self.real.leaf(&side.route).middle_line(side.side);
                let middle = |z: f64| find.forth(&side.route, [u, v, z], None);
                let is_round = of.radius.is_some() && find.of.is_straight(&side.route);
                // where it is on the wall now: `rest` is from before the solid got another size
                let [x, y, z] = find.of.back(&side.route, of.at).at;
                let (at, on) = (middle(z), middle(z + wide));
                let quarter = find.forth(&side.route, [u - (y - v), v + (x - u), z], None);
                match (at, on, quarter) {
                    (Some(at), Some(on), Some(quarter)) if is_round => Bearing::Round(at, unit(sub(on, at)), quarter),
                    _ => Bearing::Place,
                }
            }
            (HandleKind::Edge, [a, b]) => {
                if let Some((n, m)) = flat(a, of.out[0]).zip(flat(b, of.out[1])) {
                    return Bearing::Line(unit(cross(n, m)));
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
