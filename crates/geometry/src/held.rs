// SPDX-License-Identifier: GPL-3.0-or-later
use std::ops::Range;

use anyhow::Result;

use crate::vector::{Vector, cross, dot, less, plus};
use crate::{Bench, Geometry};

/// The places of a geometry and how its faces and curves are built, all in memory at once, for what has to look at any part of
/// it at any time.
pub struct Held {
    pub place: Vec<[f64; 3]>,
    /// The point of each corner.
    pub point: Vec<usize>,
    /// The first corner of each face or curve, and behind the last one the number of corners.
    pub start: Vec<usize>,
    pub closed: Vec<bool>,
}

/// Each side of faces and curves once, however many of them share it.
pub struct Edges {
    /// The two points of each, the lower number first, in the order of these numbers.
    pub ends: Vec<[usize; 2]>,
    /// For each side of a face or curve, in their order: its edge, and which face or curve it is of.
    pub sides: Vec<[usize; 2]>,
}

impl Geometry {
    /// The bytes that [`Geometry::held`] and columns of so many numbers for each point, corner and face take.
    pub fn held_needs(&self, numbers: u64) -> u64 {
        let rows = self.points.many() + self.corners.many() + self.faces.many();
        24 * self.points.many() + 8 * (self.corners.many() + self.faces.many()) + 8 * numbers * rows
    }

    pub fn held(&self, bench: &Bench) -> Result<Held> {
        bench.needs(self.held_needs(0))?;
        self.held_now()
    }

    /// The same for whoever has no budget to ask. Look at how big it is first.
    pub fn held_now(&self) -> Result<Held> {
        let place = self.points.get("P").expect("points have a place").all::<f32>()?;
        let (point, closed) = (self.build.point.all::<i64>()?, self.build.closed.all::<u8>()?);
        Ok(Held {
            place: place.as_chunks::<3>().0.iter().map(|p| p.map(f64::from)).collect(),
            point: point.into_iter().map(|p| p as usize).collect(),
            start: self.starts()?.into_iter().map(|s| s as usize).collect(),
            closed: closed.into_iter().map(|c| c != 0).collect(),
        })
    }
}

impl Held {
    pub fn faces(&self) -> usize {
        self.closed.len()
    }

    /// The corners of a face.
    pub fn face(&self, i: usize) -> Range<usize> {
        self.start[i]..self.start[i + 1]
    }

    /// The points of a face, corner by corner.
    pub fn points(&self, i: usize) -> &[usize] {
        &self.point[self.face(i)]
    }

    /// Which face or curve each corner is of.
    pub fn owners(&self) -> Vec<usize> {
        (0..self.faces()).flat_map(|i| self.face(i).map(move |_| i)).collect()
    }

    /// Whether a curve ends on the point it starts from, though it is not marked as closed.
    pub fn meets(&self, i: usize) -> bool {
        let points = self.points(i);
        !self.closed[i] && points.len() > 2 && points.first() == points.last()
    }

    /// Which way a face looks, as long as twice its area. Nothing for a curve.
    pub fn normal(&self, i: usize) -> Vector {
        let points = self.points(i);
        let mut sum = [0.0; 3];
        if self.closed[i] && !points.is_empty() {
            let first = self.place[points[0]]; // near the origin numbers are finer
            for (k, p) in points.iter().enumerate() {
                let next = points[(k + 1) % points.len()];
                let more = cross(less(self.place[*p], first), less(self.place[next], first));
                sum = plus(sum, more, 1.0);
            }
        }
        sum
    }

    /// The average of its corners.
    pub fn middle(&self, i: usize) -> Vector {
        let points = self.points(i);
        let sum = points.iter().fold([0.0; 3], |s, p| plus(s, self.place[*p], 1.0));
        sum.map(|x| x / points.len().max(1) as f64)
    }

    /// The two points of each side of a face or curve.
    pub fn sides(&self, i: usize) -> impl Iterator<Item = [usize; 2]> + '_ {
        let points = self.points(i);
        let many = if self.closed[i] {
            points.len()
        } else {
            points.len().max(1) - 1
        };
        (0..many).map(|k| [points[k], points[(k + 1) % points.len()]])
    }

    pub fn edges(&self) -> Edges {
        let mut all: Vec<([usize; 2], usize)> = vec![];
        let mut sides = vec![];
        for i in 0..self.faces() {
            for [a, b] in self.sides(i) {
                all.push(([a.min(b), a.max(b)], sides.len()));
                sides.push([0, i]);
            }
        }
        all.sort_unstable();
        let mut ends = vec![];
        for (edge, side) in all {
            if ends.last() != Some(&edge) {
                ends.push(edge);
            }
            sides[side][0] = ends.len() - 1;
        }
        Edges { ends, sides }
    }

    /// The triangles of a face as corners, also of one with dents. Nothing for a curve.
    pub fn triangles(&self, i: usize, with: &mut impl FnMut([usize; 3])) {
        let corners = self.face(i);
        if !self.closed[i] || corners.len() < 3 {
            return;
        }
        let from = corners.start;
        let place = |c: usize| self.place[self.point[from + c]];
        let normal = self.normal(i);
        let turns =
            |a: usize, b: usize, c: usize| dot(cross(less(place(b), place(a)), less(place(c), place(a))), normal);
        let many = corners.len();
        let dented = many > 3 && (0..many).any(|k| turns(k, (k + 1) % many, (k + 2) % many) < 0.0);
        if !dented {
            (1..many - 1).for_each(|k| with([from, from + k, from + k + 1]));
            return;
        }
        // cut off one ear after the other: a corner that turns the right way and has no other corner in its triangle
        let mut left: Vec<usize> = (0..many).collect();
        let mut at = 0;
        let mut tried = 0;
        while left.len() > 3 {
            let many = left.len();
            let [a, b, c] = [0, 1, 2].map(|k| left[(at + k) % many]);
            let inside = |p: usize| turns(a, b, p) >= 0.0 && turns(b, c, p) >= 0.0 && turns(c, a, p) >= 0.0;
            let free = turns(a, b, c) > 0.0
                && !left
                    .iter()
                    .any(|p| ![a, b, c].contains(p) && ![a, b, c].iter().any(|q| place(*q) == place(*p)) && inside(*p));
            if free || tried >= many {
                with([from + a, from + b, from + c]); // a face that crosses itself has no ears at some point
                left.remove((at + 1) % many);
                tried = 0;
                at %= left.len();
            } else {
                at = (at + 1) % many;
                tried += 1;
            }
        }
        with([from + left[0], from + left[1], from + left[2]]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vector::{long, unit};

    /// Triangles of a face with dents cover it and nothing else.
    #[test]
    fn a_dented_face_is_covered_once() {
        for turn in [false, true] {
            let mut place: Vec<Vector> = [[0, 0], [4, 0], [4, 4], [3, 1], [1, 1], [1, 4], [0, 4]]
                .map(|[x, y]| [f64::from(x), f64::from(y), 1.0])
                .to_vec();
            if turn {
                place.reverse();
            }
            let face = Held {
                point: (0..place.len()).collect(),
                start: vec![0, place.len()],
                closed: vec![true],
                place,
            };
            let (mut area, mut many) = (0.0, 0);
            let normal = unit(face.normal(0), [0.0; 3]);
            face.triangles(0, &mut |[a, b, c]| {
                let part = cross(less(face.place[b], face.place[a]), less(face.place[c], face.place[a]));
                assert!(dot(part, normal) > 0.0, "turned over");
                area += dot(part, normal) / 2.0;
                many += 1;
            });
            assert_eq!((many, area), (5, long(face.normal(0)) / 2.0));
        }
    }
}
