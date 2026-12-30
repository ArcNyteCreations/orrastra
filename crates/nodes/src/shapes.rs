// SPDX-License-Identifier: GPL-3.0-or-later
//! Nodes that make shapes. Each adds its step and works nothing out.

use std::sync::Arc;

use anyhow::{Result, bail, ensure};
use orrastra_field::{Bend, Contour, Join, Pulled, Shape, ShapeKind};
use orrastra_scene::Value;

use crate::{Call, Data, NodeCode, Reads, Sort};

const fn quick(of: &'static str, work: fn(&Call) -> Result<Vec<Data>>) -> NodeCode {
    NodeCode {
        of,
        version: 1,
        reads: &[],
        sort: Sort::Quick,
        work,
    }
}

pub(crate) const CODES: &[NodeCode] = &[
    quick("field_boolean", boolean),
    quick("field_box", |call| {
        let [x, y, z] = call.numbers("size").map(|s: f64| s / 2.0);
        let r = call.number("corner_radius").min(x).min(y).min(z);
        let flat = call.word("corner_style") == "flat";
        pulled(call, Contour::Box, [x, y], z, Bend { size: r, flat })
    }),
    quick("field_capsule", |call| {
        let r = call.number("radius");
        let tall = call.number("length") / 2.0 + r;
        pulled(call, Contour::Circle, [r, r], tall, Bend { size: r, flat: false })
    }),
    quick("field_cone", |call| {
        let [bottom, top, height] = ["bottom_radius", "top_radius", "height"].map(|id| call.number(id));
        let kind = ShapeKind::Cone {
            at: call.numbers("center"),
            degrees: call.numbers("rotation"),
            size: [bottom, top, height / 2.0],
        };
        made(kind, false)
    }),
    quick("field_cylinder", |call| {
        let (r, tall) = (call.number("radius"), call.number("height") / 2.0);
        let size = call.number("edge_radius").min(r).min(tall);
        let flat = call.word("edge_style") == "flat";
        pulled(call, Contour::Circle, [r, r], tall, Bend { size, flat })
    }),
    NodeCode {
        reads: &[Reads::Time],
        ..quick("field_move", animated)
    },
    quick("field_outline", outline),
    quick("field_sphere", |call| {
        let r = call.number("radius");
        pulled(call, Contour::Circle, [r, r], r, Bend { size: r, flat: false })
    }),
    quick("field_spline", spline),
    quick("field_torus", |call| {
        let kind = ShapeKind::Torus {
            at: call.numbers("center"),
            degrees: call.numbers("rotation"),
            size: ["major_radius", "minor_radius"].map(|id| call.number(id)),
        };
        made(kind, false)
    }),
    quick("field_transform", |call| {
        let of = call.shape("field")?;
        let (degrees, size) = (call.numbers("rotate"), call.number("scale"));
        let at = about(call.numbers("pivot"), degrees, size, call.numbers("translate"));
        made(ShapeKind::Placed { at, degrees, size, of }, false)
    }),
];

fn made(kind: ShapeKind, partly: bool) -> Result<Vec<Data>> {
    Ok(vec![Data::Field(Shape::new(kind, partly))])
}

/// A solid with the same bend at all of its edges.
fn pulled(call: &Call, outline: Contour, half: [f64; 2], tall: f64, bend: Bend) -> Result<Vec<Data>> {
    let block = matches!(outline, Contour::Box) && bend.flat;
    let solid = Pulled {
        at: call.numbers("center"),
        degrees: call.numbers("rotation"),
        outline,
        half,
        tall,
        corner: bend,
        low: bend,
        high: bend,
        turn: 0.0,
        block,
    };
    made(ShapeKind::Pulled(solid), false)
}

/// Where something moves to when it is turned and scaled about `pivot` and then moved by `by`.
fn about(pivot: [f64; 3], degrees: [f64; 3], size: f64, by: [f64; 3]) -> [f64; 3] {
    let turned = orrastra_field::turned(degrees);
    std::array::from_fn(|i| {
        let p: f64 = (0..3).map(|k| turned[k][i] * pivot[k]).sum();
        by[i] + pivot[i] - (0.0 + p * size)
    })
}

/// On its way it is shown as if it went straight and steadily.
fn animated(call: &Call) -> Result<Vec<Data>> {
    let of = call.shape("field")?;
    let time = call.time();
    let long = (time.fps * call.number("seconds")).max(1e-6);
    let on = ((time.frame - call.number("start_frame")) / long).clamp(0.0, 1.0);
    let still = on == 0.0 || on == 1.0 && call.word("repeat") == "once";
    let partly = !still || call.word("face") != "no" || call.number("bob") != 0.0;
    let [start, end, pivot, turn] = ["start", "end", "pivot", "turn"].map(|id| call.numbers::<3>(id));
    let degrees = turn.map(|d| d * on);
    let turned = orrastra_field::turned(degrees);
    let at = std::array::from_fn(|i| {
        let p: f64 = (0..3).map(|k| turned[k][i] * pivot[k]).sum();
        start[i] + (end[i] - start[i]) * on - (0.0 + p * 1.0)
    });
    let size = 1.0;
    made(ShapeKind::Placed { at, degrees, size, of }, partly)
}

/// What a text setting holds that is a list written out.
fn list(text: &str) -> Vec<Value> {
    let all = Value::read(text).ok();
    all.as_ref().and_then(Value::list).unwrap_or_default().to_vec()
}

fn outline(call: &Call) -> Result<Vec<Data>> {
    let [w, h, tall] = call.numbers("size");
    let more = call.number("wall") > 0.0 || call.word("copies") != "none" || call.word("mirror") != "none";
    let (corner, cap, turn) = (call.number("corner"), call.number("cap"), call.number("turn"));
    // for every edge without a size of its own. A plain one is rounded no more than half its thinnest side
    let mut all = call.number("corner_radius");
    if !more && [corner, cap, turn] == [0.0; 3] {
        let thin = if call.word("shape") == "box" { w.min(h) } else { w };
        all = all.min(thin.min(tall) / 2.0);
    }
    let size = if corner > 0.0 { corner } else { all };
    let sides = call.number("sides");
    let outline = match call.word("shape") {
        "circle" => Contour::Circle,
        "ngon" => Contour::Sides(sides as u32),
        "lasso" => {
            let points: Vec<[f64; 2]> = list(call.word("points")).iter().filter_map(Value::numbers).collect();
            ensure!(points.len() >= 3, "a drawn outline needs at least 3 points");
            Contour::Drawn(points)
        }
        _ => Contour::Box,
    };
    let flat = corner > 0.0 && call.word("corner_style") == "flat";
    let partly = matches!(outline, Contour::Drawn(_)) && size > 0.0
        || matches!(outline, Contour::Sides(_)) && (flat || sides > 64.0)
        || more;
    let edge = |x: f64, flat| Bend {
        size: x.min(0.999 * tall),
        flat,
    };
    let bevel = if cap > 0.0 {
        edge(cap, call.word("cap_style") == "flat")
    } else {
        edge(all, false)
    };
    let plain = if corner > 0.0 || cap > 0.0 {
        Bend::default()
    } else {
        edge(all, false)
    };
    let [low, high] = if call.word("cap_end") == "top" {
        [plain, bevel]
    } else {
        [bevel, plain]
    };
    let solid = Pulled {
        at: call.numbers("center"),
        degrees: call.numbers("rotation"),
        outline,
        half: [w / 2.0, h / 2.0],
        tall: tall / 2.0,
        corner: Bend {
            size: size.min(w.min(h) / 2.0),
            flat,
        },
        low,
        high,
        turn: turn.to_radians(),
        block: false,
    };
    made(ShapeKind::Pulled(solid), partly)
}

/// A curved one goes straight from point to point for now.
fn spline(call: &Call) -> Result<Vec<Data>> {
    let points = list(call.word("points"));
    let points: Vec<([f64; 3], f64)> = points
        .iter()
        .filter_map(|p| match p {
            Value::Map(p) => {
                let wide = p.get("radius").and_then(Value::number).unwrap_or(1.0);
                Some((p.get("co")?.numbers()?, wide))
            }
            p => Some((p.numbers()?, 1.0)),
        })
        .collect();
    ensure!(points.len() >= 2, "a spline needs at least 2 points");
    let round = call.on("cyclic") && points.len() > 2;
    let partly =
        call.word("type") != "poly" || call.word("profile") != "circle" || !round && call.word("caps") != "round";
    let all: Vec<_> = points.iter().chain(points.first().filter(|_| round)).collect();
    let far = |a: &([f64; 3], f64), b: &([f64; 3], f64)| (0..3).map(|i| (b.0[i] - a.0[i]).powi(2)).sum::<f64>().sqrt();
    let long = all.windows(2).map(|two| far(two[0], two[1])).sum::<f64>().max(1e-12);
    let (radius, taper, mut gone) = (call.number("radius"), call.number("taper"), 0.0);
    let tube = all.iter().enumerate().map(|(i, (at, wide))| {
        gone += if i > 0 { far(all[i - 1], all[i]) } else { 0.0 };
        (*at, radius * wide * (1.0 + (taper - 1.0) * gone / long))
    });
    let bend = Bend::default();
    let solid = Pulled {
        at: [0.0; 3],
        degrees: [0.0; 3],
        outline: Contour::Tube(tube.collect()),
        half: [0.0; 2],
        tall: 0.0,
        corner: bend,
        low: bend,
        high: bend,
        turn: 0.0,
        block: false,
    };
    made(ShapeKind::Pulled(solid), partly)
}

fn boolean(call: &Call) -> Result<Vec<Data>> {
    let a = call.shape("a")?;
    let b: Vec<Arc<Shape>> = call.shapes("b").cloned().collect();
    let size = call.number("radius");
    let (seam, mut partly) = match call.word("seam") {
        "round" => (Bend { size, flat: false }, false),
        "chamfer" => (Bend { size, flat: true }, false),
        "sharp" => (Bend::default(), false),
        _ => (Bend { size, flat: false }, true),
    };
    let how = match call.word("mode") {
        "union" => Join::Add,
        "subtract" => Join::Cut,
        "intersect" => {
            // shown as the first shape alone
            partly = true;
            return made(
                ShapeKind::Joined {
                    a,
                    b: vec![],
                    how: Join::Add,
                    seam,
                },
                partly,
            );
        }
        other => bail!("there is no way {other} to join shapes"),
    };
    made(ShapeKind::Joined { a, b, how, seam }, partly)
}
