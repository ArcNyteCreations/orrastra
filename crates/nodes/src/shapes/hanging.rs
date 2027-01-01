// SPDX-License-Identifier: GPL-3.0-or-later
//! Hanging Cable: a rope, cable or chain between two places, in the curve that its own weight gives it.

use std::f64::consts::{PI, TAU};

use anyhow::{Result, ensure};
use libm::{asinh, cosh, sin, sincos, sinh, sqrt};
use orrastra_field::{Change, Profile, ShapeKind, Spot, Stop, Sweep};
use orrastra_geometry::{Column, Cuts, Faces, Geometry};

use super::{P3, all, changed, shape};
use crate::{Call, Data};

/// The settings that name an object which holds an end, and those that say where that end is without one.
pub(super) const HELD: &[&str] = &["start_on", "end_on"];
const ENDS: [&str; 2] = ["start", "end"];

const EARTH: f64 = 9.81;
/// Of air, by how much a round thing holds against it.
const AIR: f64 = 1.2 * 1.1;
/// The strands of a rope go round once in so many of its widths.
const LAY: f64 = 3.5;
/// So far from its true line a wire may lie, in its radius. It goes along parts of circles, each running on from the one before as it does.
const OFF: f64 = 0.015;
/// A rope with more such parts is drawn smooth: from where all of it is seen nobody sees a strand.
const ROPE_MOST: usize = 20_000;
const LINKS_MOST: f64 = 20_000.0;

fn plus(a: P3, b: P3, by: f64) -> P3 {
    std::array::from_fn(|k| a[k] + by * b[k])
}

fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn long(a: P3) -> f64 {
    sqrt(dot(a, a))
}

fn cross(a: P3, b: P3) -> P3 {
    std::array::from_fn(|i| a[(i + 1) % 3] * b[(i + 2) % 3] - a[(i + 2) % 3] * b[(i + 1) % 3])
}

fn unit(a: P3) -> P3 {
    let by = long(a).max(1e-12);
    a.map(|x| x / by)
}

/// How wide the curve of a cable is that is this long, over a way this far across and up: 2a sinh(across / 2a) = √(long² - up²). None when it
/// is pulled straight.
fn width(across: f64, up: f64, long: f64) -> Option<f64> {
    let want = sqrt((long * long - up * up).max(0.0)) / across;
    if want <= 1.0 + 1e-12 {
        return None;
    }
    let mut x = match want < 3.0 {
        true => sqrt(6.0 * (want - 1.0)),
        false => libm::log(2.0 * want) + libm::log(libm::log(2.0 * want)),
    };
    for _ in 0..60 {
        let step = (sinh(x) - want * x) / (cosh(x) - want);
        x = (x - step).max(0.5 * x);
        if step.abs() < 1e-14 * x {
            break;
        }
    }
    Some(0.5 * across / x)
}

/// Where the lowest place of such a curve is, across from its start.
fn lowest(across: f64, up: f64, a: f64) -> f64 {
    0.5 * across - a * asinh(up / (2.0 * a * sinh(0.5 * across / a)))
}

/// How far it hangs below the straight line between its ends, straight down, where that is most.
fn sag(across: f64, up: f64, long: f64) -> f64 {
    if across < 1e-9 * long.max(1e-9) {
        return (0.5 * (long - up.abs())).max(0.0);
    }
    let Some(a) = width(across, up, long) else { return 0.0 };
    let low = lowest(across, up, a);
    let x = low + a * asinh(up / across); // where it runs as steeply as the line
    let y = a * (cosh((x - low) / a) - cosh(low / a));
    (up * x / across - y).max(0.0)
}

/// How long it is when it hangs so far below that line.
fn length(across: f64, up: f64, wanted: f64) -> f64 {
    let straight = libm::hypot(across, up);
    if wanted <= 0.0 {
        return straight;
    }
    let (mut low, mut high) = (straight, straight + 4.0 * wanted + 1e-9);
    while sag(across, up, high) < wanted {
        high = straight + 2.0 * (high - straight);
    }
    while high - low > 1e-13 * high {
        let middle = 0.5 * (low + high);
        if middle <= low || middle >= high {
            break;
        }
        *(if sag(across, up, middle) < wanted {
            &mut low
        } else {
            &mut high
        }) = middle;
    }
    0.5 * (low + high)
}

/// How long a cable is that hangs this far below the straight line between its ends. The way from one to the other, with Z up.
pub fn cable_length(way: P3, sag: f64) -> f64 {
    length(libm::hypot(way[0], way[1]), way[2], sag)
}

/// A cable that hangs still.
struct Hung {
    from: P3,
    way: P3,
    /// Against what pulls it, of length 1.
    up: P3,
    long: f64,
    how: How,
}

enum How {
    Straight,
    /// Down and up again at one place, turning after so much of it.
    Folded(f64),
    /// The width of the curve, and where its lowest place is.
    Curve(f64, f64),
}

impl Hung {
    fn new([from, to]: [P3; 2], long: f64, up: P3) -> Hung {
        let way = plus(to, from, -1.0);
        let rises = dot(way, up);
        let across = self::long(plus(way, up, -rises));
        let how = if long <= libm::hypot(across, rises) * (1.0 + 1e-12) {
            How::Straight
        } else if across < 1e-6 * long {
            How::Folded(0.5 * (long - rises))
        } else {
            let a = width(across, rises, long);
            a.map_or(How::Straight, |a| How::Curve(a, lowest(across, rises, a)))
        };
        let long = long.max(self::long(way));
        Hung {
            from,
            way,
            up,
            long,
            how,
        }
    }

    /// The place at this share of its length.
    fn at(&self, share: f64) -> P3 {
        if share == 0.0 || share == 1.0 {
            return plus(self.from, self.way, share); // to the last digit
        }
        let flat = plus(self.way, self.up, -dot(self.way, self.up));
        let gone = share * self.long;
        let (on, high) = match self.how {
            How::Straight => return plus(self.from, self.way, share),
            How::Folded(low) => (share, if gone < low { -gone } else { gone - 2.0 * low }),
            How::Curve(a, low) => {
                let x = low + a * asinh(gone / a + sinh(-low / a));
                (x / long(flat), a * (cosh((x - low) / a) - cosh(low / a)))
            }
        };
        plus(plus(self.from, flat, on), self.up, high)
    }

    /// Which way it runs there.
    fn way(&self, share: f64) -> P3 {
        let flat = plus(self.way, self.up, -dot(self.way, self.up));
        match self.how {
            How::Straight => unit(self.way),
            How::Folded(low) => self.up.map(|x| if share * self.long < low { -x } else { x }),
            // it is as steep as it is long from its lowest place
            How::Curve(a, low) => unit(plus(unit(flat), self.up, share * self.long / a + sinh(-low / a))),
        }
    }

    fn places(&self, many: usize) -> Vec<P3> {
        (0..many).map(|i| self.at(i as f64 / (many - 1) as f64)).collect()
    }

    /// Square to the plane it hangs in.
    fn side(&self) -> P3 {
        let side = cross(self.up, self.way);
        if long(side) > 1e-9 {
            return unit(side);
        }
        let other = if self.up[0].abs() < 0.9 {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        unit(cross(other, self.up))
    }
}

/// Which way the cable runs at each of its places.
fn ways(places: &[P3]) -> Vec<P3> {
    let last = places.len() - 1;
    let way = |i: usize| unit(plus(places[(i + 1).min(last)], places[i.saturating_sub(1)], -1.0));
    (0..=last).map(way).collect()
}

/// Against what pulls it: straight up, or leaning against the wind. Gusts swing it as often as a pendulum swings that is as long as it sags.
fn up(call: &Call, ends: [P3; 2], long: f64) -> P3 {
    let (speed, thick) = (call.number("wind"), call.number("thickness"));
    if speed <= 0.0 {
        return [0.0, 0.0, 1.0];
    }
    // a chain has two wires side by side for most of it
    let (wide, heavy) = match call.word("kind") {
        "chain" => (2.0, 7850.0 * 2.2),
        "cable" => (1.0, 3000.0),
        _ => (1.0, 900.0),
    };
    let own = heavy * 0.25 * PI * thick * thick;
    let weight = Some(call.number("weight")).filter(|w| *w > 0.0).unwrap_or(own);
    let lean = 0.5 * AIR * wide * thick * speed * speed / (weight * EARTH);
    let way = plus(ends[1], ends[0], -1.0);
    let sag = sag(libm::hypot(way[0], way[1]), way[2], long).max(0.02);
    let (time, seed) = (sqrt(EARTH / sag) * call.seconds(), call.number("seed") * 1.7);
    let gust = 0.55 * sin(time + seed) + 0.45 * sin(0.37 * time + 2.1 * seed + 1.0);
    let (across, up) = sincos(libm::atan(lean) * (1.0 + call.number("gusts") * gust));
    let (y, x) = sincos(call.number("wind_way").to_radians());
    [-across * x, -across * y, up]
}

pub(super) fn cable(call: &Call) -> Result<Vec<Data>> {
    let mut ends = ENDS.map(|id| call.numbers::<3>(id));
    for (end, held) in ends.iter_mut().zip(call.places()) {
        *end = held.unwrap_or(*end);
    }
    let way = plus(ends[1], ends[0], -1.0);
    let wanted = match call.word("by") {
        "length" => call.number("length"),
        _ => cable_length(way, call.number("sag")),
    };
    ensure!(
        wanted.max(long(way)) > 1e-9,
        "Both ends are at the same place. Move one of them, or give it a sag"
    );
    let hung = Hung::new(ends, wanted, up(call, ends, wanted));
    let many = (call.number("points") as usize).max(2);
    let places = hung.places(many);
    let thick = call.number("thickness");
    let field = match call.word("kind") {
        "chain" => chain(call, &hung, thick)?,
        "rope" => rope(call, &hung, thick)?,
        _ => vec![Data::Field(smooth(call, &hung, thick))],
    };
    Ok(field.into_iter().chain([line(call, &hung, places)?]).collect())
}

/// A line of straight parts and parts of circles.
struct Wire {
    places: Vec<P3>,
    /// On the way to the next place.
    middles: Vec<P3>,
}

impl Wire {
    fn from(place: P3) -> Wire {
        Wire {
            places: vec![place],
            middles: vec![],
        }
    }

    fn straight(&mut self, to: P3) {
        let from = self.places[self.places.len() - 1];
        self.middles.push(plus(from, plus(to, from, -1.0), 0.5));
        self.places.push(to);
    }

    /// On in a part of a circle that starts toward `corner`, which is as far from both its ends.
    fn bend(&mut self, corner: P3, to: P3) {
        let from = self.places[self.places.len() - 1];
        let half = plus(from, plus(to, from, -1.0), 0.5);
        let cos = 0.5 * long(plus(to, from, -1.0)) / long(plus(corner, from, -1.0)).max(1e-300);
        self.middles
            .push(plus(half, plus(corner, half, -1.0), cos / (1.0 + cos)));
        self.places.push(to);
    }

    /// Along a curve, in as many parts as it takes to lie this near. `at` gives the place at a share of it, and which way it runs there.
    /// It begins with `first` even pieces, of two parts each. None when that takes more than `most`.
    fn along(at: impl Fn(f64) -> (P3, P3), first: usize, off: f64, most: usize) -> Option<Wire> {
        let mut made = Wire::from(at(0.0).0);
        // what is still to do, the next one last
        let mut todo: Vec<[f64; 2]> = (0..first)
            .rev()
            .map(|i| [i, i + 1].map(|i| i as f64 / first as f64))
            .collect();
        while let Some([from, to]) = todo.pop() {
            let middle = 0.5 * (from + to);
            let ([a, way], [b, next], [half, _]) = (
                <[P3; 2]>::from(at(from)),
                <[P3; 2]>::from(at(to)),
                <[P3; 2]>::from(at(middle)),
            );
            let chord = plus(b, a, -1.0);
            let fits = || {
                let (corners, joint) = bends([a, b], [way, next])?;
                let mut two = Wire::from(a);
                two.bend(corners[0], joint);
                two.bend(corners[1], b);
                // it is farthest off at the quarters and, where it leans to one side, in the middle
                let all = [0.25, 0.5, 0.75].map(|s| if s == 0.5 { half } else { at(from + s * (to - from)).0 });
                let near = all.iter().all(|p| two.misses(*p) < off);
                near.then_some(two)
            };
            let last = to - from < 1e-9 || long(chord) < 1e-3 * off;
            match if dot(way, next) > 0.3 || last { fits() } else { None } {
                Some(two) => {
                    made.middles.extend(&two.middles);
                    made.places.extend(&two.places[1..]);
                }
                None if last => made.straight(b),
                None => todo.extend([[middle, to], [from, middle]]),
            }
            if made.middles.len() + todo.len() > most {
                return None;
            }
        }
        Some(made)
    }

    /// How far a place is from the nearest of its circles, which it is beside.
    fn misses(&self, p: P3) -> f64 {
        let each = self.places.windows(2).zip(&self.middles).map(|(two, middle)| {
            let half = plus(two[0], plus(two[1], two[0], -1.0), 0.5);
            let (out, chord) = (plus(*middle, half, -1.0), 0.5 * long(plus(two[1], two[0], -1.0)));
            let high = long(out);
            let to = plus(p, *middle, -1.0);
            let y = dot(to, unit(plus(two[1], two[0], -1.0)));
            let x = if high > 1e-12 * chord { dot(to, unit(out)) } else { 0.0 };
            let z2 = (dot(to, to) - y * y - x * x).max(0.0);
            let round = 2.0 * high / (chord * chord + high * high);
            let (a, b) = (1.0 + round * x, round * y);
            if y.abs() > chord * 1.01 {
                return f64::INFINITY;
            }
            let off = match high > 1e-12 * chord {
                true => (2.0 * x + round * (x * x + y * y)) / (sqrt(a * a + b * b) + 1.0),
                false => 0.0,
            };
            sqrt(off * off + z2)
        });
        each.fold(f64::INFINITY, f64::min)
    }
}

/// Two parts of circles from one place to another that start and end this way and run into each other: the corner of each, and where they meet.
fn bends([from, to]: [P3; 2], [way, next]: [P3; 2]) -> Option<([P3; 2], P3)> {
    let (chord, both) = (plus(to, from, -1.0), plus(way, next, 1.0));
    // corners as far from each other as both are from their ends
    let (square, on, far) = (2.0 * (1.0 - dot(way, next)), dot(chord, both), dot(chord, chord));
    let long = far / (on + sqrt(on * on + square * far));
    let corners = [plus(from, way, long), plus(to, next, -long)];
    (long > 0.0 && long.is_finite()).then(|| (corners, plus(corners[0], plus(corners[1], corners[0], -1.0), 0.5)))
}

/// A round wire.
fn round(call: &Call, wire: Wire, radius: f64, closed: bool) -> std::sync::Arc<orrastra_field::Shape> {
    let stops = wire.places.into_iter().map(|at| Stop {
        at,
        size: 1.0,
        tilt: 0.0,
    });
    let sweep = Sweep {
        stops: stops.collect(),
        middles: wire.middles,
        profile: Profile::Round(radius),
        flat: !closed,
        closed,
    };
    shape(call, ShapeKind::Sweep(sweep))
}

/// One wire as thick as all of it.
fn smooth(call: &Call, hung: &Hung, thick: f64) -> std::sync::Arc<orrastra_field::Shape> {
    let wire = match hung.how {
        How::Curve(..) => Wire::along(
            |share| (hung.at(share), hung.way(share)),
            1,
            // numbers of 16 digits hold no less of a cable this long
            (OFF * 0.5 * thick).max(1e-11 * hung.long),
            usize::MAX,
        )
        .expect("any number will do"),
        How::Straight => {
            let mut wire = Wire::from(hung.at(0.0));
            wire.straight(hung.at(1.0));
            wire
        }
        How::Folded(low) => {
            let mut wire = Wire::from(hung.at(0.0));
            for share in [low / hung.long, 1.0] {
                wire.straight(hung.at(share));
            }
            wire
        }
    };
    round(call, wire, 0.5 * thick, false)
}

/// Three strands laid round each other.
fn rope(call: &Call, hung: &Hung, thick: f64) -> Result<Vec<Data>> {
    let turns = hung.long / (LAY * thick);
    let side = hung.side();
    // round strands that touch each other, in a circle of the rope's width. A little thicker, as they press into each other
    let radius = 1.06 * 0.5 * thick / (1.0 + 2.0 / sqrt(3.0));
    let strand = |k: usize| {
        let at = |share: f64| {
            let (sin, cos) = sincos(TAU * (turns * share + k as f64 / 3.0));
            let out = plus(side.map(|x| x * cos), cross(hung.way(share), side), sin);
            plus(hung.at(share), out, 0.5 * thick - radius)
        };
        // so little of a turn that what is left out is nothing
        let step = (1e-5 / turns).min(1e-5);
        let way = |share: f64| unit(plus(at((share + step).min(1.0)), at((share - step).max(0.0)), -1.0));
        // four pieces for each turn are as near as that
        Wire::along(
            |share| (at(share), way(share)),
            (4.0 * turns).ceil() as usize,
            OFF * radius,
            ROPE_MOST / 3,
        )
    };
    let strands = match turns * 8.0 > (ROPE_MOST / 3) as f64 {
        true => None,
        false => (0..3).map(strand).collect::<Option<Vec<_>>>(),
    };
    match strands {
        Some(strands) => all(
            call,
            strands
                .into_iter()
                .map(|wire| round(call, wire, radius, false))
                .collect(),
        ),
        None => Ok(vec![Data::Field(smooth(call, hung, thick))]),
    }
}

/// Links, each a quarter turned from the one before. One is a closed wire, and the others are copies of it.
fn chain(call: &Call, hung: &Hung, thick: f64) -> Result<Vec<Data>> {
    let size = |id: &str, usual: f64, least: f64| {
        let own = Some(call.number(id)).filter(|x| *x > 0.0);
        own.unwrap_or(usual * thick).max(least * thick)
    };
    // how far one link carries, and how wide it is outside
    let (carries, wide) = (size("link_length", 3.0, 2.05), size("link_width", 3.4, 3.05));
    let many = (hung.long / carries).round().max(1.0);
    ensure!(
        many <= LINKS_MOST,
        "The chain would have {many} links, {LINKS_MOST} is the most: make them larger"
    );
    let many = many as usize;
    let places = linked(hung, many);
    let side = hung.side();
    let spots = places.windows(2).enumerate().map(|(i, two)| {
        let way = plus(two[1], two[0], -1.0);
        let x = unit(way);
        let across = unit(plus(side, x, -dot(side, x)));
        let y = if i % 2 == 0 { cross(x, across) } else { across };
        let spot = Spot {
            at: plus(two[0], way, 0.5),
            // as many whole links as fit, so each is a little larger or smaller
            size: long(way) / carries,
            axes: [x, y, cross(x, y)],
        };
        (i as i64, spot)
    });
    // one right in the fold of a loop has no length
    let spots = spots.filter(|(_, spot)| spot.size > 1e-3).collect();
    // to the middle of the wire: straight sides, and as much of a circle between them as has room
    let half = [0.5 * (carries + thick), 0.5 * (wide - thick)];
    let bend = half[0].min(half[1]);
    let corners = [[1.0, -1.0], [1.0, 1.0], [-1.0, 1.0], [-1.0, -1.0]];
    let on = |[x, y]: [f64; 2]| [x * half[0], y * half[1], 0.0];
    let mut wire = Wire::from(plus(on(corners[0]), [-1.0, 0.0, 0.0], bend));
    for i in 0..4 {
        let (corner, next) = (corners[i], corners[(i + 1) % 4]);
        let way = |to: [f64; 2]| unit(plus(on(to), on(corner), -1.0));
        let after = plus(on(corner), way(next), bend);
        wire.bend(on(corner), after);
        let before = plus(on(next), way(next), -bend);
        if long(plus(before, after, -1.0)) > 1e-9 * bend {
            wire.straight(before);
        }
    }
    let link = round(call, wire, 0.5 * thick, true);
    Ok(vec![Data::Field(changed(call, link, Change::Copies(spots)))])
}

/// Where the links of a chain meet: all as far from each other in a straight line, though not along the curve.
fn linked(hung: &Hung, many: usize) -> Vec<P3> {
    let mut shares: Vec<f64> = (0..=many).map(|i| i as f64 / many as f64).collect();
    let mut first = None;
    for left in (0..40).rev() {
        let places: Vec<P3> = shares.iter().map(|s| hung.at(*s)).collect();
        let far: Vec<f64> = places.windows(2).map(|two| long(plus(two[1], two[0], -1.0))).collect();
        let middle = far.iter().sum::<f64>() / many as f64;
        let off = far.iter().map(|x| (x - middle).abs()).fold(0.0, f64::max);
        // each round brings it nearer by far
        if off < 1e-4 * middle || left == 0 {
            return places;
        }
        // in a loop narrower than a link nothing makes all of them as long: they would only get shorter and shorter, and the chain with them
        if middle < 0.95 * first.get_or_insert((middle, places)).0 {
            return first.expect("it was just there").1;
        }
        let steps: Vec<f64> = shares
            .windows(2)
            .zip(&far)
            .map(|(two, far)| (two[1] - two[0]) * middle / far.max(0.1 * middle))
            .collect();
        let whole: f64 = steps.iter().sum();
        let mut gone = 0.0;
        for (share, step) in shares[1..].iter_mut().zip(steps) {
            gone += step / whole;
            *share = gone.min(1.0);
        }
    }
    unreachable!("the last round gives them")
}

/// Its middle, with what other nodes want to know on the way: how far along, which way it runs, the side, and what pulls it.
fn line(call: &Call, hung: &Hung, places: Vec<P3>) -> Result<Data> {
    let many = places.len() as u64;
    let (cuts, one) = (Cuts::even(many), Cuts::even(1));
    let rows = |all: Vec<P3>| {
        let all = all.iter().flat_map(|p| p.map(|x| x as f32)).collect();
        Column::from_vec::<f32>(call.bench, &cuts, 3, all)
    };
    let same = |v: P3| rows(vec![v; many as usize]);
    let (ways, side) = (ways(&places), hung.side());
    let mut made = Geometry::points(rows(places)?, cuts.clone());
    let along = (0..many).map(|i| (i as f64 / (many - 1) as f64) as f32).collect();
    made.points.set("u", Column::from_vec(call.bench, &cuts, 1, along)?);
    made.points.set("tangent", rows(ways)?);
    made.points.set("N", same(side)?);
    made.points.set("down", same(hung.up.map(|x| -x))?);
    let build = Faces {
        point: Column::from_vec(call.bench, &cuts, 1, (0..many as i64).collect())?,
        start: Column::from_vec(call.bench, &one, 1, vec![0i64])?,
        closed: Column::from_vec(call.bench, &one, 1, vec![0u8])?,
    };
    Ok(made.with_faces(build, cuts, one).into())
}
