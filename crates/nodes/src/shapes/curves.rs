// SPDX-License-Identifier: GPL-3.0-or-later
//! Shapes made along curves, from outlines and on points.

use anyhow::{Context, Result, bail, ensure};
use orrastra_field::nurbs::{MOST_ORDER, check_knots, curve_at, end_knots};
use orrastra_field::outline::straight_line;
use orrastra_field::{Bend, Change, Contour, Profile, ShapeKind, Spot, Stop, Sweep, turned};
use orrastra_geometry::Geometry;
use orrastra_scene::Value;

use super::wire::{OFF, Wire, bends, dot};
use super::{P3, ZERO, all, change, list, made, shape, straight};
use crate::{Call, Data};

/// How far size and tilt may be from what they are between two stops, in the size and in radians.
const UNEVEN: f64 = 2e-3;
/// Two ways this near, in radians, are one.
const SAME: f64 = 1e-4;

/// A control point of a curve.
#[derive(Clone)]
struct Knot {
    at: P3,
    left: P3,
    right: P3,
    handle: String,
    radius: f64,
    tilt: f64,
    weight: f64,
}

fn add(a: P3, b: P3, by: f64) -> P3 {
    std::array::from_fn(|i| a[i] + b[i] * by)
}

fn cross(a: P3, b: P3) -> P3 {
    std::array::from_fn(|i| a[(i + 1) % 3] * b[(i + 2) % 3] - a[(i + 2) % 3] * b[(i + 1) % 3])
}

fn far(a: P3, b: P3) -> f64 {
    let d = add(b, a, -1.0);
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

/// The control points of a spline, as Curve mode writes them down or only their places.
fn knots(text: &str) -> Result<Vec<Knot>> {
    let read = |i: usize, value: &Value| {
        let map = match value {
            Value::Map(map) => Some(map),
            _ => None,
        };
        let place = |id: &str| map.and_then(|map| map.get(id)).map(Value::numbers::<3>);
        let number = |id: &str, without| match map.and_then(|map| map.get(id)) {
            Some(value) => value.number(),
            None => Some(without),
        };
        let parts = || -> Option<Knot> {
            let at = if map.is_some() { place("co")?? } else { value.numbers()? };
            Some(Knot {
                at,
                left: place("left").unwrap_or(Some(at))?,
                right: place("right").unwrap_or(Some(at))?,
                handle: map.and_then(|map| map.text("handle")).map_or("auto", |h| h).into(),
                radius: number("radius", 1.0)?,
                tilt: number("tilt", 0.0)?,
                weight: number("weight", 1.0)?,
            })
        };
        let knot = parts().with_context(|| format!("Point {i} of the curve can't be read"))?;
        ensure!(knot.radius >= 0.0, "Point {i} of the curve needs a radius of 0 or more");
        ensure!(knot.weight > 0.0, "Point {i} of the curve needs a weight above 0");
        Ok(knot)
    };
    list(text)?
        .iter()
        .enumerate()
        .map(|(i, value)| read(i, value))
        .collect()
}

/// Sets the handles that follow the points beside them, by Blender's rules.
fn set_handles(all: &mut [Knot], round: bool) {
    let many = all.len();
    let places: Vec<P3> = all.iter().map(|k| k.at).collect();
    for (i, knot) in all.iter_mut().enumerate() {
        let at = knot.at;
        let before = (i > 0 || round).then(|| places[(i + many - 1) % many]);
        let after = (i + 1 < many || round).then(|| places[(i + 1) % many]);
        let third = |to: Option<P3>| to.map_or(at, |to| add(at, add(to, at, -1.0), 1.0 / 3.0));
        match &*knot.handle {
            "vector" => (knot.left, knot.right) = (third(before), third(after)),
            "auto" => {
                let opposite = |p: P3| add(add(at, at, 1.0), p, -1.0);
                let a = before.or(after.map(opposite)).unwrap_or(at);
                let b = after.or(before.map(opposite)).unwrap_or(at);
                let way = add(b, a, -1.0).map(|x| x / far(a, b).max(1e-12));
                knot.left = add(at, way, -far(a, at) / 3.0);
                knot.right = add(at, way, far(at, b) / 3.0);
            }
            _ => {}
        }
    }
}

/// A place on a curve, with the radius and the tilt in degrees there.
type On = (P3, f64, f64);

/// Between two control points, at a share of the way.
fn between(a: &Knot, b: &Knot, straight: bool, t: f64) -> On {
    let mix = |a: P3, b: P3| add(a, add(b, a, -1.0), t);
    let at = if straight {
        mix(a.at, b.at)
    } else {
        let (one, two, three) = (mix(a.at, a.right), mix(a.right, b.left), mix(b.left, b.at));
        mix(mix(one, two), mix(two, three))
    };
    let on = t * t * (3.0 - 2.0 * t); // eased between points, as Blender does
    (
        at,
        a.radius + (b.radius - a.radius) * on,
        a.tilt + (b.tilt - a.tilt) * on,
    )
}

/// A curve as places close together.
fn bezier(all: &[Knot], round: bool, straight: bool, fine: usize) -> Vec<On> {
    let fine = if straight { 1 } else { fine };
    let (many, mut made) = (all.len(), vec![]);
    for i in 0..if round { many } else { many - 1 } {
        let (a, b) = (&all[i], &all[(i + 1) % many]);
        let last = !round && i + 2 == many;
        for k in 0..fine + usize::from(last) {
            let t = if k == fine { 1.0 } else { k as f64 * (1.0 / fine as f64) };
            made.push(between(a, b, straight, t));
        }
    }
    if round {
        made.push(made[0]);
    }
    made
}

/// A curve that is pulled toward its points.
struct Nurbs {
    points: Vec<([f64; 5], f64)>,
    knots: Vec<f64>,
    order: usize,
    /// Where one piece of it ends and the next begins.
    ends: Vec<f64>,
    is_straight: bool,
}

impl Nurbs {
    fn read(call: &Call, all: &[Knot], round: bool) -> Result<Nurbs> {
        let most = all.len().min(MOST_ORDER);
        let order = (call.number("order") as usize).min(most).max(2);
        let of = |k: &Knot| ([k.at[0], k.at[1], k.at[2], k.radius, k.tilt], k.weight);
        let mut points: Vec<_> = all.iter().map(of).collect();
        if round {
            points.extend_from_within(..order - 1);
        }
        let many = points.len();
        let knots = match call.word("knots") {
            _ if round => (0..many + order).map(|i| i as f64).collect(),
            "uniform" => (0..many + order).map(|i| i as f64).collect(),
            "custom" => {
                let knots: Option<Vec<f64>> = list(call.word("knot_vector"))?.iter().map(Value::number).collect();
                let knots = knots.context("The knot vector is no list of numbers")?;
                check_knots(&knots, many, order)?;
                knots
            }
            _ => end_knots(many, order),
        };
        let even = points.iter().all(|(_, weight)| *weight == points[0].1);
        let mut ends = knots[order - 1..=many].to_vec();
        ends.dedup();
        Ok(Nurbs {
            points,
            knots,
            order,
            ends,
            is_straight: order == 2 && even,
        })
    }

    fn at(&self, t: f64) -> On {
        let [x, y, z, radius, tilt] = curve_at(&self.points, &self.knots, self.order, t);
        ([x, y, z], radius.max(0.0), tilt)
    }

    /// As places close together.
    fn places(&self, round: bool, fine: usize) -> Vec<On> {
        let fine = if self.is_straight { 1 } else { fine };
        let mut at: Vec<f64> = vec![];
        for two in self.ends.windows(2) {
            at.extend((0..fine).map(|k| two[0] + (two[1] - two[0]) * k as f64 / fine as f64));
        }
        at.push(self.ends[self.ends.len() - 1]);
        let mut made: Vec<_> = at.into_iter().map(|t| self.at(t)).collect();
        if round {
            let end = made.len() - 1;
            made[end] = made[0];
        }
        made
    }
}

/// A part of a curve without corners, from 0 to 1.
type Part<'a> = Box<dyn Fn(f64) -> On + 'a>;

/// Which way a part runs somewhere, of length 1. From inside of it: beside an end another part begins.
fn way(part: &Part, t: f64) -> P3 {
    const STEP: f64 = 1e-4;
    let at = |t| part(t).0;
    let (here, by) = (at(t), if t > 0.5 { -STEP } else { STEP });
    let way = if t < STEP || t > 1.0 - STEP {
        let (one, two) = (add(at(t + by), here, -1.0), add(at(t + 2.0 * by), here, -1.0));
        let way = add(one.map(|x| 4.0 * x), two, -1.0);
        // where a handle lies on its point the curve starts from rest
        if far(ZERO, way) > far(ZERO, two) { way } else { two }
    } else {
        add(at(t + by), at(t - by), -1.0)
    };
    way.map(|x| x * by.signum() / far(ZERO, way).max(1e-300))
}

/// Is it a straight line, gone along without turning back?
fn is_straight(part: &Part) -> bool {
    let (from, to) = (part(0.0).0, part(1.0).0);
    let (long, along) = (far(from, to), add(to, from, -1.0));
    let mut last = 0.0;
    (1..=8).all(|k| {
        let to = add(part(f64::from(k) / 8.0).0, from, -1.0);
        let on = dot(to, along) / (long * long);
        let goes_on = on > last;
        last = on;
        goes_on && far(to, along.map(|x| x * on)) < 1e-9 * long
    })
}

/// A curve in parts of circles: its stops, with the share of the way each is at, and the middles between them. None when all of it is in one place.
fn in_arcs(parts: &[Part], profile: &Profile, grows: impl Fn(f64) -> f64, twist: f64) -> Option<(Vec<Stop>, Vec<P3>)> {
    const LOOKS: usize = 32;
    let goes = profile.reach();
    let share = |k: usize| k as f64 / LOOKS as f64;
    // how long each is up to each look
    let tables = parts.iter().map(|part| {
        let mut gone = vec![0.0; LOOKS + 1];
        (1..=LOOKS).for_each(|k| gone[k] = gone[k - 1] + far(part(share(k - 1)).0, part(share(k)).0));
        gone
    });
    let tables: Vec<Vec<f64>> = tables.collect();
    let all: f64 = tables.iter().map(|gone| gone[LOOKS]).sum();
    if all.is_nan() || all < 1e-12 {
        return None;
    }
    let (mut wire, mut long, mut lean): (Option<Wire>, Vec<f64>, Vec<[f64; 2]>) = (None, vec![0.0], vec![]);
    let mut before = 0.0;
    for (part, gone) in parts.iter().zip(&tables) {
        if gone[LOOKS] < 1e-9 * all {
            continue;
        }
        let up_to = |t: f64| {
            let k = ((t * LOOKS as f64) as usize).min(LOOKS - 1);
            before + gone[k] + (gone[k + 1] - gone[k]) * (t * LOOKS as f64 - k as f64)
        };
        let size = |t: f64| part(t).1 * grows(up_to(t) / all);
        // between two stops size and tilt change evenly, so there is one wherever they wouldn't
        let mut ends = vec![0.0];
        let mut todo = vec![[0.0, 1.0]];
        while let Some([a, b]) = todo.pop() {
            let most = size(a).max(size(b)).max(size(0.5 * (a + b)));
            let evenly = [0.25, 0.5, 0.75].into_iter().all(|s| {
                let t = a + s * (b - a);
                let on = (up_to(t) - up_to(a)) / (up_to(b) - up_to(a)).max(1e-300);
                let off = |x: f64, y: f64, here: f64| (x + (y - x) * on - here).abs();
                off(size(a), size(b), size(t)) <= UNEVEN * most
                    && off(part(a).2, part(b).2, part(t).2).to_radians() <= UNEVEN
            });
            if evenly || b - a < 1.0 / 1024.0 {
                ends.push(b);
            } else {
                todo.extend([[0.5 * (a + b), b], [a, 0.5 * (a + b)]]);
            }
        }
        let is_straight = is_straight(part);
        for two in ends.windows(2) {
            let on = |s: f64| two[0] + s * (two[1] - two[0]);
            let most = [0.0, 0.5, 1.0].iter().fold(0.0, |a: f64, s| a.max(size(on(*s))));
            // where it has no size there is nothing to see
            let least = if most > 0.0 { 1e-11 } else { 1e-6 };
            let off = (OFF * goes * most).max(least * all);
            let piece = match is_straight {
                true => {
                    let mut piece = Wire::from(part(two[0]).0);
                    piece.straight(part(two[1]).0);
                    piece
                }
                false => {
                    Wire::along(|s| (part(on(s)).0, way(part, on(s))), 1, off, usize::MAX).expect("any number will do")
                }
            };
            // a round wire is whole however tight it bends
            let piece = match profile {
                Profile::Round(_) => piece,
                _ => piece.with_room(goes * most),
            };
            let (from, to) = (part(two[0]), part(two[1]));
            let longs: Vec<f64> = piece.longs().collect();
            let (whole, mut gone) = (longs.iter().sum::<f64>().max(1e-300), 0.0);
            lean.extend(lean.is_empty().then_some([from.1, from.2]));
            for one in longs {
                gone += one;
                let on = gone / whole;
                lean.push([from.1 + (to.1 - from.1) * on, from.2 + (to.2 - from.2) * on]);
                long.push(long[long.len() - 1] + one);
            }
            match &mut wire {
                None => wire = Some(piece),
                Some(wire) => {
                    wire.middles.extend(piece.middles);
                    wire.places.extend(&piece.places[1..]);
                }
            }
        }
        before += gone[LOOKS];
    }
    let (wire, whole) = (wire?, long[long.len() - 1]);
    let stops = wire
        .places
        .into_iter()
        .zip(lean)
        .zip(long)
        .map(|((at, [radius, tilt]), gone)| Stop {
            at,
            size: radius * grows(gone / whole),
            tilt: (tilt + twist * gone / whole).to_radians(),
        });
    Some((stops.collect(), wire.middles))
}

fn pairs(text: &str) -> Result<Vec<[f64; 2]>> {
    let all: Option<Vec<[f64; 2]>> = list(text)?.iter().map(Value::numbers).collect();
    all.context("An outline is a list of points [x, y]")
}

pub(super) fn spline(call: &Call) -> Result<Vec<Data>> {
    let mut points = knots(call.word("points"))?;
    ensure!(points.len() >= 2, "A curve needs at least two points");
    let round = call.on("cyclic") && points.len() > 2;
    let fine = call.number("resolution").max(1.0) as usize;
    let profile = match call.word("profile") {
        "rect" => {
            let half = ["width", "height"].map(|id| call.number(id) / 2.0);
            Profile::Box(half, call.number("round"))
        }
        "custom" => {
            let points = pairs(call.word("shape"))?;
            ensure!(points.len() >= 3, "A profile of its own needs at least 3 points");
            Profile::Drawn(straight_line(points))
        }
        _ => Profile::Round(call.number("radius")),
    };
    let (taper, twist) = (call.number("taper"), call.number("twist"));
    let grows = |on: f64| 1.0 + (taper - 1.0) * on;
    let (kind, smooth) = (call.word("type"), call.on("smooth"));
    let nurbs = match kind {
        "nurbs" => Some(Nurbs::read(call, &points, round)?),
        "poly" => None,
        _ => {
            set_handles(&mut points, round);
            None
        }
    };
    let arcs = || {
        let parts: Vec<Part> = match &nurbs {
            Some(nurbs) => {
                let part = |two: &[f64]| -> Part {
                    let (a, b) = (two[0], two[1]);
                    Box::new(move |t| nurbs.at(if t == 1.0 { b } else { a + (b - a) * t }))
                };
                nurbs.ends.windows(2).map(part).collect()
            }
            None => {
                let two = |i: usize| (&points[i], &points[(i + 1) % points.len()]);
                let part = |i: usize| -> Part {
                    let (a, b) = two(i);
                    Box::new(move |t| between(a, b, false, t))
                };
                (0..points.len() - usize::from(!round)).map(part).collect()
            }
        };
        in_arcs(&parts, &profile, grows, twist)
    };
    let (mut stops, middles) = match (kind != "poly" && smooth).then(arcs).flatten() {
        Some(made) => made,
        None => {
            let line = match &nurbs {
                Some(nurbs) => nurbs.places(round, fine),
                None => bezier(&points, round, kind == "poly", fine),
            };
            let long = line
                .windows(2)
                .map(|two| far(two[0].0, two[1].0))
                .sum::<f64>()
                .max(1e-12);
            let mut gone = 0.0;
            let stops = line.iter().enumerate().map(|(i, (at, radius, tilt))| {
                gone += if i > 0 { far(line[i - 1].0, *at) } else { 0.0 };
                let on = gone / long;
                Stop {
                    at: *at,
                    size: radius * grows(on),
                    tilt: (tilt + twist * on).to_radians(),
                }
            });
            (stops.collect(), vec![])
        }
    };
    if round {
        let last = stops.len() - 1;
        stops[last].at = stops[0].at;
    }
    let sweep = Sweep {
        middles,
        stops,
        profile,
        flat: call.word("caps") == "flat",
        closed: round,
    };
    made(call, ShapeKind::Sweep(sweep))
}

/// The places of every line and face, one after the other along each.
fn lines(geometry: &Geometry) -> Result<Vec<Vec<P3>>> {
    let places = places(geometry)?;
    let (points, mut starts) = (geometry.build.point.all::<i64>()?, geometry.build.start.all::<i64>()?);
    starts.push(points.len() as i64);
    let one = |ends: &[i64]| -> Vec<P3> {
        let points = &points[ends[0] as usize..ends[1] as usize];
        points.iter().map(|p| places[*p as usize]).collect()
    };
    let all: Vec<_> = starts.windows(2).map(one).filter(|line| line.len() >= 2).collect();
    ensure!(
        !all.is_empty(),
        "There are no lines or faces to follow: wire in a line or a mesh"
    );
    Ok(all)
}

fn places(geometry: &Geometry) -> Result<Vec<P3>> {
    let all = geometry.points.get("P").context("There are no points")?.all::<f32>()?;
    let threes = all.as_chunks::<3>().0;
    Ok(threes.iter().map(|p| p.map(f64::from)).collect())
}

/// What [`lines`] needs, about.
pub(super) fn lines_need(call: &Call) -> Result<u64> {
    let geometry = call.geometry("geometry")?;
    Ok(40 * geometry.points.many() + 64 * geometry.corners.many() + 32 * geometry.faces.many())
}

/// A curve through places, in parts of circles, and the middles between them. Where the line turns by more than `corner` it keeps its
/// corner. Places on a circle give that circle.
fn through(mut line: Vec<P3>, closed: bool, corner: f64) -> (Vec<P3>, Vec<P3>) {
    let size = line.iter().fold(0.0, |a: f64, p| a.max(far(line[0], *p)));
    line.dedup_by(|b, a| far(*a, *b) <= 1e-7 * size);
    while closed && line.len() > 1 && far(line[0], line[line.len() - 1]) <= 1e-7 * size {
        line.pop();
    }
    line.extend(closed.then_some(line[0]));
    let many = line.len() - 1;
    if many < 2 {
        line.resize(2, line[0]);
        let middle = add(line[0], add(line[1], line[0], -1.0), 0.5);
        return (line, vec![middle]);
    }
    let steps: Vec<(P3, f64)> = line
        .windows(2)
        .map(|two| {
            let long = far(two[0], two[1]);
            (add(two[1], two[0], -1.0).map(|x| x / long), long)
        })
        .collect();
    // which way the line runs through each place, where it has no corner
    let ways: Vec<Option<P3>> = (0..=many)
        .map(|i| {
            let (before, after) = match i {
                0 => (closed.then(|| steps[many - 1])?, steps[0]),
                i if i == many => (steps[many - 1], closed.then(|| steps[0])?),
                i => (steps[i - 1], steps[i]),
            };
            let ((a, long_a), (b, long_b)) = (before, after);
            if libm::atan2(far(ZERO, cross(a, b)), dot(a, b)) > corner {
                return None;
            }
            // the circle through this place and the two beside it. One beside a much longer step is where a straight piece ends
            let longer = long_a.max(long_b) / long_a.min(long_b);
            let straight = ((longer - 2.0) / 2.0).clamp(0.0, 1.0);
            let share = |mine: f64, other: f64| {
                let (round, whole) = (other / (mine + other), f64::from(u8::from(mine > other)));
                round + (whole - round) * straight
            };
            let way = add(a.map(|x| x * share(long_a, long_b)), b, share(long_b, long_a));
            Some(way.map(|x| x / far(ZERO, way)))
        })
        .collect();
    let mut wire = Wire::from(line[0]);
    for (i, (along, _)) in steps.iter().enumerate() {
        // from or into a corner it goes as one part of a circle
        let mirrored = |way: P3| add(along.map(|x| 2.0 * dot(way, *along) * x), way, -1.0);
        let (from, to) = match (ways[i], ways[i + 1]) {
            (Some(from), Some(to)) => (from, to),
            (Some(from), None) => (from, mirrored(from)),
            (None, Some(to)) => (mirrored(to), to),
            (None, None) => (*along, *along),
        };
        let next = line[i + 1];
        if far(from, *along).max(far(to, *along)) < SAME {
            wire.straight(next);
            continue;
        }
        let Some((corners, joint)) = bends([line[i], next], [from, to]) else {
            wire.straight(next);
            continue;
        };
        if far(mirrored(from), to) < SAME {
            // both corners are the ends of one
            let whole = add(line[i], from, 0.5 * steps[i].1 / dot(from, *along));
            wire.bend(whole, next);
        } else {
            wire.bend(corners[0], joint);
            wire.bend(corners[1], next);
        }
    }
    (wire.places, wire.middles)
}

pub(super) fn tube(call: &Call) -> Result<Vec<Data>> {
    let (radius, closed) = (call.number("radius"), call.on("closed"));
    let corner = call.number("corner_angle").to_radians();
    let tubes = lines(&*call.geometry("geometry")?)?.into_iter().map(|line| {
        let (places, middles) = match corner > 0.0 {
            true => through(line, closed, corner),
            false => {
                let ends = closed.then_some(line[0]);
                (line.into_iter().chain(ends).collect(), vec![])
            }
        };
        let stops = places.into_iter().map(|at| Stop {
            at,
            size: 1.0,
            tilt: 0.0,
        });
        let sweep = Sweep {
            middles,
            stops: stops.collect(),
            profile: Profile::Round(radius),
            flat: false,
            closed,
        };
        shape(call, ShapeKind::Sweep(sweep))
    });
    let tubes: Vec<_> = tubes.collect();
    match &tubes[..] {
        [one] => Ok(vec![Data::Field(one.clone())]),
        _ => all(call, tubes),
    }
}

/// The first line or face, pulled into a slab or turned round an axis.
pub(super) fn profile(call: &Call) -> Result<Vec<Data>> {
    let line = lines(&*call.geometry("geometry")?)?.swap_remove(0);
    let (a, b) = match call.word("plane") {
        "XZ" => (0, 2),
        "YZ" => (1, 2),
        _ => (0, 1),
    };
    let mut points: Vec<[f64; 2]> = line.iter().map(|p| [p[a], p[b]]).collect();
    let (first, last) = (points[0], points[points.len() - 1]);
    if (0..2).all(|k| (first[k] - last[k]).abs() <= 1e-8 + 1e-5 * last[k].abs()) {
        points.pop();
    }
    ensure!(points.len() >= 3, "An outline needs at least three points");
    let to = |k: usize| -> P3 { std::array::from_fn(|i| if i == k { 1.0 } else { 0.0 }) };
    let (kind, axes) = if call.word("mode") == "revolve" {
        points.iter_mut().for_each(|p| p[0] = p[0].abs());
        (
            ShapeKind::Revolved(points, [0.0; 2]),
            [to(a), cross(to(b), to(a)), to(b)],
        )
    } else {
        let mut solid = straight(
            Contour::Drawn(straight_line(points)),
            [0.0; 2],
            call.number("depth") / 2.0,
            Bend::default(),
        );
        let size = call.number("corner_radius");
        (solid.low, solid.high) = (Bend { size, flat: false }, Bend { size, flat: false });
        (ShapeKind::Pulled(solid), [to(a), to(b), cross(to(a), to(b))])
    };
    let whole = Spot::new(call.numbers("center"), call.numbers("rotation"), 1.0);
    let spot = Spot {
        axes: axes.map(|axis| whole.turn(axis)),
        ..whole
    };
    if spot == Spot::new(ZERO, ZERO, 1.0) {
        return made(call, kind);
    }
    made(call, ShapeKind::Placed(spot, shape(call, kind)))
}

/// A number from 0 to 1 for each row, the same on every PC (splitmix64).
fn by_chance(row: u64, seed: u64) -> f64 {
    const STEP: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut x = (row ^ seed.wrapping_mul(STEP)).wrapping_add(STEP);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    (x >> 11) as f64 / (1u64 << 53) as f64
}

pub(super) fn copy_to_points(call: &Call) -> Result<Vec<Data>> {
    let points = call.geometry("points")?;
    let places = places(&points)?;
    ensure!(!places.is_empty(), "There are no points to put copies on");
    let read = |name: &str| -> Result<Option<(usize, Vec<f32>)>> {
        let column = points.points.get(name);
        column.map(|c| Ok((c.size(), c.all::<f32>()?))).transpose()
    };
    let sizes = read("pscale")?;
    let turns = read("rot")?;
    let normals = read("N")?.filter(|_| call.on("align"));
    let (scale, spin, seed) = (call.number("scale"), call.number("spin"), call.number("seed") as u64);
    let three = |all: &[f32], i: usize| -> P3 { std::array::from_fn(|k| f64::from(all[3 * i + k])) };
    if turns.as_ref().or(normals.as_ref()).is_some_and(|(size, _)| *size != 3) {
        bail!("rot and N need 3 numbers on each point");
    }
    let mut spots = Vec::with_capacity(places.len());
    let ids = points.points.ids.all(places.len() as u64)?;
    for (i, (at, id)) in places.into_iter().zip(ids).enumerate() {
        let size = scale * sizes.as_ref().map_or(1.0, |(wide, all)| f64::from(all[i * wide]));
        ensure!(
            size > 0.0 && size.is_finite(),
            "Every copy needs a size above 0: look at pscale on the points"
        );
        let mut axes = match (&turns, &normals) {
            (Some((_, all)), _) => turned(three(all, i)),
            (_, Some((_, all))) => facing(three(all, i)),
            _ => turned(ZERO),
        };
        if spin > 0.0 {
            let (sin, cos) = libm::sincos((by_chance(i as u64, seed) * spin).to_radians());
            let [x, y, _] = axes;
            axes[0] = add(x.map(|v| v * cos), y, sin);
            axes[1] = add(y.map(|v| v * cos), x, -sin);
        }
        spots.push((id, Spot { at, size, axes }));
    }
    change(call, Change::Copies(spots))
}

/// Axes with Z along `way`.
fn facing(way: P3) -> [P3; 3] {
    let unit = |v: P3| v.map(|x| x / far(ZERO, v).max(1e-12));
    let z = unit(way);
    let up = if z[2].abs() < 0.9 {
        [0.0, 0.0, 1.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let x = unit(cross(up, z));
    [x, cross(z, x), z]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A long straight piece that runs into a small round bend, as the edge of a rounded plate does.
    #[test]
    fn a_straight_piece_beside_a_bend_stays_straight() {
        let bend = (0..=6).map(|i| {
            let (sin, cos) = libm::sincos(f64::from(i) * 15f64.to_radians());
            [1.0 + 0.1 * sin, 0.1 - 0.1 * cos, 0.0]
        });
        let line: Vec<P3> = [ZERO].into_iter().chain(bend).chain([[1.1, 1.0, 0.0]]).collect();
        let (places, middles) = through(line, false, 35f64.to_radians());
        assert!(
            middles[0][1].abs() < 1e-9 && places[1][1].abs() < 1e-9,
            "{:?}",
            middles[0]
        );
        for p in places.iter().chain(&middles).filter(|p| p[0] > 1.0 && p[1] < 0.1) {
            assert!((far(*p, [1.0, 0.1, 0.0]) - 0.1).abs() < 2e-4, "{p:?}");
        }
    }
}
