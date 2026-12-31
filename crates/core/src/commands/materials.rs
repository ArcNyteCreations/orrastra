// SPDX-License-Identifier: GPL-3.0-or-later
//! Materials: making and giving them, what they are made of and how they look. Each object has one, or that of the scene.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_scene::{Kind, MATTER, Map, Material, Matter, Name, Setting, Value, material_setting, matter, stem};

use super::settings::{Count, Task, params};
use super::{Args, Command, PICKED, Run, maybe, new, objects, one_of, plain, text};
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
    let above = |m: &Arc<Material>| m.layers().any(|l| *l == id);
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
    let old = edit.state.scene.materials().get(&id);
    let mut new = Material::clone(old.ok_or_else(|| anyhow!("There is no material {id}"))?);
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
        let Some(s) = material_setting(task.setting()) else {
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
