// SPDX-License-Identifier: GPL-3.0-or-later
//! Keys and time: setting and removing keys, moving them, and which frames there are.

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_nodes::Thing;
use orrastra_scene::{
    Action, Channel, EXTRAPOLATIONS, IN_BETWEENS, Kind, Map, Name, Object, PARTS, Range, SAME_FRAME, Scene, Setting,
    Value, constraint_of, each_key, setting_of, tidy, with_key, without_key,
};

use super::settings::{self, give, split};
use super::{ALWAYS, Args, Command, PICKED, Run, maybe, objects, one_of, plain, text};
use crate::keyed::{Keyed, channels_of, key_for, part_of};
use crate::look::{Go, Look};
use crate::{Edit, State};

pub(super) fn list() -> Vec<Command> {
    let (change, window) = (Run::Change, Run::Window);
    let has: fn(&State) -> Option<&'static str> = |s| match PICKED(s) {
        Some(why) => Some(why),
        None => {
            let keyed = |id: &Name| s.scene.objects().get(id).is_some_and(|o| o.action().is_some());
            (!s.picked.iter().any(keyed)).then_some("Nothing that is picked has keys")
        }
    };
    let owner = || {
        [
            maybe(text("object", "Object", "What has the setting; or name a node")),
            maybe(text("node", "Node", "What has the setting; or name an object")),
            text(
                "param",
                "Setting",
                "location, location.x, or constraints.<id>.influence",
            ),
        ]
    };
    let step = |id, name, keys, help, run: fn(&mut Look, &Args)| Command {
        keys,
        words: "time timeline frame jump",
        ..plain(id, name, ("Animation", 0), help, window(run))
    };
    vec![
        Command {
            words: "animation start stop run time",
            icon: None,
            ..step("play", "Play", &["Space"], "Play from here, or stop", |l, _| {
                l.plays = !l.plays
            })
        },
        step(
            "first_frame",
            "First Frame",
            &["Shift+Left"],
            "Go to where the scene starts",
            |l, _| l.go = Some(Go::First),
        ),
        step(
            "last_frame",
            "Last Frame",
            &["Shift+Right"],
            "Go to where the scene ends",
            |l, _| l.go = Some(Go::Last),
        ),
        step(
            "previous_frame",
            "Previous Frame",
            &["Left"],
            "Go back one frame",
            |l, _| l.go = Some(Go::By(-1.0)),
        ),
        step("next_frame", "Next Frame", &["Right"], "Go on one frame", |l, _| {
            l.go = Some(Go::By(1.0))
        }),
        step(
            "previous_key",
            "Previous Key",
            &["Down"],
            "Go back to the last key of what is picked",
            |l, _| l.go = Some(Go::Key(false)),
        ),
        step(
            "next_key",
            "Next Key",
            &["Up"],
            "Go on to the next key of what is picked",
            |l, _| l.go = Some(Go::Key(true)),
        ),
        Command {
            keys: &["I"],
            words: "keyframe animate auto insert",
            inputs: vec![
                objects(),
                one_of(
                    "what",
                    "What",
                    "Which numbers get a key",
                    &["place", "location", "rotation", "scale"],
                ),
            ],
            refuses: PICKED,
            long: true,
            ..plain(
                "insert_key",
                "Insert Keyframe",
                ("Animation", 1),
                "Set a key on location, rotation and scale of what is picked, at this frame",
                change(insert),
            )
        },
        Command {
            words: "keyframe animate",
            inputs: owner()
                .into_iter()
                .chain([maybe(text(
                    "value",
                    "Value",
                    "What it is to be at this frame; as it is when left out",
                ))])
                .collect(),
            ..plain(
                "set_key",
                "Key a Setting...",
                ("Animation", 1),
                "Set a key on one setting, at this frame",
                change(set_key),
            )
        },
        Command {
            words: "keyframe unkey remove",
            inputs: owner().into(),
            ..plain(
                "delete_setting_key",
                "Delete the Key of a Setting...",
                ("Animation", 1),
                "Remove the key one setting has at this frame",
                change(delete_setting_key),
            )
        },
        Command {
            keys: &["Alt+I"],
            words: "keyframe remove unkey",
            inputs: vec![objects()],
            refuses: has,
            long: true,
            ..plain(
                "delete_key",
                "Delete Keyframe",
                ("Animation", 1),
                "Remove every key what is picked has at this frame",
                change(|e, a| each(e, a, delete_key)),
            )
        },
        Command {
            words: "animation remove keyframes",
            inputs: vec![objects()],
            refuses: has,
            long: true,
            ..plain(
                "clear_keys",
                "Clear Keyframes",
                ("Animation", 1),
                "Remove all keys of what is picked. It stays as it is at this frame",
                change(|e, a| each(e, a, clear)),
            )
        },
        Command {
            words: "interpolation easing ease curve bounce elastic",
            inputs: vec![
                objects(),
                one_of("in_between", "In-Between", "How it goes on from the key", &IN_BETWEENS),
                one_of(
                    "way",
                    "Easing",
                    "Which end of it is eased",
                    &["auto", "in", "out", "in_out"],
                ),
            ],
            refuses: has,
            long: true,
            ..plain(
                "set_in_between",
                "In-Between...",
                ("Animation", 2),
                "How what is picked goes from its last key before this frame, or on it, to the next",
                change(|e, a| {
                    let (how, way) = (Name::from(a.text("in_between")), Name::from(a.text("way")));
                    each(e, a, |e, id| in_between(e, id, &how, &way))
                }),
            )
        },
        Command {
            words: "extrapolation before after last loop",
            inputs: vec![
                objects(),
                one_of(
                    "how",
                    "How",
                    "Stay, go on as fast as it came, or do it again and again",
                    &EXTRAPOLATIONS,
                ),
            ],
            refuses: has,
            long: true,
            ..plain(
                "extend_keys",
                "Before and After the Keys...",
                ("Animation", 2),
                "What happens before the first key and after the last of what is picked",
                change(|e, a| {
                    let how = Name::from(a.text("how"));
                    each(e, a, |e, id| {
                        channels(e, id, |_, channel| {
                            let mut all = as_map(channel);
                            all.set("extrapolation", Value::Text(how.clone()));
                            Some(Value::Map(all))
                        })
                    })
                }),
            )
        },
        Command {
            words: "channel curve modifiers cycles noise keyframes",
            inputs: owner()
                .into_iter()
                .chain([maybe(text(
                    "keys",
                    "Keys",
                    "{\"keys\": [[1, 0, \"smooth\"], [24, 2, \"linear\"]], \"modifiers\": []}; nothing takes them away",
                ))])
                .collect(),
            ..plain(
                "set_channel",
                "All Keys of a Setting...",
                ("Animation", 2),
                "Write all keys of one number at once, with its curve modifiers",
                change(set_channel),
            )
        },
        Command {
            words: "move offset retime everything",
            inputs: vec![number(
                "by",
                "By",
                "How many frames later; less than zero is earlier",
                0.0,
                false,
            )],
            long: true,
            ..plain(
                "shift_time",
                "Shift Everything in Time...",
                ("Animation", 3),
                "Move all keys of the scene, parents that change and moves with a start, by the same number of frames",
                change(shift),
            )
        },
        Command {
            words: "length duration start end fps rate",
            inputs: vec![
                maybe(number("start", "Start", "The first frame", 0.0, true)),
                maybe(number("end", "End", "The last frame", 240.0, true)),
                maybe(Setting {
                    kind: Kind::Number(Range {
                        min: 0.1,
                        max: 1000.0,
                        ..range(false)
                    }),
                    ..number("fps", "Frames per Second", "", 24.0, false)
                }),
            ],
            refuses: ALWAYS,
            ..plain(
                "set_frames",
                "Frame Range...",
                ("Animation", 3),
                "The first and the last frame, and how many go by in a second",
                change(set_frames),
            )
        },
    ]
}

fn range(whole: bool) -> Range {
    Range {
        min: -1e6,
        max: 1e6,
        usual: None,
        step: 1.0,
        decimals: if whole { 0 } else { 2 },
        whole,
    }
}

fn number(id: &str, name: &str, help: &str, default: f64, whole: bool) -> Setting {
    Setting {
        kind: Kind::Number(range(whole)),
        unit: "".into(),
        default: if whole {
            Value::from(default as i64)
        } else {
            default.into()
        },
        ..text(id, name, help)
    }
}

fn each(edit: &mut Edit, args: &Args, run: impl Fn(&mut Edit, &Name) -> Result<()>) -> Result<()> {
    args.objects(&edit.state)?.iter().try_for_each(|id| run(edit, id))
}

/// An object or a node, by what the command was given.
pub(super) enum Whose {
    Object(Name, Object),
    Node(Name, orrastra_scene::Node),
}

impl Whose {
    pub fn of(edit: &Edit, is_node: bool, id: &Name) -> Result<Whose> {
        Ok(match is_node {
            true => Whose::Node(id.clone(), edit.bare_node(id)?),
            false => Whose::Object(id.clone(), edit.bare_object(id)?),
        })
    }

    pub fn thing(&self) -> Thing<'_> {
        match self {
            Whose::Object(_, object) => Thing::Object(object),
            Whose::Node(_, node) => Thing::Node(node),
        }
    }

    pub fn id(&self) -> &Name {
        match self {
            Whose::Object(id, _) | Whose::Node(id, _) => id,
        }
    }

    pub fn is_node(&self) -> bool {
        matches!(self, Whose::Node(..))
    }
}

fn whose(edit: &Edit, args: &Args) -> Result<Whose> {
    match (args.text("object"), args.text("node")) {
        ("", "") => {
            let id = edit
                .state
                .active
                .clone()
                .ok_or_else(|| anyhow!("Whose setting? Name an object or a node"))?;
            Ok(Whose::Object(id.clone(), edit.bare_object(&id)?))
        }
        (id, "") => Ok(Whose::Object(id.into(), edit.bare_object(id)?)),
        ("", id) => Ok(Whose::Node(id.into(), edit.bare_node(id)?)),
        _ => bail!("Name an object or a node, not both"),
    }
}

/// Changes the keys of what the command was given.
fn with_action(edit: &mut Edit, args: &Args, change: impl FnOnce(&mut Action) -> Result<()>) -> Result<()> {
    match whose(edit, args)? {
        Whose::Object(id, mut object) => {
            let label = edit.label(&id);
            edit.keys_of(&id, &mut object, &label, change)?;
            // the keys may be gone, and the record with them
            if object
                .action()
                .is_some_and(|a| edit.state.scene.actions().get(a).is_none())
            {
                object.take("action");
            }
            edit.put_bare_object(&id, object);
        }
        Whose::Node(id, mut node) => {
            let label = edit
                .state
                .scene
                .kind(&node)
                .map_or(node.kind.clone(), |k| k.name.clone());
            edit.keys_of(&id, &mut node, &label, change)?;
            if node
                .action()
                .is_some_and(|a| edit.state.scene.actions().get(a).is_none())
            {
                node.set_all("action", Value::Null);
            }
            edit.put_bare_node(&id, node);
        }
    }
    Ok(())
}

/// The setting a script means, and which number of it.
pub(super) fn described<'a>(
    scene: &Scene,
    thing: &'a Whose,
    param: &'a str,
) -> Result<(&'a Setting, &'a str, Option<usize>)> {
    let (setting, part) = split(param);
    let known = match thing {
        Whose::Object(_, object) => {
            let fixed = [
                "label",
                "node",
                "parent",
                "parent_takes",
                "rotation_mode",
                "collections",
            ];
            ensure!(
                !fixed.contains(&setting),
                "{} can't have keys",
                setting.replace('_', " ")
            );
            ensure!(
                constraint_of(setting).is_none_or(|(_, own)| own != "target"),
                "The target of a constraint can't have keys. Use the influence of two"
            );
            settings::described(object, setting)
        }
        Whose::Node(_, node) => scene.kind(node).and_then(|k| k.setting(setting)),
    };
    let known = known.ok_or_else(|| anyhow!("There is no setting {setting} here"))?;
    let part = match part {
        Some(part) => {
            let i = (0..known.wide()).find(|i| *known.channel(*i) == *part);
            Some(i.ok_or_else(|| anyhow!("{} has no part {part}", known.name))?)
        }
        None => None,
    };
    Ok((known, setting, part))
}

/// The channel for what a script means. Channels count the numbers of a setting as X, Y, Z, W, also those of a color, and of a
/// turn that begins with W.
pub(super) fn channel(scene: &Scene, thing: &Whose, param: &str) -> Result<String> {
    let (_, setting, part) = described(scene, thing, param)?;
    Ok(match part {
        Some(i) => {
            let part = PARTS.get(i).ok_or_else(|| anyhow!("{param} can't have keys"))?;
            format!("{setting}.{part}")
        }
        None => setting.into(),
    })
}

/// A key on each number of a setting, or on one of them, holding what it is now. The first one holds what was typed: layers
/// stay on top of it.
fn put_key(action: &mut Action, frame: f64, param: &str, now: &Value, typed: &Value) -> Result<()> {
    let setting = setting_of(param);
    let paths = match () {
        () if action.channel(setting).is_some() => vec![setting.to_string()],
        () if setting != param => vec![param.to_string()],
        () => channels_of(setting, now),
    };
    for path in paths {
        let part = |of| part_of(&path, of).ok_or_else(|| anyhow!("There is no {path}"));
        let channel = action.channel(&path).cloned();
        let key = match &channel {
            Some(channel) => key_for(channel, frame, &part(now)?, &part(now)?, &[]),
            None => part(typed)?,
        };
        action.set_channel(&path, Some(with_key(channel.as_ref(), frame, key)));
    }
    Ok(())
}

fn insert(edit: &mut Edit, args: &Args) -> Result<()> {
    let (what, frame) = (args.text("what").to_string(), edit.time().frame);
    each(edit, args, |edit, id| {
        let (now, mut object) = (edit.object(id)?, edit.bare_object(id)?);
        let rotation = match now.setting("rotation_mode").and_then(Value::text) {
            Some("QUATERNION") => "rotation_quaternion",
            Some("AXIS_ANGLE") => "rotation_axis_angle",
            _ => "rotation",
        };
        let all = [("location", "location"), ("rotation", rotation), ("scale", "scale")];
        let (label, typed) = (edit.label(id), object.clone());
        edit.keys_of(id, &mut object, &label, |action| {
            for (_, setting) in all.iter().filter(|(name, _)| what == "place" || what == *name) {
                let of = |object: &Object| object.setting(setting).cloned().unwrap_or(Value::Null);
                put_key(action, frame, setting, &of(&now), &of(&typed))?;
            }
            Ok(())
        })?;
        edit.put_bare_object(id, object);
        Ok(())
    })
}

fn set_key(edit: &mut Edit, args: &Args) -> Result<()> {
    let frame = edit.time().frame;
    let thing = whose(edit, args)?;
    let param = channel(&edit.state.scene, &thing, args.text("param"))?;
    let setting = setting_of(&param).to_string();
    if let Some(value) = args.0.get("value").filter(|v| **v != Value::Null) {
        // by the same door as a hand does
        give(
            edit,
            thing.is_node(),
            thing.id(),
            args.text("param"),
            value.clone(),
            false,
        )?;
    }
    let thing = whose(edit, args)?;
    let now = now_of(edit, &thing, &setting)?;
    let scene = &edit.state.scene;
    let typed = match &thing {
        Whose::Object(id, _) => Keyed::get(&edit.bare_object(id)?, scene, &setting),
        Whose::Node(id, _) => Keyed::get(&edit.bare_node(id)?, scene, &setting),
    };
    let typed = typed.unwrap_or_else(|| now.clone());
    with_action(edit, args, |action| put_key(action, frame, &param, &now, &typed))
}

fn now_of(edit: &Edit, thing: &Whose, setting: &str) -> Result<Value> {
    let scene = &edit.state.scene;
    let value = match thing {
        Whose::Object(id, _) => Keyed::get(&edit.object(id)?, scene, setting),
        Whose::Node(id, _) => Keyed::get(&edit.node(id)?, scene, setting),
    };
    value.ok_or_else(|| anyhow!("There is no setting {setting} here"))
}

fn delete_setting_key(edit: &mut Edit, args: &Args) -> Result<()> {
    let (thing, frame) = (whose(edit, args)?, edit.time().frame);
    let param = channel(&edit.state.scene, &thing, args.text("param"))?;
    let now = now_of(edit, &thing, setting_of(&param))?;
    let mut had = false;
    // its last key gone, it stays as it is now
    let mut last = false;
    with_action(edit, args, |action| {
        let paths: Vec<Name> = action.channels().map(|(p, _)| p.clone()).collect();
        for path in paths.iter().filter(|p| ***p == *param || *setting_of(p) == *param) {
            let channel = action.channel(path).cloned().unwrap_or(Value::Null);
            had |= has_key(&channel, frame);
            let left = without_key(&channel, frame);
            last |= left.is_none();
            action.set_channel(path, left);
        }
        ensure!(
            had,
            "There is no key of {} at this frame",
            args.text("param").replace('_', " ")
        );
        Ok(())
    })?;
    if last {
        give(edit, thing.is_node(), thing.id(), setting_of(&param), now, true)?;
    }
    Ok(())
}

fn has_key(channel: &Value, frame: f64) -> bool {
    Channel::read(channel)
        .keys()
        .any(|k| (k.frame - frame).abs() < SAME_FRAME)
}

/// Changes each channel of an object. None takes one away.
fn channels(edit: &mut Edit, id: &Name, change: impl Fn(&Name, &Value) -> Option<Value>) -> Result<()> {
    let Some(name) = edit.bare_object(id)?.action().cloned() else {
        return Ok(());
    };
    let Some(action) = edit.state.scene.actions().get(&name) else {
        return Ok(());
    };
    let mut action = Action::clone(action);
    action.change_channels(|path, channel| Some((path.clone(), change(path, channel)?)));
    edit.put_action(&name, action);
    Ok(())
}

fn delete_key(edit: &mut Edit, id: &Name) -> Result<()> {
    let (now, frame) = (edit.object(id)?, edit.time().frame);
    channels(edit, id, |_, channel| match has_key(channel, frame) {
        true => without_key(channel, frame),
        false => Some(channel.clone()),
    })?;
    // what lost its last key stays as it is
    let mut bare = edit.bare_object(id)?;
    keep_now(edit, &mut bare, &now);
    edit.put_bare_object(id, bare);
    Ok(())
}

/// Types in what a thing is now wherever it has no keys any more.
fn keep_now(edit: &Edit, bare: &mut Object, now: &Object) {
    let left: Vec<Name> = edit
        .state
        .scene
        .driven(bare.all())
        .into_iter()
        .map(Name::from)
        .collect();
    let mut was = now.clone();
    for name in ["action", "expr"] {
        match bare.all().get(name).cloned() {
            Some(value) => was.set(name, value),
            None => drop(was.take(name)),
        }
    }
    for setting in left {
        was.put(&setting, bare.own(&setting));
    }
    *bare = was;
}

fn clear(edit: &mut Edit, id: &Name) -> Result<()> {
    let (now, mut bare) = (edit.object(id)?, edit.bare_object(id)?);
    let Some(action) = bare.take("action") else {
        return Ok(());
    };
    keep_now(edit, &mut bare, &now);
    edit.put_bare_object(id, bare);
    edit.drop_action(action.text().unwrap_or_default());
    Ok(())
}

fn in_between(edit: &mut Edit, id: &Name, how: &Name, way: &Name) -> Result<()> {
    let frame = edit.time().frame;
    channels(edit, id, |_, channel| {
        let Some(at) = Channel::read(channel)
            .keys()
            .rposition(|k| k.frame <= frame + SAME_FRAME)
        else {
            return Some(channel.clone());
        };
        let mut all = as_map(channel);
        let mut keys = all.get("keys").and_then(Value::list).unwrap_or_default().to_vec();
        let key = Channel::read(channel).keys().nth(at)?;
        let mut new = match &keys[at] {
            Value::Map(key) => key.clone(),
            _ => [("f".into(), key.frame.into()), ("v".into(), key.value.clone())]
                .into_iter()
                .collect(),
        };
        new.set("i", Value::Text(how.clone()));
        match &**way {
            "auto" => drop(new.take("e")),
            _ => new.set("e", Value::Text(way.clone())),
        }
        keys[at] = Value::Map(new);
        all.set("keys", Value::List(keys.into()));
        Some(Value::Map(all))
    })
}

fn as_map(channel: &Value) -> Map {
    match channel {
        Value::Map(all) => all.clone(),
        keys => [("keys".into(), keys.clone())].into_iter().collect(),
    }
}

fn set_channel(edit: &mut Edit, args: &Args) -> Result<()> {
    let thing = whose(edit, args)?;
    let param = channel(&edit.state.scene, &thing, args.text("param"))?;
    let known = described(&edit.state.scene, &thing, args.text("param"))?.0;
    let keys = match args.0.get("keys") {
        None | Some(Value::Null) => None,
        Some(Value::Text(t)) if t.trim().is_empty() => None,
        Some(Value::Text(t)) => Some(Value::read(t)?),
        Some(keys) => Some(keys.clone()),
    };
    let setting = setting_of(&param).to_string();
    let now = now_of(edit, &thing, &setting)?;
    let several = now.list().is_some_and(|l| l.iter().all(|x| x.number().is_some()));
    ensure!(
        !(several && setting == param),
        "{} has several numbers. Name one: {}",
        setting.replace('_', " "),
        (0..known.wide())
            .map(|i| known.channel(i).to_string())
            .collect::<Vec<_>>()
            .join(", ")
    );
    if let Some(keys) = &keys {
        let keys =
            tidy(keys).ok_or_else(|| anyhow!("These are no keys. They are written as [[frame, value, \"smooth\"]]"))?;
        let sort = |v: &Value| (v.number().is_some(), v.text().is_some(), matches!(v, Value::Bool(_)));
        let want = part_of(&param, &now).unwrap_or(Value::Null);
        let fits = Channel::read(&keys).keys().all(|k| sort(k.value) == sort(&want));
        ensure!(fits, "A key holds what the setting is: {}", want.write_short());
    }
    with_action(edit, args, |action| {
        action.set_channel(&param, keys);
        Ok(())
    })
}

fn shift(edit: &mut Edit, args: &Args) -> Result<()> {
    let by = args.0.get("by").and_then(Value::number).unwrap_or_default();
    if by == 0.0 {
        return Ok(());
    }
    let actions: Vec<(Name, Action)> = edit
        .state
        .scene
        .actions()
        .iter()
        .map(|(id, a)| (id.clone(), Action::clone(a)))
        .collect();
    for (id, mut action) in actions {
        action.change_channels(|path, channel| {
            Some((
                path.clone(),
                each_key(channel, |key| (key.frame + by, key.value.clone()), |h| h),
            ))
        });
        edit.put_action(&id, action);
    }
    let later = |of: &Map, what: &str| {
        let mut of = of.clone();
        if let Some(frame) = of.get(what).and_then(Value::number) {
            of.set(what, (frame + by).into());
        }
        of
    };
    let objects: Vec<(Name, Object)> = edit
        .state
        .scene
        .objects()
        .iter()
        .map(|(id, o)| (id.clone(), Object::clone(o)))
        .collect();
    for (id, mut object) in objects {
        for (list, what) in [("parent_later", "frame"), ("constraints", "start_frame")] {
            let Some(all) = object.all().get(list).and_then(Value::list) else {
                continue;
            };
            let all = all.iter().map(|one| match one {
                // a start that is as usual is not in the file
                Value::Map(one) if list == "constraints" && one.text("type").is_some_and(|t| **t == *"follow_path") => {
                    let mut one = one.clone();
                    let start = orrastra_scene::Constraint(one.clone()).number(what);
                    one.set(what, (start + by).into());
                    Value::Map(one)
                }
                Value::Map(one) if list == "parent_later" => Value::Map(later(one, what)),
                one => one.clone(),
            });
            let all = Value::List(all.collect());
            object.set(list, all);
        }
        edit.put_bare_object(&id, object);
    }
    let starts = |n: &orrastra_scene::Node| {
        edit.state
            .scene
            .kind(n)
            .is_some_and(|k| k.setting("start_frame").is_some())
    };
    let nodes = edit.state.scene.nodes().iter().filter(|(_, n)| starts(n));
    let nodes: Vec<(Name, orrastra_scene::Node)> = nodes
        .map(|(id, n)| (id.clone(), orrastra_scene::Node::clone(n)))
        .collect();
    for (id, mut node) in nodes {
        let start = Keyed::get(&node, &edit.state.scene, "start_frame")
            .and_then(|v| v.number())
            .unwrap_or_default();
        node.set("start_frame", (start + by).into());
        edit.put_bare_node(&id, node);
    }
    Ok(())
}

fn set_frames(edit: &mut Edit, args: &Args) -> Result<()> {
    let scene = &edit.state.scene;
    let given = |id: &str| args.0.get(id).and_then(Value::number);
    let [start, end] = scene.frames();
    let (start, end) = (given("start").unwrap_or(start), given("end").unwrap_or(end));
    ensure!(
        end >= start,
        "The last frame, {end}, can't be before the first, {start}"
    );
    ensure!(
        [start, end] != [0.0; 2],
        "A scene of frame 0 alone can't be kept. Let it end later, or start earlier"
    );
    let fps = given("fps").unwrap_or(scene.fps());
    let mut settings = match scene.top("settings") {
        Some(Value::Map(all)) => all.clone(),
        _ => Map::default(),
    };
    let before = settings.clone();
    for (id, value) in [("frame_start", start), ("frame_end", end), ("fps", fps)] {
        let whole = value.fract() == 0.0 && id != "fps";
        let value = if whole { Value::from(value as i64) } else { value.into() };
        if settings.get(id).and_then(Value::number) != value.number() {
            settings.set(id, value);
        }
    }
    if settings != before {
        edit.scene().set_top("settings", Value::Map(settings));
    }
    Ok(())
}
