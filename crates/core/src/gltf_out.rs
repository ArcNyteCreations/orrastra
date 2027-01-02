// SPDX-License-Identifier: GPL-3.0-or-later
//! A material of the scene as a file of glTF.

use std::collections::HashMap;
use std::io::Write;
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Context, Result};
use orrastra_exchange::{Channel, Gives, Lies, Material as Theirs, Outside, Picture, SeeThrough, Shown};
use orrastra_geometry::{Bench, Formula, Math, ValueKind};
use orrastra_nodes::Results;
use orrastra_scene::{FROM_FILE, Map, Material, Scene, Value};

use crate::surface::{Surface, bound, by_place, lay};

/// Pictures are so large at most when nobody says how large.
const LARGEST: usize = 4096;
const SMALLEST: usize = 64;
/// Without a picture to go by.
const USUAL: usize = 1024;
/// So many dots across are enough to tell how bright it gets.
const LOOK: usize = 256;

/// What a material becomes in a file, before anything is written.
pub struct Leaving {
    /// What it is called in the file.
    pub name: String,
    /// What of it goes out as pictures, in words.
    pub baked: Vec<&'static str>,
    /// What doesn't go along, in words.
    pub lost: Vec<String>,
    /// How many dots its pictures have across and down when nobody says so.
    pub size: [usize; 2],
    /// Its pattern goes by the place on the object.
    pub by_place: bool,
    numbers: HashMap<&'static str, Formula>,
    thin: bool,
    unlit: bool,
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

fn flat(f: &Formula) -> Option<Vec<f32>> {
    f.everywhere()
}

impl Leaving {
    /// What glTF makes of it.
    pub fn of(scene: &Scene, material: &Material, results: &Results) -> Result<Leaving> {
        let surface = Surface::of(scene, material, results)?;
        let it = |name: &str| surface.of_it(name);
        let mut lost = surface.lost.clone();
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
        lost.extend(bound(&differ));
        let varies = |name: &str| numbers.get(name).is_some_and(|f| flat(f).is_none());
        let baked = SHEETS
            .iter()
            .filter(|s| s.of.iter().any(|(name, _)| varies(name)))
            .map(|s| s.name);
        let size = match Formula::sees(&differ).picture {
            [0, 0] => [USUAL; 2],
            size => size.map(|x| x.clamp(SMALLEST, LARGEST)),
        };
        let told = material.all().map(FROM_FILE);
        let kept = told
            .and_then(|told| told.map("kept"))
            .map(|kept| goes_on(kept, &mut lost));
        Ok(Leaving {
            name: material.label().map_or_else(|| "material".into(), |l| l.to_string()),
            baked: baked.collect(),
            lost,
            size,
            by_place: by_place(&differ),
            numbers,
            thin: surface.thin,
            unlit,
            kept: kept.flatten(),
        })
    }

    /// The bytes of the file, with pictures of so many dots across and down.
    pub fn write(mut self, bench: &Bench, size: [usize; 2]) -> Result<Vec<u8>> {
        let varies = |name: &str| self.numbers.get(name).filter(|f| flat(f).is_none());
        // the middle of what a picture can't hold, and the most of what is counted from it
        let mut look: Vec<(&'static str, Formula)> = vec![];
        for (name, f) in &self.numbers {
            if varies(name).is_some() && ["ior", "film_ior", "glow", "film", "opacity", "color"].contains(name) {
                look.push((name, f.clone()));
            }
        }
        let (mut most, mut sums): (HashMap<&str, f32>, HashMap<&str, f64>) = Default::default();
        let mut mixed = false;
        if !look.is_empty() {
            let all: Vec<Formula> = look.iter().map(|(_, f)| f.clone()).collect();
            lay(bench, size.map(|x| x.min(LOOK)), &all, |_, made| {
                for ((name, _), all) in look.iter().zip(made) {
                    let all = all.iter().filter(|x| x.is_finite());
                    let (high, sum) = all.fold((0.0f32, 0.0), |(high, sum), x| (high.max(*x), sum + f64::from(*x)));
                    let old = most.entry(name).or_insert(0.0);
                    *old = old.max(high);
                    *sums.entry(name).or_insert(0.0) += sum;
                }
                Ok(())
            })?;
        }
        if self.unlit && most.get("color").is_some_and(|most| *most > WHITE) {
            // brighter than white in places, which only now is known
            let black = || Formula::fixed(&[0.0; 3], ValueKind::Color);
            let light = self.numbers.insert("color", black()).expect("it glows");
            self.numbers.insert("glow", light);
            self.numbers.insert("specular", 0.0.into());
            self.unlit = false;
            return self.write(bench, size);
        }
        let dots = size.iter().map(|x| *x.min(&LOOK) as f64).product::<f64>();
        let number = |name: &str| -> [f32; 3] {
            let all = self
                .numbers
                .get(name)
                .and_then(flat)
                .unwrap_or_else(|| match sums.get(name) {
                    Some(sum) if name.ends_with("ior") => vec![(sum / dots) as f32],
                    _ => vec![1.0],
                });
            std::array::from_fn(|k| all.get(k).or(all.first()).copied().unwrap_or(0.0))
        };
        let one = |name: &str| f64::from(number(name)[0]);
        // brighter than white, or in nanometers: the picture goes up to 1
        let by = |name: &str| most.get(name).copied().unwrap_or(1.0).max(1e-6);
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
        let files: Vec<Grows> = used.iter().map(|_| Grows::default()).collect();
        if !used.is_empty() {
            let mut writers = vec![];
            for (sheet, file) in used.iter().zip(&files) {
                let mut encoder = png::Encoder::new(file.clone(), size[0] as u32, size[1] as u32);
                let four = sheet.of.len() == 4;
                encoder.set_color(if four {
                    png::ColorType::Rgba
                } else {
                    png::ColorType::Rgb
                });
                encoder.set_depth(png::BitDepth::Eight);
                if sheet.screen {
                    encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
                }
                writers.push(encoder.write_header()?.into_stream_writer()?);
            }
            lay(bench, size, &all, |_, made| {
                for (sheet, writer) in used.iter().zip(&mut writers) {
                    let wide = sheet.of.len().max(3);
                    let dots = made[0].len() / all[0].size();
                    let mut bytes = vec![255u8; wide * dots];
                    for (k, (name, which)) in sheet.of.iter().enumerate() {
                        let Some(at) = asked.iter().position(|a| a == name) else {
                            continue;
                        };
                        let (each, scale) = (all[at].size(), scale(name));
                        let screen = sheet.screen && k < 3;
                        for (to, from) in bytes[k..].iter_mut().step_by(wide).zip(made[at].chunks_exact(each)) {
                            let x = (from[*which % each] / scale).clamp(0.0, 1.0); // none is 0
                            let x = if screen { on_screen(x) } else { x };
                            *to = (x * 255.0 + 0.5) as u8;
                        }
                    }
                    if sheet.name == "color" {
                        mixed |= bytes.as_chunks::<4>().0.iter().any(|dot| dot[3] != 0 && dot[3] != 255);
                    }
                    writer.write_all(&bytes)?;
                }
                Ok(())
            })?;
            writers.into_iter().try_for_each(|w| w.finish())?;
        }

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
            name: self.name.as_str().into(),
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
            .zip(files.iter().map(Grows::take))
            .collect();
        orrastra_exchange::written(&of, &files).context("the material can't be written")
    }
}

/// Bytes that are written in one place and taken in another.
#[derive(Clone, Default)]
struct Grows(Arc<Mutex<Vec<u8>>>);

impl Grows {
    fn take(&self) -> Vec<u8> {
        std::mem::take(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl Write for Grows {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// How screens have light from 0 to 1.
fn on_screen(x: f32) -> f32 {
    if x <= 0.003_130_8 {
        x * 12.92
    } else {
        1.055 * x.powf(1.0 / 2.4) - 0.055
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
