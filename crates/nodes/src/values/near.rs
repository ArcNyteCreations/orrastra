// SPDX-License-Identifier: GPL-3.0-or-later
//! What is near: on another geometry, or among the rows themselves.

use std::collections::BTreeMap;
use std::sync::Arc;

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_geometry::near::{EdgeLines, Facing, OnFace, Points, Triangles};
use orrastra_geometry::vector::{Vector, long, unit};
use orrastra_geometry::{Bench, Column, Domain, Formula, Geometry, Held, Here, ValueKind};

use super::{quick, values};
use crate::points::domain;
use crate::{Call, Data, Matrix, NodeCode};

pub(super) const CODES: &[NodeCode] = &[
    quick("near_accumulate", accumulate),
    quick("near_blur", blur),
    quick("near_cluster", cluster),
    quick("near_element", element),
    quick("near_index", at_index),
    quick("near_neighbour", neighbour),
    quick("near_on", on_domain),
    quick("near_ray", ray),
    quick("near_statistics", statistics),
    quick("near_surface", surface),
    quick("near_uv", at_uv),
];

/// What is wired into `value`, a number, vector or matrix, as formulas to be worked out somewhere else than here.
pub(super) struct Asked {
    pub all: Vec<Formula>,
    is_matrix: bool,
}

impl Asked {
    /// Where each row is when nothing is wired.
    pub fn new(call: &Call) -> Asked {
        Asked::or(call, Formula::place())
    }

    fn or(call: &Call, without: Formula) -> Asked {
        match call.all("value").next() {
            Some(Data::Matrix(matrix)) => Asked {
                all: matrix.iter().map(|row| Formula::together(row)).collect(),
                is_matrix: true,
            },
            _ => Asked {
                all: vec![call.any("value").unwrap_or(without)],
                is_matrix: false,
            },
        }
    }

    pub fn kinds(&self) -> Vec<ValueKind> {
        self.all.iter().map(Formula::kind).collect()
    }

    /// The kinds of what lies between rows: between two whole numbers there are others.
    pub fn mixed_kinds(&self) -> Vec<ValueKind> {
        let mixed = |kind| match kind {
            ValueKind::Whole | ValueKind::Yes => ValueKind::Number,
            kind => kind,
        };
        self.all.iter().map(|f| mixed(f.kind())).collect()
    }

    /// What came of them, put together as they were.
    pub fn back(&self, made: &[Formula]) -> Result<Data> {
        made.iter().try_for_each(Formula::check)?;
        Ok(match self.is_matrix {
            true => Data::Matrix(rows(made).into()),
            false => Data::Value(made[0].clone()),
        })
    }
}

fn rows(all: &[Formula]) -> Matrix {
    std::array::from_fn(|r| all[r].picks())
}

/// Up to three rows and how much each counts: a place between them.
#[derive(Clone, Copy)]
pub(super) struct Spot {
    pub rows: [usize; 3],
    pub weights: [f64; 3],
}

impl Spot {
    fn one(row: usize) -> Spot {
        Spot::between([row; 2], 0.0)
    }

    pub fn between([a, b]: [usize; 2], share: f64) -> Spot {
        Spot {
            rows: [a, b, b],
            weights: [1.0 - share, share, 0.0],
        }
    }

    fn on(faces: &Triangles, on: &OnFace) -> Spot {
        Spot {
            rows: faces.corners[on.triangle],
            weights: on.weights,
        }
    }

    pub fn mix(&self, of: impl Fn(usize) -> f64) -> f64 {
        (0..3).map(|k| of(self.rows[k]) * self.weights[k]).sum()
    }
}

/// What a formula gives at these places, 0 where there is none. `nearest`: only the row that counts most.
pub(super) fn taken(there: &Here, of: &Formula, spots: &[Option<Spot>], nearest: bool) -> Result<Vec<f32>> {
    let (size, all) = (of.size(), there.read(of)?);
    let mut made = Vec::with_capacity(spots.len() * size);
    for spot in spots {
        let Some(mut spot) = *spot else {
            made.extend((0..size).map(|_| 0.0));
            continue;
        };
        if nearest {
            let most = (1..3).fold(0, |most, k| if spot.weights[k] > spot.weights[most] { k } else { most });
            spot = Spot::one(spot.rows[most]);
        }
        let mut row = [0.0; 4];
        for (k, x) in row[..size].iter_mut().enumerate() {
            *x = spot.mix(|i| f64::from(all[i * size + k]));
        }
        if of.kind() == ValueKind::Rotation {
            let long = row.iter().map(|x| x * x).sum::<f64>().sqrt();
            row = row.map(|x| x / long.max(1e-30));
        }
        made.extend(row[..size].iter().map(|x| *x as f32));
    }
    Ok(made)
}

/// `with` for each of so many rows, on all threads.
pub(super) fn over<T: Send + 'static>(
    bench: &Bench,
    many: usize,
    with: impl Fn(usize) -> T + Send + Sync + 'static,
) -> Result<Vec<T>> {
    const PIECE: usize = 4096;
    let pieces = bench.job.share(many.div_ceil(PIECE), move |i| {
        let rows = i * PIECE..((i + 1) * PIECE).min(many);
        Ok(rows.map(&with).collect::<Vec<T>>())
    })?;
    Ok(pieces.into_iter().flatten().collect())
}

pub(super) fn places(here: &Here, of: &Formula) -> Result<Vec<Vector>> {
    here.bench.needs(24 * here.many() as u64)?;
    let all = here.rows_of::<3>(of)?;
    Ok(all.into_iter().map(|p| p.map(f64::from)).collect())
}

pub(super) fn target(call: &Call) -> Result<Arc<Geometry>> {
    let found = call.geometries("target").next();
    let found = found.ok_or_else(|| anyhow!("Nothing is wired into target"))?;
    Ok(match found.may_have_copies() {
        true => Arc::new(found.real(call.bench)?),
        false => found.clone(),
    })
}

/// The rows of each group, in their order.
fn groups(ids: &[i64]) -> BTreeMap<i64, Vec<usize>> {
    let mut all: BTreeMap<i64, Vec<usize>> = BTreeMap::new();
    for (row, id) in ids.iter().enumerate() {
        all.entry(*id).or_default().push(row);
    }
    all
}

fn flat(all: Vec<Vector>) -> Vec<f32> {
    all.into_iter().flatten().map(|x| x as f32).collect()
}

fn yes(all: impl Iterator<Item = bool>) -> Vec<f32> {
    all.map(|yes| f32::from(u8::from(yes))).collect()
}

fn element(call: &Call) -> Result<Vec<Data>> {
    let (target, on) = (target(call)?, domain(call, "on"));
    let look = move |here: &Here, asks: &[Formula]| {
        let there = Here::new(&target, here.bench, on);
        let (at, place) = (places(here, &asks[0])?, places(&there, &Formula::place())?);
        let held = Arc::new(target.held(here.bench)?);
        let faces = match on {
            Domain::Point => Triangles::of(&held, []),
            _ => Triangles::new(&held),
        };
        let found: Vec<(usize, f64)> = if faces.corners.is_empty() {
            let points = Points::new(place);
            over(here.bench, at.len(), move |i| {
                let near = points.nearest(at[i], 1);
                near.first().map_or((0, 0.0), |(far, row)| (*row, far.sqrt()))
            })?
        } else {
            let owners = held.owners();
            // the face whose surface is nearest, not whose middle is
            over(here.bench, at.len(), move |i| {
                let near = faces.nearest(at[i]).expect("there are faces");
                let face = owners[faces.corners[near.triangle][0]];
                if on == Domain::Face {
                    return (face, near.far.sqrt());
                }
                let far = |c: usize| long(orrastra_geometry::vector::less(place[c], at[i]));
                let corners = held.face(face).map(|c| (c, far(c)));
                corners.min_by(|a, b| a.1.total_cmp(&b.1)).expect("a face has corners")
            })?
        };
        Ok(vec![
            here.column(found.iter().map(|f| f.0 as f32).collect(), 1)?,
            here.column(found.iter().map(|f| f.1 as f32).collect(), 1)?,
        ])
    };
    let asks = vec![call.place("position")];
    values(Formula::look(look, asks, [ValueKind::Whole, ValueKind::Number]))
}

fn neighbour(call: &Call) -> Result<Vec<Data>> {
    let look = |here: &Here, asks: &[Formula]| {
        let (at, ids) = (places(here, &asks[0])?, here.whole(&asks[1])?);
        let mut found: Vec<Option<usize>> = vec![None; at.len()];
        for rows in groups(&ids).into_values().filter(|rows| rows.len() > 1) {
            let place: Vec<Vector> = rows.iter().map(|row| at[*row]).collect();
            let points = Points::new(place.clone());
            let near = over(here.bench, rows.len(), move |i| {
                let near = points.nearest(place[i], 2);
                near.iter().map(|n| n.1).find(|other| *other != i)
            })?;
            for (row, near) in rows.iter().zip(near) {
                found[*row] = near.map(|other| rows[other]);
            }
        }
        let index = found.iter().enumerate().map(|(i, f)| f.unwrap_or(i) as f32);
        Ok(vec![
            here.column(index.collect(), 1)?,
            here.column(yes(found.iter().map(Option::is_some)), 1)?,
        ])
    };
    let asks = vec![call.place("position"), call.whole("group")];
    values(Formula::look(look, asks, [ValueKind::Whole, ValueKind::Yes]))
}

/// The nearest place on a surface, line or point.
#[derive(Clone, Copy)]
struct Near {
    spot: Spot,
    place: Vector,
    far: f64,
    normal: Vector,
    inside: bool,
}

fn surface(call: &Call) -> Result<Vec<Data>> {
    let (target, asked) = (target(call)?, Asked::new(call));
    let to = call.word("to").to_string();
    let look = move |here: &Here, asks: &[Formula]| {
        let [position, own, group, value @ ..] = asks else {
            unreachable!("asked below")
        };
        let there = Here::new(&target, here.bench, Domain::Point);
        let (at, own) = (Arc::new(places(here, position)?), here.whole(own)?);
        let held = Arc::new(target.held(here.bench)?);
        let of = if to == "points" { Domain::Point } else { Domain::Face };
        let groups_there = groups(&there.on(of).whole(group)?);
        let mut found: Vec<Option<Near>> = vec![None; at.len()];
        for (id, mine) in groups(&own) {
            let Some(rows) = groups_there.get(&id) else { continue };
            let near = nearest(here.bench, &held, &to, rows, at.clone(), mine.clone())?;
            for (row, near) in mine.into_iter().zip(near) {
                found[row] = near;
            }
        }
        let spots: Vec<Option<Spot>> = found.iter().map(|n| n.map(|n| n.spot)).collect();
        let on = there.on(if to == "faces" { Domain::Corner } else { Domain::Point });
        let mut made = vec![];
        for value in value {
            let nearest = to == "faces" && matches!(value.kind(), ValueKind::Whole | ValueKind::Yes);
            made.push(here.column(taken(&on, value, &spots, nearest)?, value.size())?);
        }
        let vectors = |of: fn(&Near) -> Vector| flat(found.iter().map(|n| n.as_ref().map_or([0.0; 3], of)).collect());
        let far = found.iter().map(|n| n.map_or(0.0, |n| n.far as f32));
        made.extend([
            here.column(vectors(|n| n.place), 3)?,
            here.column(vectors(|n| n.normal), 3)?,
            here.column(far.collect(), 1)?,
            here.column(yes(found.iter().map(|n| n.is_some_and(|n| n.inside))), 1)?,
            here.column(yes(found.iter().map(Option::is_some)), 1)?,
        ]);
        Ok(made)
    };
    let mut asks = vec![call.place("position"), call.whole("own_group"), call.whole("group")];
    asks.extend(asked.all.iter().cloned());
    let mut kinds = asked.kinds();
    let many = kinds.len();
    let (vector, yes_no) = (ValueKind::Vector, ValueKind::Yes);
    kinds.extend([vector, vector, ValueKind::Number, yes_no, yes_no]);
    let made = Formula::looks(look, asks, &kinds);
    let mut all = vec![asked.back(&made[..many])?];
    all.extend(made[many..].iter().cloned().map(Data::Value));
    Ok(all)
}

/// For the places `at` of the rows `mine`, the nearest one on these faces, on their edges, or among these points.
fn nearest(
    bench: &Bench,
    held: &Arc<Held>,
    to: &str,
    rows: &[usize],
    at: Arc<Vec<Vector>>,
    mine: Vec<usize>,
) -> Result<Vec<Option<Near>>> {
    let (many, held) = (mine.len(), held.clone());
    match to {
        "points" => {
            let (points, rows) = (
                Points::new(rows.iter().map(|p| held.place[*p]).collect()),
                rows.to_vec(),
            );
            over(bench, many, move |i| {
                let near = points.nearest(at[mine[i]], 1);
                near.first().map(|(far, k)| Near {
                    spot: Spot::one(rows[*k]),
                    place: held.place[rows[*k]],
                    far: far.sqrt(),
                    normal: [0.0; 3],
                    inside: false,
                })
            })
        }
        "edges" => {
            let sides = rows.iter().flat_map(|face| held.sides(*face));
            let mut ends: Vec<[usize; 2]> = sides.map(|[a, b]| [a.min(b), a.max(b)]).collect();
            ends.sort_unstable();
            ends.dedup();
            let edges = EdgeLines::new(&held, ends);
            over(bench, many, move |i| {
                edges.nearest(at[mine[i]]).map(|on| Near {
                    spot: Spot::between(edges.ends[on.edge], on.share),
                    place: on.place,
                    far: on.far.sqrt(),
                    normal: [0.0; 3],
                    inside: false,
                })
            })
        }
        _ => {
            let faces = Triangles::of(&held, rows.iter().copied());
            let facing = Facing::new(&held, &faces);
            over(bench, many, move |i| {
                let p = at[mine[i]];
                faces.nearest(p).map(|on| Near {
                    spot: Spot::on(&faces, &on),
                    place: on.place,
                    far: on.far.sqrt(),
                    normal: faces.normal(on.triangle),
                    inside: facing.behind(&held, &faces, p, &on),
                })
            })
        }
    }
}

fn ray(call: &Call) -> Result<Vec<Data>> {
    let (target, asked) = (target(call)?, Asked::new(call));
    let nearest = call.word("read") == "nearest";
    let look = move |here: &Here, asks: &[Formula]| {
        let [position, direction, length, value @ ..] = asks else {
            unreachable!("asked below")
        };
        let (at, ways) = (places(here, position)?, places(here, direction)?);
        let reach = Arc::new(here.read(length)?);
        let there = Here::new(&target, here.bench, Domain::Corner);
        let faces = Triangles::new(&target.held(here.bench)?);
        let most = reach.clone();
        let hits = over(here.bench, at.len(), move |i| {
            let way = unit(ways[i], [0.0; 3]);
            let hit = (way != [0.0; 3]).then(|| faces.hit(at[i], way, f64::from(most[i])));
            hit.flatten()
                .map(|on| (Spot::on(&faces, &on), on.place, faces.normal(on.triangle), on.far))
        })?;
        let vectors = |of: fn(&(Spot, Vector, Vector, f64)) -> Vector| {
            flat(hits.iter().map(|hit| hit.as_ref().map_or([0.0; 3], of)).collect())
        };
        let far = hits.iter().zip(&*reach);
        let far = far.map(|(hit, reach)| hit.map_or(*reach, |hit| hit.3 as f32));
        let mut made = vec![
            here.column(yes(hits.iter().map(Option::is_some)), 1)?,
            here.column(vectors(|hit| hit.1), 3)?,
            here.column(vectors(|hit| hit.2), 3)?,
            here.column(far.collect(), 1)?,
        ];
        let spots: Vec<Option<Spot>> = hits.iter().map(|hit| hit.map(|hit| hit.0)).collect();
        for value in value {
            let nearest = nearest || matches!(value.kind(), ValueKind::Whole | ValueKind::Yes);
            made.push(here.column(taken(&there, value, &spots, nearest)?, value.size())?);
        }
        Ok(made)
    };
    let mut asks = vec![call.place("position"), call.vector("direction"), call.value("length")];
    asks.extend(asked.all.iter().cloned());
    let mut kinds = vec![ValueKind::Yes, ValueKind::Vector, ValueKind::Vector, ValueKind::Number];
    kinds.extend(asked.kinds());
    let made = Formula::looks(look, asks, &kinds);
    let mut all: Vec<Data> = made[..4].iter().cloned().map(Data::Value).collect();
    all.push(asked.back(&made[4..])?);
    Ok(all)
}

fn at_uv(call: &Call) -> Result<Vec<Data>> {
    let (target, asked) = (target(call)?, Asked::new(call));
    let map = call.word("map").trim().to_string();
    let there = [&target.corners, &target.points];
    ensure!(
        there.iter().any(|rows| rows.get(&map).is_some()),
        "The target has no flat map called {map}"
    );
    let look = move |here: &Here, asks: &[Formula]| {
        let flat = |mut p: Vector| {
            p[2] = 0.0;
            p
        };
        let there = Here::new(&target, here.bench, Domain::Corner);
        let map = Formula::attribute(&map, ValueKind::Vector, [0.0; 3]);
        let held = target.held(here.bench)?;
        let held = Held {
            place: places(&there, &map)?.into_iter().map(flat).collect(),
            point: (0..held.point.len()).collect(),
            ..held
        };
        let (faces, at) = (Triangles::new(&held), places(here, &asks[0])?);
        let spots = over(here.bench, at.len(), move |i| {
            let near = faces.nearest(flat(at[i])).filter(|on| on.far.sqrt() < 1e-6);
            near.map(|on| Spot::on(&faces, &on))
        })?;
        let mut made = vec![here.column(yes(spots.iter().map(Option::is_some)), 1)?];
        for value in &asks[1..] {
            let nearest = matches!(value.kind(), ValueKind::Whole | ValueKind::Yes);
            made.push(here.column(taken(&there, value, &spots, nearest)?, value.size())?);
        }
        Ok(made)
    };
    let mut asks = vec![call.vector("uv")];
    asks.extend(asked.all.iter().cloned());
    let mut kinds = vec![ValueKind::Yes];
    kinds.extend(asked.kinds());
    let made = Formula::looks(look, asks, &kinds);
    Ok(vec![asked.back(&made[1..])?, Data::Value(made[0].clone())])
}

fn at_index(call: &Call) -> Result<Vec<Data>> {
    let asked = Asked::new(call);
    let other = call.geometries("target").next().map(|_| target(call)).transpose()?;
    let (on, clamp) = (domain(call, "on"), call.on("clamp"));
    let look = move |here: &Here, asks: &[Formula]| {
        let there = match &other {
            Some(other) => Here::new(other, here.bench, on),
            None => here.on(on),
        };
        let many = there.many() as i64;
        let row = |i: i64| match clamp {
            true => (many > 0).then(|| i.clamp(0, many - 1)),
            false => (0..many).contains(&i).then_some(i),
        };
        let rows: Vec<Option<usize>> = here
            .whole(&asks[0])?
            .into_iter()
            .map(|i| row(i).map(|i| i as usize))
            .collect();
        let column = |value: &Formula| {
            let (size, all) = (value.size(), there.read(value)?);
            let of = |k: usize, row: &Option<usize>| row.map_or(0.0, |row| all[row * size + k]);
            let made = rows.iter().flat_map(|row| (0..size).map(move |k| of(k, row)));
            here.column(made.collect(), size)
        };
        asks[1..].iter().map(column).collect::<Result<Vec<Column>>>()
    };
    let mut asks = vec![call.whole("index")];
    asks.extend(asked.all.iter().cloned());
    let made = Formula::looks(look, asks, &asked.kinds());
    Ok(vec![asked.back(&made)?])
}

fn on_domain(call: &Call) -> Result<Vec<Data>> {
    let (asked, on) = (Asked::new(call), domain(call, "on"));
    let look = move |here: &Here, asks: &[Formula]| {
        let columns = here.on(on).columns(asks)?;
        let carried = |column: &Column| here.geometry.carried(here.bench, column, on, here.domain);
        columns.iter().map(carried).collect::<Result<Vec<Column>>>()
    };
    let made = Formula::looks(look, asked.all.clone(), &asked.kinds());
    Ok(vec![asked.back(&made)?])
}

/// For each row those next to it: points joined by an edge, faces that share one. A face that shares two counts twice.
fn next_to(held: &Held, on: Domain, many: usize) -> Vec<Vec<usize>> {
    let (edges, mut all) = (held.edges(), vec![vec![]; many]);
    if on == Domain::Point {
        for [a, b] in edges.ends.into_iter().filter(|[a, b]| a != b) {
            all[a].push(b);
            all[b].push(a);
        }
        return all;
    }
    let mut round: Vec<Vec<usize>> = vec![vec![]; edges.ends.len()];
    edges.sides.iter().for_each(|[edge, face]| round[*edge].push(*face));
    for faces in round {
        for (i, a) in faces.iter().enumerate() {
            let others = faces.iter().enumerate().filter(|(j, b)| i != *j && a != *b);
            all[*a].extend(others.map(|(_, b)| *b));
        }
    }
    all
}

fn blur(call: &Call) -> Result<Vec<Data>> {
    let asked = Asked::new(call);
    let look = |here: &Here, asks: &[Formula]| {
        let [times, weight, value @ ..] = asks else {
            unreachable!("asked below")
        };
        ensure!(
            matches!(here.domain, Domain::Point | Domain::Face),
            "Blur works on points or faces, not on each {}",
            here.domain.said()
        );
        let times = here.whole(times)?.into_iter().max().unwrap_or(0);
        let weight: Vec<f64> = here.read(weight)?.into_iter().map(|w| f64::from(w).max(0.0)).collect();
        let next = Arc::new(next_to(&here.geometry.held(here.bench)?, here.domain, here.many()));
        let weight = Arc::new(weight);
        let mut made = vec![];
        for value in value {
            let size = value.size();
            let mut all = Arc::new(wide(&here.read(value)?, size));
            for _ in 0..times {
                let (old, next, weight) = (all.clone(), next.clone(), weight.clone());
                all = Arc::new(over(here.bench, old.len(), move |i| {
                    let share = 1.0 / (1.0 + weight[i] * next[i].len() as f64);
                    let round = |k: usize| next[i].iter().map(|j| old[*j][k]).sum::<f64>();
                    std::array::from_fn(|k| (old[i][k] + weight[i] * round(k)) * share)
                })?);
            }
            let turns = value.kind() == ValueKind::Rotation;
            let rows = all.iter().flat_map(|row| {
                let long = row.iter().map(|x| x * x).sum::<f64>().sqrt().max(1e-30);
                let by = if turns { long } else { 1.0 };
                row.map(|x| (x / by) as f32).into_iter().take(size)
            });
            made.push(here.column(rows.collect(), size)?);
        }
        Ok(made)
    };
    let mut asks = vec![call.whole("times"), call.value("weight")];
    asks.extend(asked.all.iter().cloned());
    let made = Formula::looks(look, asks, &asked.mixed_kinds());
    Ok(vec![asked.back(&made)?])
}

type Row = [f64; 4];

fn wide(all: &[f32], size: usize) -> Vec<Row> {
    let row = |row: &[f32]| std::array::from_fn(|k| row.get(k).map_or(0.0, |x| f64::from(*x)));
    all.chunks(size).map(row).collect()
}

fn narrow(all: &[Row], size: usize) -> Vec<f32> {
    all.iter()
        .flat_map(|row| row.map(|x| x as f32).into_iter().take(size))
        .collect()
}

fn accumulate(call: &Call) -> Result<Vec<Data>> {
    let asked = Asked::or(call, 1.0.into());
    if asked.is_matrix {
        return chained(call, &asked);
    }
    let kind = match asked.all[0].kind() {
        ValueKind::Yes => ValueKind::Whole,
        kind => kind,
    };
    let look = |here: &Here, asks: &[Formula]| {
        let (size, ids) = (asks[1].size(), here.whole(&asks[0])?);
        let all = wide(&here.read(&asks[1])?, size);
        let [mut with, mut without, mut total] = [(); 3].map(|()| vec![[0.0; 4]; all.len()]);
        for rows in groups(&ids).into_values() {
            let mut sum: Row = [0.0; 4];
            for row in &rows {
                without[*row] = sum;
                sum = std::array::from_fn(|k| sum[k] + all[*row][k]);
                with[*row] = sum;
            }
            rows.iter().for_each(|row| total[*row] = sum);
        }
        let columns = [with, without, total].map(|all| here.column(narrow(&all, size), size));
        columns.into_iter().collect::<Result<Vec<Column>>>()
    };
    let asks = vec![call.whole("group"), asked.all[0].clone()];
    values(Formula::look(look, asks, [kind; 3]))
}

/// Matrices one after another, a chain of moves.
fn chained(call: &Call, asked: &Asked) -> Result<Vec<Data>> {
    let look = |here: &Here, asks: &[Formula]| {
        let ids = here.whole(&asks[0])?;
        let parts = asks[1..].iter().map(|row| Ok(wide(&here.read(row)?, 4)));
        let parts = parts.collect::<Result<Vec<Vec<Row>>>>()?;
        let none = || vec![vec![[0.0; 4]; ids.len()]; 4];
        let mut made = [none(), none(), none()];
        let mut put = |which: usize, at: usize, m: &[Row; 4]| (0..4).for_each(|r| made[which][r][at] = m[r]);
        for rows in groups(&ids).into_values() {
            let mut now: [Row; 4] = std::array::from_fn(|r| std::array::from_fn(|c| f64::from(u8::from(r == c))));
            for row in &rows {
                put(1, *row, &now);
                let cell = |r: usize, c: usize| (0..4).map(|k| now[r][k] * parts[k][*row][c]).sum();
                now = std::array::from_fn(|r| std::array::from_fn(|c| cell(r, c)));
                put(0, *row, &now);
            }
            rows.iter().for_each(|row| put(2, *row, &now));
        }
        let all = made.iter().flatten().map(|all| here.column(narrow(all, 4), 4));
        all.collect::<Result<Vec<Column>>>()
    };
    let mut asks = vec![call.whole("group")];
    asks.extend(asked.all.iter().cloned());
    let made = Formula::looks(look, asks, &[ValueKind::Several(4); 12]);
    made.chunks(4).map(|rows| asked.back(rows)).collect()
}

fn statistics(call: &Call) -> Result<Vec<Data>> {
    let asked = Asked::new(call);
    if asked.is_matrix {
        bail!("This takes a number or a vector, not a matrix");
    }
    let look = |here: &Here, asks: &[Formula]| {
        let (size, ids) = (asks[1].size(), here.whole(&asks[0])?);
        let all = wide(&here.read(&asks[1])?, size);
        let mut made: [Vec<Row>; 6] = [(); 6].map(|()| vec![[0.0; 4]; all.len()]);
        for rows in groups(&ids).into_values() {
            let many = rows.len() as f64;
            let mut each = [[0.0; 4]; 6];
            for k in 0..size {
                let mut of: Vec<f64> = rows.iter().map(|row| all[*row][k]).collect();
                let mean = of.iter().sum::<f64>() / many;
                let spread = of.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / many;
                of.sort_unstable_by(f64::total_cmp);
                let middle = 0.5 * (of[(of.len() - 1) / 2] + of[of.len() / 2]);
                let found = [mean, middle, of[0], of[of.len() - 1], spread.sqrt(), spread];
                each.iter_mut().zip(found).for_each(|(row, x)| row[k] = x);
            }
            for (all, each) in made.iter_mut().zip(each) {
                rows.iter().for_each(|row| all[*row] = each);
            }
        }
        let columns = made.iter().map(|all| here.column(narrow(all, size), size));
        columns.collect::<Result<Vec<Column>>>()
    };
    let kind = match asked.all[0].kind() {
        kind if kind.size() == 3 => kind,
        kind if kind.size() == 1 => ValueKind::Number,
        kind => ValueKind::Several(kind.size()),
    };
    let asks = vec![call.whole("group"), asked.all[0].clone()];
    values(Formula::look(look, asks, [kind; 6]))
}

fn cluster(call: &Call) -> Result<Vec<Data>> {
    let chained = call.word("how") != "round one";
    let look = move |here: &Here, asks: &[Formula]| {
        let at = places(here, &asks[0])?;
        let (reach, ids) = (here.read(&asks[1])?, here.whole(&asks[2])?);
        let only = here.mask(asks.get(3))?;
        let counts = |row: &usize| only.as_ref().is_none_or(|only| only[*row]);
        let reach = (0..at.len()).filter(counts).map(|row| reach[row]);
        let reach = f64::from(reach.fold(f32::MIN, f32::max));
        let mut made: Vec<usize> = (0..at.len()).collect();
        for mut rows in groups(&ids).into_values().filter(|_| reach >= 0.0) {
            rows.retain(counts);
            let place: Vec<Vector> = rows.iter().map(|row| at[*row]).collect();
            let points = Points::new(place.clone());
            // in the order of their numbers: one that nobody has taken takes every free one within reach
            let mut first: Vec<Option<usize>> = vec![None; rows.len()];
            for i in 0..rows.len() {
                if first[i].is_some() {
                    continue;
                }
                first[i] = Some(i);
                let mut from = vec![i];
                while let Some(now) = from.pop() {
                    points.within(place[now], reach, |other| {
                        if first[other].is_none() {
                            first[other] = Some(i);
                            if chained {
                                from.push(other);
                            }
                        }
                    });
                }
            }
            for (row, first) in rows.iter().zip(first) {
                made[*row] = rows[first.expect("all are taken now")];
            }
        }
        Ok(vec![here.column(made.into_iter().map(|i| i as f32).collect(), 1)?])
    };
    let mut asks = vec![call.place("position"), call.value("distance"), call.whole("group")];
    asks.extend(call.wired("where", ValueKind::Yes));
    values(Formula::look(look, asks, [ValueKind::Whole]))
}
