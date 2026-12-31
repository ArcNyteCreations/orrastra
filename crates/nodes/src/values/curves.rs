// SPDX-License-Identifier: GPL-3.0-or-later
//! Values along curves, and the cheapest ways along edges.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use anyhow::{Result, ensure};
use orrastra_geometry::vector::{Vector, less, long, unit};
use orrastra_geometry::{Between, Column, Compare, Domain, Formula, Held, Here, Lines, ValueKind};
use orrastra_jobs::Job;

use super::near::{Asked, Spot, target};
use super::{near, quick, values};
use crate::points::{directions, sides};
use crate::{Call, Data, NodeCode};

pub(super) const CODES: &[NodeCode] = &[
    quick("curve_info", info),
    quick("curve_point", point),
    quick("curve_sample", sample),
    quick("edge_paths", paths),
    quick("edge_paths_on", passed),
];

fn sample(call: &Call) -> Result<Vec<Data>> {
    let (target, asked) = (target(call)?, Asked::new(call));
    ensure!(target.faces.many() > 0, "The target has no curves");
    let (share, all) = (call.word("measure") == "share", call.on("all"));
    let look = move |here: &Here, asks: &[Formula]| {
        let [at, curve, value @ ..] = asks else {
            unreachable!("asked below")
        };
        let there = Here::new(&target, here.bench, Domain::Point);
        let lines = target.held(here.bench)?.lines();
        let (at, curve) = (here.read(at)?, here.whole(curve)?);
        // where each line starts when they count as one long one
        let mut starts = vec![0.0];
        (0..lines.many()).for_each(|line| starts.push(starts[line] + lines.length(line)));
        let whole = starts[lines.many()];
        let find = |(at, line): (&f32, &i64)| -> Option<Between> {
            let at = f64::from(*at);
            let (line, far) = if all {
                let far = (if share { at * whole } else { at }).clamp(0.0, whole);
                let line = starts[..lines.many()].partition_point(|start| *start <= far) - 1;
                (line, far - starts[line])
            } else {
                let line = usize::try_from(*line).ok().filter(|line| *line < lines.many())?;
                (line, if share { at * lines.length(line) } else { at })
            };
            let some = !lines.steps(line).is_empty();
            some.then(|| lines.at(line, far.clamp(0.0, lines.length(line))))
        };
        let found: Vec<Option<Between>> = at.iter().zip(&curve).map(find).collect();
        let on_points = |b: &Between| Spot::between([lines.point[b.from], lines.point[b.to]], b.share);
        let spots: Vec<Option<Spot>> = found.iter().map(|b| b.as_ref().map(on_points)).collect();
        let mut made = vec![];
        for value in value {
            made.push(here.column(near::taken(&there, value, &spots, false)?, value.size())?);
        }
        let mixed = |all: &[Vector], short: bool| {
            let rows = found.iter().flat_map(|b| {
                let mixed = b.map_or([0.0; 3], |b| b.mix(all));
                let mixed = if short { unit(mixed, [0.0; 3]) } else { mixed };
                mixed.map(|x| x as f32)
            });
            here.column(rows.collect(), 3)
        };
        let ways: Vec<Vec<Vector>> = (0..lines.many()).map(|line| directions(&lines, line)).collect();
        let side: Vec<Vector> = match target.points.get("N") {
            Some(_) => {
                let all = near::places(&there, &Formula::attribute("N", ValueKind::Vector, [0.0; 3]))?;
                lines.point.iter().map(|p| all[*p]).collect()
            }
            None => (0..lines.many())
                .flat_map(|line| sides(&ways[line], lines.round[line]))
                .collect(),
        };
        made.extend([
            mixed(&lines.place, false)?,
            mixed(&ways.concat(), true)?,
            mixed(&side, true)?,
        ]);
        Ok(made)
    };
    let mut asks = vec![call.value("at"), call.whole("curve")];
    asks.extend(asked.all.iter().cloned());
    let mut kinds = asked.mixed_kinds();
    let many = kinds.len();
    kinds.extend([ValueKind::Vector; 3]);
    let made = Formula::looks(look, asks, &kinds);
    let mut all = vec![asked.back(&made[..many])?];
    all.extend(made[many..].iter().cloned().map(Data::Value));
    Ok(all)
}

/// The curve or face of each row and its place in it. A point counts where it is used first.
fn on_curves(held: &Held, here: &Here) -> Vec<Option<(usize, usize)>> {
    let corners = (0..held.faces()).flat_map(|i| (0..held.face(i).len()).map(move |k| (i, k)));
    match here.domain {
        Domain::Corner => corners.map(Some).collect(),
        Domain::Point => {
            let mut all = vec![None; here.many()];
            for (at, p) in corners.zip(&held.point) {
                all[*p].get_or_insert(at);
            }
            all
        }
        _ => (0..here.many()).map(|i| (i < held.faces()).then_some((i, 0))).collect(),
    }
}

fn info(call: &Call) -> Result<Vec<Data>> {
    let look = |here: &Here, asks: &[Formula]| {
        let (held, further) = (here.geometry.held(here.bench)?, here.whole(&asks[0])?);
        let lines: Lines = held.lines();
        let none = if held.faces() == 0 { 0.0 } else { -1.0 };
        let mut made = [(); 7].map(|()| Vec::with_capacity(here.many()));
        for (found, further) in on_curves(&held, here).into_iter().zip(further) {
            let Some((curve, place)) = found.filter(|(curve, place)| *place < held.face(*curve).len()) else {
                let empty = [none, none, none, 0.0, 0.0, none, 0.0];
                made.iter_mut().zip(empty).for_each(|(all, x)| all.push(x));
                continue;
            };
            let points = held.points(curve);
            let mut next = place as i64 + further;
            if lines.round[curve] {
                let round = points.len() - usize::from(held.meets(curve));
                next = next.rem_euclid(round.max(1) as i64);
            }
            let next = usize::try_from(next).ok().and_then(|next| points.get(next));
            let length = lines.length(curve);
            let along = lines.along[lines.start[curve] + place];
            let row = [
                curve as f32,
                place as f32,
                points.len() as f32,
                (along / length.max(1e-30)) as f32,
                length as f32,
                next.map_or(-1.0, |p| *p as f32),
                f32::from(u8::from(next.is_some())),
            ];
            made.iter_mut().zip(row).for_each(|(all, x)| all.push(x));
        }
        let columns = made.into_iter().map(|all| here.column(all, 1));
        columns.collect::<Result<Vec<Column>>>()
    };
    let (whole, number) = (ValueKind::Whole, ValueKind::Number);
    let kinds = [whole, whole, whole, number, number, whole, ValueKind::Yes];
    values(Formula::look(look, vec![call.whole("step")], kinds))
}

fn point(call: &Call) -> Result<Vec<Data>> {
    let look = |here: &Here, asks: &[Formula]| {
        let held = here.geometry.held(here.bench)?;
        let (curve, place) = (here.whole(&asks[0])?, here.whole(&asks[1])?);
        let by = asks.get(2).map(|by| here.on(Domain::Corner).read(by)).transpose()?;
        // the points of each curve in the order they are asked for
        let mut order = held.point.clone();
        if let Some(by) = by {
            let mut corners: Vec<usize> = (0..order.len()).collect();
            for i in 0..held.faces() {
                corners[held.face(i)].sort_by(|a, b| by[*a].total_cmp(&by[*b]));
            }
            order = corners.into_iter().map(|c| held.point[c]).collect();
        }
        let find = |(curve, place): (i64, i64)| {
            let curve = usize::try_from(curve).ok().filter(|curve| *curve < held.faces());
            let all = curve.map_or(&[][..], |curve| &order[held.face(curve)]);
            let place = place.rem_euclid(all.len().max(1) as i64) as usize;
            [all.get(place).map_or(0.0, |p| *p as f32), all.len() as f32]
        };
        let found: Vec<[f32; 2]> = curve.into_iter().zip(place).map(find).collect();
        let columns = [0, 1].map(|k| here.column(found.iter().map(|f| f[k]).collect(), 1));
        columns.into_iter().collect::<Result<Vec<Column>>>()
    };
    let mut asks = vec![call.whole("curve"), call.whole("place")];
    asks.extend(call.wired("by", ValueKind::Number));
    values(Formula::look(look, asks, [ValueKind::Whole; 2]))
}

/// A cost, to be put in order.
struct Cost(f64);

impl PartialEq for Cost {
    fn eq(&self, other: &Cost) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Cost {}

impl PartialOrd for Cost {
    fn partial_cmp(&self, other: &Cost) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Cost {
    fn cmp(&self, other: &Cost) -> std::cmp::Ordering {
        self.0.total_cmp(&other.0)
    }
}

/// For every point the next one on the cheapest way along the edges to an end, itself where there is none, and what the way costs
/// (Dijkstra). An edge costs the mean of its two points.
fn cheapest(job: &Job, held: &Held, ends: &[bool], cost: &[f32], by_length: bool) -> Result<(Vec<usize>, Vec<f64>)> {
    let mut round: Vec<Vec<(usize, f64)>> = vec![vec![]; ends.len()];
    for [a, b] in held.edges().ends {
        let mut much = (0.5 * (f64::from(cost[a]) + f64::from(cost[b]))).max(0.0);
        if by_length {
            much *= long(less(held.place[a], held.place[b]));
        }
        round[a].push((b, much));
        round[b].push((a, much));
    }
    let mut next: Vec<usize> = (0..ends.len()).collect();
    let mut costs = vec![f64::INFINITY; ends.len()];
    let mut open = BinaryHeap::new();
    for end in (0..ends.len()).filter(|p| ends[*p]) {
        costs[end] = 0.0;
        open.push(Reverse((Cost(0.0), end)));
    }
    let mut looks = 0u32;
    while let Some(Reverse((Cost(so_far), p))) = open.pop() {
        looks = looks.wrapping_add(1);
        if looks.is_multiple_of(4096) {
            job.check()?;
        }
        if so_far > costs[p] {
            continue;
        }
        for (other, much) in &round[p] {
            // a little for each edge, so that of ways that cost nothing the one with fewer edges wins
            let new = so_far + much.max(1e-30);
            if new < costs[*other] {
                (costs[*other], next[*other]) = (new, p);
                open.push(Reverse((Cost(new), *other)));
            }
        }
    }
    let costs = costs.into_iter().map(|c| if c.is_finite() { c } else { 0.0 });
    Ok((next, costs.collect()))
}

/// A number for each point, as the rows here see it.
fn from_points(here: &Here, of: impl Iterator<Item = f32>) -> Result<Column> {
    let column = here.on(Domain::Point).column(of.collect(), 1)?;
    here.geometry.carried(here.bench, &column, Domain::Point, here.domain)
}

fn paths(call: &Call) -> Result<Vec<Data>> {
    let by_length = call.on("length");
    let look = move |here: &Here, asks: &[Formula]| {
        let points = here.on(Domain::Point);
        let ends = points.mask(Some(&asks[0]))?.expect("it was asked for");
        let (next, costs) = cheapest(
            &here.bench.job,
            &here.geometry.held(here.bench)?,
            &ends,
            &points.read(&asks[1])?,
            by_length,
        )?;
        Ok(vec![
            from_points(here, next.into_iter().map(|p| p as f32))?,
            from_points(here, costs.into_iter().map(|c| c as f32))?,
        ])
    };
    let end = call.wired("end", ValueKind::Yes);
    let end = end.unwrap_or_else(|| Formula::index().is(Compare::Less, 0.5));
    let asks = vec![end, call.value("cost")];
    values(Formula::look(look, asks, [ValueKind::Whole, ValueKind::Number]))
}

fn passed(call: &Call) -> Result<Vec<Data>> {
    const MOST: usize = 20_000_000;
    let look = |here: &Here, asks: &[Formula]| {
        let points = here.on(Domain::Point);
        let (next, only) = (points.whole(&asks[0])?, points.mask(asks.get(1))?);
        let (mut many, mut all) = (vec![0u32; next.len()], 0);
        for start in (0..next.len()).filter(|p| only.as_ref().is_none_or(|only| only[*p])) {
            let mut now = start;
            // a way that goes in a circle ends when it could have passed every point
            for _ in 0..=next.len() {
                (many[now], all) = (many[now] + 1, all + 1);
                if all % 65_536 == 0 {
                    here.bench.job.check()?;
                }
                match usize::try_from(next[now]).ok().filter(|p| *p < next.len() && *p != now) {
                    Some(then) => now = then,
                    None => break,
                }
            }
            ensure!(all <= MOST, "The ways have too many points; start fewer of them");
        }
        let yes = many.iter().map(|many| if *many > 0 { 1.0 } else { 0.0 });
        Ok(vec![
            from_points(here, yes)?,
            from_points(here, many.iter().map(|many| *many as f32))?,
        ])
    };
    let mut asks = vec![call.whole("next")];
    asks.extend(call.wired("start", ValueKind::Yes));
    let [yes, many] = Formula::look(look, asks, [ValueKind::Number; 2]);
    values([yes.is(Compare::Greater, 0.999), many])
}
