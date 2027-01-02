// SPDX-License-Identifier: GPL-3.0-or-later
//! Nodes that make shapes. Most only add their step and work nothing out.

mod arcs;
mod beneath;
mod between;
pub(crate) mod bridge;
pub(crate) mod cage;
mod curves;
pub(crate) mod cut;
mod deforms;
mod edges;
pub(crate) mod extrude;
mod filter;
mod flat;
pub(crate) mod hanging;
mod hardware;
mod hull;
mod interior;
mod kit;
mod loft;
pub(crate) mod meshes;
pub(crate) mod move_faces;
pub(crate) mod outline;
mod parts;
mod path;
pub(crate) mod pattern;
mod plates;
pub(crate) mod sculpt;
pub(crate) mod sections;
mod sizes;
pub(crate) mod text;
pub(crate) mod to_mesh;
mod wire;

use std::collections::HashSet;
use std::sync::Arc;

use anyhow::{Context, Result, bail, ensure};
use orrastra_field::nurbs::Surface;
use orrastra_field::{
    Bend, Change, Contour, Ends, Gauge, Lean, Material, Operation, Pattern, Pulled, Relief, Seam, SeamKind, Shape,
    ShapeKind, Spot, Stand, add, dot, long as length, scale, sub,
};
use orrastra_geometry::Bench;
use orrastra_scene::{Matrix, Value, flipped, lengths, stretched, volume};

use crate::{Call, Data, NodeCode, Reads, Sort};

type P3 = [f64; 3];

const ZERO: P3 = [0.0; 3];
/// One node makes no more copies than this. Several after each other make as many as you like.
const COPIES: f64 = 256.0;

const fn quick(of: &'static str, work: fn(&Call) -> Result<Vec<Data>>) -> NodeCode {
    NodeCode {
        of,
        version: 2,
        reads: &[Reads::Id],
        sort: Sort::Quick,
        work,
    }
}

/// One that has to look at all of what comes in to know what to do.
const fn long(of: &'static str, work: fn(&Call) -> Result<Vec<Data>>) -> NodeCode {
    NodeCode {
        sort: Sort::Rows,
        ..quick(of, work)
    }
}

/// One that makes points and faces.
const fn rows(of: &'static str, work: fn(&Call) -> Result<Vec<Data>>) -> NodeCode {
    NodeCode {
        of,
        version: 1,
        reads: &[],
        sort: Sort::Rows,
        work,
    }
}

fn points_need(call: &Call) -> Result<u64> {
    Ok(call.geometries("geometry").next().map_or(0, |g| g.held_needs(16)))
}

pub(crate) const CODES: &[NodeCode] = &[
    NodeCode {
        version: 1,
        reads: &[Reads::Id, Reads::Objects],
        ..quick("object_shape", of_objects)
    },
    rows("curve_quad", meshes::four),
    rows("curve_shape", meshes::curve),
    NodeCode {
        version: 10,
        ..quick("cut", cut::cut)
    },
    NodeCode {
        version: 4,
        ..quick("hardware", hardware::hardware)
    },
    quick("kit_piece", kit::piece),
    NodeCode {
        version: 6,
        ..quick("extrude_faces", extrude::extrude)
    },
    NodeCode {
        version: 1,
        ..quick("bridge_faces", bridge::bridge)
    },
    NodeCode {
        version: 6,
        ..quick("move_faces", move_faces::moved)
    },
    NodeCode {
        version: 2,
        ..quick("pattern", pattern::pattern)
    },
    NodeCode {
        reads: &[Reads::Id],
        sort: Sort::Whole(to_mesh::needs),
        version: 9,
        ..rows("field_to_mesh", to_mesh::to_mesh)
    },
    rows("shape_bounds", meshes::around),
    NodeCode {
        sort: Sort::Whole(points_need),
        ..rows("shape_hull", meshes::wrap)
    },
    rows("sphere_mesh", meshes::ball),
    rows("text_along_curve", text::along),
    NodeCode {
        version: 2,
        reads: &[
            Reads::File("font"),
            Reads::File("bold_font"),
            Reads::File("italic_font"),
            Reads::File("both_font"),
        ],
        ..rows("text_shape", text::shape)
    },
    quick("cage", cage::cage),
    NodeCode {
        version: 2,
        reads: &[Reads::Id, Reads::TimeUnless0("wind"), Reads::Places(hanging::HELD)],
        ..long("hanging_cable", hanging::cable)
    },
    NodeCode {
        version: 1,
        reads: &[Reads::Id, Reads::Not("shader")],
        ..quick("field_look", look)
    },
    long("flow", sections::sections),
    quick("loft", loft::loft),
    quick("field_array", array),
    quick("field_boolean", boolean),
    quick("field_box", |call| {
        let [x, y, z] = call.numbers("size").map(|s: f64| s / 2.0);
        let size = call.number("corner_radius").min(x).min(y).min(z);
        let flat = call.word("corner_style") == "flat";
        pulled(call, Contour::Box, [x, y], z, Bend { size, flat })
    }),
    quick("field_capsule", |call| {
        let size = call.number("radius");
        let tall = call.number("length") / 2.0 + size;
        pulled(call, Contour::Circle, [size, size], tall, Bend { size, flat: false })
    }),
    quick("field_cone", |call| {
        let [bottom, top, height] = ["bottom_radius", "top_radius", "height"].map(|id| call.number(id));
        made(
            call,
            ShapeKind::Cone {
                at: middle(call),
                degrees: call.numbers("rotation"),
                off: call.numbers("off"),
                size: [bottom, top, height / 2.0],
            },
        )
    }),
    NodeCode {
        sort: Sort::Whole(|call| Ok(200 * call.geometry("points")?.points.many())),
        ..quick("field_copy_to_points", curves::copy_to_points)
    },
    NodeCode {
        sort: Sort::Whole(curves::lines_need),
        version: 3,
        ..quick("field_curve", curves::tube)
    },
    quick("field_curve_deform", deforms::along_curve),
    quick("field_cylinder", |call| {
        let (r, tall) = (call.number("radius"), call.number("height") / 2.0);
        let size = call.number("edge_radius").min(r).min(tall);
        let flat = call.word("edge_style") == "flat";
        pulled(call, Contour::Circle, [r, r], tall, Bend { size, flat })
    }),
    quick("field_displace", |call| {
        let relief = match call.word("pattern") {
            "ripples" => Relief::Ripples,
            "bumps" => Relief::Bumps,
            _ => Relief::Knurl,
        };
        let (depth, scale) = (call.number("amplitude"), call.number("scale"));
        change(call, Change::Relief { relief, depth, scale })
    }),
    NodeCode {
        version: 5,
        ..quick("field_edge_bevel", edges::bevels)
    },
    NodeCode {
        sort: Sort::Whole(filter::needs),
        version: 11,
        ..quick("field_filter", filter::filter)
    },
    quick("field_half_space", |call| {
        let (normal, offset) = ([0.0, 0.0, 1.0], call.number("offset"));
        there(call, ShapeKind::HalfSpace { normal, offset })
    }),
    quick("field_lattice", |call| {
        let pattern = match call.word("pattern") {
            "schwarz_p" => Pattern::SchwarzP,
            "cubic" => Pattern::Cubic,
            _ => Pattern::Gyroid,
        };
        let (cell, thickness) = (call.number("cell"), call.number("thickness"));
        there(
            call,
            ShapeKind::Lattice {
                pattern,
                cell,
                thickness,
            },
        )
    }),
    long("field_inside", interior::interior),
    long("field_lattice_deform", deforms::cage),
    quick("field_material", material),
    NodeCode {
        version: 3,
        ..quick("field_mirror", mirror)
    },
    NodeCode {
        sort: Sort::Whole(between::needs),
        ..quick("field_morph", between::morph)
    },
    quick("field_nurbs_surface", surface),
    NodeCode {
        version: 3,
        ..quick("field_offset", |call| {
            change(call, Change::Offset(call.number("amount")))
        })
    },
    quick("field_outline", outline::outline),
    NodeCode {
        version: 3,
        ..quick("field_paint", |call| {
            let shape = call.shape("field")?;
            if call.all("layers").next().is_none() {
                return Ok(vec![Data::Field(shape)]);
            }
            // paint is not on shapes yet: it goes on without, marked as not all there
            let bare = ShapeKind::Placed(Spot::new([0.0; 3], [0.0; 3], 1.0), shape);
            Ok(vec![Data::Field(Shape::partly(bare, call.id()))])
        })
    },
    NodeCode {
        version: 3,
        ..long("field_parts", parts::parts)
    },
    NodeCode {
        sort: Sort::Whole(curves::lines_need),
        ..quick("field_profile", curves::profile)
    },
    quick("field_radial", radial),
    NodeCode {
        version: 3,
        ..quick("field_shell", |call| {
            change(call, Change::Shell(call.number("thickness")))
        })
    },
    quick("field_uncut", |call| change(call, Change::Coat)),
    NodeCode {
        version: 3,
        ..quick("field_shrinkwrap", |call| {
            let (of, onto) = (call.shape("field")?, call.shape("target")?);
            let thick = call.number("thickness");
            let out = changed(call, onto, Change::Offset(call.number("offset") + thick / 2.0));
            let skin = changed(call, out, Change::Shell(thick));
            joined(call, Operation::Intersect, skin, vec![of])
        })
    },
    long("field_simple_deform", deforms::simple),
    quick("field_sphere", |call| {
        let size = call.number("radius");
        pulled(call, Contour::Circle, [size, size], size, Bend { size, flat: false })
    }),
    NodeCode {
        version: 3,
        ..quick("field_spline", curves::spline)
    },
    NodeCode {
        reads: &[Reads::Id, Reads::File("image")],
        ..long("field_texture_displace", deforms::texture)
    },
    quick("field_torus", |call| {
        made(
            call,
            ShapeKind::Torus {
                at: call.numbers("center"),
                degrees: call.numbers("rotation"),
                size: ["major_radius", "minor_radius"].map(|id| call.number(id)),
            },
        )
    }),
    quick("field_stretch", |call| {
        let [at, degrees, scale, shear] = ["translate", "rotate", "scale", "shear"].map(|id| call.numbers::<3>(id));
        ensure!(scale.iter().all(|x| *x != 0.0), "A scale of zero makes it flat");
        let [x, y, z] = flipped(&stretched(degrees, scale, shear));
        change(call, Change::Matrix([x, y, z, at]))
    }),
    quick("field_transform", |call| {
        let (degrees, size) = (call.numbers("rotate"), call.number("scale"));
        let at = about(call.numbers("pivot"), degrees, size, call.numbers("translate"));
        made(
            call,
            ShapeKind::Placed(Spot::new(at, degrees, size), call.shape("field")?),
        )
    }),
    quick("field_wave", deforms::wave),
    NodeCode {
        sort: Sort::Whole(sculpt::needs),
        version: 3,
        ..quick("sculpt_layer", sculpt::layer)
    },
];

/// Where a step looks at the shape it is laid on: along lines out of a face and into it, inside of these rectangles on it, and how far
/// the shape goes in all. With the same of both, what it adds is the same.
#[derive(PartialEq)]
pub(crate) struct Footprint {
    /// The face it hangs on, if any, and the place its rectangles are counted from, by their lowest and highest corners.
    face: Option<Stand>,
    there: Spot,
    within: Vec<[[f64; 2]; 2]>,
}

impl Footprint {
    /// Whether it looks at anything in this box.
    pub fn meets(&self, [low, high]: [[f64; 3]; 2]) -> bool {
        let middle = scale(add(low, high), 0.5);
        let half = scale(sub(high, low), 0.5);
        let side = |k: usize| {
            let (axis, size) = (self.there.axes[k], self.there.size);
            let at = dot(sub(middle, self.there.at), axis);
            let far = (0..3).map(|i| half[i] * axis[i].abs()).sum::<f64>();
            [(at - far) / size, (at + far) / size]
        };
        let sides = [side(0), side(1)];
        // a box that goes on forever has no middle, and then it meets all
        let apart = |r: &[[f64; 2]; 2]| (0..2).any(|k| sides[k][0] > r[1][k] || sides[k][1] < r[0][k]);
        !self.within.iter().all(apart)
    }
}

/// None for a step that looks at more than that.
pub(crate) fn footprint(call: &Call) -> Option<Footprint> {
    match &*call.kind.id {
        "cut" => cut::footprint(call),
        "hardware" => hardware::footprint(call),
        _ => None,
    }
}

fn shape(call: &Call, kind: ShapeKind) -> Arc<Shape> {
    Shape::new(kind, call.id())
}

/// Does pieces as [`orrastra_jobs::Job::share`] does, where nobody knows before how much comes of them: looks at some of them first, asks
/// for the memory that all will need, `heavy` bytes for each, and sees while it works that it was enough.
fn weighed<T: Send + 'static>(
    bench: &Bench,
    count: usize,
    heavy: impl Fn(&T) -> usize,
    piece: impl Fn(usize) -> Result<T> + Send + Sync + 'static,
) -> Result<Vec<T>> {
    const LOOKS: usize = 512;
    const PARTS: usize = 4;
    // spread without a rhythm, or a shape that repeats could show the same side to every look
    let spread = |i: usize| (i as f64 * 0.618_033_988_749_895).fract();
    let looks: HashSet<usize> = (0..LOOKS).map(|i| (spread(i) * count as f64) as usize).collect();
    let (first, rest): (Vec<_>, Vec<_>) = (0..count).partition(|i| looks.contains(i));
    let piece = Arc::new(piece);
    let mut all: Vec<Option<T>> = (0..count).map(|_| None).collect();
    let (mut done, mut held) = (first.len(), 0);
    for some in [&first[..]]
        .into_iter()
        .chain(rest.chunks(rest.len().div_ceil(PARTS).max(1)))
    {
        let some: Arc<[usize]> = some.into();
        let (piece, of) = (piece.clone(), some.clone());
        for (i, made) in some.iter().zip(bench.job.share(some.len(), move |k| piece(of[k]))?) {
            held += heavy(&made);
            all[*i] = Some(made);
        }
        // a few looks can be off by some
        let guess = std::mem::take(&mut done) as f64 / count.max(1) as f64;
        let all = if guess > 0.0 { 0.6 * held as f64 / guess } else { 0.0 };
        if held > 0 {
            bench.needs((held as u64).max(all as u64))?;
        }
    }
    Ok(all.into_iter().flatten().collect())
}

fn made(call: &Call, kind: ShapeKind) -> Result<Vec<Data>> {
    Ok(vec![Data::Field(shape(call, kind))])
}

/// Put where the node's location and rotation say.
fn there(call: &Call, kind: ShapeKind) -> Result<Vec<Data>> {
    let (at, degrees) = (call.numbers("center"), call.numbers("rotation"));
    match (at, degrees) {
        (ZERO, ZERO) => made(call, kind),
        _ => made(call, ShapeKind::Placed(Spot::new(at, degrees, 1.0), shape(call, kind))),
    }
}

fn changed(call: &Call, of: Arc<Shape>, change: Change) -> Arc<Shape> {
    let of = match change {
        Change::Offset(by) if by > 0.0 => of.with_mouths(by),
        Change::Shell(thick) => of.with_mouths(0.5 * thick),
        _ => of,
    };
    shape(call, ShapeKind::Changed { of, change })
}

fn change(call: &Call, change: Change) -> Result<Vec<Data>> {
    Ok(vec![Data::Field(changed(call, call.shape("field")?, change))])
}

fn joined(call: &Call, how: Operation, a: Arc<Shape>, b: Vec<Arc<Shape>>) -> Result<Vec<Data>> {
    let seam = Seam::SHARP;
    made(call, ShapeKind::Joined { a, b, how, seam })
}

/// All of them as one shape.
fn all(call: &Call, mut shapes: Vec<Arc<Shape>>) -> Result<Vec<Data>> {
    let first = shapes.remove(0);
    joined(call, Operation::Union, first, shapes)
}

/// A solid with the same bend at all of its edges.
fn pulled(call: &Call, outline: Contour, half: [f64; 2], tall: f64, bend: Bend) -> Result<Vec<Data>> {
    let block = matches!(outline, Contour::Box) && bend.flat;
    let solid = Pulled {
        at: middle(call),
        degrees: call.numbers("rotation"),
        off: off(call),
        ends: if block { Ends::Block } else { Ends::Edged },
        ..straight(outline, half, tall, bend)
    };
    made(call, ShapeKind::Pulled(solid))
}

/// How far the middle of a solid is from its own axes. One that is the same all around stays in the middle of them.
fn off(call: &Call) -> P3 {
    let has = call.kind.setting("off").is_some();
    if has { call.numbers("off") } else { ZERO }
}

/// Where the middle of a solid is: its own axes stand at its center, and a side that was pulled moved the middle away from them.
fn middle(call: &Call) -> P3 {
    let (at, off): (P3, P3) = (call.numbers("center"), off(call));
    match off {
        ZERO => at,
        _ => Spot::new(at, call.numbers("rotation"), 1.0).outside(off),
    }
}

/// In the middle of everything.
fn straight(outline: Contour, half: [f64; 2], tall: f64, bend: Bend) -> Pulled {
    Pulled {
        at: ZERO,
        degrees: ZERO,
        off: ZERO,
        outline,
        half,
        tall,
        corner: bend,
        low: bend,
        high: bend,
        turn: 0.0,
        lean: Lean::default(),
        ends: Ends::Edged,
        wall: 0.0,
        names: vec![],
        points: vec![],
        along: 2,
    }
}

/// The number of the axis a setting names.
fn axis(call: &Call, id: &str) -> usize {
    match call.word(id) {
        "x" => 0,
        "y" => 1,
        _ => 2,
    }
}

/// What a text setting holds that is a list written out.
fn list(text: &str) -> Result<Vec<Value>> {
    if text.trim().is_empty() {
        return Ok(vec![]);
    }
    let all = Value::read(text).context("The list in its settings can't be read")?;
    Ok(all
        .list()
        .context("Its settings need a list, in square brackets")?
        .to_vec())
}

/// Where something moves to when it is turned and scaled about `pivot` and then moved by `by`.
fn about(pivot: P3, degrees: P3, size: f64, by: P3) -> P3 {
    let turned = Spot::new(ZERO, degrees, size).outside(pivot);
    std::array::from_fn(|i| by[i] + pivot[i] - turned[i])
}

fn boolean(call: &Call) -> Result<Vec<Data>> {
    let mut b: Vec<Arc<Shape>> = call.shapes("b").cloned().collect();
    let a = match call.is_gone("a") {
        false => call.shape("a")?,
        // joined with others it leaves these, and of nothing nothing is left
        true if call.word("mode") == "union" && !b.is_empty() => b.remove(0),
        true => return Ok(vec![Data::Nothing]),
    };
    if b.is_empty() {
        return Ok(vec![Data::Field(a)]);
    }
    let size = call.number("radius");
    let kind = match call.word("seam") {
        _ if size <= 0.0 => SeamKind::Sharp,
        "sharp" => SeamKind::Sharp,
        "round" => SeamKind::Round,
        "chamfer" => SeamKind::Chamfer,
        "smooth" => SeamKind::Smooth,
        "columns" => SeamKind::Columns,
        "stairs" => SeamKind::Stairs,
        "pipe" => SeamKind::Pipe,
        "engrave" => SeamKind::Engrave,
        "groove" => SeamKind::Groove,
        "tongue" => SeamKind::Tongue,
        other => bail!("There is no blend type {other}"),
    };
    let how = match call.word("mode") {
        "union" => Operation::Union,
        "subtract" => Operation::Subtract,
        "intersect" => Operation::Intersect,
        other => bail!("There is no way {other} to join shapes"),
    };
    let seam = match kind {
        SeamKind::Sharp => Seam::SHARP,
        _ => Seam {
            kind,
            size,
            steps: call.number("steps") as u32,
        },
    };
    made(call, ShapeKind::Joined { a, b, how, seam })
}

/// All the objects it reads as one shape, each where it stands.
fn of_objects(call: &Call) -> Result<Vec<Data>> {
    let one = |(place, of): (&Matrix, &Arc<Shape>)| {
        let long = lengths(&place.turn);
        let [x, y, z] = flipped(&place.turn);
        let (size, of) = (long[0], of.clone());
        let even = long.iter().all(|l| (l / size - 1.0).abs() < 1e-9);
        let square = [(x, y), (y, z), (z, x)]
            .iter()
            .all(|(a, b)| dot(*a, *b).abs() < 1e-9 * size * size);
        // one that is only turned and sized keeps its faces and distances as they are
        match even && square && volume(&place.turn) > 0.0 {
            true => {
                let axes = [x, y, z].map(|a| scale(a, 1.0 / size));
                shape(
                    call,
                    ShapeKind::Placed(
                        Spot {
                            at: place.at,
                            size,
                            axes,
                        },
                        of,
                    ),
                )
            }
            false => changed(call, of, Change::Matrix([x, y, z, place.at])),
        }
    };
    let all_of_them: Vec<Arc<Shape>> = call.placed().map(one).collect();
    match all_of_them.len() {
        0 => Ok(vec![Data::Nothing]), // whoever cuts with it goes on without
        1 => Ok(vec![Data::Field(all_of_them[0].clone())]),
        _ => all(call, all_of_them),
    }
}

fn array(call: &Call) -> Result<Vec<Data>> {
    let step: P3 = call.numbers("step");
    let mut count = call.number("count");
    if call.word("fit") == "length" {
        let by = step.iter().map(|x| x * x).sum::<f64>().sqrt();
        ensure!(
            by > 0.0,
            "An offset of 0 fits any number of copies in a length: give it an offset"
        );
        count = (call.number("length") / by + 1e-6).floor() + 1.0;
        ensure!(
            count <= COPIES,
            "{count} copies fit in that length, {COPIES} is the most: make the offset bigger"
        );
    }
    let count = count as u32;
    change(call, Change::Array { count, step })
}

/// Something done about the origin, done about another place with other axes.
fn framed(call: &Call, axes: [P3; 3], at: P3, change: Change) -> Result<Vec<Data>> {
    let of = call.shape("field")?;
    if axes == orrastra_field::turned(ZERO) && at == ZERO {
        return Ok(vec![Data::Field(changed(call, of, change))]);
    }
    let there = Spot { at, size: 1.0, axes };
    let back = Spot {
        at: there.inside(ZERO),
        size: 1.0,
        axes: std::array::from_fn(|i| std::array::from_fn(|k| axes[k][i])),
    };
    let of = shape(call, ShapeKind::Placed(back, of));
    made(call, ShapeKind::Placed(there, changed(call, of, change)))
}

fn mirror(call: &Call) -> Result<Vec<Data>> {
    let of = call.shape("field")?;
    let on = match call.on("stays") {
        true => None,
        false => cut::face(call, &of, "on")?,
    };
    let Spot { mut at, mut axes, .. } = cut::place(call, on.as_ref().map(|(anchor, now)| (anchor, now)));
    if let Some(other) = call.shapes("across").next() {
        let [low, high] = Gauge::new(other).bounds();
        at = std::array::from_fn(|i| at[i] + 0.5 * (low[i] + high[i]));
    }
    let axis = axis(call, "axis");
    if call.on("flip") {
        // half a turn about an axis in the plane
        for k in (0..3).filter(|k| *k != (axis + 1) % 3) {
            axes[k] = axes[k].map(|x| -x);
        }
    }
    at = overlapping(&of, at, axes[axis]);
    if !call.on("whole") {
        return framed(call, axes, at, Change::Mirror(axis));
    }
    let image = reflection(call, of.clone(), at, axes[axis], 1);
    let size = call.number("blend");
    let kind = if size > 0.0 { SeamKind::Round } else { SeamKind::Sharp };
    let seam = Seam { kind, size, steps: 0 };
    let (a, b, how) = (of, vec![image], Operation::Union);
    Ok(vec![Data::Field(shape(call, ShapeKind::Joined { a, b, how, seam }))])
}

/// The image of a shape across a plane. Its faces are those of copy `number` of this step.
pub(super) fn reflection(call: &Call, of: Arc<Shape>, at: P3, out: P3, number: i64) -> Arc<Shape> {
    let turns = std::array::from_fn(|k| std::array::from_fn(|i| f64::from(u8::from(i == k)) - 2.0 * out[i] * out[k]));
    let [x, y, z] = turns;
    let image = changed(call, of, Change::Matrix([x, y, z, scale(out, 2.0 * dot(at, out))]));
    changed(call, image, Change::Copies(vec![(number, Spot::HERE)]))
}

/// Where a part only comes up to the plane, the two halves would touch without being one: a line to be seen, and edges there to bevel.
/// So the plane lies a little inside of the part, a millionth of its size.
fn overlapping(of: &Arc<Shape>, at: P3, out: P3) -> P3 {
    const LITTLE: f64 = 1e-6;
    let mut of = of;
    // what is cut out makes it no larger, and there can be hundreds of cuts
    while let ShapeKind::Joined { a, how, .. } = &of.kind
        && *how == Operation::Subtract
    {
        of = a;
    }
    let [low, high] = Gauge::new(of).size();
    let size = length(sub(high, low));
    if !size.is_finite() {
        return at;
    }
    let ends = (0..8).map(|i| {
        let p: P3 = std::array::from_fn(|k| if i >> k & 1 == 0 { low[k] } else { high[k] });
        dot(sub(p, at), out)
    });
    let [near, far] = ends.fold([f64::MAX, f64::MIN], |[a, b], x| [a.min(x), b.max(x)]);
    let by = LITTLE * size;
    match near.abs() < by && far > by {
        true => add(at, scale(out, near + by)),
        false => at,
    }
}

fn radial(call: &Call) -> Result<Vec<Data>> {
    let (mut count, axis, whole) = (call.number("count"), axis(call, "axis"), call.number("angle"));
    let center: P3 = call.numbers("center");
    let ring = whole.abs() >= 360.0;
    let mut by = call.number("spacing");
    if by > 0.0 {
        let closes = ring && whole.abs() % by < 1e-6;
        count = (whole.abs() / by + 1e-6).floor() + if closes { 0.0 } else { 1.0 };
        ensure!(
            count <= COPIES,
            "{count} copies fit in that angle, {COPIES} is the most: make the spacing bigger"
        );
        by = by.copysign(whole);
    } else {
        by = if ring {
            whole / count
        } else {
            whole / (count - 1.0).max(1.0)
        };
    }
    if ring && (count * by - whole).abs() < 1e-9 {
        let count = count as u32;
        return framed(
            call,
            orrastra_field::turned(ZERO),
            center,
            Change::Radial { count, axis },
        );
    }
    let of = call.shape("field")?;
    let copies = (0..count as u32).map(|i| {
        let mut degrees = ZERO;
        degrees[axis] = f64::from(i) * by;
        let spot = Spot::new(about(center, degrees, 1.0, ZERO), degrees, 1.0);
        shape(call, ShapeKind::Placed(spot, of.clone()))
    });
    all(call, copies.collect())
}

fn surface(call: &Call) -> Result<Vec<Data>> {
    let [width, depth, radius, minor] = ["width", "depth", "radius", "minor"].map(|id| call.number(id));
    let mut surface = match call.word("shape") {
        "tube" => Surface::tube(radius, depth),
        "sphere" => Surface::sphere(radius),
        "torus" => Surface::torus(radius, minor),
        "custom" => net(call.word("net"))?,
        _ => Surface::sheet(
            [width, depth],
            ["rows", "columns"].map(|id| call.number(id).max(2.0) as usize),
        ),
    };
    surface.thickness = call.number("thickness");
    surface.solid = surface.thickness <= 0.0;
    ensure!(
        !surface.solid || surface.closes(),
        "This surface has open edges, so it needs a thickness above 0"
    );
    there(call, ShapeKind::Surface(surface))
}

/// The points of a surface as Curve mode wrote them down.
fn net(text: &str) -> Result<Surface> {
    let Ok(Value::Map(all)) = Value::read(text) else {
        bail!("A custom surface needs its points: pick another shape and edit that one");
    };
    let whole = |id: &str| all.get(id).and_then(Value::number).map(|x| x as usize);
    let knots = |id: &str| -> Option<Vec<f64>> { all.get(id)?.list()?.iter().map(Value::number).collect() };
    let points = || -> Option<Vec<[f64; 4]>> { all.get("points")?.list()?.iter().map(Value::numbers).collect() };
    let read = || {
        Some(Surface {
            points: points()?,
            many: [whole("nu")?, whole("nv")?],
            order: [whole("order_u")?, whole("order_v")?],
            knots: [knots("knots_u")?, knots("knots_v")?],
            thickness: 0.0,
            solid: false,
        })
    };
    let surface = read().context("The points of this surface can't be read")?;
    surface.check()?;
    Ok(surface)
}

fn material(call: &Call) -> Result<Vec<Data>> {
    let thickness = (call.word("form") == "shell").then(|| call.number("thickness"));
    ensure!(thickness != Some(0.0), "A thin wall needs a thickness above 0");
    let material = Material {
        by: call.id().clone(),
        name: call.word("material").into(),
        thickness,
        grain: call.numbers("grain"),
        bar: None,
    };
    change(call, Change::Material(material.into()))
}

/// Says that it is made of what is wired into the shader of this step. The view finds that by the step's own id.
fn look(call: &Call) -> Result<Vec<Data>> {
    let material = Material {
        by: call.id().clone(),
        name: call.id().to_string(),
        thickness: None,
        grain: ZERO,
        bar: None,
    };
    change(call, Change::Material(material.into()))
}
