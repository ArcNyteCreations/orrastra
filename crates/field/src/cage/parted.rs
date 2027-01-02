// SPDX-License-Identifier: GPL-3.0-or-later
//! New edges in the faces of a cage, which change nothing of its form.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::{CageFace, CagePoint, off_line, triangles};
use crate::vec3::{add, long, scale, sub};

/// A cage with new points and faces.
#[derive(Clone, Debug)]
pub struct Parted {
    pub points: Vec<CagePoint>,
    pub faces: Vec<CageFace>,
    /// Each new face, and the one it was a part of.
    pub came: Vec<(Arc<str>, Arc<str>)>,
    /// The walls that came up around faces that were pulled out.
    pub walls: Vec<RaisedWall>,
}

/// A wall between a face that was pulled out or pushed in, and the one that was beside it before.
#[derive(Clone, Debug)]
pub struct RaisedWall {
    pub of: Arc<str>,
    pub beside: Arc<str>,
    pub wall: Arc<str>,
    /// It is one plane with the one beside it.
    pub level: bool,
}

impl Parted {
    pub fn new(points: Vec<CagePoint>, faces: Vec<CageFace>) -> Parted {
        Parted {
            points,
            faces,
            came: vec![],
            walls: vec![],
        }
    }

    /// The names that can stand now for one of the faces that say together where a part is: of `sides` the one at `i`.
    pub fn instead(&self, sides: &[&str], i: usize) -> Vec<Arc<str>> {
        let side = sides[i];
        let walls = || self.walls.iter().filter(|w| *w.beside == *side);
        // where a face met another, a wall meets it now
        let met: Vec<_> = walls().filter(|w| sides.contains(&&*w.of)).collect();
        if !met.is_empty() {
            return met.iter().map(|w| w.wall.clone()).collect();
        }
        let more = walls().filter(|w| w.level && sides.len() > 1);
        let pieces = self.came.iter().filter(|(_, of)| **of == *side);
        let all = pieces.map(|(new, _)| new).chain(more.map(|w| &w.wall)).cloned();
        std::iter::once(side.into()).chain(all).collect()
    }

    /// A new point, with an id that none has.
    pub(super) fn point(&mut self, at: [f64; 3], next: &mut u64) -> u32 {
        self.points.push(CagePoint {
            id: next.to_string().into(),
            at,
        });
        *next += 1;
        self.points.len() as u32 - 1
    }

    /// The number after the highest one that a point has for its id.
    pub(super) fn next_id(&self) -> u64 {
        let all = self.points.iter().filter_map(|p| p.id.parse::<u64>().ok());
        all.max().map_or(0, |most| most.saturating_add(1))
    }

    /// Points put on an edge are in all faces along it, and in their flat pieces.
    pub(super) fn on_edges(&mut self, new: &HashMap<[u32; 2], Vec<u32>>) {
        let with = |around: &[u32]| -> Vec<u32> {
            let mut all = vec![];
            for (i, a) in around.iter().enumerate() {
                all.push(*a);
                let b = around[(i + 1) % around.len()];
                if let Some(new) = new.get(&[*a, b]) {
                    all.extend(new);
                } else if let Some(new) = new.get(&[b, *a]) {
                    all.extend(new.iter().rev());
                }
            }
            all
        };
        for face in &mut self.faces {
            face.around = with(&face.around);
            face.flats.iter_mut().for_each(|flat| *flat = with(flat));
        }
    }

    /// In place of a face these, each by its points. The one with its first point keeps the name, and is the first of them.
    fn in_pieces(&mut self, face: usize, mut pieces: Vec<Vec<u32>>, names: &mut Names) {
        let old = self.faces[face].clone();
        let out = old.folds_out(&self.points).unwrap_or(true);
        if let Some(first) = pieces.iter().position(|p| p.contains(&old.around[0])) {
            pieces.rotate_left(first);
        }
        for (i, around) in pieces.into_iter().enumerate() {
            let id = if i == 0 { old.id.clone() } else { names.after(&old.id) };
            let mut made = CageFace {
                id: id.clone(),
                around,
                flats: vec![],
            };
            made.fold(&self.points, out);
            if i == 0 {
                self.faces[face] = made;
            } else {
                self.came.push((id, old.id.clone()));
                self.faces.push(made);
            }
        }
    }
}

/// The names that faces have.
#[derive(Clone)]
pub(super) struct Names {
    all: HashSet<Arc<str>>,
    next: HashMap<Arc<str>, u32>,
}

impl Names {
    pub(super) fn of(faces: &[CageFace]) -> Names {
        Names {
            all: faces.iter().map(|f| f.id.clone()).collect(),
            next: HashMap::new(),
        }
    }

    /// One for a piece of this face: `+x~1` of `+x`, and of that one `+x~2`.
    pub(super) fn after(&mut self, id: &str) -> Arc<str> {
        let first: Arc<str> = id.split('~').next().unwrap_or(id).into();
        let next = self.next.entry(first.clone()).or_insert(1);
        loop {
            let name: Arc<str> = format!("{first}~{next}").into();
            *next += 1;
            if self.all.insert(name.clone()) {
                return name;
            }
        }
    }
}

/// The edges that face each other across faces of four corners, one after the other.
#[derive(Clone, Debug, PartialEq)]
pub struct Belt {
    /// Each from the same side of the belt to the other.
    pub edges: Vec<[u32; 2]>,
    /// The faces from each edge to the next. Of a closed belt the last one leads to the first edge.
    pub faces: Vec<u32>,
    pub closed: bool,
}

impl Belt {
    /// The one an edge is in. None when there is no such edge.
    pub fn of(faces: &[CageFace], edge: [u32; 2]) -> Option<Belt> {
        let mut beside: HashMap<[u32; 2], u32> = HashMap::new();
        for (i, face) in faces.iter().enumerate() {
            for edge in face.edges() {
                beside.entry(edge).or_insert(i as u32);
            }
        }
        let [a, b] = edge;
        if a == b || !beside.contains_key(&[a, b]) || !beside.contains_key(&[b, a]) {
            return None;
        }
        let mut been = HashSet::new();
        // over the face on the left of each, whose edge on the other side goes the same way
        let mut walk = |from: [u32; 2]| {
            let (mut edges, mut over, mut now) = (vec![], vec![], from);
            loop {
                let Some(face) = beside.get(&now) else {
                    return (edges, over, false);
                };
                let around = &faces[*face as usize].around;
                if around.len() != 4 || !been.insert(*face) {
                    return (edges, over, false);
                }
                let at = (0..4).find(|i| [around[*i], around[(i + 1) % 4]] == now).unwrap_or(0);
                over.push(*face);
                now = [around[(at + 3) % 4], around[(at + 2) % 4]];
                if now == from {
                    return (edges, over, true);
                }
                edges.push(now);
            }
        };
        let (ahead, over, closed) = walk([a, b]);
        let (mut edges, mut all) = (vec![[a, b]], over);
        edges.extend(ahead);
        if !closed {
            let (back, over, _) = walk([b, a]);
            let back = back.into_iter().rev().map(|[a, b]| [b, a]);
            edges = back.chain(edges).collect();
            all = over.into_iter().rev().chain(all).collect();
        }
        Some(Belt {
            edges,
            faces: all,
            closed,
        })
    }
}

impl Parted {
    /// Cuts through all faces of a belt. `shares` says for each of its edges where along it, from 0 to 1, as many for each. Gives the new edges.
    pub fn loops(&mut self, belt: &Belt, shares: &[Vec<f64>]) -> Vec<[u32; 2]> {
        let mut next = self.next_id();
        let (mut new, mut lines) = (HashMap::new(), vec![]);
        for (edge, shares) in belt.edges.iter().zip(shares) {
            let [a, b] = edge.map(|i| self.points[i as usize].at);
            let on = shares.iter().map(|share| add(a, scale(sub(b, a), *share)));
            let on: Vec<u32> = on.map(|at| self.point(at, &mut next)).collect();
            lines.push([&[edge[0]], &on[..], &[edge[1]]].concat());
            new.insert(*edge, on);
        }
        let mut names = Names::of(&self.faces);
        let mut made = vec![];
        for (i, face) in belt.faces.iter().enumerate() {
            let (one, two) = (&lines[i], &lines[(i + 1) % lines.len()]);
            made.extend((1..one.len() - 1).map(|k| [one[k], two[k]]));
            let pieces = (1..one.len()).map(|k| vec![one[k - 1], one[k], two[k], two[k - 1]]);
            self.in_pieces(*face as usize, pieces.collect(), &mut names);
        }
        self.on_edges(&new);
        made
    }
}

impl Parted {
    /// Where faces of these names have a place in common: a face itself, the edge of two, the point of three. How far the nearest such
    /// place is from `near`, and the middle of what is there.
    pub fn place(&self, sides: &[&str], near: [f64; 3]) -> Option<(f64, [f64; 3])> {
        let of: Option<Vec<&CageFace>> = sides.iter().map(|s| self.faces.iter().find(|f| *f.id == **s)).collect();
        let (first, others) = of.as_deref()?.split_first()?;
        let at = |i: u32| self.points[i as usize].at;
        let common = |i: &u32| others.iter().all(|f| f.around.contains(i));
        let far = |p: [f64; 3]| long(sub(p, near));
        if others.is_empty() {
            let all = first.flats().iter().flat_map(|flat| triangles(flat, &at));
            let all: Vec<[[f64; 3]; 3]> = all.map(|t| t.map(at)).collect();
            let off = |t: &[[f64; 3]; 3]| far(super::near(*t, near).0);
            let size = |t: &[[f64; 3]; 3]| long(super::area(t));
            let largest = all.iter().max_by(|a, b| size(a).total_cmp(&size(b)))?;
            let middle = scale(add(largest[0], add(largest[1], largest[2])), 1.0 / 3.0);
            return Some((all.iter().map(off).fold(f64::INFINITY, f64::min), middle));
        }
        if others.len() > 1 {
            let all = first.around.iter().copied().filter(common).map(|i| (far(at(i)), at(i)));
            return all.min_by(|a, b| a.0.total_cmp(&b.0));
        }
        let all = first.edges().filter(|edge| edge.iter().all(common));
        let all = all.map(|edge| edge.map(at)).map(|[a, b]| {
            let middle = scale(add(a, b), 0.5);
            (off_line(near, [a, b]), middle)
        });
        all.min_by(|a, b| a.0.total_cmp(&b.0))
    }
}
