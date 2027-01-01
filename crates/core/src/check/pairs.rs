// SPDX-License-Identifier: GPL-3.0-or-later
//! Whether two solids reach into each other, how deep, and how far apart they are if not.

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use anyhow::Result;
use orrastra_field::{HandleKind, Probe};
use orrastra_jobs::Job;
use orrastra_scene::{Matrix, V3, minus, plus};

use super::{Fault, FaultKind, around};
use crate::picks::{Among, dot, long, unit};

/// So many places are looked at to find where two solids are in one place.
const PLACES: usize = 40_000;
/// So many ways out of a solid that is sized unevenly are tried.
const MOST_WAYS: usize = 24;
/// So many pieces of its edges that go into it are looked at.
const MOST_CORNERS: usize = 1000;

/// The boxes of these solids in the world, and which two of them meet. With two solids alone it is always those.
pub fn near(among: &Among) -> Vec<[usize; 2]> {
    let boxes: Vec<[V3; 2]> = (0..among.bodies.len()).map(|b| in_world(among, b)).collect();
    let mut all = vec![];
    for b in 0..boxes.len() {
        for a in 0..b {
            let meets = (0..3).all(|k| boxes[a][0][k] < boxes[b][1][k] && boxes[b][0][k] < boxes[a][1][k]);
            if meets || boxes.len() == 2 {
                all.push([a, b]);
            }
        }
    }
    all
}

fn in_world(among: &Among, body: usize) -> [V3; 2] {
    let one = &among.bodies[body];
    let own = one.known.twin.gauge().tight();
    let corner = |i: usize| one.place.point(std::array::from_fn(|k| own[i >> k & 1][k]));
    around((0..8).map(corner), 0.0)
}

/// A solid, asked in the world.
struct Solid<'a> {
    probe: Probe<'a>,
    place: Matrix,
    back: Matrix,
    /// How much shorter a way in the world can be than in the shape, and how much longer.
    least: f64,
    most: f64,
    is_even: bool,
    /// The ways out of its flat sides, in the world. Only of a solid that is sized unevenly.
    ways: Vec<V3>,
    /// Its edges that go into it, in the world: one can be nearer than any side. Also only of such a solid.
    corners: Vec<[V3; 2]>,
}

impl<'a> Solid<'a> {
    fn new(among: &'a Among, body: usize) -> Option<Solid<'a>> {
        let one = &among.bodies[body];
        let back = one.place.back()?;
        // the longest way back is the shortest way there
        let norm = |m: &Matrix| m.turn.iter().map(|row| dot(*row, *row)).sum::<f64>().sqrt();
        let even = orrastra_scene::lengths(&one.place.turn);
        let is_even = (0..3).all(|k| (even[k] - even[0]).abs() < 1e-9 * even[0]);
        let is_even = is_even && one.place.apart().is_some();
        let outward = |n: V3| unit(std::array::from_fn(|k| (0..3).map(|r| back.turn[r][k] * n[r]).sum()));
        let mut ways: Vec<V3> = vec![];
        if !is_even {
            let axes = (0..6).map(|i| std::array::from_fn(|k| f64::from(u8::from(k == i / 2)) * [1.0, -1.0][i % 2]));
            let flat = one.known.net.faces.iter().filter(|f| f.flat).map(|f| f.is.out[0]);
            for way in axes.chain(flat).map(outward) {
                if ways.len() < MOST_WAYS && ways.iter().all(|w| dot(*w, way) < 1.0 - 1e-6) {
                    ways.push(way);
                }
            }
        }
        let mut probe = one.known.twin.gauge().probe();
        let mut corners: Vec<[V3; 2]> = vec![];
        if !is_even {
            let size = long(minus(
                one.known.twin.gauge().size()[1],
                one.known.twin.gauge().size()[0],
            ));
            for edge in one.known.net.edges.iter().filter(|e| e.inside) {
                // where a round fills it there is none
                if probe.value(edge.is.at).abs() <= 1e-6 * size {
                    corners.extend(
                        edge.line
                            .windows(2)
                            .map(|w| [one.place.point(w[0]), one.place.point(w[1])]),
                    );
                }
            }
            corners.truncate(MOST_CORNERS);
        }
        Some(Solid {
            is_even,
            ways,
            corners,
            probe,
            place: one.place,
            least: if is_even { even[0] } else { 1.0 / norm(&back) },
            most: if is_even { even[0] } else { norm(&one.place) },
            back,
        })
    }

    /// 0 on the surface, below it inside, and about in meters.
    fn value(&mut self, p: V3) -> f64 {
        self.probe.value(self.back.point(p)) * self.least
    }

    /// The value is nowhere below this within `d`.
    fn low(&mut self, p: V3, d: f64) -> f64 {
        let low = self.probe.look(self.back.point(p), d / self.least)[0];
        low * if low < 0.0 { self.most } else { self.least }
    }

    /// How deep a place lies in it, below 0, and the way out from there. In meters also when it is sized unevenly: then what is nearest in
    /// the shape's own space need not be the nearest in the world, so it goes out on every way that could be.
    fn depth(&mut self, p: V3, fine: f64) -> (f64, V3) {
        let (value, mut out) = (self.value(p), self.out(p, fine));
        if self.is_even || value >= 0.0 {
            return (value, out);
        }
        // it is nowhere deeper than this, however it is stretched
        let all = -value / self.least * self.most * (1.0 + 1e-9);
        let mut far = all;
        for i in 0..=self.ways.len() {
            let way = if i == 0 { out } else { self.ways[i - 1] };
            if let Some(there) = self.exit(p, way, [-value, far], fine) {
                (far, out) = (there, way);
            }
        }
        for [a, b] in &self.corners {
            let (along, to) = (minus(*b, *a), minus(p, *a));
            let share = (dot(along, to) / dot(along, along).max(1e-300)).clamp(0.0, 1.0);
            let to = minus(std::array::from_fn(|k| a[k] + share * along[k]), p);
            if long(to) < far {
                (far, out) = (long(to), unit(to));
            }
        }
        if far == all {
            return (-all, out);
        }
        // on what is round the nearest place lies a little beside
        let end = std::array::from_fn(|k| p[k] + far * out[k]);
        let to = minus(self.nearest(end, p, fine), p);
        let near = long(to);
        if near < far && near > fine {
            (-near, unit(to))
        } else {
            (-far, out)
        }
    }

    /// Only how deep, which is quicker where the value says it.
    fn deep(&mut self, p: V3, fine: f64) -> f64 {
        if self.is_even {
            self.value(p)
        } else {
            self.depth(p, fine).0
        }
    }

    /// How far it is out of it on a way, from a place that is at least `least` deep. None when that is `most` or more.
    fn exit(&mut self, p: V3, way: V3, [least, most]: [f64; 2], fine: f64) -> Option<f64> {
        let (from, along) = (self.back.point(p), self.back.way(way));
        let mut is_out = |far: f64| self.probe.value(std::array::from_fn(|k| from[k] + far * along[k])) >= 0.0;
        // the values along the way say little where another side is nearer, so it looks at places ever farther out
        let (mut inside, mut far) = (0.0, least);
        while !is_out(far) {
            if far >= most {
                return None;
            }
            (inside, far) = (far, (1.3 * far).min(most));
        }
        while far - inside > 1e-2 * fine {
            let middle = 0.5 * (inside + far);
            if is_out(middle) {
                far = middle;
            } else {
                inside = middle;
            }
        }
        Some(far).filter(|far| *far < most)
    }

    fn out(&mut self, p: V3, fine: f64) -> V3 {
        let n = self.probe.normal(self.back.point(p), fine / self.most);
        // out of a surface goes the way back turned over
        let turn = self.back.turn;
        unit(std::array::from_fn(|k| (0..3).map(|r| turn[r][k] * n[r]).sum()))
    }

    /// Onto the surface near a place.
    fn onto(&mut self, mut p: V3, fine: f64) -> V3 {
        for _ in 0..40 {
            let v = self.probe.value(self.back.point(p));
            if v.abs() * self.most <= 1e-3 * fine {
                break;
            }
            let n = self.probe.normal(self.back.point(p), fine / self.most);
            let to = self.place.way(n.map(|x| -v * x));
            p = plus(p, to);
        }
        p
    }

    /// About the place on the surface nearest to `q`, from one that is near it already.
    fn nearest(&mut self, mut p: V3, q: V3, fine: f64) -> V3 {
        let mut step = 1.0;
        let mut far = long(minus(q, p));
        for _ in 0..40 {
            let (to, out) = (minus(q, p), self.out(p, fine));
            let lean = dot(to, out);
            let along: V3 = std::array::from_fn(|k| to[k] - lean * out[k]);
            if long(along) * step <= 1e-3 * fine {
                break;
            }
            let next = self.onto(std::array::from_fn(|k| p[k] + step * along[k]), fine);
            let there = long(minus(q, next));
            // a step can end in the air, and that is no place on it
            if there < far && self.value(next).abs() <= fine {
                (p, far, step) = (next, there, f64::min(1.0, 2.0 * step));
                continue;
            }
            step *= 0.25;
        }
        p
    }

    /// The surface around a place on it as flat sides, each as a place on it and the way out. None of them has the place outside.
    fn sides(&mut self, p: V3, reach: f64, fine: f64) -> Vec<[V3; 2]> {
        let mut sides = vec![];
        self.sides_at(p, fine, &mut sides);
        for way in around_one() {
            let at = self.onto(plus(p, way.map(|x| reach * x)), fine);
            if long(minus(p, at)) < 3.0 * reach && self.value(at).abs() <= fine {
                self.sides_at(at, fine, &mut sides);
            }
        }
        sides.retain(|[at, out]| dot(minus(p, *at), *out) <= fine);
        sides
    }

    /// The flat sides at one place. Right on an edge there is no one way out, so there it asks a little beside it, all around.
    fn sides_at(&mut self, at: V3, fine: f64, sides: &mut Vec<[V3; 2]>) {
        if let Some(out) = self.flat(at, fine) {
            sides.push([at, out]);
            return;
        }
        for way in around_one() {
            let out = self.flat(plus(at, way.map(|x| 20.0 * fine * x)), fine);
            let is_new = |out: &V3| sides.iter().all(|s| s[0] != at || dot(s[1], *out) < 1.0 - 1e-9);
            if let Some(out) = out.filter(is_new) {
                sides.push([at, out]);
            }
        }
    }

    /// The way out, where there is only one: the value changes as much to one side as to the other.
    fn flat(&mut self, p: V3, fine: f64) -> Option<V3> {
        let here = self.value(p);
        let mut out = [0.0; 3];
        for k in 0..3 {
            let mut at = p;
            at[k] = p[k] + fine;
            let on = self.value(at) - here;
            at[k] = p[k] - fine;
            let back = here - self.value(at);
            if (on - back).abs() > 1e-3 * fine {
                return None;
            }
            out[k] = on + back;
        }
        Some(unit(out))
    }
}

/// The ways to the 26 neighbors of the middle in a block of 27.
fn around_one() -> impl Iterator<Item = V3> {
    let all = (0..27).filter(|i| *i != 13);
    all.map(|i| unit([i % 3, i / 3 % 3, i / 9].map(|x| f64::from(x) - 1.0)))
}

/// A box that may hold a place that is in both.
struct Cell {
    /// Nothing in it is deeper than this.
    low: f64,
    middle: V3,
    half: V3,
}

impl PartialEq for Cell {
    fn eq(&self, other: &Cell) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Cell {}
impl PartialOrd for Cell {
    fn partial_cmp(&self, other: &Cell) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Cell {
    fn cmp(&self, other: &Cell) -> Ordering {
        other.low.total_cmp(&self.low)
    }
}

/// How two solids lie to each other: how deep they reach into each other, or how far they are apart when no others are checked.
pub fn pair(among: &Among, [a, b]: [usize; 2], job: &Job) -> Result<Option<Fault>> {
    let (Some(mut one), Some(mut two)) = (Solid::new(among, a), Solid::new(among, b)) else {
        return Ok(None); // flat ones have no inside
    };
    let boxes = [in_world(among, a), in_world(among, b)];
    let size = boxes
        .iter()
        .map(|[low, high]| long(minus(*high, *low)))
        .fold(f64::MAX, f64::min);
    let fine = 1e-6 * size;
    let objects = vec![among.bodies[a].object.clone(), among.bodies[b].object.clone()];
    let fault = |kind, size: f64, at, bounds, lines: Vec<[V3; 2]>| {
        Some(Fault {
            kind,
            objects: objects.clone(),
            parts: vec![],
            size: Some(size),
            many: 1,
            at,
            bounds,
            lines: lines.into(),
        })
    };
    if let Some((at, deep)) = deepest(&mut one, &mut two, boxes, fine, job)? {
        // as deep as one would have to go back: twice from the middle of where both are
        return Ok(fault(
            FaultKind::Overlap,
            2.0 * deep,
            at,
            around([at], 8.0 * deep),
            meeting(&mut one, &mut two, at, size, fine),
        ));
    }
    if among.bodies.len() != 2 {
        return Ok(None);
    }
    let far = |[p, q]: &[V3; 2]| long(minus(*p, *q));
    let fine = 1e-9 * size; // beside an edge a face is told from the next one by this much
    let mut all: Vec<[V3; 2]> = vec![];
    for [mut p, mut q] in seeds(among, a, b) {
        job.check()?;
        for _ in 0..30 {
            let before = far(&[p, q]);
            p = one.nearest(p, q, fine);
            q = two.nearest(q, p, fine);
            if before - far(&[p, q]) <= 1e-4 * size {
                break;
            }
        }
        all.push([p, q]);
    }
    // many come to the same place
    all.sort_by(|a, b| far(a).total_cmp(&far(b)));
    let mut apart: Vec<[V3; 2]> = vec![];
    for ends in all {
        if apart
            .iter()
            .all(|other| (0..2).any(|e| long(minus(other[e], ends[e])) > 0.01 * size))
        {
            apart.push(ends);
        }
    }
    let mut all = apart;
    for ends in &mut all {
        settle(&mut one, &mut two, ends, size, fine, job)?;
    }
    let best = all.into_iter().min_by(|a, b| far(a).total_cmp(&far(b)));
    Ok(best.and_then(|[p, q]| {
        let far = long(minus(p, q));
        let far = if far <= 1e-6 * size { 0.0 } else { far }; // they touch
        let at = std::array::from_fn(|k| 0.5 * (p[k] + q[k]));
        fault(
            FaultKind::Gap,
            far,
            at,
            around([p, q], far.max(0.05 * size)),
            vec![[p, q]],
        )
    }))
}

/// Where two solids are in each other, as a line around that: cut flat through the deepest place, as thin as the two go through each
/// other there.
fn meeting(one: &mut Solid, two: &mut Solid, at: V3, size: f64, fine: f64) -> Vec<[V3; 2]> {
    const WAYS: usize = 240;
    const STEPS: usize = 128;
    let (a, b) = (one.depth(at, fine).1, two.depth(at, fine).1);
    let apart = minus(a, b);
    let through = if long(apart) > 1e-3 { unit(apart) } else { a };
    let least = (0..3).min_by(|i, j| through[*i].abs().total_cmp(&through[*j].abs()));
    let axis: V3 = std::array::from_fn(|k| f64::from(u8::from(Some(k) == least)));
    let lean = dot(axis, through);
    let x = unit(std::array::from_fn(|k| axis[k] - lean * through[k]));
    let y: V3 = std::array::from_fn(|k| {
        let (i, j) = ((k + 1) % 3, (k + 2) % 3);
        through[i] * x[j] - through[j] * x[i]
    });
    let mut end = |turn: f64| -> V3 {
        let (sin, cos) = turn.sin_cos();
        let place = |far: f64| -> V3 { std::array::from_fn(|k| at[k] + far * (cos * x[k] + sin * y[k])) };
        let mut is_out = |far: f64| one.value(place(far)).max(two.value(place(far))) > 0.0;
        let step = size / STEPS as f64;
        let (mut inside, mut far) = (0.0, step);
        // neither goes on farther than the smaller one is large
        while !is_out(far) && far < size {
            (inside, far) = (far, far + step);
        }
        while far - inside > fine {
            let middle = 0.5 * (inside + far);
            if is_out(middle) {
                far = middle;
            } else {
                inside = middle;
            }
        }
        place(inside)
    };
    let ends: Vec<V3> = (0..WAYS)
        .map(|i| end(std::f64::consts::TAU * i as f64 / WAYS as f64))
        .collect();
    (0..WAYS).map(|i| [ends[i], ends[(i + 1) % WAYS]]).collect()
}

/// From two places that are about the nearest to those that are: takes both surfaces around them as flat sides, finds the nearest
/// places of those, and goes there; then again with a closer look.
fn settle(one: &mut Solid, two: &mut Solid, ends: &mut [V3; 2], size: f64, fine: f64, job: &Job) -> Result<()> {
    let mut reach = 0.05 * size;
    for _ in 0..150 {
        job.check()?;
        let [p, q] = *ends;
        let far = long(minus(p, q));
        if reach < 1e-7 * size || far <= 1e-7 * size {
            break;
        }
        let sides = [one.sides(p, reach, fine), two.sides(q, reach, fine)];
        let [x, y] = nearest_of_sides(&sides, *ends, reach);
        let p = one.onto(plus(p, x), fine);
        let q = two.onto(plus(q, y), fine);
        let nearer = long(minus(p, q));
        if nearer < far && one.value(p).abs() <= fine && two.value(q).abs() <= fine {
            *ends = [p, q];
        }
        // it wanted to go farther than it may, and that way was right: then not a closer look yet
        let is_held = [x, y].iter().flatten().any(|to| to.abs() > 0.9 * reach);
        if nearer >= far - 1e-12 * size || !is_held {
            reach *= 0.4;
        }
    }
    Ok(())
}

/// How far to go from the two ends to the nearest places of these sides, no more than `reach` along each axis. Works from the inside of
/// what the sides allow (an interior point method), so it is as sure where two edges run almost beside each other.
fn nearest_of_sides(sides: &[Vec<[V3; 2]>; 2], ends: [V3; 2], reach: f64) -> [V3; 2] {
    const HOLD: f64 = 1e-9; // two that run beside each other could go anywhere
    let apart = minus(ends[0], ends[1]);
    // everything is counted in `reach`; far apart it is only the way between them that counts, and numbers too unlike lose their ends
    let apart = apart.map(|x| x / reach * (1e4 * reach / long(apart).max(1e-300)).min(1.0));
    // each: of which end, the way out, and how far that end may go that way
    let mut limits: Vec<(usize, V3, f64)> = vec![];
    for (end, sides) in sides.iter().enumerate() {
        let may = |at: &V3, out: &V3| dot(minus(*at, ends[end]), *out).max(0.0) / reach;
        limits.extend(sides.iter().map(|[at, out]| (end, *out, may(at, out))));
        for k in 0..3 {
            for sign in [-1.0, 1.0] {
                let mut way = [0.0; 3];
                way[k] = sign;
                limits.push((end, way, 1.0));
            }
        }
    }
    let mut to = [0.0; 6];
    let (mut room, mut push) = (vec![1.0; limits.len()], vec![1.0; limits.len()]);
    let along = |to: &[f64; 6], end: usize, way: &V3| (0..3).map(|k| to[3 * end + k] * way[k]).sum::<f64>();
    for _ in 0..60 {
        let much = room.iter().zip(&push).map(|(r, p)| r * p).sum::<f64>() / limits.len() as f64;
        if much < 1e-14 {
            break;
        }
        // what is still wrong, and how it changes
        let mut rows = [[0.0; 7]; 6];
        for k in 0..3 {
            let between = apart[k] + to[k] - to[3 + k];
            for (end, sign) in [(0, 1.0), (1, -1.0)] {
                let r = 3 * end + k;
                rows[r][r] = 1.0 + HOLD;
                rows[r][3 * (1 - end) + k] = -1.0;
                rows[r][6] = -sign * between - HOLD * to[r];
            }
        }
        for (i, (end, way, may)) in limits.iter().enumerate() {
            let (weight, over) = (push[i] / room[i], along(&to, *end, way) + room[i] - may);
            let back = push[i] + weight * over - (room[i] * push[i] - 0.1 * much) / room[i];
            for a in 0..3 {
                rows[3 * end + a][6] -= way[a] * back;
                for b in 0..3 {
                    rows[3 * end + a][3 * end + b] += weight * way[a] * way[b];
                }
            }
        }
        let Some(go) = solved(rows) else { break };
        let mut step = 1.0f64;
        let mut change = vec![];
        for (i, (end, way, may)) in limits.iter().enumerate() {
            let over = along(&to, *end, way) + room[i] - may;
            let r = -over - along(&go, *end, way);
            let p = (0.1 * much - room[i] * push[i] - push[i] * r) / room[i];
            for (now, by) in [(room[i], r), (push[i], p)] {
                if by < 0.0 {
                    step = step.min(-0.95 * now / by);
                }
            }
            change.push([r, p]);
        }
        for (i, [r, p]) in change.into_iter().enumerate() {
            room[i] += step * r;
            push[i] += step * p;
        }
        for k in 0..6 {
            to[k] += step * go[k];
        }
    }
    [0, 3].map(|e| std::array::from_fn(|k| reach * to[e + k].clamp(-1.0, 1.0)))
}

/// Six equations with six unknowns; what they come to stands last in each.
fn solved(mut rows: [[f64; 7]; 6]) -> Option<[f64; 6]> {
    for c in 0..6 {
        let top = (c..6).max_by(|a, b| rows[*a][c].abs().total_cmp(&rows[*b][c].abs()))?;
        rows.swap(c, top);
        let first = rows[c];
        if first[c].abs() < 1e-300 {
            return None;
        }
        for (r, row) in rows.iter_mut().enumerate() {
            if r != c {
                let by = row[c] / first[c];
                for k in c..7 {
                    row[k] -= by * first[k];
                }
            }
        }
    }
    let all: [f64; 6] = std::array::from_fn(|k| rows[k][6] / rows[k][k]);
    all.iter().all(|x| x.is_finite()).then_some(all)
}

/// The place that is deepest in both, and how deep, or as good as that. None when they only touch or are apart.
fn deepest(one: &mut Solid, two: &mut Solid, boxes: [[V3; 2]; 2], fine: f64, job: &Job) -> Result<Option<(V3, f64)>> {
    let low: V3 = std::array::from_fn(|k| boxes[0][0][k].max(boxes[1][0][k]));
    let high: V3 = std::array::from_fn(|k| boxes[0][1][k].min(boxes[1][1][k]));
    if (0..3).any(|k| low[k] >= high[k]) {
        return Ok(None);
    }
    let mut best: Option<(V3, f64)> = None;
    let mut todo = BinaryHeap::from([Cell {
        low: f64::MIN,
        middle: std::array::from_fn(|k| 0.5 * (low[k] + high[k])),
        half: std::array::from_fn(|k| 0.5 * (high[k] - low[k])),
    }]);
    let (mut places, mut sunk) = (0, 0);
    let most = if one.is_even && two.is_even { PLACES } else { PLACES / 4 };
    while let Some(cell) = todo.pop() {
        let deep = best.map_or(fine, |(_, deep)| deep);
        if places > most || -cell.low <= 1.02 * deep {
            break;
        }
        if places % 256 == 0 {
            job.check()?;
        }
        let longest = (0..3)
            .max_by(|a, b| cell.half[*a].total_cmp(&cell.half[*b]))
            .unwrap_or(0);
        for sign in [-1.0, 1.0] {
            places += 1;
            let (mut middle, mut half) = (cell.middle, cell.half);
            half[longest] *= 0.5;
            middle[longest] += sign * half[longest];
            let around = long(half);
            let low = one.low(middle, around).max(two.low(middle, around)).max(cell.low);
            let deep = best.map_or(fine, |(_, deep)| deep);
            if low >= -deep {
                continue;
            }
            // where they lie flat on each other every box may hold something, so it also goes straight for the deepest place
            let at = if sunk < 200 || places % 64 == 0 {
                sunk += 1;
                sink(one, two, middle, fine)
            } else {
                middle
            };
            let value = one.deep(at, fine).max(two.deep(at, fine));
            if -value > deep {
                best = Some((at, -value));
            }
            // no place of the box is deeper than its middle by more than the way there
            let value = if at == middle { value } else { f64::MIN };
            let low = low.max(value - around);
            todo.push(Cell { low, middle, half });
        }
    }
    Ok(best)
}

/// From a place to where it is deeper in both, as long as that goes on.
fn sink(one: &mut Solid, two: &mut Solid, mut p: V3, fine: f64) -> V3 {
    let mut step = 0.5;
    for _ in 0..16 {
        let ((a, way_a), (b, way_b)) = (one.depth(p, fine), two.depth(p, fine));
        let (more, out) = if a > b { (a - b, way_a) } else { (b - a, way_b) };
        if more * step <= fine {
            break;
        }
        let next = std::array::from_fn(|k| p[k] - step * more * out[k]);
        if one.deep(next, fine).max(two.deep(next, fine)) < a.max(b) {
            p = next;
        } else if one.is_even && two.is_even {
            break;
        } else {
            step *= 0.5; // beyond the middle of something thin
        }
    }
    p
}

/// Places on both that are near each other, far enough from each other to be different ones.
fn seeds(among: &Among, a: usize, b: usize) -> Vec<[V3; 2]> {
    const EACH: usize = 1500;
    let places = |body: usize| -> Vec<V3> {
        let place = among.bodies[body].place;
        let net = &among.bodies[body].known.net;
        let lines = net.edges.iter().flat_map(|e| {
            let more = (e.line.len() == 2).then(|| std::array::from_fn(|k| 0.5 * (e.line[0][k] + e.line[1][k])));
            e.line.iter().copied().chain(more)
        });
        let faces = among.all(HandleKind::Face).filter(|f| f.body == body);
        let spots = faces.flat_map(|f| among.spots(&[f])).map(|s| s[0]);
        let all: Vec<V3> = spots.chain(lines).map(|p| place.point(p)).collect();
        let each = all.len().div_ceil(EACH).max(1);
        all.into_iter().step_by(each).collect()
    };
    let (from, to) = (places(a), places(b));
    let mut all: Vec<(f64, [V3; 2])> = vec![];
    for (from, to, turned) in [(&from, &to, false), (&to, &from, true)] {
        for p in from {
            let near = to
                .iter()
                .map(|q| (long(minus(*p, *q)), *q))
                .min_by(|x, y| x.0.total_cmp(&y.0));
            all.extend(near.map(|(far, q)| (far, if turned { [q, *p] } else { [*p, q] })));
        }
    }
    all.sort_by(|x, y| x.0.total_cmp(&y.0));
    let apart = 0.1 * long(minus(in_world(among, a)[1], in_world(among, a)[0]));
    let mut kept: Vec<[V3; 2]> = vec![];
    for (_, [p, q]) in all {
        if kept.iter().all(|[r, _]| long(minus(p, *r)) > apart) {
            kept.push([p, q]);
        }
        if kept.len() == 12 {
            break;
        }
    }
    kept
}
