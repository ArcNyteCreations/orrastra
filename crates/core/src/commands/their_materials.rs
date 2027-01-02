// SPDX-License-Identifier: GPL-3.0-or-later
//! Materials out of files of other programs: with a model, or without it.

use std::path::PathBuf;

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_exchange::mtlx::Recipes;
use orrastra_exchange::usd::{self, is_usd};
use orrastra_exchange::{Channel, Gives, Lies, Material as Theirs, Model, Outside, SeeThrough, Shown, is_model};
use orrastra_scene::{FROM_FILE, Kind, Map, Material, Name, Setting, Value, matter, outside};

use super::{Args, Command, Run, materials, new, objects, plain, text, their_recipes};
use crate::edit::checked;
use crate::{Desk, Edit, State, Urgency};

pub(super) fn list() -> Vec<Command> {
    vec![
        Command {
            words: "gltf glb fbx obj usd usda usdc usdz mtlx materialx openpbr shader textures pictures load append",
            inputs: vec![
                text(
                    "path",
                    "File",
                    "A model file that has materials, a USD file or a MaterialX file",
                ),
                objects(),
            ],
            ..plain(
                "import_materials_of",
                "Import Material from File...",
                ("File", 3),
                "Bring in the materials of a model file without its model, or those of a USD or MaterialX file. A single one goes on what is picked",
                Run::Outside(import),
            )
        },
        Command {
            menu: None, // what Import Material from File ends with
            inputs: vec![
                text("path", "File", "Where they are from"),
                described(),
                text("left_out", "Left Out", "What the file has and can't be brought in"),
                objects(),
                new(),
            ],
            ..plain(
                "add_file_materials",
                "Import Material from File",
                ("", 0),
                "Make materials of the scene from what a file says of them",
                Run::Change(add),
            )
        },
    ]
}

/// Reads the file before anything changes: one that is damaged leaves the scene as it is.
fn import(desk: &Desk, state: &State, args: &Args) -> Result<()> {
    let path = PathBuf::from(args.text("path").trim());
    let name = outside::file_name(&path.to_string_lossy()).to_owned();
    ensure!(!name.is_empty(), "Which file?");
    ensure!(
        outside::is_full(&path.to_string_lossy()),
        "Give the whole path of the file"
    );
    let is_usd = is_usd(&path);
    let is_recipe = is_usd || path.extension().is_some_and(|e| e.eq_ignore_ascii_case("mtlx"));
    ensure!(
        is_recipe || is_model(&path),
        "{name} can't be read for its materials yet. Models, MaterialX files and USD files can"
    );
    let on = args.objects(state).unwrap_or_default();
    let (to, from, fps, title) = (desk.clone(), path.clone(), state.scene.fps(), name.clone());
    desk.jobs().start(
        "",
        ("Importing", &*title),
        Urgency::Hand,
        move |job| {
            if is_recipe {
                let all = match is_usd {
                    true => usd::recipes(&from, their_recipes::known)?,
                    false => Recipes::open(&from)?,
                };
                let file = outside::file_name(&from.to_string_lossy()).to_owned();
                if let Some(other) = all.names.first().filter(|_| all.materials.is_empty()) {
                    let other = outside::file_name(other);
                    ensure!(
                        !is_usd,
                        "{file} has no materials that can be read. It takes things from {other}, which is missing or can't be read"
                    );
                    bail!("{file} has no materials of its own. It takes them from {other}: import that one");
                }
                ensure!(!all.materials.is_empty(), "{file} has no materials");
                let made = all.materials.iter().map(|m| their_recipes::described(&all, m, &from));
                let left = all.left_out.as_ref().map_or(String::new(), |(many, why)| match many {
                    1 => format!("one material is left out: {why}"),
                    _ => format!("{many} materials are left out. The first: {why}"),
                });
                return Ok((made.collect::<Map>(), left));
            }
            let model = Model::open(&from, fps)?;
            job.check()?;
            ensure!(!model.materials.is_empty(), "{} has no materials", model.name());
            let all = model.materials.iter().map(|m| described_as(m, false));
            Ok((all.collect::<Map>(), String::new()))
        },
        move |found| match found {
            Ok((found, left)) => to.run(
                "add_file_materials",
                [
                    ("path", path.to_string_lossy().as_ref().into()),
                    ("materials", Value::Map(found)),
                    ("left_out", left.as_str().into()),
                    ("objects", Value::List(on.into_iter().map(Value::Text).collect())),
                ],
            ),
            Err(e) => to.tell(&format!("{e:#}"), true),
        },
    );
    Ok(())
}

fn add(edit: &mut Edit, args: &Args) -> Result<()> {
    let file = outside::file_name(args.text("path")).to_owned();
    let all = args
        .0
        .get("materials")
        .and_then(Value::map)
        .cloned()
        .unwrap_or_default();
    let mut made = vec![];
    for (name, of) in all.iter() {
        if let Some(of) = of.map() {
            made.push(match of.get("nodes") {
                Some(_) => their_recipes::made(edit, name, of, &file)?,
                None => material(edit, name, of, &file)?,
            });
        }
    }
    let label = |edit: &Edit, id: &Name| {
        let of = edit.state.scene.materials().get(id);
        of.and_then(|m| m.label().cloned()).unwrap_or_else(|| id.clone())
    };
    let scene = &edit.state.scene;
    let has_shape = |id: &Name| scene.objects().get(id).is_some_and(|o| o.node().is_some());
    let on: Vec<Name> = args.objects(&edit.state).unwrap_or_default();
    let on: Vec<Name> = on.into_iter().filter(has_shape).collect();
    let mut said = match &made[..] {
        [] => return Ok(()),
        [one] if !on.is_empty() => {
            materials::give(edit, &on, Some(one))?;
            format!("{} from {file} is on what is picked", label(edit, one))
        }
        [one] => format!(
            "Imported {} from {file}. Give Material puts it on things",
            label(edit, one)
        ),
        all => format!(
            "Imported {} materials from {file}. Give Material puts them on things",
            all.len()
        ),
    };
    let left = args.text("left_out");
    if !left.is_empty() {
        said += &format!(". But {left}");
    }
    let mut lost: Vec<String> = vec![];
    for id in &made {
        let scene = &edit.state.scene;
        for one in scene.materials().get(id).into_iter().flat_map(|m| m.not_shown()) {
            if !lost.iter().any(|l| l == one) {
                lost.push(one.to_owned());
            }
        }
    }
    if !lost.is_empty() {
        said += &format!(". Not shown: {}", lost.join("; "));
    }
    edit.say(said);
    Ok(())
}

pub(super) fn described() -> Setting {
    Setting {
        id: "materials".into(),
        name: "Materials".into(),
        help: "What the file says of each of its materials, by their names".into(),
        unit: "".into(),
        kind: Kind::Made,
        default: Value::Map(Map::default()),
    }
}

/// A brushed surface in the words of the Principled BSDF: how rough, and how far stretched. glTF leaves it as rough as it says across the
/// grain and makes it rougher along; Blender does both by half. Blender stretches to ten times at most.
fn brushed(rough: f64, much: f64) -> (f64, f64) {
    let across = rough.clamp(0.0, 1.0).powi(2).max(1e-6);
    let along = across + (1.0 - across) * much.clamp(0.0, 1.0).powi(2);
    ((along * across).powf(0.25), ((1.0 - across / along) / 0.9).min(1.0))
}

/// Its color comes from the way through it. Not where much of it is no glass, which has the same color here, or where a picture colors it.
fn is_deep(of: &Theirs) -> bool {
    let all = of.clear > 0.89 && !of.pictures.iter().any(|p| p.gives == Gives::Clear);
    of.inside.1 > 0.0 && all && of.color_picture.is_none()
}

/// What a file says of a material: the settings that are not as usual, and its pictures. `with_model`: the texture coordinates are those
/// of its model as that is read here.
pub(super) fn described_as(of: &Theirs, with_model: bool) -> (Name, Value) {
    let mut look = Map::default();
    let (roughness, brushed) = match (of.brushed != 0.0, &of.rough_picture) {
        (false, _) => (of.roughness, 0.0),
        (true, None) => brushed(of.roughness, of.brushed),
        // where the picture says how rough, only the stretch is brought over, as for one that is half as rough as it can be
        (true, Some(_)) => (of.roughness, brushed(of.roughness * 0.5, of.brushed).1),
    };
    // shine that is brighter than its IOR makes it: a color can't say that, a higher IOR can
    let brighter = of.specular_color.into_iter().fold(1.0, f32::max);
    let ior = match f64::from(brighter) {
        1.0 => of.ior,
        by => {
            let root = (((of.ior - 1.0) / (of.ior + 1.0)).powi(2) * by).min(0.999).sqrt();
            (1.0 + root) / (1.0 - root)
        }
    };
    let numbers = [
        ("metallic", if of.metal_picture.is_none() { of.metallic } else { 0.0 }),
        ("roughness", if of.rough_picture.is_none() { roughness } else { 0.5 }),
        ("ior", ior),
        ("transmission_weight", of.clear),
        ("coat_weight", of.coat),
        ("coat_roughness", of.coat_roughness),
        ("subsurface_weight", of.behind),
        // as Blender reads it: its half is what the IOR says
        ("specular_ior_level", if of.unlit { 0.0 } else { of.specular * 0.5 }),
        ("anisotropic", brushed),
        ("anisotropic_rotation", of.brushed_turn),
    ];
    let color = |c: [f32; 3]| Value::from(c.map(f64::from));
    // here glass has one color: at its surface, or from the way through it. Both of them meet at that depth
    let (inside, far) = of.inside;
    let base = if of.unlit { [0.0; 3] } else { of.color };
    let base = match is_deep(of) {
        true => {
            look.set("transmission_depth", far.into());
            std::array::from_fn(|k| base[k] * inside[k])
        }
        false => base,
    };
    look.set("base_color", color(base));
    if of.splits > 0.0 {
        look.set("transmission_dispersion_scale", of.splits.into()); // the usual Abbe number is 20
    }
    look.set("specular_tint", color(of.specular_color.map(|x| x / brighter)));
    numbers.into_iter().for_each(|(name, x)| look.set(name, x.into()));
    if of.thin {
        look.set("thin_wall", true.into());
        look.set("subsurface_anisotropy", 1.0.into()); // all of it comes out behind
    }
    if of.sheen != [0.0; 3] {
        look.set("sheen_weight", 1.0.into());
        look.set("sheen_tint", color(of.sheen));
        look.set("sheen_roughness", of.sheen_roughness.into());
    }
    if of.film > 0.0 || of.pictures.iter().any(|p| p.gives == Gives::Film) {
        look.set("thin_film_thickness", of.film.into());
        look.set("thin_film_ior", of.film_ior.into());
    }
    if of.unlit {
        look.set("emission_color", color(of.color));
        look.set("emission_strength", 1.0.into());
    } else if of.glow != [0.0; 3] && of.glow_strength > 0.0 {
        look.set("emission_color", color(of.glow));
        look.set("emission_strength", of.glow_strength.into());
    }
    let mut all = Map::default();
    let opacity = match of.see_through {
        SeeThrough::No => 1.0,
        SeeThrough::Mixed => of.opacity,
        SeeThrough::Cut(least) if of.color_picture.is_some() => {
            all.set("cut", least.into());
            of.opacity
        }
        SeeThrough::Cut(least) => f64::from(of.opacity >= least),
    };
    look.set("alpha", opacity.into());
    all.set("look", Value::Map(look));
    if of.see_through != SeeThrough::No {
        all.set("see_through", true.into());
    }
    if of.unlit {
        all.set("unlit", true.into());
    }

    let mut pictures = Map::default();
    let mut shown = |name: &str, shown: &Option<Shown>, more: &[(&str, f64)]| {
        let Some(shown) = shown else { return };
        let mut one = Map::default();
        one.set("image", shown.file.to_string_lossy().as_ref().into());
        if let Some(inside) = &shown.inside {
            one.set("inside", (**inside).into());
        }
        let outside = match shown.outside {
            Outside::Repeat => "repeat",
            Outside::Hold => "hold the edge",
            Outside::Mirror => "mirror",
        };
        one.set("outside", outside.into());
        let lies = if with_model { shown.lies } else { shown.lies_alone };
        if lies != Lies::default() {
            let [x, y] = lies.away;
            let [wide, high] = lies.size;
            one.set("move", [x, y, 0.0].into());
            one.set("turn", [0.0, 0.0, lies.turn.to_degrees()].into());
            one.set("scale", [wide, high, 1.0].into());
        }
        // a picture of one color has it in each of them
        let channel = match shown.channel {
            Channel::All => None,
            Channel::Red => Some("x"),
            Channel::Green => Some("y"),
            Channel::Blue => Some("z"),
            Channel::Alpha => Some("alpha"),
        };
        if let Some(channel) = channel.filter(|_| name != "rough") {
            one.set("channel", channel.into());
        }
        more.iter().for_each(|(name, x)| one.set(name, (*x).into()));
        pictures.set(name, Value::Map(one));
    };
    shown("color", &of.color_picture, &[]);
    let both = match (&of.rough_picture, &of.metal_picture) {
        (Some(rough), Some(metal)) => {
            let channels = (rough.channel, metal.channel) == (Channel::Green, Channel::Blue);
            channels
                && !of.upside_down
                && Shown {
                    channel: rough.channel,
                    ..metal.clone()
                } == *rough
        }
        _ => false,
    };
    if both {
        let by = [("roughness", of.roughness), ("metallic", of.metallic)];
        shown("rough", &of.rough_picture, &by);
    } else {
        let upside_down = if of.upside_down { 1.0 } else { 0.0 };
        shown(
            "roughness",
            &of.rough_picture,
            &[("by", of.roughness), ("upside_down", upside_down)],
        );
        shown("metallic", &of.metal_picture, &[("by", of.metallic)]);
    }
    shown("opacity", &of.opacity_picture, &[("by", of.opacity)]);
    shown("normal", &of.normal_picture, &[("strength", of.bump)]);
    shown("height", &of.height_picture, &[]);
    shown(
        "brushed",
        &of.brushed_picture,
        &[("by", brushed), ("plus", of.brushed_turn)],
    );
    // one that needs no light has only its own color; its glow is for who doesn't know that
    if !of.unlit && of.glow != [0.0; 3] {
        shown("glow", &of.glow_picture, &[]);
    }
    for picture in &of.pictures {
        let (name, by) = match picture.gives {
            Gives::Clear => ("transmission", 1.0),
            Gives::Behind => ("subsurface", 1.0),
            Gives::Specular => ("specular", 0.5),
            Gives::SpecularColor => ("specular_tint", 1.0),
            Gives::Coat => ("coat", 1.0),
            Gives::CoatRoughness => ("coat_roughness", 1.0),
            Gives::Sheen => ("sheen_tint", 1.0),
            Gives::SheenRoughness => ("sheen_roughness", 1.0),
            Gives::Film => ("film_thickness", 1.0),
        };
        let more = [("by", picture.by * by), ("plus", picture.plus * by)];
        shown(name, &Some(picture.shown.clone()), &more);
    }
    if !pictures.is_empty() {
        all.set("pictures", Value::Map(pictures));
    }
    let mut lost: Vec<Value> = of.lost.iter().map(|l| l.as_str().into()).collect();
    if of.inside.1 > 0.0 && !is_deep(of) {
        lost.push("color that deepens with its thickness".into());
    }
    if !lost.is_empty() {
        all.set("lost", Value::List(lost.into()));
    }
    if let Some(kept) = of.kept.as_deref().and_then(|kept| Value::read(kept).ok()) {
        all.set("kept", kept);
    }
    ((&*of.name).into(), Value::Map(all))
}

/// Sets a number of a file, which may lie outside of what the setting takes: that must not keep the model out.
pub(super) fn near(edit: &mut Edit, node: &Name, id: &str, value: Value) -> Result<()> {
    let kind = edit.state.scene.kind(&edit.node(node)?);
    let value = match kind.as_ref().and_then(|kind| kind.setting(id)) {
        Some(setting) => setting.nearest(value),
        None => value,
    };
    edit.set(node, id, value)
}

/// A node that shows a picture as it lies.
fn picture(edit: &mut Edit, one: &Map, is_color: bool, has_alpha: bool, y: f64) -> Result<Name> {
    let image = edit.add_node("value_image", [-840.0, y])?;
    for setting in ["image", "inside", "outside"] {
        if let Some(value) = one.get(setting) {
            edit.set(&image, setting, value.clone())?;
        }
    }
    if one.get("scale").is_some() {
        let uv = edit.add_node("look_place", [-1400.0, y])?;
        let lies = edit.add_node("value_mapping", [-1120.0, y])?;
        for setting in ["move", "turn", "scale"] {
            if let Some(value) = one.get(setting) {
                near(edit, &lies, setting, value.clone())?;
            }
        }
        edit.connect(&uv, "uv", &lies, "vector")?;
        edit.connect(&lies, "value", &image, "at")?;
    }
    edit.set(&image, "holds", if is_color { "colour" } else { "data" }.into())?;
    if !has_alpha {
        edit.set(&image, "alpha", "none".into())?;
    }
    Ok(image)
}

/// A picture of how a metal is brushed: which way in red and green, how far in blue.
fn brush(edit: &mut Edit, image: &Name, surface: &Name, [by, turn]: [f64; 2], y: f64) -> Result<()> {
    let parts = edit.add_node("value_separate", [-700.0, y])?;
    edit.set(&parts, "as", "rgb".into())?;
    edit.connect(image, "colour", &parts, "value")?;
    let mut math = |how: &str, [x, down]: [f64; 2], from: &[(&Name, &str, &str)], with: &[(&str, f64)]| {
        let node = edit.add_node("value_math", [x, y + down])?;
        edit.set(&node, "operation", how.into())?;
        for (setting, x) in with {
            near(edit, &node, setting, (*x).into())?;
        }
        for (from, out, into) in from {
            edit.connect(from, out, &node, into)?;
        }
        anyhow::Ok(node)
    };
    let both = [("b", 2.0), ("c", -1.0)];
    let along = math("multiply_add", [-560.0, 0.0], &[(&parts, "x", "a")], &both)?;
    let across = math("multiply_add", [-560.0, 62.0], &[(&parts, "y", "a")], &both)?;
    let way = [(&across, "value", "a"), (&along, "value", "b")];
    let way = math("arctan2", [-420.0, 0.0], &way, &[])?;
    let turns = [("b", 1.0 / std::f64::consts::TAU), ("c", turn)];
    let turns = math("multiply_add", [-280.0, 0.0], &[(&way, "value", "a")], &turns)?;
    let turns = math("fraction", [-140.0, 0.0], &[(&turns, "value", "a")], &[])?;
    let far = math("multiply", [-280.0, 62.0], &[(&parts, "z", "a")], &[("b", by)])?;
    edit.connect(&turns, "value", surface, "anisotropy_rotation")?;
    edit.connect(&far, "value", surface, "anisotropy")
}

/// Makes a material of the scene from what a file says of it.
pub(super) fn material(edit: &mut Edit, name: &str, of: &Map, file: &str) -> Result<Name> {
    let none = Map::default();
    let look = of.map("look").unwrap_or(&none);
    let number = |of: &Map, name: &str, usual: f64| of.get(name).and_then(Value::number).unwrap_or(usual);
    // the file doesn't say what it is made of, and that says what it weighs
    let stuff = match () {
        () if number(look, "transmission_weight", 0.0) > 0.5 => "glass",
        () if number(look, "metallic", 0.0) > 0.5 => "steel",
        () => "plastic",
    };
    let label = edit.state.scene.free_material_label(name);
    let mut made = Material::new(&label, matter(stuff).expect("it is in the table"));
    for (name, value) in look.iter() {
        let id = format!("principled.{name}");
        let setting = orrastra_scene::material_setting(&id);
        let setting = setting.ok_or_else(|| anyhow!("A material has no setting {id}"))?;
        made.set(&id, checked(setting, setting.nearest(value.clone()))?);
    }
    let told: Map = ["lost", "kept"]
        .into_iter()
        .filter_map(|what| Some((what.into(), of.get(what)?.clone())))
        .collect();
    if !told.is_empty() {
        let mut all = Map::default();
        all.set("file", file.into());
        all.set("name", name.into());
        told.iter().for_each(|(what, said)| all.set(what, said.clone()));
        made.set(FROM_FILE, Value::Map(all));
    }
    let id = edit.id()?;
    edit.put_material(&id, made);
    // which way it is brushed is told from the way its texture coordinates go
    let brushed = number(look, "anisotropic", 0.0) != 0.0;
    let pictures = of.map("pictures").unwrap_or(&none);
    if pictures.is_empty() && !brushed {
        return Ok(id);
    }

    let picked = edit.state.nodes.clone();
    let mut y = edit.state.scene.nodes().len() as f64 * 62.0;
    materials::by_node(edit, &id)?;
    let surface = edit.state.nodes.last().cloned().expect("it was made just now");
    edit.state.nodes = picked;
    if brushed {
        let face = edit.add_node("look_face", [-280.0, y - 62.0])?;
        edit.connect(&face, "tangent", &surface, "tangent")?;
    }
    let see_through = of.get("see_through") == Some(&Value::Bool(true));
    let unlit = of.get("unlit") == Some(&Value::Bool(true));
    // what comes out of the picture, times a number where that changes it
    let times = |edit: &mut Edit, from: &Name, out: &str, by: f64, y: f64| -> Result<(Name, &'static str)> {
        let math = edit.add_node("value_math", [-280.0, y])?;
        edit.set(&math, "operation", "multiply".into())?;
        near(edit, &math, "b", by.into())?;
        edit.connect(from, out, &math, "a")?;
        Ok((math, "value"))
    };
    for (what, one) in pictures.iter() {
        let Some(one) = one.map() else { continue };
        let is_color = ["color", "glow", "specular_tint", "sheen_tint"].contains(&&**what);
        let channel = one.text("channel").map(|c| &**c);
        let has_alpha = see_through && **what == *"color" || channel == Some("alpha");
        let image = picture(edit, one, is_color, has_alpha, y)?;
        match &**what {
            "color" | "glow" | "specular_tint" | "sheen_tint" => {
                let (setting, into) = match &**what {
                    "color" if !unlit => ("base_color", "colour"),
                    "color" | "glow" => ("emission_color", "glow_colour"),
                    same => (same, same),
                };
                let by = look.get(setting).cloned().unwrap_or_else(|| [1.0; 3].into());
                let mut from = image.clone();
                if by != [1.0; 3].into() {
                    from = edit.add_node("value_mix", [-280.0, y])?;
                    edit.set(&from, "mode", "multiply".into())?;
                    edit.set(&from, "factor", 1.0.into())?;
                    near(edit, &from, "colour_b", by)?;
                    edit.connect(&image, "colour", &from, "a")?;
                }
                let out = if from == image { "colour" } else { "value" };
                edit.connect(&from, out, &surface, into)?;
                if see_through && **what == *"color" && !pictures.iter().any(|(name, _)| **name == *"opacity") {
                    let (mut from, mut out) = (image.clone(), "alpha");
                    let opacity = number(look, "alpha", 1.0);
                    if opacity != 1.0 {
                        (from, out) = times(edit, &from, out, opacity, y + 62.0)?;
                    }
                    if let Some(least) = of.get("cut").and_then(Value::number) {
                        let cut = edit.add_node("value_math", [-280.0, y + 124.0])?;
                        edit.set(&cut, "operation", "greater_than".into())?;
                        near(edit, &cut, "b", least.into())?;
                        edit.connect(&from, out, &cut, "a")?;
                        (from, out) = (cut, "value");
                    }
                    edit.connect(&from, out, &surface, "opacity")?;
                }
            }
            "rough" => {
                let parts = edit.add_node("value_separate", [-560.0, y])?;
                edit.set(&parts, "as", "rgb".into())?;
                edit.connect(&image, "colour", &parts, "value")?;
                for (i, (out, into)) in [("y", "roughness"), ("z", "metallic")].into_iter().enumerate() {
                    let by = number(one, into, 1.0);
                    let (from, out) = match by == 1.0 {
                        true => (parts.clone(), out),
                        false => times(edit, &parts, out, by, y + 62.0 * i as f64)?,
                    };
                    edit.connect(&from, out, &surface, into)?;
                }
            }
            "roughness" | "metallic" | "opacity" | "transmission" | "subsurface" | "specular" | "coat"
            | "coat_roughness" | "sheen_roughness" | "film_thickness" => {
                let (mut from, mut out) = (image.clone(), "alpha");
                if let Some(part) = ["x", "y", "z"].into_iter().find(|part| channel == Some(part)) {
                    from = edit.add_node("value_separate", [-560.0, y])?;
                    edit.set(&from, "as", "rgb".into())?;
                    edit.connect(&image, "colour", &from, "value")?;
                    out = part;
                }
                let by = number(one, "by", 1.0);
                if by != 1.0 {
                    (from, out) = times(edit, &from, out, by, y)?;
                }
                let plus = number(one, "plus", 0.0);
                if plus != 0.0 {
                    let more = edit.add_node("value_math", [-140.0, y])?;
                    edit.set(&more, "operation", "add".into())?;
                    near(edit, &more, "b", plus.into())?;
                    edit.connect(&from, out, &more, "a")?;
                    (from, out) = (more, "value");
                }
                if number(one, "upside_down", 0.0) != 0.0 {
                    let less = edit.add_node("value_math", [-140.0, y])?;
                    edit.set(&less, "operation", "subtract".into())?;
                    edit.set(&less, "a", 1.0.into())?;
                    edit.connect(&from, out, &less, "b")?;
                    (from, out) = (less, "value");
                }
                edit.connect(&from, out, &surface, what)?;
            }
            "brushed" => brush(edit, &image, &surface, ["by", "plus"].map(|n| number(one, n, 0.0)), y)?,
            "height" if !pictures.iter().any(|(name, _)| **name == *"normal") => {
                let bump = edit.add_node("look_bump", [-560.0, y])?;
                edit.connect(&image, "colour", &bump, "height")?;
                edit.connect(&bump, "normal", &surface, "normal")?;
            }
            "normal" => {
                let normal = edit.add_node("look_normal_map", [-560.0, y])?;
                let strength = number(one, "strength", 1.0);
                near(edit, &normal, "strength", strength.abs().into())?;
                let (mut from, mut out) = (image.clone(), "colour");
                if strength < 0.0 {
                    // what stood out goes in: red and green the other way round
                    from = edit.add_node("value_vector_math", [-700.0, y])?;
                    edit.set(&from, "operation", "multiply_add".into())?;
                    edit.set(&from, "b", [-1.0, -1.0, 1.0].into())?;
                    edit.set(&from, "c", [1.0, 1.0, 0.0].into())?;
                    edit.connect(&image, "colour", &from, "a")?;
                    out = "value";
                }
                edit.connect(&from, out, &normal, "colour")?;
                edit.connect(&normal, "normal", &surface, "normal")?;
            }
            _ => {}
        }
        y += 186.0;
    }
    Ok(id)
}
