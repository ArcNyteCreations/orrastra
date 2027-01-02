// SPDX-License-Identifier: GPL-3.0-or-later
//! A solid given by points and the flat faces between them, which a hand can put anywhere. It is a field like any other solid: the exact
//! distance to its surface.
//!
//! Faces may go through each other. It is solid wherever its surface goes round a place, however often and either way round, so no hole opens
//! where parts overlap. What lies inside is taken away before anyone measures: each triangle is cut where others go through it, and only
//! pieces with the open on one side stay.

mod parted;
mod raised;

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::sync::Arc;

use crate::V3;
use crate::tree::Tree;
use crate::vec3::{add, cross, dot, long, scale, sub};

pub use parted::{Belt, Parted, RaisedWall};
pub use raised::Raise;

type P3 = [f64; 3];

/// So little, of its longest side, is no distance in it.
const FINE: f64 = 1e-9;

/// A point of a [`Cage`]. Its id never changes, however it is moved.
#[derive(Clone, Debug, PartialEq)]
pub struct CagePoint {
    pub id: Arc<str>,
    pub at: P3,
}

/// A face of a [`Cage`], with its points to the left round it as seen from outside.
#[derive(Clone, Debug, PartialEq)]
pub struct CageFace {
    /// What it is called for good.
    pub id: Arc<str>,
    pub around: Vec<u32>,
    /// Where it is folded: the flat pieces of it, each by its points. None while it is flat.
    pub flats: Vec<Vec<u32>>,
}

/// See above.
#[derive(Debug)]
pub struct Cage {
    pub points: Vec<CagePoint>,
    pub faces: Vec<CageFace>,
    /// Where its surface goes through itself, by lines.
    pub crossings: Vec<[P3; 2]>,
    flats: Vec<Flat>,
    surface: Vec<Facet>,
    tree: Tree,
    partings: Vec<Parting>,
}

/// Where two faces that are one plane meet. Their planes don't say where that is, so a third one does, square to them.
#[derive(Debug)]
struct Parting {
    flats: [u32; 2],
    ends: [P3; 2],
    normal: P3,
    off: f64,
}

/// One flat piece of a face, or all of it.
#[derive(Debug)]
struct Flat {
    face: u32,
    around: Vec<u32>,
    /// Out of the solid, and how far its plane is from the middle that way.
    normal: P3,
    off: f64,
    triangles: Vec<[u32; 3]>,
    /// It has a [`Parting`].
    level: bool,
}

/// A triangle of the surface that is left.
#[derive(Debug)]
pub(crate) struct Facet {
    flat: u32,
    pub corners: [P3; 3],
    /// Out of the solid.
    pub normal: P3,
    /// The sum of what faces there, along the side from each corner to the next, and at each corner: a place whose nearest is there is
    /// outside where it lies that way (Baerentzen and Aanaes, 2005).
    pub sides: [P3; 3],
    pub tips: [P3; 3],
}

impl CageFace {
    /// Its pieces, which is itself while it is flat.
    pub fn flats(&self) -> &[Vec<u32>] {
        match self.flats.is_empty() {
            true => std::slice::from_ref(&self.around),
            false => &self.flats,
        }
    }

    /// From each of its points to the next.
    pub fn edges(&self) -> impl Iterator<Item = [u32; 2]> {
        let next = self.around.iter().cycle().skip(1);
        self.around.iter().zip(next).map(|(a, b)| [*a, *b])
    }

    /// Folds it where its points don't lie in one plane any more: with its folds `out` of the solid, or into it.
    pub fn fold(&mut self, points: &[CagePoint], out: bool) {
        let at = |i: u32| points[i as usize].at;
        self.flats = fold(&self.around, &at, out);
    }

    /// Whether its folds stand out of the solid. None while it is flat.
    pub fn folds_out(&self, points: &[CagePoint]) -> Option<bool> {
        let at = |i: u32| points[i as usize].at;
        let mut over = 0.0;
        for (i, one) in self.flats.iter().enumerate() {
            let n = way(one, &at);
            for two in &self.flats[i + 1..] {
                let shared: Vec<u32> = one.iter().filter(|p| two.contains(p)).copied().collect();
                if let ([a, _], Some(off)) = (&shared[..], two.iter().find(|p| !shared.contains(p))) {
                    over += dot(n, sub(at(*off), at(*a)));
                }
            }
        }
        (over != 0.0).then_some(over < 0.0)
    }

    /// The way it faces, as long as twice its area. Of a folded one the way it faces on the whole.
    pub fn normal(&self, points: &[CagePoint]) -> P3 {
        way(&self.around, &|i| points[i as usize].at)
    }
}

/// The way an outline faces, as long as twice its area.
fn way(around: &[u32], at: &dyn Fn(u32) -> P3) -> P3 {
    let first = at(around[0]);
    let all = around.windows(2).skip(1);
    all.fold([0.0; 3], |sum, w| {
        add(sum, cross(sub(at(w[0]), first), sub(at(w[1]), first)))
    })
}

fn unit_or_none(v: P3) -> Option<P3> {
    let far = long(v);
    (far > 0.0 && far.is_finite()).then(|| scale(v, 1.0 / far))
}

/// The size of a box round places.
fn size(all: impl Iterator<Item = P3>) -> f64 {
    let [low, high] = around(all);
    (0..3).fold(0.0, |most: f64, k| most.max(high[k] - low[k]))
}

fn around(all: impl Iterator<Item = P3>) -> [P3; 2] {
    all.fold([[f64::INFINITY; 3], [f64::NEG_INFINITY; 3]], |[low, high], p| {
        [
            std::array::from_fn(|k| low[k].min(p[k])),
            std::array::from_fn(|k| high[k].max(p[k])),
        ]
    })
}

/// The flat pieces of an outline that isn't flat. Empty when it is.
fn fold(around: &[u32], at: &dyn Fn(u32) -> P3, out: bool) -> Vec<Vec<u32>> {
    let fine = FINE * size(around.iter().map(|i| at(*i)));
    let Some(n) = unit_or_none(way(around, at)) else {
        // it faces nowhere, such as two halves folded onto each other
        return triangles(around, at).into_iter().map(Vec::from).collect();
    };
    let off = around.iter().map(|i| dot(n, at(*i))).sum::<f64>() / around.len() as f64;
    if around.len() < 4 || around.iter().all(|i| (dot(n, at(*i)) - off).abs() <= fine) {
        return vec![];
    }
    let mut all = triangles(around, at);
    // two triangles side by side are turned over to their other diagonal until every fold goes the way it should
    for _ in 0..around.len() * around.len() {
        let mut turned = false;
        'pairs: for i in 0..all.len() {
            for k in i + 1..all.len() {
                let Some((a, b, c, d)) = beside(all[i], all[k]) else {
                    continue;
                };
                let [pa, pb, pc, pd] = [a, b, c, d].map(at);
                let over = dot(cross(sub(pb, pa), sub(pc, pa)), sub(pd, pa));
                let (one, two) = (cross(sub(pa, pc), sub(pd, pc)), cross(sub(pd, pc), sub(pb, pc)));
                // `over` is above 0 where the two fold into the solid
                let is_wrong = if out { over > 0.0 } else { over < 0.0 };
                let (small, far) = (fine * long(sub(pd, pc)), long(sub(pb, pa)).max(long(sub(pd, pc))));
                if is_wrong && over.abs() > fine * far * far && dot(one, n) > small && dot(two, n) > small {
                    all[i] = [c, a, d];
                    all[k] = [c, d, b];
                    turned = true;
                    continue 'pairs;
                }
            }
        }
        if !turned {
            break;
        }
    }
    flat_together(all, at, fine)
}

/// The side two triangles share, from a to b, and the third corner of each.
fn beside(one: [u32; 3], two: [u32; 3]) -> Option<(u32, u32, u32, u32)> {
    (0..3).find_map(|i| {
        let (a, b, c) = (one[i], one[(i + 1) % 3], one[(i + 2) % 3]);
        let k = (0..3).find(|k| two[*k] == b && two[(k + 1) % 3] == a)?;
        Some((a, b, c, two[(k + 2) % 3]))
    })
}

/// Triangles that lie in one plane beside each other become one piece.
fn flat_together(all: Vec<[u32; 3]>, at: &dyn Fn(u32) -> P3, fine: f64) -> Vec<Vec<u32>> {
    let mut left: Vec<Option<[u32; 3]>> = all.into_iter().map(Some).collect();
    let mut flats = vec![];
    for i in 0..left.len() {
        let Some(first) = left[i].take() else { continue };
        let mut some = vec![first];
        if let Some(n) = unit_or_none(way(&first, at)) {
            let off = dot(n, at(first[0]));
            let mut looked = 0;
            while looked < some.len() {
                for other in &mut left {
                    let lies = |t: &[u32; 3]| {
                        beside(some[looked], *t).is_some()
                            && t.iter().all(|p| (dot(n, at(*p)) - off).abs() <= fine)
                            && dot(way(t, at), n) > 0.0
                    };
                    if other.as_ref().is_some_and(lies) {
                        some.extend(other.take());
                    }
                }
                looked += 1;
            }
        }
        match outline(&some) {
            Some(one) => flats.push(one),
            None => flats.extend(some.into_iter().map(Vec::from)),
        }
    }
    flats
}

/// The line round triangles that lie beside each other. None when it comes through a point twice.
fn outline(all: &[[u32; 3]]) -> Option<Vec<u32>> {
    let sides: Vec<[u32; 2]> = all
        .iter()
        .flat_map(|t| [[t[0], t[1]], [t[1], t[2]], [t[2], t[0]]])
        .collect();
    let mut next = HashMap::new();
    for [a, b] in sides.iter().filter(|[a, b]| !sides.contains(&[*b, *a])) {
        if next.insert(*a, *b).is_some() {
            return None;
        }
    }
    let first = all[0].into_iter().find(|p| next.contains_key(p))?;
    let mut line = vec![first];
    while let Some(p) = next.remove(line.last()?).filter(|p| *p != first) {
        line.push(p);
    }
    next.is_empty().then_some(line)
}

/// An outline as triangles between its points. It always gives two less than it has points, so a closed surface stays closed, also where
/// the outline goes over itself.
fn triangles(around: &[u32], at: &dyn Fn(u32) -> P3) -> Vec<[u32; 3]> {
    let n = unit_or_none(way(around, at)).unwrap_or([0.0, 0.0, 1.0]);
    let mut left = around.to_vec();
    let mut all = vec![];
    while left.len() > 3 {
        let many = left.len();
        let ear = |i: usize| [left[(i + many - 1) % many], left[i], left[(i + 1) % many]];
        // how thick a triangle is, and less than nothing where it lies outside or holds another point
        let worth = |i: usize| {
            let t = ear(i);
            let [a, b, c] = t.map(at);
            let much = dot(cross(sub(b, a), sub(c, a)), n);
            let far = [sub(b, a), sub(c, b), sub(a, c)]
                .map(long)
                .into_iter()
                .fold(0.0, f64::max);
            let holds = |p: P3| {
                [(a, b), (b, c), (c, a)]
                    .iter()
                    .all(|(a, b)| dot(cross(sub(*b, *a), sub(p, *a)), n) >= 0.0)
            };
            if far <= 0.0 {
                return 0.0;
            }
            let free = || !left.iter().any(|p| !t.contains(p) && holds(at(*p)));
            if much > 0.0 && free() { much / (far * far) } else { -1.0 }
        };
        let (mut best, mut most) = (0, f64::NEG_INFINITY);
        for i in 0..many {
            let worth = worth(i);
            if worth > most {
                (best, most) = (i, worth);
            }
        }
        all.push(ear(best));
        left.remove(best);
    }
    all.extend(<[u32; 3]>::try_from(left).ok());
    all
}

impl Cage {
    /// Works out its surface. An outline needs three points at least, and `flats` have to be as [`CageFace::fold`] leaves them.
    pub fn new(points: Vec<CagePoint>, faces: Vec<CageFace>) -> Cage {
        let at = |i: u32| points[i as usize].at;
        let (mut flats, mut triangles_, mut corners) = (vec![], vec![], vec![]);
        for (face, of) in faces.iter().enumerate() {
            for flat in of.flats() {
                let n = way(flat, &at);
                let normal = unit_or_none(n).unwrap_or([0.0, 0.0, 1.0]);
                let id = flats.len() as u32;
                let own = triangles(flat, &at);
                for t in &own {
                    triangles_.push((t.map(at), id));
                    corners.push(*t);
                }
                flats.push(Flat {
                    face: face as u32,
                    around: flat.clone(),
                    normal,
                    off: flat.iter().map(|i| dot(normal, at(*i))).sum::<f64>() / flat.len() as f64,
                    triangles: own,
                    level: false,
                });
            }
        }
        let fine = FINE * size(points.iter().map(|p| p.at));
        let (kept, crossings) = open(&triangles_, &corners, fine);
        // which way a flat piece faces is said by what is left of it
        let mut turned = vec![0.0; flats.len()];
        for (around, _, flat) in &kept {
            turned[*flat as usize] += dot(area(around), flats[*flat as usize].normal);
        }
        let all: f64 = triangles_.iter().map(|([a, b, c], _)| dot(*a, cross(*b, *c))).sum();
        for (flat, turned) in flats.iter_mut().zip(turned) {
            if turned < 0.0 || turned == 0.0 && all < 0.0 {
                (flat.normal, flat.off) = (scale(flat.normal, -1.0), -flat.off);
            }
        }
        let partings = partings(&mut flats, &at, fine);
        let surface = joined(kept, fine);
        let boxes: Vec<[V3; 2]> = surface
            .iter()
            .map(|f| {
                let [low, high] = around(f.corners.iter().copied());
                let room = |x: f64| fine + 1e-6 * x.abs();
                [low.map(|x| (x - room(x)) as f32), high.map(|x| (x + room(x)) as f32)]
            })
            .collect();
        let tree = Tree::new(&boxes, &|| Ok(())).expect("nothing stops it");
        Cage {
            points,
            faces,
            crossings,
            flats,
            surface,
            tree,
            partings,
        }
    }

    /// A box of 8 corners whose sides have the names of a box. `half` are its sizes, `middle` where it lies.
    pub fn block(half: P3, middle: P3) -> (Vec<CagePoint>, Vec<CageFace>) {
        let points = (0..8u32).map(|i| CagePoint {
            id: i.to_string().into(),
            at: std::array::from_fn(|k| middle[k] + if i >> k & 1 == 1 { half[k] } else { -half[k] }),
        });
        let faces = (0..6usize).map(|i| {
            let (axis, up) = (i / 2, i % 2 == 0);
            let (b, c) = (1 << ((axis + 1) % 3), 1 << ((axis + 2) % 3));
            let on = if up { 1 << axis } else { 0 };
            let mut around = vec![on, on | b, on | b | c, on | c];
            if !up {
                around.reverse();
            }
            CageFace {
                id: format!("{}{}", if up { '+' } else { '-' }, ["x", "y", "z"][axis]).into(),
                around,
                flats: vec![],
            }
        });
        (points.collect(), faces.collect())
    }

    /// Without any surface it is nothing.
    pub(crate) fn is_empty(&self) -> bool {
        self.surface.is_empty()
    }

    pub(crate) fn surface(&self) -> &[Facet] {
        &self.surface
    }

    /// The box round what is left of it.
    pub(crate) fn bounds(&self) -> [P3; 2] {
        around(self.surface.iter().flat_map(|f| f.corners))
    }

    fn nearest(&self, p: P3) -> Option<(f64, &Facet)> {
        let mut best = None;
        self.tree.search(f64::INFINITY, to_box(p), |i, most| {
            let facet = &self.surface[i as usize];
            let (far, sign) = facet.far(p);
            if far < most {
                best = Some((if sign { -far } else { far }, facet));
                return far;
            }
            most
        });
        best
    }

    pub(crate) fn value(&self, p: P3) -> f64 {
        self.nearest(p).map_or(f64::INFINITY, |(v, _)| v)
    }

    /// The number of the flat piece that is nearest.
    pub(crate) fn side_at(&self, p: P3) -> u32 {
        self.nearest(p).map_or(0, |(_, facet)| facet.flat)
    }

    /// The flat pieces that come within `d`.
    pub(crate) fn sides(&self, p: P3, d: f64) -> Vec<u32> {
        let mut all = vec![];
        // never nearer than it is: all within are looked at
        self.tree.search(d.next_up(), to_box(p), |i, most| {
            let facet = &self.surface[i as usize];
            if facet.far(p).0 <= d {
                all.push(facet.flat);
            }
            most
        });
        all.sort_unstable();
        all.dedup();
        all
    }

    /// How far a place is from the plane of a flat piece.
    pub(crate) fn side(&self, side: u32, p: P3) -> f64 {
        match self.flats.get(side as usize) {
            Some(flat) => dot(flat.normal, p) - flat.off,
            None => {
                let parting = &self.partings[side as usize - self.flats.len()];
                dot(parting.normal, p) - parting.off
            }
        }
    }

    /// Whether another face goes on in the plane of a flat piece.
    pub(crate) fn is_level(&self, side: u32) -> bool {
        self.flats.get(side as usize).is_some_and(|flat| flat.level)
    }

    /// Which partings lie between two flat pieces.
    fn parted_by(&self, a: u32, b: u32) -> Range<usize> {
        let two = [a.min(b), a.max(b)];
        let first = self.partings.partition_point(|s| s.flats < two);
        first..first + self.partings[first..].partition_point(|s| s.flats == two)
    }

    /// Where two flat pieces of different faces that are one plane meet, by lines.
    pub(crate) fn partings_of(&self, a: u32, b: u32) -> impl Iterator<Item = [P3; 2]> {
        self.partings[self.parted_by(a, b)].iter().map(|s| s.ends)
    }

    /// Where faces that are one plane meet, and the way out of that plane.
    pub fn partings(&self) -> impl Iterator<Item = ([P3; 2], P3)> {
        self.partings
            .iter()
            .map(|s| (s.ends, self.flats[s.flats[0] as usize].normal))
    }

    /// Sides to ask instead of these for where they meet near a place: for those that are one plane, what parts them there.
    pub(crate) fn apart(&self, sides: &[u32], near: P3) -> Vec<u32> {
        let mut all = sides.to_vec();
        let mut left: Vec<usize> = (1..sides.len()).collect();
        let mut done = vec![0];
        let mut ways = vec![self.flats[sides[0] as usize].normal];
        while !left.is_empty() {
            let mut best: Option<(f64, usize, usize)> = None;
            for (at, i) in left.iter().enumerate() {
                let here = done.iter().flat_map(|j: &usize| self.parted_by(sides[*i], sides[*j]));
                for (k, parting) in here.map(|k| (k, &self.partings[k])) {
                    let is_new = match &ways[..] {
                        [n] => long(cross(*n, parting.normal)) > 0.01,
                        [n, m] => dot(cross(*n, *m), parting.normal).abs() > 1e-3,
                        _ => false,
                    };
                    if !is_new {
                        continue;
                    }
                    let far = off_line(near, parting.ends);
                    if best.is_none_or(|(least, ..)| far < least) {
                        best = Some((far, at, k));
                    }
                }
            }
            let i = left.remove(best.map_or(0, |(_, at, _)| at));
            ways.push(match best {
                Some((.., k)) => {
                    all[i] = (self.flats.len() + k) as u32;
                    self.partings[k].normal
                }
                None => self.flats[sides[i] as usize].normal,
            });
            done.push(i);
        }
        all
    }

    pub(crate) fn side_name(&self, side: u32) -> &str {
        &self.faces[self.flats[side as usize].face as usize].id
    }

    /// All flat pieces of a face.
    pub(crate) fn named(&self, name: &str) -> Vec<u32> {
        let own = |side: &u32| self.side_name(*side) == name;
        (0..self.flats.len() as u32).filter(own).collect()
    }

    /// Whether two flat pieces have an edge in common, that of a fold too.
    pub(crate) fn beside(&self, a: u32, b: u32) -> bool {
        let sides = |i: u32| {
            let around = &self.flats[i as usize].around;
            let next = around.iter().cycle().skip(1);
            around.iter().copied().zip(next.copied())
        };
        a != b && sides(a).any(|(p, q)| sides(b).any(|(r, s)| (p, q) == (s, r) || (p, q) == (r, s)))
    }

    /// Whether flat pieces have a point in common, all of them.
    pub(crate) fn meet(&self, sides: &[u32]) -> bool {
        let of = |side: &u32| &self.flats[*side as usize].around;
        sides.split_first().is_none_or(|(first, rest)| {
            let on = |p: &&u32| rest.iter().all(|side| of(side).contains(p));
            of(first).iter().any(|p| on(&p))
        })
    }

    /// How far a place is from a flat piece itself.
    pub(crate) fn off(&self, side: u32, p: P3) -> f64 {
        let at = |i: u32| self.points[i as usize].at;
        let all = &self.flats[side as usize].triangles;
        all.iter()
            .map(|t| long(sub(p, near(t.map(at), p).0)))
            .fold(f64::INFINITY, f64::min)
    }

    /// The corners of a flat piece, one after the other.
    pub(crate) fn corners(&self, side: u32) -> Vec<P3> {
        let around = &self.flats[side as usize].around;
        around.iter().map(|i| self.points[*i as usize].at).collect()
    }

    /// The middle of a face that is flat.
    pub(crate) fn middle(&self, side: u32) -> Option<P3> {
        let flat = &self.flats[side as usize];
        if self.faces[flat.face as usize].flats().len() > 1 {
            return None;
        }
        let at = |i: u32| self.points[i as usize].at;
        let (mut all, mut much) = ([0.0; 3], 0.0);
        for t in &flat.triangles {
            let [a, b, c] = t.map(at);
            let area = dot(cross(sub(b, a), sub(c, a)), flat.normal);
            all = add(all, scale(add(a, add(b, c)), area / 3.0));
            much += area;
        }
        (much != 0.0).then(|| scale(all, 1.0 / much))
    }
}

/// Two faces that turn less than this from one to the other are one plane, as for [`crate::handles`]: about half a degree.
const LEVEL: f64 = 0.01;

/// How far a place is from a straight line between two others.
pub fn off_line(p: P3, [a, b]: [P3; 2]) -> f64 {
    let (along, to) = (sub(b, a), sub(p, a));
    let part = (dot(to, along) / dot(along, along).max(f64::MIN_POSITIVE)).clamp(0.0, 1.0);
    long(sub(to, scale(along, part)))
}

/// In the order of the pieces they lie between, for [`Cage::parted_by`].
fn partings(flats: &mut [Flat], at: &dyn Fn(u32) -> P3, fine: f64) -> Vec<Parting> {
    let mut beside: HashMap<[u32; 2], Vec<u32>> = HashMap::new();
    let mut all: BTreeMap<[u32; 2], Vec<Parting>> = BTreeMap::new();
    for i in 0..flats.len() {
        let around = flats[i].around.clone();
        for (k, a) in around.iter().enumerate() {
            let b = around[(k + 1) % around.len()];
            let known = beside.entry([*a.min(&b), *a.max(&b)]).or_default();
            for other in known.iter().map(|o| *o as usize) {
                let (one, two) = (&flats[other], &flats[i]);
                let turn = long(cross(one.normal, two.normal));
                if one.face == two.face || turn > LEVEL || dot(one.normal, two.normal) < 0.0 {
                    continue;
                }
                let ends = [at(*a), at(b)];
                let along = sub(ends[1], ends[0]);
                let Some(normal) = unit_or_none(cross(add(one.normal, two.normal), along)) else {
                    continue;
                };
                if long(along) <= fine {
                    continue;
                }
                (flats[other].level, flats[i].level) = (true, true);
                let two = [other as u32, i as u32];
                // a straight one with points on it is one
                let own = all.entry(two).or_default();
                let goes_on = |s: &&mut Parting| {
                    ends.iter().any(|p| s.ends.iter().any(|q| long(sub(*p, *q)) <= fine))
                        && ends.iter().all(|p| (dot(s.normal, *p) - s.off).abs() <= fine)
                };
                if let Some(parting) = own.iter_mut().find(goes_on) {
                    let way = sub(parting.ends[1], parting.ends[0]);
                    let far = |p: &P3| dot(*p, way);
                    let four = [parting.ends[0], parting.ends[1], ends[0], ends[1]];
                    let low = four.iter().min_by(|a, b| far(a).total_cmp(&far(b)));
                    let high = four.iter().max_by(|a, b| far(a).total_cmp(&far(b)));
                    parting.ends = [*low.expect("four"), *high.expect("four")];
                    continue;
                }
                own.push(Parting {
                    flats: two,
                    ends,
                    normal,
                    off: dot(normal, ends[0]),
                });
            }
            known.push(i as u32);
        }
    }
    all.into_values().flatten().collect()
}

/// How far a place is from a box at least, for [`Tree::search`].
fn to_box(p: P3) -> impl Fn(V3, V3) -> f64 {
    move |low, high| {
        let off: P3 = std::array::from_fn(|k| (f64::from(low[k]) - p[k]).max(p[k] - f64::from(high[k])).max(0.0));
        long(off)
    }
}

/// Where on a triangle the nearest place is.
#[derive(Clone, Copy)]
enum Near {
    Inside,
    /// On the side from this corner to the next.
    Side(usize),
    Corner(usize),
}

/// The place on a triangle that is nearest to another.
fn near(corners: [P3; 3], p: P3) -> (P3, Near) {
    let next = |i: usize| (i + 1) % 3;
    let n = cross(sub(corners[1], corners[0]), sub(corners[2], corners[0]));
    let past = |i: usize| dot(cross(sub(corners[next(i)], corners[i]), sub(p, corners[i])), n) < 0.0;
    let much = dot(n, n);
    if much > 0.0 && !(0..3).any(past) {
        let off = dot(sub(p, corners[0]), n) / much;
        return (sub(p, scale(n, off)), Near::Inside);
    }
    let mut best = (corners[0], Near::Corner(0), f64::INFINITY);
    for i in 0..3 {
        let (a, to) = (corners[i], sub(corners[next(i)], corners[i]));
        let on = dot(sub(p, a), to) / dot(to, to).max(1e-300);
        let (q, which) = match on {
            on if on <= 0.0 => (a, Near::Corner(i)),
            on if on >= 1.0 => (corners[next(i)], Near::Corner(next(i))),
            on => (add(a, scale(to, on)), Near::Side(i)),
        };
        let far = dot(sub(p, q), sub(p, q));
        if far < best.2 {
            best = (q, which, far);
        }
    }
    (best.0, best.1)
}

impl Facet {
    /// How far it is, and whether a place that is nearest to it lies inside the solid.
    fn far(&self, p: P3) -> (f64, bool) {
        let (q, which) = near(self.corners, p);
        let to = sub(p, q);
        let out = match which {
            Near::Inside => self.normal,
            Near::Side(i) => self.sides[i],
            Near::Corner(i) => self.tips[i],
        };
        (long(to), dot(to, out) < 0.0)
    }
}

/// A convex piece of the surface: its corners, the way out, and the flat piece it is of.
type Piece = (Vec<P3>, P3, u32);

/// The way corners face that go round, as long as twice the area.
fn area(corners: &[P3]) -> P3 {
    let rest = corners.windows(2).skip(1);
    rest.fold([0.0; 3], |sum, w| {
        add(sum, cross(sub(w[0], corners[0]), sub(w[1], corners[0])))
    })
}

/// Two triangles at a corner they share come closer to each other than `fine` only there: along so many times that.
const NEAR: f64 = 64.0;

/// What of closed triangles has the open on one side and the solid on the other, and the lines where they go through each other.
fn open(all: &[([P3; 3], u32)], corners: &[[u32; 3]], fine: f64) -> (Vec<Piece>, Vec<[P3; 2]>) {
    let normals: Vec<Option<P3>> = all
        .iter()
        .map(|(t, _)| {
            let far = (0..3).map(|i| long(sub(t[(i + 1) % 3], t[i]))).fold(0.0, f64::max);
            let n = area(t);
            unit_or_none(n).filter(|_| long(n) > fine * far)
        })
        .collect();
    let boxes: Vec<[V3; 2]> = all
        .iter()
        .map(|(t, _)| {
            let [low, high] = around(t.iter().copied());
            let room = |x: f64| 2.0 * fine + 1e-6 * x.abs();
            [low.map(|x| (x - room(x)) as f32), high.map(|x| (x + room(x)) as f32)]
        })
        .collect();
    let tree = Tree::new(&boxes, &|| Ok(())).expect("nothing stops it");
    let mut crossings = vec![];
    // for each triangle the pieces it is cut into, where it is
    let mut cut: Vec<Option<Vec<Vec<P3>>>> = vec![None; all.len()];
    // and whether something else lies along its border
    let mut touched = vec![false; all.len()];
    for (i, (t, _)) in all.iter().enumerate() {
        let Some(n) = normals[i] else { continue };
        let [low, high] = boxes[i];
        let apart = |a: V3, b: V3| {
            if (0..3).all(|k| a[k] <= high[k] && b[k] >= low[k]) {
                0.0
            } else {
                2.0
            }
        };
        let is_tiny = (0..3).any(|k| long(sub(t[(k + 1) % 3], t[k])) < 8.0 * NEAR * fine);
        let mut pieces = vec![t.to_vec()];
        tree.search(1.0, apart, |k, most| {
            let k = k as usize;
            let (Some(m), false) = (normals[k], k == i) else {
                return most;
            };
            if apart(boxes[k][0], boxes[k][1]) > 0.0 {
                return most;
            }
            let (lines, level) = lines(&all[k].0, t[0], n, fine);
            for line in lines {
                let Some(across) = unit_or_none(cross(n, sub(line[1], line[0]))) else {
                    continue;
                };
                let shared = corners[i].iter().filter(|p| corners[k].contains(p)).count();
                // only near the corner they share the rest of each side is free, and that is enough to go on over it
                let room = if shared == 1 && !is_tiny { NEAR * fine } else { 0.0 };
                let along = clipped(t, n, line, 2.0 * fine).filter(|_| shared < 2);
                touched[i] |= along.is_some_and(|[a, b]| long(sub(b, a)) > room);
                let mut some = Vec::with_capacity(pieces.len());
                for piece in pieces.drain(..) {
                    if clipped(&piece, n, line, -fine).is_none() {
                        some.push(piece);
                        continue;
                    }
                    some.extend(halves(&piece, line[0], across, fine));
                }
                pieces = some;
                if !level
                    && i < k
                    && let Some(line) = clipped(t, n, line, -fine)
                    && clipped(&all[k].0, m, line, -fine).is_some()
                {
                    crossings.push(line);
                }
            }
            most
        });
        if pieces.len() > 1 {
            cut[i] = Some(pieces);
        }
    }
    // the sides a whole triangle has in common with another whole one: what lies around it is the same for both
    let mut beside: HashMap<[u32; 2], Vec<usize>> = HashMap::new();
    for (i, t) in corners.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            beside.entry([a.min(b), a.max(b)]).or_default().push(i);
        }
    }
    let round = |p: P3, n: P3, own: usize| round(all, &normals, p, n, own, fine);
    let mut kept = vec![];
    let mut done = vec![false; all.len()];
    for i in 0..all.len() {
        let Some(n) = normals[i].filter(|_| !done[i]) else {
            continue;
        };
        let middle = |p: &[P3]| scale(p.iter().fold([0.0; 3], |a, b| add(a, *b)), 1.0 / p.len() as f64);
        if let Some(pieces) = cut[i].take() {
            done[i] = true;
            for mut piece in pieces {
                match round(middle(&piece), n, i) {
                    Some(true) => kept.push((piece, n, all[i].1)),
                    Some(false) => {
                        piece.reverse();
                        kept.push((piece, scale(n, -1.0), all[i].1));
                    }
                    None => {}
                }
            }
            continue;
        }
        let said = round(middle(&all[i].0), n, i);
        // with the same on both sides of it a whole part is covered by others, or lies on one
        let mut left = vec![i];
        done[i] = true;
        while let Some(i) = left.pop() {
            let (t, flat) = &all[i];
            let n = normals[i].expect("only such are taken");
            match said {
                Some(true) => kept.push((t.to_vec(), n, *flat)),
                Some(false) => kept.push((vec![t[2], t[1], t[0]], scale(n, -1.0), *flat)),
                None => {}
            }
            for k in 0..3 {
                let (a, b) = (corners[i][k], corners[i][(k + 1) % 3]);
                let [one, two] = beside[&[a.min(b), a.max(b)]][..] else {
                    continue;
                };
                let other = if one == i { two } else { one };
                // folded flat onto each other they have each other to one side
                let same_way = (0..3).any(|k| corners[other][k] == b && corners[other][(k + 1) % 3] == a);
                let goes_on = !touched[i] && !touched[other] && cut[other].is_none() && !done[other] && same_way;
                if goes_on && normals[other].is_some_and(|m| dot(n, m) > -1.0 + 1e-9) {
                    done[other] = true;
                    left.push(other);
                }
            }
        }
    }
    (kept, crossings)
}

/// Where a triangle meets the plane through `at` that faces `n`: a line, or where it lies in it its three sides, and then true.
fn lines(t: &[P3; 3], at: P3, n: P3, fine: f64) -> (Vec<[P3; 2]>, bool) {
    let off = t.map(|p| {
        let off = dot(sub(p, at), n);
        if off.abs() <= fine { 0.0 } else { off }
    });
    if off == [0.0; 3] {
        return (vec![[t[0], t[1]], [t[1], t[2]], [t[2], t[0]]], true);
    }
    let mut ends = vec![];
    for i in 0..3 {
        let k = (i + 1) % 3;
        if off[i] == 0.0 {
            ends.push(t[i]);
        } else if off[i] * off[k] < 0.0 {
            ends.push(add(t[i], scale(sub(t[k], t[i]), off[i] / (off[i] - off[k]))));
        }
    }
    match ends[..] {
        [a, b] => (vec![[a, b]], false),
        _ => (vec![], false),
    }
}

/// The part of a line in the plane of a convex piece that goes through the piece, with its border moved out by `room`.
fn clipped(piece: &[P3], n: P3, [a, b]: [P3; 2], room: f64) -> Option<[P3; 2]> {
    let (mut low, mut high) = (0.0f64, 1.0f64);
    let to = sub(b, a);
    for (i, p) in piece.iter().enumerate() {
        let side = sub(piece[(i + 1) % piece.len()], *p);
        let Some(inward) = unit_or_none(cross(n, side)) else {
            continue;
        };
        let (from, goes) = (dot(sub(a, *p), inward) + room, dot(to, inward));
        let (here, there) = (from + low * goes, from + high * goes);
        if here <= 0.0 && there <= 0.0 {
            return None;
        }
        if here < 0.0 {
            low = -from / goes;
        } else if there < 0.0 {
            high = -from / goes;
        }
    }
    ((high - low) * long(to) > room.abs()).then(|| [add(a, scale(to, low)), add(a, scale(to, high))])
}

/// A convex piece cut in two along the line through `at`, where what lies `across` comes first.
fn halves(piece: &[P3], at: P3, across: P3, fine: f64) -> Vec<Vec<P3>> {
    let off: Vec<f64> = piece
        .iter()
        .map(|p| {
            let off = dot(sub(*p, at), across);
            if off.abs() <= fine { 0.0 } else { off }
        })
        .collect();
    let mut two = [vec![], vec![]];
    for (i, p) in piece.iter().enumerate() {
        let k = (i + 1) % piece.len();
        if off[i] >= 0.0 {
            two[0].push(*p);
        }
        if off[i] <= 0.0 {
            two[1].push(*p);
        }
        if off[i] * off[k] < 0.0 {
            let q = add(*p, scale(sub(piece[k], *p), off[i] / (off[i] - off[k])));
            two.iter_mut().for_each(|half| half.push(q));
        }
    }
    two.into_iter().filter(|half| half.len() > 2).collect()
}

/// Whether the open lies where a piece of triangle `own` faces, or behind it. None when it lies on both sides or on neither, or when
/// another triangle in the same place speaks for both.
fn round(all: &[([P3; 3], u32)], normals: &[Option<P3>], p: P3, n: P3, own: usize, fine: f64) -> Option<bool> {
    let (mut around, mut here) = (0.0, 0.0);
    for (i, (t, _)) in all.iter().enumerate() {
        let Some(m) = normals[i] else { continue };
        let inside = || (0..3).all(|k| dot(cross(sub(t[(k + 1) % 3], t[k]), sub(p, t[k])), m) >= 0.0);
        if i == own || dot(sub(p, t[0]), m).abs() <= fine && dot(n, m).abs() > 1.0 - 1e-6 {
            if i == own || inside() {
                if i < own {
                    return None;
                }
                here += dot(n, m).signum();
            }
            continue; // flat beside it: it fills nothing of what is seen from there
        }
        let [a, b, c] = t.map(|q| sub(q, p));
        let [la, lb, lc] = [a, b, c].map(long);
        let below = la * lb * lc + dot(a, b) * lc + dot(b, c) * la + dot(c, a) * lb;
        around += libm::atan2(dot(a, cross(b, c)), below);
    }
    // a whole turn is 4 pi, and each angle is half of what its triangle fills
    let around = around / std::f64::consts::TAU;
    let [front, behind] = [around - 0.5 * here, around + 0.5 * here].map(|x| x.round() == 0.0);
    (front != behind).then_some(front)
}

/// The pieces as triangles that have whole sides in common, each with what faces along its sides and at its corners.
fn joined(pieces: Vec<Piece>, fine: f64) -> Vec<Facet> {
    let mut places = Places::new(4.0 * fine);
    let mut all: Vec<(Vec<u32>, P3, u32)> = vec![];
    for (corners, n, flat) in pieces {
        let mut line: Vec<u32> = corners.into_iter().map(|p| places.at(p)).collect();
        line.dedup();
        if line.len() > 1 && line.first() == line.last() {
            line.pop();
        }
        if line.len() > 2 {
            all.push((line, n, flat));
        }
    }
    let sides = |line: &[u32]| -> Vec<[u32; 2]> {
        let next = line.iter().skip(1).chain(line.first());
        line.iter().zip(next).map(|(a, b)| [*a, *b]).collect()
    };
    let mut many: HashMap<[u32; 2], i32> = HashMap::new();
    for [a, b] in all.iter().flat_map(|(line, ..)| sides(line)) {
        *many.entry([a.min(b), a.max(b)]).or_default() += if a < b { 1 } else { -1 };
    }
    // where a side has no other, points of others lie on it
    let mut loose: Vec<u32> = many.iter().filter(|(_, n)| **n != 0).flat_map(|(s, _)| *s).collect();
    loose.sort_unstable();
    loose.dedup();
    let mut facets: Vec<([u32; 3], P3, u32)> = vec![];
    for (line, n, flat) in &all {
        let at = |i: u32| places.all[i as usize];
        let mut whole = vec![];
        for [a, b] in sides(line) {
            whole.push(a);
            if many[&[a.min(b), a.max(b)]] == 0 {
                continue;
            }
            let to = sub(at(b), at(a));
            let far = long(to);
            let mut on: Vec<(f64, u32)> = loose
                .iter()
                .filter(|i| ![a, b].contains(i))
                .filter_map(|i| {
                    let p = sub(at(*i), at(a));
                    let along = dot(p, to) / far;
                    let off = long(sub(p, scale(to, along / far)));
                    (off <= 8.0 * fine && along > 0.0 && along < far).then_some((along, *i))
                })
                .collect();
            on.sort_by(|a, b| a.0.total_cmp(&b.0));
            whole.extend(on.into_iter().map(|(_, i)| i));
        }
        if whole.len() == line.len() {
            facets.extend(triangles(line, &at).into_iter().map(|t| (t, *n, *flat)));
            continue;
        }
        // Some lie on one straight side, and a triangle of three such has no width: from the middle none has
        let middle = scale(
            line.iter().fold([0.0; 3], |all, i| add(all, at(*i))),
            1.0 / line.len() as f64,
        );
        let middle = places.at(middle);
        facets.extend(sides(&whole).into_iter().map(|[a, b]| ([a, b, middle], *n, *flat)));
    }
    let at = |i: u32| places.all[i as usize];
    facets.retain(|(t, ..)| t[0] != t[1] && t[1] != t[2] && t[2] != t[0]);
    let (mut along, mut tips) = (HashMap::<[u32; 2], P3>::new(), HashMap::<u32, P3>::new());
    for (t, n, _) in &facets {
        for k in 0..3 {
            let (a, b, c) = (t[k], t[(k + 1) % 3], t[(k + 2) % 3]);
            let side = along.entry([a.min(b), a.max(b)]).or_default();
            *side = add(*side, *n);
            let (one, two) = (sub(at(b), at(a)), sub(at(c), at(a)));
            let angle = libm::atan2(long(cross(one, two)), dot(one, two));
            let tip = tips.entry(a).or_default();
            *tip = add(*tip, scale(*n, angle));
        }
    }
    let made = facets.into_iter().map(|(t, normal, flat)| Facet {
        flat,
        corners: t.map(at),
        normal,
        sides: std::array::from_fn(|k| {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            along[&[a.min(b), a.max(b)]]
        }),
        tips: t.map(|i| tips[&i]),
    });
    made.collect()
}

/// Gives places that are as good as the same one number.
struct Places {
    all: Vec<P3>,
    cells: HashMap<[i64; 3], Vec<u32>>,
    size: f64,
}

impl Places {
    fn new(size: f64) -> Places {
        Places {
            all: vec![],
            cells: HashMap::new(),
            size: size.max(1e-300),
        }
    }

    fn at(&mut self, p: P3) -> u32 {
        let cell = p.map(|x| (x / self.size).floor() as i64);
        for i in 0..27 {
            let beside = [cell[0] + i % 3 - 1, cell[1] + i / 3 % 3 - 1, cell[2] + i / 9 - 1];
            let here = self.cells.get(&beside).into_iter().flatten();
            for k in here {
                if long(sub(self.all[*k as usize], p)) <= self.size {
                    return *k;
                }
            }
        }
        let new = self.all.len() as u32;
        self.all.push(p);
        self.cells.entry(cell).or_default().push(new);
        new
    }
}
