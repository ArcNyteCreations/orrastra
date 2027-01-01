// SPDX-License-Identifier: GPL-3.0-or-later
//! What is likely wrong with a mesh. It goes by which points faces share, so two points in one place are two.

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use orrastra_geometry::Held;
use orrastra_jobs::Job;
use orrastra_scene::{V3, minus};

use super::{Checked, Fault, FaultKind, LINES, around, middle};
use crate::picks::{cross, dot, long};

/// Which of many things hang together.
struct Together(Vec<u32>);

impl Together {
    fn new(many: usize) -> Together {
        Together((0..many as u32).collect())
    }

    fn of(&mut self, mut i: usize) -> usize {
        while self.0[i] as usize != i {
            self.0[i] = self.0[self.0[i] as usize];
            i = self.0[i] as usize;
        }
        i
    }

    fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.of(a), self.of(b));
        self.0[a.max(b)] = a.min(b) as u32;
    }
}

pub fn faults(held: &Held, shape: &Checked, job: &Job) -> Result<Vec<Fault>> {
    let at = |p: usize| shape.place.point(held.place[p]);
    let edges = held.edges();
    job.check()?;
    // the faces on each edge, as the sides they have there
    let mut sides: Vec<[usize; 2]> = edges
        .sides
        .iter()
        .copied()
        .filter(|[_, face]| held.closed[*face])
        .collect();
    // for each of them, whether the face goes from the first point of the edge to the second
    let mut along: Vec<bool> = vec![];
    for face in (0..held.faces()).filter(|f| held.closed[*f]) {
        along.extend(held.sides(face).map(|[a, b]| a <= b));
    }
    let mut order: Vec<usize> = (0..sides.len()).collect();
    order.sort_by_key(|i| sides[*i][0]);
    sides = order.iter().map(|i| sides[*i]).collect();
    along = order.into_iter().map(|i| along[i]).collect();
    job.check()?;

    let line = |edge: usize| edges.ends[edge].map(at);
    let one = |kind, lines: Vec<[V3; 2]>, places: &mut dyn Iterator<Item = V3>, many| {
        let bounds = around(places, 0.0);
        let bounds = around(bounds, 0.15 * long(minus(bounds[1], bounds[0])));
        Fault {
            kind,
            objects: vec![shape.object.clone()],
            parts: vec![],
            size: None,
            many,
            at: middle(bounds),
            bounds,
            lines: lines.into_iter().take(LINES).collect(),
        }
    };
    let mut found = vec![];
    let (mut open, mut shared) = (vec![], vec![]);
    let mut pieces = Together::new(held.faces());
    // faces beside each other, and whether they look the same way
    let mut beside: Vec<[u32; 2]> = vec![];
    let mut against: Vec<bool> = vec![];
    let mut from = 0;
    while from < sides.len() {
        let edge = sides[from][0];
        let many = sides[from..].iter().take_while(|s| s[0] == edge).count();
        match many {
            1 => open.push(edge),
            2 => {
                beside.push([sides[from][1] as u32, sides[from + 1][1] as u32]);
                against.push(along[from] == along[from + 1]);
            }
            _ => shared.push(edge),
        }
        for k in 1..many {
            pieces.join(sides[from][1], sides[from + k][1]);
        }
        from += many;
    }
    job.check()?;
    for (kind, all) in [(FaultKind::Hole, &open), (FaultKind::ManyFaces, &shared)] {
        for group in groups(all, |edge| edges.ends[*edge]) {
            let lines: Vec<_> = group.iter().map(|e| line(**e)).collect();
            let places = lines.clone();
            found.push(one(kind, lines, &mut places.into_iter().flatten(), group.len()));
        }
    }
    job.check()?;

    // which faces look the other way than the first one of their piece
    let turned = turned(held.faces(), &beside, &against);
    let origin = held.place.first().copied().unwrap_or_default();
    // of each piece: how much of its surface looks one way and the other, what it holds, whether it is closed
    let mut all: HashMap<usize, Side> = HashMap::new();
    let mut size = 0.0f64;
    for face in (0..held.faces()).filter(|f| held.closed[*f]) {
        let normal = held.normal(face);
        let side = all.entry(pieces.of(face)).or_default();
        side.faces.push(face);
        side.area[usize::from(turned[face])] += long(normal);
        let sign = if turned[face] { -1.0 } else { 1.0 };
        held.triangles(face, &mut |corners| {
            let [a, b, c] = corners.map(|c| minus(held.place[held.point[c]], origin));
            side.volume += sign * dot(a, cross(b, c));
        });
        size = held
            .points(face)
            .iter()
            .fold(size, |s, p| s.max(long(minus(held.place[*p], origin))));
    }
    let is_open: Vec<bool> = {
        let mut is_open = vec![false; held.faces()];
        for side in &sides {
            if open.binary_search(&side[0]).is_ok() || shared.binary_search(&side[0]).is_ok() {
                is_open[pieces.of(side[1])] = true;
            }
        }
        is_open
    };
    job.check()?;
    let border = |faces: &[usize]| -> Vec<[V3; 2]> {
        let all = faces.iter().flat_map(|f| held.sides(*f).collect::<Vec<_>>());
        all.take(LINES).map(|ends| ends.map(at)).collect()
    };
    let corners = |faces: &[usize]| -> Vec<V3> {
        let all = faces.iter().flat_map(|f| held.points(*f).to_vec());
        all.map(at).collect()
    };
    let (mut wrong, mut rooms) = (vec![], HashSet::new());
    let boxes: HashMap<usize, [V3; 2]> = all
        .iter()
        .map(|(first, side)| (*first, around(corners(&side.faces), 0.0)))
        .collect();
    // the closed ones, the biggest first: only a bigger box can hold another one
    let big = |b: &[V3; 2]| (0..3).map(|k| b[1][k] - b[0][k]).sum::<f64>();
    let mut closed: Vec<&[V3; 2]> = boxes
        .iter()
        .filter(|(one, _)| !is_open[**one])
        .map(|(_, b)| b)
        .collect();
    closed.sort_by(|a, b| big(b).total_cmp(&big(a)));
    for (first, side) in &all {
        job.check()?;
        // the wall of a room inside another piece looks into that room
        let own = boxes[first];
        let is_inside = |b: &[V3; 2]| (0..3).all(|k| b[0][k] < own[0][k] && own[1][k] < b[1][k]);
        let is_room = || closed.iter().take_while(|b| big(b) > big(&own)).any(|b| is_inside(b));
        // a closed piece looks outward; of an open one more of it is right than wrong
        let wrong_way = if is_open[*first] {
            side.area[1] > side.area[0]
        } else {
            let looks_in = side.volume < 0.0;
            let is_room = looks_in && is_room();
            if is_room {
                rooms.insert(*first);
            }
            looks_in && !is_room
        };
        wrong.extend(side.faces.iter().copied().filter(|f| turned[*f] != wrong_way));
    }
    wrong.sort_unstable();
    for group in groups(&wrong, |face| held.points(*face).to_vec()) {
        let group: Vec<usize> = group.into_iter().copied().collect();
        let places = corners(&group);
        found.push(one(
            FaultKind::Flipped,
            border(&group),
            &mut places.into_iter(),
            group.len(),
        ));
    }
    for face in (0..held.faces()).filter(|f| held.closed[*f]) {
        // twice the area, beside the smallest that numbers of this size can tell
        if long(held.normal(face)) <= 1e-13 * size * size {
            let places = corners(&[face]);
            found.push(one(FaultKind::NoArea, border(&[face]), &mut places.into_iter(), 1));
        }
    }
    // pieces that share only a point hang together too
    let mut touch = Together::new(held.place.len());
    for face in 0..held.faces() {
        let points = held.points(face);
        for p in points {
            touch.join(points[0], *p);
        }
    }
    let mut loose: HashMap<usize, Vec<usize>> = HashMap::new();
    for face in (0..held.faces()).filter(|f| held.closed[*f]) {
        if let Some(p) = held.points(face).first() {
            loose.entry(touch.of(*p)).or_default().push(face);
        }
    }
    let mut loose: Vec<Fault> = loose
        .into_values()
        .map(|faces| {
            let places = corners(&faces);
            let is_room = faces.iter().all(|f| rooms.contains(&pieces.of(*f)));
            let kind = if is_room { FaultKind::Room } else { FaultKind::Loose };
            let mut fault = one(kind, border(&faces), &mut places.into_iter(), faces.len());
            fault.size = Some(long(minus(fault.bounds[1], fault.bounds[0])) / 1.3);
            fault
        })
        .collect();
    loose.sort_by(|a, b| b.size.partial_cmp(&a.size).unwrap_or(std::cmp::Ordering::Equal));
    found.extend(loose.into_iter().skip(1));
    Ok(found)
}

/// Faces that hang together along edges.
#[derive(Default)]
struct Side {
    faces: Vec<usize>,
    area: [f64; 2],
    volume: f64,
}

/// Those that hang together by the points they have.
fn groups<P: IntoIterator<Item = usize>>(all: &[usize], points: impl Fn(&usize) -> P) -> Vec<Vec<&usize>> {
    let mut first: HashMap<usize, usize> = HashMap::new();
    let mut together = Together::new(all.len());
    for (i, one) in all.iter().enumerate() {
        for p in points(one) {
            let other = *first.entry(p).or_insert(i);
            together.join(i, other);
        }
    }
    let mut groups: HashMap<usize, Vec<&usize>> = HashMap::new();
    for (i, one) in all.iter().enumerate() {
        groups.entry(together.of(i)).or_default().push(one);
    }
    let mut groups: Vec<_> = groups.into_iter().collect();
    groups.sort_unstable_by_key(|g| g.0);
    groups.into_iter().map(|g| g.1).collect()
}

/// Goes from face to face, and tells which look the other way than the first of theirs. `against`: these two don't agree.
fn turned(faces: usize, beside: &[[u32; 2]], against: &[bool]) -> Vec<bool> {
    let mut start = vec![0u32; faces + 1];
    for f in beside.iter().flatten() {
        start[*f as usize + 1] += 1;
    }
    for i in 0..faces {
        start[i + 1] += start[i];
    }
    let mut next = start.clone();
    let mut around = vec![(0u32, false); beside.len() * 2];
    for ([a, b], against) in beside.iter().zip(against) {
        for (from, to) in [(a, b), (b, a)] {
            around[next[*from as usize] as usize] = (*to, *against);
            next[*from as usize] += 1;
        }
    }
    let mut turned: Vec<Option<bool>> = vec![None; faces];
    for first in 0..faces {
        if turned[first].is_some() {
            continue;
        }
        turned[first] = Some(false);
        let mut todo = vec![(first, false)];
        while let Some((face, own)) = todo.pop() {
            for (other, against) in &around[start[face] as usize..start[face + 1] as usize] {
                let other = *other as usize;
                if turned[other].is_none() {
                    turned[other] = Some(own ^ against);
                    todo.push((other, own ^ against));
                }
            }
        }
    }
    turned.into_iter().map(|t| t == Some(true)).collect()
}
