// SPDX-License-Identifier: GPL-3.0-or-later
//! A material of the scene as a file of glTF.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result};
use orrastra_exchange::{Channel, Gives, Lies, Material as Theirs, Outside, Picture, SeeThrough, Shown};
use orrastra_geometry::{Bench, Formula, Math, ValueKind};
use orrastra_scene::{FROM_FILE, Map, Material, Value};

use crate::leaving::{Files, Told, flat};
use crate::sheets::{self, range};
use crate::surface::Surface;

#[derive(Clone)]
pub(crate) struct Gltf {
    numbers: HashMap<&'static str, Formula>,
    thin: bool,
    unlit: bool,
    /// The color that is left after so many meters.
    inside: ([f32; 3], f64),
    splits: f64,
    kept: Option<String>,
}

/// What a color can say at most, and what gets lost in working it out.
const WHITE: f32 = 1.0001;

/// A picture of the file: what its four channels are, by the name of a number and which of it. `screen`: its colors are as screens have them.
struct Sheet {
    name: &'static str,
    screen: bool,
    of: &'static [(&'static str, usize)],
}

const fn sheet(name: &'static str, screen: bool, of: &'static [(&'static str, usize)]) -> Sheet {
    Sheet { name, screen, of }
}

/// Where glTF wants each number. An empty name is a channel that says nothing.
const SHEETS: [Sheet; 11] = [
    sheet(
        "color",
        true,
        &[("color", 0), ("color", 1), ("color", 2), ("opacity", 0)],
    ),
    sheet(
        "roughness and metal",
        false,
        &[("", 0), ("roughness", 0), ("metallic", 0)],
    ),
    sheet("bumps", false, &[("normal", 0), ("normal", 1), ("normal", 2)]),
    sheet("glow", true, &[("glow", 0), ("glow", 1), ("glow", 2)]),
    sheet("coat", false, &[("coat", 0), ("coat_roughness", 0), ("", 0)]),
    sheet("glass", false, &[("clear", 0)]),
    sheet("light from behind", false, &[("", 0), ("", 0), ("", 0), ("behind", 0)]),
    sheet(
        "shine",
        true,
        &[
            ("specular_color", 0),
            ("specular_color", 1),
            ("specular_color", 2),
            ("specular", 0),
        ],
    ),
    sheet(
        "sheen",
        true,
        &[("sheen", 0), ("sheen", 1), ("sheen", 2), ("sheen_roughness", 0)],
    ),
    sheet("brushing", false, &[("brushed", 0), ("brushed", 1), ("brushed", 2)]),
    sheet("film", false, &[("", 0), ("film", 0), ("", 0)]),
];

impl Gltf {
    /// What glTF makes of it.
    pub fn told(surface: &Surface, material: &Material) -> Told {
        let it = |name: &str| surface.of_it(name);
        let mut lost: Vec<String> = vec![];
        let mut numbers: HashMap<&'static str, Formula> = HashMap::new();
        let share = |f: Formula| f.max(0.0).min(1.0);
        let dark = |name: &str| surface.is(name, 0.0);

        let glow = it("emission_color").max(0.0);
        let glows = flat(&glow).is_none_or(|all| all.iter().any(|x| *x > 0.0));
        // nothing but light of its own: a sign, a cartoon, a sky. A color can't say what is brighter than white
        let unlit = glows
            && flat(&glow).is_none_or(|all| all.iter().all(|x| *x <= WHITE))
            && [
                "base_color",
                "specular_ior_level",
                "transmission_weight",
                "coat_weight",
                "sheen_weight",
                "metallic",
            ]
            .iter()
            .all(|name| dark(name));

        let (metallic, clear) = (share(it("metallic")), share(it("transmission_weight")));
        numbers.insert("color", share(it("base_color")));
        numbers.insert("opacity", share(it("alpha")));
        numbers.insert("metallic", metallic.clone());
        numbers.insert("clear", clear);
        numbers.insert("glow", glow);

        // as rough across the grain as it is here, and as far stretched
        let (rough, brushed) = (share(it("roughness")), share(it("anisotropic")));
        if dark("anisotropic") {
            numbers.insert("roughness", rough);
        } else {
            let less = (1.0 - brushed * 0.9).math(Math::Root);
            let (across, along) = (&rough * &rough * &less, &rough * &rough / &less);
            let along = along.min(1.0);
            let far = share((along - &across) / (1.0 - &across).max(1e-6)).math(Math::Root);
            numbers.insert("roughness", across.math(Math::Root));
            let turn = it("anisotropic_rotation") * std::f64::consts::TAU;
            let way = Formula::join([
                turn.math(Math::Cosine) * 0.5 + 0.5,
                turn.math(Math::Sine) * 0.5 + 0.5,
                far,
            ]);
            numbers.insert("brushed", way);
        }

        // glTF can take shine away but adds none: what is above goes into the IOR
        let (level, ior) = (it("specular_ior_level").max(0.0) * 2.0, it("ior").max(1.0));
        let bent = (&ior - 1.0) / (&ior + 1.0);
        let root = (&bent * &bent * level.max(1.0)).min(0.999).math(Math::Root);
        let more = flat(&level).is_some_and(|all| all[0] > 1.0);
        numbers.insert("ior", if more { (&root + 1.0) / (1.0 - &root) } else { ior });
        numbers.insert("specular", share(level));
        numbers.insert("specular_color", share(it("specular_tint")));

        let coat = share(it("coat_weight"));
        numbers.insert("coat", coat);
        numbers.insert("coat_roughness", share(it("coat_roughness")));
        let sheen = it("sheen_tint") * it("sheen_weight");
        numbers.insert("sheen", share(sheen));
        numbers.insert("sheen_roughness", share(it("sheen_roughness")));
        let film = it("thin_film_thickness").max(0.0);
        let has_film = flat(&film).is_none_or(|all| all[0] > 0.0);
        numbers.insert("film", film);
        numbers.insert("film_ior", it("thin_film_ior").max(1.0));
        // what goes on through a thin wall, and not what it throws back
        let behind = (it("subsurface_anisotropy") + 1.0) * 0.5 * it("subsurface_weight");
        numbers.insert("behind", if surface.thin { share(behind) } else { 0.0.into() });
        if let Some(n) = surface.normal() {
            let [x, y, z] = n.picks();
            numbers.insert("normal", Formula::join([x, y, z.max(0.0)]) * 0.5 + 0.5);
        }

        let (mut inside, mut splits) = (([1.0; 3], 0.0), 0.0);
        if !surface.thin && !dark("transmission_weight") && !unlit {
            let depth = flat(&it("transmission_depth")).map_or(0.0, |all| f64::from(all[0]));
            let color = flat(&numbers["color"]).filter(|c| c.len() == 3);
            let all = flat(&numbers["clear"]).is_some_and(|all| all[0] > 0.89);
            match color {
                Some(color) if all && depth > 0.0 => {
                    inside = ([color[0], color[1], color[2]], depth);
                    numbers.insert("color", Formula::fixed(&[1.0; 3], ValueKind::Color));
                }
                _ if !dark("transmission_depth") => {
                    lost.push("that its glass deepens its color with thickness".into());
                }
                _ => {}
            }
            if !dark("transmission_depth") && !dark("transmission_scatter") {
                lost.push("the milk in its glass".into());
            }
            let abbe = it("transmission_dispersion_abbe_number").max(1.0);
            match flat(&(it("transmission_dispersion_scale") * 20.0 / abbe)) {
                Some(all) => splits = f64::from(all[0].max(0.0)),
                None => lost.push("the rainbows of its glass, which differ from place to place".into()),
            }
        }

        let coated = !dark("coat_weight");
        let clear = !dark("transmission_weight");
        for (is, what) in [
            (
                !surface.thin && !dark("subsurface_weight"),
                "light that goes under its surface",
            ),
            (
                !dark("diffuse_roughness") && !surface.is("metallic", 1.0),
                "the chalky roughness of its color",
            ),
            (coated && !surface.is("coat_tint", 1.0), "the tint of its coat"),
            (
                clear && more,
                "how little its glass bends light: for so much shine its IOR goes up",
            ),
            (
                coated && !surface.is("coat_ior", 1.5),
                "the IOR of its coat: it goes out as 1.5",
            ),
            (
                !dark("metallic") && !surface.is("specular_tint", 1.0),
                "the color at the edge of its metal",
            ),
        ] {
            if is && !unlit {
                lost.push(what.into());
            }
        }
        for (name, is, what) in [
            ("ior", true, "that its IOR differs from place to place"),
            (
                "film_ior",
                has_film,
                "that the IOR of its film differs from place to place",
            ),
        ] {
            if is && flat(&numbers[name]).is_none() {
                lost.push(what.into());
            }
        }

        let none = ["coat", "clear", "behind", "film"].into_iter().filter(|name| {
            let zero = flat(&numbers[name]).is_some_and(|all| all[0] <= 0.0);
            zero || unlit
        });
        let none: Vec<&str> = none.collect();
        for name in none {
            numbers.insert(name, 0.0.into());
            if name == "coat" {
                numbers.insert("coat_roughness", 0.0.into());
            }
        }
        let no_sheen = flat(&numbers["sheen"]).is_some_and(|all| all.iter().all(|x| *x <= 0.0));
        if no_sheen || unlit {
            numbers.insert("sheen", Formula::fixed(&[0.0; 3], ValueKind::Color));
            numbers.insert("sheen_roughness", 0.0.into());
        }
        if unlit {
            let light = numbers.remove("glow").expect("it glows");
            numbers.insert("color", light);
            numbers.insert("roughness", 1.0.into());
            numbers.insert("specular", 1.0.into());
            numbers.insert("specular_color", Formula::fixed(&[1.0; 3], ValueKind::Color));
            numbers.insert("ior", 1.5.into());
            numbers.remove("normal");
            numbers.remove("brushed");
        }

        let differ: Vec<Formula> = numbers.values().filter(|f| flat(f).is_none()).cloned().collect();
        let varies = |name: &str| numbers.get(name).is_some_and(|f| flat(f).is_none());
        let baked = SHEETS
            .iter()
            .filter(|s| s.of.iter().any(|(name, _)| varies(name)))
            .map(|s| s.name.to_owned());
        let baked = baked.collect();
        if !surface.open.is_empty() {
            let brushed = surface.open.get("coat_roughness_anisotropy");
            if !none_coat(&numbers) && brushed.is_some_and(|f| flat(f).is_none_or(|all| all[0] != 0.0)) {
                lost.push("the brushing of its coat".into());
            }
        }
        let told = material.all().map(FROM_FILE);
        let kept = told
            .and_then(|told| told.map("kept"))
            .map(|kept| goes_on(kept, &mut lost));
        Told {
            differ,
            baked,
            lost,
            what: Box::new(Gltf {
                numbers,
                thin: surface.thin,
                unlit,
                inside,
                splits,
                kept: kept.flatten(),
            }),
        }
    }
}

fn none_coat(numbers: &HashMap<&'static str, Formula>) -> bool {
    flat(&numbers["coat"]).is_some_and(|all| all[0] <= 0.0)
}

impl Files for Gltf {
    #[cfg(test)]
    fn color(&self) -> Formula {
        self.numbers["color"].clone()
    }

    /// One file with all in it.
    fn files(&self, name: &str, path: &Path, bench: &Bench, size: [usize; 2]) -> Result<Vec<(PathBuf, Vec<u8>)>> {
        let varies = |name: &str| self.numbers.get(name).filter(|f| flat(f).is_none());
        // the middle of what a picture can't hold, and the most of what is counted from it
        let look: Vec<&'static str> = ["ior", "film_ior", "glow", "film", "color"]
            .into_iter()
            .filter(|name| varies(name).is_some())
            .collect();
        let all: Vec<Formula> = look.iter().map(|name| self.numbers[name].clone()).collect();
        let found: HashMap<&str, (f32, f32)> = look.into_iter().zip(range(bench, size, &all)?).collect();
        if self.unlit && found.get("color").is_some_and(|(most, _)| *most > WHITE) {
            // brighter than white in places, which only now is known
            let mut lit = self.clone();
            let black = Formula::fixed(&[0.0; 3], ValueKind::Color);
            let light = lit.numbers.insert("color", black).expect("it glows");
            lit.numbers.extend([("glow", light), ("specular", 0.0.into())]);
            lit.unlit = false;
            return lit.files(name, path, bench, size);
        }
        let number = |name: &str| -> [f32; 3] {
            let all = self
                .numbers
                .get(name)
                .and_then(flat)
                .unwrap_or_else(|| match found.get(name) {
                    Some((_, middle)) if name.ends_with("ior") => vec![*middle],
                    _ => vec![1.0],
                });
            std::array::from_fn(|k| all.get(k).or(all.first()).copied().unwrap_or(0.0))
        };
        let one = |name: &str| f64::from(number(name)[0]);
        // brighter than white, or in nanometers: the picture goes up to 1
        let by = |name: &str| found.get(name).map_or(1.0, |f| f.0).max(1e-6);
        let scale = |name: &str| match name {
            "film" => by("film"),
            "glow" => by("glow").max(1.0),
            "color" if self.unlit => by("color").max(1.0),
            _ => 1.0,
        };

        let used: Vec<&Sheet> = SHEETS
            .iter()
            .filter(|s| s.of.iter().any(|(name, _)| varies(name).is_some()))
            .collect();
        let mut asked: Vec<&str> = vec![];
        for (name, _) in used.iter().flat_map(|s| s.of) {
            if varies(name).is_some() && !asked.contains(name) {
                asked.push(name);
            }
        }
        let all: Vec<Formula> = asked.iter().map(|name| self.numbers[name].clone()).collect();
        let sheets: Vec<sheets::Sheet> = (used.iter())
            .map(|sheet| sheets::Sheet {
                screen: sheet.screen,
                of: (sheet.of.iter())
                    .map(|(name, which)| Some((asked.iter().position(|a| a == name)?, *which, scale(name))))
                    .collect(),
            })
            .collect();
        let made = sheets::pictures(bench, size, &all, &sheets)?;
        let color = used.iter().position(|s| s.name == "color");
        let mixed = color.is_some_and(|at| made[at].1);

        let shown = |name: &str, channel: Channel| -> Option<Shown> {
            let sheet = used.iter().find(|s| s.of.iter().any(|(n, _)| *n == name))?;
            varies(name)?;
            Some(Shown {
                file: Default::default(),
                inside: Some(sheet.name.into()),
                outside: Outside::Repeat,
                channel,
                lies: Lies::default(),
                lies_alone: Lies::default(),
            })
        };
        let pictures = [
            (Gives::Clear, "clear", Channel::Red),
            (Gives::Behind, "behind", Channel::Alpha),
            (Gives::Specular, "specular", Channel::Alpha),
            (Gives::SpecularColor, "specular_color", Channel::All),
            (Gives::Coat, "coat", Channel::Red),
            (Gives::CoatRoughness, "coat_roughness", Channel::Green),
            (Gives::Sheen, "sheen", Channel::All),
            (Gives::SheenRoughness, "sheen_roughness", Channel::Alpha),
            (Gives::Film, "film", Channel::Green),
        ];
        let pictures = pictures.into_iter().filter_map(|(gives, name, channel)| {
            Some(Picture {
                gives,
                shown: shown(name, channel)?,
                by: f64::from(scale(name)),
                plus: 0.0,
            })
        });
        let glow = self.numbers.get("glow").map_or([0.0; 3], |_| number("glow"));
        let high = glow.into_iter().fold(1.0, f32::max);
        let brushed = self.numbers.contains_key("brushed");
        let turned = brushed && varies("brushed").is_none();
        let [x, y, far] = if turned { number("brushed") } else { [1.0, 0.5, 1.0] };
        let opacity = one("opacity");
        let of = Theirs {
            name: name.into(),
            color: number("color").map(|x| x.min(1.0)),
            opacity: if varies("opacity").is_some() { 1.0 } else { opacity },
            see_through: match varies("opacity") {
                Some(_) if !mixed => SeeThrough::Cut(0.5),
                Some(_) => SeeThrough::Mixed,
                None if opacity < 1.0 => SeeThrough::Mixed,
                None => SeeThrough::No,
            },
            metallic: one("metallic"),
            roughness: one("roughness"),
            ior: one("ior"),
            clear: one("clear"),
            inside: self.inside,
            splits: self.splits,
            thin: self.thin,
            behind: one("behind"),
            specular: one("specular"),
            specular_color: number("specular_color"),
            brushed: if brushed { f64::from(far) } else { 0.0 },
            brushed_turn: if turned {
                f64::from((y - 0.5).atan2(x - 0.5)) / std::f64::consts::TAU
            } else {
                0.0
            },
            coat: one("coat"),
            coat_roughness: one("coat_roughness"),
            sheen: number("sheen"),
            sheen_roughness: one("sheen_roughness"),
            film: match varies("film") {
                Some(_) => f64::from(scale("film")),
                None => one("film"),
            },
            film_ior: one("film_ior"),
            unlit: self.unlit,
            glow: glow.map(|x| x / high),
            glow_strength: f64::from(high) * f64::from(scale("glow")),
            color_picture: shown("color", Channel::All).or_else(|| shown("opacity", Channel::All)),
            rough_picture: shown("roughness", Channel::Green),
            metal_picture: shown("metallic", Channel::Blue),
            normal_picture: shown("normal", Channel::All),
            glow_picture: shown("glow", Channel::All),
            brushed_picture: shown("brushed", Channel::All),
            pictures: pictures.collect(),
            kept: self.kept.clone(),
            ..Theirs::default()
        };
        let files: Vec<(Arc<str>, Vec<u8>)> = used
            .iter()
            .map(|s| s.name.into())
            .zip(made.into_iter().map(|(bytes, _)| bytes))
            .collect();
        let bytes = orrastra_exchange::written(&of, &files).context("the material can't be written")?;
        Ok(vec![(path.to_owned(), bytes)])
    }
}

/// What a file said of it once and goes out again. What names pictures of that file stays here.
fn goes_on(kept: &Map, lost: &mut Vec<String>) -> Option<String> {
    fn names_pictures(of: &Value) -> bool {
        match of {
            Value::Map(all) => all.iter().any(|(name, of)| **name == *"picture" || names_pictures(of)),
            Value::List(all) => all.iter().any(names_pictures),
            _ => false,
        }
    }
    let mut out = Map::default();
    if kept.get("mtlx").or(kept.get("usd")).is_some() || kept.get("inputs").is_some() {
        lost.push("what its file said and is not shown here".into());
        return None;
    }
    if let Some(all) = kept.map("extensions") {
        let (stay, go): (Vec<_>, Vec<_>) = all.iter().partition(|(_, of)| names_pictures(of));
        lost.extend(
            stay.into_iter()
                .map(|(name, _)| format!("{name}, which names pictures of the file it came from")),
        );
        let go: Map = go.into_iter().map(|(name, of)| (name.clone(), of.clone())).collect();
        out.set("extensions", Value::Map(go));
    }
    if kept.get("occlusionTexture").is_some() {
        lost.push("its picture of shadows in corners, which is not used here".into());
    }
    if let Some(more) = kept.get("extras") {
        out.set("extras", more.clone());
    }
    Some(Value::Map(out).write_short())
}
