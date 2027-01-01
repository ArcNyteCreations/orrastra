// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the copies of a pattern stand that follow a line, or fill an area with lines around it.

use std::sync::Arc;

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_field::outline::{LinePoint, NearSides, along, bounds, in_pieces, is_inside, long, side};
use orrastra_field::{Contour, Pulled, Shape, ShapeKind, Spot};
use orrastra_scene::Value;

use super::pattern::{ROW, back, moved};
use crate::Call;

type P2 = [f64; 2];

/// The lines, and those that only go there and back: in the middle of a mirrored part, where no copy may lie in its own image.
fn lines(call: &Call) -> Result<[Vec<Vec<LinePoint>>; 2]> {
    let text = call.word("path");
    ensure!(
        !text.trim().is_empty(),
        "It has no line yet. Repeat along Edges and Fill a Face give it one"
    );
    let read = Value::read(text).ok().and_then(|v| v.outline());
    let read = read.ok_or_else(|| anyhow!("The line is a list of points: [[x, y], ...]"))?;
    let mut all: Vec<Vec<LinePoint>> = read
        .iter()
        .map(|line| line.iter().map(|p| [p.at[0], p.at[1], p.bend]).collect())
        .collect();
    ensure!(
        all.iter().flatten().flatten().all(|x| x.is_finite()) && all.iter().all(|line| line.len() > 1),
        "The line is a list of points: [[x, y], ...]"
    );
    // the point that closes a line is the first one again, and no round side begins there
    for line in &mut all {
        let n = line.len();
        if line[0][..2] == line[n - 1][..2] {
            line[n - 1][2] = 0.0;
        }
    }
    // straight there and back; two half circles are a round face
    let is_middle = |line: &Vec<LinePoint>| line.len() == 3 && line[0] == line[2] && line[1][2] == 0.0;
    let (middles, lines): (Vec<_>, Vec<_>) = all.into_iter().partition(is_middle);
    ensure!(
        !lines.is_empty(),
        "It has no line yet. Repeat along Edges and Fill a Face give it one"
    );
    Ok([lines, middles])
}

/// Whether what has these corners there keeps off the middle. What lies just in the middle is its own image, and may.
fn keeps_off(middles: &[Vec<LinePoint>], stands: &[P2], round: f64, turn: f64, at: P2) -> bool {
    let (sin, cos) = libm::sincos(turn);
    middles.iter().all(|line| {
        let [a, b] = [line[0], line[1]];
        let long = (b[0] - a[0]).hypot(b[1] - a[1]).max(1e-300);
        let off = |p: P2| ((b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])) / long;
        let middle = off(at);
        let clear = |s: &P2| {
            let p = [at[0] + s[0] * cos - s[1] * sin, at[1] + s[0] * sin + s[1] * cos];
            off(p) * middle.signum() > round - 1e-9
        };
        middle.abs() < 1e-6 * long || stands.iter().all(clear)
    })
}

/// A line to walk along. It is closed when it ends where it begins.
struct Walk {
    points: Vec<LinePoint>,
    /// How far it is from the beginning to the end of each side.
    ends: Vec<f64>,
    closed: bool,
}

impl Walk {
    fn new(points: Vec<LinePoint>) -> Walk {
        let last = points.len() - 1;
        let closed = last > 1 && (0..2).all(|k| points[0][k] == points[last][k]);
        let mut far = 0.0;
        let ends = (0..last).map(|i| {
            let (ends, bend) = side(&points, i);
            far += long(ends, bend);
            far
        });
        let ends = ends.collect();
        Walk { points, ends, closed }
    }

    fn long(&self) -> f64 {
        *self.ends.last().expect("it has a side")
    }

    /// The place this far along it, and which way the line goes there. At a corner it is the way between both.
    fn at(&self, far: f64) -> [P2; 2] {
        let whole = self.long();
        let far = match self.closed {
            true => far.rem_euclid(whole),
            false => far.clamp(0.0, whole),
        };
        let n = self.ends.len();
        let i = self.ends.partition_point(|end| *end < far).min(n - 1);
        let begins = if i == 0 { 0.0 } else { self.ends[i - 1] };
        let size = (self.ends[i] - begins).max(1e-300);
        let t = (far - begins) / size;
        let on = |i: usize, t: f64| {
            let (ends, bend) = side(&self.points, i);
            along(ends, bend, t)
        };
        let [at, way] = on(i, t);
        let near = 1e-6 * whole;
        let other = match () {
            () if self.ends[i] - far < near && (i + 1 < n || self.closed) => on((i + 1) % n, 0.0)[1],
            () if far - begins < near && (i > 0 || self.closed) => on((i + n - 1) % n, 1.0)[1],
            () => way,
        };
        let sum = [way[0] + other[0], way[1] + other[1]];
        match sum[0].hypot(sum[1]) > 1e-6 {
            true => [at, sum],
            false => [at, way], // it turns back
        }
    }

    /// The place nearest to this one: how far along it is, and how far away.
    fn nearest(&self, p: P2) -> [f64; 2] {
        let mut best = [0.0, f64::INFINITY];
        for i in 0..self.ends.len() {
            let (ends, bend) = side(&self.points, i);
            let far = |t: f64| {
                let [x, y] = along(ends, bend, t)[0];
                (x - p[0]).hypot(y - p[1])
            };
            let parts = if bend == 0.0 { 1 } else { 32 };
            let first = (0..=parts).map(|k| f64::from(k) / f64::from(parts));
            let first = first.min_by(|a, b| far(*a).total_cmp(&far(*b))).expect("there are two");
            let step = 1.0 / f64::from(parts);
            let (mut low, mut high) = ((first - step).max(0.0), (first + step).min(1.0));
            for _ in 0..80 {
                let (a, b) = (low + (high - low) / 3.0, high - (high - low) / 3.0);
                if far(a) < far(b) { high = b } else { low = a }
            }
            let t = [0.0, 1.0, 0.5 * (low + high)];
            let t = t.into_iter().min_by(|a, b| far(*a).total_cmp(&far(*b))).expect("three");
            if far(t) < best[1] {
                let begins = if i == 0 { 0.0 } else { self.ends[i - 1] };
                best = [begins + t * (self.ends[i] - begins), far(t)];
            }
        }
        best
    }
}

fn own(there: Spot, seat: Spot) -> P2 {
    let [x, y, _] = there.inside(seat.at);
    [x, y]
}

/// Along the line nearest to the first, from where that is. Each is as far beside the line as the first.
pub(super) fn along_line(call: &Call, there: Spot, seat: Spot, solid: &Arc<Shape>) -> Result<Vec<(i64, Spot)>> {
    let first = own(there, seat);
    let [lines, middles] = lines(call)?;
    let (stands, round) = around(solid, there, seat);
    let walks = lines.into_iter().map(Walk::new);
    let walk = walks
        .min_by(|a, b| a.nearest(first)[1].total_cmp(&b.nearest(first)[1]))
        .expect("it has a line");
    let (begins, whole) = (walk.nearest(first)[0], walk.long());
    let (mut spacing, mut count) = (call.number("spacing"), call.number("count").floor());
    let little = 1e-6;
    // an open line has its ends: how many have room before the first and after it
    let room = |spacing: f64| {
        let (back, on) = match spacing > 0.0 {
            true => (begins, whole - begins),
            false => (whole - begins, begins),
        };
        [back, on].map(|far| (far / spacing.abs() + little).floor().min(1e9) as i64)
    };
    let word = call.word("fit");
    if word != "length" && (spacing == 0.0 || whole <= 0.0) {
        return Ok(vec![]); // where a drag begins
    }
    let (mut from, mut to) = match call.on("centered") {
        true => ((1 - count as i64) / 2, count as i64 / 2),
        false => (0, count as i64 - 1),
    };
    match (word, walk.closed) {
        ("length", true) => spacing = (whole / count).copysign(spacing),
        ("length", false) => {
            // to the end that is farther away
            let on = if begins <= 0.5 * whole { whole - begins } else { -begins };
            spacing = on / (count - 1.0).max(1.0);
            (from, to) = (0, count as i64 - 1);
        }
        ("fill", true) => {
            count = (whole / spacing.abs()).round().max(1.0);
            spacing = (whole / count).copysign(spacing);
            (from, to) = (0, count.min(1e9) as i64 - 1);
        }
        ("fill", false) => {
            let [back, on] = room(spacing);
            (from, to) = (-back, on);
        }
        (_, true) => {
            let most = (whole / spacing.abs() + little).floor().clamp(1.0, 1e9) as i64;
            to = to.min(from + most - 1);
        }
        (_, false) => {
            let [back, on] = room(spacing);
            (from, to) = (from.max(-back), to.min(on));
        }
    }
    ensure!(
        to - from < ROW / 2,
        "{} copies are too many along one line: {} is the most. Make the spacing larger",
        to - from + 1,
        ROW / 2
    );
    let [at, way] = walk.at(begins);
    let one = |i: i64| {
        let [to, goes] = walk.at(begins + spacing * i as f64);
        let turn = libm::atan2(way[0] * goes[1] - way[1] * goes[0], way[0] * goes[0] + way[1] * goes[1]);
        let stands_at = {
            let (sin, cos) = libm::sincos(turn);
            let [x, y] = [first[0] - at[0], first[1] - at[1]];
            [to[0] + x * cos - y * sin, to[1] + x * sin + y * cos]
        };
        let turned = if call.on("turns") { turn } else { 0.0 };
        if !keeps_off(&middles, &stands, round, turned, stands_at) {
            return None;
        }
        let onto = Spot::new([to[0], to[1], 0.0], [0.0, 0.0, turn.to_degrees()], 1.0);
        let round = there.then(&onto).then(&moved([-at[0], -at[1], 0.0])).then(&back(there));
        let spot = match call.on("turns") {
            true => round,
            false => moved(orrastra_field::sub(round.outside(seat.at), seat.at)),
        };
        Some((i, spot))
    };
    Ok((from..=to).filter(|i| *i != 0).filter_map(one).collect())
}

/// In rows over all that lies inside the lines, each where the first and the spacing say.
pub(super) fn over_area(
    call: &Call,
    there: Spot,
    seat: Spot,
    solid: &Arc<Shape>,
    most: usize,
) -> Result<Vec<(i64, Spot)>> {
    const TRIED: f64 = 2e5;
    let [lines, middles] = lines(call)?;
    let first = own(there, seat);
    let (along, down) = (call.number("spacing").abs(), call.number("row_spacing").abs());
    if along == 0.0 || down == 0.0 {
        return Ok(vec![]); // where a drag begins
    }
    let (sin, cos) = libm::sincos(call.number("turn").to_radians());
    let corners = lines.iter().flat_map(|line| {
        let [low, high] = bounds(line);
        [
            [low[0], low[1]],
            [high[0], low[1]],
            [low[0], high[1]],
            [high[0], high[1]],
        ]
    });
    let (mut low, mut high) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for p in corners {
        let [x, y] = [p[0] - first[0], p[1] - first[1]];
        let on = [(x * cos + y * sin) / along, (y * cos - x * sin) / down];
        for k in 0..2 {
            (low[k], high[k]) = (low[k].min(on[k]), high[k].max(on[k]));
        }
    }
    let tried = (high[0] - low[0] + 2.0) * (high[1] - low[1] + 2.0);
    let side = (ROW / 2) as f64;
    ensure!(
        tried < TRIED && low[0].abs().max(high[0].abs()) < side - 1.0,
        "So many don't go into one pattern. Make the spacing larger"
    );
    let near: Vec<NearSides> = lines.iter().map(|line| NearSides::new(line)).collect();
    let (stands, round) = around(solid, there, seat);
    let (margin, clipped) = (call.number("margin"), call.on("clipped"));
    let inside = |p: P2| lines.iter().filter(|line| is_inside(line, p)).count() % 2 == 1;
    // a hole or a tongue of the area can lie inside a copy without coming near its corners
    let ends: Vec<P2> = lines.iter().flat_map(|line| in_pieces(line, 0.2)).collect();
    // and an edge of it can go right through one, past all four
    let sides: Vec<[P2; 2]> = lines
        .iter()
        .flat_map(|line| {
            let all = in_pieces(line, 0.2);
            let n = all.len();
            (0..n).map(move |i| [all[i], all[(i + 1) % n]]).collect::<Vec<_>>()
        })
        .collect();
    let crosses = |at: P2| {
        stands.len() > 2
            && sides.iter().any(|[p, q]| {
                let (mut from, mut to) = (0.0f64, 1.0f64);
                for i in 0..stands.len() {
                    let (a, b) = (stands[i], stands[(i + 1) % stands.len()]);
                    let e = [b[0] - a[0], b[1] - a[1]];
                    let long = e[0].hypot(e[1]).max(1e-300);
                    let [u, v] = [p, q].map(|p| {
                        let w = [p[0] - at[0] - a[0], p[1] - at[1] - a[1]];
                        (e[0] * w[1] - e[1] * w[0]) / long - 1e-9
                    });
                    match (u > 0.0, v > 0.0) {
                        (true, true) => {}
                        (false, false) => return false,
                        (true, false) => to = to.min(u / (u - v)),
                        (false, true) => from = from.max(u / (u - v)),
                    }
                }
                from < to
            })
    };
    let covers = |at: P2| {
        stands.len() > 2
            && ends.iter().any(|p| {
                let p = [p[0] - at[0], p[1] - at[1]];
                (0..stands.len()).all(|i| {
                    let (a, b) = (stands[i], stands[(i + 1) % stands.len()]);
                    let (e, w) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
                    (e[0] * w[1] - e[1] * w[0]) / e[0].hypot(e[1]).max(1e-300) > -margin
                })
            })
    };
    let fits = |at: P2| {
        if !keeps_off(&middles, &stands, round, 0.0, at) {
            return false;
        }
        if clipped {
            return inside(at);
        }
        inside(at)
            && stands.iter().all(|s| {
                let p = [at[0] + s[0], at[1] + s[1]];
                inside(p) && near.iter().all(|line| line.all_beyond(p, margin + round - 1e-9))
            })
            && !covers(at)
            && !crosses(at)
    };
    let mut all = vec![];
    for row in low[1].floor() as i64..=high[1].ceil() as i64 {
        let half = if call.on("stagger") && row % 2 != 0 { 0.5 } else { 0.0 };
        for i in low[0].floor() as i64 - 1..=high[0].ceil() as i64 {
            let (x, y) = (along * (i as f64 + half), down * row as f64);
            let by = [x * cos - y * sin, x * sin + y * cos];
            if (i, row) == (0, 0) || !fits([first[0] + by[0], first[1] + by[1]]) {
                continue;
            }
            if all.len() >= most {
                bail!("More than {most} would have room, and that is the most. Make the spacing larger");
            }
            all.push((row * ROW + i, moved(there.turn([by[0], by[1], 0.0]))));
        }
    }
    Ok(all)
}

/// The corners of what is repeated, from where it stands and going round to the left, and how far it goes round each of them.
fn around(solid: &Arc<Shape>, there: Spot, seat: Spot) -> (Vec<P2>, f64) {
    let on_plane = |p: [f64; 3]| {
        let [x, y, _] = there.inside(p);
        let [a, b] = own(there, seat);
        [x - a, y - b]
    };
    if let ShapeKind::Placed(spot, of) = &solid.kind
        && let ShapeKind::Pulled(pulled) = &of.kind
    {
        let Pulled {
            outline,
            half: [w, h],
            turn,
            ..
        } = pulled;
        let size = spot.size / there.size;
        if let Contour::Circle = outline {
            return (vec![[0.0, 0.0]], w * size);
        }
        let h = if matches!(outline, Contour::Box) { h } else { w };
        if !matches!(outline, Contour::Drawn(_)) {
            let (sin, cos) = libm::sincos(*turn);
            let corners = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]].map(|[a, b]| {
                let [x, y] = [a * w, b * h];
                let own = [x * cos - y * sin, x * sin + y * cos, 0.0];
                on_plane(spot.outside(pulled.spot().outside(own)))
            });
            return (corners.into(), 0.0);
        }
    }
    let [low, high] = orrastra_field::Gauge::new(solid).size();
    let all = (0..8).map(|i| on_plane(std::array::from_fn(|k| if i >> k & 1 == 0 { low[k] } else { high[k] })));
    let (mut a, mut b) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    for p in all {
        for k in 0..2 {
            (a[k], b[k]) = (a[k].min(p[k]), b[k].max(p[k]));
        }
    }
    (vec![a, [b[0], a[1]], b, [a[0], b[1]]], 0.0)
}
