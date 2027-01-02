// SPDX-License-Identifier: GPL-3.0-or-later
//! Hair: what light does with it, and what a strand says of itself.

use anyhow::Result;
use orrastra_geometry::{Formula, Math, ValueKind};

use super::{Lobe, Part, Shader, attribute, number, quick, spread, values, view};
use crate::{Call, Data, NodeCode};

pub(super) const CODES: &[NodeCode] = &[
    quick("look_hair", hair),
    quick("look_strand", |_| {
        let along = attribute("sh_strand_tangent", [0.0; 3]);
        let eye = view();
        let aside = &eye - &along * eye.dot(&along);
        values([
            Formula::attribute("sh_strand", ValueKind::Yes, [0.0; 3]),
            number("sh_strand_intercept", 0.0),
            number("sh_strand_length", 0.0),
            number("sh_strand_thickness", 0.0),
            aside.unit(),
            number("sh_strand_random", 0.0),
        ])
    }),
];

/// How much light dies away in hair that together has this color, by how rough one is around it: Chiang 2016, the fit at its end.
fn by_color(color: &Formula, rough: &Formula) -> Formula {
    let one = color.max(1e-5).math(Math::Logarithm) / fit(rough);
    &one * &one
}

fn fit(rough: &Formula) -> Formula {
    let fit = [0.245, 5.574, -10.73, 2.532, -0.215, 5.969];
    fit.into_iter().fold(Formula::number(0.0), |sum, x| sum * rough + x)
}

impl Part {
    /// For whoever knows only surfaces: hair as one that has the color of many together. Its numbers mean something else than their names say.
    pub fn hair_as_surface(&self) -> Option<Part> {
        let of = |name| self.has.iter().find(|(n, _)| *n == name).map(|(_, f)| f);
        let color = match self.lobe {
            Lobe::HairReflection | Lobe::HairTransmission => 1.0.into(),
            Lobe::HairChiang | Lobe::HairHuang => {
                let dies = of("base_color")?.max(0.0).math(Math::Root);
                (dies * fit(of("coat_roughness")?) * -1.0).math(Math::Exponent)
            }
            _ => return None,
        };
        Some(Part {
            much: self.much.clone(),
            lobe: Lobe::All,
            thin: false,
            has: vec![("base_color", color.sized(3)), ("roughness", of("roughness")?.clone())],
        })
    }
}

fn hair(call: &Call) -> Result<Vec<Data>> {
    let lobe = match call.word("model") {
        "chiang" => Lobe::HairChiang,
        "reflection" => Lobe::HairReflection,
        "transmission" => Lobe::HairTransmission,
        _ => Lobe::HairHuang,
    };
    let older = matches!(lobe, Lobe::HairReflection | Lobe::HairTransmission);
    let random = call.wired("random", ValueKind::Number);
    let random = random.unwrap_or_else(|| number("sh_strand_random", 0.5));
    // from hair to hair: a part less or more
    let differs = |id| match call.wired(id, ValueKind::Number).is_none() && call.number(id) == 0.0 {
        true => 1.0.into(),
        false => 1.0 + 2.0 * (&random - 0.5) * call.value(id).max(0.0).min(1.0),
    };
    let factor = if older { 1.0.into() } else { differs("random_roughness") };
    let rough = call.value("roughness") * &factor;
    let around = match lobe {
        Lobe::HairHuang => rough.clone(),
        _ => call.value("radial_roughness") * &factor,
    };
    let mut has: Vec<(&'static str, Formula)> = ["normal", "tangent"]
        .into_iter()
        .filter_map(|id| Some((id, call.wired(id, ValueKind::Vector)?)))
        .collect();
    has.extend([
        ("roughness", rough),
        ("coat_roughness", around.clone()),
        ("anisotropic_rotation", call.value("offset") * 1f64.to_radians()),
    ]);
    let mut much = spread(&1.0.into());
    if older {
        much = call.color("colour");
    } else {
        let dies = match call.word("coloring") {
            "absorption" => call.color("absorption"),
            "melanin" => {
                let melanin = call.value("melanin") * differs("random_color");
                // from numbers that look evenly spaced to how much there is
                let melanin = -(1.0 - melanin).max(1e-4).math(Math::Logarithm);
                let red = call.value("melanin_redness").max(0.0).min(1.0);
                let pigment = |by: [f64; 3]| Formula::fixed(&by, ValueKind::Color);
                let brown = pigment([0.506, 0.841, 1.653]) * (&melanin * (1.0 - &red));
                brown + pigment([0.343, 0.733, 1.924]) * (melanin * red) + by_color(&call.color("tint"), &around)
            }
            _ => by_color(&call.color("colour"), &around),
        };
        has.extend([("base_color", dies.named(ValueKind::Color)), ("ior", call.value("ior"))]);
    }
    if lobe == Lobe::HairChiang {
        has.push(("coat_weight", call.value("coat")));
    }
    if lobe == Lobe::HairHuang {
        let parts = ["reflection", "transmission", "secondary"].map(|id| call.value(id));
        has.push(("specular_tint", Formula::join(parts)));
        has.push(("sheen_roughness", call.value("aspect")));
        // which way the wide side of a flat one faces
        if call.wired("normal", ValueKind::Vector).is_none() {
            has.push(("normal", attribute("sh_strand_normal", [0.0; 3])));
        }
    }
    Shader {
        parts: vec![Part {
            much,
            lobe,
            thin: false,
            has,
        }],
        ..Default::default()
    }
    .data()
}
