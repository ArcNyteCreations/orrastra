// SPDX-License-Identifier: GPL-3.0-or-later
//! The curve of a Spline: control points with handles, and what a hand does to them. Whatever can keep its form does.

mod edits;
mod fit;

use anyhow::{Context, Result, bail, ensure};
use orrastra_field::nurbs::{MOST_ORDER, check_knots, curve_at, end_knots};
use orrastra_field::{cross, dot, first_axis};
use orrastra_scene::{Map, Value, neat, unit};

pub use edits::HandleSide;
pub use fit::{Sample, fit};

use super::{P3, list};

/// More than this no curve holds.
pub const MOST_POINTS: usize = 2000;
/// The kinds of curves, as scenes name them.
pub const CURVE_KINDS: [&str; 3] = ["bezier", "poly", "nurbs"];
/// What the handles of a point do: follow its neighbors, point at them, stay opposite each other, or nothing of that.
pub const HANDLE_KINDS: [&str; 4] = ["auto", "vector", "aligned", "free"];

pub(super) fn add(a: P3, b: P3, by: f64) -> P3 {
    std::array::from_fn(|i| a[i] + b[i] * by)
}

pub(super) fn far(a: P3, b: P3) -> f64 {
    let d = add(b, a, -1.0);
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

pub(super) fn mix(a: P3, b: P3, t: f64) -> P3 {
    add(a, add(b, a, -1.0), t)
}

/// A point that pulls a curve.
#[derive(Clone, Debug, PartialEq)]
pub struct ControlPoint {
    pub at: P3,
    pub left: P3,
    pub right: P3,
    /// One of [`HANDLE_KINDS`].
    pub handle: String,
    /// How many times as thick as the curve says.
    pub radius: f64,
    /// Degrees.
    pub tilt: f64,
    pub weight: f64,
    /// What else the scene says of it.
    more: Map,
}

impl ControlPoint {
    pub fn new(at: P3) -> ControlPoint {
        ControlPoint {
            at,
            left: at,
            right: at,
            handle: "auto".into(),
            radius: 1.0,
            tilt: 0.0,
            weight: 1.0,
            more: Map::default(),
        }
    }

    /// Of a list as scenes have it, or only a place.
    fn read(value: &Value) -> Option<ControlPoint> {
        let Value::Map(map) = value else {
            return Some(ControlPoint::new(value.numbers()?));
        };
        let at = map.get("co")?.numbers()?;
        let place = |id: &str| map.get(id).map_or(Some(at), Value::numbers::<3>);
        let number = |id: &str, without| map.get(id).map_or(Some(without), Value::number);
        let mut more = map.clone();
        for known in ["co", "left", "right", "handle", "radius", "tilt", "weight"] {
            more.take(known);
        }
        Some(ControlPoint {
            at,
            left: place("left")?,
            right: place("right")?,
            handle: map.text("handle").map_or("auto", |h| h).into(),
            radius: number("radius", 1.0)?,
            tilt: number("tilt", 0.0)?,
            weight: number("weight", 1.0)?,
            more,
        })
    }

    pub fn write(&self) -> Value {
        let mut map = Map::default();
        map.set("co", self.at.map(neat).into());
        map.set("left", self.left.map(neat).into());
        map.set("right", self.right.map(neat).into());
        map.set("handle", self.handle.as_str().into());
        map.set("radius", neat(self.radius).into());
        map.set("tilt", neat(self.tilt).into());
        if self.weight != 1.0 {
            map.set("weight", self.weight.into());
        }
        for (name, value) in self.more.iter() {
            map.set(name, value.clone());
        }
        Value::Map(map)
    }

    /// Its handles no longer follow its neighbors, and stay where they are.
    fn freeze(&mut self) {
        self.handle = match &*self.handle {
            "auto" => "aligned".into(),
            "vector" => "free".into(),
            _ => return,
        };
    }
}

/// The control points of a curve as a scene writes them down.
pub fn read_points(text: &str) -> Result<Vec<ControlPoint>> {
    let read = |(i, value): (usize, &Value)| {
        let point = ControlPoint::read(value).with_context(|| format!("Point {i} of the curve can't be read"))?;
        ensure!(
            point.radius >= 0.0,
            "Point {i} of the curve needs a radius of 0 or more"
        );
        ensure!(point.weight > 0.0, "Point {i} of the curve needs a weight above 0");
        Ok(point)
    };
    list(text)?.iter().enumerate().map(read).collect()
}

/// Sets the handles that follow the points beside them, by Blender's rules.
pub(super) fn set_handles(all: &mut [ControlPoint], round: bool) {
    let many = all.len();
    let places: Vec<P3> = all.iter().map(|k| k.at).collect();
    for (i, point) in all.iter_mut().enumerate() {
        let at = point.at;
        let before = (many > 1 && (i > 0 || round)).then(|| places[(i + many - 1) % many]);
        let after = (many > 1 && (i + 1 < many || round)).then(|| places[(i + 1) % many]);
        let third = |to: Option<P3>| to.map_or(at, |to| add(at, add(to, at, -1.0), 1.0 / 3.0));
        match &*point.handle {
            "vector" => (point.left, point.right) = (third(before), third(after)),
            "auto" => {
                let opposite = |p: P3| add(add(at, at, 1.0), p, -1.0);
                let a = before.or(after.map(opposite)).unwrap_or(at);
                let b = after.or(before.map(opposite)).unwrap_or(at);
                let way = add(b, a, -1.0).map(|x| x / far(a, b).max(1e-12));
                point.left = add(at, way, -far(a, at) / 3.0);
                point.right = add(at, way, far(at, b) / 3.0);
            }
            _ => {}
        }
    }
}

/// A place on a curve, with the radius and the tilt in degrees there.
pub(super) type On = (P3, f64, f64);

/// Between two control points, at a share of the way.
pub(super) fn between(a: &ControlPoint, b: &ControlPoint, straight: bool, t: f64) -> On {
    let at = if straight {
        mix(a.at, b.at, t)
    } else {
        let (one, two, three) = (mix(a.at, a.right, t), mix(a.right, b.left, t), mix(b.left, b.at, t));
        mix(mix(one, two, t), mix(two, three, t), t)
    };
    let on = t * t * (3.0 - 2.0 * t); // eased between points, as Blender does
    (
        at,
        a.radius + (b.radius - a.radius) * on,
        a.tilt + (b.tilt - a.tilt) * on,
    )
}

/// A curve that is pulled toward its points.
#[derive(Clone)]
pub(super) struct Nurbs {
    /// Place, radius and tilt, and the weight.
    pub points: Vec<([f64; 5], f64)>,
    pub knots: Vec<f64>,
    pub order: usize,
    /// Where one piece of it ends and the next begins.
    pub ends: Vec<f64>,
    pub is_straight: bool,
}

impl Nurbs {
    fn new(points: Vec<([f64; 5], f64)>, knots: Vec<f64>, order: usize) -> Nurbs {
        let even = points.iter().all(|(_, weight)| *weight == points[0].1);
        let mut ends = knots[order - 1..=points.len()].to_vec();
        ends.dedup();
        Nurbs {
            points,
            knots,
            order,
            ends,
            is_straight: order == 2 && even,
        }
    }

    pub fn at(&self, t: f64) -> On {
        let [x, y, z, radius, tilt] = curve_at(&self.points, &self.knots, self.order, t);
        ([x, y, z], radius.max(0.0), tilt)
    }

    /// One knot more, and the same curve (Boehm, 1980).
    fn insert(&mut self, t: f64) {
        let p = self.order - 1;
        let many = self.points.len();
        let s = self.knots.partition_point(|k| *k <= t).clamp(p + 1, many) - 1;
        // places times their weights, and the weights
        let whole = |(v, w): &([f64; 5], f64)| (v.map(|x| x * w), *w);
        let old: Vec<([f64; 5], f64)> = self.points.iter().map(whole).collect();
        let point = |i: usize| {
            if i + p <= s {
                return old[i];
            }
            if i > s {
                return old[i - 1];
            }
            let (a, b) = (self.knots[i], self.knots[i + p]);
            let on = if b > a { (t - a) / (b - a) } else { 0.0 };
            let (from, to) = (old[i - 1], old[i]);
            let mixed = std::array::from_fn(|k| from.0[k] + (to.0[k] - from.0[k]) * on);
            (mixed, from.1 + (to.1 - from.1) * on)
        };
        let new = (0..=many).map(point).map(|(v, w)| (v.map(|x| x / w), w)).collect();
        let mut knots = self.knots.clone();
        knots.insert(s + 1, t);
        *self = Nurbs::new(new, knots, self.order);
    }

    /// The same between two places of it, beginning and ending on its end points.
    fn part(&self, from: f64, to: f64) -> Nurbs {
        let (p, mut made) = (self.order - 1, self.clone());
        for t in [from, to] {
            let has = |n: &Nurbs| n.knots.iter().filter(|k| **k == t).count();
            while has(&made) < p {
                made.insert(t);
            }
        }
        // the point that lies on the curve there, and p knots on it
        let first = made.knots.iter().position(|k| *k == from).expect("it was put in");
        let first = first + made.knots.iter().filter(|k| **k == from).count() - p;
        let last = made.knots.iter().position(|k| *k == to).expect("it was put in");
        let points = made.points[first.max(1) - 1..last].to_vec();
        let mut knots = vec![from];
        knots.extend(&made.knots[first..last + p]);
        knots.push(to);
        Nurbs::new(points, knots, self.order)
    }

    /// Where on the curve a point of it pulls the most (Greville).
    fn pulls_at(&self, i: usize) -> f64 {
        let p = self.order - 1;
        let sum: f64 = self.knots[i + 1..=i + p].iter().sum();
        (sum / p as f64).clamp(self.ends[0], self.ends[self.ends.len() - 1])
    }
}

/// A curve as a Spline has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Spline {
    /// Their handles are where they belong.
    pub points: Vec<ControlPoint>,
    /// Round to its first point again.
    pub closed: bool,
    /// One of [`CURVE_KINDS`].
    pub kind: String,
    /// Of NURBS: how many points shape each stretch.
    pub order: usize,
    /// Of NURBS: endpoint, uniform or custom, and the custom ones as text.
    knots: String,
    knot_vector: String,
    /// How thick it is at its end, in times its start, and how far it is turned there.
    pub taper: f64,
    pub twist: f64,
    /// The outline that is carried along it.
    profile: String,
    shape: String,
}

impl Spline {
    /// From the settings of a Spline.
    pub fn read<'a>(get: impl Fn(&str) -> &'a Value) -> Result<Spline> {
        let word = |id: &str| get(id).text().map_or("", |t| t).to_owned();
        let number = |id: &str, without: f64| get(id).number().unwrap_or(without);
        let mut made = Spline {
            points: read_points(&word("points"))?,
            closed: get("cyclic") == &Value::Bool(true),
            kind: word("type"),
            order: number("order", 4.0) as usize,
            knots: word("knots"),
            knot_vector: word("knot_vector"),
            taper: number("taper", 1.0),
            twist: number("twist", 0.0),
            profile: word("profile"),
            shape: word("shape"),
        };
        made.settle();
        Ok(made)
    }

    /// The settings of a Spline that say all this.
    pub fn write(&self) -> Vec<(&'static str, Value)> {
        let points = Value::List(self.points.iter().map(ControlPoint::write).collect());
        vec![
            ("points", points.write_short().as_str().into()),
            ("cyclic", self.closed.into()),
            ("type", self.kind.as_str().into()),
            ("order", (self.order as i64).into()),
            ("knots", self.knots.as_str().into()),
            ("knot_vector", self.knot_vector.as_str().into()),
            ("taper", neat(self.taper).into()),
            ("twist", neat(self.twist).into()),
            ("shape", self.shape.as_str().into()),
        ]
    }

    /// Puts the handles that follow their neighbors where they belong.
    pub fn settle(&mut self) {
        let round = self.goes_round();
        set_handles(&mut self.points, round);
    }

    /// Two points make no ring.
    pub fn goes_round(&self) -> bool {
        self.closed && self.points.len() > 2
    }

    /// From one point to the next, so many times.
    pub fn stretches(&self) -> usize {
        match self.goes_round() {
            true => self.points.len(),
            false => self.points.len().saturating_sub(1),
        }
    }

    pub(super) fn nurbs(&self) -> Result<Nurbs> {
        let most = self.points.len().min(MOST_ORDER);
        let order = self.order.min(most).max(2);
        let of = |k: &ControlPoint| ([k.at[0], k.at[1], k.at[2], k.radius, k.tilt], k.weight);
        let mut points: Vec<_> = self.points.iter().map(of).collect();
        let round = self.goes_round();
        if round {
            points.extend_from_within(..order - 1);
        }
        let many = points.len();
        let knots = match &*self.knots {
            "custom" if !round => {
                let knots: Option<Vec<f64>> = list(&self.knot_vector)?.iter().map(Value::number).collect();
                let knots = knots.context("The knot vector is no list of numbers")?;
                check_knots(&knots, many, order)?;
                knots
            }
            "uniform" => (0..many + order).map(|i| i as f64).collect(),
            _ if round => (0..many + order).map(|i| i as f64).collect(),
            _ => end_knots(many, order),
        };
        Ok(Nurbs::new(points, knots, order))
    }

    /// Takes over the points and knots of an open curve with the same number of them or more. What else its points say is lost where
    /// there are more.
    fn set_nurbs(&mut self, of: &Nurbs) {
        let point = |([x, y, z, radius, tilt], weight): &([f64; 5], f64)| ControlPoint {
            radius: radius.max(0.0),
            tilt: *tilt,
            weight: *weight,
            ..ControlPoint::new([*x, *y, *z])
        };
        self.points = of.points.iter().map(point).collect();
        self.set_knots(&of.knots);
        (self.order, self.closed) = (of.order, false);
        self.settle();
    }

    fn set_knots(&mut self, knots: &[f64]) {
        self.knots = "custom".into();
        self.knot_vector = Value::List(knots.iter().map(|k| Value::from(*k)).collect()).write_short();
    }

    /// Knots of one's own fit one number of points only.
    fn plain_knots(&mut self) {
        if self.knots == "custom" {
            self.knots = "endpoint".into();
            self.knot_vector.clear();
        }
    }

    /// The curve as places close together: `fine` for each stretch. A straight one needs only its points.
    pub fn line(&self, fine: usize) -> Result<Vec<P3>> {
        Ok(self.along(fine)?.into_iter().map(|on| on.0).collect())
    }

    /// The same with radius and tilt. Closed, it ends where it began.
    pub(super) fn along(&self, fine: usize) -> Result<Vec<On>> {
        if self.points.len() < 2 {
            return Ok(self.points.iter().map(|p| (p.at, p.radius, p.tilt)).collect());
        }
        let round = self.goes_round();
        let mut made = vec![];
        if self.kind == "nurbs" {
            let nurbs = self.nurbs()?;
            let fine = if nurbs.is_straight { 1 } else { fine };
            for two in nurbs.ends.windows(2) {
                made.extend((0..fine).map(|k| nurbs.at(two[0] + (two[1] - two[0]) * k as f64 / fine as f64)));
            }
            made.push(nurbs.at(nurbs.ends[nurbs.ends.len() - 1]));
            if round {
                made.pop();
                made.push(made[0]);
            }
            return Ok(made);
        }
        let straight = self.kind == "poly";
        let fine = if straight { 1 } else { fine };
        for i in 0..self.stretches() {
            let (a, b) = (&self.points[i], &self.points[(i + 1) % self.points.len()]);
            made.extend((0..fine).map(|k| between(a, b, straight, k as f64 * (1.0 / fine as f64))));
        }
        let last = self.points.len() - 1;
        made.push(match round {
            true => made[0],
            false => (self.points[last].at, self.points[last].radius, self.points[last].tilt),
        });
        Ok(made)
    }

    /// In meters.
    pub fn length(&self) -> Result<f64> {
        Ok(self.line(64)?.windows(2).map(|two| far(two[0], two[1])).sum())
    }

    /// Of a curve through its points: what share of its length lies before each of them.
    fn shares(&self) -> Result<Vec<f64>> {
        const FINE: usize = 64;
        let fine = if self.kind == "poly" { 1 } else { FINE };
        let line = self.line(fine)?;
        let mut gone = vec![0.0];
        for two in line.windows(2) {
            gone.push(gone[gone.len() - 1] + far(two[0], two[1]));
        }
        let all = gone[gone.len() - 1].max(1e-300);
        Ok((0..self.points.len()).map(|i| gone[i * fine] / all).collect())
    }

    /// By how many degrees the outline, as it was carried to the end of a line, is turned from how it would begin there.
    fn carried(&self, line: &[P3], fine: usize) -> f64 {
        let all = self.ways(line);
        let fine = self.stops(fine);
        match all.last() {
            Some(way) => angle(
                *way,
                first_axis(*way),
                *axes(&all, 0, fine).last().expect("one for each"),
            ),
            None => 0.0,
        }
    }

    /// For the curve the other way round: by how many degrees the outline at each point would be turned if its points weren't tilted, seen
    /// along the new way. At a corner the two ways round aren't quite the same, and it is the middle between its sides.
    fn carried_back(&self) -> Result<Vec<f64>> {
        let fine = if self.kind == "poly" { 1 } else { 32 };
        let forth = self.ways(&self.line(fine)?);
        let back: Vec<P3> = forth.iter().rev().map(|w| w.map(|x| -x)).collect();
        let stops = self.stops(fine);
        let (x, mut y) = (axes(&forth, 0, stops), axes(&back, back.len() % stops, stops));
        y.reverse();
        let of = |k: usize| angle(forth[k].map(|x| -x), y[k], x[k]);
        let last = forth.len().saturating_sub(1);
        // never a whole turn from one point to the next
        let mut before = of(last);
        let mut next = |to: f64| {
            before += libm::remainder(to - before, 360.0);
            before
        };
        Ok((0..self.points.len())
            .map(|i| {
                if self.kind == "nurbs" {
                    return next(of(last)); // it has no corners
                }
                let (a, b) = (of((i * fine).saturating_sub(1).min(last)), of((i * fine).min(last)));
                next(a + 0.5 * libm::remainder(b - a, 360.0))
            })
            .collect())
    }

    /// How many pieces of its line go from one place where it can have a corner to the next.
    fn stops(&self, fine: usize) -> usize {
        match &*self.kind {
            "poly" => 1,
            "nurbs" => usize::MAX,
            _ => fine,
        }
    }

    /// Which way each piece of a line runs. The first and the last as the curve does at its very ends.
    fn ways(&self, line: &[P3]) -> Vec<P3> {
        let mut last = [1.0, 0.0, 0.0];
        let mut all: Vec<P3> = line
            .windows(2)
            .map(|two| {
                last = unit(add(two[1], two[0], -1.0)).unwrap_or(last);
                last
            })
            .collect();
        let many = all.len();
        if self.kind != "poly" && many > 2 {
            let on = |a: P3, b: P3| unit(add(a, add(a, b, -1.0), 0.5)).unwrap_or(a);
            (all[0], all[many - 1]) = (on(all[0], all[1]), on(all[many - 1], all[many - 2]));
        }
        all
    }

    fn check(&self, what: &[usize]) -> Result<()> {
        if let Some(last) = what.iter().find(|i| **i >= self.points.len()) {
            bail!(
                "There is no point {last}: this curve has points 0 to {}",
                self.points.len().saturating_sub(1)
            );
        }
        Ok(())
    }
}

/// X of an outline that is carried along these ways, as `field::Sweep` does it: round a bend by the smallest turn, and at a corner straight
/// on into the next plane. Every `stops` pieces there can be one, the first after so many.
fn axes(ways: &[P3], first: usize, stops: usize) -> Vec<P3> {
    let mut all: Vec<P3> = vec![];
    for (i, way) in ways.iter().enumerate() {
        let x = match all.last() {
            None => first_axis(*way),
            Some(x) => {
                let flat = |v: P3| add(v, *way, -dot(v, *way));
                let (before, cos) = (ways[i - 1], dot(ways[i - 1], *way));
                let can = i % stops == first;
                if cos > if can { 0.98 } else { -0.99 } {
                    let x = add(*x, add(before, *way, 1.0), -dot(*x, *way) / (1.0 + cos));
                    all.push(unit(flat(x)).unwrap_or(x));
                    continue;
                }
                unit(flat(*x))
                    .filter(|_| dot(flat(*x), flat(*x)) > 1e-12)
                    .or_else(|| unit(flat(before.map(|x| -x))))
                    .unwrap_or(*x)
            }
        };
        all.push(x);
    }
    all
}

/// From one way across an axis to another, in degrees about it.
fn angle(axis: P3, from: P3, to: P3) -> f64 {
    libm::atan2(dot(cross(from, to), axis), dot(from, to)).to_degrees()
}
