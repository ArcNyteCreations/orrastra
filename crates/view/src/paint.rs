// SPDX-License-Identifier: GPL-3.0-or-later
//! Paint over what an object is made of, for the picture engine.

use orrastra_geometry::{Formula, MathTwo, ValueKind};
use orrastra_nodes::{CHANNELS, Layers};
use orrastra_render::{Look, Material, Mixture, NITS, Slot};

use crate::materials::set_all;

/// What the look under the paint is, for one channel.
struct Under {
    slot: Slot,
    /// As it is where nothing else gives it.
    plain: Vec<f32>,
    /// What both models call it when it is set, and what one of paint is there.
    names: [&'static str; 2],
    /// One of paint is so many there.
    times: f64,
}

/// Lays paint over a material. What it doesn't paint stays as it was. Of a mixture each part gets it; light that goes straight on, and light
/// that a surface without a look gives, have nothing it could lie on.
pub(crate) fn put_on(made: &mut Material, paint: &Layers) {
    if let Some(mixture) = &mut made.mixture {
        mixture.parts.iter_mut().for_each(|part| put_on(&mut part.of, paint));
        return;
    }
    let look = has(made);
    let which = usize::from(matches!(made.look, Look::OpenPbr(_)));
    let mut set: Vec<(&str, Formula)> = vec![];
    for (channel, f) in CHANNELS.into_iter().zip(paint.drawn(&look)) {
        let Some(f) = f else { continue };
        let Some(under) = under(&made.look, channel) else {
            slot_of_way(channel).into_iter().for_each(|slot| forget(made, slot, 3));
            set.push((channel, f));
            continue;
        };
        forget(made, under.slot, under.plain.len());
        set.push((under.names[which], if under.times == 1.0 { f } else { f * under.times }));
        // what is painted is the whole of it
        match (channel, which) {
            ("albedo", 1) => {
                forget(made, Slot::BASE_WEIGHT, 1);
                set.push(("base_weight", 1.0.into()));
            }
            ("emission", 0) => set.push(("emission_strength", 1.0.into())),
            ("emission", _) => set.push(("emission_luminance", f64::from(NITS).into())),
            _ => {}
        }
    }
    let set: Vec<(&str, &Formula)> = set.iter().map(|(name, f)| (*name, f)).collect();
    set_all(made, &set);
}

/// What a material has for each of [`CHANNELS`].
fn has(made: &Material) -> [Formula; CHANNELS.len()] {
    let bare = Layers::bare();
    CHANNELS.map(|channel| match under(&made.look, channel) {
        Some(under) => read(made, &under) * (1.0 / under.times),
        None => {
            let own = bare.iter().find(|(name, _)| *name == channel);
            let own = own.expect("the look has all the others").1.clone();
            slot_of_way(channel)
                .and_then(|slot| given(made, slot, 3))
                .unwrap_or(own)
        }
    })
}

/// One channel alone, without light, as a color to be shown as it is: of a mixture what its parts have there together. What is one
/// number is as gray as it, height is middle gray where nothing is painted and white 5 mm farther out.
pub(crate) fn alone(made: &Material, paint: Option<&Layers>, channel: usize) -> Material {
    fn value(made: &Material, paint: Option<&Layers>, channel: usize) -> Formula {
        if let Some(mixture) = &made.mixture {
            let parts = mixture.parts.iter();
            let parts = parts.map(|part| value(&part.of, paint, channel) * &part.much);
            return parts.reduce(|a, b| a + b).unwrap_or(0.0.into());
        }
        let look = has(made);
        let painted = paint.and_then(|paint| paint.over(&look)[channel].clone());
        painted.unwrap_or_else(|| look[channel].clone())
    }
    let value = value(made, paint, channel);
    let value = match CHANNELS[channel] {
        "albedo" | "emission" => value,
        "normal" | "tangent" => as_written(&(value * 0.5 + 0.5)),
        "height" => as_written(&(value * 0.1 + 0.5)),
        _ => as_written(&value),
    };
    glows(value)
}

/// A mask alone, the same way.
pub(crate) fn mask(layers: &Layers) -> Material {
    let [white, ..] = layers.over(&has(&Material::plain([0.0; 3])));
    glows(as_written(&white.unwrap_or(0.0.into())))
}

/// Half is as bright as half is in a picture, and not half the light.
fn as_written(value: &Formula) -> Formula {
    let one = |x: &Formula| x.max(0.0).with(MathTwo::Power, 2.2);
    match value.size() {
        3 => Formula::join(value.picks::<3>().each_ref().map(one)),
        _ => one(value),
    }
}

fn glows(color: Formula) -> Material {
    let mut made = Material::plain([0.0; 3]);
    made.mixture = Some(Mixture {
        parts: vec![],
        open: None,
        bend: None,
        glow: Some(color.sized(3)),
    });
    made
}

fn slot_of_way(channel: &str) -> Option<Slot> {
    match channel {
        "normal" => Some(Slot::NORMAL),
        "tangent" => Some(Slot::TANGENT),
        _ => None,
    }
}

/// None for what a look has no number for.
fn under(look: &Look, channel: &str) -> Option<Under> {
    let (is_open, one) = (matches!(look, Look::OpenPbr(_)), |x: f32| vec![x]);
    let of = |slot, plain, names| {
        Some(Under {
            slot,
            plain,
            names,
            times: 1.0,
        })
    };
    let lit = |color: [f32; 3], much: f32| color.map(|c| c * much).to_vec();
    macro_rules! either {
        ($a:ident, $b:ident) => {
            match look {
                Look::Principled(p) => p.$a,
                Look::OpenPbr(p) => p.$b,
            }
        };
    }
    match channel {
        "albedo" => {
            let color = either!(base_color, base_color).to_vec();
            of(Slot::BASE_COLOR, color, ["base_color", "base_color"])
        }
        "roughness" => {
            let plain = one(either!(roughness, specular_roughness));
            of(Slot::ROUGHNESS, plain, ["roughness", "specular_roughness"])
        }
        "metal" => {
            let plain = one(either!(metallic, base_metalness));
            of(Slot::METALLIC, plain, ["metallic", "base_metalness"])
        }
        // half is as the IOR says in one model, and all in the other
        "specular" => Some(Under {
            slot: Slot::SPECULAR,
            plain: one(either!(specular_ior_level, specular_weight)),
            names: ["specular_ior_level", "specular_weight"],
            times: if is_open { 2.0 } else { 1.0 },
        }),
        "emission" => {
            let plain = match look {
                Look::Principled(p) => lit(p.emission_color, p.emission_strength),
                Look::OpenPbr(p) => lit(p.emission_color, p.emission_luminance / NITS),
            };
            of(Slot::EMISSION, plain, ["emission_color", "emission_color"])
        }
        "opacity" => {
            let plain = one(either!(alpha, geometry_opacity));
            of(Slot::ALPHA, plain, ["alpha", "geometry_opacity"])
        }
        "coat" => {
            let plain = one(either!(coat_weight, coat_weight));
            of(Slot::COAT, plain, ["coat_weight", "coat_weight"])
        }
        "anisotropy" => {
            let plain = one(either!(anisotropic, specular_roughness_anisotropy));
            let names = ["anisotropic", "specular_roughness_anisotropy"];
            of(Slot::ANISOTROPIC, plain, names)
        }
        _ => None,
    }
}

/// What the material has there: its formula, or its number.
fn read(made: &Material, under: &Under) -> Formula {
    let many = under.plain.len();
    let own = given(made, under.slot, many).unwrap_or_else(|| {
        let plain: Vec<f64> = under.plain.iter().map(|x| f64::from(*x)).collect();
        let kind = if many == 3 { ValueKind::Color } else { ValueKind::Number };
        Formula::fixed(&plain, kind)
    });
    match &made.look {
        Look::OpenPbr(p) if under.slot == Slot::BASE_COLOR => {
            let weight = given(made, Slot::BASE_WEIGHT, 1);
            own * weight.unwrap_or_else(|| f64::from(p.base_weight).into())
        }
        _ => own,
    }
}

/// The formulas of so many numbers, where the material has some there.
pub(crate) fn given(made: &Material, slot: Slot, many: usize) -> Option<Formula> {
    let one = |k: usize| {
        let mut all = made.given.iter().rev(); // the last one counts
        all.find(|(s, _)| *s == slot.part(k as u8)).map(|(_, f)| f.clone())
    };
    let all: Option<Vec<Formula>> = (0..many).map(one).collect();
    let all = all?;
    Some(match <[Formula; 3]>::try_from(all) {
        Ok(three) => Formula::join(three),
        Err(mut one) => one.remove(0),
    })
}

pub(crate) fn forget(made: &mut Material, slot: Slot, many: usize) {
    made.given.retain(|(s, _)| (0..many as u8).all(|k| *s != slot.part(k)));
}
