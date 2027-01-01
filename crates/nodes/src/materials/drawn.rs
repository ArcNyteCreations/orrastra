// SPDX-License-Identifier: GPL-3.0-or-later
//! Looks as in drawn films: light in steps, lines around things, and which rays see a thing at all. The method is the one Arc System Works
//! told of for Guilty Gear Xrd (Motomura, GDC 2015).

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Result, ensure};
use orrastra_geometry::{Compare, Formula, Rays, RowMath, ValueKind};

use super::{Lobe, Part, Shader, attribute, faces, matt, number, shader, spread, view};
use crate::values::{clamped, color, mixed, quick, values};
use crate::{Call, Data, NodeCode};

/// Lines drawn around whatever has them, and along its folds and sharp edges.
#[derive(Clone, Debug, PartialEq)]
pub struct Lines {
    pub color: [f64; 3],
    /// In pixels of a picture 1080 high.
    pub width: f64,
    /// Where it ends against other things.
    pub outline: bool,
    /// Where one part stands this far in front of another, in meters. 0: none.
    pub inner: f64,
    /// The angle between two faces that has a line, in degrees.
    pub crease: f64,
    /// What counts as one thing: [`TOGETHER`].
    pub together: u8,
    /// What has the same number is one thing, by the last of [`TOGETHER`].
    pub number: u32,
    /// The picture has just this color, whatever the exposure.
    pub steady: bool,
}

pub const TOGETHER: [&str; 3] = ["each object", "each look", "same number"];

/// Which rays see whatever has this.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unseen {
    /// Not seen by these, by the names of [`RAYS`].
    pub by: Vec<&'static str>,
    pub holdout: bool,
    pub shadow_catcher: bool,
    /// Names of lamps. Empty: all.
    pub lit_by: String,
    pub shadows_from: String,
}

/// The settings of Ray Visibility, and what a formula reads to know such a ray.
pub const RAYS: [(&str, &str); 6] = [
    ("ray_camera", "sh_camera"),
    ("ray_diffuse", "sh_diffuse"),
    ("ray_glossy", "sh_glossy"),
    ("ray_transmission", "sh_transmission"),
    ("ray_volume", "sh_volume"),
    ("ray_shadow", "sh_shadow"),
];

impl Unseen {
    pub(super) fn with(mut self, other: Unseen) -> Unseen {
        self.by.extend(other.by);
        self.holdout |= other.holdout;
        self.shadow_catcher |= other.shadow_catcher;
        for (to, from) in [
            (&mut self.lit_by, other.lit_by),
            (&mut self.shadows_from, other.shadows_from),
        ] {
            if !from.is_empty() {
                *to = from;
            }
        }
        self
    }
}

impl Shader {
    /// With its lines, and with what doesn't see it, worked into its light. `gain`: what a color is multiplied by so that the exposure
    /// leaves it as it was picked.
    pub fn drawn(&self, gain: f64) -> Shader {
        let mut made = self.filled(&HashMap::from([(Arc::from("film_gain"), Formula::number(gain))]));
        if let Some(lines) = made.lines.take().filter(|l| l.width > 0.0) {
            let given = [lines.width, lines.inner, lines.crease.to_radians().cos()].map(Formula::number);
            let how = Rays::Line {
                outline: lines.outline,
                together: lines.together,
            };
            let line = sent(how, &given.each_ref(), ValueKind::Number);
            let ink = Formula::fixed(&lines.color, ValueKind::Color) * (&line * if lines.steady { gain } else { 1.0 });
            made = made.times(&(1.0 - &line));
            made.glow = Some(color(match made.glow {
                Some(glow) => glow + ink,
                None => ink,
            }));
        }
        let unseen = std::mem::take(&mut made.unseen);
        let is = |name| number(name, 0.0).named(ValueKind::Number);
        if unseen.holdout {
            made = made.times(&(1.0 - is("sh_camera")));
            let hole = is("sh_camera");
            made.hole = Some(made.hole.map_or(hole.clone(), |h| h + hole));
        }
        let hidden = RAYS.iter().filter(|(id, _)| unseen.by.contains(id));
        let hidden = hidden.map(|(_, name)| is(name)).reduce(|a, b| a.max(b));
        if let Some(hidden) = hidden {
            made = made.times(&(1.0 - &hidden));
            let through = color(spread(&hidden));
            made.open = Some(made.open.map_or(through.clone(), |open| open + through));
        }
        made
    }
}

pub(super) fn sent(how: Rays, from: &[&Formula], kind: ValueKind) -> Formula {
    Formula::rows(RowMath::Rays(how), from, kind)
}

pub(crate) const CODES: &[NodeCode] = &[
    quick("look_ao", |call| {
        let how = Rays::Open {
            rays: call.number("samples") as u8,
            inside: call.on("inside"),
            own: call.on("own"),
        };
        let open = sent(how, &[&faces(call), &call.value("distance")], ValueKind::Number);
        values([open.clone(), color(call.color("colour") * open)])
    }),
    quick("look_bevel", |call| {
        let rays = call.number("samples") as u8;
        let n = faces(call);
        let round = sent(Rays::Rounded { rays }, &[&n, &call.value("radius")], ValueKind::Vector);
        values([round.clone(), clamped(&(1.0 - round.dot(&n))) * 4.0])
    }),
    quick("look_cel", cel),
    quick("look_lamp", |call| {
        let lamp = Lamp::of(call, "light")?;
        let way = lamp.begins();
        let far = lamp.sun().choose(&1e10.into(), &way.length());
        let color = Formula::attribute(&format!("lamp{}_colour", lamp.0), ValueKind::Color, [0.0; 3]);
        values([color, lamp.place(), lamp.way(), far])
    }),
    quick("look_light", |call| {
        let shine = call.word("kind") == "glossy";
        let [light, rough, soft] = [call.whole("light"), call.value("roughness"), call.value("softness")];
        let made = lit(shine, &light, &faces(call), &rough, &soft);
        let light = Formula::join([0, 1, 2].map(|k| made.pick(k))).named(ValueKind::Color);
        values([light.clone(), made.pick(3), light.to(ValueKind::Number)])
    }),
    quick("look_lines", |call| {
        let mut made = shader(call, "shader");
        let together = TOGETHER.iter().position(|t| *t == call.word("together"));
        made.lines = Some(Lines {
            color: call.numbers("colour"),
            width: call.number("width"),
            outline: call.on("outline"),
            inner: call.number("inner"),
            crease: call.number("crease"),
            together: together.unwrap_or(0) as u8,
            number: call.number("number") as u32,
            steady: call.on("steady"),
        });
        made.data()
    }),
    quick("look_ray", |call| {
        let from = call.place("from");
        let way = call.wired("direction", ValueKind::Vector).unwrap_or_else(super::normal);
        let (far, own) = (call.value("length"), call.on("own"));
        let ask = |asks_own, kind| sent(Rays::Ahead { own, asks_own }, &[&from, &way, &far], kind);
        let met = ask(false, ValueKind::Rotation);
        let hit = met.pick(3).is(Compare::GreaterEqual, 0.0);
        let far = hit.choose(&met.pick(3), &far);
        let there = (&from + way.unit() * &far).named(ValueKind::Vector);
        let faces = Formula::join([0, 1, 2].map(|k| met.pick(k))).named(ValueKind::Vector);
        let own = ask(true, ValueKind::Number).is(Compare::Greater, 0.5);
        values([hit, far, there, faces, own])
    }),
    quick("look_seen", |call| {
        let mut made = shader(call, "shader");
        made.unseen = Unseen {
            by: RAYS.iter().map(|(id, _)| *id).filter(|id| !call.on(id)).collect(),
            holdout: call.on("holdout"),
            shadow_catcher: call.on("shadow_catcher"),
            lit_by: call.word("lit_by").into(),
            shadows_from: call.word("shadows_from").into(),
        };
        made.data()
    }),
];

/// The light of a lamp (below 0: of all) on a white surface, and how much of it is no shadow.
fn lit(shine: bool, which: &Formula, n: &Formula, rough: &Formula, soft: &Formula) -> Formula {
    sent(Rays::Lit { shine }, &[which, n, rough, soft], ValueKind::Rotation)
}

/// One lamp of the scene, by its number.
struct Lamp(u32);

impl Lamp {
    fn of(call: &Call, id: &str) -> Result<Lamp> {
        ensure!(
            call.any(id).is_none(),
            "Choose the lamp with the setting; a wire can't change it from place to place"
        );
        Ok(Lamp(call.number(id) as u32))
    }

    /// Where it is, or for the sun the way to it.
    fn place(&self) -> Formula {
        attribute(&format!("lamp{}_place", self.0), [0.0, 0.0, 1.0])
    }

    fn sun(&self) -> Formula {
        number(&format!("lamp{}_sun", self.0), 0.0).is(Compare::Greater, 0.5)
    }

    fn begins(&self) -> Formula {
        self.place() - Formula::place()
    }

    fn way(&self) -> Formula {
        let way = self.sun().choose(&self.place(), &self.begins().unit());
        way.named(ValueKind::Vector)
    }
}

/// Light and shadow as flat colors with a hard edge between them. The camera and mirrors see just these colors; what is around gets light
/// from a matt surface.
fn cel(call: &Call) -> Result<Vec<Data>> {
    let n = faces(call).unit();
    let one = || Formula::number(1.0);
    let zero = || Formula::number(0.0);
    let (half, hard) = (0.5.into(), 0.0.into());
    let (light, shadow, way) = match call.word("light") {
        "all lamps" => {
            let all = lit(false, &(-1.0).into(), &n, &half, &hard);
            let color = Formula::join([0, 1, 2].map(|k| all.pick(k))).named(ValueKind::Color);
            let bright = color.to(ValueKind::Number);
            (&bright / (&bright + call.value("middle")), one(), n.clone())
        }
        other => {
            let (way, open) = if other == "a direction" {
                let set = || Formula::vector(call.numbers("way"));
                let way = call.wired("direction", ValueKind::Vector).unwrap_or_else(set).unit();
                let from = Formula::place();
                let how = Rays::Ahead {
                    own: false,
                    asks_own: false,
                };
                let met = sent(how, &[&from, &way, &1e4.into()], ValueKind::Rotation);
                (way, met.pick(3).is(Compare::Less, 0.0))
            } else {
                let lamp = Lamp::of(call, "lamp")?;
                let met = lit(false, &f64::from(lamp.0).into(), &n, &half, &hard);
                (lamp.way().unit(), met.pick(3).is(Compare::Greater, 0.5))
            };
            let shadow = open.choose(&one(), &(1.0 - call.value("cast")));
            (n.dot(&way) * 0.5 + 0.5, shadow, way)
        }
    };
    let light = light + call.value("bias");
    let soft = call.value("soft").max(1e-5);
    let step = |at: &Formula| {
        let t = clamped(&((&light - at + &soft) / (2.0 * &soft)));
        &t * &t * (3.0 - 2.0 * &t)
    };
    let none = |f: &Formula| f.everywhere().is_some_and(|x| x[0] == 0.0);
    let lit = step(&call.value("edge")) * shadow;
    let mut made = call.color("shade");
    let deep = call.value("deep_edge");
    if !none(&deep) {
        let much = deep.is(Compare::Greater, 0.0).choose(&step(&deep), &one());
        made = mixed(&call.color("deep"), &made, &much);
    }
    made = mixed(&made, &call.color("colour"), &lit);
    let eye = view();
    let size = call.value("shine_size");
    if !none(&size) {
        let middle = n.dot(&(way + &eye).unit());
        let there = middle.is(Compare::Greater, 1.0 - &size * &size * 0.5);
        let there = there.is(Compare::And, size.is(Compare::Greater, 0.0));
        made = mixed(&made, &call.color("shine"), &there.choose(&lit, &zero()));
    }
    let rim = call.value("rim_width");
    if !none(&rim) {
        let there = n.dot(&eye).abs().is(Compare::Less, rim);
        made = mixed(&made, &call.color("rim"), &there.choose(&lit, &zero()));
    }
    // the picture shows the picked colors, whatever the exposure
    let gain = if call.on("steady") {
        number("film_gain", 1.0)
    } else {
        one()
    };
    let real = number("sh_diffuse", 0.0).is(Compare::Greater, 0.5);
    let drawn = real.choose(&zero(), &one());
    let mut has = vec![
        ("base_color", call.color("colour")),
        ("roughness", one()),
        ("normal", n),
    ];
    has.extend(matt());
    Shader {
        parts: vec![Part {
            much: spread(&(1.0 - &drawn)),
            lobe: Lobe::All,
            thin: false,
            has,
        }],
        glow: Some(color(made * (drawn * call.number("strength") * gain))),
        ..Default::default()
    }
    .data()
}
