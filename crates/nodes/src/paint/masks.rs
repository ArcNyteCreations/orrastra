// SPDX-License-Identifier: GPL-3.0-or-later
//! Where a layer of paint shows: one number from 0 to 1. A mask is put together with the one before it, and some go by a rule: wear on
//! edges, dirt in corners, dust on top, drips down the sides.

use anyhow::{Result, bail, ensure};
use orrastra_geometry::vector::{cross, unit};
use orrastra_geometry::{Compare, Formula, Math, RowMath, ValueKind};

use super::textures::{Texture, wired};
use super::{Noise, ground, levels, seed, stretched, to_power};
use crate::values::{clamped, mixed, quick};
use crate::{Call, Data, NodeCode};

pub(super) const AO: NodeCode = quick("mask_ao", |call| {
    let open = ground::open();
    ranged(call, if call.on("occluded") { 1.0 - open } else { open })
});
pub(super) const CAVITY: NodeCode = quick("mask_cavity", |call| ranged(call, ground::cavity()));
pub(super) const CAVITY_GRIME: NodeCode = quick("mask_cavity_grime", |call| {
    let high = (1.0 - call.number("amount")).max(0.02);
    put(call, between(&ground::cavity(), [0.0, high], call.number("contrast")))
});
pub(super) const CONSTANT: NodeCode = quick("mask_constant", |call| ranged(call, call.number("value").into()));
pub(super) const CURVATURE: NodeCode = quick("mask_curvature", |call| {
    let c = ground::curvature();
    ranged(
        call,
        match call.word("side") {
            "concave" => (-c).max(0.0),
            "both" => c.abs(),
            "signed" => c * 0.5 + 0.5,
            _ => c.max(0.0),
        },
    )
});
pub(super) const DIRT: NodeCode = quick("mask_dirt", |call| {
    let (amount, spread) = (call.number("amount"), call.number("spread"));
    let low = 0.05 + 0.5 * (1.0 - spread) * (1.0 - amount);
    let closed = between(&(1.0 - ground::open()), [low, 0.35 + 0.6 * (1.0 - amount)], 0.3);
    let cracks = between(&ground::cavity(), [0.0, 1.0 - 0.6 * amount], 0.0);
    put(call, broken_up(call, closed.max(cracks)))
});
pub(super) const DRIPS: NodeCode = quick("mask_drips", drips);
pub(super) const DUST: NodeCode = quick("mask_dust", |call| {
    let amount = call.number("amount");
    let up = faces(call.numbers("direction"), 0.5 + 6.0 * (1.0 - call.number("spread")));
    let up = between(&up, [0.2 * (1.0 - amount), 1.0 - 0.5 * amount], 0.0);
    put(call, broken_up(call, up * between(&ground::open(), [0.2, 0.9], 0.0)))
});
pub(super) const EDGE_WEAR: NodeCode = quick("mask_edge_wear", |call| {
    let sharp = call.number("sharpness");
    let low = 0.05 + 0.5 * (1.0 - call.number("amount"));
    let high = (low + 0.05 + 0.4 * (1.0 - sharp)).min(1.0);
    let edges = between(&ground::curvature().max(0.0), [low, high], sharp);
    put(call, broken_up(call, edges))
});
pub(super) const FACING: NodeCode = quick("mask_facing", |call| {
    ranged(call, faces(call.numbers("direction"), call.number("power")))
});
pub(super) const FACING_SOFT: NodeCode = quick("mask_facing_soft", |call| {
    let power = 0.5 + 8.0 * (1.0 - call.number("spread"));
    put(call, faces(call.numbers("direction"), power))
});
pub(super) const FILTER: NodeCode = quick("mask_filter", filter);
pub(super) const GRADIENT: NodeCode = quick("mask_gradient", |call| {
    put(call, between(&up_along(call), [0.0, 1.0], call.number("fade")))
});
pub(super) const HEIGHT: NodeCode = quick("mask_height", |call| ranged(call, up_along(call)));
pub(super) const NOISE: NodeCode = quick("mask_noise", |call| {
    let rough = call.number("roughness");
    ranged(
        call,
        Noise {
            rough,
            ..Noise::of(call)
        }
        .at(&ground::place()),
    )
});
pub(super) const REGION: NodeCode = quick("mask_region", |call| {
    let from = ground::place() - Formula::vector(call.numbers("center"));
    let far = match call.word("shape") {
        "ball" => from.length() - call.number("radius"),
        _ => {
            let [x, y, z] = (from.abs() - Formula::vector(call.numbers("half"))).picks();
            x.max(y).max(z)
        }
    };
    let soft = call.number("falloff");
    let v = match soft > 1e-6 {
        true => clamped(&(0.5 - far / soft)),
        false => far.is(Compare::LessEqual, 0.0).named(ValueKind::Number),
    };
    ranged(call, v)
});
pub(super) const TEXTURE: NodeCode = quick("mask_texture", |call| {
    let of = wired(call, "texture");
    ranged(call, of.map_or(1.0.into(), |of| Texture::bright(&of)))
});
pub(super) const THICKNESS: NodeCode = quick("mask_thickness", |call| ranged(call, ground::thick()));
pub(super) const THIN: NodeCode = quick("mask_thin", |call| {
    let low = 0.5 * (1.0 - call.number("amount"));
    put(call, 1.0 - between(&ground::thick(), [low, 1.0], 0.0))
});

/// What the mask before it lets through. None where no mask is.
pub(super) fn before(call: &Call) -> Option<Formula> {
    call.wired("mask", ValueKind::Number)
}

/// What lies between two numbers as 0 to 1, its middle steeper by the contrast.
fn between(v: &Formula, [low, high]: [f64; 2], contrast: f64) -> Formula {
    let v = stretched(v, low, high);
    if contrast == 0.0 {
        return v;
    }
    let steep = &v * &v * (3.0 - &v * 2.0);
    mixed(&v, &steep, &contrast.into())
}

/// A mask with a range of its own to set.
fn ranged(call: &Call, v: Formula) -> Result<Vec<Data>> {
    let range = [call.number("lo"), call.number("hi")];
    put(call, between(&v, range, call.number("contrast")))
}

/// Together with the mask before it, as the node says.
fn put(call: &Call, v: Formula) -> Result<Vec<Data>> {
    let before = before(call);
    if !call.on("enabled") {
        return Ok(vec![before.map_or(Data::Nothing, Data::Value)]);
    }
    let v = if call.on("invert") { 1.0 - v } else { v };
    let v = v * call.number("strength");
    let made = match before {
        None => v,
        Some(m) => match call.word("op") {
            "add" => (m + v).min(1.0),
            "subtract" => (m - v).max(0.0),
            "max" => m.max(v),
            "min" => m.min(v),
            "replace" => v,
            _ => m * v,
        },
    };
    made.check()?;
    Ok(vec![Data::Value(made)])
}

/// With pieces missing, by chance.
fn broken_up(call: &Call, v: Formula) -> Formula {
    let much = call.number("breakup");
    if much == 0.0 {
        return v;
    }
    let noise = Noise {
        size: call.number("scale"),
        octaves: 4,
        rough: 0.55,
        seed: seed(call),
    };
    let low = 0.5 - 0.5 * much;
    let high = (low + 0.35 + 0.3 * (1.0 - much)).min(1.0);
    v * between(&noise.at(&ground::place()), [low, high], 0.6 * much)
}

/// How squarely the surface faces a way.
fn faces(way: [f64; 3], power: f64) -> Formula {
    let way = Formula::vector(unit(way, [0.0; 3]));
    to_power(&clamped(&ground::facing().dot(&way)), power)
}

/// 0 to 1 from one height to another.
fn up_along(call: &Call) -> Formula {
    let axis = unit(call.numbers("axis"), [0.0; 3]);
    let [low, high] = match call.on("auto") {
        true => ground::ends(axis),
        false => ["start", "end"].map(|id| call.number(id).into()),
    };
    let wide = &high - &low;
    let wide = wide.abs().is(Compare::Greater, 1e-9).choose(&wide, &1e-9.into());
    clamped(&((ground::place().dot(&Formula::vector(axis)) - low) / wide))
}

fn drips(call: &Call) -> Result<Vec<Data>> {
    let down = unit(call.numbers("direction"), [0.0; 3]);
    // the axis that lies most across
    let least = (0..3).min_by(|a, b| down[*a].abs().total_cmp(&down[*b].abs()));
    let axis = std::array::from_fn(|k| f64::from(u8::from(Some(k) == least)));
    let first = unit(cross(down, axis), [0.0; 3]);
    let ways = [first, cross(down, first), down].map(Formula::vector);
    let (place, n) = (ground::place(), ground::facing());
    let at = Formula::join(ways.each_ref().map(|way| place.dot(way)));
    let wall = ways.each_ref().map(|way| n.dot(way));
    // one without a length is none, and its end would be anywhere
    let settings = ["amount", "wander", "length", "width"].map(|id| Formula::number(call.number(id).max(1e-6)));
    let mut from: Vec<&Formula> = settings.iter().collect();
    from.extend([&at, &wall[0], &wall[1]]);
    let runs = Formula::rows(RowMath::Drips(seed(call)), &from, ValueKind::Number);
    // only where something could run down
    let steep = (1.0 - &wall[2] * &wall[2]).max(0.0).math(Math::Root);
    put(call, runs * clamped(&((steep - 0.3) / 0.4)))
}

fn filter(call: &Call) -> Result<Vec<Data>> {
    let before = before(call);
    if !call.on("enabled") {
        return Ok(vec![before.map_or(Data::Nothing, Data::Value)]);
    }
    let v = before.unwrap_or_else(|| 1.0.into());
    let made = match call.word("filter") {
        "levels" => clamped(&levels(call, &v)),
        "warp" => ground::moved(std::slice::from_ref(&v), &push(call)).remove(0),
        other => return no_neighbors(other),
    };
    let made = stretched(&made, call.number("lo"), call.number("hi"));
    let made = if call.on("invert") { 1.0 - made } else { made };
    let made = mixed(&v, &made, &call.number("strength").into());
    made.check()?;
    short_enough(std::slice::from_ref(&made))?;
    Ok(vec![Data::Value(made)])
}

/// Each Warp reads what is before it once more, so a few in a row are twice as long each time.
pub(super) fn short_enough(all: &[Formula]) -> Result<()> {
    const MOST: usize = 100_000;
    ensure!(
        Formula::long(all) <= MOST,
        "Too many Warps lie over each other to be worked out. Take one out"
    );
    Ok(())
}

/// How far the filter Warp pushes along the surface, by chance.
pub(super) fn push(call: &Call) -> Formula {
    ground::along(&(Noise::of(call).push() * call.number("push")))
}

pub(super) fn no_neighbors<T>(filter: &str) -> Result<T> {
    let name = if filter == "blur" { "Blur" } else { "Sharpen" };
    bail!(
        "{name} needs the paint around each place, which can't be read yet. Use Levels or Warp, or switch the filter off"
    )
}
