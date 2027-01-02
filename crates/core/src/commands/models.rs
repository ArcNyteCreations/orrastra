// SPDX-License-Identifier: GPL-3.0-or-later
//! Model files of other programs.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::{Result, ensure};
use orrastra_exchange::{ENDINGS, Form, Model, is_model};
use orrastra_scene::{Map, Name, Object, Scene, Value, outside};

use super::their_materials::{described, described_as, material};
use super::{Args, Command, Run, collections, maybe, new, nodes, plain, text};
use crate::{Desk, Edit, State, Urgency};

pub(super) const NODE: &str = "file_geometry";
/// Its setting with the materials of the scene that stand for those of the file.
const SLOTS: &str = "materials";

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
            found.materials = model.materials.iter().map(|m| described_as(m, true)).collect();
            found.left_out = model.left_out;
            for lost in model.materials.iter().flat_map(|m| &m.lost) {
                if !found.left_out.contains(lost) {
                    found.left_out.push(lost.clone());
                }
            }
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
            slots.set(name, Value::Text(material(edit, name, of, outside::file_name(path))?));
        }
    }
    edit.set(node, SLOTS, Value::Map(slots))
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
                Ok((node, all.map(|(m, _)| described_as(m, true)).collect::<Map>()))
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
