// SPDX-License-Identifier: GPL-3.0-or-later
//! Materials: making and giving them, what they are made of and how they look. Each object has one, or that of the scene.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_nodes::on_principled;
use orrastra_scene::{
    DISPLACEMENT, Kind, MATTER, MODELS, Map, Material, Matter, NORMAL, Name, OnTop, READY_FINISHES, SURFACE, Setting,
    Value, material_setting, material_settings, matter, stem,
};

use super::settings::{Count, Task, params};
use super::{Args, Command, PICKED, Run, command, maybe, new, number, objects, one_of, plain, text};
use crate::Edit;

pub(super) fn list() -> Vec<Command> {
    let change = Run::Change;
    let which = |help: &str| text("material", "Material", help);
    let stuff = Setting {
        kind: Kind::Choice(MATTER.iter().filter(|m| !m.old).map(|m| m.id.into()).collect()),
        default: "steel".into(),
        ..text(
            "stuff",
            "Made Of",
            "What it is through and through. It brings its weight and its look",
        )
    };
    vec![
        Command {
            words: "shader surface add steel wood glass metal density",
            inputs: vec![
                objects(),
                stuff,
                maybe(text("label", "Name", "As what it is made of when left out")),
                new(),
            ],
            refuses: PICKED,
            long: true,
            ..plain(
                "new_material",
                "New Material...",
                ("Object", 6),
                "Make a material and give it to what is picked",
                change(make),
            )
        },
        Command {
            words: "assign shader surface look",
            inputs: vec![objects(), which("Its name or id. Empty: that of the scene")],
            refuses: PICKED,
            long: true,
            ..plain(
                "give_material",
                "Give Material...",
                ("Object", 6),
                "Give what is picked a material that is there",
                change(|e, a| {
                    let all = a.objects(&e.state)?;
                    give(e, &all, Some(a.text("material")).filter(|m| !m.is_empty()))
                }),
            )
        },
        Command {
            words: "single user own unlink duplicate shader",
            inputs: vec![objects(), new()],
            refuses: PICKED,
            long: true,
            ..plain(
                "copy_material",
                "Material of Its Own",
                ("Object", 6),
                "Give what is picked a copy of its material, so a change to it shows nowhere else",
                change(copy),
            )
        },
        Command {
            words: "scene usual shader",
            inputs: vec![which("Its name or id. Empty: plain plastic")],
            ..plain(
                "set_default_material",
                "Default Material...",
                ("Object", 6),
                "Which material all objects have that name none",
                change(|e, a| {
                    let id = Some(a.text("material")).filter(|m| !m.is_empty());
                    if e.state.scene.default_material().map(|(id, _)| &**id) != id {
                        e.scene().set_default_material(id);
                    }
                    Ok(())
                }),
            )
        },
        Command {
            words: "delete shader",
            inputs: vec![which("Its name or id")],
            long: true,
            ..plain(
                "remove_material",
                "Remove Material...",
                ("Object", 6),
                "Remove a material. Objects that had it have that of the scene",
                change(remove),
            )
        },
        Command {
            words: "shader value color roughness density",
            inputs: vec![
                which("Its name or id"),
                text(
                    "param",
                    "Setting",
                    "One such as principled.roughness, one number of it such as principled.base_color.r, or a list of them",
                ),
                text("value", "Value", "One for all, or a list with one for each setting"),
                one_of(
                    "how",
                    "How",
                    "Set: to this value. Add, times: by it. Default: back to the default",
                    &["set", "add", "times", "default"],
                ),
            ],
            ..plain(
                "set_material_param",
                "Set a Setting of a Material...",
                ("Object", 6),
                "Change a setting of a material, for all that is made of it",
                change(set),
            )
        },
        Command {
            words: "shader principled bsdf graph tree",
            inputs: vec![which("Its name or id"), new()],
            long: true,
            ..plain(
                "use_material_nodes",
                "Use Nodes for a Material...",
                ("Object", 6),
                "Let a node say how a material looks. A new Principled BSDF gets the numbers it has now",
                change(use_nodes),
            )
        },
        Command {
            words: "shader wire connect output displacement texture color",
            inputs: vec![
                which("Its name or id"),
                text(
                    "param",
                    "What",
                    "surface: all of its look. displacement: the way its surface is moved. Or a setting, such as principled.roughness",
                ),
                text("node", "Node", "The node that gives it. Empty: none any more"),
                text("output", "Output", "Of the node. Its first one that fits when empty"),
            ],
            long: true,
            ..plain(
                "feed_material",
                "Let a Node Say a Setting...",
                ("Object", 6),
                "Let a node give a material its surface, its displacement or one of its settings",
                change(feed),
            )
        },
        Command {
            words: "shader paint primer coat varnish oil film coating thickness",
            inputs: vec![
                which("The one below, by its name or id"),
                text(
                    "of",
                    "Of",
                    "What the layer is: a material by its name or id, or something like oak, glass or plastic",
                ),
                Setting {
                    unit: "m".into(),
                    ..number("thickness", "Thickness", "How thick it lies", 1e-4)
                },
                new(),
            ],
            long: true,
            ..plain(
                "add_material_layer",
                "Add a Layer to a Material...",
                ("Object", 6),
                "Lay paint, primer, varnish or oil on a material, so thick. It lies on top of the layers that are there",
                change(add_layer),
            )
        },
        Command {
            words: "shader polished brushed matte satin cast sandblasted dusty surface",
            inputs: vec![
                which("Its name or id"),
                one_of(
                    "finish",
                    "Finish",
                    "How its surface was worked",
                    &READY_FINISHES.each_ref().map(|f| f.id),
                ),
                new(),
            ],
            long: true,
            ..plain(
                "add_material_finish",
                "Add a Finish to a Material...",
                ("Object", 6),
                "Say how the surface of a material was worked. It stays the same material and weighs the same",
                change(add_finish),
            )
        },
        Command {
            words: "shader delete layer finish coat",
            inputs: vec![which("Its name or id"), on_top()],
            long: true,
            ..plain(
                "remove_on_material",
                "Take a Layer or Finish off a Material...",
                ("Object", 6),
                "Take away what lies on a material. What the layer was made of stays in the scene",
                change(|e, a| {
                    let (id, mut new, list, item) = lying(e, a)?;
                    new.take_off(list, &item);
                    e.put_material(&id, new);
                    Ok(())
                }),
            )
        },
        Command {
            words: "shader order up down layer finish coat",
            inputs: vec![
                which("Its name or id"),
                on_top(),
                one_of("way", "Way", "Up is farther out", &["up", "down"]),
            ],
            long: true,
            ..plain(
                "move_on_material",
                "Move a Layer or Finish of a Material...",
                ("Object", 6),
                "Put a layer or a finish above or below the next one",
                change(|e, a| {
                    let (id, mut new, list, item) = lying(e, a)?;
                    let by = if a.text("way") == "up" { 1 } else { -1 };
                    ensure!(new.move_on_top(list, &item, by), "There is none for it to go past");
                    e.put_material(&id, new);
                    Ok(())
                }),
            )
        },
        Command {
            words: "shader glow shield beam force field hologram plasma effect",
            inputs: vec![
                objects(),
                one_of(
                    "pattern",
                    "Pattern",
                    "What is seen in the light",
                    &["plasma", "cells", "hexagons", "even"],
                ),
                new(),
            ],
            long: true,
            ..plain(
                ENERGY,
                "Energy Surface",
                ("Add", 3),
                "Make what is picked a see-through skin of light with a pattern that moves. With nothing picked it goes on a new ball",
                change(energy),
            )
        },
        Command {
            menu: None,
            ..plain(
                "list_materials",
                "Materials",
                ("", 0),
                "All materials by their ids: what the file says of each, its density in kg/m³, and how many objects have it",
                Run::Answer(|s, _| {
                    let one = |(id, material): (&Name, &Arc<Material>)| {
                        let mut said = material.all().clone();
                        said.set("density", material.density().into());
                        said.set("objects", (s.scene.objects_made_of(id).count() as i64).into());
                        (id.clone(), Value::Map(said))
                    };
                    let all: Map = s.scene.materials().in_order().into_iter().map(one).collect();
                    Ok(Value::Map(all))
                }),
            )
        },
    ]
}

/// What is called so, by its id or by its name.
fn stuff(called: &str) -> Result<&'static Matter> {
    let named = || MATTER.iter().find(|m| m.name.eq_ignore_ascii_case(called));
    matter(called).or_else(named).ok_or_else(|| {
        let all = MATTER.iter().map(|m| m.id);
        anyhow!("{called} isn't known here{}", crate::near::meant(called, all))
    })
}

fn make(edit: &mut Edit, args: &Args) -> Result<()> {
    let of = stuff(args.text("stuff"))?;
    let label = super::objects::tidy(args.text("label")).unwrap_or_else(|| of.name.into());
    let label = edit.state.scene.free_material_label(&label);
    let all = args.objects(&edit.state)?;
    let id = edit.id()?;
    edit.put_material(&id, Material::new(&label, of));
    if all.is_empty() {
        Ok(())
    } else {
        give(edit, &all, Some(&id))
    }
}

/// What lies on a material, as scripts call it.
fn on_top() -> Setting {
    text(
        "item",
        "Which",
        "As in the path of its settings: layers.~l1, or finishes.~f1. The topmost one: layers, or finishes",
    )
}

/// The material with what lies on it, and which one of those is meant.
fn lying(edit: &Edit, args: &Args) -> Result<(Name, Material, OnTop, Name)> {
    let id = named(args)?;
    let of = known(edit, &id)?;
    let item = args.text("item");
    let (list, which) = item.split_once('.').unwrap_or((item, ""));
    let list = OnTop::of(list).ok_or_else(|| anyhow!("Which one? Such as layers.~l1 or finishes.~f1"))?;
    let all = of.on_top(list);
    let found = match which {
        "" => all.last(),
        which => all.iter().find(|(id, _)| ***id == *which),
    };
    let found = found
        .map(|(id, _)| (*id).clone())
        .ok_or_else(|| anyhow!("The material has no {item}"))?;
    Ok((id, of, list, found))
}

fn add_layer(edit: &mut Edit, args: &Args) -> Result<()> {
    let id = named(args)?;
    let mut new = known(edit, &id)?;
    let called = args.text("of");
    ensure!(!called.is_empty(), "What is the layer made of?");
    let said = edit.state.scene.material_said(called).map(|(id, _)| id.clone());
    let of = match said {
        Some(of) => of,
        None => {
            let of = stuff(called)?;
            let label = edit.state.scene.free_material_label(of.name);
            let id = edit.id()?;
            edit.put_material(&id, Material::new(&label, of));
            id
        }
    };
    ensure!(
        of != id,
        "A material can't lie on itself. Make a second one for the layer"
    );
    new.add_layer(&edit.id()?, &of, args.number("thickness").max(0.0));
    edit.put_material(&id, new);
    Ok(())
}

fn add_finish(edit: &mut Edit, args: &Args) -> Result<()> {
    let id = named(args)?;
    let mut new = known(edit, &id)?;
    let ready = READY_FINISHES.iter().find(|f| f.id == args.text("finish"));
    new.add_finish(&edit.id()?, ready.ok_or_else(|| anyhow!("There is no such finish"))?);
    edit.put_material(&id, new);
    Ok(())
}

const ENERGY: &str = "add_energy_surface";

fn energy(edit: &mut Edit, args: &Args) -> Result<()> {
    let mut all = args.objects(&edit.state)?;
    if all.is_empty() {
        let ball = command("add_sphere").expect("it is in the list");
        let ball = ball.inputs(&edit.state, &Args::default())?;
        super::steps::add_object(edit, &ball)?;
        all = args.objects(&edit.state)?;
    }
    let below = edit.state.scene.nodes().len() as f64 * BELOW;
    let node = edit.add_node("energy_surface", [0.0, below])?;
    edit.set(&node, "pattern", args.text("pattern").into())?;
    let id = edit.id()?;
    let mut material = Material::new(&edit.state.scene.free_material_label("Energy Surface"), stuff("glass")?);
    material.feed(SURFACE, Some((&node, "shader")));
    edit.put_material(&id, material);
    give(edit, &all, Some(&id))?;
    edit.state.nodes = [node].into();
    Ok(())
}

pub(super) fn give(edit: &mut Edit, objects: &[Name], material: Option<&str>) -> Result<()> {
    let known = edit.state.scene.objects();
    let all: Vec<Name> = objects
        .iter()
        .filter(|id| known.get(id).is_some_and(|o| o.node().is_some()))
        .cloned()
        .collect();
    ensure!(
        !all.is_empty(),
        "Nothing of this has a shape, so there is nothing to give a material"
    );
    let value = material.map_or(Value::Null, Value::from);
    for id in &all {
        let mut object = edit.object(id)?;
        object.set("material", value.clone());
        edit.put_object(id, object);
    }
    Ok(())
}

fn copy(edit: &mut Edit, args: &Args) -> Result<()> {
    let picked = args.objects(&edit.state)?;
    let among: HashSet<&Name> = picked.iter().collect();
    let scene = &edit.state.scene;
    // one copy for all of the picked that had the same
    let mut by_material: Vec<(Option<Name>, Vec<Name>)> = vec![];
    let mut at: HashMap<Option<&Name>, usize> = HashMap::new();
    for id in &picked {
        let object = scene.objects().get(id).filter(|o| o.node().is_some());
        let Some(object) = object else { continue };
        let own = scene.has_material(object).then(|| object.material()).flatten();
        let i = *at.entry(own).or_insert_with(|| {
            by_material.push((own.cloned(), vec![]));
            by_material.len() - 1
        });
        by_material[i].1.push(id.clone());
    }
    by_material.retain(|(own, _)| {
        let shared = |own: &Name| scene.objects_made_of(own).any(|o| !among.contains(o));
        own.as_ref().is_none_or(shared)
    });
    ensure!(!by_material.is_empty(), "Nothing else has this material");
    for (own, all) in by_material {
        let scene = &edit.state.scene;
        let mut new = match &own {
            Some(own) => scene.materials().get(own).map(|m| Material::clone(m)),
            None => None,
        }
        .unwrap_or_else(|| scene.default_material().map_or(Material::usual(), |(_, m)| m).clone());
        // its nodes are its own too, or a change to them would show elsewhere
        let nodes: Vec<Name> = scene.nodes_of_materials([&new].into_iter()).into_iter().collect();
        if !nodes.is_empty() {
            let piece = scene.piece(&[], &nodes, &[]);
            let ids = super::bring::put(edit, &piece, None)?;
            new = new.with_nodes(&ids);
        }
        let scene = &edit.state.scene;
        let label = new.label().map_or("Material", |l| l).to_owned();
        new.set("label", scene.free_material_label(&label).as_str().into());
        let id = edit.id()?;
        edit.put_material(&id, new);
        give(edit, &all, Some(&id))?;
    }
    Ok(())
}

fn remove(edit: &mut Edit, args: &Args) -> Result<()> {
    let id = named(args)?;
    let scene = &edit.state.scene;
    let all: Vec<Name> = scene.objects_made_of(&id).cloned().collect();
    if scene.default_material().is_some_and(|(default, _)| *default == id) {
        edit.scene().set_default_material(None);
    }
    let above = |m: &Arc<Material>| m.layers_of().any(|l| *l == id);
    let scene = &edit.state.scene;
    let above: Vec<(Name, Material)> = scene
        .materials()
        .iter()
        .filter(|(_, m)| above(m))
        .map(|(other, m)| (other.clone(), m.without_layer(&id)))
        .collect();
    above
        .into_iter()
        .for_each(|(other, new)| edit.put_material(&other, new));
    if !all.is_empty() {
        give(edit, &all, None)?;
    }
    edit.remove_material(&id);
    Ok(())
}

fn named(args: &Args) -> Result<Name> {
    let id = args.text("material");
    ensure!(!id.is_empty(), "Which material?");
    Ok(id.into())
}

fn set(edit: &mut Edit, args: &Args) -> Result<()> {
    let (id, asked) = (named(args)?, params(args)?);
    let mut new = known(edit, &id)?;
    if let [one] = &asked[..]
        && **one == *"label"
    {
        let label = super::objects::tidy(args.text("value"));
        let label = label.ok_or_else(|| anyhow!("A material needs a name"))?;
        if new.label().is_none_or(|l| **l != *label) {
            let label = edit.state.scene.free_material_label(&label);
            new.set("label", label.as_str().into());
            edit.put_material(&id, new);
        }
        return Ok(());
    }
    let mut count = Count::default();
    let scene = &edit.state.scene;
    count.each(&Task::all(args)?, |task| {
        let on_top = new.setting_on_top(task.setting());
        let Some(s) = material_setting(task.setting()).or(on_top.as_ref()) else {
            let all = orrastra_scene::material_settings(new.model()).flat_map(|(_, all)| all);
            bail!(
                "A material has no setting {}{}",
                task.setting(),
                crate::near::meant(task.setting(), all.map(|s| &*s.id))
            )
        };
        let now = new.setting(&s.id).unwrap_or(&s.default).clone();
        match &*s.id {
            "made_of.stuff" => {
                let Some(called) = task.to(s).and_then(|v| Some(v.text()?.to_owned())) else {
                    bail!("What is it made of? Such as steel, oak or glass")
                };
                let of = stuff(&called)?;
                let (plain, before) = (new.looks_plain(), new.stuff());
                new.make_of(of);
                if plain {
                    new.look_like(of); // a look someone made stays
                }
                // one that is only called what it was goes along
                if let Some((before, label)) = before.zip(new.label())
                    && *stem(label) == *before.name
                    && before.id != of.id
                {
                    let label = scene.free_material_label(of.name);
                    new.set("label", label.as_str().into());
                }
                Ok(false)
            }
            "look.model" => {
                let (value, _) = task.of(s, &now)?;
                let plain = new.stuff().filter(|_| new.looks_plain());
                let model = value.text().unwrap_or_default();
                let first = new.all().map("look").is_none_or(|l| l.get(model).is_none());
                new.set(&s.id, value.clone());
                // what steel looks like is known in both
                if let Some(of) = plain.filter(|_| first) {
                    new.look_like(of);
                }
                Ok(false)
            }
            path if path.starts_with("layers.") && path.ends_with(".material") => {
                let called = task.to(s).and_then(|v| Some(v.text()?.to_owned())).unwrap_or_default();
                let of = scene.material_said(&called).map(|(id, _)| id.clone());
                let of = of.ok_or_else(|| anyhow!("There is no material {called}"))?;
                ensure!(of != id, "A material can't lie on itself");
                new.set(path, Value::Text(of));
                Ok(false)
            }
            "made_of.density" if task.is_default() => {
                let usual = new.stuff().map_or(1000.0, |m| m.density);
                new.set(&s.id, usual.into());
                Ok(false)
            }
            _ => {
                let (value, stopped) = task.of(s, &now)?;
                new.set(&s.id, value);
                Ok(stopped)
            }
        }
    });
    count.say(edit)?;
    edit.put_material(&id, new);
    Ok(())
}

/// How far a new node for a material lies from the ones before it in the node editor.
const BELOW: f64 = 62.0;

fn use_nodes(edit: &mut Edit, args: &Args) -> Result<()> {
    by_node(edit, &named(args)?)
}

/// Lets a new node say all of how a material looks. It is picked then.
pub(super) fn by_node(edit: &mut Edit, id: &Name) -> Result<()> {
    let mut new = known(edit, id)?;
    if let Some((node, _)) = new.fed(SURFACE)
        && let Some(node) = edit.state.scene.nodes().name(node).cloned()
    {
        edit.state.nodes = [node].into();
        edit.say("A node says already how it looks. It is picked now".into());
        return Ok(());
    }
    ensure!(
        new.model() == MODELS[0],
        "Its look is told as OpenPBR, and the node is a Principled BSDF. Change its model to Principled BSDF first"
    );
    let below = edit.state.scene.nodes().len() as f64 * BELOW;
    let node = edit.add_node("look_surface", [0.0, below])?;
    let mut left = vec![];
    for s in material_settings(MODELS[0]).flat_map(|(_, all)| all) {
        let Some(name) = s.id.strip_prefix("principled.") else {
            continue;
        };
        let fed = new.fed(&s.id).map(|(node, out)| (node.to_owned(), out.to_owned()));
        let now = new.setting(&s.id).cloned();
        match on_principled(name) {
            Some(to) => {
                edit.set(&node, to, now.unwrap_or(s.default.clone()))?;
                if let Some((from, out)) = fed {
                    if edit.state.scene.nodes().get(&from).is_some() {
                        edit.connect(&from, &out, &node, to)?;
                    }
                    new.feed(&s.id, None);
                }
            }
            None if fed.is_some() || now.is_some_and(|now| now != s.default) => left.push(&*s.name),
            None => {}
        }
    }
    if let Some((from, out)) = new.fed(NORMAL).map(|(node, out)| (Name::from(node), out.to_owned())) {
        if edit.state.scene.nodes().get(&from).is_some() {
            edit.connect(&from, &out, &node, "normal")?;
        }
        new.feed(NORMAL, None);
    }
    new.feed(SURFACE, Some((&node, "shader")));
    edit.put_material(id, new);
    edit.state.nodes = [node].into();
    if !left.is_empty() {
        edit.say(format!(
            "The node has no {}, so that shows no more",
            left.join(" and no ")
        ));
    }
    Ok(())
}

fn feed(edit: &mut Edit, args: &Args) -> Result<()> {
    let (id, to, node) = (named(args)?, args.text("param"), args.text("node"));
    let mut new = known(edit, &id)?;
    let on_top = new.setting_on_top(to);
    let setting = material_setting(to).or(on_top.as_ref());
    // the marks of a tool are the same all over
    let setting = setting.filter(|s| !s.id.starts_with("finishes.") || s.id.ends_with(".amount"));
    let setting = setting.filter(|s| matches!(s.kind, Kind::Number(_) | Kind::Color(_)));
    let looks = setting.is_some_and(|s| !s.id.starts_with("made_of."));
    if !looks && ![SURFACE, NORMAL, DISPLACEMENT].contains(&to) {
        let all = MODELS
            .iter()
            .flat_map(|m| material_settings(m))
            .flat_map(|(_, all)| all);
        let all = all.map(|s| &*s.id).chain([SURFACE, NORMAL, DISPLACEMENT]);
        bail!("No node can say {to} of a material{}", crate::near::meant(to, all));
    }
    if node.is_empty() {
        new.feed(to, None);
    } else {
        let scene = &edit.state.scene;
        let kind = scene
            .kind(&edit.node(node)?)
            .ok_or_else(|| anyhow!("Orrastra doesn't have this type of node"))?;
        let fits = |carries: &str| match to {
            SURFACE => carries == "shader",
            _ => carries == "value",
        };
        let out = args.text("output");
        let out = if out.is_empty() {
            kind.outputs.iter().find(|o| fits(&o.carries))
        } else {
            kind.outputs.iter().find(|o| *o.id == *out).filter(|o| fits(&o.carries))
        };
        let out = out.ok_or_else(|| {
            let what = if to == SURFACE { "a shader" } else { "a value" };
            anyhow!("{} doesn't give {what} there", scene.title(node))
        })?;
        new.feed(to, Some((node, &out.id)));
    }
    edit.put_material(&id, new);
    Ok(())
}

fn known(edit: &Edit, id: &Name) -> Result<Material> {
    let old = edit.state.scene.materials().get(id);
    Ok(Material::clone(
        old.ok_or_else(|| anyhow!("There is no material {id}"))?,
    ))
}
