// SPDX-License-Identifier: GPL-3.0-or-later
//! One cut: an outline on a face, how deep, and its edges. All of it is one step, so it stays changeable, and it goes along with
//! the face it was drawn on.

use std::cell::OnceCell;
use std::sync::Arc;

use anyhow::{Result, bail, ensure};
use orrastra_field::outline::{in_pieces, moved, straight_line};
use orrastra_field::{
    Bend, Change, Contour, Deform, Ends, Gauge, Lean, Operation, Pulled, Rim, Rims, Seam, SeamKind, Shape, ShapeKind,
    Spot, Stand, add, cross, dot, goes_round, long, rises, scale, stand, sub, unit,
};

use super::extrude::One;
use super::outline::{Line, along_lines, corner_limit, cut_corners, drawn, ends_apart, go_on, joined, open_lines};
use super::{Footprint, P3, ZERO, shape, straight};
use crate::{Anchor, Call, Data};

type P2 = [f64; 2];

/// A cut that starts right on a face leaves it standing here and there. It starts this much off it, of its size, and what is added
/// holds on by as much.
pub(super) const OFF: f64 = 0.02;

/// Half of the square that cuts a round end flat, in half widths of the line: large enough for bevels beside it.
const CAP: f64 = 1.5;
/// The same where nothing of the shape is above the face: from afar a ray of the view takes half a pixel for the surface, and small
/// cuts would look filled.
pub(super) const OVER: f64 = 0.1;

/// What comes in, changed, and the piece that is a solid of its own.
pub(super) fn cut(call: &Call) -> Result<Vec<Data>> {
    let of = call.shape("field")?;
    let nothing = || {
        let change = Change::Copies(vec![]);
        shape(call, ShapeKind::Changed { of: of.clone(), change })
    };
    let both = |rest: Option<Arc<Shape>>, piece: Option<Arc<Shape>>| {
        let (rest, piece) = (rest.unwrap_or_else(|| of.clone()), piece.unwrap_or_else(nothing));
        Ok(vec![Data::Field(rest), Data::Field(piece)])
    };
    let mode = way(call);
    let gap = if mode == "slice" { 0.5 * call.number("gap") } else { 0.0 };
    // a wall that leans is nearer than it is beside it
    let beside = (1.0 + rate(call).powi(2)).sqrt();
    let Some(solid) = outline(call, gap * beside)? else {
        return both(None, None);
    };
    let on = match call.on("stays") {
        true => None,
        false => face(call, &of, "on")?,
    };
    let mut there = place(call, on.as_ref().map(|(anchor, now)| (anchor, now)));
    let now = on.as_ref().map(|(_, now)| now);
    let mut round = now
        .filter(|_| call.on("wrap") || is_face(call))
        .map(|now| wall_round(&of, &solid, now, &mut there, is_face(call)))
        .transpose()?
        .flatten();
    let [x, y] = solid.aside;
    let over = Spot {
        at: there.outside([x, y, 0.0]),
        ..there
    };
    let mut below = ["add", "flat"]
        .contains(&mode)
        .then(|| under(&of, &solid, over))
        .flatten();
    if mode == "flat" {
        return both(Some(flat(call, &of, &solid, now, there, round.as_ref(), below)?), None);
    }
    // a face that is folded or tilts is no plane below all of the outline
    let face = on
        .as_ref()
        .map(|(anchor, now)| (now, rises(&of, &anchor.handle.of[0], now, over, solid.wide)));
    let flat = face.filter(|_| round.is_none());
    let mut reach = reach(call, &of, &solid, over, flat, below, round.as_ref())?;
    if let Some(wall) = &round {
        // toward the middle it can go nearly as far as that
        let deep = [reach.from, reach.floor].map(|z| -z * wall.radius.signum());
        if is_face(call) {
            // pushed in it stays a face of the wall, so it stops there
            reach.floor = reach.floor.max(-0.95 * wall.radius.abs()).min(0.95 * wall.radius.abs());
        } else if deep.into_iter().fold(0.0, f64::max) > 0.95 * wall.radius.abs() {
            round = None;
            reach = self::reach(call, &of, &solid, over, face, below, None)?;
        }
        if round.is_some() {
            below = below.map(|[_, ends]| [0.0, ends]);
        }
    }
    let round = round.as_ref();
    let mut bevel = call.number("bevel");
    let mut behind = None;
    // what is added never comes out on the other side of a thin part
    if let Some([_, ends]) = below {
        bevel = bevel.min((1.0 - OFF) * ends);
        if -reach.from >= ends && until(call) != "both" {
            behind = core(call, there, now, ends, solid.far());
        }
    }
    let seam = match call.word("bevel_style") {
        _ if bevel <= 0.0 => Seam::SHARP,
        style => Seam {
            kind: if style == "flat" {
                SeamKind::Chamfer
            } else {
                SeamKind::Round
            },
            size: bevel,
            steps: 0,
        },
    };
    let joined = |solid: Option<Arc<Shape>>, how| {
        let (a, b) = (of.clone(), vec![solid?]);
        Some(shape(call, ShapeKind::Joined { a, b, how, seam }))
    };
    // half as wide as a mark's line, and as deep as that
    let line = match call.number("gap") {
        gap if gap > 0.0 => 0.5 * gap,
        _ => 0.005 * solid.wide,
    };
    let reach = match mode {
        // its floor is no place for a line
        "mark" if !reach.comes_out => Reach {
            floor: reach.floor.min(-3.0 * line),
            ..reach
        },
        _ => reach,
    };
    let twins = |solid: Option<Arc<Shape>>| solid.map(|solid| mirrored(call, solid));
    let one = |more: f64| {
        let made = pulled(call, &solid, there, round, reach, more)?;
        match (is_face(call), &on, round) {
            (true, Some((anchor, now)), None) if now.flat => Some(on_face(call, &of, anchor, made, &solid, there)),
            _ => Some(made),
        }
    };
    let whole = |more: f64| twins(one(more));
    // a piece ends where the cut around it does, less the gap
    let piece = || -> Result<_> {
        let less = outline(call, -gap * beside)?;
        Ok(twins(
            less.and_then(|less| pulled(call, &less, there, round, reach, -gap)),
        ))
    };
    use Operation::{Intersect, Subtract, Union};
    let sunk = match sinks(call) {
        Some(seam) => {
            let reach = along_surface(call, &of, &solid, there, round, seam.size)?;
            let line = twins(pulled(call, &solid, there, round, reach, 0.0));
            line.map(|line| sunk(call, &of, line, seam))
        }
        None => None,
    };
    match mode {
        "cut" if sinks(call).is_some() => both(sunk, None),
        "cut" => both(joined(whole(0.0), Subtract), None),
        "add" => {
            let mut solid = one(0.0);
            if let (Some(a), Some(b)) = (solid.clone(), behind) {
                let (b, how, seam) = (vec![b], Subtract, Seam::SHARP);
                solid = Some(shape(call, ShapeKind::Joined { a, b, how, seam }));
            }
            both(joined(twins(solid), Union), None)
        }
        "intersect" => both(joined(whole(0.0), Intersect), None),
        "slice" => both(joined(whole(gap), Subtract), joined(piece()?, Intersect)),
        "extract" => both(None, joined(piece()?, Intersect)),
        "make" => both(None, whole(0.0)),
        "mark" => {
            let (a, b) = (of.clone(), whole(0.0).into_iter().collect::<Vec<_>>());
            let seam = Seam {
                kind: SeamKind::Groove,
                size: line,
                steps: 0,
            };
            let how = Subtract;
            both(
                (!b.is_empty()).then(|| shape(call, ShapeKind::Joined { a, b, how, seam })),
                None,
            )
        }
        other => bail!("A cut has no mode {other}"),
    }
}

/// The solid of a cut with its images across the planes that are asked for, as one: where they meet no edge is left between them. A drawn
/// face has none, as flat it is no solid.
fn mirrored(call: &Call, mut solid: Arc<Shape>) -> Arc<Shape> {
    if is_face(call) {
        return solid;
    }
    let at: P3 = call.numbers("mirror_at");
    for (k, axis) in ["x", "y", "z"].into_iter().enumerate() {
        if call.word("mirror") != "none" && call.word("mirror").contains(axis) {
            let out = std::array::from_fn(|i| f64::from(u8::from(i == k)));
            // each has a number of its own, so the names of what both mirror are no others
            let b = vec![super::reflection(call, solid.clone(), at, out, 1 << k)];
            let (a, how, seam) = (solid, Operation::Union, Seam::SHARP);
            solid = shape(call, ShapeKind::Joined { a, b, how, seam });
        }
    }
    solid
}

/// See [`Footprint`]. A cut that leans, goes up to a face or round a wall looks at more.
pub(super) fn footprint(call: &Call) -> Option<Footprint> {
    let whole = ["cut", "add", "slice", "mark"].contains(&call.word("mode")) && call.word("until") != "face";
    if !whole || call.on("wrap") || rate(call) != 0.0 {
        return None;
    }
    let of = call.shape("field").ok()?;
    let gap = call.number("gap");
    let solid = outline(call, gap).ok()??;
    let on = match call.on("stays") {
        true => None,
        false => face(call, &of, "on").ok()?,
    };
    let there = place(call, on.as_ref().map(|(anchor, now)| (anchor, now)));
    // what a seam of its own takes along
    let sunk = sinks(call).map_or(0.0, |seam| 4.0 * seam.size);
    let more = 0.05 * solid.wide + gap + 2.0 * call.number("bevel") + sunk;
    let first = [[f64::MAX; 2], [f64::MIN; 2]];
    let [low, high] = solid.around(call, 0.0).into_iter().fold(first, |[a, b], p| {
        [[0, 1].map(|k| a[k].min(p[k])), [0, 1].map(|k| b[k].max(p[k]))]
    });
    let [x, y] = solid.aside;
    Some(Footprint {
        face: on.map(|(_, now)| now),
        there,
        within: vec![[
            [low[0] + x - more, low[1] + y - more],
            [high[0] + x + more, high[1] + y + more],
        ]],
    })
}

/// The seam of a line that is as deep below the surface wherever that goes. None for a cut whose floor is a plane.
fn sinks(call: &Call) -> Option<Seam> {
    let band = call.number("band");
    if call.word("mode") != "cut" || band <= 0.0 {
        return None;
    }
    let (kind, size) = match call.word("profile") {
        "v" => (SeamKind::SunkV, 0.5 * band),
        "round" => (SeamKind::SunkRound, 0.5 * band),
        _ if call.on("follow") || goes_around(call) => (SeamKind::Sunk, call.number("depth")),
        _ => return None,
    };
    (size > 0.0).then_some(Seam { kind, size, steps: 0 })
}

fn goes_around(call: &Call) -> bool {
    call.word("shape") == "line" && call.on("around")
}

/// How far up and down a line goes that follows the surface: over what stands in its way, but not through what hangs over it.
fn along_surface(
    call: &Call,
    of: &Arc<Shape>,
    solid: &Outlined,
    there: Spot,
    bent: Option<&WallRound>,
    deep: f64,
) -> Result<Reach> {
    let over = there.outside([solid.aside[0], solid.aside[1], 0.0]);
    let (up, room) = (there.axes[2], 4.0 * deep);
    let [low, high] = of.hold();
    let far = long(sub(high, low)) + long(sub(over, scale(add(low, high), 0.5))) + room;
    let until = match goes_around(call) {
        true => "through",
        false => until(call),
    };
    if until == "through" {
        return Ok(Reach {
            from: far,
            floor: -far,
            comes_out: true,
            air: [f64::INFINITY; 2],
        });
    }
    if call.on("wrap") {
        // the surface is where the line is
        return Ok(Reach {
            from: room,
            floor: -room,
            comes_out: false,
            air: [
                0.0,
                air_past(
                    call,
                    of,
                    &OnceCell::new(),
                    solid,
                    Spot { at: over, ..there },
                    bent,
                    room,
                    1.0,
                ),
            ],
        });
    }
    let gauge = Gauge::new(of);
    let (sin, cos) = libm::sincos(solid.of.turn);
    let above = 1e-3 * deep;
    let (mut climbs, mut roof, mut floor) = (0f64, f64::INFINITY, f64::INFINITY);
    let every = solid.points.len().div_ceil(64).max(1);
    for [x, y] in solid.points.iter().step_by(every) {
        let start = Spot { at: over, ..there }.outside([x * cos - y * sin, x * sin + y * cos, above]);
        let mut probe = gauge.probe();
        let stands = probe.value(start) <= 0.0;
        let met = probe.crossings(start, up, far, 1e-6 * far);
        // from inside the first is where it starts
        let mut met = met.into_iter().skip(usize::from(stands));
        if stands {
            climbs = climbs.max(met.next().unwrap_or(0.0));
        }
        roof = roof.min(met.next().unwrap_or(f64::INFINITY));
        let met = probe.crossings(start, scale(up, -1.0), far, 1e-6 * far);
        let (begins, ends) = match (stands, &met[..]) {
            (true, [_, ends, ..]) => (0.0, *ends),
            (false, [begins, ends, ..]) => (*begins, *ends),
            _ => continue, // the line goes past the part here
        };
        floor = floor.min(match until {
            "wall" => ends - 1.01 * deep,
            _ => 0.5 * (begins + ends),
        });
    }
    // what is thinner than the line is deep is cut apart
    let floor = if floor.is_finite() {
        floor.max(1.01 * deep)
    } else {
        room
    };
    let from = match roof > climbs {
        true => climbs + room.min(0.5 * (roof - climbs)),
        false => climbs + room,
    };
    Ok(Reach {
        from,
        floor: -floor,
        comes_out: false,
        air: [0.0, (roof - from).max(0.0)],
    })
}

/// A line sunk into the shape. Where it crosses one that is there, it is as deep as alone: it goes by the surface as it was before
/// all lines, and the two are laid over each other.
fn sunk(call: &Call, of: &Arc<Shape>, line: Arc<Shape>, seam: Seam) -> Arc<Shape> {
    let sink = |a: Arc<Shape>, line| {
        let (b, how) = (vec![line], Operation::Subtract);
        shape(call, ShapeKind::Joined { a, b, how, seam })
    };
    let Some(bare) = without_lines(of, &line, seam.size) else {
        return sink(of.clone(), line);
    };
    let with = |a: Arc<Shape>, lines| {
        let (b, how, seam) = (vec![lines], Operation::Intersect, Seam::SHARP);
        shape(call, ShapeKind::Joined { a, b, how, seam })
    };
    // one right after another like it: both at once, or ten lines would take the whole shape ten times
    if let ShapeKind::Joined { a, b, how, .. } = &of.kind
        && *how == Operation::Intersect
        && let [one] = &b[..]
        && let ShapeKind::Joined {
            a: bare,
            b,
            seam: before,
            ..
        } = &one.kind
        && *before == seam
    {
        let (a_line, b) = (b[0].clone(), vec![line]);
        let (how, seam) = (Operation::Union, Seam::SHARP);
        let lines = shape(
            call,
            ShapeKind::Joined {
                a: a_line,
                b,
                how,
                seam,
            },
        );
        return with(a.clone(), sink(bare.clone(), lines));
    }
    with(of.clone(), sink(bare, line))
}

/// The shape without the lines that were sunk into it. None where none of them comes near this one.
fn without_lines(of: &Arc<Shape>, line: &Arc<Shape>, deep: f64) -> Option<Arc<Shape>> {
    let is_sunk = |shape: &Shape| matches!(&shape.kind, ShapeKind::Joined { seam, .. } if seam.kind.sinks());
    let here = line.hold();
    let meets = |other: &Arc<Shape>| {
        let [low, high] = other.hold();
        (0..3).all(|k| low[k] - deep <= here[1][k] && here[0][k] - deep <= high[k])
    };
    let (mut at, mut steps, mut met) = (of, vec![], false);
    while let ShapeKind::Joined { a, b, how, .. } = &at.kind {
        match &b[..] {
            _ if is_sunk(at) => met |= b.iter().any(meets),
            [one] if *how == Operation::Intersect && is_sunk(one) => {
                let ShapeKind::Joined { b, .. } = &one.kind else { break };
                met |= b.iter().any(meets);
            }
            _ => steps.push(at),
        }
        at = a;
    }
    met.then(|| {
        steps.into_iter().rev().fold(at.clone(), |a, step| {
            let ShapeKind::Joined { b, how, seam, .. } = &step.kind else {
                return a;
            };
            let (b, how, seam) = (b.clone(), *how, *seam);
            Shape::new(ShapeKind::Joined { a, b, how, seam }, &step.by)
        })
    })
}

/// A round wall that an outline is laid around.
struct WallRound {
    /// On the wall at the middle of the outline: X goes round, Z out of it.
    at: Spot,
    /// These axes before they were turned around the wall: where the plane the outline was drawn on touches it.
    flat: [P3; 3],
    /// Below 0 when its middle line lies out of the wall, as in a hole.
    radius: f64,
    /// How far around the wall from there the place of the cut is.
    far: f64,
}

impl WallRound {
    /// As [`over`], for a place on the outline once it is bent.
    fn over(&self, solid: &Outlined, there: Spot, [x, y]: P2, at: f64) -> [P3; 2] {
        let ([a, b], [round, axis, _]) = (solid.aside, self.flat);
        let flat = add(scale(there.axes[0], a + x), scale(there.axes[1], b + y));
        let (sin, cos) = libm::sincos((self.far + dot(flat, round)) / self.radius);
        let (x, z) = ((self.radius + at) * sin, (self.radius + at) * cos - self.radius);
        let [u, _, out] = self.at.axes;
        let on = self.at.outside([x, dot(flat, axis), z]);
        [on, add(scale(u, sin), scale(out, cos))]
    }
}

/// With `flush` the place is put right onto the wall: it was read from the view, a hair off, and a face that is only drawn has to lie in it.
fn wall_round(
    of: &Arc<Shape>,
    solid: &Outlined,
    face: &Stand,
    there: &mut Spot,
    flush: bool,
) -> Result<Option<WallRound>> {
    let Some((round, radius)) = goes_round(of, face) else {
        return Ok(None);
    };
    let axis = unit(face.axes[2]);
    let center = sub(face.at, scale(cross(round, axis), radius));
    // the plane of the cut touches the wall where that faces the same way
    let out = there.axes[2];
    let out = sub(out, scale(axis, dot(out, axis)));
    if long(out) < 1e-3 {
        return Ok(None);
    }
    let out = unit(out);
    let round = cross(axis, out);
    if flush {
        let x = there.axes[0];
        let x = unit(sub(x, scale(out, dot(x, out))));
        there.axes = [x, cross(out, x), out];
        there.at = add(there.at, scale(out, radius - dot(sub(there.at, center), out)));
    }
    let [u, v] = [0, 1].map(|k| dot(there.axes[k], round));
    let (sin, cos) = libm::sincos(solid.of.turn);
    let ends = solid
        .points
        .iter()
        .map(|[x, y]| (x * cos - y * sin) * u + (x * sin + y * cos) * v);
    let [low, high] = ends.fold([f64::MAX, f64::MIN], |[a, b], x| [a.min(x), b.max(x)]);
    ensure!(
        high - low <= std::f64::consts::TAU * radius.abs() * (1.0 + 1e-6),
        "This outline is wider than the wall is around. Make it smaller, or turn Wrap off"
    );
    // The plane the outline was drawn on leaves the wall, and its middle may lie beside it. It goes as far around as it lay beside the
    // place where the plane touches, and is bent from there on to both sides, half the way around at most.
    let to = sub(there.at, center);
    let beside = solid.aside[0] * u + solid.aside[1] * v + 0.5 * (low + high);
    let far = dot(to, round) + beside;
    let (sin, cos) = libm::sincos(far / radius);
    let turned = add(scale(out, cos), scale(round, sin));
    let (up, along) = (dot(to, out), scale(axis, dot(to, axis)));
    let middle = add(center, along);
    Ok(Some(WallRound {
        at: Spot {
            at: add(middle, scale(turned, up)),
            size: 1.0,
            axes: [cross(axis, turned), axis, turned],
        },
        flat: [round, axis, out],
        radius,
        far: -beside,
    }))
}

/// How far the walls move with each meter away from the face: in above 0, out below it.
fn rate(call: &Call) -> f64 {
    libm::tan(call.number("taper").to_radians())
}

/// How far a solid goes along the way out of the face: where it starts, and where it has its floor.
#[derive(Clone, Copy)]
struct Reach {
    /// Off the face. Below 0 in it.
    from: f64,
    floor: f64,
    /// It comes out at the floor, which then lies in the air: nothing that belongs to a floor is there.
    comes_out: bool,
    /// How much air is past its floor and past where it starts.
    air: [f64; 2],
}

/// `face` is given with how far it stands out over its plane there, and `below` is what lies under something that is added, see [`under`].
fn reach(
    call: &Call,
    of: &Arc<Shape>,
    solid: &Outlined,
    there: Spot,
    face: Option<(&Stand, f64)>,
    below: Option<[f64; 2]>,
    bent: Option<&WallRound>,
) -> Result<Reach> {
    let (mode, until, out) = (way(call), until(call), there.axes[2]);
    let (depth, lift) = (depth(call), call.number("lift"));
    // how far the shape goes along the way out, from the place on the face
    let ends = || {
        let [low, high] = of.hold();
        let corners = (0..8).map(|i| {
            let p: P3 = std::array::from_fn(|k| if i >> k & 1 == 0 { low[k] } else { high[k] });
            dot(sub(p, there.at), out)
        });
        corners.fold([f64::MAX, f64::MIN], |[a, b], x| [a.min(x), b.max(x)])
    };
    // where the face to go up to is, on the line through the middle, and whether a cut comes out there
    let up_to = || -> Result<Option<(f64, bool)>> {
        let Some((_, to)) = self::face(call, of, "up_to")? else {
            return Ok(None);
        };
        let (away, square) = (sub(to.at, there.at), dot(out, to.out));
        let at = match to.flat && square.abs() > 0.05 {
            true => dot(away, to.out) / square,
            false => dot(away, out),
        };
        Ok(Some((at, square < 0.0)))
    };
    let wide = solid.far();
    // on a round face it stands in the material until all of its outline does
    let round = || match face {
        Some((Stand { radius: Some(r), .. }, _)) => r - (r * r - wide * wide).max(0.0).sqrt(),
        Some((Stand { flat: false, .. }, _)) => ends()[1].max(0.0),
        Some((_, rise)) => rise,
        None => 0.0,
    };
    let past = call.number("past");
    if let "add" | "make" = mode {
        let foot = match below {
            // it holds on to a face by next to nothing
            Some([sinks, ends]) => sinks + (OFF * wide).min(OFF * ends),
            None if mode == "add" => (OFF * wide).max(2.0 * call.number("bevel")) + round(),
            None => round(),
        };
        let from = -(foot + lift).max(0.0);
        let (from, floor) = match until {
            "both" => (-depth, depth),
            "face" => (from, up_to()?.map_or(depth, |(at, _)| at + past)),
            _ => (from, depth),
        };
        return Ok(Reach {
            from,
            floor,
            comes_out: false,
            air: [0.0; 2],
        });
    }
    let room = if ends()[1] < OFF * wide { OVER } else { OFF };
    let mut from = (room * wide).max(2.0 * call.number("bevel"));
    from += if mode == "intersect" {
        ends()[1].max(0.0)
    } else {
        round()
    };
    from = (from + lift).max(0.0);
    let mut comes_out = ["through", "wall"].contains(&until);
    let floor = match until {
        "through" => ends()[0] - from,
        "both" => {
            from = depth.max(if mode == "intersect" { from } else { 0.0 });
            -depth
        }
        "wall" => first_wall(of, solid, there, from).unwrap_or(ends()[0] - from),
        "face" => up_to()?.map_or(-depth, |(at, out)| {
            comes_out = out && past >= 0.0;
            at - past - if comes_out { OFF * wide } else { 0.0 }
        }),
        _ => -depth,
    };
    let gauge = OnceCell::new();
    let air = |at: f64, way: f64| air_past(call, of, &gauge, solid, there, bent, at, way);
    Ok(Reach {
        from,
        floor,
        comes_out,
        air: [if comes_out { air(floor, -1.0) } else { 0.0 }, air(from, 1.0)],
    })
}

/// How much air is past an end of a cut at this height, see [`air`].
#[expect(clippy::too_many_arguments)]
fn air_past(
    call: &Call,
    of: &Arc<Shape>,
    gauge: &OnceCell<Gauge>,
    solid: &Outlined,
    there: Spot,
    bent: Option<&WallRound>,
    at: f64,
    way: f64,
) -> f64 {
    let outline = solid.around(call, at);
    let Some(wall) = bent else {
        return air(of, gauge, &|p| over(there, p, at), &outline, way);
    };
    let least = air(of, gauge, &|p| wall.over(solid, there, p, at), &outline, way);
    match wall.radius < 0.0 {
        // in a hole it can't be bent past the middle
        true => least.min((-0.95 * wall.radius - at).max(0.0)),
        false => least,
    }
}

/// A place at this height on a face, and which way is out of it there.
pub(super) fn over(there: Spot, [x, y]: P2, at: f64) -> [P3; 2] {
    [there.outside([x, y, at]), there.axes[2]]
}

/// As [`air_at`], for one cut.
pub(super) fn air(
    of: &Arc<Shape>,
    gauge: &OnceCell<Gauge>,
    over: &dyn Fn(P2) -> [P3; 2],
    outline: &[P2],
    way: f64,
) -> f64 {
    air_at(48, of, gauge, over, outline, way)
}

/// How much air there is out from an outline, or the other way with `way` -1: 0 where anything stands there already. `over` says where its
/// places are, and which way is out. Around it so many of them are asked.
pub(super) fn air_at(
    apart: usize,
    of: &Arc<Shape>,
    gauge: &OnceCell<Gauge>,
    over: &dyn Fn(P2) -> [P3; 2],
    outline: &[P2],
    way: f64,
) -> f64 {
    let [low, high] = of.hold();
    // how far the shape still goes from a place
    let ahead = |[at, out]: [P3; 2]| -> f64 {
        let farthest = (0..3).map(|k| (way * out[k] * low[k]).max(way * out[k] * high[k]));
        farthest.sum::<f64>() - way * dot(out, at)
    };
    let n = outline.len();
    let middle = [0, 1].map(|k| outline.iter().map(|p| p[k]).sum::<f64>() / n as f64);
    let (each, every) = (apart.div_ceil(n), n.div_ceil(apart));
    let around = (0..n).step_by(every).flat_map(|i| {
        let (a, b) = (outline[i], outline[(i + 1) % n]);
        (0..each).map(move |k| {
            let part = k as f64 / each as f64;
            [a[0] + part * (b[0] - a[0]), a[1] + part * (b[1] - a[1])]
        })
    });
    // a hair inside of it: what stands right beside a cut is a wall of it
    let in_by = |part: f64| move |p: P2| [0, 1].map(|k| middle[k] + part * (p[k] - middle[k]));
    let inner = around.clone().step_by(4).map(in_by(0.5));
    let mut probe = None;
    let mut least = f64::INFINITY;
    for p in around.map(in_by(0.998)).chain(inner).chain([middle]) {
        let [start, out] = over(p);
        let far = ahead([start, out]);
        if far <= 0.0 {
            continue;
        }
        let probe = probe.get_or_insert_with(|| gauge.get_or_init(|| Gauge::new(of)).probe());
        if probe.value(start) <= 0.0 {
            return 0.0;
        }
        let met = probe.crossings(start, scale(out, way), far.min(least), 1e-6 * long(sub(high, low)));
        least = least.min(met.first().copied().unwrap_or(f64::INFINITY));
    }
    least
}

/// Where a cut has to end to be through the first wall everywhere, and in no other. None where nothing is behind it.
fn first_wall(of: &Arc<Shape>, solid: &Outlined, there: Spot, from: f64) -> Option<f64> {
    const LOOKS: usize = 16;
    let gauge = Gauge::new(of);
    let [low, high] = of.hold();
    let far = long(sub(high, low)) + 2.0 * from;
    let (sin, cos) = libm::sincos(solid.of.turn);
    let every = solid.points.len().div_ceil(LOOKS).max(1);
    let looks = solid.points.iter().step_by(every).map(|p| p.map(|x| 0.98 * x));
    let (mut behind, mut next) = (0f64, f64::INFINITY);
    for [x, y] in looks.chain([[0.0; 2]]) {
        let start = there.outside([x * cos - y * sin, x * sin + y * cos, from]);
        let mut probe = gauge.probe();
        let met = probe.crossings(start, scale(there.axes[2], -1.0), far, 1e-6 * far);
        behind = behind.max(met.get(1).copied().unwrap_or(0.0));
        next = next.min(met.get(2).copied().unwrap_or(f64::INFINITY));
    }
    // a wall that is no plane can be behind another in one place and beside it in the next
    let room = (next - behind).max(0.0);
    (behind > 0.0).then(|| from - behind - (OFF * solid.wide).min(0.5 * room))
}

/// The outline from where it starts to its floor, which is this much deeper. None when nothing is left of it.
fn pulled(
    call: &Call,
    solid: &Outlined,
    there: Spot,
    round: Option<&WallRound>,
    reach: Reach,
    more: f64,
) -> Option<Arc<Shape>> {
    let Reach {
        from,
        floor,
        comes_out,
        air,
    } = reach;
    let up = floor > from;
    let more = if comes_out { 0.0 } else { more };
    let rate = rate(call);
    // where the floor lies at the middle, and how much deeper it gets with each meter along the outline's axes
    let (floor, [u, v]) = match call.number("wedge") {
        wedge if wedge == 0.0 || comes_out => (floor, [0.0; 2]),
        wedge => {
            let (axis, sign) = match call.word("wedge_side") {
                "+x" => (0, 1.0),
                "+y" => (1, 1.0),
                "-x" => (0, -1.0),
                _ => (1, -1.0),
            };
            let [low, high] = solid.points.iter().fold([f64::MAX, f64::MIN], |[a, b], p| {
                let x = sign * p[axis];
                [a.min(x), b.max(x)]
            });
            // a floor steeper than that would never meet a wall that leans as it does
            let most = 0.9 / rate.abs().max(1e-3);
            let steep = (wedge / (high - low)).clamp(-most, most);
            let mut ways = [0.0; 2];
            ways[axis] = sign * steep;
            (if up { floor - low * steep } else { floor + low * steep }, ways)
        }
    };
    let more = more * (1.0 + u * u + v * v).sqrt();
    let floor = if up { floor + more } else { floor - more };
    let deep = (floor - from).abs();
    if deep <= 0.0 || up != (floor > from) || up != matches!(way(call), "add" | "make") {
        return None;
    }
    let edge = Bend {
        size: match comes_out {
            true => 0.0,
            // where the walls come together there is less room
            false => {
                let most = solid.most - (rate * (floor - from).abs()).max(0.0);
                call.number("floor").min(0.999 * deep).min(most).max(0.0)
            }
        },
        flat: call.word("floor_style") == "flat",
    };
    let none = Bend::default();
    let [low, high] = if up { [none, edge] } else { [edge, none] };
    let middle = 0.5 * (from + floor);
    let lean = match rate == 0.0 && [u, v] == [0.0; 2] {
        true => Lean::default(),
        false => Lean {
            rate: if up { -rate } else { rate },
            level: -middle,
            ends: if up { [[0.0; 2], [u, v]] } else { [[-u, -v], [0.0; 2]] },
        },
    };
    let ([x, y], [off_x, off_y]) = (solid.aside, solid.off);
    let of = Pulled {
        at: [x, y, middle],
        off: [off_x, off_y, middle],
        lean,
        tall: 0.5 * deep,
        low,
        high,
        ends: match up {
            true => Ends::Edged,
            false if is_face(call) => Ends::Pushed(air),
            false => Ends::Open(air),
        },
        ..solid.of.clone()
    };
    Some(placed(call, solid, of, there, round))
}

/// The same where it belongs, with all that its outline is made of.
fn placed(call: &Call, solid: &Outlined, of: Pulled, there: Spot, round: Option<&WallRound>) -> Arc<Shape> {
    let ([x, y, middle], deep, none) = (of.at, 2.0 * of.tall, Bend::default());
    let half = 0.5 * solid.of.wall;
    let (sin, cos) = libm::sincos(solid.of.turn);
    // the round end goes, from where the line ends on
    let cap = |[at, way]: &[P2; 2]| {
        let (size, far) = (CAP * half, [0, 1].map(|k| at[k] + CAP * half * way[k]));
        let cap = Pulled {
            at: [x + far[0] * cos - far[1] * sin, y + far[0] * sin + far[1] * cos, middle],
            turn: solid.of.turn + libm::atan2(way[1], way[0]),
            // it stays longer than the line, also where that is made so
            ends: of.ends,
            ..straight(Contour::Box, [size; 2], deep, none)
        };
        shape(call, ShapeKind::Pulled(cap))
    };
    let joined = |a, b: Vec<_>, how| match b.is_empty() {
        true => a,
        false => {
            let seam = Seam::SHARP;
            shape(call, ShapeKind::Joined { a, b, how, seam })
        }
    };
    let capped = |of: Pulled, ends: &[[P2; 2]]| {
        let of = shape(call, ShapeKind::Pulled(of));
        joined(of, ends.iter().map(cap).collect(), Operation::Subtract)
    };
    let alone = solid.alone.iter().map(|(line, ends)| {
        let one = Pulled {
            outline: Contour::Drawn(line.points.clone()),
            names: line.names.clone(),
            points: line.ids.clone(),
            ..of.clone()
        };
        capped(one, ends)
    });
    let alone = alone.collect();
    let solid = joined(capped(of.clone(), &solid.ends), alone, Operation::Union);
    let Some(WallRound { at, flat, radius, far }) = round else {
        return shape(call, ShapeKind::Placed(there, solid));
    };
    let turned = Spot {
        at: [*far, 0.0, 0.0],
        size: 1.0,
        // as it lay on the plane, where that touched the wall
        axes: there.axes.map(|axis| flat.map(|way| dot(axis, way))),
    };
    let bend = Change::Deform(Deform::Bend {
        axis: 0,
        toward: 2,
        radius: -radius,
    });
    let of = shape(call, ShapeKind::Placed(turned, solid));
    let bent = shape(call, ShapeKind::Changed { of, change: bend });
    shape(call, ShapeKind::Placed(*at, bent))
}

/// A face of its own where the outline is, in the surface.
fn flat(
    call: &Call,
    of: &Arc<Shape>,
    solid: &Outlined,
    face: Option<&Stand>,
    there: Spot,
    round: Option<&WallRound>,
    below: Option<[f64; 2]>,
) -> Result<Arc<Shape>> {
    ensure!(
        round.is_some() || face.is_none_or(|face| face.flat),
        "A face can be drawn on flat faces and round walls only"
    );
    // it is only looked at from above, and its own ground is never the other side of the part
    let most = below.map_or(f64::INFINITY, |[_, ends]| 0.5 * ends);
    let most = round.map_or(most, |wall| most.min(0.5 * wall.radius.abs()));
    // as deep as that, so it is still there when an offset takes the top away
    let foot = if most.is_finite() { most } else { solid.wide };
    let ([x, y], [off_x, off_y]) = (solid.aside, solid.off);
    let top = Pulled {
        at: [x, y, -0.5 * foot],
        off: [off_x, off_y, -0.5 * foot],
        tall: 0.5 * foot,
        ends: Ends::Drawn,
        ..solid.of.clone()
    };
    let (a, b) = (of.clone(), vec![placed(call, solid, top, there, round)]);
    let seam = Seam {
        kind: SeamKind::Drawn,
        size: 1e-9 * solid.wide,
        steps: 0,
    };
    let how = Operation::Subtract;
    Ok(shape(call, ShapeKind::Joined { a, b, how, seam }))
}

/// What is pulled out of a drawn face, or pushed in, goes only as far as the face it was drawn on: not past its rim, nor into what stands
/// in it or is cut out of it.
fn on_face(call: &Call, of: &Arc<Shape>, face: &Anchor, made: Arc<Shape>, solid: &Outlined, there: Spot) -> Arc<Shape> {
    let Some(rims) = of.whole_rims(&face.handle.of[0], face.rest, face.at) else {
        return made;
    };
    // a hair outside of it, as its round sides are looked at in pieces
    let around: Vec<P2> = solid.around(call, 0.0).iter().map(|p| p.map(|x| 1.03 * x)).collect();
    let places = around.iter().map(|[x, y]| {
        let [x, y, _] = rims
            .at
            .inside(there.outside([solid.aside[0] + x, solid.aside[1] + y, 0.0]));
        [x, y]
    });
    let places: Vec<P2> = places.collect();
    if is_clear(&places, &rims) {
        return made;
    }
    let gauge = OnceCell::new();
    let one = One {
        call,
        of,
        gauge: &gauge,
        rims: &rims,
        beside: &[],
        inset: 0.0,
        grows: None,
        holds: 2.0 * call.number("bevel"),
    };
    let far = depth(call) + call.number("wedge").abs() + solid.wide;
    let mut all = match way(call) {
        "add" => one.pulled(far),
        _ => one.pushed(far),
    };
    if all.is_empty() {
        return made;
    }
    let first = all.remove(0);
    let whole = match all.is_empty() {
        true => first,
        false => super::extrude::joined(call, first, all, Operation::Union),
    };
    super::extrude::joined(call, made, vec![whole], Operation::Intersect)
}

/// Whether a line lies in a face without meeting its rim, and nothing is inside of it.
fn is_clear(line: &[P2], rims: &Rims) -> bool {
    let crosses = |a: &[P2], b: &[P2]| {
        let sides = |of: &[P2]| -> Vec<[P2; 2]> { (0..of.len()).map(|i| [of[i], of[(i + 1) % of.len()]]).collect() };
        let others = sides(b);
        let left = |[a, b]: [P2; 2], p: P2| (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
        sides(a).into_iter().any(|one| {
            let apart = |one: [P2; 2], other: [P2; 2]| left(one, other[0]) * left(one, other[1]) > 0.0;
            others.iter().any(|other| !apart(one, *other) && !apart(*other, one))
        })
    };
    let is_in = |p: P2, line: &[P2]| {
        let n = line.len();
        let over = (0..n).filter(|i| {
            let (a, b) = (line[*i], line[(i + 1) % n]);
            (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1]) + a[0]
        });
        over.count() % 2 == 1
    };
    let Some(first) = line.first() else { return true };
    let in_one = rims.all.iter().any(|rim| !rim.is_hole && is_in(*first, &rim.points));
    let meets = |rim: &Rim| {
        crosses(line, &rim.points) || rim.is_hole && (is_in(rim.points[0], line) || is_in(*first, &rim.points))
    };
    in_one && !rims.all.iter().any(meets)
}

fn is_face(call: &Call) -> bool {
    call.word("mode") == "face"
}

/// What it does. A drawn face is added to where it stands out, cut where it was pushed in, and else flat.
fn way<'a>(call: &'a Call) -> &'a str {
    match call.number("height") {
        _ if !is_face(call) => call.word("mode"),
        high if high > 0.0 => "add",
        high if high < 0.0 => "cut",
        _ => "flat",
    }
}

fn until<'a>(call: &'a Call) -> &'a str {
    if is_face(call) { "depth" } else { call.word("until") }
}

fn depth(call: &Call) -> f64 {
    match is_face(call) {
        true => call.number("height").abs(),
        false => call.number("depth"),
    }
}

/// A face that is given, as it was written down and as it is now. None when there is none, or that is gone.
pub(super) fn face(call: &Call, of: &Arc<Shape>, name: &str) -> Result<Option<(Anchor, Stand)>> {
    let Some(on) = call.setting(name).list().and_then(<[_]>::first) else {
        return Ok(None);
    };
    let anchor = Anchor::read(on)?;
    let now = stand(of, &anchor.handle.of[0], anchor.rest, anchor.at);
    Ok(now.ok().map(|now| (anchor, now)))
}

/// What lies under an outline: how far below its plane the part begins, at the most, and how thick it is from the plane on, at the
/// least. None where nothing is under it.
fn under(of: &Arc<Shape>, solid: &Outlined, there: Spot) -> Option<[f64; 2]> {
    const LOOKS: usize = 16;
    let gauge = Gauge::new(of);
    let [low, high] = of.hold();
    let (far, above) = (long(sub(high, low)), 1e-3 * solid.wide);
    let (sin, cos) = libm::sincos(solid.of.turn);
    let every = solid.points.len().div_ceil(LOOKS).max(1);
    let looks = solid.points.iter().step_by(every).map(|p| p.map(|x| 0.98 * x));
    let mut all: Option<[f64; 2]> = None;
    for [x, y] in looks.chain([[0.0; 2]]) {
        let start = there.outside([x * cos - y * sin, x * sin + y * cos, above]);
        let mut probe = gauge.probe();
        if probe.value(start) <= 0.0 {
            continue; // something else stands there
        }
        let met = probe.crossings(start, scale(there.axes[2], -1.0), far, 1e-6 * far);
        let [begins, ends, ..] = met[..] else { continue };
        let (begins, ends) = ((begins - above).max(0.0), ends - above);
        // beside the part, or on a lower step of it, it stands over nothing
        if begins < solid.wide && ends > 2.0 * above {
            let [sinks, least] = all.unwrap_or([0.0, f64::INFINITY]);
            all = Some([sinks.max(begins), least.min(ends)]);
        }
    }
    all
}

/// The inside of a pipe whose wall is so thin that something flat on it would come out there.
fn core(call: &Call, there: Spot, face: Option<&Stand>, ends: f64, wide: f64) -> Option<Arc<Shape>> {
    let Some(Stand {
        radius: Some(r), axes, ..
    }) = face
    else {
        return None;
    };
    let (out, along) = (there.axes[2], unit(axes[2]));
    let x = unit(cross(along, out));
    let at = Spot {
        at: sub(there.at, scale(out, *r)),
        size: 1.0,
        axes: [x, cross(along, x), along],
    };
    let half = [r - (0.5 * ends).min(OFF * wide).max(1e-3 * ends); 2];
    let long = straight(Contour::Circle, half, 2.0 * wide, Bend::default());
    (half[0] > 0.0).then(|| shape(call, ShapeKind::Placed(at, shape(call, ShapeKind::Pulled(long)))))
}

/// Where it stands: Z points out of the face.
pub(super) fn place(call: &Call, face: Option<(&Anchor, &Stand)>) -> Spot {
    let was = Spot::new(call.numbers("center"), call.numbers("rotation"), 1.0);
    face.map_or(was, |(anchor, now)| carried(was, anchor, now))
}

/// Where something is now that stood so when its face was written down.
pub(crate) fn carried(was: Spot, anchor: &Anchor, now: &Stand) -> Spot {
    let axes = anchor.axes.unwrap_or(now.axes);
    let (then, here) = (square(axes), square(now.axes));
    // what pointed along an axis then points along the same one now
    let turned = |v: P3| (0..3).fold(ZERO, |all, k| add(all, scale(here[k], dot(v, then[k]))));
    Spot {
        at: add(now.at, turned(sub(was.at, anchor.at))),
        size: 1.0,
        axes: was.axes.map(turned),
    }
}

/// Three axes at right angles, turned as these are. Never mirrored, for a cut can't be.
fn square([x, y, _]: [P3; 3]) -> [P3; 3] {
    let x = unit(x);
    let y = unit(sub(y, scale(x, dot(x, y))));
    [x, y, cross(x, y)]
}

/// An outline ready to be pulled.
struct Outlined {
    of: Pulled,
    /// Its corners, or places around it.
    points: Vec<P2>,
    /// From its middle to the farthest of it.
    wide: f64,
    /// The largest bevel its floor has room for.
    most: f64,
    /// Of an open line with flat ends: where it ends, and which way it came there.
    ends: Vec<[P2; 2]>,
    /// The last sides of lines that end near another one, each with its own ends: what makes an end flat must not cut the other.
    alone: Vec<(Line, Vec<[P2; 2]>)>,
    /// How far its middle lies from the place of the cut, in its own axes, which are turned as it is, and on the face.
    off: P2,
    aside: P2,
}

impl Outlined {
    /// From the place of the cut to the farthest of it.
    fn far(&self) -> f64 {
        self.wide + libm::hypot(self.aside[0], self.aside[1])
    }

    /// Its points from its middle, on the face, and moved as far as the walls lean at this height.
    fn around(&self, call: &Call, at: f64) -> Vec<P2> {
        let (sin, cos) = libm::sincos(self.of.turn);
        let on = |x: f64, y: f64| [x * cos - y * sin, x * sin + y * cos];
        match rate(call) * at {
            0.0 => self.points.iter().map(|[x, y]| on(*x, *y)).collect(),
            out => {
                let leaned = moved(&straight_line(self.points.iter().copied()), -out);
                leaned.iter().map(|[x, y, _]| on(*x, *y)).collect()
            }
        }
    }
}

/// Each side of it is moved out by `more`. None when there is nothing in it.
fn outline(call: &Call, more: f64) -> Result<Option<Outlined>> {
    let band = call.number("band");
    let word = call.word("shape");
    let grown = match call.word("band_side") {
        _ if word == "line" => more + 0.5 * band,
        "middle" => more + 0.5 * band,
        "outside" => more + band,
        _ => more,
    };
    let wall = if band > 0.0 { band + 2.0 * more } else { 0.0 };
    let [x, y] = call.numbers("size").map(|x: f64| 0.5 * x + grown);
    let (mut corner, flat) = (call.number("corner"), call.word("corner_style") == "flat");
    // any outline that is drawn goes by the distance to its line, or what is thinner than that would cross itself. Going out it gets
    // round around its corners, so the gap is as wide there
    let off_line = if ["drawn", "line"].contains(&word) { grown } else { 0.0 };
    if corner > 0.0 && !flat {
        corner = (corner + grown - off_line).max(0.0);
    }
    let is_gone = match word {
        "circle" | "ngon" => x <= 0.0,
        "drawn" => call.word("points").trim().is_empty(),
        "line" => call.word("points").trim().is_empty() || band <= 0.0,
        _ => x.min(y) <= 0.0,
    };
    if is_gone || band > 0.0 && wall <= 0.0 {
        return Ok(None);
    }
    let regular = |n: u32, far: f64| -> Vec<P2> {
        let at = |i| {
            let (sin, cos) = libm::sincos(std::f64::consts::TAU * f64::from(i) / f64::from(n));
            // round to the left, the first at the top, as the field counts them
            [-far * sin, far * cos]
        };
        (0..n).map(at).collect()
    };
    let mut half = [x, y];
    // what a drawn one has: lines, and a list of places all around it for the others
    let (mut lines, mut ends, mut alone) = (vec![], vec![], vec![]);
    let (contour, points): (Contour, Vec<P2>) = match word {
        "circle" => (Contour::Circle, regular(16, x)),
        "ngon" => {
            let n = call.number("sides").max(3.0) as u32;
            // to a corner it is farther than to a side
            let far = x - grown + grown / libm::cos(std::f64::consts::PI / f64::from(n));
            if far <= 0.0 {
                return Ok(None);
            }
            half = [far; 2];
            // the card has no more than 64 of these, and only round corners on them
            match n <= 64 && !(flat && corner > 0.0) {
                true => (Contour::Sides(n), regular(n, far)),
                false => {
                    // and it counts the sides the other way round
                    let names: Vec<Arc<str>> = (0..n).map(|i| (n - 1 - i).to_string().into()).collect();
                    lines.push(Line {
                        points: straight_line(regular(n, far)),
                        ids: names.clone(),
                        names,
                    });
                    (Contour::Drawn(vec![]), regular(n, far))
                }
            }
        }
        "drawn" => {
            lines = drawn(call.word("points"))?;
            let points = lines
                .iter()
                .flat_map(|line| in_pieces(&line.points, std::f64::consts::FRAC_PI_8));
            (Contour::Drawn(vec![]), points.collect())
        }
        "line" => {
            lines = open_lines(call.word("points"), corner, flat)?;
            corner = 0.0;
            if call.on("around") {
                // from anywhere on the part to beyond its other end
                let [low, high] = call.shape("field")?.hold();
                let [at, center] = [scale(add(low, high), 0.5), call.numbers("center")];
                let far = long(sub(high, low)) + long(sub(at, center));
                lines.iter_mut().for_each(|line| go_on(line, far));
            }
            let along = along_lines(&lines);
            if !call.on("around") && call.word("ends") == "flat" {
                // as far as the corners of what cuts them off, and the line beside it
                let near = (CAP * std::f64::consts::SQRT_2 + 1.0) * grown;
                (lines, ends, alone) = ends_apart(lines, 0.5 * band, CAP * grown, near);
            }
            (Contour::Drawn(vec![]), along)
        }
        _ => (Contour::Box, vec![[-x, -y], [x, -y], [x, y], [-x, y]]),
    };
    let far = |p: &P2| libm::hypot(p[0], p[1]);
    let wide = points.iter().map(far).fold(0.0, f64::max);
    let side = |k: usize| {
        let all = points.iter().map(|p| p[k]);
        all.clone().fold(f64::MIN, f64::max) - all.fold(f64::MAX, f64::min)
    };
    if wide <= 0.0 || side(0).min(side(1)) + 2.0 * off_line <= 0.0 {
        return Ok(None);
    }
    let mut whole = joined(lines.clone());
    let is_round = corner > 0.0 || call.number("floor") > 0.0;
    let mut most = match contour {
        // nobody asks for it then, and with many points it takes a while
        _ if !is_round => f64::INFINITY,
        Contour::Circle => 0.999 * x,
        _ if word == "line" => f64::INFINITY,
        Contour::Drawn(_) => corner_limit(&whole.points, true),
        _ => corner_limit(&straight_line(points.iter().copied()), true),
    };
    let around = points.iter().map(|p| p.map(|x| x * (1.0 + off_line / wide))).collect();
    let mut bend = Bend {
        size: corner.min(most),
        flat,
    };
    most = (most + off_line).max(0.0);
    if wall > 0.0 {
        most = most.min(0.499 * wall);
    }
    let contour = match contour {
        Contour::Drawn(_) => {
            if flat && corner > 0.0 {
                whole = joined(cut_corners(lines, corner));
                bend = Bend::default();
            } else if bend.size > 0.0 {
                whole.points = moved(&whole.points, bend.size);
            }
            bend.size += off_line;
            Contour::Drawn(std::mem::take(&mut whole.points))
        }
        _ => contour,
    };
    if matches!(contour, Contour::Circle) {
        bend.size = 0.0;
    }
    let none = Bend::default();
    let of = Pulled {
        corner: bend,
        turn: call.number("turn").to_radians(),
        ends: Ends::Edged,
        names: whole.names,
        points: whole.ids,
        wall,
        ..straight(contour, half, 0.0, none)
    };
    let points = around;
    let off: P2 = call.numbers("off");
    let (sin, cos) = libm::sincos(of.turn);
    let aside = [off[0] * cos - off[1] * sin, off[0] * sin + off[1] * cos];
    Ok(Some(Outlined {
        of,
        points,
        wide: wide + off_line,
        most,
        ends,
        alone,
        off,
        aside,
    }))
}
