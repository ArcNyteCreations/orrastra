// SPDX-License-Identifier: GPL-3.0-or-later
//! Expressions on settings. In the file they name what they read by its id, so a new name breaks nothing. People read and type labels.

use anyhow::{Result, anyhow, ensure};
use orrastra_nodes::{Expression, Thing, looked_at};
use orrastra_scene::{Map, Name, Node, PARTS, Scene, Setting, User, Value, is_id, kinds, replace_names, setting_of};

use super::keys::{Whose, channel, described};
use super::settings::{STEPS, alike_nodes, give, owners, params};
use super::{Args, Command, Run, maybe, objects, plain, text};
use crate::Edit;
use crate::keyed::{Keyed, part_of};

pub(super) fn list() -> Vec<Command> {
    let alike = Setting {
        help: "Other objects whose shapes have the same step: it changes in them too".into(),
        ..objects()
    };
    vec![Command {
        words: "driver formula live link animate = #",
        inputs: vec![
            maybe(text("object", "Object", "One, or a list of them; or name a node")),
            maybe(text("node", "Node", "What has the setting; or name an object")),
            text("param", "Setting", "location.x, or a list of such"),
            text(
                "text",
                "Expression",
                "Such as sin(T * 2) + ch(\"Ball.radius\"). T is seconds, F the frame, value the number without it. Empty takes it away",
            ),
            maybe(text(
                "value",
                "Value",
                "What it is to be when the expression is taken away; as it is when left out",
            )),
            alike,
        ],
        ..plain(
            "set_expression",
            "Set an Expression...",
            ("Animation", 1),
            "Have a number worked out at every moment, from the time and from other settings",
            Run::Change(set),
        )
    }]
}

fn set(edit: &mut Edit, args: &Args) -> Result<()> {
    let typed = args.text("text").trim().trim_start_matches(['=', '#']).trim();
    let is_node = !args.text("node").is_empty();
    let ids = if is_node {
        alike_nodes(edit, args)?.0
    } else {
        owners(args, "object")?
    };
    for id in ids {
        for param in params(args)? {
            let thing = Whose::of(edit, is_node, &id)?;
            let (s, setting, part) = described(&thing, &param)?;
            let locked = match &thing {
                Whose::Object(_, o) => o.locked(setting),
                Whose::Node(_, n) => n.locked(setting),
            };
            ensure!(!locked, "{} is locked. Right-click it to unlock it", s.name);
            // each number has one of its own
            let of: Vec<Name> = match part {
                Some(_) => vec![param.clone()],
                None if s.wide() > 1 => {
                    let own = s.id.len();
                    (0..s.wide())
                        .map(|i| format!("{setting}{}", &s.channel(i)[own..]).into())
                        .collect()
                }
                None => vec![param.clone()],
            };
            for param in of {
                if typed.is_empty() {
                    take(edit, &thing, &param, args.0.get("value").filter(|v| **v != Value::Null))?;
                } else {
                    let text = with_ids(&edit.state.scene, is_node.then_some(&id), typed)?;
                    put(edit, is_node, &id, &param, &text)?;
                }
            }
        }
    }
    Ok(())
}

fn put(edit: &mut Edit, is_node: bool, id: &Name, param: &str, text: &str) -> Result<()> {
    let thing = Whose::of(edit, is_node, id)?;
    let channel = channel(&thing, param)?;
    let number = thing.thing().number_without(&edit.state.scene, &channel);
    number.map_err(|why| anyhow!("{param} takes no expression: {why}"))?;
    write(edit, thing, &channel, Some(text));
    let user = if is_node { User::Node } else { User::Object };
    let circle = orrastra_nodes::in_circle(&edit.state.scene, &user(id.clone()), &channel);
    ensure!(!circle, "It would read itself, straight or through others");
    Ok(())
}

/// Takes one away. The setting stays as it is now, or becomes `value`.
fn take(edit: &mut Edit, thing: &Whose, param: &str, value: Option<&Value>) -> Result<()> {
    let (is_node, id) = (thing.is_node(), thing.id().clone());
    let channel = channel(thing, param)?;
    let now = match thing {
        Whose::Object(id, _) => Keyed::get(&edit.object(id)?, setting_of(&channel)),
        Whose::Node(id, _) => Keyed::get(&edit.node(id)?, setting_of(&channel)),
    };
    write(edit, Whose::of(edit, is_node, &id)?, &channel, None);
    let bare = Whose::of(edit, is_node, &id)?;
    let action = bare.thing().all().text("action");
    let action = action.and_then(|a| edit.state.scene.actions().get(a));
    let keyed = action.is_some_and(|a| {
        let mut all = a.every_channel();
        all.any(|(path, _)| **path == *channel || **path == *setting_of(&channel))
    });
    let to = match value {
        Some(value) => Some(value.clone()),
        None if keyed => None, // its keys say what it is
        None => now.and_then(|now| part_of(&channel, &now)),
    };
    match to {
        Some(to) => give(edit, is_node, &id, param, to, false),
        None => Ok(()),
    }
}

fn write(edit: &mut Edit, thing: Whose, channel: &str, text: Option<&str>) {
    let mut all = thing.thing().all().map("expr").cloned().unwrap_or_default();
    match text {
        Some(text) => all.set(channel, text.into()),
        None => drop(all.take(channel)),
    }
    let all = if all.is_empty() { Value::Null } else { Value::Map(all) };
    match thing {
        Whose::Object(id, mut object) => {
            object.put_all("expr", all);
            edit.put_bare_object(&id, object);
        }
        Whose::Node(id, mut node) => {
            node.put_all("expr", all);
            edit.put_bare_node(&id, node);
        }
    }
}

/// Whether an expression says what a setting is, or the one number of it that a script names.
pub(super) fn is_said(all: &Map, s: &Setting, setting: &str, channel: Option<&str>) -> bool {
    let i = channel.and_then(|c| (0..s.wide()).find(|i| *s.channel(*i) == *c));
    let own = i.and_then(|i| PARTS.get(i)).map(|part| format!("{setting}.{part}"));
    let mut said = all.map("expr").into_iter().flat_map(Map::iter);
    said.any(|(path, _)| match &own {
        Some(own) => **path == **own || **path == *setting,
        None => setting_of(path) == setting,
    })
}

/// Checks what a person typed, and has it name what it reads by id. `on` is the node it is for: of nodes that are called the same,
/// one of the same shape is meant.
pub fn with_ids(scene: &Scene, on: Option<&Name>, text: &str) -> Result<String> {
    Expression::read(text)?;
    let mut wrong = None;
    let changed = replace_names(text, &mut |name| match meant(scene, on, name) {
        Ok(name) => Some(name),
        Err(why) => {
            wrong.get_or_insert(why);
            None
        }
    });
    match wrong {
        Some(why) => Err(why),
        None => Ok(changed.unwrap_or_else(|| text.into())),
    }
}

/// The same the other way: as people read it. What has no name of its own keeps its id.
pub fn with_labels(scene: &Scene, on: Option<&Name>, text: &str) -> String {
    let named = |name: &str| {
        let (user, _, channel) = looked_at(scene, name).ok()?;
        let label = match &user {
            User::Object(id) => scene.label(id).clone(),
            User::Node(id) => scene.title(id),
            User::Part(_) => return None,
        };
        let shown = format!("{label}.{channel}");
        let fits = !label.contains(['"', '\'', '\\']) && meant(scene, on, &shown).is_ok_and(|same| same == name);
        fits.then_some(shown)
    };
    replace_names(text, &mut |name| named(name)).unwrap_or_else(|| text.into())
}

/// The setting a person means by `Ball.radius`, with the id of what has it.
fn meant(scene: &Scene, on: Option<&Name>, name: &str) -> Result<String> {
    if let Ok((user, thing, own)) = looked_at(scene, name) {
        let (User::Node(id) | User::Object(id) | User::Part(id)) = &user;
        return Ok(format!("{id}.{}", known_channel(id, thing, own)?));
    }
    let cuts = || name.rmatch_indices('.').map(|(i, _)| (&name[..i], &name[i + 1..]));
    let several = |many: usize, label: &str| {
        anyhow!("{many} things are called {label}. Right-click the setting you mean and choose Copy Link")
    };
    for (label, own) in cuts() {
        let all: Vec<&Name> = scene.called(label).collect();
        match all[..] {
            [] => {}
            [id] => {
                let object = scene.objects().get(id).expect("it was found there");
                return Ok(format!("{id}.{}", known_channel(id, Thing::Object(object), own)?));
            }
            _ => return Err(several(all.len(), label)),
        }
    }
    for (label, own) in cuts() {
        // A node is called by its type, unless an old file gave it a name: that is its id, looked for above.
        let types: Vec<&Name> = kinds().iter().filter(|k| *k.name == *label).map(|k| &k.id).collect();
        if types.is_empty() {
            continue;
        }
        let is_one = |id: &Name, node: &Node| is_id(id) && types.contains(&&node.kind);
        let nodes = scene.nodes().iter().filter(|(id, node)| is_one(id, node));
        let mut all: Vec<&Name> = nodes.map(|(id, _)| id).collect();
        if all.len() > 1 {
            let near = on.map(|on| shape_of(scene, on)).unwrap_or_default();
            let here: Vec<&Name> = all.iter().copied().filter(|id| near.contains(id)).collect();
            if !here.is_empty() {
                all = here;
            }
        }
        match all[..] {
            [] => {}
            [id] => {
                let node = scene.nodes().get(id).expect("it was found there");
                return Ok(format!("{id}.{}", known_channel(id, Thing::Node(node), own)?));
            }
            _ => return Err(several(all.len(), label)),
        }
    }
    Err(looked_at(scene, name)
        .err()
        .unwrap_or_else(|| anyhow!("Nothing here is called {name}")))
}

/// Everything in the shapes that a node is part of.
fn shape_of(scene: &Scene, node: &Name) -> Vec<Name> {
    let mut end = node.clone();
    for _ in 0..STEPS {
        let Some(next) = scene.wires_out(&end).next() else {
            break;
        };
        end = next.to.clone();
    }
    scene.steps(&end, 4 * STEPS)
}

/// A channel as files have it, from that or from what scripts call it. It has to be one number.
fn known_channel(id: &Name, thing: Thing, own: &str) -> Result<String> {
    let whose = match thing {
        Thing::Object(object) => Whose::Object(id.clone(), object.clone()),
        Thing::Node(node) => Whose::Node(id.clone(), node.clone()),
    };
    let named = channel(&whose, own).unwrap_or_else(|_| own.into());
    thing.number_without(&Scene::default(), &named)?;
    Ok(named)
}

/// What makes a number follow this one when it is pasted there.
pub fn link(id: &Name, channel: &str) -> String {
    format!("=ch(\"{id}.{channel}\")")
}
