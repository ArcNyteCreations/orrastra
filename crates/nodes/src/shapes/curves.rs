// SPDX-License-Identifier: GPL-3.0-or-later
//! Shapes made along curves, from outlines and on points.

use anyhow::{Context, Result, bail, ensure};
use orrastra_field::nurbs::{MOST_ORDER, check_knots, curve_at, end_knots};
use orrastra_field::outline::straight_line;
use orrastra_field::{Bend, Change, Contour, Profile, ShapeKind, Spot, Stop, Sweep, turned};
use orrastra_geometry::Geometry;
use orrastra_scene::Value;

use super::{P3, ZERO, all, change, list, made, shape, straight};
use crate::{Call, Data};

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

/// A curve as places close together, with radius and tilt in degrees.
fn bezier(all: &[Knot], round: bool, straight: bool, fine: usize) -> Vec<(P3, f64, f64)> {
    let fine = if straight { 1 } else { fine };
    let (many, mut made) = (all.len(), vec![]);
    for i in 0..if round { many } else { many - 1 } {
        let (a, b) = (&all[i], &all[(i + 1) % many]);
        let last = !round && i + 2 == many;
        for k in 0..fine + usize::from(last) {
            let t = if k == fine { 1.0 } else { k as f64 * (1.0 / fine as f64) };
            let mix = |a: P3, b: P3| add(a, add(b, a, -1.0), t);
            let at = if straight {
                mix(a.at, b.at)
            } else {
                let (one, two, three) = (mix(a.at, a.right), mix(a.right, b.left), mix(b.left, b.at));
                mix(mix(one, two), mix(two, three))
            };
            let on = t * t * (3.0 - 2.0 * t); // eased between points, as Blender does
            made.push((
                at,
                a.radius + (b.radius - a.radius) * on,
                a.tilt + (b.tilt - a.tilt) * on,
            ));
        }
    }
    if round {
        made.push(made[0]);
    }
    made
}

fn nurbs(call: &Call, all: &[Knot], round: bool, fine: usize) -> Result<Vec<(P3, f64, f64)>> {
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
    let fine = if order == 2 && even { 1 } else { fine };
    let mut ends = knots[order - 1..=many].to_vec();
    ends.dedup();
    let mut at: Vec<f64> = vec![];
    for two in ends.windows(2) {
        at.extend((0..fine).map(|k| two[0] + (two[1] - two[0]) * k as f64 / fine as f64));
    }
    at.push(ends[ends.len() - 1]);
    let made = at.iter().map(|t| {
        let [x, y, z, radius, tilt] = curve_at(&points, &knots, order, *t);
        ([x, y, z], radius.max(0.0), tilt)
    });
    let mut made: Vec<_> = made.collect();
    if round {
        let end = made.len() - 1;
        made[end] = made[0];
    }
    Ok(made)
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
    let line = match call.word("type") {
        "nurbs" => nurbs(call, &points, round, fine)?,
        "poly" => bezier(&points, round, true, fine),
        _ => {
            set_handles(&mut points, round);
            bezier(&points, round, false, fine)
        }
    };
    let long = line
        .windows(2)
        .map(|two| far(two[0].0, two[1].0))
        .sum::<f64>()
        .max(1e-12);
    let (taper, twist, mut gone) = (call.number("taper"), call.number("twist"), 0.0);
    let stops = line.iter().enumerate().map(|(i, (at, radius, tilt))| {
        gone += if i > 0 { far(line[i - 1].0, *at) } else { 0.0 };
        let on = gone / long;
        Stop {
            at: *at,
            size: radius * (1.0 + (taper - 1.0) * on),
            tilt: (tilt + twist * on).to_radians(),
        }
    });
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
    let sweep = Sweep {
        middles: vec![],
        stops: stops.collect(),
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

pub(super) fn tube(call: &Call) -> Result<Vec<Data>> {
    let (radius, closed) = (call.number("radius"), call.on("closed"));
    let tubes = lines(&*call.geometry("geometry")?)?.into_iter().map(|line| {
        let ends = line[0];
        let line = line.into_iter().chain(closed.then_some(ends));
        let stops = line.map(|at| Stop {
            at,
            size: 1.0,
            tilt: 0.0,
        });
        let sweep = Sweep {
            middles: vec![],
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
    let cross = |a: P3, b: P3| -> P3 {
        std::array::from_fn(|i| a[(i + 1) % 3] * b[(i + 2) % 3] - a[(i + 2) % 3] * b[(i + 1) % 3])
    };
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
    let cross = |a: P3, b: P3| -> P3 {
        std::array::from_fn(|i| a[(i + 1) % 3] * b[(i + 2) % 3] - a[(i + 2) % 3] * b[(i + 1) % 3])
    };
    let z = unit(way);
    let up = if z[2].abs() < 0.9 {
        [0.0, 0.0, 1.0]
    } else {
        [1.0, 0.0, 0.0]
    };
    let x = unit(cross(up, z));
    [x, cross(z, x), z]
}
