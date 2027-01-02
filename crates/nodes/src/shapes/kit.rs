// SPDX-License-Identifier: GPL-3.0-or-later
//! A kit piece on a face: what of it joins is put on, and what of it cuts is cut out, as one step that goes along with the face.
//! The piece stands on its own origin, with Z out of the face.

use std::sync::Arc;

use anyhow::{Result, ensure};
use orrastra_field::{
    Change, Deform, Gauge, Operation, Seam, SeamKind, Shape, ShapeKind, Spot, Stand, cross, dot, goes_round, long,
    scale, sub, unit,
};

use super::cut::{OFF, OVER, face, place};
use super::{P3, ZERO, changed, shape};
use crate::{Call, Data};

pub(super) fn piece(call: &Call) -> Result<Vec<Data>> {
    let of = call.shape("field")?;
    let size = call.number("scale");
    ensure!(size > 0.0, "The scale has to be above 0");
    let all = |id: &str| call.shapes(id).cloned().collect::<Vec<_>>();
    // What stands out cuts as deep as it is high, and the other way round: a raised word becomes an engraved one
    let over = |pieces: Vec<Arc<Shape>>| {
        let over = |piece| mirrored(call, piece, 2);
        pieces.into_iter().map(over).collect::<Vec<_>>()
    };
    let (joins, cuts) = match (call.word("mode"), all("joins"), all("cuts")) {
        ("join", joins, cuts) if joins.is_empty() => (over(cuts), vec![]),
        ("join", joins, _) => (joins, vec![]),
        ("cut", joins, cuts) => (vec![], [cuts, over(joins)].concat()),
        (_, joins, cuts) => (joins, cuts),
    };
    if joins.is_empty() && cuts.is_empty() {
        return Ok(vec![Data::Field(of)]);
    }
    let on = match call.on("stays") {
        true => None,
        false => face(call, &of, "on")?,
    };
    let there = place(call, on.as_ref().map(|(anchor, now)| (anchor, now)));
    // as it lies on the face, in the lengths of the part
    let (lies, lift) = (
        Spot::new(ZERO, [0.0, 0.0, call.number("turn")], size),
        call.number("lift"),
    );
    let laid = |piece: Arc<Shape>, way: f64| {
        let piece = match call.on("mirror") {
            true => mirrored(call, piece, 0),
            false => piece,
        };
        let piece = past(call, shape(call, ShapeKind::Placed(lies, piece)), way, lift);
        let lifted = Spot {
            at: [0.0, 0.0, lift],
            ..Spot::HERE
        };
        shape(call, ShapeKind::Placed(lifted, piece))
    };
    let joins: Vec<_> = joins.into_iter().map(|p| laid(p, -1.0)).collect();
    let cuts: Vec<_> = cuts.into_iter().map(|p| laid(p, 1.0)).collect();
    let wall = match on.as_ref().and_then(|(_, now)| Wall::new(&of, now, there)) {
        Some(wall) => Some((wall, call.on("wrap") && wall.bends(&joins, &cuts, there)?)),
        None => None,
    };
    let stands = |piece: Arc<Shape>| match wall {
        Some((wall, true)) => wall.around(call, piece, there),
        // straight on a round wall: as deep as the wall falls away under its edge, so that no gap is there
        Some((wall, _)) => {
            let by = wall.falls(&joins);
            shape(
                call,
                ShapeKind::Placed(
                    Spot {
                        at: sub(there.at, scale(there.axes[2], by)),
                        ..there
                    },
                    piece,
                ),
            )
        }
        None => shape(call, ShapeKind::Placed(there, piece)),
    };
    let bevel = call.number("bevel");
    let seam = match call.word("bevel_style") {
        _ if bevel <= 0.0 => Seam::SHARP,
        style => Seam {
            kind: match style {
                "flat" => SeamKind::Chamfer,
                "smooth" => SeamKind::Smooth,
                _ => SeamKind::Round,
            },
            size: bevel,
            steps: 0,
        },
    };
    let mut all = of;
    // the hole first: what stands in it is not cut by it
    for (pieces, how) in [(&cuts, Operation::Subtract), (&joins, Operation::Union)] {
        if !pieces.is_empty() {
            let b = pieces.iter().cloned().map(stands).collect();
            all = shape(call, ShapeKind::Joined { a: all, b, how, seam });
        }
    }
    Ok(vec![Data::Field(all)])
}

fn mirrored(call: &Call, piece: Arc<Shape>, axis: usize) -> Arc<Shape> {
    let way = |k: usize| {
        std::array::from_fn(|i| {
            if i != k {
                0.0
            } else {
                1.0 - 2.0 * f64::from(u8::from(k == axis))
            }
        })
    };
    changed(call, piece, Change::Matrix([way(0), way(1), way(2), ZERO]))
}

/// A piece that ends right on the face would leave a skin there, or a gap, and a ray that only comes near takes it for filled. So it goes on
/// past it: what joins down into the part (`way` -1), what cuts up into the air, and both as far as it was lifted or sunk. On its own
/// side of its end nothing of it changes.
fn past(call: &Call, piece: Arc<Shape>, way: f64, lift: f64) -> Arc<Shape> {
    /// What it looks like in the middle of this, of its height, is taken for its end. The more, the further away a ray is told that it goes
    /// on there.
    const NEAR: f64 = 0.1;
    /// The same where it gets wider away from its end, as a dovetail does: there its end would come out too wide.
    const NEARER: f64 = 0.01;
    let [low, high] = Gauge::new(&piece).tight();
    let wide = 0.5 * libm::hypot(high[0] - low[0], high[1] - low[1]);
    let tall = high[2] - low[2];
    let end = if way < 0.0 { low[2] } else { high[2] };
    let by = (if way < 0.0 { OFF } else { OVER } * wide).min(0.5 * tall);
    let far = (-way * lift).max(0.0) + by;
    let ends_there = far.is_finite() && by > 0.0 && end.abs() < 1e-3 * wide.max(tall);
    if !ends_there {
        return piece;
    }
    let joined = |a, b, how| {
        let seam = Seam::SHARP;
        shape(call, ShapeKind::Joined { a, b, how, seam })
    };
    let near = match widens(
        &piece,
        [low, high],
        end - way * 0.5 * NEAR * tall,
        end - way * 0.5 * NEARER * tall,
    ) {
        true => NEARER,
        false => NEAR,
    };
    // its outline at the end, both ways: what it is there, drawn out very long
    let (off, times) = (0.5 * near * tall, 2.0 * (far + tall) / (near * tall));
    let drawn_out = Change::Matrix([
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, times],
        [0.0, 0.0, end + times * (way * off - end)],
    ]);
    let drawn_out = changed(call, piece.clone(), drawn_out);
    // The piece moved a little past its end is inside of it where it gets wider toward the end, and its outline is where it gets narrower:
    // what is in both never is beside it
    let moved = Spot {
        at: [0.0, 0.0, way * by],
        ..Spot::HERE
    };
    let moved = shape(call, ShapeKind::Placed(moved, piece.clone()));
    let mut more = vec![joined(moved, vec![drawn_out.clone()], Operation::Intersect)];
    if far > by {
        let side = |normal: f64, offset: f64| {
            let normal = [0.0, 0.0, normal];
            shape(call, ShapeKind::HalfSpace { normal, offset })
        };
        let between = vec![side(-way, -way * end), side(way, way * end + far)];
        more.push(joined(drawn_out, between, Operation::Intersect));
    }
    joined(piece, more, Operation::Union)
}

/// Whether a piece is wider anywhere at one height than at another, nearer to its end. Lines across it both ways look for its sides.
fn widens(piece: &Arc<Shape>, [low, high]: [P3; 2], deep: f64, near: f64) -> bool {
    const LINES: u32 = 16;
    let gauge = Gauge::new(piece);
    let mut probe = gauge.probe();
    let little = 1e-3 * (high[2] - low[2]);
    (0..2).any(|k| {
        let (other, wide) = (1 - k, high[k] - low[k]);
        let way = std::array::from_fn(|i| f64::from(u8::from(i == k)));
        (0..LINES).any(|i| {
            let mut from = [0.0, 0.0, deep];
            from[k] = low[k] - 0.1 * wide;
            from[other] = low[other] + (high[other] - low[other]) * (f64::from(i) + 0.5) / f64::from(LINES);
            let sides = probe.crossings(from, way, 1.2 * wide, 1e-3 * little);
            sides.into_iter().any(|far| {
                let mut p = from;
                p[k] += far;
                p[2] = near;
                probe.value(p) > little
            })
        })
    })
}

/// The round wall a piece is on.
#[derive(Clone, Copy)]
struct Wall {
    /// Around the wall, along its middle line, and out of it, where the piece is.
    axes: [P3; 3],
    /// Right on the wall there.
    at: P3,
    /// Below 0 in a hole.
    radius: f64,
}

impl Wall {
    fn new(of: &Arc<Shape>, face: &Stand, there: Spot) -> Option<Wall> {
        let (round, radius) = goes_round(of, face)?;
        let axis = cross(face.out, round);
        let middle = sub(face.at, scale(face.out, radius));
        let to = sub(there.at, middle);
        let along = scale(axis, dot(to, axis));
        let out = sub(to, along);
        if long(out) < 1e-3 * radius.abs() {
            return None; // it lies on the middle line, so no side is nearer than another
        }
        let out = scale(unit(out), radius.signum());
        let at = std::array::from_fn(|i| middle[i] + along[i] + out[i] * radius);
        Some(Wall {
            axes: [cross(axis, out), axis, out],
            at,
            radius,
        })
    }

    /// Whether these pieces can be bent around it. What goes past its middle line can't, and stays straight.
    fn bends(&self, joins: &[Arc<Shape>], cuts: &[Arc<Shape>], there: Spot) -> Result<bool> {
        let (mut deepest, mut ends) = (0f64, [f64::MAX, f64::MIN]);
        let [u, v] = [0, 1].map(|k| dot(there.axes[k], self.axes[0]));
        for [low, high] in joins.iter().chain(cuts).map(Shape::hold) {
            deepest = deepest.max(if self.radius > 0.0 { -low[2] } else { high[2] });
            for [x, y] in [
                [low[0], low[1]],
                [low[0], high[1]],
                [high[0], low[1]],
                [high[0], high[1]],
            ] {
                let x = x * u + y * v;
                ends = [ends[0].min(x), ends[1].max(x)];
            }
        }
        ensure!(
            ends[1] - ends[0] <= std::f64::consts::TAU * self.radius.abs() * (1.0 + 1e-6),
            "This piece is wider than the wall is around. Make it smaller, or turn Wrap off"
        );
        Ok(deepest < 0.95 * self.radius.abs())
    }

    /// Bends a piece around it that lies flat in `there`.
    fn around(&self, call: &Call, piece: Arc<Shape>, there: Spot) -> Arc<Shape> {
        let off = sub(there.at, self.at);
        let flat = Spot {
            at: [0.0, 0.0, dot(off, self.axes[2])],
            size: 1.0,
            axes: there.axes.map(|axis| self.axes.map(|way| dot(axis, way))),
        };
        let bend = Change::Deform(Deform::Bend {
            axis: 0,
            toward: 2,
            radius: -self.radius,
        });
        let of = shape(call, ShapeKind::Placed(flat, piece));
        let bent = shape(call, ShapeKind::Changed { of, change: bend });
        let at = Spot {
            at: self.at,
            size: 1.0,
            axes: self.axes,
        };
        shape(call, ShapeKind::Placed(at, bent))
    }

    /// How far it lies below the edge of these pieces, when they stand on it straight.
    fn falls(&self, joins: &[Arc<Shape>]) -> f64 {
        if self.radius < 0.0 {
            return 0.0;
        }
        let wide = joins.iter().map(Shape::hold).map(|[low, high]| {
            let far = |k: usize| low[k].abs().max(high[k].abs());
            libm::hypot(far(0), far(1))
        });
        let wide = wide.fold(0.0, f64::max).min(self.radius);
        self.radius - (self.radius * self.radius - wide * wide).max(0.0).sqrt()
    }
}
