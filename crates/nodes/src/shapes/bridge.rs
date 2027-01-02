// SPDX-License-Identifier: GPL-3.0-or-later
//! Two flat faces of a shape joined by what carries the outline of the one over to the other, along parts of circles. It is a step of its
//! own, so the curve stays changeable, and it goes along with the faces.

use std::cell::OnceCell;
use std::f64::consts::{PI, TAU};
use std::sync::Arc;

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_field::outline::{
    LIFTED, LinePoint, along, area, bounds, circle, fitted, from_side, in_pieces, side, sides, straight_line, with_ways,
};
use orrastra_field::{
    Face, Operation, Profile, Rim, Rims, Shape, ShapeKind, Stop, Sweep, add, cross, dot, first_axis, long, scale, sub,
    unit,
};

use super::arcs::arcs;
use super::extrude::{One, is_same, joined, wide};
use super::outline::corner_limit;
use super::{P3, shape};
use crate::{Anchor, Call, Data};

type P2 = [f64; 2];

/// So far, in its size, two outlines may differ and still be the same.
const SAME: f64 = 1e-4;

pub(super) fn bridge(call: &Call) -> Result<Vec<Data>> {
    let of = call.shape("field")?;
    let picked = call.setting("faces").list().unwrap_or_default();
    let picked: Vec<_> = picked.iter().filter_map(|p| Anchor::read(p).ok()).collect();
    let [from, to] = &picked[..] else {
        // as for all steps about faces: nothing for nothing
        ensure!(
            picked.is_empty(),
            "A bridge joins two faces, and this step has {}",
            picked.len()
        );
        return Ok(vec![Data::Field(of)]);
    };
    let [height, roundness] = ["height", "roundness"].map(|id| call.number(id));
    let plan = Plan::of(&of, [from, to], height, roundness)?;
    let gauge = OnceCell::new();
    let feet = plan.rims.each_ref().map(|rims| {
        let one = One {
            call,
            of: &of,
            gauge: &gauge,
            rims,
            beside: &[],
            inset: 0.0,
            grows: None,
            holds: 0.0,
        };
        rims.at.size * one.begins()
    });
    let sweep = plan.path.sweep(plan.outline, feet, plan.size, plan.tilt);
    let body = shape(call, ShapeKind::Sweep(sweep));
    Ok(vec![Data::Field(joined(call, of, vec![body], Operation::Union))])
}

/// Whether a bridge can join two faces at all, or the reason when not. That hangs on the faces alone, not on its height.
pub fn can_bridge(of: &Arc<Shape>, faces: [&Anchor; 2]) -> Result<()> {
    Plan::of(of, faces, 0.0, 1.0).map(drop)
}

/// What goes from one face to the other.
struct Plan {
    rims: [Arc<Rims>; 2],
    /// Of the first face, from its middle.
    outline: Vec<Vec<LinePoint>>,
    path: Path,
    /// Of the other end, in that of the first.
    size: f64,
    tilt: f64,
}

impl Plan {
    fn of(of: &Arc<Shape>, picked: [&Anchor; 2], height: f64, roundness: f64) -> Result<Plan> {
        let [from, to] = picked;
        let with: Vec<Face> = picked.iter().map(|p| p.handle.of[0].clone()).collect();
        let find = |one: &Anchor| of.rims(&one.handle.of[0], one.rest, one.at, &with);
        let (Some(a), Some(b)) = (find(from), find(to)) else {
            bail!(
                "A face that this bridge ends at is gone, or isn't flat any more. Hang it on another one with Attach Again"
            );
        };
        ensure!(
            !is_same(&a, &b),
            "Both ends of this bridge are on the same face. Pick two that lie apart"
        );
        let ends = [End::of(&a), End::of(&b)];
        let way = Way {
            ends: [ends[0].at, ends[1].at],
            goes: [a.at.axes[2], scale(b.at.axes[2], -1.0)],
        };
        let first = {
            let x = first_axis(way.goes[0]);
            [x, cross(way.goes[0], x)]
        };
        let mine = ends[0].seen(&a, first);
        let other = ends[1].seen(&b, first);
        let wider = (largest(&other) / largest(&mine)).sqrt().max(1.0);
        let as_it_lies = |side: P3, axes: [P3; 2]| wider * reach(&mine, axes, side);
        let path = way.path(first, &as_it_lies, height, roundness)?;
        let fit = |path: &Path| {
            let found = fits(&mine, &ends[1].seen(&b, first.map(|x| path.turned(x))));
            let why = "These two faces have different outlines. So far a bridge only joins faces of the same form, whatever their size";
            found.ok_or_else(|| anyhow!(why))
        };
        let (mut size, mut tilt) = fit(&path)?;
        let mut path = path;
        if tilt.abs() > 1e-6 {
            // each side of it can come to the inside of a bend
            let most = wider
                * mine
                    .iter()
                    .flatten()
                    .map(|p| libm::hypot(p[0], p[1]))
                    .fold(0.0, f64::max);
            path = way.path(first, &|_, _| most, height, roundness)?;
            (size, tilt) = fit(&path)?;
        }
        Ok(Plan {
            rims: [a, b],
            outline: mine,
            path,
            size,
            tilt,
        })
    }
}

/// A face as an end: its lines, and the middle of what they hold.
struct End {
    lines: Vec<Vec<LinePoint>>,
    middle: P2,
    at: P3,
}

impl End {
    fn of(rims: &Rims) -> End {
        let lines: Vec<_> = rims.all.iter().map(line).collect();
        let (mut all, mut sum) = (0.0, [0.0; 2]);
        for (line, rim) in lines.iter().zip(&rims.all) {
            let sign = if rim.is_hole { -1.0 } else { 1.0 };
            let middle = [0, 1].map(|k| 0.5 * bounds(line).iter().map(|p| p[k]).sum::<f64>());
            let pieces = in_pieces(line, 0.05);
            for (i, p) in pieces.iter().enumerate() {
                let q = pieces[(i + 1) % pieces.len()];
                let [p, q] = [*p, q].map(|p| [p[0] - middle[0], p[1] - middle[1]]);
                let two = sign * (p[0] * q[1] - p[1] * q[0]);
                all += two;
                (0..2).for_each(|k| sum[k] += two * ((p[k] + q[k]) / 3.0 + middle[k]));
            }
        }
        let middle = sum.map(|x| x / all);
        End {
            at: rims.at.outside([middle[0], middle[1], 0.0]),
            lines,
            middle,
        }
    }

    /// Its lines from its middle, along two axes square to its plane's Z. Seen from behind they go the other way round.
    fn seen(&self, rims: &Rims, axes: [P3; 2]) -> Vec<Vec<LinePoint>> {
        let [x, y, z] = rims.at.axes;
        let behind = dot(cross(axes[0], axes[1]), z) < 0.0;
        let one = |line: &Vec<LinePoint>| -> Vec<LinePoint> {
            let n = line.len();
            let goes = |p: LinePoint| {
                let on = add(scale(x, p[0] - self.middle[0]), scale(y, p[1] - self.middle[1]));
                axes.map(|axis| rims.at.size * dot(on, axis))
            };
            let mut seen: Vec<LinePoint> = (0..n)
                .map(|i| {
                    let ([a, b], bend) = (
                        goes(line[i]),
                        if behind { line[(i + n - 1) % n][2] } else { line[i][2] },
                    );
                    [a, b, bend]
                })
                .collect();
            if behind {
                seen.reverse();
            }
            seen
        };
        self.lines.iter().map(one).collect()
    }
}

/// A line with its round pieces as such.
fn line(rim: &Rim) -> Vec<LinePoint> {
    let n = rim.points.len();
    if let Some(([x, y], r)) = rim.circle {
        return vec![[x - r, y, 1.0], [x + r, y, 1.0]];
    }
    if rim.corner > 0.0 {
        return rounded(rim);
    }
    let mut all: Vec<LinePoint> = vec![];
    let mut arcs = arcs(rim).into_iter().peekable();
    let mut i = 0;
    while i < n {
        let at = |i: usize| rim.points[i % n];
        if let Some(arc) = arcs.next_if(|arc| arc.first == i) {
            // in parts of half a turn at most
            let parts = (arc.turn.abs() / PI).ceil().max(1.0);
            let (center, each) = (arc.round.center, arc.turn / parts);
            for k in 0..parts as usize {
                let (sin, cos) = libm::sincos(arc.from + k as f64 * each);
                let p = match k {
                    0 => at(i),
                    _ => [center[0] + arc.round.radius * cos, center[1] + arc.round.radius * sin],
                };
                all.push([p[0], p[1], libm::tan(0.25 * each)]);
            }
            i += arc.many;
            continue;
        }
        // any other curve comes in very many bits that hardly turn
        let bits = (i..n).take_while(|k| *k == i || rim.sides[*k].beside == rim.sides[i].beside && !turns(rim, *k));
        let many = bits.count();
        if many >= 8 {
            let places: Vec<P2> = (i..=i + many).map(at).collect();
            all.extend(fitted(&with_ways(&places, false), 1e-5 * wide(rim)));
        } else {
            all.extend(straight_line((i..i + many).map(at)));
        }
        i += many;
    }
    all
}

/// Whether the line has a corner at a point.
fn turns(rim: &Rim, i: usize) -> bool {
    let n = rim.points.len();
    let [a, b, c] = [i + n - 1, i, i + 1].map(|i| rim.points[i % n]);
    let (u, v) = ([b[0] - a[0], b[1] - a[1]], [c[0] - b[0], c[1] - b[1]]);
    libm::atan2(u[0] * v[1] - u[1] * v[0], u[0] * v[0] + u[1] * v[1]).abs() > 0.1
}

/// Straight sides, and every outside corner as round as the rim says.
fn rounded(rim: &Rim) -> Vec<LinePoint> {
    let n = rim.points.len();
    let sharp = straight_line(rim.points.iter().copied());
    let r = rim.corner.min(corner_limit(&sharp, true));
    let corner = |i: usize| {
        let [a, p, b] = [i + n - 1, i, i + 1].map(|i| rim.points[i % n]);
        let to = |q: P2| {
            let far = libm::hypot(q[0] - p[0], q[1] - p[1]).max(f64::MIN_POSITIVE);
            [(q[0] - p[0]) / far, (q[1] - p[1]) / far]
        };
        let (u, v) = (to(a), to(b));
        let turn = PI - libm::atan2((u[0] * v[1] - u[1] * v[0]).abs(), u[0] * v[0] + u[1] * v[1]);
        if v[0] * u[1] - v[1] * u[0] <= 0.0 || turn < 1e-6 {
            return vec![[p[0], p[1], 0.0]];
        }
        let back = r * libm::tan(0.5 * turn);
        vec![
            [p[0] + back * u[0], p[1] + back * u[1], libm::tan(0.25 * turn)],
            [p[0] + back * v[0], p[1] + back * v[1], 0.0],
        ]
    };
    (0..n).flat_map(corner).collect()
}

/// How far lines go out along one way, which is told in two axes.
fn reach(lines: &[Vec<LinePoint>], axes: [P3; 2], way: P3) -> f64 {
    let [x, y] = axes.map(|axis| dot(axis, way));
    let goes = |line: &Vec<LinePoint>| {
        let turned: Vec<LinePoint> = line
            .iter()
            .map(|p| [p[0] * x + p[1] * y, p[1] * x - p[0] * y, p[2]])
            .collect();
        bounds(&turned)[1][0]
    };
    lines.iter().map(goes).fold(0.0, f64::max)
}

/// How much larger the first lines have to get and how far to turn, in radians, to be the second ones. The least turn of all.
fn fits(a: &[Vec<LinePoint>], b: &[Vec<LinePoint>]) -> Option<(f64, f64)> {
    if a.len() != b.len() {
        return None;
    }
    let size = (largest(b) / largest(a)).sqrt();
    let wide = reach(b, [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]], [1.0, 0.0, 0.0]).max(largest(b).sqrt());
    let near = SAME * wide;
    // what stands out of the middle says how they turn; of circles around it nothing does
    let marks = |lines: &[Vec<LinePoint>]| -> Vec<P2> {
        let each = lines.iter().flat_map(|line| match is_circle(line) {
            Some((middle, _)) => vec![middle],
            None => line.iter().map(|p| [p[0], p[1]]).collect(),
        });
        each.collect()
    };
    let far = |p: &P2| libm::hypot(p[0], p[1]);
    let first = marks(a).into_iter().max_by(|p, q| far(p).total_cmp(&far(q)))?;
    let is = |turn: f64| {
        let (sin, cos) = libm::sincos(turn);
        let goes = |p: P2| [size * (p[0] * cos - p[1] * sin), size * (p[0] * sin + p[1] * cos)];
        let back = |p: P2| [(p[0] * cos + p[1] * sin) / size, (p[1] * cos - p[0] * sin) / size];
        on(a, b, &goes, near) && on(b, a, &back, near / size)
    };
    if size * far(&first) <= near {
        return is(0.0).then_some((size, 0.0));
    }
    let angle = |p: &P2| libm::atan2(p[1], p[0]);
    let alike = marks(b)
        .into_iter()
        .filter(|q| (far(q) - size * far(&first)).abs() <= near);
    let mut turns: Vec<f64> = alike
        .map(|q| (angle(&q) - angle(&first) + PI).rem_euclid(TAU) - PI)
        .collect();
    // of two that are as short the one to the left, whatever the last digits say
    turns.sort_by(|a, b| (a.abs() - 1e-6 * a.signum()).total_cmp(&(b.abs() - 1e-6 * b.signum())));
    turns.into_iter().find(|turn| is(*turn)).map(|turn| (size, turn))
}

/// Twice what the largest of them covers.
fn largest(lines: &[Vec<LinePoint>]) -> f64 {
    lines.iter().map(|line| area(line).abs()).fold(0.0, f64::max)
}

fn is_circle(line: &[LinePoint]) -> Option<(P2, f64)> {
    let (ends, bend) = side(line, 0);
    let first = circle(ends, bend)?;
    let same = |i: usize| {
        let (ends, bend) = side(line, i);
        let other = circle(ends, bend);
        other
            .is_some_and(|(c, r)| libm::hypot(c[0] - first.0[0], c[1] - first.0[1]).max((r - first.1).abs()) < 1e-6 * r)
    };
    (1..line.len()).all(same).then_some(first)
}

/// Whether all sides of the first lines, when they are put so, lie on those of the second.
fn on(a: &[Vec<LinePoint>], b: &[Vec<LinePoint>], goes: &dyn Fn(P2) -> P2, near: f64) -> bool {
    a.iter().all(|line| {
        sides(line).all(|i| {
            let (ends, bend) = side(line, i);
            [0.0, 0.25, 0.5, 0.75].into_iter().all(|t| {
                let p = goes(along(ends, bend, t)[0]);
                b.iter()
                    .any(|line| sides(line).any(|k| from_side(p, line, k)[0] <= near))
            })
        })
    })
}

/// Where the middle line starts and ends, and which way it goes there.
struct Way {
    ends: [P3; 2],
    goes: [P3; 2],
}

/// Straight pieces, and the corners between them cut round.
struct Path {
    places: Vec<P3>,
    /// On the way to the next place, in a part of a circle where it lies beside the straight one.
    middles: Vec<P3>,
    /// Which way it goes, before, between and after the corners.
    ways: Vec<P3>,
}

impl Way {
    /// Straight out of both faces up to a corner, and straight between the two: that is a curve when the corners are cut as round as they can
    /// be. With `height` 0 nothing straight is left, and with more
    /// of it all goes so much farther out. `reach` is how far the outline goes to one side, with
    /// its axes there; `axes` are those at the start.
    fn path(&self, axes: [P3; 2], reach: &dyn Fn(P3, [P3; 2]) -> f64, height: f64, roundness: f64) -> Result<Path> {
        let ([from, to], [out, comes]) = (self.ends, self.goes);
        let all = sub(to, from);
        let far = long(all);
        let even = self.even().filter(|high| *high < 50.0 * far);
        let Some(even) = even else {
            bail!(
                "These two faces look away from each other, so no single curve joins them. Pick two that look the same way, toward each other, or to one side"
            );
        };
        let corners = |high: f64| [add(from, scale(out, high)), sub(to, scale(comes, high))];
        // how much of the straight pieces the inside of each corner takes
        let has_room = |high: f64| {
            let [a, b] = corners(high);
            let between = long(sub(b, a));
            if between <= 1e-9 * far {
                return false;
            }
            let on = scale(sub(b, a), 1.0 / between);
            let needs = [(out, on, axes), (on, comes, axes.map(|v| turn(v, out, on)))].map(|(a, b, axes)| {
                // to the inside of the corner, square to the piece before it
                let inside = sub(b, scale(a, dot(a, b)));
                match long(inside) > 1e-9 {
                    true => reach(unit(inside), axes) * half_tan(a, b),
                    false => 0.0,
                }
            });
            let fits = |need: &f64| *need <= high.min(0.5 * between) * (1.0 + 1e-6);
            dot(out, on) > -0.999 && dot(on, comes) > -0.999 && needs.iter().all(fits)
        };
        ensure!(
            has_room(even),
            "These two faces are too close to each other, or the outline is too wide, for a curve between them"
        );
        let mut high = even + height;
        if !has_room(high) {
            // as far as it goes
            let (mut good, mut bad) = (even, high);
            for _ in 0..50 {
                let half = 0.5 * (good + bad);
                *(if has_room(half) { &mut good } else { &mut bad }) = half;
            }
            high = good;
        }
        let [a, b] = corners(high);
        let on = unit(sub(b, a));
        let cut = roundness.clamp(0.0, 1.0) * high.min(0.5 * long(sub(b, a)));
        let mut path = Path {
            places: vec![from],
            middles: vec![],
            ways: vec![out, on, comes],
        };
        path.corner(a, out, on, cut);
        path.corner(b, on, comes, cut);
        path.straight(to);
        Ok(path)
    }

    /// How far from the faces the corners are when two parts of circles that run into each other are all there is. Where they would go round
    /// farther than a quarter without need, less far.
    fn even(&self) -> Option<f64> {
        let [out, comes] = self.goes;
        let all = sub(self.ends[1], self.ends[0]);
        let (square, on) = (2.0 * (1.0 - dot(out, comes)), dot(all, add(out, comes)));
        let high = dot(all, all) / (on + (on * on + square * dot(all, all)).sqrt());
        let quarter = self.goes.map(|way| dot(all, way) / (1.0 + dot(out, comes)).max(1e-9));
        let least = quarter[0].min(quarter[1]);
        let high = if least > 1e-6 * long(all) {
            high.min(least)
        } else {
            high
        };
        (high.is_finite() && high > 0.0).then_some(high)
    }
}

/// The tangent of half the angle between two ways.
fn half_tan(a: P3, b: P3) -> f64 {
    let cos = dot(a, b);
    ((1.0 - cos) / (1.0 + cos).max(1e-12)).max(0.0).sqrt()
}

/// Turned with the way `a` to where that is `b`, by the shortest way.
fn turn(v: P3, a: P3, b: P3) -> P3 {
    let (axis, cos) = (cross(a, b), dot(a, b));
    let round = scale(axis, dot(axis, v) / (1.0 + cos).max(1e-12));
    add(add(scale(v, cos), cross(axis, v)), round)
}

impl Path {
    fn straight(&mut self, to: P3) {
        let from = self.places[self.places.len() - 1];
        if long(sub(to, from)) > 1e-9 * (1.0 + long(to)) {
            self.middles.push(scale(add(from, to), 0.5));
            self.places.push(to);
        }
    }

    /// Up to a corner and past it, cut so far before and after it.
    fn corner(&mut self, at: P3, comes: P3, goes: P3, cut: f64) {
        let [from, to] = [sub(at, scale(comes, cut)), add(at, scale(goes, cut))];
        self.straight(from);
        let half = scale(add(from, to), 0.5);
        let chord = 0.5 * long(sub(to, from));
        if cut <= 0.0 || long(sub(at, half)) < 1e-9 * cut {
            self.straight(to);
            return;
        }
        // as far over the chord as the circle goes that leaves along both ways
        let share = chord / cut;
        self.middles
            .push(add(half, scale(sub(at, half), share / (1.0 + share))));
        self.places.push(to);
    }

    /// What is square to its start, taken along to its end.
    fn turned(&self, v: P3) -> P3 {
        self.ways.windows(2).fold(v, |v, two| turn(v, two[0], two[1]))
    }

    /// The outline carried along it, from so far under one face to so far under the other. It grows and turns evenly on its way.
    fn sweep(self, lines: Vec<Vec<LinePoint>>, feet: [f64; 2], size: f64, tilt: f64) -> Sweep {
        let (n, ways) = (self.places.len(), [self.ways[0], self.ways[2]]);
        let mut went = vec![0.0];
        for (two, middle) in self.places.windows(2).zip(&self.middles) {
            let (half, chord) = (
                long(sub(*middle, scale(add(two[0], two[1]), 0.5))),
                0.5 * long(sub(two[1], two[0])),
            );
            let quarter = libm::atan2(half, chord);
            let long = if quarter > 1e-9 {
                chord * 4.0 * quarter / libm::sin(2.0 * quarter)
            } else {
                2.0 * chord
            };
            went.push(went[went.len() - 1] + long);
        }
        let share = |i: usize| went[i] / went[n - 1];
        let stop = |at: P3, share: f64| Stop {
            at,
            size: 1.0 + (size - 1.0) * share,
            tilt: tilt * share,
        };
        let ends = [
            sub(self.places[0], scale(ways[0], feet[0])),
            add(self.places[n - 1], scale(ways[1], feet[1])),
        ];
        let inner = self.places.iter().enumerate().map(|(i, at)| stop(*at, share(i)));
        let stops = [stop(ends[0], 0.0)]
            .into_iter()
            .chain(inner)
            .chain([stop(ends[1], 1.0)]);
        let feet = [(ends[0], self.places[0]), (self.places[n - 1], ends[1])].map(|(a, b)| scale(add(a, b), 0.5));
        let middles = [feet[0]].into_iter().chain(self.middles).chain([feet[1]]);
        let lifts = lines.len() > 1;
        let closed = |line: Vec<LinePoint>| {
            let [x, y, _] = line[0];
            line.into_iter().chain(lifts.then_some([x, y, LIFTED]))
        };
        let round = match &lines[..] {
            [line] => is_circle(line).filter(|(c, r)| libm::hypot(c[0], c[1]) < 1e-9 * r),
            _ => None,
        };
        Sweep {
            stops: stops.collect(),
            middles: middles.collect(),
            profile: match round {
                Some((_, r)) => Profile::Round(r),
                None => Profile::Drawn(lines.into_iter().flat_map(closed).collect()),
            },
            flat: true,
            closed: false,
        }
    }
}
