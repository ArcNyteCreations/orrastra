// SPDX-License-Identifier: GPL-3.0-or-later
//! Small parts that are wider than a screw: vents, panels and handles.

use std::sync::Arc;

use anyhow::{Result, ensure};
use orrastra_field::{Bend, Change, Contour, Ends, Operation, Pulled, Shape, ShapeKind, Spot};

use super::cut::{OFF, OVER};
use super::hardware::{Here, Made, joined, made};
use super::sizes::Size;
use super::{shape, straight};
use crate::Call;

pub(super) fn plate(call: &Call, size: &Size, here: Here) -> Result<Made> {
    let [wide, tall] = call.numbers("span");
    let high = call.number("high");
    let high = |usual: f64| if high > 0.0 { high } else { usual * wide };
    match call.word("what") {
        "vent" => vent(call, [wide, tall], high(0.04), here),
        "panel" => panel(call, [wide, tall], high(0.06), size, here),
        _ => Ok(handle(call, wide, high(0.3), here)),
    }
}

/// Round corners, from height to height.
fn slab(call: &Call, [wide, tall]: [f64; 2], corner: f64, [low, high]: [f64; 2], ends: Ends) -> Arc<Shape> {
    let half = [0.5 * wide, 0.5 * tall];
    let solid = Pulled {
        at: [0.0, 0.0, 0.5 * (low + high)],
        corner: Bend {
            size: corner.min(half[0]).min(half[1]),
            flat: false,
        },
        ends,
        ..straight(Contour::Box, half, 0.5 * (high - low), Bend::default())
    };
    shape(call, ShapeKind::Pulled(solid))
}

fn placed(call: &Call, spot: Spot, of: Arc<Shape>) -> Arc<Shape> {
    shape(call, ShapeKind::Placed(spot, of))
}

fn vent(call: &Call, [wide, tall]: [f64; 2], deep: f64, here: Here) -> Result<Made> {
    let many = call.number("slots").max(1.0);
    let Here { over, floor, .. } = here;
    let top = over.max(OVER * wide);
    let [under, air] = [here.air[0], (here.air[1] - (top - over)).max(0.0)];
    // a round wall lies lower at the sides
    let deep = deep + here.sinks;
    ensure!(
        floor < -deep,
        "The slots end above the floor of the vent. Make Depth larger or Height smaller"
    );
    let margin = 0.1 * wide.min(tall);
    let (long, room) = (wide - 2.0 * margin, tall - 2.0 * margin);
    let step = room / many;
    let slot = match call.number("slot") {
        slot if slot > 0.0 => slot,
        _ => 0.5 * step,
    };
    ensure!(
        slot < step,
        "So many slots of this width have no room in the vent. Make them fewer or narrower"
    );
    let (sin, cos) = libm::sincos(call.number("slant").to_radians());
    // along the lean it is farther to the floor, and a slot that is seen from the front stays as high
    let below = (floor + deep) / cos;
    let above = OVER * slot + slot * (sin / cos).abs();
    // up to the mouth, or to where it would come out at the side of the sunk field
    let beside = margin + 0.5 * (step - slot);
    let room = ((deep + top + air) / cos).min(beside / sin.abs()) - above;
    let ends = Ends::Open([under / cos, room.max(0.0)]);
    let one = slab(call, [long, slot * cos], 0.5 * slot * cos, [below, above], ends);
    let spots = (0..many as i64).map(|i| {
        let y = (i as f64 - 0.5 * (many - 1.0)) * step;
        let spot = Spot {
            at: [0.0, y, -deep],
            size: 1.0,
            axes: [[1.0, 0.0, 0.0], [0.0, cos, sin], [0.0, -sin, cos]],
        };
        (i, spot)
    });
    let change = Change::Copies(spots.collect());
    let slots = shape(call, ShapeKind::Changed { of: one, change });
    Ok(Made {
        hole: vec![
            slab(
                call,
                [wide, tall],
                call.number("corner"),
                [-deep, top],
                Ends::Open([0.0, air]),
            ),
            slots,
        ],
        stands: vec![],
    })
}

fn panel(call: &Call, [wide, tall]: [f64; 2], high: f64, size: &Size, here: Here) -> Result<Made> {
    let low = -here.sinks - OFF * high;
    let mut plate = slab(call, [wide, tall], call.number("corner"), [low, high], Ends::Edged);
    let held = call.word("held");
    if held == "nothing" {
        return Ok(Made {
            hole: vec![],
            stands: vec![plate],
        });
    }
    // as far from both edges, with room for the head
    let inset = (0.12 * wide.min(tall)).max(1.1 * size.d);
    let [x, y] = [0.5 * wide - inset, 0.5 * tall - inset];
    ensure!(
        x > 0.0 && y > 0.0,
        "The panel has no room for screws of this size. Choose a smaller Size"
    );
    let corners = [[-x, -y], [x, -y], [x, y], [-x, y]];
    let spots: Vec<(i64, Spot)> = corners
        .iter()
        .zip(0i64..)
        .map(|([x, y], i)| (i, Spot::new([*x, *y, high], [0.0, 0.0, 47.0 * i as f64], 1.0)))
        .collect();
    let copies = |of: Arc<Shape>| {
        let change = Change::Copies(spots.clone());
        shape(call, ShapeKind::Changed { of, change })
    };
    let Made { hole, stands } = {
        // into the part by one and a half times their width, as into steel
        let floor = -(high + here.sinks + 1.5 * size.d);
        let (over, comes_out) = (OVER * size.d, false);
        made(
            call,
            size,
            Here {
                over,
                floor,
                comes_out,
                // what is over the plate now was counted from the face
                air: [0.0, (here.air[1] + here.over - high - over).max(0.0)],
                ..here
            },
        )?
    };
    let holes: Vec<_> = hole.into_iter().map(copies).collect();
    for hole in &holes {
        plate = joined(call, plate, hole.clone(), Operation::Subtract);
    }
    let mut all = vec![plate];
    if held == "screws" {
        all.extend(stands.into_iter().map(copies));
    }
    Ok(Made {
        hole: holes,
        stands: all,
    })
}

fn handle(call: &Call, long: f64, high: f64, here: Here) -> Made {
    let bar = match call.number("bar") {
        bar if bar > 0.0 => bar,
        _ => 0.12 * long,
    };
    let bar = bar.min(0.5 * long);
    let r = 0.5 * bar;
    let round = |tall: f64, bend: Bend| straight(Contour::Circle, [r; 2], tall, bend);
    // its middle is that high, and its posts stand where its round ends begin
    let ends = Bend { size: r, flat: false };
    let solid = shape(call, ShapeKind::Pulled(round(0.5 * long + r, ends)));
    let lies = Spot::new([0.0, 0.0, high], [0.0, 90.0, 0.0], 1.0);
    let solid = placed(call, lies, solid);
    let low = -here.sinks - r;
    let post = Pulled {
        at: [0.0, 0.0, 0.5 * (low + high)],
        ..round(0.5 * (high - low), Bend::default())
    };
    let post = shape(call, ShapeKind::Pulled(post));
    let change = Change::Copies(vec![
        (0, Spot::new([-0.5 * long, 0.0, 0.0], [0.0; 3], 1.0)),
        (1, Spot::new([0.5 * long, 0.0, 0.0], [0.0; 3], 1.0)),
    ]);
    let posts = shape(call, ShapeKind::Changed { of: post, change });
    Made {
        hole: vec![],
        stands: vec![joined(call, solid, posts, Operation::Union)],
    }
}
