// SPDX-License-Identifier: GPL-3.0-or-later
//! One cut: an outline on a face, how deep, and its edges. All of it is one step, so it stays changeable, and it goes along with
//! the face it was drawn on.

use std::sync::Arc;

use anyhow::{Result, bail};
use orrastra_field::{
    Bend, Contour, Ends, Operation, Pulled, Seam, SeamKind, Shape, ShapeKind, Spot, Stand, add, cross, dot, scale,
    stand, sub, unit,
};

use super::outline::{corner_limit, cut_corners, drawn, inset};
use super::{P3, ZERO, made, shape, straight};
use crate::{Anchor, Call, Data};

type P2 = [f64; 2];

/// A cut that starts right on a face leaves it standing here and there. It starts this much off it, of its size.
const OFF: f64 = 0.02;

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
    let [x, y]: P2 = call.numbers("off");
    let wide = solid.wide + libm::hypot(x, y);
    let mut off = (OFF * wide).max(2.0 * call.number("bevel"));
    match face.as_ref().map(|(_, now)| now) {
        _ if how == Operation::Intersect => off += ends()[1].max(0.0),
        Some(Stand { radius: Some(r), .. }) => off += r - (r * r - wide * wide).max(0.0).sqrt(),
        Some(Stand { flat: false, .. }) => off += ends()[1].max(0.0),
        _ => {}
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
    let [x, y] = call.numbers("off");
    // in its own axes, which are turned as the outline is
    let (sin, cos) = libm::sincos(solid.of.turn);
    let solid = Pulled {
        at: [x * cos - y * sin, x * sin + y * cos, middle],
        off: [x, y, middle],
        tall,
        low,
        high,
        ..solid.of
    };
    let solid = shape(call, ShapeKind::Placed(there, shape(call, ShapeKind::Pulled(solid))));
    let bevel = call.number("bevel");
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
    Ok((wide > 0.0).then_some(Outlined { of, wide, most }))
}
