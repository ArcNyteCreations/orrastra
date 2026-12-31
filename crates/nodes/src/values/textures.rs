// SPDX-License-Identifier: GPL-3.0-or-later
// Follows the texture nodes of Cycles (kernel/svm: wave.h, magic.h, checker.h, gradient.h), SPDX-FileCopyrightText: 2011-2026
// Blender Foundation, Apache-2.0.
//! Textures: patterns that look the same as Blender's.

use std::f64::consts::{PI, TAU};

use anyhow::Result;
use orrastra_geometry::{Compare, Feature, Formula, Fractal, Math, MathTwo, Metric, RowMath, ValueKind, VoronoiPart};

use super::maths::{rest, smooth};
use super::{clamped, color, each, mixed, quick, values};
use crate::{Call, Data, NodeCode};

pub(super) const CODES: &[NodeCode] = &[
    quick("value_brick", brick),
    quick("value_checker", |call| {
        let p = small_step(&(call.place("at") * call.value("scale")));
        let [x, y, z] = p.floor().abs().picks().map(|c| rest(&c, &2.0.into()));
        let first = x.is(Compare::Equal, y).is(Compare::Equal, z);
        let made = first.choose(&call.color("colour_1"), &call.color("colour_2"));
        values([color(made), first.named(ValueKind::Number)])
    }),
    quick("value_gabor", |call| {
        let mut from = ["frequency", "anisotropy"].map(|id| call.value(id)).to_vec();
        from.extend([call.angle("turn"), call.vector("axis")]);
        let flat = call.word("dimensions") == "2";
        let p = call.place("at") * call.value("scale");
        from.push(if flat { p.sized(2) } else { p });
        let from: Vec<&Formula> = from.iter().collect();
        values(Formula::rows(RowMath::Gabor, &from, ValueKind::Vector).picks::<3>())
    }),
    quick("value_gradient", gradient),
    quick("value_magic", magic),
    quick("value_noise", |call| {
        let kind = match call.word("kind") {
            "multifractal" => Fractal::Multifractal,
            "hybrid_multifractal" => Fractal::Hybrid,
            "ridged_multifractal" => Fractal::Ridged,
            "hetero_terrain" => Fractal::Hetero,
            _ => Fractal::Fbm,
        };
        let ids = ["detail", "roughness", "lacunarity", "offset", "gain", "distortion"];
        let mut from = ids.map(|id| call.value(id)).to_vec();
        from.push(place(call, Some("scale")));
        let from: Vec<&Formula> = from.iter().collect();
        let normalize = call.on("normalize");
        values([
            Formula::rows(RowMath::Noise(kind, normalize), &from, ValueKind::Number),
            Formula::rows(RowMath::NoiseColor(kind, normalize), &from, ValueKind::Color),
        ])
    }),
    quick("value_radial", |call| {
        let ([x, y, _], sides) = (call.place("at").picks(), call.value("sides").max(2.0));
        let from = [&sides, &clamped(&call.value("roundness")), &x, &y];
        let how = RowMath::Radial(call.on("normalize"));
        let made = Formula::rows(how, &from, ValueKind::Several(4));
        let [out, along, half, angle] = made.picks();
        let turn = y.with(MathTwo::Arctangent, &x) / TAU + y.is(Compare::Less, 0.0);
        let slice = Formula::join([along, out, 0.0.into()]);
        values([slice, (sides * turn).floor(), half, angle])
    }),
    quick("value_voronoi", voronoi),
    quick("value_wave", wave),
    quick("value_white_noise", |call| {
        let from = place(call, None);
        values([
            Formula::rows(RowMath::White, &[&from], ValueKind::Number),
            Formula::rows(RowMath::WhiteColor, &[&from], ValueKind::Color),
        ])
    }),
];

/// Where a texture is read: as many numbers as it has dimensions. In one it reads W, as in Blender.
fn place(call: &Call, scale: Option<&str>) -> Formula {
    let much = |f: Formula| match scale {
        Some(id) => f * call.value(id),
        None => f,
    };
    let (at, w) = (much(call.place("at")), much(call.value("w")));
    match call.word("dimensions") {
        "1" => w,
        "2" => at.sized(2),
        "4" => Formula::together(&[at, w]),
        _ => at,
    }
}

/// A little off, so that a face on a border doesn't flicker between both sides. Blender's numbers.
fn small_step(p: &Formula) -> Formula {
    (p + 0.000001) * 0.999999
}

fn brick(call: &Call) -> Result<Vec<Data>> {
    let how = RowMath::Brick {
        offset_every: call.number("offset_every") as u32,
        squash_every: call.number("squash_every") as u32,
    };
    let ids = ["mortar", "smooth", "bias", "width", "height", "offset", "squash"];
    let mut from = ids.map(|id| call.value(id)).to_vec();
    from.push((call.place("at") * call.value("scale")).sized(2));
    let made = Formula::rows(how, &from.iter().collect::<Vec<_>>(), ValueKind::Several(2));
    let [tint, mortar] = made.picks();
    let [a, b, c] = ["colour_1", "colour_2", "mortar_colour"].map(|id| call.color(id));
    values([color(mixed(&mixed(&a, &b, &tint), &c, &mortar)), mortar])
}

fn gradient(call: &Call) -> Result<Vec<Data>> {
    let p = call.place("at");
    let [x, y, _] = p.picks();
    let ball = || (0.999999 - p.length()).max(0.0);
    let made = match call.word("kind") {
        "quadratic" => {
            let x = x.max(0.0);
            &x * &x
        }
        "easing" => smooth(&clamped(&x)),
        "diagonal" => (x + y) * 0.5,
        "spherical" => ball(),
        "quadratic_sphere" => ball() * ball(),
        "radial" => y.with(MathTwo::Arctangent, x) / TAU + 0.5,
        _ => x,
    };
    values([clamped(&made)])
}

fn magic(call: &Call) -> Result<Vec<Data>> {
    let (depth, d) = (call.number("depth") as usize, call.value("distortion"));
    let p = call.place("at") * call.value("scale");
    let p = each([&p], |[c]| rest(&c, &TAU.into()));
    let sin = |f: Formula| f.math(Math::Sine);
    let cos = |f: Formula| f.math(Math::Cosine);
    let [px, py, pz] = p.picks();
    let mut x = sin((&px + &py + &pz) * 5.0);
    let mut y = cos((&py - &px - &pz) * 5.0);
    let mut z = -cos((&pz - &px - &py) * 5.0);
    if depth > 0 {
        (x, y, z) = (x * &d, y * &d, z * &d);
        y = -cos(&x - &y + &z) * &d;
    }
    for step in 0..depth.saturating_sub(1).min(9) {
        match step {
            0 => x = cos(&x - &y - &z) * &d,
            1 => z = sin(-&x - &y - &z) * &d,
            2 => x = -cos(&y - &x - &z) * &d,
            3 => y = -sin(&y - &x + &z) * &d,
            4 => y = -cos(&y - &x + &z) * &d,
            5 => x = cos(&x + &y + &z) * &d,
            6 => z = sin(&x + &y - &z) * &d,
            7 => x = -cos(&z - &x - &y) * &d,
            _ => y = -sin(&x - &y + &z) * &d,
        }
    }
    let much = d.is(Compare::NotEqual, 0.0).choose(&(1.0 / (&d * 2.0)), &1.0.into());
    let made = color(0.5 - Formula::join([x, y, z]) * much);
    let [r, g, b] = made.picks();
    values([made, (r + g + b) / 3.0])
}

fn wave(call: &Call) -> Result<Vec<Data>> {
    let p = small_step(&(call.place("at") * call.value("scale")));
    let [x, y, z] = p.picks();
    let way = call.word("way");
    let n = if call.word("kind") == "bands" {
        match way {
            "x" => x * 20.0,
            "y" => y * 20.0,
            "z" => z * 20.0,
            _ => (x + y + z) * 10.0,
        }
    } else {
        // rings around that axis, or around the middle
        let of = |name: &str, part: Formula| if way == name { 0.0.into() } else { part };
        Formula::join([of("x", x), of("y", y), of("z", z)]).length() * 20.0
    };
    let distorts = call.value("distortion");
    let from = [
        &call.value("detail"),
        &call.value("roughness"),
        &2.0.into(),
        &0.0.into(),
        &1.0.into(),
        &0.0.into(),
        &(p * call.value("detail_scale")),
    ];
    let noise = Formula::rows(RowMath::Noise(Fractal::Fbm, true), &from, ValueKind::Number);
    let n = n + call.angle("phase") + distorts * (noise * 2.0 - 1.0);
    let turns = &n / TAU;
    values([match call.word("profile") {
        "sine" => (n - PI / 2.0).math(Math::Sine) * 0.5 + 0.5,
        "saw" => turns.math(Math::Fraction),
        _ => (&turns - (&turns + 0.5).floor()).abs() * 2.0,
    }])
}

fn voronoi(call: &Call) -> Result<Vec<Data>> {
    let normalize = call.on("normalize");
    let ids = ["detail", "roughness", "lacunarity"].map(|id| call.value(id));
    let (random, at) = (call.value("randomness"), place(call, Some("scale")));
    let zero = Formula::number(0.0);
    let nothing = Formula::vector([0.0; 3]);
    let feature = match call.word("feature") {
        "distance_to_edge" => {
            let from = [&ids[0], &ids[1], &ids[2], &random, &at];
            let far = Formula::rows(RowMath::VoronoiEdge(normalize), &from, ValueKind::Number);
            return values([far, nothing.clone(), nothing, zero.clone(), zero]);
        }
        "n_sphere_radius" => {
            let radius = Formula::rows(RowMath::VoronoiRadius, &[&random, &at], ValueKind::Number);
            return values([zero.clone(), nothing.clone(), nothing, zero, radius]);
        }
        "f2" => Feature::F2,
        "smooth_f1" => Feature::SmoothF1,
        _ => Feature::F1,
    };
    let metric = match call.word("metric") {
        "manhattan" => Metric::Manhattan,
        "chebychev" => Metric::Chebychev,
        "minkowski" => Metric::Minkowski,
        _ => Metric::Euclidean,
    };
    let [scale, smoothness, exponent] = ["scale", "smoothness", "exponent"].map(|id| call.value(id));
    let from = [&scale, &ids[0], &ids[1], &ids[2], &smoothness, &exponent, &random, &at];
    let part = |part, kind| Formula::rows(RowMath::Voronoi(feature, metric, part, normalize), &from, kind);
    let middle = part(VoronoiPart::Place, ValueKind::Several(4));
    values([
        part(VoronoiPart::Distance, ValueKind::Number),
        part(VoronoiPart::Color, ValueKind::Color),
        middle.sized(3).named(ValueKind::Vector),
        middle.pick(3),
        zero,
    ])
}
