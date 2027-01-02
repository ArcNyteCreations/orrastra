// SPDX-License-Identifier: GPL-3.0-or-later
//! A material as one plain surface, for files that know no nodes: whatever was mixed is worked into one set of numbers, those that differ
//! from place to place become pictures, and what is left out is told.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail};
use orrastra_geometry::{Bench, Column, Cuts, Domain, Formula, Geometry, Math, MathTwo, ValueKind};
use orrastra_nodes::{Data, Lobe, Part, Results, Shader, Want};
use orrastra_scene::{DISPLACEMENT, Material, Name, SURFACE, Scene, Value, material_setting};

/// Numbers by the names of Blender's Principled BSDF, with "normal" where the surface is uneven.
pub(crate) struct Surface {
    has: HashMap<&'static str, Formula>,
    pub thin: bool,
    /// What it doesn't say of the material, in words.
    pub lost: Vec<String>,
}

const COLORS: [&str; 5] = [
    "base_color",
    "specular_tint",
    "coat_tint",
    "sheen_tint",
    "emission_color",
];
const NUMBERS: [&str; 18] = [
    "metallic",
    "roughness",
    "ior",
    "alpha",
    "diffuse_roughness",
    "subsurface_weight",
    "subsurface_anisotropy",
    "specular_ior_level",
    "anisotropic",
    "anisotropic_rotation",
    "transmission_weight",
    "coat_weight",
    "coat_roughness",
    "coat_ior",
    "sheen_weight",
    "sheen_roughness",
    "thin_film_thickness",
    "thin_film_ior",
];
/// What a white screen gives, as the OpenPBR standard counts light.
const NITS: f64 = 1000.0;

/// How much there is at least of what shines: a program that shows none of a thing shows none of its light. A picture can hold it.
const LEAST_SEEN: f64 = 5.0 / 255.0;

/// The nodes that have to be worked out first.
pub(crate) fn wants(material: &Material) -> Vec<Want> {
    let all: BTreeSet<&str> = material.feeds().map(|(_, node, _)| node).collect();
    let want = |node: &str| Want {
        node: node.into(),
        facts: false,
    };
    all.into_iter().map(want).collect()
}

fn given<'a>(scene: &Scene, results: &'a Results, node: &str, out: &str) -> Result<Option<&'a Data>> {
    let Some((id, node)) = scene.nodes().full(node) else {
        return Ok(None);
    };
    let kind = scene.kind(node);
    let Some(place) = kind.and_then(|kind| kind.outputs.iter().position(|o| *o.id == *out)) else {
        return Ok(None);
    };
    let want = Want {
        node: id.clone(),
        facts: false,
    };
    let data = results.all.get(&want).filter(|o| o.wrong.is_none());
    let Some(data) = data.and_then(|o| o.data.as_ref()) else {
        let why = results.wrong.iter().next().map(|(at, why)| (scene.title(at), why));
        bail!(match why {
            Some((at, why)) => format!("its node {at} gives nothing: {why}"),
            None => format!("its node {} gives nothing", scene.title(id)),
        });
    };
    Ok(data.get(place))
}

fn fixed(value: &Value) -> Option<Formula> {
    match (value.number(), value.numbers::<3>()) {
        (Some(x), _) => Some(x.into()),
        (None, Some(c)) => Some(Formula::fixed(&c, ValueKind::Color)),
        _ => None,
    }
}

fn average(f: &Formula) -> Formula {
    let [r, g, b] = f.to(ValueKind::Vector).picks();
    (r + g + b) / 3.0
}

impl Surface {
    pub fn of(scene: &Scene, material: &Material, results: &Results) -> Result<Surface> {
        let moves = match material.fed(DISPLACEMENT) {
            Some((node, out)) => match given(scene, results, node, out)? {
                Some(Data::Value(by)) => Some(by.to(ValueKind::Vector)),
                _ => None,
            },
            None => None,
        };
        let shader = match material.fed(SURFACE) {
            Some((node, out)) => match given(scene, results, node, out)? {
                Some(Data::Shader(shader)) => Some(Shader::clone(shader)),
                Some(Data::Nothing) | None => None,
                _ => bail!("what is wired into its surface is no shader"),
            },
            None => None,
        };
        let shader = match shader {
            Some(shader) => shader,
            None => plain(scene, material, results)?,
        };
        let shader = moves.as_ref().map_or_else(|| shader.clone(), |by| shader.moved(by));
        let mut made = Surface::mixed(&shader);
        let really = material.setting("displacement_method").and_then(Value::text);
        if moves.is_some() && matches!(really, Some("both" | "displacement")) {
            made.lost
                .push("that its surface really moves: it goes out as bumps".into());
        }
        if let Some(model) = Some(material.model()).filter(|m| *m == "openpbr" && material.fed(SURFACE).is_none()) {
            for (name, usual, said) in [
                ("transmission_color", 1.0, "the color of its glass"),
                ("coat_roughness_anisotropy", 0.0, "the brushing of its coat"),
            ] {
                let value = material.setting(&format!("{model}.{name}"));
                let as_usual = value.is_none_or(|v| v.number() == Some(usual) || v.numbers() == Some([usual; 3]));
                if !as_usual {
                    made.lost.push(said.into());
                }
            }
        }
        Ok(made)
    }

    /// A number or a color.
    pub fn of_it(&self, name: &str) -> Formula {
        self.has.get(name).cloned().unwrap_or_else(|| usual(name))
    }

    pub fn normal(&self) -> Option<&Formula> {
        self.has.get("normal")
    }

    /// The same everywhere, this number.
    pub fn is(&self, name: &str, x: f32) -> bool {
        self.of_it(name)
            .everywhere()
            .is_some_and(|all| all.iter().all(|y| *y == x))
    }

    fn mixed(shader: &Shader) -> Surface {
        let plain: Vec<Option<Part>> = shader.parts.iter().map(Part::hair_as_surface).collect();
        let is_hair = plain.iter().any(Option::is_some);
        let parts = plain.into_iter().zip(&shader.parts);
        let parts: &Vec<Part> = &parts.map(|(p, own)| p.unwrap_or_else(|| own.clone())).collect();
        let mut lost: Vec<String> = vec![];
        if parts.len() > 1 {
            lost.push(format!(
                "that it is a mix of {} surfaces: it goes out as one that lies between them",
                parts.len()
            ));
        }
        let mut says = |is: bool, what: &str| {
            if is {
                lost.push(what.into());
            }
        };
        says(
            is_hair,
            "how light goes through hair: it goes out as a surface in the color of much hair",
        );
        says(
            parts.iter().any(|p| matches!(p.lobe, Lobe::Toon | Lobe::ToonShine)),
            "its light in steps, as in a cartoon",
        );
        says(
            parts.iter().any(|p| p.lobe == Lobe::Refraction),
            "that its glass has no reflection",
        );
        says(!shader.filling.is_empty(), "the gas that fills it");
        says(!shader.layers.is_empty(), "its extra layers of a picture");
        says(shader.lines.is_some(), "the lines drawn around it");
        says(shader.hole.is_some(), "that it cuts a hole into the picture");
        says(shader.bend.is_some(), "that it bends what is seen through it");
        says(!shader.unseen.by.is_empty(), "what it is not seen by");

        let tint = shader.open.as_ref().and_then(Formula::everywhere);
        says(
            tint.is_some_and(|t| t.iter().any(|x| *x != t[0])),
            "the color of what is seen through it",
        );
        let brushed = |p: &Part| {
            let of = |name| p.has.iter().find(|(n, _)| *n == name).map(|(_, f)| f);
            let far = of("anisotropic").map(Formula::everywhere);
            of("tangent").is_some_and(|t| !along_uv(t)) && far.is_some_and(|all| all.is_none_or(|all| all[0] != 0.0))
        };
        says(parts.iter().any(brushed), "the way it is brushed, as nodes give it");

        // how much each counts
        let shares: Vec<Formula> = parts.iter().map(|p| average(&p.much)).collect();
        let whole = shares
            .iter()
            .skip(1)
            .fold(shares.first().cloned(), |sum, x| Some(sum? + x));
        let whole = whole.unwrap_or_else(|| 0.0.into());
        let through = shader.open.is_some() || shader.hole.is_some();
        let blend = |name: &str, by: &dyn Fn(&Part, &Formula) -> Formula| -> Formula {
            let each = |(p, share): (&Part, &Formula)| {
                let own = p.has.iter().find(|(n, _)| *n == name).map(|(_, f)| f.clone());
                by(p, share) * own.unwrap_or_else(|| usual(name))
            };
            let own = |p: &Part| {
                let own = p.has.iter().find(|(n, _)| *n == name);
                own.map_or_else(|| usual(name), |(_, f)| f.clone())
            };
            // what all say alike stays one number, however they are mixed
            let alike = || {
                let first = own(parts.first()?);
                let all = first.everywhere()?;
                let same = parts.iter().all(|p| own(p).everywhere().as_ref() == Some(&all));
                (name != "base_color" && same).then_some(first)
            };
            if let Some(alike) = alike() {
                return alike;
            }
            match &parts[..] {
                [] => usual(name),
                [one] => each((one, &1.0.into())),
                all => {
                    let mut all = all.iter().zip(&shares).map(each);
                    let first = all.next().expect("there are two");
                    all.fold(first, |sum, one| sum + one) / whole.max(1e-6)
                }
            }
        };
        let plainly = |_: &Part, share: &Formula| share.clone();
        let mut has: HashMap<&'static str, Formula> = HashMap::new();
        for name in NUMBERS.iter().chain(&COLORS).filter(|n| **n != "emission_color") {
            let size = usual(name).size();
            has.insert(name, blend(name, &plainly).sized(size));
        }
        // a part that takes away light makes it darker
        if !parts.is_empty() {
            let tinted = |p: &Part, _: &Formula| p.much.clone();
            let color = match &parts[..] {
                [_] => blend("base_color", &tinted),
                _ => blend("base_color", &tinted) * if through { 1.0.into() } else { whole.clone() },
            };
            has.insert("base_color", color.sized(3));
        } else {
            has.insert("base_color", Formula::fixed(&[0.0; 3], ValueKind::Color));
            has.insert("specular_ior_level", 0.0.into());
        }
        if through {
            let alpha = match parts.is_empty() {
                true => match &shader.glow {
                    Some(_) => average(shader.open.as_ref().unwrap_or(&0.0.into())) * -1.0 + 1.0,
                    None => 0.0.into(),
                },
                false => &has["alpha"] * whole.min(1.0),
            };
            has.insert("alpha", alpha);
        }
        // light of its own is seen as much as the thing itself is, so that is worked out of it again. What only adds its light to what is
        // behind it gets a little of a body, and shines so much more
        let alone = matches!(&parts[..], [_]) && !through && shader.glow.is_none();
        let glows = |p: &Part| {
            let of = |name| p.has.iter().find(|(n, _)| *n == name).map(|(_, f)| f.everywhere());
            let dark = |all: Option<Option<Vec<f32>>>| all.flatten().is_some_and(|all| all.iter().all(|x| *x == 0.0));
            of("emission_color").is_some() && !dark(of("emission_color")) && !dark(of("emission_strength"))
        };
        let shines = shader.glow.is_some() || parts.iter().any(glows);
        if through && shines {
            let alpha = has["alpha"].max(LEAST_SEEN);
            has.insert("alpha", alpha);
        }
        let mut glow = shader.glow.clone();
        for p in parts {
            let of = |name| p.has.iter().find(|(n, _)| *n == name).map(|(_, f)| f.clone());
            if let Some(color) = of("emission_color") {
                let strength = of("emission_strength").unwrap_or_else(|| 1.0.into());
                let seen = of("alpha").filter(|_| !alone).unwrap_or_else(|| 1.0.into());
                let light = color.sized(3) * strength * &p.much * seen;
                glow = Some(glow.map_or_else(|| light.clone(), |glow| glow + &light));
            }
        }
        let whole = has["alpha"].everywhere().is_some_and(|all| all[0] >= 1.0);
        if !alone && !whole {
            glow = glow.map(|glow| glow / has["alpha"].max(LEAST_SEEN));
        }
        let dark = || Formula::fixed(&[0.0; 3], ValueKind::Color);
        has.insert("emission_color", glow.map_or_else(dark, |g| g.sized(3)));
        if parts.iter().any(|p| p.has.iter().any(|(n, _)| *n == "normal")) {
            let n = Formula::attribute("N", ValueKind::Vector, [0.0, 0.0, 1.0]);
            let all = parts.iter().zip(&shares).map(|(p, share)| {
                let own = p
                    .has
                    .iter()
                    .find(|(name, _)| *name == "normal")
                    .map(|(_, f)| f.sized(3));
                own.unwrap_or_else(|| n.clone()) * share.max(1e-6)
            });
            let sum = all.reduce(|a, b| a + b).expect("one has it");
            has.insert("normal", sum.unit());
        }
        let thin = parts.iter().any(|p| p.thin);
        Surface { has, thin, lost }
    }
}

/// Straight along a UV map, as a file has it without words.
fn along_uv(way: &Formula) -> bool {
    let all = Formula::all_attributes(std::slice::from_ref(way));
    let mut names = all.iter().map(|(name, _)| &**name);
    names.any(|name| name.starts_with("sh_tangent"))
}

/// What isn't said.
fn usual(name: &str) -> Formula {
    let setting = material_setting(&format!("principled.{name}"));
    setting.and_then(|s| fixed(&s.default)).unwrap_or_else(|| 0.0.into())
}

/// The numbers of a material that has no shader wired in, in the words of the Principled BSDF.
fn plain(scene: &Scene, material: &Material, results: &Results) -> Result<Shader> {
    let model = material.model();
    let feeds: HashMap<&Name, (&str, &str)> = material.feeds().map(|(to, node, out)| (to, (node, out))).collect();
    let said = |name: &str| -> Result<Formula> {
        let id = Name::from(format!("{model}.{name}"));
        if let Some((node, out)) = feeds.get(&id) {
            match given(scene, results, node, out)? {
                Some(Data::Value(f)) => return Ok(f.clone()),
                Some(Data::Nothing) | None => {}
                _ => bail!("what is wired into {name} is no number"),
            }
        }
        let setting = material_setting(&id).with_context(|| format!("a material has no setting {id}"))?;
        let value = material.setting(&id).filter(|v| setting.refuses(v).is_none());
        fixed(value.unwrap_or(&setting.default)).ok_or_else(|| anyhow!("{id} is no number"))
    };
    let on = |name: &str| material.setting(&format!("{model}.{name}")) == Some(&Value::Bool(true));
    let mut has: Vec<(&'static str, Formula)> = vec![];
    let thin = if model == "openpbr" {
        for (ours, name) in [
            ("metallic", "base_metalness"),
            ("diffuse_roughness", "base_diffuse_roughness"),
            ("ior", "specular_ior"),
            ("specular_tint", "specular_color"),
            ("transmission_weight", "transmission_weight"),
            ("subsurface_weight", "subsurface_weight"),
            ("subsurface_anisotropy", "subsurface_scatter_anisotropy"),
            ("coat_weight", "coat_weight"),
            ("coat_tint", "coat_color"),
            ("coat_roughness", "coat_roughness"),
            ("coat_ior", "coat_ior"),
            ("sheen_weight", "fuzz_weight"),
            ("sheen_tint", "fuzz_color"),
            ("sheen_roughness", "fuzz_roughness"),
            ("thin_film_ior", "thin_film_ior"),
            ("emission_color", "emission_color"),
            ("alpha", "geometry_opacity"),
        ] {
            has.push((ours, said(name)?));
        }
        // as rough along and across; the standard stretches in another way than Blender
        let (rough, far) = (said("specular_roughness")?, said("specular_roughness_anisotropy")?);
        let less = (1.0 - &far).max(0.1);
        let both = (&less * 2.0 / (&less * &less + 1.0)).with(MathTwo::Power, 0.25);
        let under = said("subsurface_weight")?;
        let color = said("base_color")?.sized(3) * said("base_weight")?;
        let color = &color * (1.0 - &under) + said("subsurface_color")?.sized(3) * &under;
        has.extend([
            ("base_color", color),
            ("specular_ior_level", said("specular_weight")? * 0.5),
            ("roughness", rough * both),
            ("anisotropic", ((1.0 - less) / 0.9).min(1.0)),
            (
                "thin_film_thickness",
                said("thin_film_weight")?.math(Math::Ceil) * said("thin_film_thickness")? * 1000.0,
            ),
            ("emission_strength", said("emission_luminance")? / NITS),
        ]);
        on("geometry_thin_walled")
    } else {
        for name in NUMBERS.iter().chain(&COLORS) {
            has.push((name, said(name)?));
        }
        has.push(("emission_strength", said("emission_strength")?));
        on("thin_wall")
    };
    let part = Part {
        much: Formula::fixed(&[1.0; 3], ValueKind::Vector),
        lobe: Lobe::All,
        thin,
        has,
    };
    Ok(Shader {
        parts: vec![part],
        ..Shader::default()
    })
}

/// What formulas hang on beside their place, in words: a file can't say it.
pub(crate) fn bound(all: &[Formula]) -> Vec<String> {
    let (mut eye, mut thing, mut others) = (false, false, BTreeSet::new());
    for (name, _) in Formula::all_attributes(all) {
        match &*name {
            "P" | "uv" | "N" | "obj_own" | "obj_low" | "obj_size" | "sh_step" | "sh_ng" | "sh_own" => {}
            name if name.starts_with("sh_uv") || name.starts_with("sh_tangent") => {}
            "sh_pointiness" | "sh_island" | "sh_edges" | "sh_bary" => {
                others.insert("how its faces lie".to_owned());
            }
            name if name.starts_with("sh_") || name.starts_with("cam_") => eye = true,
            "obj_color" | "obj_alpha" | "obj_index" | "obj_random" => thing = true,
            // where it stands and how it is turned: here in the middle, and straight
            name if name.starts_with("obj_") => {}
            name => {
                others.insert(format!("the numbers {name} of its object's points"));
            }
        }
    }
    let sees = Formula::sees(all);
    let mut lost: Vec<String> = vec![];
    for (is, what) in [
        (
            eye,
            "what changes with the eye: it goes out as seen from straight above",
        ),
        (thing, "what differs from object to object"),
        (sees.rays, "what hangs on the things around it"),
        (sees.tiles, "pictures of several tiles: the first goes out"),
    ] {
        if is {
            lost.push(what.into());
        }
    }
    lost.extend(others);
    lost
}

/// Whether their pattern goes by the place on the object, and not by its UV map.
pub(crate) fn by_place(all: &[Formula]) -> bool {
    let all = Formula::all_attributes(all);
    all.iter()
        .any(|(name, _)| matches!(&**name, "P" | "obj_own" | "obj_low"))
}

/// As many dots as fit into the memory of one step.
const AT_ONCE: usize = 1 << 20;

/// Works formulas out on a flat square of one meter, whose UV map goes from 0 to 1, as so many dots across and down. `row` gets the numbers of
/// each, row by row from the top.
pub(crate) fn lay(
    bench: &Bench,
    [wide, high]: [usize; 2],
    all: &[Formula],
    mut rows: impl FnMut(usize, &[Vec<f32>]) -> Result<()>,
) -> Result<()> {
    let way = |v: [f64; 3]| Formula::vector(v);
    let given: HashMap<Arc<str>, Formula> = [
        ("sh_step", (1.0 / wide.max(high) as f64).into()),
        ("sh_tangent", way([1.0, 0.0, 0.0])),
        ("sh_uv_u", way([1.0, 0.0, 0.0])),
        ("sh_uv_v", way([0.0, 1.0, 0.0])),
        ("obj_size", way([1.0; 3])),
    ]
    .into_iter()
    .map(|(name, f): (&str, Formula)| (name.into(), f))
    .collect();
    let all = Formula::filled(all, &given);
    let band = (AT_ONCE / wide).max(1);
    for first in (0..high).step_by(band) {
        bench.job.check()?;
        let many = band.min(high - first);
        let at = |i: usize, of: usize| (i as f32 + 0.5) / of as f32;
        let places: Vec<f32> = (first..first + many)
            .flat_map(|y| (0..wide).flat_map(move |x| [at(x, wide), 1.0 - at(y, high), 0.0]))
            .collect();
        let cuts = Cuts::even((many * wide) as u64);
        let place = Column::from_vec(bench, &cuts, 3, places)?;
        let mut flat = Geometry::points(place.clone(), cuts);
        flat.points.set("uv", place);
        let mut made: Vec<Vec<f32>> = vec![vec![]; all.len()];
        for block in flat.worked_out(bench, Domain::Point, &all, |_, made| Ok(made))? {
            made.iter_mut().zip(block).for_each(|(all, block)| all.extend(block));
        }
        rows(many, &made)?;
    }
    Ok(())
}
