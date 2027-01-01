// SPDX-License-Identifier: GPL-3.0-or-later
//! Energy Surface: a see-through skin of light with a pattern that moves, for shields, beams, screens and shock waves.

use anyhow::Result;
use orrastra_geometry::{Compare, Formula, Fractal, Geometry, Math, MathTwo, Rays, RowMath, ValueKind};

use super::drawn::sent;
use super::{Shader, normal, number, own, own_normal, view};
use crate::values::{clamped, color, mixed};
use crate::{Call, Data, NodeCode, Reads, Sort};

pub(crate) const CODES: &[NodeCode] = &[NodeCode {
    of: "energy_surface",
    version: 1,
    reads: &[Reads::TimeUnless0("flow"), Reads::TimeUnless0("change")],
    sort: Sort::Whole(|call| {
        let hits = call.geometries("hits").next();
        Ok(hits.map_or(0, |hits| 32 * hits.points.many()))
    }),
    work: energy,
}];

/// So many rings at once, the newest ones. Each is a piece of the formula that every ray works out.
const HITS_MOST: usize = 32;

fn exp(f: Formula) -> Formula {
    f.math(Math::Exponent)
}

fn power(f: &Formula, to: &Formula) -> Formula {
    clamped(f).with(MathTwo::Power, to)
}

/// A number from 0 to 1 that changes softly from place to place, or three. Plain noise stays near its middle, this one uses it all.
fn noise(at: &Formula, kind: ValueKind) -> Formula {
    let one = Formula::number(1.0);
    let zero = Formula::number(0.0);
    let from = [&zero, &zero, &one, &zero, &one, &zero, at];
    let how = match kind {
        ValueKind::Color => RowMath::NoiseColor(Fractal::Fbm, true),
        _ => RowMath::Noise(Fractal::Fbm, true),
    };
    clamped(&((Formula::rows(how, &from, kind) - 0.5) * 1.6 + 0.5))
}

/// Where a pattern is read: a place, the moment, and another part of the noise for another seed.
struct Where {
    at: Formula,
    moment: f64,
}

impl Where {
    /// Larger numbers are finer. What stands still has no fourth number, which costs less.
    fn by(&self, scale: f64, pace: f64) -> Formula {
        let at = &self.at * scale;
        match self.moment {
            0.0 => at.sized(3),
            moment => Formula::together(&[at.sized(3), Formula::number(moment * pace)]),
        }
    }
}

/// Bright threads that wind through each other.
fn plasma(at: &Where, sharp: &Formula) -> Formula {
    let bent = (noise(&at.by(0.7, 1.0), ValueKind::Color) - 0.5) * 1.6;
    let at = Where {
        at: &at.at + bent,
        moment: at.moment,
    };
    let (mut sum, mut all, mut much, mut scale) = (Formula::number(0.0), 0.0, 1.0, 1.0);
    for k in 0..4 {
        let ridge = 1.0 - (2.0 * noise(&at.by(scale, 1.0 + 0.5 * f64::from(k)), ValueKind::Number) - 1.0).abs();
        sum = sum + much * power(&ridge, &(1.0 + sharp));
        (all, much, scale) = (all + much, much * 0.5, scale * 2.07);
    }
    clamped(&(sum * (1.6 / all)))
}

/// A net of cracks.
fn cells(at: &Where, sharp: &Formula) -> Formula {
    let [none, one, two] = [0.0, 1.0, 2.0].map(Formula::number);
    let from = [&none, &none, &two, &one, &at.by(1.0, 0.25)];
    let far = Formula::rows(RowMath::VoronoiEdge(false), &from, ValueKind::Number);
    power(&(1.0 - 2.0 * far), &(2.0 * sharp))
}

/// How far out of the middle of its hexagon a place is, 0 to 1.
fn hexagon([x, y]: [&Formula; 2]) -> Formula {
    let (wide, high) = (1.0, 3f64.sqrt());
    let from_middle = |by: f64| {
        let off = |f: &Formula, size: f64| (f - size * ((f / size + by).floor() + (0.5 - by))).abs();
        [off(x, wide), off(y, high)]
    };
    let out = |[x, y]: [Formula; 2]| x.max(0.5 * &x + 0.75f64.sqrt() * y);
    // the middles lie in two grids, one halfway between the other
    2.0 * out(from_middle(0.5)).min(out(from_middle(0.0)))
}

/// Panels with six sides, laid on from the three ways at once.
fn hexagons(at: &Formula, sharp: &Formula) -> Formula {
    let [x, y, z] = at.picks();
    let ways = own_normal().abs().picks::<3>().map(|n| n.with(MathTwo::Power, 6.0));
    let all = (&ways[0] + &ways[1] + &ways[2]).max(1e-9);
    let sides = [[&y, &z], [&z, &x], [&x, &y]];
    let sum = ways.iter().zip(sides);
    let sum = sum.map(|(much, side)| much * power(&hexagon(side), &(4.0 * sharp)));
    sum.reduce(|a, b| a + b).expect("three of them") / all
}

/// Rings that run out from points, each so wide, and bright for as long as it lives.
fn rings(call: &Call, hits: &Geometry, pattern: &Formula) -> Result<Option<Formula>> {
    let Some(places) = hits.points.get("P") else {
        return Ok(None);
    };
    let places = places.all::<f32>()?;
    let ages = hits.points.get("age").filter(|c| c.size() == 1);
    let ages = ages.map(|c| c.all::<f32>()).transpose()?;
    let life = call.number("ring_life");
    let mut all: Vec<(f64, [f64; 3])> = (places.as_chunks::<3>().0.iter().enumerate())
        .map(|(i, at)| (ages.as_ref().map_or(0.0, |ages| f64::from(ages[i])), at.map(f64::from)))
        .filter(|(age, _)| (0.0..life).contains(age))
        .collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    all.truncate(HITS_MOST);
    let one = |(age, at): (f64, [f64; 3])| {
        let off =
            ((own() - Formula::vector(at)).length() - age * call.number("ring_speed")) / call.number("ring_width");
        exp(-(&off * &off)) * ((1.0 - age / life).powi(2) * call.number("ring_strength"))
    };
    let sum = all.into_iter().map(one).reduce(|a, b| a + b);
    Ok(sum.map(|sum| sum * (0.35 + 0.65 * pattern)))
}

fn energy(call: &Call) -> Result<Vec<Data>> {
    let (seed, seconds) = (call.number("seed"), call.seconds());
    let size = call.number("scale").max(1e-9);
    // a surface that bends can say where its places were
    let rest = Formula::attribute_or("rest", &own());
    let flowed = call.numbers::<3>("flow").map(|v| -v * seconds);
    let on = call.wired("at", ValueKind::Vector).unwrap_or(rest);
    let on = ((on + Formula::vector(flowed)) / size).named(ValueKind::Vector);
    let at = Where {
        at: &on + Formula::vector([seed * 17.3, seed * -9.1, seed * 5.7]),
        moment: call.number("change") * seconds,
    };
    let sharp = Formula::number(call.number("sharpness"));
    let pattern = match call.word("pattern") {
        "plasma" => plasma(&at, &sharp),
        "cells" => cells(&at, &sharp),
        "hexagons" => hexagons(&on, &sharp),
        _ => 1.0.into(),
    };
    let amount = call.number("amount");
    let mut lit = 1.0 - amount + amount * &pattern;
    if let Some(hits) = call.geometries("hits").next()
        && let Some(rings) = rings(call, hits, &pattern)?
    {
        lit = lit + rings;
    }
    let (n, way) = (normal(), -view());
    let straight = n.dot(&way).abs().min(1.0);
    if call.number("rim") > 0.0 {
        let rim = (1.0 - &straight).with(MathTwo::Power, call.number("rim_width"));
        lit = lit * (1.0 + call.number("rim") * rim);
    }
    let mut second = pattern.clone();
    let near = call.number("contact");
    if near > 0.0 {
        // further than this nothing of the glow is left
        let far = Formula::number(8.0 * near);
        let how = Rays::Ahead {
            own: false,
            asks_own: false,
        };
        let met = sent(how, &[&Formula::place(), &way, &far], ValueKind::Rotation).pick(3);
        let glow = met
            .is(Compare::GreaterEqual, 0.0)
            .choose(&(4.0 * exp(-(&met / near))), &0.0.into());
        lit = lit + &glow;
        second = second + glow;
    }
    // what points say: how much of it is there, and light of their own color
    let level = Formula::attribute_or("energy", &1.0.into());
    lit = lit * &level;
    let mut light =
        mixed(&call.color("colour"), &call.color("colour2"), &clamped(&second)) * (call.value("brightness") * &lit);
    if call.on("tinted") {
        let own = Formula::attribute_or("Cd", &Formula::fixed(&[1.0; 3], ValueKind::Color));
        light = light * own.max(0.0);
    }
    Shader {
        glow: Some(color(light)),
        open: Some(color(1.0 - call.value("opacity") * clamped(&lit))),
        bend: bend(call, &on, &way, &straight, &level),
        ..Default::default()
    }
    .data()
}

/// How what is seen through it is moved: shimmering as through hot air, and pulled to the middle as by a lens.
fn bend(call: &Call, at: &Formula, way: &Formula, straight: &Formula, level: &Formula) -> Option<Formula> {
    let [shimmer, lens] = ["distortion", "lens"].map(|id| call.number(id).to_radians());
    let level = clamped(level);
    let n = normal();
    let across = |v: &Formula| v - way * v.dot(way);
    let shimmers = (shimmer != 0.0).then(|| {
        // a wobble that follows the pattern, and a pull outwards at the rim
        let wobble = (noise(&(at * 1.7).sized(3), ValueKind::Color) - 0.5) * 2.0;
        across(&(wobble + &n * (0.7 * (1.0 - straight)))) * shimmer
    });
    let pulls = (lens != 0.0).then(|| {
        // off the axis of a tube or the middle of a ball: 0 there and 1 at the outline. What is done is 0 at both ends and most between
        // them, so there is no seam where the lens ends. Each of both walls does half of it
        let back = number("sh_back", 0.0).is(Compare::Greater, 0.5);
        let out = across(&back.choose(&-&n, &n));
        let most = 2.0 / 27f64.sqrt();
        &out * (1.0 - clamped(&out.dot(&out))) * (-0.5 * lens / most)
    });
    let both = match (shimmers, pulls) {
        (Some(a), Some(b)) => a + b,
        (a, b) => a.or(b)?,
    };
    Some((both * level).named(ValueKind::Vector))
}
