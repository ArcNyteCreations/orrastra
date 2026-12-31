// SPDX-License-Identifier: GPL-3.0-or-later
//! What is nearest: points among points, and the place on faces and edges. And what a ray hits.

use std::collections::HashMap;

use anyhow::Result;
use orrastra_field::{Tree, V3};

use crate::Held;
use crate::vector::{Vector, cross, dot, less, plus, unit};

/// Points, ready to be asked which are near a place.
pub struct Points {
    place: Vec<Vector>,
    tree: Tree,
}

fn small(p: Vector) -> V3 {
    p.map(|x| x as f32)
}

/// How far a box is from a place, squared.
fn to_box(p: Vector) -> impl Fn(V3, V3) -> f64 {
    move |low, high| {
        let far = |k: usize| (f64::from(low[k]) - p[k]).max(p[k] - f64::from(high[k])).max(0.0);
        (0..3).map(|k| far(k) * far(k)).sum()
    }
}

impl Points {
    /// The places are numbers of 32 bits, as columns hold them. `stop` is asked now and then, here and below.
    pub fn new(place: Vec<Vector>, stop: &dyn Fn() -> Result<()>) -> Result<Points> {
        let around = |p: &Vector| [small(*p).map(f32::next_down), small(*p).map(f32::next_up)];
        let boxes: Vec<[V3; 2]> = place.iter().map(around).collect();
        Ok(Points {
            tree: Tree::new(&boxes, stop)?,
            place,
        })
    }

    /// The `many` nearest, the nearest first, each with how far it is, squared. Of two as far, the lower number.
    pub fn nearest(&self, p: Vector, many: usize) -> Vec<(f64, usize)> {
        let mut found: Vec<(f64, usize)> = Vec::with_capacity(many + 1);
        if many == 0 {
            return found;
        }
        self.tree.search(f64::INFINITY, to_box(p), |i, _| {
            let way = less(self.place[i as usize], p);
            let new = (dot(way, way), i as usize);
            let at = found.partition_point(|old| *old < new);
            found.insert(at, new);
            found.truncate(many);
            match found.get(many - 1) {
                Some((far, _)) => far.next_up(), // as far, but with a lower number, still counts
                None => f64::INFINITY,
            }
        });
        found
    }

    pub fn place(&self, i: usize) -> Vector {
        self.place[i]
    }

    /// All that are no farther than `reach`, in no order, until `with` says no.
    pub fn within(&self, p: Vector, reach: f64, mut with: impl FnMut(usize) -> bool) {
        let most = reach * reach;
        self.tree.search(most.next_up(), to_box(p), |i, limit| {
            let way = less(self.place[i as usize], p);
            let goes_on = limit >= 0.0 && (dot(way, way) > most || with(i as usize));
            if goes_on { limit } else { -1.0 }
        });
    }

    /// Whether one that `counts`, all of which are in a box, is no farther than `reach`.
    pub fn any_within(&self, p: Vector, reach: f64, [low, high]: [Vector; 2], counts: impl Fn(usize) -> bool) -> bool {
        let (most, far) = (reach * reach, to_box(p));
        let how_far = |a: V3, b: V3| {
            let meet = (0..3).all(|k| f64::from(a[k]) <= high[k] && low[k] <= f64::from(b[k]));
            if meet { far(a, b) } else { f64::INFINITY }
        };
        let mut found = false;
        self.tree.search(most.next_up(), how_far, |i, limit| {
            let way = less(self.place[i as usize], p);
            found |= dot(way, way) <= most && counts(i as usize);
            if found { -1.0 } else { limit }
        });
        found
    }
}

/// How far along a ray a box begins, infinite when it misses.
fn to_ray_box(from: Vector, way: Vector) -> impl Fn(V3, V3) -> f64 {
    move |low, high| {
        let (mut near, mut far) = (0.0, f64::INFINITY);
        for k in 0..3 {
            let (low, high) = (f64::from(low[k]) - from[k], f64::from(high[k]) - from[k]);
            if way[k] != 0.0 {
                let (a, b) = (low / way[k], high / way[k]);
                (near, far) = (a.min(b).max(near), a.max(b).min(far));
            } else if low > 0.0 || high < 0.0 {
                return f64::INFINITY;
            }
        }
        // a little wider, so that no ray slips through between two boxes
        let near = near - SEAM * (1.0 + near);
        if near <= far { near } else { f64::INFINITY }
    }
}

/// So much farther than it is counts a triangle, as a share of its sides: a ray to where two meet hits one of them.
const SEAM: f64 = 1e-9;

/// The edges of a geometry, or some lines between its points, ready to be asked which place on them is nearest.
pub struct EdgeLines {
    /// The two points of each.
    pub ends: Vec<[usize; 2]>,
    place: Vec<[Vector; 2]>,
    tree: Tree,
}

/// A place on an edge.
#[derive(Clone, Copy, Debug)]
pub struct OnEdge {
    pub edge: usize,
    /// How far from its first end to the other.
    pub share: f64,
    pub place: Vector,
    /// How far it is, squared.
    pub far: f64,
}

impl EdgeLines {
    pub fn new(held: &Held, ends: Vec<[usize; 2]>, stop: &dyn Fn() -> Result<()>) -> Result<EdgeLines> {
        let place: Vec<[Vector; 2]> = ends.iter().map(|e| e.map(|p| held.place[p])).collect();
        let around = |[a, b]: &[Vector; 2]| -> [V3; 2] {
            let (a, b) = (small(*a), small(*b));
            [
                std::array::from_fn(|k| a[k].min(b[k])),
                std::array::from_fn(|k| a[k].max(b[k])),
            ]
        };
        let tree = Tree::new(&place.iter().map(around).collect::<Vec<_>>(), stop)?;
        Ok(EdgeLines { ends, place, tree })
    }

    /// None when there are none.
    pub fn nearest(&self, p: Vector) -> Option<OnEdge> {
        let mut best: Option<OnEdge> = None;
        self.tree.search(f64::INFINITY, to_box(p), |i, _| {
            let [a, b] = self.place[i as usize];
            let along = less(b, a);
            let share = (dot(less(p, a), along) / dot(along, along).max(1e-300)).clamp(0.0, 1.0);
            let place = plus(a, along, share);
            let way = less(p, place);
            let (edge, far) = (i as usize, dot(way, way));
            if best.is_none_or(|old| (far, edge) < (old.far, old.edge)) {
                best = Some(OnEdge {
                    edge,
                    share,
                    place,
                    far,
                });
            }
            best.map_or(f64::INFINITY, |best| best.far.next_up())
        });
        best
    }
}

/// The faces of a geometry as triangles, ready to be asked which place on them is nearest.
pub struct Triangles {
    /// The three corners of each, as corners of the geometry.
    pub corners: Vec<[usize; 3]>,
    place: Vec<[Vector; 3]>,
    pub(crate) tree: Tree,
}

/// A place on a triangle.
#[derive(Clone, Copy, Debug)]
pub struct OnFace {
    pub triangle: usize,
    /// How much each corner counts. The place is the corners, mixed so.
    pub weights: [f64; 3],
    pub place: Vector,
    /// How far it is, squared.
    pub far: f64,
}

impl Triangles {
    /// Faces as fans round their first corner, as the old app did it.
    pub fn new(held: &Held, stop: &dyn Fn() -> Result<()>) -> Result<Triangles> {
        Triangles::of(held, 0..held.faces(), stop)
    }

    /// Of these faces only. Curves are left out.
    pub fn of(held: &Held, faces: impl IntoIterator<Item = usize>, stop: &dyn Fn() -> Result<()>) -> Result<Triangles> {
        let mut corners = vec![];
        for face in faces.into_iter().filter(|i| held.closed[*i]) {
            let all = held.face(face);
            let from = all.start;
            corners.extend((1..all.len().max(2) - 1).map(|k| [from, from + k, from + k + 1]));
        }
        let place: Vec<[Vector; 3]> = corners.iter().map(|c| c.map(|c| held.place[held.point[c]])).collect();
        let around = |t: &[Vector; 3]| -> [V3; 2] {
            let [a, b, c] = t.map(small);
            [
                std::array::from_fn(|k| a[k].min(b[k]).min(c[k])),
                std::array::from_fn(|k| a[k].max(b[k]).max(c[k])),
            ]
        };
        let tree = Tree::new(&place.iter().map(around).collect::<Vec<_>>(), stop)?;
        Ok(Triangles { corners, place, tree })
    }

    /// None when there are no faces.
    pub fn nearest(&self, p: Vector) -> Option<OnFace> {
        let mut best: Option<OnFace> = None;
        self.tree.search(f64::INFINITY, to_box(p), |i, _| {
            let new = on_triangle(p, self.place[i as usize], i as usize);
            if best.is_none_or(|old| (new.far, new.triangle) < (old.far, old.triangle)) {
                best = Some(new);
            }
            best.map_or(f64::INFINITY, |best| best.far.next_up())
        });
        best
    }

    /// What a ray hits first, from either side, no farther than `reach`. `way` is as long as 1. The place's `far` is how far along
    /// the ray it is. (Moeller and Trumbore, Fast, Minimum Storage Ray/Triangle Intersection.)
    pub fn hit(&self, from: Vector, way: Vector, reach: f64) -> Option<OnFace> {
        let mut best: Option<OnFace> = None;
        self.tree.search(reach.next_up(), to_ray_box(from, way), |i, most| {
            let [a, b, c] = self.place[i as usize];
            let (ab, ac, to) = (less(b, a), less(c, a), less(from, a));
            let (across, off) = (cross(way, ac), cross(to, ab));
            let by = dot(ab, across);
            let (u, v, far) = (dot(to, across) / by, dot(way, off) / by, dot(ac, off) / by);
            let on_it = by != 0.0 && u >= -SEAM && v >= -SEAM && u + v <= 1.0 + SEAM;
            let triangle = i as usize;
            let nearer = best.is_none_or(|old| (far, triangle) < (old.far, old.triangle));
            if on_it && (0.0..=reach).contains(&far) && nearer {
                best = Some(OnFace {
                    triangle,
                    weights: [1.0 - u - v, u, v],
                    place: plus(from, way, far),
                    far,
                });
                return far.next_up();
            }
            most
        });
        best
    }

    /// Which way a triangle looks, as long as 1. Nothing when it has no size.
    pub fn normal(&self, i: usize) -> Vector {
        let [a, b, c] = self.place[i];
        unit(cross(less(b, a), less(c, a)), [0.0; 3])
    }
}

/// Which way a surface looks at its edges and points, to tell what is behind it, which is inside when it is closed (Baerentzen
/// and Aanaes, Signed distance computation using the angle weighted pseudonormal).
pub struct Facing {
    edges: HashMap<[usize; 2], Vector>,
    points: HashMap<usize, Vector>,
}

impl Facing {
    pub fn new(held: &Held, faces: &Triangles) -> Facing {
        let (mut edges, mut points) = (HashMap::new(), HashMap::new());
        for (i, corners) in faces.corners.iter().enumerate() {
            let (normal, all) = (faces.normal(i), corners.map(|c| held.point[c]));
            for k in 0..3 {
                let [a, b, c] = [0, 1, 2].map(|j| all[(k + j) % 3]);
                let edge = edges.entry([a.min(b), a.max(b)]).or_insert([0.0; 3]);
                *edge = plus(*edge, normal, 1.0);
                let to = |p: usize| unit(less(held.place[p], held.place[a]), [0.0; 3]);
                let angle = dot(to(b), to(c)).clamp(-1.0, 1.0).acos();
                let point = points.entry(a).or_insert([0.0; 3]);
                *point = plus(*point, normal, angle);
            }
        }
        Facing { edges, points }
    }

    /// Whether `p` is behind the surface, of which `on` is the nearest place.
    pub fn behind(&self, held: &Held, faces: &Triangles, p: Vector, on: &OnFace) -> bool {
        let points = faces.corners[on.triangle].map(|c| held.point[c]);
        let there: Vec<usize> = (0..3).filter(|k| on.weights[*k] != 0.0).map(|k| points[k]).collect();
        let normal = match there[..] {
            [a] => self.points[&a],
            [a, b] => self.edges[&[a.min(b), a.max(b)]],
            _ => faces.normal(on.triangle),
        };
        dot(less(p, on.place), normal) < 0.0
    }
}

/// The nearest place on a triangle, by the part of the plane around it that a place is over (Ericson, Real-Time Collision
/// Detection, 5.1.5).
fn on_triangle(p: Vector, [a, b, c]: [Vector; 3], triangle: usize) -> OnFace {
    let (ab, ac) = (less(b, a), less(c, a));
    let sides = |from: Vector| (dot(ab, less(p, from)), dot(ac, less(p, from)));
    let ((d1, d2), (d3, d4), (d5, d6)) = (sides(a), sides(b), sides(c));
    let (va, vb, vc) = (d3 * d6 - d5 * d4, d5 * d2 - d1 * d6, d1 * d4 - d3 * d2);
    let part = |a: f64, b: f64| if b > 0.0 { a / b } else { 0.0 };
    let (weights, place) = if d1 <= 0.0 && d2 <= 0.0 {
        ([1.0, 0.0, 0.0], a)
    } else if d3 >= 0.0 && d4 <= d3 {
        ([0.0, 1.0, 0.0], b)
    } else if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = part(d1, d1 - d3);
        ([1.0 - v, v, 0.0], plus(a, ab, v))
    } else if d6 >= 0.0 && d5 <= d6 {
        ([0.0, 0.0, 1.0], c)
    } else if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = part(d2, d2 - d6);
        ([1.0 - w, 0.0, w], plus(a, ac, w))
    } else if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        let w = part(d4 - d3, d4 - d3 + (d5 - d6));
        ([0.0, 1.0 - w, w], plus(b, less(c, b), w))
    } else {
        let all = va + vb + vc;
        let (v, w) = (vb / all, vc / all);
        ([1.0 - v - w, v, w], plus(plus(a, ab, v), ac, w))
    };
    let way = less(p, place);
    OnFace {
        triangle,
        weights,
        place,
        far: dot(way, way),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::random::Random;
    use crate::vector::{long, times};

    /// The tree finds what looking at everything finds, also when many are as far.
    #[test]
    fn nearest_is_nearest_and_first_is_first() {
        let on: &dyn Fn() -> Result<()> = &|| Ok(());
        let mut random = Random::new(&[1]);
        let mut place = |round: f64| -> Vector {
            random
                .numbers()
                .map(|x: f64| f64::from(((x * 9.0 * round).floor() / round) as f32))
        };
        for round in [1.0, 1000.0] {
            let all: Vec<Vector> = (0..500).map(|_| place(round)).collect();
            let points = Points::new(all.clone(), on).unwrap();
            let held = Held {
                place: all.clone(),
                point: (0..498).collect(),
                start: (0..167).map(|i| i * 3).collect(),
                closed: vec![true; 166],
            };
            let faces = Triangles::new(&held, on).unwrap();
            for _ in 0..50 {
                let p = place(round * 2.0);
                let far = |q: Vector| dot(less(q, p), less(q, p));
                let mut want: Vec<(f64, usize)> = all.iter().enumerate().map(|(i, q)| (far(*q), i)).collect();
                want.sort_by(|a, b| a.partial_cmp(b).unwrap());
                assert_eq!(points.nearest(p, 7), want[..7]);
                let mut near = vec![];
                points.within(p, 2.0, |i| {
                    near.push(i);
                    true
                });
                near.sort_unstable();
                let mut want: Vec<usize> = want.iter().filter(|(d, _)| *d <= 4.0).map(|(_, i)| *i).collect();
                want.sort_unstable();
                assert_eq!(near, want);
                let best = faces.nearest(p).unwrap();
                let each = faces.place.iter().enumerate().map(|(i, t)| on_triangle(p, *t, i).far);
                assert_eq!(best.far, each.fold(f64::MAX, f64::min));
                let edges = EdgeLines::new(&held, held.edges().ends, on).unwrap();
                let near = edges.nearest(p).unwrap();
                let alone = |edge: &[usize; 2]| EdgeLines::new(&held, vec![*edge], on).unwrap().nearest(p).unwrap().far;
                assert_eq!(near.far, edges.ends.iter().map(alone).fold(f64::MAX, f64::min));
                // to a place on a triangle, however the ray gets there, it hits that one or one before it
                let to = faces.place[7].map(|p| times(p, 1.0 / 3.0));
                let way = less(plus(plus(to[0], to[1], 1.0), to[2], 1.0), p);
                if long(way) > 0.0 && faces.normal(7) != [0.0; 3] {
                    let hit = faces.hit(p, unit(way, [0.0; 3]), long(way) + 1e-6).unwrap();
                    let each = (0..166)
                        .filter_map(|i| Triangles::of(&held, [i], on).unwrap().hit(p, unit(way, [0.0; 3]), 99.0));
                    assert_eq!(hit.far, each.map(|hit| hit.far).fold(f64::MAX, f64::min));
                }
            }
        }
    }
}
