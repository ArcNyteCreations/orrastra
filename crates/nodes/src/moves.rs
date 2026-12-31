// SPDX-License-Identifier: GPL-3.0-or-later
//! The nodes that move things in the course of time without keys.

use anyhow::Result;
use orrastra_field::{Shape, ShapeKind};
use orrastra_geometry::copies::both;
use orrastra_geometry::{Domain, Formula, ValueKind};
use orrastra_scene::{Matrix, Order, Rotation, V3, Value, held_frame, motion};

use crate::points::with_turns;
use crate::{Call, Data, NodeCode, Reads, Sort, Time};

pub(crate) const CODES: &[NodeCode] = &[
    NodeCode {
        of: "field_move",
        version: 1,
        reads: &[Reads::Motion],
        sort: Sort::Quick,
        work: |call| {
            let (of, there) = (call.shape("field")?, taken(call, 0.0));
            let kind = ShapeKind::Placed {
                at: there.at,
                degrees: Rotation::Euler(Order::XYZ, [0.0; 3]).with(&there.turn).degrees().1,
                size: 1.0,
                of,
            };
            Ok(vec![Data::Field(Shape::new(kind, false))])
        },
    },
    NodeCode {
        of: "geometry_move",
        version: 2,
        reads: &[Reads::Motion],
        sort: Sort::Rows,
        work: geometry_move,
    },
    NodeCode {
        of: "hold_frames",
        version: 1,
        reads: &[],
        sort: Sort::Held(|setting, time| {
            let number = |id: &str| setting(id).number().unwrap_or_default();
            held_frame(time.frame, number("step"), number("start"))
        }),
        work: |call| match call.all("geometry").next() {
            Some(data) => Ok(vec![data.clone()]),
            None => Ok(vec![orrastra_geometry::Geometry::empty().into()]),
        },
    },
];

/// Where the node has taken its input so many frames from now.
fn taken(call: &Call, frames: f64) -> Matrix {
    let time = call.time();
    let time = Time {
        frame: time.frame + frames,
        ..time
    };
    let get = |id: &str| -> &Value { call.setting(id) };
    motion(&get, time)
}

fn geometry_move(call: &Call) -> Result<Vec<Data>> {
    let geometry = call.with_copies("geometry")?;
    let there = taken(call, 0.0);
    let turned = |v: &Formula, by: &[V3; 3]| {
        let [x, y, z] = [0, 1, 2].map(|i| v.pick(i));
        Formula::join(by.map(|r| x.clone() * r[0] + y.clone() * r[1] + z.clone() * r[2]))
    };
    // how fast each point goes, for motion blur: across half a frame on either side
    let ([from, to], fps) = ([-0.5, 0.5].map(|frames| taken(call, frames)), call.time().fps);
    let rate: [V3; 3] = std::array::from_fn(|r| std::array::from_fn(|c| (to.turn[r][c] - from.turn[r][c]) * fps));
    let along: V3 = std::array::from_fn(|i| (to.at[i] - from.at[i]) * fps);
    let place = Formula::place();
    let speed = turned(&place, &rate) + Formula::vector(along);
    let moves = rate.iter().flatten().chain(&along).any(|x| x.abs() > 1e-9);

    let own = |name: &str| {
        let column = geometry.points.get(name)?;
        (column.size() == 3).then(|| turned(&Formula::attribute(name, ValueKind::Vector, [0.0; 3]), &there.turn))
    };
    let mut new = vec![("P", turned(&place, &there.turn) + Formula::vector(there.at))];
    match own("velocity") {
        Some(own) => new.push(("velocity", own + speed.clone())),
        None if moves => new.push(("velocity", speed.clone())),
        None => {}
    }
    new.extend(own("v").map(|own| ("v", own + speed)));
    new.extend(own("N").map(|own| ("N", own)));
    let mut moved = geometry.set(call.bench, Domain::Point, &new, None)?;
    if geometry.may_have_copies() {
        moved = with_turns(call, geometry, moved, None, move |turn| both(&there.turn, turn))?;
    }
    Ok(vec![moved.into()])
}
