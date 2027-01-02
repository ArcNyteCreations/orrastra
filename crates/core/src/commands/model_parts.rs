// SPDX-License-Identifier: GPL-3.0-or-later
//! A model file as the objects it holds: each with its parent, its place and its movement. Their shapes still follow the file.

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::{Context, Result, anyhow, bail, ensure};
use orrastra_exchange::{Model, Place};
use orrastra_jobs::Job;
use orrastra_scene::{
    Kind, Map, Matrix, Name, Node, Object, PLACE, STILL, Setting, Transform, Value, lengths, object_setting, outside,
};

use super::models::NODE;
use super::objects::delete_unused;
use super::{Args, Command, PICKED, Run, Where, new, objects, plain};
use crate::edit::checked;
use crate::{Ask, Desk, Edit, State, Urgency};

/// More would fill the memory and the scene's file. The model plays them well as one object.
const MOST_PLACES: usize = 1_000_000;
const MOST_KEYS: usize = 500_000;
/// How far keys may lie beside the file, in meters, degrees and parts of the size.
const NEAR: [f64; 3] = [1e-5, 2e-4, 1e-5];
const MOVES: [&str; 3] = ["location", "rotation", "scale"];

pub(super) fn list() -> Vec<Command> {
    vec![
        Command {
            at: Where::View,
            words: "gltf glb fbx obj explode ungroup hierarchy tree children parts split unpack",
            inputs: vec![objects()],
            refuses: PICKED,
            ..plain(
                "separate_model",
                "Separate Model into Its Objects",
                ("Object", 4),
                "Make the objects in a model file objects of the scene, with their names, parents and movement. Their shapes still follow \
                 the file",
                Run::Outside(find),
            )
        },
        Command {
            menu: None, // what Separate Model into Its Objects ends with
            long: true,
            inputs: vec![
                objects(),
                Setting {
                    id: "trees".into(),
                    name: "Trees".into(),
                    help: "By the id or the name of each object a list of what it parts into, parents first. Each is a map: name, part (its own \
                           name in the file, empty for one without a shape), plain (its points aren't stood upright), parent (its \
                           number in the list), place, keys and materials"
                        .into(),
                    unit: "".into(),
                    kind: Kind::Made,
                    default: Value::Map(Map::default()),
                },
                new(),
            ],
            ..plain(
                "add_model_objects",
                "Separate Model into Its Objects",
                ("", 0),
                "Make objects of what a model file holds, without a look at the file",
                Run::Change(part),
            )
        },
    ]
}

/// What a model is read by.
struct Wanted {
    object: Name,
    path: String,
    names: String,
    offset: f64,
    speed: f64,
    scale: f64,
    /// From what the file calls its middle to the object's origin.
    inner: Matrix,
}

/// The step that shows the file, when it alone makes the object's shape.
fn file_of(scene: &orrastra_scene::Scene, id: &Name) -> Result<Name> {
    let label = scene.label(id);
    let object = scene
        .objects()
        .get(id)
        .ok_or_else(|| anyhow!("There is no object {id}"))?;
    let name = object.node().ok_or_else(|| anyhow!("{label} has no shape"))?;
    let node = scene.nodes().get(name).ok_or_else(|| anyhow!("{label} has no shape"))?;
    if *node.kind != *NODE {
        let has_file = |step: &Name| scene.nodes().get(step).is_some_and(|n| *n.kind == *NODE);
        ensure!(
            !scene.steps(name, 200).iter().any(has_file),
            "{label} has steps that work on the whole model. Take them away first, or separate the model before them"
        );
        bail!("{label} shows no model file");
    }
    ensure!(
        object.paint().is_none(),
        "{label} is painted as a whole, and its paint can't be parted"
    );
    ensure!(
        node.setting("part")
            .and_then(Value::text)
            .unwrap_or_default()
            .is_empty(),
        "{label} is one object of its file already"
    );
    let is_driven = node.action().is_some() || node.all().get("expr").is_some();
    ensure!(
        !is_driven && scene.wires_in(name).next().is_none(),
        "The File Geometry of {label} has keys, expressions or wires. Take them away first"
    );
    Ok(name.clone())
}

fn find(desk: &Desk, state: &State, args: &Args) -> Result<()> {
    let scene = &state.scene;
    let edit = Edit::new(state.clone());
    let mut all = vec![];
    for id in args.clone().by_id(state)?.objects(state)? {
        let label = scene.label(&id);
        let node = edit.node(&file_of(scene, &id)?)?;
        let word = |id: &str| {
            node.setting(id)
                .and_then(Value::text)
                .unwrap_or_default()
                .trim()
                .to_owned()
        };
        let number = |id: &str, usual: f64| node.setting(id).and_then(Value::number).unwrap_or(usual);
        let path = word("path");
        ensure!(!path.is_empty(), "{label} shows no model file yet");
        ensure!(
            !outside::has_frames(&path),
            "{label} shows another file at each frame, so it has no objects that last"
        );
        all.push(Wanted {
            path,
            names: word("objects"),
            offset: number("offset", 0.0),
            speed: number("speed", 1.0),
            scale: number("scale", 1.0),
            inner: edit.object(&id)?.transform().from_shape(),
            object: id,
        });
    }
    let (to, fps, version) = (desk.clone(), scene.fps(), state.version);
    desk.jobs().start(
        "separate model",
        ("Separating", "the model"),
        Urgency::Hand,
        move |job| {
            let many = all.len() as f32;
            let mut trees = vec![];
            for (i, one) in all.into_iter().enumerate() {
                trees.push((tree(&one, fps, job, |done| (i as f32 + done) / many)?, one.object));
            }
            Ok(trees)
        },
        move |found| {
            let found = match found {
                Ok(found) => found,
                Err(why) => return to.tell(&format!("{why:#}"), true),
            };
            if to.now().version != version {
                return to.tell(
                    "Nothing was separated, because the scene changed meanwhile. Try again",
                    true,
                );
            }
            let ids = found.iter().map(|(_, id)| Value::Text(id.clone())).collect();
            let trees: Map = found.into_iter().map(|(tree, id)| (id, tree)).collect();
            to.ask(Ask {
                id: "add_model_objects".into(),
                args: [
                    ("objects".into(), Value::List(ids)),
                    ("trees".into(), Value::Map(trees)),
                ]
                .into_iter()
                .collect(),
                drag: None,
            });
        },
    );
    Ok(())
}

/// What the file holds, parents first.
fn tree(of: &Wanted, fps: f64, job: &Job, done: impl Fn(f32) -> f32) -> Result<Value> {
    let model = Model::open(Path::new(&of.path), fps)?;
    let file = outside::file_name(&of.path);
    // what has a shape, and all that it hangs on
    let chosen = model.chosen(&of.names);
    let has_shape = |i: usize| chosen[i] && model.things[i].size.points > 0;
    let mut wanted: Vec<bool> = (0..model.things.len()).map(has_shape).collect();
    let many = wanted.iter().filter(|is| **is).count();
    ensure!(many > 0, "There is nothing to show in {file}");
    for i in (0..wanted.len()).rev() {
        if let Some(parent) = model.things[i].parent.filter(|_| wanted[i]) {
            wanted[parent] = true;
        }
    }
    let all: Vec<usize> = (0..wanted.len()).filter(|i| wanted[*i]).collect();
    ensure!(all.len() > 1, "There is only one object in {file}");
    let parent = |i: usize| -> Option<usize> { all.binary_search(&model.things[i].parent?).ok() };

    // at each frame of the scene while the file plays
    let [first, last] = model.frames;
    let plays = of.speed > 0.0 && last > first;
    let from = if plays { first + of.offset } else { 0.0 };
    let to = if plays { from + (last - first) / of.speed } else { from };
    let too_much = || {
        anyhow!("{file} moves too much for keys: too many objects over too many frames. It plays well as one object")
    };
    ensure!((to - from) * (all.len() as f64) < MOST_PLACES as f64, too_much());
    let mut frames = vec![from];
    frames.extend((1..).map(|i| from.floor() + f64::from(i)).take_while(|f| *f < to));
    if to > from {
        frames.push(to);
    }
    let usual = Object::new("", None).transform();
    let mut known: Vec<Vec<Option<[f64; 9]>>> = vec![Vec::with_capacity(frames.len()); all.len()];
    let mut now = vec![usual; all.len()];
    let mut slants = BTreeSet::new();
    for (k, frame) in frames.iter().enumerate() {
        job.is_at(done(0.9 * k as f32 / frames.len() as f32))?;
        let places = model.places(first + (frame - from) * of.speed.max(0.0))?;
        for (at, i) in all.iter().enumerate() {
            let own = placed(&places[*i], of.scale);
            let local = match parent(*i) {
                Some(p) => placed(&places[all[p]], of.scale).back().map(|back| back.of(&own)),
                None => Some(of.inner.of(&own)),
            };
            // it can't be told while its parent has no size
            known[at].push(local.map(|local| {
                let next = stands(&now[at], &local);
                if k > 0 && !same_turn(&next.slant, &now[at].slant) {
                    slants.insert(at);
                }
                now[at] = next;
                // files write most turns with few digits
                let degrees = next.rotation.degrees().1.map(|x| (x * 1e5).round() / 1e5);
                let [l, r, s] = [next.location, degrees, next.scale];
                [l[0], l[1], l[2], r[0], r[1], r[2], s[0], s[1], s[2]]
            }));
        }
    }
    if let Some(at) = slants.first() {
        bail!(
            "{} is slanted in {file}, and ever more or less so, which keys can't say. The model plays well as one object",
            model.things[all[*at]].name
        );
    }

    let mut used: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); model.things.len()];
    model.read(first, &chosen, |piece| {
        job.check()?;
        used[piece.thing].extend(piece.materials.iter().filter_map(|(_, material)| *material));
        Ok(())
    })?;

    let (mut tree, mut keys) = (vec![], 0);
    for (at, i) in all.iter().enumerate() {
        let thing = &model.things[*i];
        let mut one = Map::default();
        one.set("name", Value::Text(thing.name.clone()));
        one.set(
            "part",
            if has_shape(*i) {
                Value::from(&*thing.own_name)
            } else {
                "".into()
            },
        );
        if thing.plain {
            one.set("plain", true.into());
        }
        if let Some(parent) = parent(*i) {
            one.set("parent", (parent as f64).into());
        }
        let filled = filled(&known[at]);
        let (mut place, mut channels) = (Map::default(), Map::default());
        for (group, name) in MOVES.iter().enumerate() {
            let three: [f64; 3] = std::array::from_fn(|k| filled[0][3 * group + k]);
            place.set(name, three.into());
            for (k, axis) in ["x", "y", "z"].iter().enumerate() {
                let all: Vec<f64> = filled.iter().map(|all| all[3 * group + k]).collect();
                let largest = all.iter().fold(0.0, |most: f64, x| most.max(x.abs()));
                let near = NEAR[group] * if group == 2 { largest.max(1e-9) } else { 1.0 };
                let needed = thinned(&frames, &all, near);
                if needed.is_empty() {
                    continue;
                }
                keys += needed.len();
                ensure!(keys <= MOST_KEYS, too_much());
                let key = |k: &usize| Value::List([frames[*k].into(), all[*k].into(), "linear".into()].into());
                channels.set(&format!("{name}.{axis}"), Value::List(needed.iter().map(key).collect()));
            }
        }
        let mut slanted = Object::new("", None);
        slanted.set_transform(&now[at]);
        if let Some(slant) = slanted.take("slant") {
            place.set("slant", slant);
        }
        one.set("place", Value::Map(place));
        if !channels.is_empty() {
            one.set("keys", Value::Map(channels));
        }
        if !used[*i].is_empty() {
            let names = used[*i].iter().map(|m| Value::from(&*model.materials[*m].name));
            one.set("materials", Value::List(names.collect()));
        }
        tree.push(Value::Map(one));
    }
    Ok(Value::List(tree.into()))
}

fn placed(place: &Place, scale: f64) -> Matrix {
    Matrix {
        turn: place.map(|[x, y, z, _]| [x, y, z]),
        at: place.map(|row| row[3] * scale),
    }
}

/// Standing there, turned as near to how it was as it goes.
fn stands(was: &Transform, place: &Matrix) -> Transform {
    was.at(place).unwrap_or(Transform {
        // without a size nobody sees how it is turned
        location: place.at,
        scale: lengths(&place.turn),
        slant: STILL,
        ..*was
    })
}

fn same_turn(a: &orrastra_scene::Turn, b: &orrastra_scene::Turn) -> bool {
    a.as_flattened()
        .iter()
        .zip(b.as_flattened())
        .all(|(a, b)| (a - b).abs() < 1e-4)
}

/// Those that can't be told are as the one before, and the first ones as the first that can.
fn filled(all: &[Option<[f64; 9]>]) -> Vec<[f64; 9]> {
    let still = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
    let mut last = all.iter().flatten().next().copied().unwrap_or(still);
    all.iter()
        .map(|one| {
            last = one.unwrap_or(last);
            last
        })
        .collect()
}

/// Which of these values are needed as keys, so that straight lines between them come near to all others. None when it never changes.
fn thinned(frames: &[f64], all: &[f64], near: f64) -> Vec<usize> {
    if all.iter().all(|x| (x - all[0]).abs() <= near) {
        return vec![];
    }
    let mut keys = vec![0];
    let (mut from, mut low, mut high) = (0, f64::NEG_INFINITY, f64::INFINITY);
    for i in 1..all.len() {
        let slope = |from: usize, x: f64| (x - all[from]) / (frames[i] - frames[from]);
        let straight = slope(from, all[i]);
        if straight < low || straight > high {
            from = i - 1;
            keys.push(from);
            (low, high) = (f64::NEG_INFINITY, f64::INFINITY);
        }
        low = low.max(slope(from, all[i] - near));
        high = high.min(slope(from, all[i] + near));
    }
    keys.push(all.len() - 1);
    keys
}

fn part(edit: &mut Edit, args: &Args) -> Result<()> {
    let all = args.objects(&edit.state)?;
    let trees = args.0.get("trees").and_then(Value::map).cloned().unwrap_or_default();
    let mut many = 0;
    for id in &all {
        let tree = trees.get(id).or_else(|| trees.get(&edit.label(id)));
        let tree = tree.and_then(Value::list);
        let tree = tree.with_context(|| format!("Which objects are in {}?", edit.label(id)))?;
        many += tree.len();
        part_one(edit, id, tree)?;
    }
    edit.pick(all);
    edit.say_done(format!("Made {many} objects. Their parent takes all of them along"));
    Ok(())
}

fn part_one(edit: &mut Edit, id: &Name, tree: &[Value]) -> Result<()> {
    let old = file_of(&edit.state.scene, id)?;
    let was = edit.bare_node(&old)?;
    let whole = edit.bare_object(id)?;
    let slots = was
        .setting("materials")
        .and_then(Value::map)
        .cloned()
        .unwrap_or_default();
    let mut like = whole.clone();
    let gone = ["node", "action", "expr", "constraints", "locked", "origin_part"];
    let own: Vec<Name> = whole.all().iter().map(|(what, _)| what.clone()).collect();
    for what in own {
        let is_place = PLACE.contains(&&*what) || what.starts_with("parent") || what.starts_with("lock_");
        if is_place || gone.contains(&&*what) {
            like.take(&what);
        }
    }
    let [x, y] = was.at();
    let mut made: Vec<Name> = vec![];
    for (i, one) in tree.iter().enumerate() {
        let one = one.map().context("An object of a tree is a map")?;
        let name = one.text("name").map_or("Object", |n| n);
        let label = edit.state.scene.free_label(name);
        let new = edit.id()?;
        let mut object = like.clone();
        object.set("label", label.as_str().into());
        let parent = match one.get("parent").and_then(Value::number) {
            Some(parent) => made.get(parent as usize).context("Parents come first")?,
            None => id,
        };
        object.set("parent", Value::Text(parent.clone()));
        for (what, value) in one.map("place").into_iter().flat_map(Map::iter) {
            let value = match object_setting(what) {
                _ if !PLACE.contains(&&**what) => bail!("{what} says nothing about a place"),
                Some(setting) => checked(setting, setting.nearest(value.clone()))?,
                None => value.clone(),
            };
            object.set(what, value);
        }
        let part = one.text("part").map_or("", |p| p);
        if !part.is_empty() {
            let node = edit.id()?;
            let mut settings: Node = was.clone();
            settings.put_at([x + 220.0 * (i % 16) as f64, y + 62.0 * (i / 16) as f64]);
            settings.set("part", part.into());
            settings.set("plain", (one.get("plain") == Some(&Value::Bool(true))).into());
            settings.set("objects", "".into());
            let used = one.get("materials").and_then(Value::list).unwrap_or_default();
            let used = used.iter().filter_map(Value::text);
            let own: Map = used
                .filter_map(|name| Some((name.into(), slots.get(name)?.clone())))
                .collect();
            settings.set("materials", Value::Map(own));
            edit.put_node(&node, settings);
            object.set("node", Value::Text(node));
        }
        if let Some(keys) = one.map("keys").filter(|keys| !keys.is_empty()) {
            edit.keys_of(&new, &mut object, &label, |action| {
                for (channel, keys) in keys.iter() {
                    let (what, _) = channel.split_once('.').unwrap_or((channel, ""));
                    ensure!(
                        MOVES.contains(&what),
                        "Keys are for where an object is, not for {channel}"
                    );
                    action.set_channel(channel, Some(keys.clone()));
                }
                Ok(())
            })?;
        }
        edit.put_bare_object(&new, object);
        made.push(new);
    }
    let mut whole = whole;
    whole.take("node");
    edit.put_bare_object(id, whole);
    delete_unused(edit, old);
    Ok(())
}
