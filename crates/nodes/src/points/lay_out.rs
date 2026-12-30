// SPDX-License-Identifier: GPL-3.0-or-later
//! Copies laid out: on the parts of a shape, in rows, rings and grids, along curves, and each varied by chance.

use std::sync::Arc;

use anyhow::{Result, anyhow, ensure};
use orrastra_geometry::copies::{Copy, NO_TURN, Turn, both, turned};
use orrastra_geometry::random::Random;
use orrastra_geometry::vector::{Vector, cross, dot, less, long, plus, times};
use orrastra_geometry::{Build, Column, Cuts, Domain, Geometry, Held, Here, Ids, Lines, Take, ValueKind};

use super::change::{close, turn_by, turn_round};
use super::code;
use super::copies::{moved, sized};
use crate::{Call, Data, NodeCode, Sort};

pub(super) const CODES: &[NodeCode] = &[
    code("copies_array", Sort::Rows, array),
    code("copies_on_parts", Sort::Whole(shape_needs), on_parts),
    code("copies_vary", Sort::Rows, vary),
];

const UP: Vector = [0.0, 0.0, 1.0];

/// Where a copy is, how it is turned and sized.
type Place = (Vector, Turn);

const HERE: Place = ([0.0; 3], NO_TURN);

/// `b`, as `a` has it.
fn within(a: &Place, b: &Place) -> Place {
    (plus(a.0, turned(&a.1, b.0), 1.0), both(&a.1, &b.1))
}

/// As long as 1; `other` for one that is hardly there.
fn short(v: Vector, other: Vector) -> Vector {
    let size = long(v);
    if size < 1e-10 { other } else { times(v, 1.0 / size) }
}

/// The settings that vary copies by chance. Each of `many` has numbers of its own.
struct Vary {
    many: u64,
    from: Random,
    by: Vector,
    turn: Vector,
    scale: f64,
    together: bool,
    flip: Vector,
}

impl Vary {
    fn new(call: &Call, many: u64) -> Vary {
        Vary {
            many,
            from: Random::new(&[call.number("seed") as u64]),
            by: call.numbers("vary_move"),
            turn: call.numbers("vary_turn"),
            scale: call.number("vary_scale"),
            together: call.word("vary_axes") == "together",
            flip: ["flip_x", "flip_y", "flip_z"].map(|id| call.number(id)),
        }
    }

    fn at(&self, row: u64) -> Place {
        // four draws for all, one after the other, of three numbers for each
        let draw = |which: u64| {
            let mut random = self.from.clone();
            random.skip(3 * (self.many * which + row));
            random.numbers::<3>()
        };
        let either = |which| draw(which).map(|x| 2.0 * x - 1.0);
        let (by, turn, mut size, flip) = (either(0), either(1), either(2), draw(3));
        if self.together {
            size = [size[0]; 3];
        }
        let scale = std::array::from_fn(|k| {
            let size = (1.0 + self.scale * size[k]).max(1e-4);
            if flip[k] < self.flip[k] { -size } else { size }
        });
        let turn = turn_by(std::array::from_fn(|k| turn[k] * self.turn[k]));
        (std::array::from_fn(|k| by[k] * self.by[k]), sized(&turn, scale))
    }
}

/// Moves, turns, scales and mirrors every copy by chance, within limits.
fn vary(call: &Call) -> Result<Vec<Data>> {
    let varied = Vary::new(call, call.with_copies("geometry")?.points.many());
    let own = call.word("along") == "own";
    moved(call, vec![], move |row, copy| {
        let by = varied.at(row.row);
        let (place, turn) = match own {
            true => within(&(copy.place, copy.turn), &by),
            // along the axes of the scene, and round the middle of each copy
            false => (plus(copy.place, by.0, 1.0), both(&by.1, &copy.turn)),
        };
        Copy { place, turn, ..copy }
    })
}

fn things(call: &Call, what: &str) -> Result<Vec<Arc<Geometry>>> {
    let some = |g: &&Arc<Geometry>| g.points.many() > 0;
    let things: Vec<_> = call.geometries("things").filter(some).cloned().collect();
    ensure!(!things.is_empty(), "Wire what to {what} into things");
    Ok(things)
}

/// Copies in these places. The number of each is its id, and stays when others are left out.
fn copies_at(
    call: &Call,
    places: &[Place],
    (things, which): (Vec<Arc<Geometry>>, Vec<i64>),
    (name, numbers): (&str, Vec<i64>),
) -> Result<Geometry> {
    let mut numbered = places
        .iter()
        .flat_map(|(place, turn)| place.iter().chain(turn.iter().flatten()));
    ensure!(
        numbered.all(|x| (*x as f32).is_finite()),
        "Some copies get too large or too far away; use fewer of them, or a scale nearer to 1"
    );
    let cuts = Cuts::even(places.len() as u64);
    let place = places.iter().flat_map(|(place, _)| place.map(|x| x as f32)).collect();
    let points = Geometry::points(Column::from_vec(call.bench, &cuts, 3, place)?, cuts.clone());
    let turns: Vec<Turn> = places.iter().map(|(_, turn)| *turn).collect();
    let mut made = points.standing_for(call.bench, things, which, &turns)?;
    let numbers = Column::from_vec(call.bench, &cuts, 1, numbers)?;
    made.points.ids = Ids::Kept(numbers.clone());
    made.points.set(name, numbers);
    Ok(made)
}

fn shape_needs(call: &Call) -> Result<u64> {
    let one = call.geometries("shape").next();
    Ok(one.map_or(0, |g| g.held_needs(32)))
}

/// A turn whose up is `z` and whose x is as near `x` as it can be.
fn facing(z: Vector, x: Vector) -> Turn {
    let z = short(z, UP);
    let mut x = plus(x, z, -dot(x, z));
    if long(x) < 1e-6 {
        x = cross([0.0, 1.0, 0.0], z).map(|k| k + 1e-12);
    }
    let x = short(x, x);
    let y = cross(z, x);
    std::array::from_fn(|i| [x[i], y[i], z[i]])
}

/// Something a copy goes on.
struct Part {
    at: Vector,
    up: Vector,
    side: Vector,
    /// Of the face, where there is one.
    area: Option<f64>,
    /// The rows whose values it takes: its own, or the two ends of an edge.
    rows: [usize; 2],
}

/// A copy on every point, edge, face or corner of a shape.
fn on_parts(call: &Call) -> Result<Vec<Data>> {
    let shape = call.geometry("shape")?;
    let things = things(call, "copy")?;
    let on = match call.word("on") {
        "points" | "edges" => Domain::Point,
        "corners" => Domain::Corner,
        _ => Domain::Face,
    };
    let here = Here::new(&shape, call.bench, on);
    let pick = call.wired("pick", ValueKind::Whole);
    let pick = here.whole(&pick.unwrap_or_else(|| call.value("pick").to(ValueKind::Whole)))?;
    let scale = here.rows_of::<3>(&call.vector("scale"))?;
    let only = here.mask(call.wired("where", ValueKind::Yes).as_ref())?;
    let held = shape.held(call.bench)?;
    let normals = |on: Domain| -> Result<Vec<Vector>> {
        Ok(match shape.seen_from(call.bench, on, "N")? {
            Some(n) => {
                let n = n.all::<f32>()?;
                n.as_chunks::<3>().0.iter().map(|n| n.map(f64::from)).collect()
            }
            None => vec![UP; shape.rows(on).many() as usize],
        })
    };
    let parts: Vec<Part> = match call.word("on") {
        "points" => {
            let point = |(i, up): (usize, Vector)| Part {
                at: held.place[i],
                up,
                side: [1.0, 0.0, 0.0],
                area: None,
                rows: [i, i],
            };
            normals(Domain::Point)?.into_iter().enumerate().map(point).collect()
        }
        "edges" => on_edges(call, &held)?,
        "corners" => on_corners(call, &held, &normals(Domain::Face)?),
        _ => {
            let face = |(i, up): (usize, Vector)| {
                let points = held.points(i);
                let side = match points {
                    [a, b, ..] => less(held.place[*b], held.place[*a]),
                    _ => [0.0; 3],
                };
                Part {
                    at: held.middle(i),
                    up,
                    side,
                    area: Some(long(held.normal(i)) / 2.0),
                    rows: [i, i],
                }
            };
            normals(Domain::Face)?.into_iter().enumerate().map(face).collect()
        }
    };
    let (align, by_area) = (call.on("align"), call.on("by_area"));
    let (times_area, lift) = (call.number("area_times"), call.number("lift"));
    let mut random = Random::new(&[call.number("seed") as u64, 7]);
    let by_chance = call.on("random_pick");
    let varied = Vary::new(call, parts.len() as u64);
    let many = things.len() as i64;
    let (mut places, mut which, mut numbers) = (vec![], vec![], vec![]);
    for (i, part) in parts.iter().enumerate() {
        let [a, b] = part.rows;
        let pick = match by_chance {
            true => i64::from(random.whole(many as u32)),
            false if pick[a] < 0 => i as i64,
            false => pick[a],
        };
        if only.as_ref().is_some_and(|only| !only[a] || !only[b]) {
            continue;
        }
        let mut size = std::array::from_fn(|k| (f64::from(scale[a][k]) + f64::from(scale[b][k])) / 2.0);
        if let (true, Some(area)) = (by_area, part.area) {
            size = times(size, area.sqrt() * times_area);
        }
        let turn = if align { facing(part.up, part.side) } else { NO_TURN };
        let place = (plus(part.at, short(part.up, UP), lift), sized(&turn, size));
        places.push(within(&place, &varied.at(i as u64)));
        which.push(pick % many);
        numbers.push(i as i64);
    }
    let made = copies_at(call, &places, (things, which), ("part", numbers))?;
    Ok(vec![match call.on("keep") {
        true => Geometry::joined(call.bench, &[shape.into_owned(), made])?.into(),
        false => made.into(),
    }])
}

fn on_corners(call: &Call, held: &Held, normals: &[Vector]) -> Vec<Part> {
    let (share, far, even) = (call.number("inward"), call.number("inward_m"), call.on("even"));
    let mut parts = vec![];
    for (face, up) in normals.iter().enumerate() {
        let points = held.points(face);
        let (middle, area) = (held.middle(face), long(held.normal(face)) / 2.0);
        let place = |k: usize| held.place[points[k % points.len()]];
        for k in 0..points.len() {
            let here = place(k);
            let side = less(place(k + 1), here);
            let into = less(middle, here);
            let by = if even {
                // along the line that halves the corner, as far from both edges
                let short = |v: Vector| times(v, 1.0 / long(v).max(1e-12));
                let (a, b) = (short(side), short(less(place(k + points.len() - 1), here)));
                let half = self::short(plus(a, b, 1.0), self::short(into, [0.0; 3]));
                let sin = ((1.0 - dot(a, b)) / 2.0).clamp(1e-4, 1.0).sqrt();
                times(half, far / sin)
            } else {
                times(into, far.min(long(into)) / long(into).max(1e-12))
            };
            let row = parts.len();
            parts.push(Part {
                at: plus(plus(here, into, share), by, 1.0),
                up: *up,
                side,
                area: Some(area),
                rows: [row, row],
            });
        }
    }
    parts
}

fn on_edges(call: &Call, held: &Held) -> Result<Vec<Part>> {
    let (edges, every) = (held.edges(), call.number("every"));
    let mut ups = vec![[0.0; 3]; edges.ends.len()];
    for [edge, face] in &edges.sides {
        ups[*edge] = plus(ups[*edge], held.normal(*face), 1.0);
    }
    let along = |[a, b]: [usize; 2]| less(held.place[b], held.place[a]);
    let many = |ends: &[usize; 2]| match every > 0.0 {
        true => ((long(along(*ends)) / every + 1e-9) as u64).max(1),
        false => 1,
    };
    let all = edges.ends.iter().fold(0u64, |sum, ends| sum.saturating_add(many(ends)));
    call.bench.needs(all.saturating_mul(250))?;
    let mut parts = Vec::with_capacity(all as usize);
    for (ends, up) in edges.ends.iter().zip(ups) {
        let (many, side) = (many(ends), along(*ends));
        for k in 0..many {
            parts.push(Part {
                at: plus(held.place[ends[0]], side, (k as f64 + 0.5) / many as f64),
                up,
                side,
                area: None,
                rows: *ends,
            });
        }
    }
    Ok(parts)
}

/// Copies in a row, a ring, a grid or along curves.
fn array(call: &Call) -> Result<Vec<Data>> {
    let things = things(call, "repeat")?;
    let places = match call.word("layout") {
        "circle" => circle(call)?,
        "curve" => along_curves(call)?,
        "grid" => grid(call)?,
        _ => line(call, &things[0])?,
    };
    let many = places.len();
    let varied = Vary::new(call, many as u64);
    let ends = call.on("vary_ends");
    let first = call.number("first") as usize;
    let last = many.saturating_sub(call.number("last") as usize);
    let rows = first.min(last)..last;
    let varied = rows.clone().map(|i| match !ends && (i == 0 || i + 1 == many) {
        true => places[i],
        false => within(&places[i], &varied.at(i as u64)),
    });
    let varied: Vec<Place> = varied.collect();
    let which = rows.clone().map(|i| (i % things.len()) as i64).collect();
    let made = copies_at(call, &varied, (things, which), ("id", rows.map(|i| i as i64).collect()))?;
    let join = call.number("join");
    Ok(vec![match join > 0.0 {
        true => welded(call, &made.real(call.bench)?, join)?.into(),
        false => made.into(),
    }])
}

/// Points this close become one in their middle, which has the attributes of the first.
fn welded(call: &Call, geometry: &Geometry, reach: f64) -> Result<Geometry> {
    let held = geometry.held(call.bench)?;
    let rows: Vec<u64> = (0..held.place.len() as u64).collect();
    let to = close(call.bench, &held.place, &rows, reach, true)?;
    let mut new = vec![0; to.len()];
    let (mut first, mut places) = (vec![], vec![]);
    for (i, root) in to.iter().enumerate() {
        if *root == i {
            new[i] = first.len();
            first.push(i as u64);
            places.push(([0.0; 3], 0.0));
        }
        new[i] = new[*root];
        let (sum, many) = &mut places[new[i]];
        *sum = plus(*sum, held.place[i], 1.0);
        *many += 1.0;
    }
    let build = Build {
        points: Take::These(first),
        corners: Take::All,
        faces: Take::All,
        point: held.point.iter().map(|p| new[*p] as u64).collect(),
        start: held.start.iter().map(|s| *s as u64).collect(),
        closed: held.closed,
    };
    let mut made = geometry.rebuilt(call.bench, build)?;
    let places = places.iter().flat_map(|(sum, many)| sum.map(|x| (x / many) as f32));
    let places = Column::from_vec(call.bench, &made.points.cuts, 3, places.collect())?;
    made.points.set("P", places);
    Ok(made)
}

/// A turn as the axis it goes round, as long as its angle.
fn axis_of(m: &Turn) -> Vector {
    // the biggest part of its quaternion first, for the others are divided by it
    let sum = m[0][0] + m[1][1] + m[2][2];
    let parts = [m[0][0], m[1][1], m[2][2], sum];
    let most = (0..4).fold(0, |most, i| if parts[i] > parts[most] { i } else { most });
    let mut q = [0.0; 4];
    if most == 3 {
        q = [m[2][1] - m[1][2], m[0][2] - m[2][0], m[1][0] - m[0][1], 1.0 + sum];
    } else {
        let (i, j, k) = (most, (most + 1) % 3, (most + 2) % 3);
        q[i] = 1.0 - sum + 2.0 * m[i][i];
        q[j] = m[j][i] + m[i][j];
        q[k] = m[k][i] + m[i][k];
        q[3] = m[k][j] - m[j][k];
    }
    let sign = if q[3] < 0.0 { -1.0 } else { 1.0 };
    let axis = [q[0], q[1], q[2]].map(|x| x * sign);
    let sin = long(axis);
    if sin < 1e-300 {
        return [0.0; 3];
    }
    times(axis, 2.0 * sin.atan2(q[3] * sign) / sin)
}

/// The turn round an axis by its length.
fn turn_of(axis: Vector) -> Turn {
    let angle = long(axis);
    let [x, y, z] = times(axis, 1.0 / angle.max(1e-300));
    let (sin, cos) = angle.sin_cos();
    let rest = 1.0 - cos;
    [
        [cos + x * x * rest, x * y * rest - z * sin, x * z * rest + y * sin],
        [y * x * rest + z * sin, cos + y * y * rest, y * z * rest - x * sin],
        [z * x * rest - y * sin, z * y * rest + x * sin, cos + z * z * rest],
    ]
}

/// Room for this many places. Fails when there is none.
fn room(call: &Call, many: u64) -> Result<Vec<Place>> {
    call.bench.needs(many.saturating_mul(3 * size_of::<Place>() as u64))?;
    Ok(Vec::with_capacity(many as usize))
}

fn line(call: &Call, thing: &Geometry) -> Result<Vec<Place>> {
    let [low, high] = thing.bounds(call.bench)?.unwrap_or_default();
    let times_size = call.numbers::<3>("times");
    let by: Vector = call.numbers("move");
    let by = std::array::from_fn(|k| by[k] + times_size[k] * (f64::from(high[k]) - f64::from(low[k])));
    let mut step = (by, sized(&turn_by(call.numbers("turn")), call.numbers("scale")));
    if let Some(steps) = call.geometries("steps").next() {
        // where the first copy in there is
        for i in 0..steps.points.cuts.blocks() {
            if let Some(copy) = steps.copies_in(i)?.into_iter().find(|copy| copy.thing.is_some()) {
                step = (copy.place, copy.turn);
                break;
            }
        }
    }
    let whole = call.word("ends") == "the whole row";
    let mut many = call.number("count") as u64;
    if call.word("by") == "distance" {
        let (far, distance) = (long(step.0), call.number("distance"));
        if whole {
            many = ((far / distance + 1e-9) as u64).saturating_add(1);
        } else if far > 0.0 {
            step.0 = times(step.0, distance / far);
        }
    }
    let mut places = room(call, many)?;
    if !whole {
        let mut now = HERE;
        for _ in 0..many {
            places.push(now);
            now = within(&now, &step);
        }
        return Ok(places);
    }
    let size: Vector = std::array::from_fn(|k| long(step.1.map(|row| row[k])));
    let turn = step.1.map(|row| std::array::from_fn(|k| row[k] / size[k].max(1e-12)));
    let axis = axis_of(&turn);
    for i in 0..many {
        let share = i as f64 / many.max(2).saturating_sub(1) as f64;
        let size = size.map(|s| 1.0 + (s - 1.0) * share);
        places.push((times(step.0, share), sized(&turn_of(times(axis, share)), size)));
    }
    Ok(places)
}

fn circle(call: &Call) -> Result<Vec<Place>> {
    let sweep = call.number("sweep");
    let full = (sweep.abs() - 360.0).abs() < 1e-6;
    let many = match call.word("by") {
        "count" => call.number("count") as u64,
        _ => ((sweep.abs() / call.number("step_angle") + 1e-6) as u64 + u64::from(!full)).max(1),
    };
    let axis = match call.word("axis") {
        "x" => 0,
        "y" => 1,
        _ => 2,
    };
    let (radius, align, each) = (
        call.number("radius"),
        call.on("align"),
        call.word("ends") == "each step",
    );
    let (turn, scale) = (call.numbers::<3>("turn"), call.numbers::<3>("scale"));
    let mut places = room(call, many)?;
    for i in 0..many {
        let angle = sweep.to_radians() * i as f64 / (if full { many } else { many - 1 }).max(1) as f64;
        let mut place = HERE;
        place.0[(axis + 1) % 3] = angle.cos() * radius;
        place.0[(axis + 2) % 3] = angle.sin() * radius;
        if align {
            let mut round = [0.0; 3];
            round[axis] = angle;
            place.1 = turn_round(round);
        }
        let share = if each {
            i as f64
        } else {
            i as f64 / many.max(2).saturating_sub(1) as f64
        };
        let own = sized(&turn_by(times(turn, share)), scale.map(|s| s.powf(share)));
        places.push((place.0, both(&place.1, &own)));
    }
    Ok(places)
}

fn grid(call: &Call) -> Result<Vec<Place>> {
    let many = ["count", "columns", "layers"].map(|id| call.number(id) as u64);
    let gap = call.numbers::<3>("gap");
    let mut places = room(call, many[0].saturating_mul(many[1]).saturating_mul(many[2]))?;
    for i in 0..many[0] {
        for j in 0..many[1] {
            let row = (0..many[2]).map(|k| [i, j, k]);
            places.extend(row.map(|at| (std::array::from_fn(|a| at[a] as f64 * gap[a]), NO_TURN)));
        }
    }
    Ok(places)
}

/// How many copies go on each line, when all share `count` by their length.
fn shared(lengths: &[f64], count: u64) -> Vec<u64> {
    let all = lengths.iter().sum::<f64>().max(1e-12);
    let share: Vec<f64> = lengths.iter().map(|l| l / all * count as f64).collect();
    let mut many: Vec<u64> = share.iter().map(|s| *s as u64).collect();
    // what is left goes to those that lost the most
    let lost = |i: usize| share[i] - many[i] as f64;
    let mut order: Vec<usize> = (0..many.len()).collect();
    order.sort_by(|a, b| lost(*b).total_cmp(&lost(*a)));
    let left = count.saturating_sub(many.iter().sum()) as usize;
    order.truncate(left);
    order.into_iter().for_each(|i| many[i] += 1);
    many
}

fn along_curves(call: &Call) -> Result<Vec<Place>> {
    let curve = call.geometry("curve");
    let curve = curve.map_err(|_| anyhow!("Wire the curves to follow into curve"))?;
    ensure!(
        curve.faces.many() > 0,
        "It needs curves: Curve Shape, Line, or Mesh to Curve"
    );
    call.bench.needs(curve.held_needs(16))?;
    let lines = curve.held(call.bench)?.lines();
    let lengths: Vec<f64> = (0..lines.many()).map(|line| lines.length(line)).collect();
    let (count, distance) = (call.number("count") as u64, call.number("distance"));
    let by_distance = call.word("by") == "distance";
    let many: Vec<u64> = match (by_distance, call.on("per_curve")) {
        (true, _) => lengths.iter().map(|l| (l / distance + 1e-9) as u64 + 1).collect(),
        (_, true) => vec![count; lengths.len()],
        _ => shared(&lengths, count),
    };
    let mut places = room(call, many.iter().fold(0, |sum: u64, many| sum.saturating_add(*many)))?;
    let align = call.on("align");
    for (line, many) in many.into_iter().enumerate() {
        let steps = lines.steps(line);
        if steps.is_empty() {
            continue;
        }
        let (ways, sides) = frames(&lines, line);
        // on a ring the last is not laid on the first
        let ring = long(less(lines.place[steps.start], lines.place[steps.end - 1])) < 1e-9;
        let gaps = if ring { many } else { many.max(1) - 1 };
        for k in 0..many {
            let far = match by_distance {
                true => k as f64 * distance,
                false => lengths[line] * k as f64 / gaps.max(1) as f64,
            };
            let at = lines.at(line, far);
            let mut place = (at.mix(&lines.place), NO_TURN);
            if align {
                let mix = |all: &[Vector]| {
                    let [a, b] = [at.from, at.to].map(|i| all[i - steps.start]);
                    plus(times(a, 1.0 - at.share), b, at.share)
                };
                let way = short(mix(&ways), [0.0; 3]);
                let side = mix(&sides);
                let side = short(plus(side, way, -dot(side, way)), [0.0; 3]);
                let other = cross(way, side);
                place.1 = std::array::from_fn(|i| [way[i], side[i], other[i]]); // x runs along the curve
            }
            places.push(place);
        }
    }
    Ok(places)
}

/// Which way a line runs at each step, and a side that is carried along it without twist (double reflection: Wang and others,
/// 2008).
fn frames(lines: &Lines, line: usize) -> (Vec<Vector>, Vec<Vector>) {
    let short = |v: Vector| times(v, 1.0 / long(v).max(1e-12));
    let ways: Vec<Vector> = lines.ways(line).into_iter().map(short).collect();
    let place = &lines.place[lines.steps(line)];
    let up = if ways[0][2].abs() < 0.9 { UP } else { [1.0, 0.0, 0.0] };
    let mut side = cross(up, ways[0]);
    if long(side) < 1e-6 {
        side = cross([1.0, 0.0, 0.0], ways[0]).map(|x| x + 1e-9);
    }
    let mut sides = vec![short(side)];
    let mirrored = |v: Vector, at: Vector| plus(v, at, -2.0 * dot(at, v) / dot(at, at).max(1e-12));
    for k in 1..ways.len() {
        let step = less(place[k], place[k - 1]);
        let (side, way) = (mirrored(sides[k - 1], step), mirrored(ways[k - 1], step));
        let side = mirrored(side, less(ways[k], way));
        sides.push(short(plus(side, ways[k], -dot(side, ways[k]))));
    }
    (ways, sides)
}
