// SPDX-License-Identifier: GPL-3.0-or-later
//! What a layer of paint has at each place: a color, chance, marks of a tool, a picture, or two of them put together.

use std::sync::Arc;

use anyhow::Result;
use orrastra_geometry::vector::{cross, dot, plus};
use orrastra_geometry::{Compare, Formula, MathTwo, RowMath, SpotPart, ValueKind, Wrap};

use super::marks::Marks;
use super::{Noise, ground, levels, masks, seed, to_power};
use crate::values::{PictureSpace, blend, clamped, color, each, mixed, quick, read_picture, reads_file, typed_file};
use crate::{Call, Data, NodeCode, Reads};

/// The same thing for whatever a layer paints with it: marks of a tool are a height, but also which way the surface faces.
#[derive(Clone, Debug)]
pub struct Texture {
    /// Linear Rec.709.
    pub color: Formula,
    /// Light it gives.
    pub glow: Formula,
    /// Three plain numbers. What has one number, such as roughness, takes the first.
    pub number: Formula,
    /// Which way the surface faces and which way it is brushed, in the object's axes.
    pub normal: Formula,
    pub tangent: Formula,
    /// How much of it there is. All, without one.
    pub covers: Option<Formula>,
    /// It only bends the surface: over a normal it goes on top of it, not in its place.
    pub(super) bends: bool,
}

impl Texture {
    /// The same numbers for everything. As a normal they count from the surface: across, across and out of it.
    pub(super) fn plain(v: Formula) -> Texture {
        let v = ground::vector(v.sized(3));
        let ([x, y, z], [a, b]) = (v.unit().picks(), ground::across());
        let normal = ground::vector(a * x + b * y + ground::facing() * z).unit();
        Texture {
            color: color(v.clone()),
            glow: color(v.clone()),
            tangent: ground::along(&v).unit(),
            normal,
            number: v,
            covers: None,
            bends: false,
        }
    }

    /// Something done to its numbers. What faces somewhere follows from them anew.
    fn changed(&self, with: impl Fn(&Formula) -> Formula) -> Texture {
        Texture {
            color: color(with(&self.color)),
            glow: color(with(&self.glow)),
            covers: self.covers.clone(),
            ..Texture::plain(with(&self.number))
        }
    }

    /// How bright it is where it covers, 0 where it doesn't.
    pub(super) fn bright(&self) -> Formula {
        let v = self.color.to(ValueKind::Number);
        match &self.covers {
            Some(covers) => v * covers,
            None => v,
        }
    }

    pub(super) fn formulas(&self) -> impl Iterator<Item = &Formula> {
        let all = [&self.color, &self.glow, &self.number, &self.normal, &self.tangent];
        all.into_iter().chain(&self.covers)
    }

    fn data(self) -> Result<Vec<Data>> {
        self.formulas().try_for_each(Formula::check)?;
        Ok(vec![Data::Texture(self.into())])
    }
}

/// What is wired in there.
pub(super) fn wired(call: &Call, input: &str) -> Option<Arc<Texture>> {
    call.all(input).find_map(|data| match data {
        Data::Texture(texture) => Some(texture.clone()),
        _ => None,
    })
}

fn or(call: &Call, input: &str, usual: f64) -> Arc<Texture> {
    wired(call, input).unwrap_or_else(|| Texture::plain(usual.into()).into())
}

/// Between the two ends the node has, for each number.
fn range(call: &Call, much: &Formula) -> Formula {
    let [low, high] = ["low", "high"].map(|id| call.numbers::<3>(id));
    let wide = std::array::from_fn(|k| high[k] - low[k]);
    ground::vector(much * Formula::vector(wide) + Formula::vector(low))
}

fn one(of: Formula) -> Result<Vec<Data>> {
    Texture::plain(of).data()
}

pub(super) const BLEND: NodeCode = quick("tex_blend", |call| {
    let (a, b) = (or(call, "a", 0.0), or(call, "b", 1.0));
    let factor = or(call, "factor", call.number("factor"));
    let much = clamped(&color(factor.number.clone()).sized(1));
    let much = b.covers.as_ref().map_or(much.clone(), |covers| &much * covers);
    let mode = named(call.word("mode"));
    let both = |a: &Formula, b: &Formula| blend(mode, a, b, &much);
    // where the first has a hole, the second one is as it is, and no color hides in there
    let seen = |x: &Formula, y: &Formula| {
        let Some(there) = &a.covers else { return both(x, y) };
        let whole = blend(mode, x, y, &1.0.into())?;
        let (alone, blended, left) = (&much * (1.0 - there), &much * there, there * (1.0 - &much));
        let all = &much + &left;
        Ok(color((y * alone + whole * blended + x * left) / all))
    };
    let way = |a, b| Ok::<_, anyhow::Error>(ground::vector(both(a, b)?).unit());
    Texture {
        color: seen(&a.color, &b.color)?,
        glow: seen(&a.glow, &b.glow)?,
        number: seen(&a.number, &b.number)?.named(ValueKind::Vector),
        normal: way(&a.normal, &b.normal)?,
        tangent: way(&a.tangent, &b.tangent)?,
        // the second one shows where the first has nothing
        covers: a.covers.as_ref().map(|c| clamped(&(c + (1.0 - c) * &much))),
        bends: a.bends && b.bends,
    }
    .data()
});

/// What Blender's Mix calls a way to blend, which this has another name for.
pub(super) fn named(mode: &str) -> &str {
    match mode {
        "normal" => "mix",
        other => other,
    }
}

pub(super) const BUMP: NodeCode = quick("tex_bump", |call| {
    let noise = Noise::of(call);
    let (q, near) = (ground::place() / noise.size, 0.05 / 2f64.powi(noise.octaves as i32 - 1));
    let rise = |k: usize| {
        let step = Formula::vector(std::array::from_fn(|i| if i == k { near } else { 0.0 }));
        let [a, b] = [&q + &step, &q - &step].map(|at| noise.at_steps(&at));
        (a - b) / (2.0 * near)
    };
    let rises = ground::along(&Formula::join([0, 1, 2].map(rise)));
    let normal = ground::vector(ground::facing() - rises * call.number("strength")).unit();
    Texture {
        normal,
        bends: true,
        ..Texture::plain(noise.at_steps(&q))
    }
    .data()
});

pub(super) const CELLS: NodeCode = quick("tex_cells", |call| {
    let part = match call.word("kind") {
        "edges" => SpotPart::Border,
        "cells" => SpotPart::Shade,
        _ => SpotPart::Middle,
    };
    let from = [&call.number("random").into(), &(ground::place() / call.number("scale"))];
    let how = RowMath::Spots(part, seed(call));
    one(Formula::rows(how, &from, ValueKind::Number))
});

pub(super) const DIRECTION: NodeCode = quick("tex_direction", |_| one(ground::facing() * 0.5 + 0.5));

pub(super) const GROOVES: NodeCode = quick("tex_grooves", |call| {
    let marks = Marks::of(call);
    Texture {
        normal: marks.normal(call.number("strength")),
        tangent: marks.along(),
        ..Texture::plain(range(call, &marks.height()))
    }
    .data()
});

pub(super) const HUE: NodeCode = quick("tex_hue", |call| or(call, "a", 0.5).changed(|v| turned(call, v)).data());

/// How bright each of red, green and blue is.
const BRIGHT: [f64; 3] = [0.2126729, 0.7151522, 0.0721750];

/// A color turned around gray, stretched away from it and made brighter. Turning it keeps how bright it is, and colors past white stay.
pub(super) fn turned(call: &Call, v: &Formula) -> Formula {
    let [sin, cos] = {
        let turn = call.number("hue").to_radians();
        [libm::sin(turn), libm::cos(turn)]
    };
    let (wide, light) = (call.number("saturation"), call.number("brightness"));
    let gray = [1.0 / 3f64.sqrt(); 3];
    // what becomes of red, of green and of blue alone
    let made: [[f64; 3]; 3] = std::array::from_fn(|k| {
        let mut own = [-BRIGHT[k]; 3];
        own[k] += 1.0;
        let round = cross(gray, own);
        let turned = plus(own.map(|x| x * cos), round, sin);
        let turned = plus(turned, gray, dot(gray, own) * (1.0 - cos));
        let gone = dot(turned, BRIGHT);
        turned.map(|x| ((x - gone) * wide + BRIGHT[k]) * light)
    });
    let rows = [0, 1, 2].map(|k| Formula::vector([made[0][k], made[1][k], made[2][k]]));
    let v = ground::vector(v.sized(3));
    color(Formula::join(rows.map(|row| row.dot(&v))).max(0.0))
}

pub(super) const IMAGE: NodeCode = reads_file("tex_image", &[Reads::File("image")], |call| {
    let Some(path) = typed_file(call, "image")? else {
        return one(0.5.into());
    };
    let picture = read_picture(call.bench, &path, PictureSpace::Screen)?;
    // a normal or a roughness is no color
    let plain = picture
        .plain()
        .map_or_else(|| read_picture(call.bench, &path, PictureSpace::Data), Ok)?;
    let way = to_power(&ground::facing().abs(), call.number("sharpness"));
    let [x, y, z] = way.picks();
    let shares = [&x, &y, &z].map(|one| one / (&x + &y + &z));
    let q = (ground::place() + Formula::vector(call.numbers("offset"))) / call.number("scale");
    let [x, y, z] = q.picks();
    // seen along x, y and z
    let at = [[&y, &z], [&x, &z], [&x, &y]];
    let read = |picture| {
        let how = RowMath::picture(Arc::new(picture), Wrap::Repeat, true);
        at.map(|[u, v]| {
            let at = Formula::join([u.clone(), v.clone(), 0.0.into()]);
            Formula::rows(how.clone(), &[&at], ValueKind::Several(4))
        })
    };
    let sum = |all: [Formula; 3]| {
        let [a, b, c] = std::array::from_fn(|k| &all[k] * &shares[k]);
        a + b + c
    };
    let (seen, plain) = (read(picture), read(plain));
    let colors = color(sum(seen.each_ref().map(|dot| dot.sized(3))));
    let covers = sum(seen.each_ref().map(|dot| dot.pick(3)));
    let strength = call.number("strength");
    let up = if call.on("directx") { -strength } else { strength };
    // red goes to the right in the picture, green up
    let [px, py, pz] = plain.each_ref().map(|dot| {
        let [r, g] = [0, 1].map(|k| dot.pick(k) * 2.0 - 1.0);
        [r * strength, g * up]
    });
    let none = || Formula::number(0.0);
    let bent = sum([
        Formula::join([none(), px[0].clone(), px[1].clone()]),
        Formula::join([py[0].clone(), none(), py[1].clone()]),
        Formula::join([pz[0].clone(), pz[1].clone(), none()]),
    ]);
    let (low, high) = (call.number("low"), call.number("high"));
    let number = sum(plain.each_ref().map(|dot| dot.pick(0))) * (high - low) + low;
    Texture {
        glow: color(&colors * strength),
        color: colors,
        normal: ground::vector(ground::facing() + bent).unit(),
        covers: Some(covers),
        ..Texture::plain(number)
    }
    .data()
});

pub(super) const LEVELS: NodeCode = quick("tex_levels", |call| {
    or(call, "a", 0.5).changed(|v| levels(call, v)).data()
});

pub(super) const MASK: NodeCode = quick(
    "tex_mask",
    |call| one(masks::before(call).unwrap_or_else(|| 1.0.into())),
);

pub(super) const MATH: NodeCode = quick("tex_math", |call| {
    let (a, b) = (or(call, "a", 0.5), or(call, "b", call.number("value")));
    let with = |a: &Formula, b: &Formula| match call.word("op") {
        "add" => a + b,
        "subtract" => a - b,
        "divide" => a / b,
        "min" => a.min(b),
        "max" => a.max(b),
        // 0 to the power of 0 is 1, and there is nothing below 0
        "power" => each([a, b], |[a, b]| {
            let b = b.max(-32.0).min(32.0);
            let zero = b.is(Compare::Equal, 0.0).choose(&1.0.into(), &0.0.into());
            a.is(Compare::Greater, 0.0)
                .choose(&a.with(MathTwo::Power, &b).min(1e9), &zero)
        }),
        "absolute" => a.abs(),
        "step" => each([a, b], |[a, b]| a.is(Compare::GreaterEqual, b).named(ValueKind::Number)),
        _ => a * b,
    };
    Texture {
        color: color(with(&a.color, &b.color)),
        glow: color(with(&a.glow, &b.glow)),
        covers: a.covers.clone(),
        ..Texture::plain(with(&a.number, &b.number))
    }
    .data()
});

pub(super) const NOISE: NodeCode = quick("tex_noise", |call| {
    let rough = call.number("roughness");
    let noise = Noise {
        rough,
        ..Noise::of(call)
    };
    one(range(call, &noise.at(&ground::place())))
});

pub(super) const POSITION: NodeCode = quick("tex_position", |call| {
    let from = ground::place() - Formula::vector(call.numbers("origin"));
    one(from / call.number("scale"))
});

pub(super) const RAMP: NodeCode = quick("tex_ramp", |call| {
    let at = call.number("at");
    let [low, middle, high] = ["low", "middle", "high"].map(|id| Formula::vector(call.numbers(id)));
    or(call, "a", 0.5)
        .changed(|v| {
            let x = clamped(&color(v.clone()).to(ValueKind::Number));
            let first = mixed(&low, &middle, &(&x / at));
            let second = mixed(&middle, &high, &((&x - at) / (1.0 - at)));
            x.is(Compare::Less, at).choose(&first, &second)
        })
        .data()
});

pub(super) const VALUE: NodeCode = quick("tex_value", |call| one(Formula::vector(call.numbers("value"))));

pub(super) const WARP: NodeCode = quick("tex_warp", |call| {
    let of = or(call, "a", 0.5);
    let all: Vec<Formula> = of.formulas().cloned().collect();
    let made = ground::moved(&all, &(Noise::of(call).push() * call.number("amount")));
    let mut next = made.into_iter();
    let mut one = || next.next().expect("as many as before");
    Texture {
        color: one(),
        glow: one(),
        number: one(),
        normal: one(),
        tangent: one(),
        covers: of.covers.as_ref().map(|_| one()),
        bends: of.bends,
    }
    .data()
});
