// SPDX-License-Identifier: GPL-3.0-or-later
//! Model files of other programs.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow, ensure};
use orrastra_exchange::{Channel, ENDINGS, Form, Material as Theirs, Model, Outside, SeeThrough, Shown, is_model};
use orrastra_scene::{Kind, Map, Material, Name, Object, Scene, Setting, Value, matter, outside};

use super::{Args, Command, Run, collections, materials, maybe, new, nodes, plain, text};
use crate::edit::checked;
use crate::{Desk, Edit, State, Urgency};

pub(super) const NODE: &str = "file_geometry";
/// Its setting with the materials of the scene that stand for those of the file.
const SLOTS: &str = "materials";

fn described() -> Setting {
    Setting {
        id: "materials".into(),
        name: "Materials".into(),
        help: "What the file says of each of its materials, by their names".into(),
        unit: "".into(),
        kind: Kind::Made,
        default: Value::Map(Map::default()),
    }
}

pub(super) fn list() -> Vec<Command> {
    let path = || text("path", "File", "The model file");
    vec![
        Command {
            words: "gltf glb fbx obj mesh load append external",
            inputs: vec![path()],
            ..plain(
                "import_scene",
                "Import Model...",
                ("File", 3),
                "Show a model file of another program as an object, with its materials and pictures. It follows its file: what is changed there changes here",
                Run::Outside(import),
            )
        },
        Command {
            menu: None, // what Import Model ends with
            long: true, // it looks for the same file among all nodes
            inputs: vec![path(), maybe(described()), new()],
            ..plain(
                "add_model",
                "Import Model",
                ("", 0),
                "Add an object that shows a model file, without a look at whether it can be read",
                Run::Change(add),
            )
        },
        Command {
            words: "gltf glb fbx obj load textures pictures new",
            inputs: vec![nodes()],
            ..plain(
                "import_materials",
                "Import Materials of Models",
                ("Object", 6),
                "Make the materials that the model files of what is picked have and this scene hasn't yet",
                Run::Outside(import_materials),
            )
        },
        Command {
            menu: None, // what Import Materials of Models ends with
            inputs: vec![text("node", "Node", "A File Geometry"), described(), new()],
            ..plain(
                "add_materials",
                "Import Materials of Models",
                ("", 0),
                "Make materials of the scene for those of a model file that have none yet",
                Run::Change(|edit, args| {
                    let node = Name::from(args.text("node"));
                    ensure!(*edit.node(&node)?.kind == *NODE, "Which File Geometry?");
                    materials_for(edit, &node, args)
                }),
            )
        },
    ]
}

/// What can be told of a model once all of it was read.
#[derive(Default)]
struct Found {
    materials: Map,
    triangles: u64,
    /// Those with more corners.
    faces: u64,
    lines: u64,
    dots: u64,
    /// Things in the file that have a shape.
    objects: usize,
    reach: Option<[[f32; 3]; 2]>,
    left_out: Vec<String>,
}

/// Reads the whole file before anything changes: one that is damaged leaves the scene as it is.
fn import(desk: &Desk, state: &State, args: &Args) -> Result<()> {
    let path = PathBuf::from(args.text("path").trim());
    let name = outside::file_name(&path.to_string_lossy()).to_owned();
    ensure!(!name.is_empty(), "Which file?");
    ensure!(
        outside::is_full(&path.to_string_lossy()),
        "Give the whole path of the file"
    );
    ensure!(
        is_model(&path),
        "{name} can't be imported yet. Models that can end in {}",
        ENDINGS.map(|ending| format!(".{ending}")).join(" or ")
    );
    let (desk, from, fps) = (desk.clone(), path.clone(), state.scene.fps());
    let (jobs, title) = (desk.jobs().clone(), name.clone());
    // no job is called like another: of several files that are dropped together each comes in
    jobs.start(
        "",
        ("Importing", &*title),
        Urgency::Hand,
        move |job| {
            let model = Model::open(&from, fps)?;
            let all = model.chosen("");
            let many = model.size(&all).points.max(1);
            let (mut found, mut done) = (Found::default(), 0);
            let shown = model
                .things
                .iter()
                .zip(&all)
                .filter(|(thing, is)| **is && thing.size.points > 0);
            found.objects = shown.count();
            model.read(model.frames[0], &all, |piece| {
                done += piece.points.len() as u64;
                job.is_at(done as f32 / many as f32)?;
                match piece.form {
                    Form::Faces if piece.many.is_empty() => found.triangles += piece.corners.len() as u64 / 3,
                    Form::Faces => found.faces += piece.many.len() as u64,
                    Form::Curves => found.lines += piece.many.len() as u64,
                    Form::Dots => found.dots += piece.points.len() as u64,
                }
                for p in piece.points.iter().filter(|p| p.iter().all(|x| x.is_finite())) {
                    let [low, high] = found.reach.get_or_insert([*p; 2]);
                    for k in 0..3 {
                        (low[k], high[k]) = (low[k].min(p[k]), high[k].max(p[k]));
                    }
                }
                Ok(())
            })?;
            ensure!(
                found.reach.is_some(),
                "There is nothing to show in {}: no faces, lines or points",
                model.name()
            );
            found.materials = model.materials.iter().map(described_as).collect();
            found.left_out = model.left_out;
            Ok(found)
        },
        move |found| match found {
            Ok(found) => {
                let path = path.to_string_lossy();
                let materials = Value::Map(found.materials.clone());
                desk.run("add_model", [("path", path.as_ref().into()), ("materials", materials)]);
                desk.tell(&said(&name, &found), false);
            }
            Err(e) => desk.tell(&format!("{e:#}"), true),
        },
    );
    Ok(())
}

fn said(name: &str, found: &Found) -> String {
    let counted = [
        (found.triangles, "triangle"),
        (found.faces, "face"),
        (found.lines, "line"),
        (found.dots, "point"),
    ];
    let counted = counted.iter().filter(|(many, _)| *many > 0);
    let counted = counted.map(|(many, what)| format!("{many} {what}{}", if *many == 1 { "" } else { "s" }));
    let [low, high] = found.reach.unwrap_or_default();
    let long = (0..3).map(|k| f64::from(high[k] - low[k])).fold(0.0, f64::max);
    let mut text = format!("Imported {name}: {}", counted.collect::<Vec<_>>().join(", "));
    if found.objects > 1 {
        text += &format!(
            " in {} objects. Object > Separate Model into Its Objects parts them",
            found.objects
        );
    }
    // most often a file that was made in other units than it says
    if long < 0.001 || long > 1000.0 {
        let size = if long < 1.0 {
            format!("{:.2} mm", long * 1000.0)
        } else {
            format!("{long:.0} m")
        };
        text += &format!(". It is {size} long. Scale in its settings changes that");
    }
    if !found.left_out.is_empty() {
        text += &format!(". Not shown: {}", found.left_out.join("; "));
    }
    text
}

fn add(edit: &mut Edit, args: &Args) -> Result<()> {
    let path = args.text("path").trim();
    ensure!(outside::is_full(path), "Give the whole path of the file");
    let stem = Path::new(outside::file_name(path)).file_stem().unwrap_or_default();
    let stem = stem.to_string_lossy();
    let object = edit.id()?;
    let below = edit.state.scene.nodes().len() as f64 * 62.0;
    let node = edit.add_node(NODE, [0.0, below])?;
    let slots = slots_of(&edit.state.scene, path);
    let mut settings = edit.bare_node(&node)?;
    settings.set(SLOTS, Value::Map(slots));
    settings.set("path", path.into());
    edit.put_node(&node, settings);
    let mut record = Object::new(&edit.state.scene.free_label(&stem), Some(&node));
    record.set("location", edit.state.scene.cursor().unwrap_or_default().0.into());
    collections::into_active(edit, &mut record);
    edit.put_object(&object, record);
    materials_for(edit, &node, args)?;
    edit.pick(vec![object]);
    Ok(())
}

/// The materials of the scene that stand for those of this file, in all that shows it: the same file again has the materials it had.
fn slots_of(scene: &Scene, path: &str) -> Map {
    let mut all = Map::default();
    for (_, node) in scene.nodes().iter().filter(|(_, n)| *n.kind == *NODE) {
        if node
            .setting("path")
            .and_then(Value::text)
            .is_none_or(|p| p.trim() != path)
        {
            continue;
        }
        for (name, id) in node.setting(SLOTS).and_then(Value::map).into_iter().flat_map(Map::iter) {
            let is_there = id.text().is_some_and(|id| scene.materials().get(id).is_some());
            if is_there && all.get(name).is_none() {
                all.set(name, id.clone());
            }
        }
    }
    all
}

/// What a file says of a material: the settings that are not as usual, and its pictures.
fn described_as(of: &Theirs) -> (Name, Value) {
    let mut look = Map::default();
    let numbers = [
        ("metallic", if of.metal_picture.is_none() { of.metallic } else { 0.0 }),
        ("roughness", if of.rough_picture.is_none() { of.roughness } else { 0.5 }),
        ("ior", of.ior),
        ("transmission_weight", of.clear),
        ("coat_weight", of.coat),
        ("coat_roughness", of.coat_roughness),
    ];
    let color = |c: [f32; 3]| Value::from(c.map(f64::from));
    look.set("base_color", color(of.color));
    numbers.into_iter().for_each(|(name, x)| look.set(name, x.into()));
    if of.glow != [0.0; 3] && of.glow_strength > 0.0 {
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
    if of.glow != [0.0; 3] {
        shown("glow", &of.glow_picture, &[]);
    }
    if !pictures.is_empty() {
        all.set("pictures", Value::Map(pictures));
    }
    ((&*of.name).into(), Value::Map(all))
}

/// Makes a material of the scene for each that is described and that the node has none for.
fn materials_for(edit: &mut Edit, node: &Name, args: &Args) -> Result<()> {
    let Some(described) = args.0.get("materials").and_then(Value::map) else {
        return Ok(());
    };
    let now = edit.node(node)?;
    let mut slots = now.setting(SLOTS).and_then(Value::map).cloned().unwrap_or_default();
    let known = |edit: &Edit, slots: &Map, name: &str| {
        let id = slots.text(name);
        id.is_some_and(|id| edit.state.scene.materials().get(id).is_some())
    };
    let mut elsewhere = None;
    for (name, of) in described.iter() {
        if let Some(of) = of.map().filter(|_| !known(edit, &slots, name)) {
            let path = now.setting("path").and_then(Value::text).unwrap_or_default().trim();
            let others = elsewhere.get_or_insert_with(|| slots_of(&edit.state.scene, path));
            if let Some(id) = others.get(name) {
                slots.set(name, id.clone());
                continue;
            }
            slots.set(name, Value::Text(material(edit, name, of)?));
        }
    }
    edit.set(node, SLOTS, Value::Map(slots))
}

/// Sets a number of a file, which may lie outside of what the setting takes: that must not keep the model out.
fn near(edit: &mut Edit, node: &Name, id: &str, value: Value) -> Result<()> {
    let kind = edit.state.scene.kind(&edit.node(node)?);
    let value = match kind.as_ref().and_then(|kind| kind.setting(id)) {
        Some(setting) => setting.nearest(value),
        None => value,
    };
    edit.set(node, id, value)
}

fn material(edit: &mut Edit, name: &str, of: &Map) -> Result<Name> {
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
    let id = edit.id()?;
    edit.put_material(&id, made);
    let Some(pictures) = of.map("pictures").filter(|all| !all.is_empty()) else {
        return Ok(id);
    };

    let picked = edit.state.nodes.clone();
    let mut y = edit.state.scene.nodes().len() as f64 * 62.0;
    materials::by_node(edit, &id)?;
    let surface = edit.state.nodes.last().cloned().expect("it was made just now");
    edit.state.nodes = picked;
    let see_through = of.get("see_through") == Some(&Value::Bool(true));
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
        let image = edit.add_node("value_image", [-840.0, y])?;
        for setting in ["image", "inside", "outside"] {
            if let Some(value) = one.get(setting) {
                edit.set(&image, setting, value.clone())?;
            }
        }
        let is_color = ["color", "glow"].contains(&&**what);
        edit.set(&image, "holds", if is_color { "colour" } else { "data" }.into())?;
        let channel = one.text("channel").map(|c| &**c);
        if !(see_through && **what == *"color" || channel == Some("alpha")) {
            edit.set(&image, "alpha", "none".into())?;
        }
        match &**what {
            "color" | "glow" => {
                let (setting, into) = if **what == *"color" {
                    ("base_color", "colour")
                } else {
                    ("emission_color", "glow_colour")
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
                if see_through && into == "colour" && !pictures.iter().any(|(name, _)| **name == *"opacity") {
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
            "roughness" | "metallic" | "opacity" => {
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
                if number(one, "upside_down", 0.0) != 0.0 {
                    let less = edit.add_node("value_math", [-140.0, y])?;
                    edit.set(&less, "operation", "subtract".into())?;
                    edit.set(&less, "a", 1.0.into())?;
                    edit.connect(&from, out, &less, "b")?;
                    (from, out) = (less, "value");
                }
                edit.connect(&from, out, &surface, what)?;
            }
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

/// Looks into the model files of what is picked for materials that are new.
fn import_materials(desk: &Desk, state: &State, args: &Args) -> Result<()> {
    let scene = &state.scene;
    let given = args.nodes(state)?;
    let mut all: Vec<Name> = vec![];
    for id in state.picked.iter() {
        let node = scene.objects().get(id).and_then(|o| o.node());
        all.extend(node.into_iter().flat_map(|node| scene.steps(node, 200)));
    }
    struct One {
        node: Name,
        path: Name,
        /// The one object of the file that it shows, when it isn't all of it.
        part: Name,
        /// What the scene has a material for.
        known: HashSet<Name>,
    }
    let mut files: Vec<One> = vec![];
    for id in given.iter().chain(&all) {
        let Some(node) = scene.nodes().get(id).filter(|n| *n.kind == *NODE) else {
            continue;
        };
        let path = node.setting("path").and_then(Value::text).unwrap_or_default();
        if !path.trim().is_empty() && !files.iter().any(|one| one.node == *id) {
            let part = node.setting("part").and_then(Value::text).unwrap_or_default();
            let slots = node.setting(SLOTS).and_then(Value::map).into_iter().flat_map(Map::iter);
            let is_there = |id: &Value| id.text().is_some_and(|id| scene.materials().get(id).is_some());
            files.push(One {
                node: id.clone(),
                path: path.trim().into(),
                part: part.into(),
                known: slots
                    .filter(|(_, id)| is_there(id))
                    .map(|(name, _)| name.clone())
                    .collect(),
            });
        }
    }
    ensure!(!files.is_empty(), "Pick an object that shows a model file");
    let (to, fps) = (desk.clone(), scene.fps());
    desk.jobs().start(
        "import materials",
        ("Importing", "materials"),
        Urgency::Hand,
        move |job| {
            let mut models: HashMap<Name, Model> = HashMap::new();
            let read = |One {
                            node,
                            path,
                            part,
                            known,
                        }: One| {
                job.check()?;
                // a model that was parted is shown by thousands
                let model = match models.entry(path.clone()) {
                    Entry::Occupied(known) => known.into_mut(),
                    Entry::Vacant(new) => new.insert(Model::open(Path::new(&*path), fps)?),
                };
                // one object of the file has only what is on it
                let mut used = vec![part.is_empty(); model.materials.len()];
                if let Some(thing) = model.called(&part) {
                    model.read_own(model.frames[0], thing, false, |piece| {
                        piece.materials.iter().filter_map(|m| m.1).for_each(|m| used[m] = true);
                        Ok(())
                    })?;
                }
                let all = model.materials.iter().zip(used);
                let all = all.filter(|(m, is)| *is && !known.contains(&*m.name));
                Ok((node, all.map(|(m, _)| described_as(m)).collect::<Map>()))
            };
            files.into_iter().map(read).collect::<Result<Vec<_>>>()
        },
        move |found| match found {
            Ok(found) => {
                for (node, materials) in found.into_iter().filter(|(_, new)| !new.is_empty()) {
                    to.run(
                        "add_materials",
                        [("node", Value::Text(node)), ("materials", Value::Map(materials))],
                    );
                }
            }
            Err(e) => to.tell(&format!("{e:#}"), true),
        },
    );
    Ok(())
}
