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
/// So many straight pieces make one turn of a strand, or one bend of a link.
const PIECES: usize = 12;
/// A rope with more pieces is drawn smooth: from where all of it is seen nobody sees a strand.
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
        "rope" => rope(call, &hung, thick, many)?,
        _ => vec![Data::Field(round(call, places.clone(), 0.5 * thick, false))],
    };
    Ok(field.into_iter().chain([line(call, &hung, places)?]).collect())
}

/// A round wire along these places.
fn round(call: &Call, places: Vec<P3>, radius: f64, closed: bool) -> std::sync::Arc<orrastra_field::Shape> {
    let stops = places.into_iter().map(|at| Stop {
        at,
        size: 1.0,
        tilt: 0.0,
    });
    let sweep = Sweep {
        stops: stops.collect(),
        profile: Profile::Round(radius),
        flat: !closed,
        closed,
    };
    shape(call, ShapeKind::Sweep(sweep))
}

/// Three strands laid round each other.
fn rope(call: &Call, hung: &Hung, thick: f64, many: usize) -> Result<Vec<Data>> {
    let turns = hung.long / (LAY * thick);
    let fine = many.max((turns * PIECES as f64).ceil().min(1e9) as usize + 1);
    if 3 * fine > ROPE_MOST {
        return Ok(vec![Data::Field(round(call, hung.places(many), 0.5 * thick, false))]);
    }
    let places = hung.places(fine);
    let ways = ways(&places);
    let side = hung.side();
    // round strands that touch each other, in a circle of the rope's width. A little thicker, as they press into each other
    let radius = 1.06 * 0.5 * thick / (1.0 + 2.0 / sqrt(3.0));
    let strand = |k: usize| {
        let at = |i: usize| {
            let angle = TAU * (turns * i as f64 / (fine - 1) as f64 + k as f64 / 3.0);
            let (sin, cos) = sincos(angle);
            let out = plus(side.map(|x| x * cos), cross(ways[i], side), sin);
            plus(places[i], out, 0.5 * thick - radius)
        };
        round(call, (0..fine).map(at).collect(), radius, false)
    };
    all(call, (0..3).map(strand).collect())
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
    // two bends and what is straight between them, to the middle of the wire
    let bend = 0.5 * (wide - thick);
    let straight = (0.5 * (carries + thick) - bend).max(0.0);
    let flat = bend.min(0.5 * (carries + thick));
    let half = |sign: f64| {
        (0..=PIECES).map(move |i| {
            let (sin, cos) = sincos(PI * (i as f64 / PIECES as f64 - 0.5));
            [sign * (straight + flat * cos), sign * bend * sin, 0.0]
        })
    };
    let mut wire: Vec<P3> = half(1.0).chain(half(-1.0)).collect();
    wire.push(wire[0]);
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
