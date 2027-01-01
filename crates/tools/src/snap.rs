// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a tool can land: points, edges, middles, centers and faces near the pointer. Every tool and the 3D cursor and the work
//! plane ask here, so all of them know the same places. It says where they are in the world, worked out from the shape itself.

use std::collections::HashMap;
use std::sync::Arc;

use orrastra_core::{Camera, Target, Targets, Tip, TipSpot};
use orrastra_field::{Eye, HandleKind, Kinds, Reached, Twin};
use orrastra_scene::{Matrix, Name, V3, flipped, minus, unit};

use crate::vectors::{across, along, dot, long};

/// So many edges near the pointer are followed from end to end. More are not told apart there.
const EDGES: usize = 3;
/// Two triangles make one face when they are as flat as this.
const FLAT: f64 = 1e-4;

/// A place in the world that something can land on.
#[derive(Clone, Debug, PartialEq)]
pub struct Landing {
    pub at: V3,
    pub target: Target,
    /// Out of the face there.
    pub out: Option<V3>,
    /// The way of the edge there. Of a face one that lies in it.
    pub along: Option<V3>,
    pub object: Option<Name>,
    /// How a ruler holds on to it, when it is on a shape.
    pub tip: Option<Box<Tip>>,
    /// Where the target itself is, when only its place in the work plane counts.
    pub beside: Option<V3>,
    /// What it is in words, when the target alone doesn't say it.
    pub says: Option<Arc<str>>,
}

impl Landing {
    pub fn new(target: Target, at: V3) -> Landing {
        Landing {
            at,
            target,
            out: None,
            along: None,
            object: None,
            beside: None,
            says: None,
            tip: None,
        }
    }

    /// The same where it lies in a plane, which faces `out`.
    pub fn laid(self, plane: V3, out: V3) -> Landing {
        let off = dot(minus(self.at, plane), out);
        Landing {
            at: along(self.at, out, -off),
            out: Some(out),
            beside: (off.abs() > 1e-9).then_some(self.at),
            ..self
        }
    }
}

/// A plane that edges are looked for on.
#[derive(Clone, Debug)]
pub struct Plane {
    pub at: V3,
    /// Of length 1.
    pub out: V3,
    /// What a place is called where an edge goes through it.
    pub says: Arc<str>,
}

/// From where it is looked for, and what counts.
#[derive(Clone, Copy, Debug)]
pub struct Search<'a> {
    pub camera: &'a Camera,
    /// The pointer, as [`Camera::place`] counts, and how long a point is by that measure.
    pub at: [f64; 2],
    pub point: f64,
    /// So many points around the pointer count.
    pub reach: f64,
    pub to: Targets,
    /// Where the tool began: what an edge is square to.
    pub from: Option<V3>,
    pub planes: &'a [Plane],
}

/// What was found of one shape.
#[derive(Clone, Debug, Default)]
pub struct Found {
    /// All of it that is near the pointer.
    pub near: Vec<Landing>,
    /// The middles and centers of what is near the pointer: they can be landed on from now on, though they are farther away.
    pub known: Vec<Landing>,
}

impl Search<'_> {
    /// How many points a place is from the pointer. None when it is behind the person.
    pub fn off(&self, at: V3) -> Option<f64> {
        let [x, y, far] = self.camera.place(at);
        let off = (x - self.at[0]).hypot(y - self.at[1]) / self.point;
        (self.camera.flat || far > 0.0).then_some(off)
    }

    fn is_near(&self, at: V3) -> bool {
        self.off(at).is_some_and(|off| off <= self.reach)
    }

    /// Of a shape that stands at `place`.
    pub fn of_shape(&self, twin: &Twin, place: &Matrix, object: &Name) -> Found {
        let Some(back) = place.back() else {
            return Found::default();
        };
        let eye = eye_in(self.camera, [place, &back], 2.0 / self.point);
        let has = |all: &[Target]| all.iter().any(|t| self.to.has(*t));
        let kinds = Kinds {
            points: has(&[Target::Point]),
            edges: has(&[
                Target::Middle,
                Target::Center,
                Target::Square,
                Target::Crossing,
                Target::Edge,
            ]),
            faces: true, // it says which way out is
        };
        let seen = twin.under(&eye, self.at.map(|x| x / self.point), self.reach, kinds);
        let face = seen.iter().find(|r| r.handle.kind == HandleKind::Face);
        // the way out of a face stays square to it when the object is sized unevenly
        let square = flipped(&back.turn);
        let world = |way: V3| unit(place.way(way));
        let out_of = |r: &Reached| {
            let n = face.or(Some(r)).and_then(|r| r.out.first().copied())?;
            unit(
                Matrix {
                    turn: square,
                    at: [0.0; 3],
                }
                .way(n),
            )
        };
        let mut found = Found::default();
        let mut edges = 0;
        for one in &seen {
            let land = |target, at: V3, out: Option<V3>, along: Option<V3>| {
                let spot = match target {
                    Target::Middle | Target::FaceMiddle => TipSpot::Middle,
                    Target::Center => TipSpot::Center,
                    _ => TipSpot::Here,
                };
                Landing {
                    out,
                    along,
                    object: Some(object.clone()),
                    tip: (target != Target::Square).then(|| Box::new(Tip::of(object, one, spot, at))),
                    ..Landing::new(target, place.point(at))
                }
            };
            let out = out_of(one);
            match one.handle.kind {
                HandleKind::Point => found.near.push(land(Target::Point, one.at, out, world(one.axes[0]))),
                HandleKind::Edge => {
                    edges += 1;
                    let way = world(across(one.out[0], one.out[1]));
                    if self.to.has(Target::Edge) {
                        found.near.push(land(Target::Edge, one.at, out, way));
                    }
                    if edges > EDGES || !has(&[Target::Middle, Target::Center, Target::Square, Target::Crossing]) {
                        continue;
                    }
                    let course = twin.course(one);
                    if let Some(middle) = course.middle.filter(|_| self.to.has(Target::Middle)) {
                        found.known.push(land(Target::Middle, middle, out, way));
                    }
                    if let Some(center) = course.center.filter(|_| self.to.has(Target::Center)) {
                        // its plane, whichever of the faces beside it the pointer is on
                        let axis = course
                            .arms()
                            .and_then(|[a, b]| unit(across(place.way(a), place.way(b))));
                        let up = |axis: V3| {
                            if out.is_some_and(|o| dot(o, axis) < 0.0) {
                                axis.map(|x| -x)
                            } else {
                                axis
                            }
                        };
                        found.known.push(land(Target::Center, center, axis.map(up), way));
                    }
                    for plane in self.planes.iter().filter(|_| self.to.has(Target::Crossing)) {
                        // the plane as the shape sees it, square to it also when it is sized unevenly
                        let own = [
                            back.point(plane.at),
                            flipped(&place.turn).map(|row| dot(row, plane.out)),
                        ];
                        let Some(own) = unit(own[1]).map(|out| [own[0], out]) else {
                            continue;
                        };
                        let all = twin.crossings(one, &course, own);
                        found.known.extend(all.into_iter().map(|at| Landing {
                            says: Some(plane.says.clone()),
                            ..land(Target::Crossing, at, out, way)
                        }));
                    }
                    if self.to.has(Target::Square)
                        && course.is_straight()
                        && let (Some(ends), Some(from)) = (course.ends, self.from)
                        && let Some(at) = square_to(from, ends.map(|p| place.point(p)))
                    {
                        found.known.push(Landing {
                            at,
                            ..land(Target::Square, one.at, out, way)
                        });
                    }
                }
                HandleKind::Face => {
                    // along the longer way of the solid's own axes that lies in the face
                    let lies = |v: &V3| dot(*v, one.out[0]).abs() < 0.5 * dot(*v, *v).sqrt();
                    let way = one.axes.iter().copied().find(lies).and_then(world);
                    if self.to.has(Target::Face) {
                        found.near.push(land(Target::Face, one.at, out, way));
                    }
                    if self.to.has(Target::FaceMiddle)
                        && let Some(middle) = twin.middle(one)
                    {
                        found.known.push(land(Target::FaceMiddle, middle, out, way));
                    }
                    if self.to.has(Target::Center)
                        && let Some([center, axis]) = twin.axis(one)
                    {
                        found.known.push(land(Target::Center, center, world(axis), None));
                    }
                }
            }
        }
        found
    }

    /// Of geometry: its triangles, lines and dots near the pointer, in the world, a line as a triangle that ends where it does.
    pub fn of_facets(&self, facets: &[([V3; 3], usize)], object: &Name) -> Found {
        let mut found = Found::default();
        let [from, way] = self.camera.ray(self.at);
        let normal = |[a, b, c]: [V3; 3]| unit(across(minus(b, a), minus(c, a)));
        // the nearest one the ray goes through
        let mut face: Option<(f64, V3)> = None;
        for (ends, _) in facets.iter().filter(|(_, many)| *many == 3) {
            let Some(n) = normal(*ends) else { continue };
            let far = dot(minus(ends[0], from), n) / dot(way, n);
            let p = along(from, way, far);
            let inside = |a: V3, b: V3| dot(across(minus(b, a), minus(p, a)), n) >= -1e-12;
            let is_in = inside(ends[0], ends[1]) && inside(ends[1], ends[2]) && inside(ends[2], ends[0]);
            if far.is_finite() && far > 0.0 && is_in && face.is_none_or(|(f, _)| far < f) {
                face = Some((far, if dot(n, way) > 0.0 { n.map(|x| -x) } else { n }));
            }
        }
        let out = face.map(|(_, n)| n);
        let land = |target, at, along| Landing {
            out,
            along,
            object: Some(object.clone()),
            ..Landing::new(target, at)
        };
        let key = |p: V3| p.map(|x| (x + 0.0).to_bits());
        let mut points: HashMap<[u64; 3], V3> = HashMap::new();
        // a line that two triangles of one plane share is only how the face was cut up
        let mut lines: HashMap<[[u64; 3]; 2], (V3, V3, Vec<V3>)> = HashMap::new();
        for (ends, many) in facets {
            ends.iter().take(*many).for_each(|p| {
                points.insert(key(*p), *p);
            });
            let sides: &[[usize; 2]] = match many {
                3 => &[[0, 1], [1, 2], [2, 0]],
                2 => &[[0, 1]],
                _ => &[],
            };
            for side in sides {
                let [a, b] = side.map(|i| ends[i]);
                let mut both = [key(a), key(b)];
                both.sort_unstable();
                let line = lines.entry(both).or_insert((a, b, vec![]));
                line.2.extend(normal(*ends).filter(|_| *many == 3));
            }
        }
        if self.to.has(Target::Point) {
            let near = points.into_values().filter(|p| self.is_near(*p));
            found.near.extend(near.map(|p| land(Target::Point, p, None)));
        }
        for (a, b, normals) in lines.into_values() {
            if let [n, m] = normals[..]
                && dot(n, m).abs() > 1.0 - FLAT
            {
                continue;
            }
            let Some(on) = self.nearest(a, b).filter(|p| self.is_near(*p)) else {
                continue;
            };
            let way = unit(minus(b, a));
            if self.to.has(Target::Edge) {
                found.near.push(land(Target::Edge, on, way));
            }
            if self.to.has(Target::Middle) {
                let middle = std::array::from_fn(|i| 0.5 * (a[i] + b[i]));
                found.known.push(land(Target::Middle, middle, way));
            }
            for plane in self.planes.iter().filter(|_| self.to.has(Target::Crossing)) {
                let [from, to] = [a, b].map(|p| dot(minus(p, plane.at), plane.out));
                if from != to && from.min(to) <= 0.0 && from.max(to) >= 0.0 {
                    let at = along(a, minus(b, a), from / (from - to));
                    found.known.push(Landing {
                        says: Some(plane.says.clone()),
                        ..land(Target::Crossing, at, way)
                    });
                }
            }
            if let Some(at) = self.from.and_then(|from| square_to(from, [a, b]))
                && self.to.has(Target::Square)
            {
                found.known.push(land(Target::Square, at, way));
            }
        }
        if let Some((far, _)) = face.filter(|_| self.to.has(Target::Face)) {
            found.near.push(land(Target::Face, along(from, way, far), None));
        }
        found
    }

    /// The place on a line between two that is seen nearest to the pointer.
    fn nearest(&self, a: V3, b: V3) -> Option<V3> {
        let [from, way] = self.camera.ray(self.at);
        let (line, to) = (minus(b, a), minus(a, from));
        let flat = |v: V3| along(v, way, -dot(v, way));
        // where the two lines come closest, and then by what is seen
        let (l, t) = (flat(line), flat(to));
        let share = (-dot(l, t) / dot(l, l)).clamp(0.0, 1.0);
        share.is_finite().then(|| along(a, line, share))
    }

    /// The likeliest first: exact places by how near they are, then edges, then what lies under the pointer.
    pub fn sorted(&self, all: impl IntoIterator<Item = Landing>) -> Vec<Landing> {
        let mut near: Vec<_> = all
            .into_iter()
            .filter(|l| self.to.has(l.target))
            .filter_map(|l| {
                let off = self.off(l.at)?;
                let by_ray = matches!(l.target, Target::Face | Target::Volume);
                // an exact place wins over the edge it is on, and a point over a middle that is as near
                let (rank, off) = match l.target {
                    Target::Point => (0, 0.7 * off),
                    // often the middle as well: this says more
                    Target::Crossing => (0, 0.9 * off),
                    Target::Edge => (1, off),
                    Target::Volume => (2, 0.0),
                    Target::Face => (3, 0.0),
                    _ => (0, off),
                };
                (by_ray || off <= self.reach).then_some((rank, off, l))
            })
            .collect();
        near.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then(a.1.total_cmp(&b.1))
                .then(a.2.target.cmp(&b.2.target))
        });
        near.into_iter().map(|(.., l)| l).collect()
    }
}

/// Where the shortest way from a place meets a line between two, when that is between them.
fn square_to(from: V3, [a, b]: [V3; 2]) -> Option<V3> {
    let line = minus(b, a);
    let share = dot(minus(from, a), line) / dot(line, line);
    let at = along(a, line, share);
    // from a place on the line itself every way along it is square to nothing
    ((0.0..=1.0).contains(&share) && long(minus(from, at)) > 1e-9 * long(line)).then_some(at)
}

/// The eye of a camera in the space of something, in points of a view this high. `place` leads from there to the world, `back`
/// there.
pub fn eye_in(camera: &Camera, [place, back]: [&Matrix; 2], high: f64) -> Eye {
    let [right, up, toward] = camera.axes();
    let size = high / 2.0 / if camera.flat { camera.half() } else { camera.spread };
    let turn = flipped(&place.turn);
    let to = |v: V3, size: f64| Matrix { turn, at: [0.0; 3] }.way(v).map(|x| x * size);
    Eye {
        from: back.point(camera.eye()),
        right: to(right, size),
        up: to(up, size),
        ahead: to(toward, -1.0),
        flat: camera.flat,
    }
}
