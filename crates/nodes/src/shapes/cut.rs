// SPDX-License-Identifier: GPL-3.0-or-later
//! One cut: an outline on a face, how deep, and its edges. All of it is one step, so it stays changeable, and it goes along with
//! the face it was drawn on.

use std::sync::Arc;

use anyhow::{Result, bail};
use orrastra_field::{
    Bend, Contour, Ends, Gauge, Operation, Pulled, Seam, SeamKind, Shape, ShapeKind, Spot, Stand, add, cross, dot,
    long, scale, stand, sub, unit,
};

use super::outline::{corner_limit, cut_corners, drawn, inset};
use super::{P3, ZERO, made, shape, straight};
use crate::{Anchor, Call, Data};

type P2 = [f64; 2];

/// A cut that starts right on a face leaves it standing here and there. It starts this much off it, of its size, and what is added
/// holds on by as much.
const OFF: f64 = 0.02;
/// The same where nothing of the shape is above the face: from afar a ray of the view takes half a pixel for the surface, and small
/// cuts would look filled.
const OVER: f64 = 0.1;

pub(super) fn cut(call: &Call) -> Result<Vec<Data>> {
    let of = call.shape("field")?;
    let as_it_is = || Ok(vec![Data::Field(of.clone())]);
    let (how, adds) = match call.word("mode") {
        "cut" => (Operation::Subtract, false),
        "add" => (Operation::Union, true),
        "intersect" => (Operation::Intersect, false),
        other => bail!("A cut has no mode {other}"),
    };
    let Some(solid) = outline(call)? else { return as_it_is() };
    let face = match call.on("stays") {
        true => None,
        false => face(call, &of)?,
    };
    let there = place(call, face.as_ref().map(|(anchor, now)| (anchor, now)));
    let out = there.axes[2];
    // how far the shape goes along the way out, from the place on the face
    let ends = || {
        let [low, high] = of.hold();
        let corners = (0..8).map(|i| {
            let p: P3 = std::array::from_fn(|k| if i >> k & 1 == 0 { low[k] } else { high[k] });
            dot(sub(p, there.at), out)
        });
        corners.fold([f64::MAX, f64::MIN], |[a, b], x| [a.min(x), b.max(x)])
    };
    // in its own axes, which are turned as the outline is
    let shifted: P2 = call.numbers("off");
    let (sin, cos) = libm::sincos(solid.of.turn);
    let aside = [shifted[0] * cos - shifted[1] * sin, shifted[0] * sin + shifted[1] * cos];
    let wide = solid.wide + libm::hypot(aside[0], aside[1]);
    let room = if !adds && ends()[1] < OFF * wide { OVER } else { OFF };
    let mut off = (room * wide).max(2.0 * call.number("bevel"));
    match face.as_ref().map(|(_, now)| now) {
        _ if how == Operation::Intersect => off += ends()[1].max(0.0),
        Some(Stand { radius: Some(r), .. }) => off += r - (r * r - wide * wide).max(0.0).sqrt(),
        Some(Stand { flat: false, .. }) => off += ends()[1].max(0.0),
        _ => {}
    }
    let mut bevel = call.number("bevel");
    let mut behind = None;
    let over = Spot {
        at: there.outside([aside[0], aside[1], 0.0]),
        ..there
    };
    if adds && let Some([sinks, ends]) = under(&of, &solid, over) {
        // it holds on to a face by next to nothing, and never comes out on the other side of a thin part
        off = sinks + (OFF * wide).min(OFF * ends);
        if off >= ends {
            behind = core(call, there, face.as_ref().map(|(_, now)| now), ends, wide);
        }
        bevel = bevel.min((1.0 - OFF) * ends);
    }
    off = (off + call.number("lift")).max(0.0);
    let mut deep = call.number("depth");
    if call.word("until") == "through" && !adds {
        deep = off - ends()[0];
    }
    if deep <= 0.0 {
        return as_it_is();
    }
    let floor = Bend {
        size: call.number("floor").min(0.999 * deep).min(solid.most),
        flat: call.word("floor_style") == "flat",
    };
    let (none, tall) = (Bend::default(), 0.5 * (deep + off));
    let (middle, [low, high]) = match adds {
        true => (0.5 * (deep - off), [none, floor]),
        false => (0.5 * (off - deep), [floor, none]),
    };
    let solid = Pulled {
        at: [aside[0], aside[1], middle],
        off: [shifted[0], shifted[1], middle],
        tall,
        low,
        high,
        ..solid.of
    };
    let mut solid = shape(call, ShapeKind::Placed(there, shape(call, ShapeKind::Pulled(solid))));
    if let Some(behind) = behind {
        let (a, b, how, seam) = (solid, vec![behind], Operation::Subtract, Seam::SHARP);
        solid = shape(call, ShapeKind::Joined { a, b, how, seam });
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
    let (a, b) = (of, vec![solid]);
    made(call, ShapeKind::Joined { a, b, how, seam })
}

/// The face it hangs on, as it was written down and as it is now. None when it hangs on none, or that is gone: it stays where it was.
fn face(call: &Call, of: &Arc<Shape>) -> Result<Option<(Anchor, Stand)>> {
    let Some(on) = call.setting("on").list().and_then(<[_]>::first) else {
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
fn place(call: &Call, face: Option<(&Anchor, &Stand)>) -> Spot {
    let was = Spot::new(call.numbers("center"), call.numbers("rotation"), 1.0);
    let Some((anchor, now)) = face else { return was };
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
}

/// None when there is nothing in it.
fn outline(call: &Call) -> Result<Option<Outlined>> {
    let half = call.numbers::<2>("size").map(|x| 0.5 * x);
    let (corner, flat) = (call.number("corner"), call.word("corner_style") == "flat");
    let (mut names, mut ids) = (vec![], vec![]);
    let (contour, points): (Contour, Vec<P2>) = match call.word("shape") {
        "circle" => (Contour::Circle, vec![]),
        "ngon" => {
            let n = call.number("sides").max(3.0) as u32;
            let at = |i| {
                let (sin, cos) = libm::sincos(std::f64::consts::TAU * f64::from(i) / f64::from(n));
                // round to the left, the first at the top, as the field counts them
                [-half[0] * sin, half[0] * cos]
            };
            let points = (0..n).map(at).collect();
            // and it counts the sides the other way round
            names = (0..n).map(|i| (n - 1 - i).to_string().into()).collect();
            ids = names.clone();
            // the card has no more than 64 of these, and only round corners on them
            match n <= 64 && !(flat && corner > 0.0) {
                true => (Contour::Sides(n), points),
                false => (Contour::Drawn(vec![]), points),
            }
        }
        "drawn" if call.word("points").trim().is_empty() => return Ok(None),
        "drawn" => {
            let points;
            (points, names, ids) = drawn(call.word("points"))?;
            (Contour::Drawn(vec![]), points)
        }
        _ => {
            let [x, y] = half;
            (Contour::Box, vec![[-x, -y], [x, -y], [x, y], [-x, y]])
        }
    };
    let far = |p: &P2| libm::hypot(p[0], p[1]);
    let (wide, most) = match contour {
        Contour::Circle => (half[0], 0.999 * half[0]),
        _ => (points.iter().map(far).fold(0.0, f64::max), corner_limit(&points, true)),
    };
    let around = match contour {
        Contour::Circle => (0..16)
            .map(|i| libm::sincos(std::f64::consts::TAU * f64::from(i) / 16.0))
            .map(|(sin, cos)| [half[0] * cos, half[0] * sin])
            .collect(),
        _ => points.clone(),
    };
    let mut bend = Bend {
        size: corner.min(most),
        flat,
    };
    let contour = match contour {
        Contour::Drawn(_) => {
            let mut points = points;
            if flat && corner > 0.0 {
                (points, [names, ids]) = cut_corners(&points, [&names, &ids], corner);
                bend.size = 0.0;
            } else if bend.size > 0.0 {
                points = inset(&points, bend.size);
            }
            Contour::Drawn(points)
        }
        _ => {
            (names, ids) = (vec![], vec![]);
            contour
        }
    };
    if matches!(contour, Contour::Circle) {
        bend.size = 0.0;
    }
    let none = Bend::default();
    let of = Pulled {
        corner: bend,
        turn: call.number("turn").to_radians(),
        ends: Ends::Edged,
        names,
        points: ids,
        ..straight(contour, half, 0.0, none)
    };
    Ok((wide > 0.0).then_some(Outlined {
        of,
        points: around,
        wide,
        most,
    }))
}
