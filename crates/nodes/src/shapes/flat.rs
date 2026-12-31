// SPDX-License-Identifier: GPL-3.0-or-later
//! Flat bevels on every edge of a shape at once. The edges are found on the shape itself and joined into runs. Tiles hold the
//! distance to the bevel's own plane, which goes straight from corner to corner of a tile, so both rims of a bevel are sharp and
//! the faces stay as they are. Runs that meet get different tiles, so the corner between two bevels is sharp too.

use std::collections::HashSet;
use std::sync::Arc;

use anyhow::Result;
use orrastra_field::{Tiles, Within, add, dot, long, scale, sub};
use orrastra_geometry::near::Points;

use super::P3;
use super::filter::{Ask, CREASE, Crease, Grid, Work, corners as places, round, tiles, within};

/// Runs that share a tile need tiles of their own. Past this many they share, and the corner between them is soft.
const LAYERS: usize = 8;
/// How deep a cut goes, in widths of the bevel. A right angle needs 2.42.
const DEEP: f64 = 4.0;

/// One edge, as points along it.
struct Run {
    points: Arc<Vec<Crease>>,
    tree: Arc<Points>,
    /// Where it stops, and which way it would go on. A closed rim has none.
    ends: Vec<End>,
    /// Straight and between the same two faces all along, so any of its points tells the same.
    even: bool,
}

struct End {
    at: P3,
    way: P3,
    /// Where another edge goes on around a corner that turns into the shape: the plane halfway between them, and how far a bevel
    /// of width 1 goes on.
    corner: Option<(P3, f64)>,
}

/// How alike two pairs of faces are, whichever way round: 2 for the same edge.
fn alike(a: &Crease, b: &Crease) -> f64 {
    let ([a0, a1], [b0, b1]) = (a.normals, b.normals);
    (dot(a0, b0) + dot(a1, b1)).max(dot(a0, b1) + dot(a1, b0))
}

/// Halfway between its two faces.
fn out(c: &Crease) -> P3 {
    let both = add(c.normals[0], c.normals[1]);
    scale(both, 1.0 / long(both).max(1e-12))
}

/// All edges that turn by more than `angle` degrees.
fn runs(work: &Work, grid: Grid, angle: f64) -> Result<Vec<Run>> {
    let cell = grid.cell;
    let (_, mut all) = work.surface(0.0, &work.near(grid, 0.0)?, cell)?;
    all.retain(|c| c.outside);
    // one point for each half cell, but of each edge where two pass
    let near = work.tree(all.iter().map(|c| c.at).collect())?;
    let mut taken = HashSet::new();
    let mut keep: Vec<bool> = all
        .iter()
        .map(|c| taken.insert(c.at.map(|x| (x / (0.5 * cell)).floor() as i64)))
        .collect();
    for i in 0..all.len() {
        let has = |k: usize| keep[k] && alike(&all[i], &all[k]) >= 2.0 * CREASE;
        if !keep[i] && !within(&near, all[i].at, 0.6 * cell).into_iter().any(has) {
            keep[i] = true;
        }
    }
    let mut of = keep.iter();
    all.retain(|_| *of.next().expect("one for each"));
    let near = work.tree(all.iter().map(|c| c.at).collect())?;
    let next = |i: usize| {
        let a = &all[i];
        let same = |k: &usize| {
            let b = &all[*k];
            let to = sub(b.at, a.at);
            let far = long(to).max(1e-12);
            alike(a, b) > 2.0 * CREASE
                && dot(a.along, b.along).abs() > CREASE
                // one after the other, not side by side
                && (dot(to, a.along).abs() > 0.9 * far || far < 0.05 * cell)
        };
        within(&near, a.at, 1.9 * cell)
            .into_iter()
            .filter(same)
            .collect::<Vec<_>>()
    };
    let links: Vec<Vec<usize>> = (0..all.len()).map(next).collect();
    let mut back = vec![vec![]; all.len()];
    for (i, to) in links.iter().enumerate() {
        to.iter().for_each(|k| back[*k].push(i));
    }
    let (mut done, mut groups) = (vec![false; all.len()], vec![]);
    for i in 0..all.len() {
        let (mut left, mut run) = (vec![i], vec![]);
        while let Some(i) = left.pop() {
            if !std::mem::replace(&mut done[i], true) {
                run.push(i);
                left.extend(links[i].iter().chain(&back[i]));
            }
        }
        if run.is_empty() {
            continue;
        }
        run.sort_unstable();
        let run: Vec<Crease> = run.into_iter().map(|i| all[i]).collect();
        let mut turns: Vec<f64> = run
            .iter()
            .map(|c| dot(c.normals[0], c.normals[1]).clamp(-1.0, 1.0))
            .collect();
        turns.sort_unstable_by(f64::total_cmp);
        let half = turns.len() / 2;
        let of = |i: usize| libm::acos(turns[i]).to_degrees();
        let turn = if turns.len() % 2 == 1 {
            of(half)
        } else {
            0.5 * (of(half - 1) + of(half))
        };
        if turn > angle {
            groups.push((Arc::new(work.tree(run.iter().map(|c| c.at).collect())?), Arc::new(run)));
        }
    }
    let groups = Arc::new(groups);
    let ends = work.each(&groups, move |ask, (tree, points)| {
        let ends = ends(ask, points, tree, cell);
        // where three faces meet, a mix of them can pass for an edge
        let [low, high] = round(ends.iter().map(|e| e.at), 0.0);
        if !ends.is_empty() && (0..3).all(|k| high[k] - low[k] < 0.5 * cell) {
            return None;
        }
        Some(ends)
    })?;
    let made = groups.iter().cloned().zip(ends).filter_map(|((tree, points), ends)| {
        let even = points.iter().all(|c| alike(c, &points[0]) > 2.0 - 1e-10);
        Some(Run {
            points,
            tree,
            ends: ends?,
            even,
        })
    });
    Ok(made.collect())
}

/// Where a run stops, found on the shape.
fn ends(ask: &mut Ask, points: &[Crease], tree: &Points, cell: f64) -> Vec<End> {
    let mut all = vec![];
    for c in points {
        let beside = within(tree, c.at, 1.9 * cell);
        let along: Vec<f64> = beside.iter().map(|k| dot(sub(points[*k].at, c.at), c.along)).collect();
        for sign in [1.0, -1.0] {
            if along.iter().any(|x| sign * x > 0.02 * cell) {
                continue;
            }
            let (way, h) = (scale(c.along, sign), 0.004 * cell);
            let to = sub(c.normals[0], c.normals[1]);
            let side = scale(to, h / long(to));
            let mut holds = |by: f64| {
                let q = add(c.at, scale(way, by));
                ask.value(q).abs() < 0.2 * h
                    && dot(ask.normal(add(q, side), 0.2 * h), c.normals[0]) > 0.99
                    && dot(ask.normal(sub(q, side), 0.2 * h), c.normals[1]) > 0.99
            };
            let mut low = 0.0;
            while low < 3.0 * cell && holds(low + 0.25 * cell) {
                low += 0.25 * cell;
            }
            let mut high = low + 0.25 * cell;
            for _ in 0..18 {
                let middle = 0.5 * (low + high);
                if holds(middle) { low = middle } else { high = middle }
            }
            let at = add(c.at, scale(way, low));
            all.push(End { at, way, corner: None });
        }
    }
    all
}

/// Finds the runs that meet at a corner that turns into the shape, as round the mouth of a pocket: there a bevel goes on past its
/// end. At a corner that sticks out both cuts simply go on.
fn meet(work: &Work, runs: &mut [Run], cell: f64) -> Result<()> {
    let all: Vec<(usize, usize)> = (0..runs.len())
        .flat_map(|r| (0..runs[r].ends.len()).map(move |i| (r, i)))
        .collect();
    let at: Vec<P3> = all.iter().map(|(r, i)| runs[*r].ends[*i].at).collect();
    let tree = work.tree(at.clone())?;
    let normals = |(r, i): (usize, usize)| {
        let run = &runs[r];
        run.points[run.tree.nearest(run.ends[i].at, 1)[0].1].normals
    };
    let mut found = vec![];
    for (k, one) in all.iter().enumerate() {
        let (way, [n0, n1]) = (runs[one.0].ends[one.1].way, normals(*one));
        for other in within(&tree, at[k], 0.6 * cell).into_iter().map(|k| all[k]) {
            if other.0 == one.0 {
                continue;
            }
            let (way2, [m0, m1]) = (runs[other.0].ends[other.1].way, normals(other));
            for (mine, open) in [(n0, n1), (n1, n0)] {
                let shared = dot(mine, m0).max(dot(mine, m1)) >= CREASE;
                if shared && -dot(way2, open) >= 0.05 {
                    let to = sub(way2, way);
                    let half = 0.5 * long(to);
                    found.push((*one, (scale(to, 0.5 / half), 1.0 / half.max(0.25))));
                }
            }
        }
    }
    for ((r, i), corner) in found {
        runs[r].ends[i].corner = Some(corner);
    }
    Ok(())
}

/// How the bevel along a run cuts.
struct Cut {
    run: Run,
    width: f64,
    /// It stops this far past the faces, so it touches nothing else.
    slack: f64,
    /// How far into the shape it is still nearer than both faces: an offset or a shell made later reads that far in.
    deep: f64,
    /// Points and normals of the planes it is kept behind.
    stops: Vec<[P3; 2]>,
}

impl Cut {
    fn new(run: Run, width: f64, slack: f64) -> Cut {
        let half = |c: &Crease| 0.5 * long(add(c.normals[0], c.normals[1]));
        let half = run.points.iter().map(half).fold(0.0, f64::max);
        let deep = width * ((1.0 + half) / (1.0 - half).max(1e-9)).sqrt().min(DEEP);
        let stops = vec![];
        Cut {
            run,
            width,
            slack,
            deep,
            stops,
        }
    }

    /// The distance to the cut, above 0 in what the bevel takes away, and that to the two faces alone.
    fn at(&self, q: P3) -> [f64; 2] {
        let i = if self.run.even {
            0
        } else {
            self.run.tree.nearest(q, 1)[0].1
        };
        let c = &self.run.points[i];
        let [n0, n1] = c.normals;
        let v = sub(q, c.at);
        let v = sub(v, scale(c.along, dot(v, c.along)));
        let (up, half) = (dot(v, out(c)), 0.5 * long(sub(n0, n1)));
        let mut d = up + self.width * half; // the width goes along each face
        if self.deep >= DEEP * self.width {
            // an edge that hardly turns: farther in it sinks below the faces without a step
            d -= (-up - 0.75 * self.deep).max(0.0) * 1.2 * half;
        }
        let faces = dot(v, n0).max(dot(v, n1));
        [d.min(self.slack - faces), faces]
    }

    /// What a run ends at: a wall, or a little past its end in the open, where there is nothing to cut.
    fn stop(&mut self, ask: &mut Ask, cell: f64) {
        for end in &self.run.ends {
            let End { at, way, corner } = *end;
            if let Some((normal, _)) = corner {
                self.stops.push([at, normal]);
                continue;
            }
            if ask.value(add(at, scale(way, 0.05 * cell))) > 0.01 * cell {
                self.stops.push([add(at, scale(way, self.slack)), scale(way, -1.0)]);
                continue;
            }
            let i = self.run.tree.nearest(at, 1)[0].1;
            let beside = add(at, scale(out(&self.run.points[i]), 0.1 * cell)); // out of both faces, beside the wall
            let n = ask.normal(beside, 0.01 * cell);
            self.stops
                .push([at, if dot(n, way) < -0.3 { n } else { scale(way, -1.0) }]);
        }
    }
}

pub(super) fn bevels(work: &Work, grid: Grid, width: f64, angle: f64) -> Result<Vec<(Within, Arc<Tiles>)>> {
    if width <= 0.0 {
        return Ok(vec![]);
    }
    let cell = grid.cell;
    let mut runs = runs(work, grid, angle)?;
    // edges that go the same way rarely meet, so together they need the fewest layers
    runs.sort_by_cached_key(|run| {
        let sum = |k: usize| run.points.iter().map(|c| c.along[k].abs()).sum::<f64>();
        let all = [sum(0), sum(1), sum(2)];
        let first = (1..3).fold(0, |best, k| if all[k] > all[best] + 1e-9 { k } else { best });
        (first, std::cmp::Reverse(run.points.len()))
    });
    meet(work, &mut runs, cell)?;
    let fine = (0.5 * cell).max(width / 8.0); // it is flat across, so a wide one needs no finer tiles
    let size = Tiles::CELLS as f64 * fine;
    let mut layers: Vec<[Tiles; 2]> = vec![];
    for run in runs {
        let mut cut = Cut::new(run, width, 2.0 * fine);
        let past = cut
            .run
            .ends
            .iter()
            .filter_map(|e| e.corner)
            .map(|(_, far)| 1.1 * far * width);
        let far = past.fold(1.02 * cut.deep, f64::max) + 2.0 * fine;
        let [low, high] = round(cut.run.points.iter().map(|c| c.at), far);
        cut.stop(&mut work.ask(), cell);
        let made = work.each(&Arc::new(tiles(low, high, size)), move |_, tile| {
            const HALF: f64 = 0.87; // of a tile, from its middle to its corners
            let middle = tile.map(|x| (x as f64 + 0.5) * size);
            let reach = far + HALF * size;
            if cut.run.tree.nearest(middle, 1)[0].0 > reach * reach {
                return None;
            }
            // most hold nothing nearer than the faces. The two part by no more than 3 for each step
            let [d, faces] = cut.at(middle);
            if d <= faces.min(-2.0 * fine) - 3.0 * HALF * size {
                return None;
            }
            let places: Vec<P3> = places(*tile, fine).collect();
            let all: Vec<[f64; 2]> = places.iter().map(|p| cut.at(*p)).collect();
            if !all.iter().any(|[d, faces]| d > faces || *d > -2.0 * fine) {
                return None;
            }
            let mut ends: Option<Vec<f64>> = None;
            for [at, normal] in &cut.stops {
                if places.iter().any(|p| long(sub(*p, *at)) < 5.0 * width + 2.0 * size) {
                    let ends = ends.get_or_insert_with(|| vec![f64::INFINITY; places.len()]);
                    for (end, p) in ends.iter_mut().zip(&places) {
                        *end = end.min(dot(sub(*p, *at), *normal));
                    }
                }
            }
            let all = all.into_iter().map(|[d, _]| d).collect::<Vec<_>>();
            Some((*tile, all, ends))
        })?;
        let made: Vec<_> = made.into_iter().flatten().collect();
        let free = |[layer, _]: &[Tiles; 2]| !made.iter().any(|(tile, ..)| layer.get(*tile).is_some());
        let i = layers.iter().position(free).unwrap_or_else(|| {
            if layers.len() < LAYERS {
                layers.push([Tiles::new(fine), Tiles::new(fine)]);
            }
            layers.len() - 1
        });
        let [layer, stops] = &mut layers[i];
        for (tile, mut all, ends) in made {
            if let Some(old) = layer.get(tile).map(|t| t.corners()) {
                for (i, d) in all.iter_mut().enumerate() {
                    let end = ends.as_ref().map_or(f64::INFINITY, |ends| ends[i]);
                    *d = d.min(end).max(work.sign * f64::from(old[i]));
                }
            } else if let Some(ends) = ends {
                stops.set(tile, ends.iter().map(|d| (work.sign * d) as f32).collect());
            }
            layer.set(tile, all.iter().map(|d| (work.sign * d) as f32).collect());
        }
    }
    let within = if work.sign > 0.0 { Within::Cut } else { Within::Add };
    let layers = layers
        .into_iter()
        .filter(|[layer, _]| !layer.is_empty())
        .map(|[mut layer, stops]| {
            layer.ends = (!stops.is_empty()).then(|| Box::new(stops));
            (within, Arc::new(layer))
        });
    Ok(layers.collect())
}

/// Where three or more edges meet: the corner, and the plane that is `width` away from it along each edge, as its normal and
/// how far it is from the middle.
pub(super) fn corners(work: &Work, grid: Grid, width: f64, angle: f64) -> Result<Vec<(P3, P3, f64)>> {
    let cell = grid.cell;
    let mut ends = vec![];
    for run in runs(work, grid, angle)? {
        for end in &run.ends {
            // read a little way off: at the corner itself three faces mix
            let off = |c: &&Crease| (long(sub(c.at, end.at)) - 2.0 * cell).abs();
            let c = run
                .points
                .iter()
                .min_by(|a, b| off(a).total_cmp(&off(b)))
                .expect("it has points");
            ends.push((end.at, scale(c.along, -dot(c.along, end.way).signum())));
        }
    }
    let tree = work.tree(ends.iter().map(|(at, _)| *at).collect())?;
    let mut taken = HashSet::new();
    let mut all = vec![];
    for i in 0..ends.len() {
        if taken.contains(&i) {
            continue;
        }
        let mut mine = within(&tree, ends[i].0, 0.6 * cell);
        mine.retain(|k| taken.insert(*k));
        let mut ways: Vec<P3> = vec![];
        for way in mine.iter().map(|k| ends[*k].1) {
            if ways.iter().all(|w| dot(*w, way) < 0.99) {
                ways.push(way);
            }
        }
        if ways.len() < 3 {
            continue;
        }
        let sum = mine.iter().fold([0.0; 3], |all, k| add(all, ends[*k].0));
        let at = scale(sum, 1.0 / mine.len() as f64);
        let n = plane(&ways);
        let normal = scale(n, -1.0 / long(n));
        let offset = ways.iter().map(|w| dot(add(at, scale(*w, width)), normal)).sum::<f64>() / ways.len() as f64;
        all.push((at, normal, offset));
    }
    Ok(all)
}

/// The normal whose steps along each of these are as near to 1 as can be.
fn plane(ways: &[P3]) -> P3 {
    let mut m: [P3; 3] = std::array::from_fn(|i| std::array::from_fn(|k| ways.iter().map(|w| w[i] * w[k]).sum()));
    (0..3).for_each(|i| m[i][i] += 1e-12); // so that ways in one plane have an answer too
    let to: P3 = std::array::from_fn(|i| ways.iter().map(|w| w[i]).sum());
    let [a, b, c] = m;
    let back = [
        orrastra_field::cross(b, c),
        orrastra_field::cross(c, a),
        orrastra_field::cross(a, b),
    ];
    let all = dot(a, back[0]);
    scale(
        (0..3).fold([0.0; 3], |sum, i| add(sum, scale(back[i], to[i]))),
        1.0 / all,
    )
}
