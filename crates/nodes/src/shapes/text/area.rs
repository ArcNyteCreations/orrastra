// SPDX-License-Identifier: GPL-3.0-or-later
//! Flat areas with holes, as outlines without crossings: cleaned, grown, taken from each other, filled with triangles. Worked out in
//! whole numbers, so nothing falls apart where lines nearly touch.

use std::collections::HashMap;
use std::f64::consts::TAU;

use i_triangle::advanced::delaunay::IntDelaunay;
use i_triangle::i_overlay::core::fill_rule::FillRule;
use i_triangle::i_overlay::core::overlay::{IntOverlayOptions, Overlay};
use i_triangle::i_overlay::core::overlay_rule::OverlayRule;
use i_triangle::i_overlay::core::solver::Solver;
use i_triangle::i_overlay::i_float::int::point::IntPoint;
use i_triangle::int::unchecked::IntUncheckedTriangulatable;

type P2 = [f64; 2];
type Point = IntPoint<i64>;

/// Steps in 1 m. A line of letters is 1 m high here, whatever its size is in the scene.
const FINE: f64 = (1u64 << 32) as f64;

/// Each part as its outline, against the clock, and its holes, with it.
#[derive(Clone)]
pub(crate) struct Area(Vec<Vec<Vec<Point>>>);

/// The points of an area and what is between them.
pub(crate) struct Filled {
    pub place: Vec<P2>,
    pub triangles: Vec<[usize; 3]>,
}

/// Also the points on a straight line stay.
fn every_point() -> IntOverlayOptions<u128> {
    IntOverlayOptions {
        preserve_input_collinear: true,
        preserve_output_collinear: true,
        ..Default::default()
    }
}

fn whole(p: P2) -> Point {
    let [x, y] = p.map(|x| (x * FINE).round() as i64);
    IntPoint { x, y }
}

fn real(p: Point) -> P2 {
    [p.x, p.y].map(|x| x as f64 / FINE)
}

impl Area {
    /// From closed lines that may cross. What they go round against the clock more often than with it is inside.
    pub fn new(lines: &[Vec<P2>]) -> Area {
        let twice = |line: &Vec<P2>| -> f64 {
            let next = line.iter().cycle().skip(1);
            line.iter().zip(next).map(|(a, b)| a[0] * b[1] - a[1] * b[0]).sum()
        };
        let biggest = lines.iter().map(twice).max_by(|a, b| a.abs().total_cmp(&b.abs()));
        let mut lines: Vec<Vec<Point>> = lines
            .iter()
            .map(|line| line.iter().map(|p| whole(*p)).collect())
            .collect();
        if biggest.is_some_and(|size| size < 0.0) {
            lines.iter_mut().for_each(|line| line.reverse()); // some fonts go round the other way
        }
        Area::clean(&lines)
    }

    fn clean(lines: &[Vec<Point>]) -> Area {
        Area(
            Overlay::from_subj_custom(lines, every_point(), Solver::default())
                .overlay(OverlayRule::Subject, FillRule::Positive),
        )
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn lines(&self) -> impl Iterator<Item = &Vec<Point>> {
        self.0.iter().flatten()
    }

    /// Its outlines and holes.
    pub fn outlines(&self) -> Vec<Vec<P2>> {
        self.lines()
            .map(|line| line.iter().map(|p| real(*p)).collect())
            .collect()
    }

    /// Leaning to the right, `by` for each meter up.
    pub fn slanted(&self, by: f64) -> Area {
        let lean = |p: &Point| IntPoint {
            x: p.x + (p.y as f64 * by).round() as i64,
            y: p.y,
        };
        let part = |part: &Vec<Vec<Point>>| part.iter().map(|line| line.iter().map(lean).collect()).collect();
        Area(self.0.iter().map(part).collect())
    }

    /// With each of its points somewhere else: moved, turned, mirrored or another size.
    pub fn put(&self, to: impl Fn(P2) -> P2) -> Area {
        let line = |line: Vec<P2>| line.into_iter().map(&to).collect();
        Area::new(&self.outlines().into_iter().map(line).collect::<Vec<_>>())
    }

    /// Bigger on all sides by a distance, or smaller when that is below 0, with round corners of `steps` on a full circle.
    pub fn grown(&self, by: f64, steps: usize) -> Area {
        let far = by * FINE;
        let moved = |p: Point, way: P2| IntPoint {
            x: p.x + (way[0] * far).round() as i64,
            y: p.y + (way[1] * far).round() as i64,
        };
        let mut lines = vec![];
        for line in self.lines() {
            let many = line.len();
            let out: Vec<P2> = (0..many)
                .map(|i| {
                    let (a, b) = (line[i], line[(i + 1) % many]);
                    let [x, y] = [(b.x - a.x) as f64, (b.y - a.y) as f64];
                    let long = libm::hypot(x, y).max(1.0);
                    [y / long, -x / long]
                })
                .collect();
            let mut new = vec![];
            for (i, p) in line.iter().enumerate() {
                let (before, after) = (out[(i + many - 1) % many], out[i]);
                let turn = before[0] * after[1] - before[1] * after[0];
                let along = before[0] * after[0] + before[1] * after[1];
                new.push(moved(*p, before));
                if turn * by < 0.0 && along > -0.999 {
                    // a corner that closes: through the point itself, which leaves a loop that goes round the wrong way
                    if along < 0.99 {
                        new.push(*p);
                    }
                } else {
                    let angle = libm::atan2(turn, along);
                    let many = (steps as f64 * angle.abs() / TAU - 1e-9).ceil() as usize;
                    for k in 1..many {
                        let (sin, cos) = libm::sincos(k as f64 / many as f64 * angle);
                        new.push(moved(
                            *p,
                            [before[0] * cos - before[1] * sin, before[0] * sin + before[1] * cos],
                        ));
                    }
                }
                new.push(moved(*p, after));
            }
            lines.push(new);
        }
        Area::clean(&lines)
    }

    fn with(&self, how: OverlayRule, other: &Area) -> Area {
        let mut of = Overlay::from_subj_and_clip_custom(&self.0[..], &other.0[..], every_point(), Solver::default());
        Area(of.overlay(how, FillRule::NonZero))
    }

    /// What is left of it when another is taken away.
    pub fn without(&self, other: &Area) -> Area {
        self.with(OverlayRule::Difference, other)
    }

    /// Only what lies in another too.
    pub fn within(&self, other: &Area) -> Area {
        self.with(OverlayRule::Intersect, other)
    }

    /// Both as one.
    pub fn and(&self, other: &Area) -> Area {
        self.with(OverlayRule::Union, other)
    }

    /// Filled with triangles, against the clock. Its outlines come first, one after the other, as [`Area::outlines`] has them.
    pub fn filled(&self) -> Filled {
        let made: IntDelaunay<i64> = self.0.uncheck_triangulate().into_delaunay();
        let place: Vec<Point> = self.lines().flatten().copied().collect();
        // where outlines touch, each of them has the point
        let mut at: HashMap<[i64; 2], usize> = HashMap::new();
        for (i, p) in place.iter().enumerate() {
            at.entry([p.x, p.y]).or_insert(i);
        }
        let points: Vec<usize> = made.points().iter().map(|p| at[&[p.x, p.y]]).collect();
        let of: Vec<u32> = made.triangle_indices();
        let triangles = of.as_chunks::<3>().0.iter().map(|t| t.map(|i| points[i as usize]));
        Filled {
            triangles: triangles.collect(),
            place: place.into_iter().map(real).collect(),
        }
    }
}
