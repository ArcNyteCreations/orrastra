// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a work plane lies that goes by something: by one place, or by the points, edges and faces that are picked.

use orrastra_field::HandleKind;
use orrastra_scene::{STILL, Turn, V3, flipped, minus, unit};

use crate::vectors::{across, along, dot, long};

/// Two ways are the same when they are as near as this.
const SAME: f64 = 1e-9;

/// Something that is picked, in the world.
#[derive(Clone, Copy, Debug)]
pub struct Side {
    pub kind: HandleKind,
    pub at: V3,
    /// Out of it, of length 1.
    pub out: Option<V3>,
    /// Along the edge, or a way in the face, of length 1.
    pub along: Option<V3>,
}

/// The axes of a plane by columns: Z is `out`, X as near to `x` as it can be, else to an axis of the world.
pub fn axes(out: V3, x: Option<V3>) -> Option<Turn> {
    let z = unit(out)?;
    let flat = |v: V3| {
        let off = dot(v, z);
        unit(along(v, z, -off)).filter(|_| off.abs() < 0.99)
    };
    let mut x = x.and_then(flat).or_else(|| STILL.into_iter().find_map(flat))?;
    // the same way round however the edge was found: to the right rather than to the left
    let most = (0..3).max_by(|a, b| x[*a].abs().total_cmp(&x[*b].abs()))?;
    if x[most] < 0.0 {
        x = x.map(|v| -v);
    }
    Some(flipped(&[x, across(z, x), z]))
}

/// The plane by what is picked, the last pick first of all: in one face, halfway between two, square to a face along an edge, or through
/// points and straight edges. An error says in words why there is none.
pub fn by_parts(parts: &[Side]) -> Result<(V3, Turn), &'static str> {
    let of = |kind| parts.iter().rev().filter(move |p| p.kind == kind);
    let (faces, edges): (Vec<_>, Vec<_>) = (of(HandleKind::Face).collect(), of(HandleKind::Edge).collect());
    let laid = |at: V3, out: Option<V3>, x: Option<V3>| out.and_then(|out| Some((at, axes(out, x)?)));
    let found = match (&faces[..], &edges[..], parts) {
        ([], [], []) => return Err("Pick a face first, or two of them, or a face and an edge"),
        ([one, two, ..], ..) => {
            let (Some(n), Some(m)) = (one.out, two.out) else {
                return Err("These faces have no side to go by");
            };
            let middle: V3 = std::array::from_fn(|k| (one.at[k] + two.at[k]) / 2.0);
            let line = across(n, m);
            if long(line) < SAME {
                laid(middle, one.out, one.along)
            } else {
                // it halves the angle and goes through the line where the faces meet
                let gaps = [dot(n, minus(one.at, middle)), dot(m, minus(two.at, middle))];
                let side = dot(line, line);
                let to = |k: usize| (gaps[0] * across(m, line)[k] + gaps[1] * across(line, n)[k]) / side;
                let on = std::array::from_fn(|k| middle[k] + to(k));
                laid(on, Some(minus(n, m)), Some(line))
            }
        }
        ([face], [edge, ..], _) => {
            let (Some(n), Some(way)) = (face.out, edge.along) else {
                return Err("This edge has no direction to go by");
            };
            let out = across(way, n);
            if long(out) < 1e-6 {
                return Err("The edge stands square on the face, so many planes would fit. Pick another edge");
            }
            laid(edge.at, Some(out), Some(way))
        }
        ([one], ..) | ([], [one], [_]) => laid(one.at, one.out, one.along),
        ([], [], [one]) => laid(one.at, one.out, one.along),
        _ => {
            let edge = edges.iter().filter_map(|e| Some([e.at, along(e.at, e.along?, 1.0)]));
            let points = of(HandleKind::Point).map(|p| p.at);
            let all: Vec<V3> = edge.flatten().chain(points).collect();
            let [first, second, ..] = all[..] else {
                return Err("These parts have no direction to go by");
            };
            let x = minus(second, first);
            let outs = all[1..].iter().map(|p| across(x, minus(*p, first)));
            let out = outs
                .max_by(|a, b| dot(*a, *a).total_cmp(&dot(*b, *b)))
                .filter(|out| long(*out) > SAME);
            if out.is_none() {
                return Err("These lie on one line, so many planes would fit. Pick one thing more");
            }
            // up rather than down
            let up = out.map(|out| if out[2] < 0.0 { out.map(|x| -x) } else { out });
            laid(first, up, Some(x))
        }
    };
    found.ok_or("What is picked has no side to go by")
}
