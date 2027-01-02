// SPDX-License-Identifier: GPL-3.0-or-later
//! A material of the scene as an OpenPBR surface: in a file of MaterialX with its pictures in a folder beside it, or in a package of USD
//! with all in one file.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Result;
use orrastra_exchange::mtlx::{Says, Wrote, written};
use orrastra_exchange::usd;
use orrastra_geometry::{Bench, Formula, MathTwo};
use orrastra_scene::{FROM_FILE, Map, Material};

use crate::leaving::{Files, Told, flat};
use crate::sheets::{self, Sheet, range};
use crate::surface::{NITS, OPEN_PBR, Surface};

const COLORS: [&str; 8] = [
    "base_color",
    "specular_color",
    "transmission_color",
    "transmission_scatter",
    "subsurface_color",
    "coat_color",
    "fuzz_color",
    "emission_color",
];
/// What isn't a share of something from 0 to 1.
const MORE: [&str; 11] = [
    "specular_weight",
    "specular_ior",
    "transmission_depth",
    "transmission_scatter_anisotropy",
    "transmission_dispersion_scale",
    "transmission_dispersion_abbe_number",
    "subsurface_scatter_anisotropy",
    "coat_ior",
    "thin_film_thickness",
    "thin_film_ior",
    "emission_luminance",
];
/// What the standard has beside the numbers that are known here.
const KEPT: [(&str, &str); 2] = [("subsurface_radius", "float"), ("subsurface_radius_scale", "color3")];
/// Where it faces, in a picture of the kind other programs read.
const NORMAL: &str = "geometry_normal";

pub(crate) struct OpenPbr {
    /// As a package of USD.
    package: bool,
    numbers: BTreeMap<&'static str, Formula>,
    thin: bool,
    /// What the file it came from said beside these: the input, its type, its value and its unit.
    kept: Vec<[String; 4]>,
}

/// The numbers of OpenPBR for a surface that is told otherwise.
fn told_anew(of: &Surface) -> BTreeMap<&'static str, Formula> {
    let it = |name: &str| of.of_it(name);
    let share = |name: &str| it(name).max(0.0).min(1.0);
    // as rough along and across as here; the standard stretches in another way than Blender
    let far = share("anisotropic") * 0.9;
    let less = 1.0 - &far;
    let both = (&less * 2.0 / (&less * &less + 1.0)).with(MathTwo::Power, 0.25);
    let film = it("thin_film_thickness").max(0.0);
    let color = share("base_color");
    // the color of glass comes at its surface and out of it again, or once from the way through it
    let depth = it("transmission_depth").max(0.0);
    let deep = flat(&depth).is_some_and(|all| all[0] > 0.0);
    // a color ends at 1, and what is brighter is more light
    let glow = it("emission_color").max(0.0);
    let bright = flat(&glow).map_or(1.0, |all| all.into_iter().fold(1.0, f32::max));
    BTreeMap::from([
        ("base_weight", 1.0.into()),
        (
            "transmission_color",
            if deep {
                color.clone()
            } else {
                color.math(orrastra_geometry::Math::Root)
            },
        ),
        ("transmission_depth", depth),
        ("transmission_scatter", share("transmission_scatter")),
        ("transmission_scatter_anisotropy", it("transmission_scatter_anisotropy")),
        (
            "transmission_dispersion_scale",
            it("transmission_dispersion_scale").max(0.0),
        ),
        (
            "transmission_dispersion_abbe_number",
            it("transmission_dispersion_abbe_number").max(1.0),
        ),
        ("subsurface_color", color.clone()),
        ("base_color", color),
        ("base_diffuse_roughness", share("diffuse_roughness")),
        ("base_metalness", share("metallic")),
        ("specular_weight", it("specular_ior_level").max(0.0) * 2.0),
        ("specular_color", it("specular_tint").max(0.0)),
        ("specular_roughness", (share("roughness") / both).min(1.0)),
        ("specular_roughness_anisotropy", far),
        ("specular_ior", it("ior").max(1.0)),
        ("transmission_weight", share("transmission_weight")),
        ("subsurface_weight", share("subsurface_weight")),
        ("subsurface_scatter_anisotropy", it("subsurface_anisotropy")),
        ("coat_weight", share("coat_weight")),
        ("coat_color", share("coat_tint")),
        ("coat_roughness", share("coat_roughness")),
        ("coat_ior", it("coat_ior").max(1.0)),
        ("coat_darkening", 0.0.into()),
        ("fuzz_weight", share("sheen_weight")),
        ("fuzz_color", share("sheen_tint")),
        ("fuzz_roughness", share("sheen_roughness")),
        ("thin_film_weight", film.min(1.0).math(orrastra_geometry::Math::Ceil)),
        ("thin_film_thickness", film / 1000.0),
        ("thin_film_ior", it("thin_film_ior").max(1.0)),
        ("emission_luminance", (NITS * f64::from(bright)).into()),
        ("emission_color", glow / f64::from(bright)),
        ("geometry_opacity", share("alpha")),
    ])
}

/// What the standard says where a file doesn't.
fn usual(name: &str) -> Option<Vec<f32>> {
    let setting = orrastra_scene::material_setting(&format!("openpbr.{name}"))?;
    let color = setting.default.numbers::<3>().map(|c| c.map(|x| x as f32).to_vec());
    color.or_else(|| Some(vec![setting.default.number()? as f32]))
}

fn is_black(f: &Formula) -> bool {
    flat(f).is_some_and(|all| all.iter().all(|x| *x <= 0.0))
}

impl OpenPbr {
    pub fn told(surface: &Surface, material: &Material, package: bool) -> Told {
        let mut lost = vec![];
        let mut numbers = match surface.open.is_empty() {
            true => told_anew(surface),
            false => (OPEN_PBR.iter())
                .filter_map(|name| {
                    let f = surface.open.get(name)?;
                    Some((
                        *name,
                        if MORE.contains(name) {
                            f.clone()
                        } else {
                            f.max(0.0).min(1.0)
                        },
                    ))
                })
                .collect(),
        };
        // what nothing is there of needs no more words
        for (weight, all) in [
            ("coat_weight", "coat_"),
            ("fuzz_weight", "fuzz_"),
            ("thin_film_weight", "thin_film_"),
            ("subsurface_weight", "subsurface_"),
            ("transmission_weight", "transmission_"),
            ("emission_color", "emission_"),
            ("emission_luminance", "emission_"),
        ] {
            if numbers.get(weight).is_none_or(is_black) {
                numbers.retain(|name, _| !name.starts_with(all));
            }
        }
        if let Some(n) = surface.normal() {
            let [x, y, z] = n.picks();
            numbers.insert(NORMAL, Formula::join([x, y, z.max(0.0)]) * 0.5 + 0.5);
        }
        if surface.open.is_empty() && !surface.is("anisotropic", 0.0) && !surface.is("anisotropic_rotation", 0.0) {
            lost.push("which way it is brushed".into());
        }
        if package {
            // in the order they are seen
            let more = [
                ("transmission_weight", "glass"),
                ("subsurface_weight", "light under its surface"),
                ("fuzz_weight", "sheen"),
                ("thin_film_weight", "thin film"),
                ("coat_color", "the color of its coat"),
            ];
            let more = more.into_iter().filter(|(name, _)| match (*name, numbers.get(*name)) {
                ("coat_color", Some(f)) => flat(f).is_none_or(|c| c.iter().any(|x| *x < 1.0)),
                (_, f) => f.is_some_and(|f| !is_black(f)),
            });
            let more: Vec<&str> = more.map(|(_, said)| said).collect();
            if !more.is_empty() {
                lost.push(format!(
                    "in programs that read USD without MaterialX, such as those on phones: {}",
                    more.join(", ")
                ));
            }
        }
        let differ: Vec<(&str, &Formula)> = (numbers.iter())
            .filter(|(_, f)| flat(f).is_none())
            .map(|(name, f)| (*name, f))
            .collect();
        let words = |name: &str| match name {
            NORMAL => "bumps".to_owned(),
            name => name.trim_start_matches("geometry_").replace('_', " "),
        };
        let none = Map::default();
        let kept = material
            .all()
            .map(FROM_FILE)
            .and_then(|f| f.map("kept"))
            .unwrap_or(&none);
        if kept.get("mtlx").or(kept.get("usd")).is_some() {
            lost.push("what its file said in words that are not known here".into());
        }
        lost.extend(
            (kept.map("extensions").into_iter().flat_map(Map::iter))
                .map(|(name, _)| format!("{name} of the glTF it came from")),
        );
        let inputs = kept.map("inputs").into_iter().flat_map(Map::iter);
        let kept = inputs.filter_map(|(name, of)| {
            let of = of.map()?;
            let said = |what: &str| of.text(what).map_or(String::new(), |t| t.to_string());
            // another shader can have said it, in a way of its own
            let ours = KEPT.contains(&(&**name, &*said("type"))) && !surface.open.is_empty();
            ours.then(|| [name.to_string(), said("type"), said("value"), said("unit")])
        });
        let kept = kept.collect();
        Told {
            baked: differ.iter().map(|(name, _)| words(name)).collect(),
            differ: differ.iter().map(|(_, f)| (*f).clone()).collect(),
            lost,
            what: Box::new(OpenPbr {
                package,
                numbers,
                thin: surface.thin,
                kept,
            }),
        }
    }
}

impl Files for OpenPbr {
    fn files(&self, name: &str, path: &Path, bench: &Bench, size: [usize; 2]) -> Result<Vec<(PathBuf, Vec<u8>)>> {
        let differ: Vec<(&str, &Formula)> = (self.numbers.iter())
            .filter(|(_, f)| flat(f).is_none())
            .map(|(name, f)| (*name, f))
            .collect();
        let all: Vec<Formula> = differ.iter().map(|(_, f)| (*f).clone()).collect();
        // a picture ends at 1, and what is brighter, thicker or denser goes beyond: it is counted from there
        let most: Vec<f32> = range(bench, size, &all)?
            .into_iter()
            .map(|(most, _)| most.max(1.0))
            .collect();
        let is_light = |name: &str| COLORS.contains(&name);
        let sheets: Vec<Sheet> = (differ.iter().zip(&most).enumerate())
            .map(|(at, ((name, f), most))| Sheet {
                screen: is_light(name),
                of: match is_light(name) || *name == NORMAL {
                    true => (0..3).map(|k| Some((at, k.min(f.size() - 1), *most))).collect(),
                    false => vec![Some((at, 0, *most))],
                },
            })
            .collect();
        let made = sheets::pictures(bench, size, &all, &sheets)?;

        let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let folder = match self.package {
            true => "textures".to_owned(),
            false => format!("{stem}_textures"),
        };
        let mut pictures = vec![];
        let mut says = vec![];
        let glows = differ
            .iter()
            .position(|(name, _)| *name == "emission_color")
            .map_or(1.0, |at| most[at]);
        for (input, f) in &self.numbers {
            let gives = match *input {
                NORMAL => "vector3",
                name if is_light(name) => "color3",
                _ => "float",
            };
            let of = match differ.iter().position(|(name, _)| name == input) {
                Some(at) => {
                    let file = format!("{folder}/{input}.png");
                    pictures.push((file.clone(), made[at].0.clone()));
                    Says::Picture {
                        file,
                        screen: is_light(input),
                        times: if *input == "emission_color" { 1.0 } else { most[at] },
                    }
                }
                None => {
                    let mut all = flat(f).unwrap_or_default();
                    if is_light(input) && all.len() == 1 {
                        all = vec![all[0]; 3];
                    }
                    if *input == "emission_luminance" {
                        all[0] *= glows; // the brightest dot of its picture is 1
                    }
                    let same = usual(input).is_some_and(|u| u.iter().zip(&all).all(|(a, b)| (a - b).abs() < 1e-6));
                    if same {
                        continue;
                    }
                    Says::Numbers(all)
                }
            };
            says.push(Wrote { input, gives, of });
        }
        if self.package {
            let whole = usd::written(name, &says, self.thin, &self.kept, &pictures)?;
            return Ok(vec![(path.to_owned(), whole)]);
        }
        let text = written(name, &says, self.thin, &self.kept);
        let beside = pictures.into_iter().map(|(file, png)| (path.with_file_name(file), png));
        Ok(std::iter::once((path.to_owned(), text.into_bytes()))
            .chain(beside)
            .collect())
    }

    #[cfg(test)]
    fn color(&self) -> Formula {
        self.numbers["base_color"].clone()
    }
}
