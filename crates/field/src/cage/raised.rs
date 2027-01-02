// SPDX-License-Identifier: GPL-3.0-or-later
//! Faces of a cage pulled out of it or pushed in, whole or with a rim left around them. What is made are points and faces like all others.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::parted::Names;
use super::{Cage, CageFace, CagePoint, LEVEL, Parted, RaisedWall, unit_or_none};
use crate::vec3::{add, cross, dot, long, scale, sub};

type P3 = [f64; 3];
type P2 = [f64; 2];

/// Of the way to where the lines of a rim would cross, so much is taken at the most: every face keeps a size, and its name.
const NEARLY: f64 = 0.999;
/// Faces that turn less than this from one to the next are as good as one for where their common points go.
const ALIKE: f64 = 0.05;
/// A wall that leans no more than this is square to the face.
const FLUSH: f64 = 1e-7;
/// So often the way in is halved to find how far it can go.
const HALVES: usize = 24;

/// How faces are to go.
#[derive(Clone, Copy, Debug)]
pub struct Raise {
    /// How far out of the side that their points go round to the left on. Below 0 to the other one.
    pub far: f64,
    /// How wide a rim is left.
    pub inset: f64,
    /// Without a rim between those that meet, and with the corner between them filled. Faces in one plane always go so.
    pub together: bool,
}

/// Faces that go as one.
struct Group<'a> {
    faces: &'a [u32],
    /// For each face, which of `spots` each of its points is.
    around: Vec<Vec<usize>>,
    spots: Vec<Spot>,
    /// The sides with none of these faces on their other side: face, and the spots at their ends.
    border: Vec<(usize, [usize; 2])>,
    /// The way each face faces, long 1.
    out: Vec<P3>,
}

/// A point, for those of the faces that meet there one beside the other.
struct Spot {
    point: u32,
    at: P3,
    /// How far it goes into the faces for each meter of the rim's width.
    into: P3,
    is_border: bool,
}

impl Parted {
    /// How wide a rim these faces have room for, before its lines would cross.
    pub fn room(&self, faces: &[u32], together: bool) -> f64 {
        let groups = self.groups(faces, together);
        let all = groups.iter().map(|faces| self.group(faces).room());
        all.fold(f64::INFINITY, f64::min)
    }

    /// Takes the faces out or in. A rim stops before its lines would cross. None when one of them has no size, goes through a point twice,
    /// or would have to open a hole on the other side. What is left then is of no use.
    pub fn raise(&mut self, faces: &[u32], how: Raise) -> Option<()> {
        let inset = how.inset.min(self.room(faces, how.together));
        let mut next = self.next_id();
        let mut names = Names::of(&self.faces);
        let was = self.clone();
        // which way round its faces go, and so where the solid is
        let sign = if was.turns() < 0.0 { -1.0 } else { 1.0 };
        let goes_in = how.far * sign < 0.0;
        for faces in self.groups(faces, how.together) {
            let is_twice = |f: &u32| {
                let around = &self.faces[*f as usize].around;
                around.iter().collect::<HashSet<_>>().len() < around.len()
            };
            if faces.iter().any(is_twice) {
                return None;
            }
            let group = self.group(&faces);
            if group.out.contains(&[0.0; 3]) {
                return None;
            }
            // walls that can't get lower get a second one over them
            let mut doubled = HashSet::new();
            loop {
                let before = (self.clone(), next, names.clone());
                let how = Raise { inset, ..how };
                let into = goes_in.then_some(sign);
                let stuck = self.raise_group(&group, how, into, &doubled, (&mut next, &mut names))?;
                if stuck.is_empty() {
                    break;
                }
                doubled.extend(stuck);
                (*self, next, names) = before;
            }
        }
        let at = self.points.iter().flat_map(|p| p.at);
        let stands = at.into_iter().all(f64::is_finite) && (!goes_in || self.stays_solid(&was));
        stands.then_some(())
    }

    /// The same as [`Parted::raise`], and where that can't be the farthest that can. Says how much of the way it went.
    pub fn raise_most(&mut self, faces: &[u32], how: Raise) -> Option<f64> {
        let of = |share: f64| {
            let mut made = self.clone();
            let far = share * how.far;
            made.raise(faces, Raise { far, ..how }).map(|()| made)
        };
        if let Some(made) = of(1.0) {
            *self = made;
            return Some(1.0);
        }
        let (mut best, mut low, mut high) = (None, 0.0, 1.0);
        for _ in 0..HALVES {
            let middle = 0.5 * (low + high);
            match of(middle) {
                Some(made) => (best, low) = (Some(made), middle),
                None => high = middle,
            }
        }
        *self = best?;
        Some(low)
    }

    /// The place of a face that is nearest to another, and not right on its border unless the other one is on the face.
    pub fn nearest(&self, side: &str, to: P3) -> Option<P3> {
        let at = |i: u32| self.points[i as usize].at;
        let face = self.faces.iter().find(|f| *f.id == *side)?;
        let all = face.flats().iter().flat_map(|flat| super::triangles(flat, &at));
        let all = all.map(|t| t.map(at)).map(|t| (super::near(t, to).0, t));
        let (found, [a, b, c]) = all.min_by(|a, b| long(sub(a.0, to)).total_cmp(&long(sub(b.0, to))))?;
        if long(sub(found, to)) <= 1e-9 * super::size([a, b, c].into_iter()) {
            return Some(found);
        }
        let middle = scale(add(a, add(b, c)), 1.0 / 3.0);
        Some(add(found, scale(sub(middle, found), 0.1)))
    }

    /// Whether what was pushed in only took something away from it: it didn't come out on another side, and wasn't turned inside out.
    fn stays_solid(&self, was: &Parted) -> bool {
        let of = |one: &Parted| Cage::new(one.points.clone(), one.faces.clone());
        let volume = |one: &Cage| -> f64 {
            let of = |f: &super::Facet| long(super::area(&f.corners)) * dot(f.normal, f.corners[0]);
            one.surface.iter().map(of).sum()
        };
        // how much of the surface has the solid on the side that its face looks to: more was taken from there than there was
        let turned = |one: &Parted, made: &Cage| -> f64 {
            let at = |i: u32| one.points[i as usize].at;
            let sign = one.turns().signum();
            let of = |f: &super::Facet| {
                let way = super::way(&made.flats[f.flat as usize].around, &at);
                if dot(f.normal, way) * sign < 0.0 {
                    long(super::area(&f.corners))
                } else {
                    0.0
                }
            };
            made.surface.iter().map(of).sum()
        };
        let turns = self.turns() * was.turns();
        let (made, before) = (of(self), of(was));
        let (over, over_before) = (turned(self, &made), turned(was, &before));
        let (was, now) = (before, made);
        let (before, after) = (volume(&was).abs(), volume(&now).abs());
        let fine = 1e-9 * before.powf(2.0 / 3.0);
        let took_away = after < before && after > 1e-9 * before;
        turns > 0.0 && now.crossings.len() <= was.crossings.len() && took_away && over <= over_before + fine
    }

    /// Six times what it holds, below 0 where it is inside out.
    fn turns(&self) -> f64 {
        let at = |i: u32| self.points[i as usize].at;
        let first = self.points.first().map_or([0.0; 3], |p| p.at);
        let flats = self.faces.iter().flat_map(|f| f.flats());
        flats
            .map(|flat| dot(super::way(flat, &at), sub(at(flat[0]), first)))
            .sum()
    }

    fn out(&self, face: u32) -> P3 {
        unit_or_none(self.faces[face as usize].normal(&self.points)).unwrap_or_default()
    }

    /// The faces that go as one: all that meet, or those of them that are one plane.
    fn groups(&self, faces: &[u32], together: bool) -> Vec<Vec<u32>> {
        let mut left: Vec<u32> = vec![];
        for face in faces {
            if !left.contains(face) {
                left.push(*face);
            }
        }
        let mut all = vec![];
        while !left.is_empty() {
            let mut group = vec![left.remove(0)];
            let mut looked = 0;
            while looked < group.len() {
                let one = &self.faces[group[looked] as usize];
                let goes_with = |other: &u32| {
                    let other_face = &self.faces[*other as usize];
                    let meets = || one.edges().any(|[a, b]| other_face.edges().any(|e| e == [b, a]));
                    let level = || {
                        let (a, b) = (self.out(group[looked]), self.out(*other));
                        let flat = one.flats.is_empty() && other_face.flats.is_empty();
                        flat && dot(a, b) > 0.0 && long(cross(a, b)) <= LEVEL
                    };
                    (together || level()) && meets()
                };
                let (more, rest): (Vec<u32>, Vec<u32>) = left.iter().partition(|f| goes_with(f));
                group.extend(more);
                left = rest;
                looked += 1;
            }
            all.push(group);
        }
        all
    }

    fn group<'a>(&self, faces: &'a [u32]) -> Group<'a> {
        let at = |i: u32| self.points[i as usize].at;
        let all: Vec<Vec<u32>> = faces.iter().map(|f| self.faces[*f as usize].around.clone()).collect();
        let out: Vec<P3> = faces.iter().map(|f| self.out(*f)).collect();
        // which face has a side, from its first point to the next
        let mut has: HashMap<[u32; 2], usize> = HashMap::new();
        for (f, around) in all.iter().enumerate() {
            for (i, a) in around.iter().enumerate() {
                has.insert([*a, around[(i + 1) % around.len()]], f);
            }
        }
        // from a point of one face on to the next face round it, until a side has none there
        let mut spots: Vec<Spot> = vec![];
        let mut around: Vec<Vec<usize>> = all.iter().map(|a| vec![usize::MAX; a.len()]).collect();
        let place = |f: usize, p: u32| all[f].iter().position(|q| *q == p).expect("the face has it");
        let before = |f: usize, i: usize| all[f][(i + all[f].len() - 1) % all[f].len()];
        let after = |f: usize, i: usize| all[f][(i + 1) % all[f].len()];
        for f in 0..all.len() {
            for i in 0..all[f].len() {
                if around[f][i] != usize::MAX {
                    continue;
                }
                let p = all[f][i];
                // back to the first of them
                let (mut first, mut is_border) = (f, false);
                for _ in 0..all.len() {
                    let next = after(first, place(first, p));
                    match has.get(&[next, p]) {
                        None => {
                            is_border = true;
                            break;
                        }
                        Some(other) if *other == f => break,
                        Some(other) => first = *other,
                    }
                }
                let mut fan = vec![first];
                while let Some(other) = has.get(&[p, before(fan[fan.len() - 1], place(fan[fan.len() - 1], p))]) {
                    if fan.contains(other) {
                        break;
                    }
                    fan.push(*other);
                }
                let id = spots.len();
                fan.iter().for_each(|f| around[*f][place(*f, p)] = id);
                let into = match is_border {
                    false => [0.0; 3],
                    true => {
                        let last = fan[fan.len() - 1];
                        let (here, next) = (at(p), at(after(first, place(first, p))));
                        let prior = at(before(last, place(last, p)));
                        let inner = (fan.len() == 2).then(|| at(before(first, place(first, p))));
                        into(here, [prior, next], [out[last], out[first]], inner)
                    }
                };
                spots.push(Spot {
                    point: p,
                    at: at(p),
                    into,
                    is_border,
                });
            }
        }
        let mut border = vec![];
        for (f, own) in all.iter().enumerate() {
            for (i, a) in own.iter().enumerate() {
                let k = (i + 1) % own.len();
                if !has.contains_key(&[own[k], *a]) {
                    border.push((f, [around[f][i], around[f][k]]));
                }
            }
        }
        Group {
            faces,
            around,
            spots,
            border,
            out,
        }
    }

    /// Gives the faces beside them that can't just get lower, and need a second wall over them: then it has to be done again, with these
    /// among `doubled`. None when one leans, and ends before the faces do: nothing can be put over that.
    fn raise_group(
        &mut self,
        group: &Group,
        how: Raise,
        into: Option<f64>,
        doubled: &HashSet<u32>,
        (next, names): (&mut u64, &mut Names),
    ) -> Option<HashSet<u32>> {
        let (rim, far) = (how.inset.max(0.0), how.far);
        let old: Vec<CageFace> = group.faces.iter().map(|f| self.faces[*f as usize].clone()).collect();
        let folds: Vec<bool> = old.iter().map(|f| f.folds_out(&self.points).unwrap_or(true)).collect();
        let size = super::size(self.points.iter().map(|p| p.at));
        // the faces on the other side of each side, and the ways they face
        let mut beside: HashMap<[u32; 2], u32> = HashMap::new();
        for (i, face) in self.faces.iter().enumerate() {
            beside.extend(face.edges().map(|edge| (edge, i as u32)));
        }
        let point_of = |spot: usize| group.spots[spot].point;
        let other = |[a, b]: [usize; 2]| beside.get(&[point_of(b), point_of(a)]).copied();
        let others: Vec<Option<u32>> = group.border.iter().map(|(_, ends)| other(*ends)).collect();
        // on the way in, the walls that the faces would go along or through: they get lower, in place of a wall of no thickness
        let lowers = |i: usize| -> Option<P3> {
            let sign = into.filter(|_| rim == 0.0)?;
            let (f, ends) = group.border[i];
            let wall = &self.faces[others[i].filter(|other| !doubled.contains(other))? as usize];
            let n = self.out(others[i]?);
            let [a, b] = ends.map(|s| group.spots[s].at);
            let away = dot(n, cross(sub(b, a), group.out[f])) * sign > 0.0;
            (wall.flats.is_empty() && away && dot(n, group.out[f]) <= FLUSH).then_some(n)
        };
        let lowered: Vec<Option<P3>> = (0..group.border.len()).map(lowers).collect();
        // each of them once: the way it faced, whether it leans, and its outline
        let mut low: HashMap<u32, (P3, bool, Vec<P3>)> = HashMap::new();
        for (i, n) in lowered.iter().enumerate() {
            if let (Some(n), Some(other)) = (n, others[i]) {
                let line = || {
                    self.faces[other as usize]
                        .around
                        .iter()
                        .map(|p| self.points[*p as usize].at)
                };
                let (.., leans, _) = low.entry(other).or_insert_with(|| (*n, false, line().collect()));
                *leans |= dot(*n, group.out[group.border[i].0]) < -FLUSH;
            }
        }
        let sides_at = |s: usize| {
            let all = group.border.iter().zip(&lowered);
            all.filter(move |((_, ends), _)| ends.contains(&s)).map(|(_, low)| *low)
        };
        // where each of them goes
        let goes: Vec<P3> = (0..group.spots.len())
            .map(|s| {
                let mut asks: Vec<(P3, f64)> = vec![];
                for (f, around) in group.around.iter().enumerate() {
                    if around.contains(&s) {
                        asks.push((group.out[f], far));
                    }
                }
                asks.extend(sides_at(s).flatten().map(|n| (n, 0.0)));
                if sides_at(s).any(|low| low.is_some()) {
                    // along one wall, and straight down over the other
                    let straight = group.border.iter().zip(&lowered);
                    let straight = straight.filter(|((_, ends), low)| low.is_none() && ends.contains(&s));
                    asks.extend(straight.filter_map(|((f, [a, b]), _)| {
                        let along = sub(group.spots[*b].at, group.spots[*a].at);
                        Some((unit_or_none(cross(along, group.out[*f]))?, 0.0))
                    }));
                }
                meets(&asks)
            })
            .collect();
        // a point can't stay in two walls that part below it
        let fine = 1e-9 * size;
        if (0..goes.len()).any(|s| sides_at(s).flatten().any(|n| dot(n, goes[s]).abs() > fine)) {
            return None;
        }
        // a point of it goes itself when nothing stays behind there, else a new one does
        let slides: Vec<bool> = (0..group.spots.len())
            .map(|s| {
                let spot = &group.spots[s];
                if spot.is_border && !sides_at(s).all(|low| low.is_some()) {
                    return false;
                }
                // and no other face is bent by it
                let all = self.faces.iter().enumerate();
                let mut all =
                    all.filter(|(i, f)| !group.faces.contains(&(*i as u32)) && f.around.contains(&spot.point));
                all.all(|(i, f)| f.flats.is_empty() && dot(self.out(i as u32), goes[s]).abs() <= fine)
            })
            .collect();
        let rims: Vec<P3> = (0..group.spots.len())
            .map(|s| group.place(s, rim, &old, &self.points))
            .collect();
        let ends: Vec<P3> = rims.iter().zip(&goes).map(|(at, by)| add(*at, *by)).collect();
        // the line that the rim ends at, and the one around the faces where they are in the end
        let mut ring: Vec<u32> = vec![0; group.spots.len()];
        let mut last: Vec<u32> = vec![0; group.spots.len()];
        for (s, spot) in group.spots.iter().enumerate() {
            ring[s] = spot.point;
            if !spot.is_border || slides[s] {
                self.points[spot.point as usize].at = ends[s];
                last[s] = spot.point;
                continue;
            }
            if rim > 0.0 {
                ring[s] = self.point(rims[s], next);
            }
            last[s] = if far == 0.0 { ring[s] } else { self.point(ends[s], next) };
        }
        let mut new: Vec<CageFace> = vec![];
        let mut put = |id: Arc<str>, around: Vec<u32>, points: &[CagePoint], out: bool| {
            let mut made = CageFace {
                id,
                around,
                flats: vec![],
            };
            made.fold(points, out);
            let way = made.normal(points);
            new.push(made);
            way
        };
        for (i, (f, [a, b])) in group.border.iter().enumerate() {
            let id = &old[*f].id;
            if rim > 0.0 {
                let name = names.after(id);
                self.came.push((name.clone(), id.clone()));
                let around = vec![point_of(*a), point_of(*b), ring[*b], ring[*a]];
                put(name, around, &self.points, folds[*f]);
            }
            if far == 0.0 || [a, b].iter().all(|s| slides[**s]) {
                continue;
            }
            let other = others[i];
            if let Some(other) = other.filter(|_| lowered[i].is_some()) {
                // its line goes round by where the face is now
                let around = &mut self.faces[other as usize].around;
                let at = around
                    .iter()
                    .position(|p| *p == point_of(*b))
                    .expect("it has this side");
                let more = [*b, *a].into_iter().filter(|s| !slides[*s]).map(|s| last[s]);
                around.splice(at + 1..at + 1, more);
                continue;
            }
            let name = names.after(id);
            let mut around = vec![ring[*a], ring[*b], last[*b], last[*a]];
            around.dedup();
            if around.first() == around.last() {
                around.pop();
            }
            let wall = put(name.clone(), around, &self.points, true);
            if let Some(other) = other.filter(|_| rim == 0.0) {
                let wall = unit_or_none(wall).unwrap_or_default();
                let level = dot(wall, self.out(other)) > 0.0 && long(cross(wall, self.out(other))) <= LEVEL;
                let beside = self.faces[other as usize].id.clone();
                self.walls.push(RaisedWall {
                    of: id.clone(),
                    beside,
                    wall: name,
                    level,
                });
            }
        }
        self.faces.extend(new);
        for (i, f) in group.faces.iter().enumerate() {
            let around: Vec<u32> = group.around[i].iter().map(|s| last[*s]).collect();
            let first = goes[group.around[i][0]];
            let as_it_was = rim == 0.0 && group.around[i].iter().all(|s| goes[*s] == first);
            let face = &mut self.faces[*f as usize];
            if as_it_was {
                let now: HashMap<u32, u32> = face.around.iter().copied().zip(around.iter().copied()).collect();
                face.flats.iter_mut().flatten().for_each(|p| *p = now[p]);
                face.around = around;
            } else {
                face.around = around;
                face.fold(&self.points, folds[i]);
            }
        }
        self.without_spikes(low.keys().copied().collect());
        let mut stuck = HashSet::new();
        for (wall, (out, leans, was)) in low {
            let now = self.faces[wall as usize].around.iter();
            let now = over(out, was[0], now.map(|p| self.points[*p as usize].at));
            let was = over(out, was[0], was.iter().copied());
            if leans && !is_within(&now, &was, fine) {
                return None;
            }
            if crosses(&now) {
                stuck.insert(wall);
            }
        }
        Some(stuck)
    }

    /// Where the outline of a face runs along an edge and back on it, the nearer end is put into that edge, for the face on its other side,
    /// and the outline goes on from there.
    fn without_spikes(&mut self, mut faces: Vec<u32>) {
        let fine = 8.0 * super::FINE * super::size(self.points.iter().map(|p| p.at));
        faces.sort_unstable();
        for face in faces {
            loop {
                let around = &self.faces[face as usize].around;
                let n = around.len();
                if n < 4 {
                    break;
                }
                let at = |i: u32| self.points[i as usize].at;
                let spike = (0..n).find_map(|i| {
                    let [a, tip, b] = [0, 1, 2].map(|k| around[(i + k) % n]);
                    let (one, two) = (sub(at(a), at(tip)), sub(at(b), at(tip)));
                    let (near, far) = if long(one) < long(two) { (a, b) } else { (b, a) };
                    let same = (long(one) - long(two)).abs() <= fine;
                    let goes_back = dot(one, two) > 0.0 && super::off_line(at(near), [at(tip), at(far)]) <= fine;
                    (a == b || goes_back && !same).then_some((i, tip, near, far))
                });
                let Some((i, tip, near, far)) = spike else { break };
                if near == far {
                    // there and back over the same edge
                    let mut around = around.clone();
                    around.rotate_left(i);
                    around.drain(1..3);
                    self.faces[face as usize].around = around;
                } else {
                    self.on_edges(&HashMap::from([([tip, far], vec![near])]));
                }
            }
        }
    }
}

/// Places as they are seen from straight over a plane.
fn over(out: P3, first: P3, all: impl Iterator<Item = P3>) -> Vec<P2> {
    let side = (0..3).map(|k| std::array::from_fn(|i| f64::from(u8::from(i == k))));
    let side: P3 = side
        .min_by(|a, b| dot(*a, out).abs().total_cmp(&dot(*b, out).abs()))
        .expect("there are three");
    let x = unit_or_none(cross(side, out)).unwrap_or_default();
    let y = cross(out, x);
    all.map(|p| sub(p, first)).map(|p| [dot(p, x), dot(p, y)]).collect()
}

/// Whether an outline crosses itself.
fn crosses(line: &[P2]) -> bool {
    let n = line.len();
    (0..n).any(|i| {
        let (a, b) = (line[i], line[(i + 1) % n]);
        (i + 2..n).any(|k| (k + 1) % n != i && meet([a, b], [line[k], line[(k + 1) % n]]))
    })
}

/// The shortest way that goes as far as each of these asks, out of its face. Of those that are nearly alike the first counts.
fn meets(asks: &[(P3, f64)]) -> P3 {
    let (mut by, mut ways): (P3, Vec<P3>) = ([0.0; 3], vec![]);
    for (out, far) in asks {
        let free = ways
            .iter()
            .fold(*out, |left, way| sub(left, scale(*way, dot(left, *way))));
        let much = long(free);
        if much > ALIKE {
            let way = scale(free, 1.0 / much);
            by = add(by, scale(way, (far - dot(*out, by)) / much));
            ways.push(way);
        }
    }
    by
}

/// How far a corner goes into its faces for each meter that the sides before and after it do. `inner` is the other end of the one side
/// that goes on into them there.
fn into(here: P3, [prior, next]: [P3; 2], [last, first]: [P3; 2], inner: Option<P3>) -> P3 {
    let ways = [(sub(here, prior), last), (sub(next, here), first)];
    let ways = ways.map(|(way, out)| unit_or_none(cross(out, way)));
    let [Some(before), Some(after)] = ways else {
        return [0.0; 3];
    };
    let ways = [before, after];
    let level = dot(last, first) > 0.0 && long(cross(last, first)) <= LEVEL;
    if let Some(along) = inner.filter(|_| !level).and_then(|p| unit_or_none(sub(p, here))) {
        // along that side, until both rims are as wide at least
        let slow = ways.iter().map(|way| dot(*way, along)).fold(f64::INFINITY, f64::min);
        return scale(along, 1.0 / slow.max(0.02));
    }
    let much = 1.0 + dot(ways[0], ways[1]);
    scale(add(ways[0], ways[1]), 1.0 / much.max(1e-6))
}

impl Group<'_> {
    /// The places of a face with so wide a rim, seen from straight over it.
    fn seen(&self, f: usize, rim: f64) -> Vec<P2> {
        let first = self.spots[self.around[f][0]].at;
        let all = self.around[f].iter().map(|s| &self.spots[*s]);
        over(self.out[f], first, all.map(|spot| add(spot.at, scale(spot.into, rim))))
    }

    fn room(&self) -> f64 {
        let all = (0..self.faces.len()).map(|f| {
            let (was, then) = (self.seen(f, 0.0), self.seen(f, 1.0));
            let n = was.len();
            let side = |line: &[P2], i: usize| less(line[(i + 1) % n], line[i]);
            // a side gets shorter evenly, until nothing is left of it
            let gone = (0..n).map(|i| {
                let (a, b) = (side(&was, i), side(&then, i));
                let (long, shorter) = (a[0] * a[0] + a[1] * a[1], a[0] * (a[0] - b[0]) + a[1] * (a[1] - b[1]));
                if shorter > 0.0 { long / shorter } else { f64::INFINITY }
            });
            let most = gone.fold(f64::INFINITY, f64::min);
            let fits = |rim: f64| !crosses(&self.seen(f, rim));
            if most.is_infinite() || fits(NEARLY * most) {
                return NEARLY * most;
            }
            let (mut low, mut high) = (0.0, most);
            for _ in 0..HALVES {
                let middle = 0.5 * (low + high);
                *(if fits(middle) { &mut low } else { &mut high }) = middle;
            }
            NEARLY * low
        });
        all.fold(f64::INFINITY, f64::min)
    }

    /// Where a point is on the line that a rim ends at: on the piece that lies there, of a face that is folded.
    fn place(&self, s: usize, rim: f64, old: &[CageFace], points: &[CagePoint]) -> P3 {
        let spot = &self.spots[s];
        if rim == 0.0 || !spot.is_border {
            return spot.at;
        }
        let at = add(spot.at, scale(spot.into, rim));
        let own = (0..old.len()).filter(|f| self.around[*f].contains(&s));
        let folded: Vec<usize> = own.filter(|f| !old[*f].flats.is_empty()).collect();
        let [f] = folded[..] else { return at };
        let (out, place) = (self.out[f], |i: u32| points[i as usize].at);
        let mut best: Option<(f64, P3)> = None;
        for t in old[f].flats.iter().flat_map(|flat| super::triangles(flat, &place)) {
            let [a, b, c] = t.map(place);
            let n = cross(sub(b, a), sub(c, a));
            if dot(n, out) <= 1e-9 * long(n) {
                continue;
            }
            // how far outside of it, as it is seen from over the face
            let sides = [(a, b), (b, c), (c, a)];
            let past = sides.iter().map(|(a, b)| {
                let way = unit_or_none(cross(sub(*b, *a), out)).unwrap_or_default();
                dot(way, sub(at, *a))
            });
            let past = past.fold(f64::NEG_INFINITY, f64::max).max(0.0);
            if best.is_none_or(|(least, _)| past < least) {
                best = Some((past, add(at, scale(out, dot(n, sub(a, at)) / dot(n, out)))));
            }
        }
        best.map_or(at, |(_, at)| at)
    }
}

/// Whether an outline goes nowhere out of another one, but for `fine`.
fn is_within(line: &[P2], other: &[P2], fine: f64) -> bool {
    let sides =
        |line: &[P2]| -> Vec<[P2; 2]> { (0..line.len()).map(|i| [line[i], line[(i + 1) % line.len()]]).collect() };
    let (own, border) = (sides(line), sides(other));
    let is_on = |p: P2, [a, b]: [P2; 2]| {
        let (to, from) = (less(b, a), less(p, a));
        let far = to[0] * to[0] + to[1] * to[1];
        let along = (to[0] * from[0] + to[1] * from[1]) / far.max(f64::MIN_POSITIVE);
        let along = along.clamp(0.0, 1.0);
        (from[0] - along * to[0]).hypot(from[1] - along * to[1]) <= fine
    };
    let is_in = |p: P2| {
        let past = |[a, b]: &[P2; 2]| {
            (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
        };
        border.iter().any(|side| is_on(p, *side)) || border.iter().filter(|side| past(side)).count() % 2 == 1
    };
    // the middles too: a side can go from corner to corner outside
    let middle = |[a, b]: [P2; 2]| [0.5 * (a[0] + b[0]), 0.5 * (a[1] + b[1])];
    let crosses = |side: &[P2; 2]| {
        let ends_on = |one: [P2; 2], two: [P2; 2]| one.iter().any(|p| is_on(*p, two));
        border
            .iter()
            .any(|other| meet(*side, *other) && !ends_on(*side, *other) && !ends_on(*other, *side))
    };
    own.iter()
        .all(|side| is_in(side[0]) && is_in(middle(*side)) && !crosses(side))
}

fn less(a: P2, b: P2) -> P2 {
    [a[0] - b[0], a[1] - b[1]]
}

/// Whether two lines cross.
fn meet([a, b]: [P2; 2], [c, d]: [P2; 2]) -> bool {
    let side = |p: P2, q: P2, r: P2| {
        let (one, two) = (less(q, p), less(r, p));
        one[0] * two[1] - one[1] * two[0]
    };
    side(a, b, c) * side(a, b, d) < 0.0 && side(c, d, a) * side(c, d, b) < 0.0
}
