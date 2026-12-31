// SPDX-License-Identifier: GPL-3.0-or-later
//! The tightest shape without dents round points. Which side of a plane a point lies on is worked out exactly, so points that lie
//! on one plane or line, as those of a box do, can't break it.

use std::collections::HashMap;

use orrastra_field::{cross, sub};
use orrastra_geometry::vector::{dot, long, times, unit};
use robust::{Coord, Coord3D, orient2d, orient3d};

type P3 = [f64; 3];

/// Its faces, each as the numbers of points in turn. One closed line round points that lie flat, and one with two ends for points on
/// a line.
pub(super) fn hull(place: &[P3]) -> Vec<Vec<usize>> {
    let far = |from: &dyn Fn(P3) -> f64| (0..place.len()).max_by(|a, b| from(place[*a]).total_cmp(&from(place[*b])));
    let Some(a) = far(&|p| -p[0]) else { return vec![] };
    let b = far(&|p| long(sub(p, place[a]))).expect("there are points");
    let along = sub(place[b], place[a]);
    let c = far(&|p| long(cross(along, sub(p, place[a])))).expect("there are points");
    let size = long(along).max(1e-30);
    if long(cross(along, sub(place[c], place[a]))) <= size * size * 1e-7 {
        return vec![vec![a, b]];
    }
    let up = unit(cross(along, sub(place[c], place[a])), [0.0, 0.0, 1.0]);
    let d = far(&|p| dot(up, sub(p, place[a])).abs()).expect("there are points");
    if dot(up, sub(place[d], place[a])).abs() <= size * 1e-7 {
        return vec![round(place, times(along, 1.0 / size), up)];
    }
    solid(place, [a, b, c, d])
}

/// The hull of points on a plane, its corners against the clock seen from `up`.
fn round(place: &[P3], x: P3, up: P3) -> Vec<usize> {
    let y = cross(up, x);
    let flat: Vec<Coord<f64>> = place
        .iter()
        .map(|p| Coord {
            x: dot(*p, x),
            y: dot(*p, y),
        })
        .collect();
    let mut order: Vec<usize> = (0..place.len()).collect();
    order.sort_by(|a, b| {
        let (a, b) = (flat[*a], flat[*b]);
        a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y))
    });
    let mut all: Vec<usize> = vec![];
    for _ in 0..2 {
        let from = all.len();
        for i in &order {
            while all.len() >= from + 2 && orient2d(flat[all[all.len() - 2]], flat[all[all.len() - 1]], flat[*i]) <= 0.0
            {
                all.pop();
            }
            all.push(*i);
        }
        all.pop();
        order.reverse();
    }
    all
}

struct Side {
    of: [usize; 3],
    /// The side beyond the edge from each corner to the next.
    beside: [usize; 3],
    /// The points that lie outside it and are not looked at yet.
    outside: Vec<usize>,
    gone: bool,
}

fn solid(place: &[P3], [a, b, c, d]: [usize; 4]) -> Vec<Vec<usize>> {
    let coord = |i: usize| {
        let [x, y, z] = place[i];
        Coord3D { x, y, z }
    };
    // above 0 for a point outside
    let above = |[a, b, c]: [usize; 3], p: usize| -orient3d(coord(a), coord(b), coord(c), coord(p));
    let (b, c) = if above([a, b, c], d) > 0.0 { (c, b) } else { (b, c) };
    let new = |of, beside| Side {
        of,
        beside,
        outside: vec![],
        gone: false,
    };
    let mut sides = vec![
        new([a, b, c], [1, 2, 3]),
        new([b, a, d], [0, 3, 2]),
        new([c, b, d], [0, 1, 3]),
        new([a, c, d], [0, 2, 1]),
    ];
    // a point is kept by one side that sees it: the one it is highest over
    let height = |of: [usize; 3], p: usize| {
        let [a, b, c] = of.map(|i| place[i]);
        dot(unit(cross(sub(b, a), sub(c, a)), [0.0; 3]), sub(place[p], a))
    };
    let share = |sides: &mut [Side], among: &[usize], points: Vec<usize>| {
        for p in points {
            let seen = among.iter().filter(|side| above(sides[**side].of, p) > 0.0);
            let best = seen.max_by(|x, y| height(sides[**x].of, p).total_cmp(&height(sides[**y].of, p)));
            if let Some(best) = best {
                sides[*best].outside.push(p);
            }
        }
    };
    share(&mut sides, &[0, 1, 2, 3], (0..place.len()).collect());
    let mut todo = vec![0, 1, 2, 3];
    while let Some(at) = todo.pop() {
        if sides[at].gone || sides[at].outside.is_empty() {
            continue;
        }
        let of = sides[at].of;
        let far = |p: &usize| height(of, *p);
        let next = sides[at]
            .outside
            .iter()
            .copied()
            .max_by(|p, q| far(p).total_cmp(&far(q)));
        let next = next.expect("not empty");
        // every side that sees it goes, and the edge round them is joined to it
        let (mut seen, mut rim, mut loose) = (vec![at], vec![], vec![]);
        sides[at].gone = true;
        while let Some(side) = seen.pop() {
            loose.append(&mut sides[side].outside);
            for k in 0..3 {
                let (other, edge) = (sides[side].beside[k], [sides[side].of[k], sides[side].of[(k + 1) % 3]]);
                if sides[other].gone {
                    continue;
                }
                if above(sides[other].of, next) > 0.0 {
                    sides[other].gone = true;
                    seen.push(other);
                } else {
                    rim.push((edge, other));
                }
            }
        }
        let first = sides.len();
        // a side that went after it was found beside the rim is no rim
        rim.retain(|(_, other)| !sides[*other].gone);
        let starts: HashMap<usize, usize> = rim
            .iter()
            .enumerate()
            .map(|(i, (edge, _))| (edge[0], first + i))
            .collect();
        let ends: HashMap<usize, usize> = rim
            .iter()
            .enumerate()
            .map(|(i, (edge, _))| (edge[1], first + i))
            .collect();
        for ([from, to], other) in &rim {
            let i = sides.len();
            let k = sides[*other]
                .of
                .iter()
                .position(|p| p == to)
                .expect("they share an edge");
            sides[*other].beside[k] = i;
            sides.push(new([*from, *to, next], [*other, starts[to], ends[from]]));
        }
        loose.retain(|p| *p != next);
        let made: Vec<usize> = (first..sides.len()).collect();
        share(&mut sides, &made, loose);
        todo.extend(made);
    }
    let left = sides.iter().filter(|side| !side.gone);
    left.map(|side| side.of.to_vec()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nothing sticks out, and it is closed: each edge is there once each way.
    #[test]
    fn a_hull_holds_all_points() {
        let mut random = 1u64;
        let mut next = |many: u64| {
            random = random
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (random >> 33) % many
        };
        // steps of a coarse grid put many points on one plane or line
        for steps in [2, 5, 1_000_000] {
            for _ in 0..40 {
                let place: Vec<P3> = (0..60).map(|_| [0; 3].map(|_| next(steps) as f64 * 0.1)).collect();
                let sides = hull(&place);
                let mut edges = HashMap::new();
                for side in &sides {
                    let [a, b, c] = [side[0], side[1], side[2]];
                    for edge in [[a, b], [b, c], [c, a]] {
                        *edges.entry(edge).or_insert(0) += 1;
                    }
                    let out = unit(cross(sub(place[b], place[a]), sub(place[c], place[a])), [0.0; 3]);
                    for p in &place {
                        assert!(dot(out, sub(*p, place[a])) < 1e-9 * steps as f64, "{p:?} is outside");
                    }
                }
                assert!(
                    edges
                        .iter()
                        .all(|([a, b], many)| *many == 1 && edges.contains_key(&[*b, *a]))
                );
                assert_eq!(edges.len(), 3 * sides.len());
            }
        }
        let corners = [
            [0.0, 0.0, 1.0],
            [2.0, 0.0, 1.0],
            [1.0, 0.5, 1.0],
            [2.0, 2.0, 1.0],
            [1.0, 0.0, 1.0],
        ];
        assert_eq!(hull(&corners)[0].len(), 3, "flat points give one face");
    }
}
