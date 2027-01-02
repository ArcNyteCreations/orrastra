// SPDX-License-Identifier: GPL-3.0-or-later
//! Groups of nodes, assets made of them, and zones.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_nodes::{Thing, looked_at, never_a_shape};
use orrastra_scene::{
    ASSET, Action, GROUP, Kind, Map, Name, Node, Object, Scene, Setting, Socket, User, Value, Wire, replace_names,
    setting_of,
};

use super::frames::open_group;
use super::nodes::STEP;
use super::{Args, Command, NODES_PICKED, Run, Where, maybe, new, nodes, number, one_of, plain, switch, text};
use crate::Edit;
use crate::canvas::names;
use crate::graph::{self, FRAMES, Item, NOTES, item, map};
use crate::keyed::Keyed;

/// Under this an asset says which of its nodes an older version has.
const CAME: &str = "came";
const READS_OTHERS: &str =
    "It has a step that reads other objects, and an asset can't take those along. Use Stop Following Cutters first";

pub(super) fn list() -> Vec<Command> {
    let (change, answer) = (Run::Change, Run::Answer);
    vec![
        Command {
            keys: &["Ctrl+G"],
            at: Where::Nodes,
            words: "subnet collapse nest make",
            inputs: vec![nodes(), text("label", "Name", ""), new()],
            refuses: NODES_PICKED,
            ..plain(
                "group_nodes",
                "Group",
                ("Node", 2),
                "Put the picked nodes into a group: one card, which opens. Settings that were changed show on it",
                change(group),
            )
        },
        Command {
            keys: &["Ctrl+Alt+G"],
            at: Where::Nodes,
            words: "subnet explode unpack dissolve",
            inputs: vec![nodes()],
            refuses: NODES_PICKED,
            ..plain(
                "ungroup_nodes",
                "Ungroup",
                ("Node", 2),
                "Take the picked groups apart. Their nodes and wires stay",
                change(ungroup),
            )
        },
        Command {
            words: "move add into",
            inputs: vec![nodes(), text("group", "Group", "Its id")],
            refuses: NODES_PICKED,
            ..plain(
                "put_in_group",
                "Put into a Group...",
                ("Node", 2),
                "Move the picked nodes into a group that is there already",
                change(|e, a| {
                    let group = Name::from(a.text("group"));
                    e.group(&group)?;
                    let picked: Vec<Name> = a.nodes(&e.state)?.into_iter().filter(|p| *p != group).collect();
                    ensure!(!picked.is_empty(), "Pick the nodes that go into it too");
                    put_in(e, &picked, Some(&group))
                }),
            )
        },
        Command {
            keys: &["P"],
            at: Where::Nodes,
            words: "take out move up level",
            inputs: vec![nodes()],
            refuses: NODES_PICKED,
            ..plain(
                "separate_nodes",
                "Take out of the Group",
                ("Node", 2),
                "Move the picked nodes out of their group, to where the group is",
                change(|e, a| {
                    let picked = a.nodes(&e.state)?;
                    let of = picked.first().and_then(|p| graph::group_of(&e.state.scene, p));
                    let of = of.ok_or_else(|| anyhow!("These are in no group"))?;
                    let up = graph::group_of(&e.state.scene, &of);
                    put_in(e, &picked, up.as_ref())
                }),
            )
        },
        Command {
            words: "expose interface parameter group",
            inputs: vec![
                text("node", "Node", "A node in a group"),
                text("param", "Setting", ""),
                maybe(text("label", "Name", "What it is called on the card of the group")),
            ],
            ..plain(
                "promote_param",
                "Show a Setting on the Group...",
                ("Node", 2),
                "Show a setting of a node on the card of the group it is in. Again: no longer",
                change(promote),
            )
        },
        Command {
            words: "interface inputs outputs order rename",
            inputs: vec![
                text("group", "Group", "Its id"),
                text(
                    "sockets",
                    "Inputs and Outputs",
                    "[[node, socket, name], ...] in their order",
                ),
            ],
            ..plain(
                "set_group_sockets",
                "Name Its Inputs and Outputs...",
                ("Node", 2),
                "Give the inputs and outputs of a group names and an order",
                change(|e, a| {
                    let mut group = e.group(a.text("group"))?;
                    let mut all = vec![];
                    for one in a.0.get("sockets").and_then(Value::list).unwrap_or_default() {
                        let one: Vec<&str> = one.list().unwrap_or_default().iter().filter_map(Value::text).collect();
                        let [node, socket, label] = one[..] else {
                            bail!("An input or output is [node, socket, name]");
                        };
                        all.push(socket_entry(node, socket, label));
                    }
                    group.put("sockets", Value::List(all.into()));
                    e.put_group(a.text("group"), Some(group));
                    Ok(())
                }),
            )
        },
        Command {
            words: "node type of your own tool reuse share library",
            inputs: vec![
                maybe(text("group", "Group", "The one picked last when left out")),
                text("name", "Name", "What the new type is called"),
                text("help", "Help", "One line on what it does"),
                new(),
            ],
            refuses: |s| match s.nodes.iter().any(|n| s.scene.group(n).is_some()) {
                true => None,
                false => Some("Pick a group in the node editor. Ctrl+G puts the picked nodes into one"),
            },
            long: true,
            ..plain(
                "create_asset",
                "Make an Asset...",
                ("Node", 3),
                "Make a group into a type of node of your own, to add as often as you like",
                change(|e, a| {
                    let picked = || {
                        e.state
                            .nodes
                            .iter()
                            .rev()
                            .find(|n| e.state.scene.group(n).is_some())
                            .cloned()
                    };
                    let given = a.given("group")?.and_then(|g| g.first().cloned());
                    let group = given
                        .or_else(picked)
                        .ok_or_else(|| anyhow!("Put the nodes into a group first"))?;
                    ensure!(
                        !super::tied::has_reader(&e.state.scene, &e.state.scene.nodes_within(&group)),
                        READS_OTHERS
                    );
                    let name = a.text("name").trim();
                    let words = name.to_lowercase();
                    let words = words.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty());
                    let slug = words.collect::<Vec<_>>().join("_");
                    ensure!(!slug.is_empty(), "An asset needs a name");
                    let id = format!("{ASSET}{slug}");
                    ensure!(
                        e.state.scene.kind_of(&id).is_none(),
                        "There is an asset called {name} already"
                    );
                    let node = e.id()?;
                    let asset = Saved {
                        id: &id,
                        version: 1,
                        name,
                        help: a.text("help"),
                        came: Map::default(),
                    };
                    close(e, &group, asset, &node, None)?;
                    e.say_done(format!(
                        "{name} is a type of node of this scene now. The Add menus have it"
                    ));
                    Ok(())
                }),
            )
        },
        Command {
            words: "open unpack edit inside",
            inputs: vec![maybe(text("node", "Node", "The one picked last when left out")), new()],
            refuses: NODES_PICKED,
            long: true,
            ..plain(
                "edit_asset",
                "Open the Asset",
                ("Node", 3),
                "Open an asset up into a group, to change what is in it. Save Asset puts it back",
                change(open),
            )
        },
        Command {
            words: "asset save version done close finish",
            inputs: vec![
                maybe(text(
                    "group",
                    "Group",
                    "The opened asset; the one picked last when left out",
                )),
                switch("back", "As It Was", "Put it back as it was, without what was changed"),
                switch("only", "Only Here", "The other nodes of this type stay as they are"),
            ],
            long: true,
            ..plain(
                "finish_asset_edit",
                "Save Asset",
                ("Node", 3),
                "Save what was changed in an opened asset. All nodes of its type in this scene change with it. Those inside other \
                 assets stay as they are until that asset is opened and saved",
                change(finish),
            )
        },
        Command {
            words: "for each loop repeat iterate begin end simulation simulate physics",
            inputs: vec![
                one_of(
                    "kind",
                    "Kind",
                    "Each: once for each piece. Repeat: many times. Simulation: from frame to frame",
                    &["each", "repeat", "simulation"],
                ),
                maybe(text(
                    "object",
                    "Object",
                    "An object that shows it: the zone goes between the object and its shape",
                )),
                maybe(text("source", "From", "A node to wire it to")),
                maybe(text("output", "Output", "The output there")),
                maybe(text("target", "To", "A node that gets what comes out of it")),
                maybe(text("input", "Input", "The input there")),
                maybe(text(
                    "at",
                    "Place",
                    "Where its first card goes; beside what is picked when left out",
                )),
                super::frames::shown(),
                new(),
            ],
            ..plain(
                "create_zone",
                "Zone...",
                ("Add", 9),
                "Add two nodes. What is between them is worked out once for each piece, many times over, or from frame to frame \
                 as a simulation",
                change(zone),
            )
        },
        Command {
            menu: None,
            ..plain(
                "list_assets",
                "Assets",
                ("", 0),
                "The assets of this scene: type, name, newest version and help",
                answer(|s, _| {
                    let one = |a: &&orrastra_scene::Asset| {
                        Value::Map(map([
                            ("type", Value::Text(a.kind.id.clone())),
                            ("name", Value::Text(a.kind.name.clone())),
                            ("version", a.version.into()),
                            ("help", Value::Text(a.help.clone())),
                        ]))
                    };
                    Ok(Value::List(s.scene.assets().iter().map(one).collect()))
                }),
            )
        },
        Command {
            menu: None,
            inputs: vec![
                text("type", "Type", ""),
                number("version", "Version", "0 is the newest", 0.0),
            ],
            ..plain(
                "describe_asset",
                "An asset in full",
                ("", 0),
                "Everything about one version of an asset, with the nodes in it",
                answer(|s, a| {
                    let newest = s.scene.assets().into_iter().find(|k| *k.kind.id == *a.text("type"));
                    let newest = newest.ok_or_else(|| anyhow!("There is no asset {}", a.text("type")))?;
                    let version = match a.0.get("version").and_then(Value::number).unwrap_or_default() as i64 {
                        0 => newest.version,
                        version => version,
                    };
                    let all = definition(&s.scene, a.text("type"), version);
                    all.cloned()
                        .map(Value::Map)
                        .ok_or_else(|| anyhow!("It has no version {version}"))
                }),
            )
        },
    ]
}

fn definition<'a>(scene: &'a Scene, id: &str, version: i64) -> Option<&'a Map> {
    match scene.graph("assets")? {
        Value::Map(all) => all.map(id)?.map(&version.to_string()),
        _ => None,
    }
}

fn target(node: &str, socket: &str) -> String {
    format!("{node}.{socket}")
}

fn socket_entry(node: &str, socket: &str, label: &str) -> Value {
    Value::Map(map([
        ("target", target(node, socket).as_str().into()),
        ("label", label.into()),
    ]))
}

/// What is written in a list of a group about one of its nodes: that node, the socket or setting, and the entry.
fn targets<'a>(group: &'a Map, list: &str) -> Vec<(Name, Name, &'a Map)> {
    let all = group.get(list).and_then(Value::list).unwrap_or_default();
    let read = |one: &'a Value| {
        let Value::Map(one) = one else { return None };
        let (node, name) = one.text("target")?.split_once('.')?;
        Some((node.into(), name.into(), one))
    };
    all.iter().filter_map(read).collect()
}

/// Puts what is picked into a group, or at the top. Frames whose nodes all go along go too.
pub(super) fn put_in(edit: &mut Edit, picked: &[Name], group: Option<&Name>) -> Result<()> {
    let scene = &edit.state.scene;
    let around: HashSet<Name> = scene.groups_around(group).into_iter().cloned().collect();
    for id in picked {
        ensure!(!around.contains(id), "{} can't go into itself", scene.title(id));
    }
    // the nodes themselves: those in a frame that is picked go, those in a group go with it
    let mut moved: Vec<Name> = vec![];
    for id in picked {
        if item(scene, id) == Some(Item::Frame) {
            moved.extend(graph::nodes_of(scene, std::slice::from_ref(id)));
        }
        moved.push(id.clone());
    }
    let going: HashSet<&Name> = moved.iter().collect();
    let frames = scene.graph(FRAMES).and_then(Value::list).unwrap_or_default();
    let whole = frames.iter().filter_map(|f| match f {
        Value::Map(f) => {
            let nodes = names(f, "nodes");
            (!nodes.is_empty() && nodes.iter().all(|n| going.contains(n))).then(|| f.text("id").cloned())?
        }
        _ => None,
    });
    let whole: Vec<Name> = whole.filter(|f| !going.contains(f)).collect();
    // a node leaves the frame that stays
    let torn: HashSet<Name> = moved.iter().chain(&whole).cloned().collect();
    edit.list(FRAMES, |all| {
        for frame in all {
            let Value::Map(frame) = frame else { continue };
            if frame.text("id").is_some_and(|id| !torn.contains(id)) {
                let old = names(frame, "nodes");
                if old.iter().any(|n| torn.contains(n)) {
                    frame.set("nodes", graph::list_of(old.into_iter().filter(|n| !torn.contains(n))));
                }
            }
        }
    });
    for id in moved.iter().chain(&whole) {
        edit.put_into(id, group)?;
    }
    Ok(())
}

fn group(edit: &mut Edit, args: &Args) -> Result<()> {
    let picked = args.nodes(&edit.state)?;
    let label = args.text("label").trim();
    let id = edit.id()?;
    make_group(edit, &id, if label.is_empty() { "Group" } else { label }, &picked)?;
    edit.state.nodes = [id].into();
    Ok(())
}

fn make_group(edit: &mut Edit, id: &Name, label: &str, picked: &[Name]) -> Result<()> {
    let scene = &edit.state.scene;
    let nodes = graph::nodes_of(scene, picked);
    ensure!(!nodes.is_empty(), "Pick the nodes that go into the group");
    let around = graph::group_of(scene, &picked[0]);
    let at: Vec<[f64; 2]> = picked.iter().map(|p| edit.place(p)).collect();
    let middle: [f64; 2] = std::array::from_fn(|i| (at.iter().map(|p| p[i]).sum::<f64>() / at.len() as f64).round());
    // what was changed is what matters: it shows on the card of the group
    let mut shown = vec![];
    for node in nodes.iter().filter(|n| picked.contains(n)) {
        let Some(node) = scene.nodes().get(node).map(|n| (node, n)) else {
            continue;
        };
        for setting in scene.kind(node.1).iter().flat_map(|k| &k.settings) {
            if node.1.setting(&setting.id).is_some_and(|v| *v != setting.default) {
                shown.push((node.0.clone(), setting));
            }
        }
    }
    let mut group = map([("label", label.into()), ("pos", middle.into())]);
    let mut taken = HashSet::new();
    let params = shown
        .iter()
        .map(|(node, s)| param_entry(node, &s.id, &s.name, &mut taken));
    group.set("params", Value::List(params.collect()));
    group.put(GROUP, around.map_or(Value::Null, Value::Text));
    edit.put_group(id, Some(group));
    put_in(edit, picked, Some(id))
}

/// A setting that shows on a group, under a name no other there has.
fn param_entry(node: &str, setting: &str, label: &str, taken: &mut HashSet<String>) -> Value {
    let mut name = setting.to_owned();
    let mut next = 2;
    while !taken.insert(name.clone()) {
        name = format!("{setting}_{next}");
        next += 1;
    }
    let target = target(node, setting);
    Value::Map(map([
        ("name", name.as_str().into()),
        ("target", target.as_str().into()),
        ("label", label.into()),
    ]))
}

fn ungroup(edit: &mut Edit, args: &Args) -> Result<()> {
    let picked = args.nodes(&edit.state)?;
    let groups: Vec<Name> = picked
        .iter()
        .filter(|p| edit.state.scene.group(p).is_some())
        .cloned()
        .collect();
    ensure!(!groups.is_empty(), "No group is picked");
    let mut inside = vec![];
    for group in &groups {
        let up = graph::group_of(&edit.state.scene, group);
        inside.extend(dissolve(edit, group, up.as_ref())?);
    }
    let others = picked.into_iter().filter(|p| !groups.contains(p));
    edit.state.nodes = others.chain(inside).collect();
    Ok(())
}

/// Takes a group away and lets what is in it go to another one. Gives what was in it.
fn dissolve(edit: &mut Edit, group: &Name, to: Option<&Name>) -> Result<Vec<Name>> {
    let inside = inside(&edit.state.scene, group);
    for id in &inside {
        edit.put_into(id, to)?;
    }
    edit.put_group(group, None);
    Ok(inside)
}

/// Everything that is in a group itself: nodes, groups, frames, notes.
fn inside(scene: &Scene, group: &Name) -> Vec<Name> {
    let groups = scene
        .groups()
        .map(|(id, _)| id)
        .filter(|id| scene.group_of(id) == Some(group));
    let mut all: Vec<Name> = scene.nodes_of(group).chain(groups).cloned().collect();
    for list in [FRAMES, NOTES] {
        let of = scene.graph(list).and_then(Value::list).unwrap_or_default();
        all.extend(of.iter().filter_map(|one| match one {
            Value::Map(one) if one.text(GROUP) == Some(group) => one.text("id").cloned(),
            _ => None,
        }));
    }
    all
}

fn promote(edit: &mut Edit, args: &Args) -> Result<()> {
    let (id, setting) = (args.text("node"), args.text("param"));
    let node = edit.node(id)?;
    let title = edit.state.scene.title(id);
    let kind = edit.state.scene.kind(&node);
    let known = kind.and_then(|k| k.setting(setting));
    let known = known.ok_or_else(|| anyhow!("{title} has no setting {setting}"))?;
    let of = edit.state.scene.group_of(id).cloned();
    let of = of.ok_or_else(|| anyhow!("{title} is in no group. Group it first"))?;
    let mut group = edit.group(&of)?;
    let mut all = group.get("params").and_then(Value::list).unwrap_or_default().to_vec();
    let before = all.len();
    let target = target(id, setting);
    all.retain(|v| !matches!(v, Value::Map(m) if m.text("target").is_some_and(|t| **t == *target)));
    let label = args.0.get("label").and_then(Value::text);
    if all.len() == before || label.is_some() {
        let names = all.iter().filter_map(|v| match v {
            Value::Map(m) => m.text("name").map(|n| n.to_string()),
            _ => None,
        });
        let mut taken = names.collect();
        all.push(param_entry(id, setting, label.unwrap_or(&known.name), &mut taken));
    }
    group.set("params", Value::List(all.into()));
    edit.put_group(&of, Some(group));
    Ok(())
}

fn zone(edit: &mut Edit, args: &Args) -> Result<()> {
    let kind = match args.text("kind") {
        "repeat" => "repeat",
        "simulation" => "sim",
        _ => "foreach",
    };
    let ends = ["source", "output", "target", "input"].map(|n| args.text(n));
    let [source, output, target, input] = ends;
    let object = match args.given("object")? {
        Some(_) => Some(super::steps::shape_of(edit, args)?),
        None => None,
    };
    let near = match (&object, source, target) {
        (Some((_, shape)), ..) => Some((shape.clone(), STEP)),
        (_, "", "") => edit.state.nodes.last().map(|n| (n.clone(), STEP)),
        (_, "", target) => Some((target.into(), -3.0 * STEP)),
        (_, source, _) => Some((source.into(), STEP)),
    };
    let near = near.map(|(n, by)| {
        let [x, y] = edit.place(&n);
        [x + by, y]
    });
    let [x, y] = args.0.get("at").and_then(Value::numbers).or(near).unwrap_or_default();
    let first = edit.add_node(&format!("{kind}_begin"), [x, y])?;
    let last = edit.add_node(&format!("{kind}_end"), [x + 2.0 * STEP, y])?;
    edit.connect(&first, "zone", &last, "zone")?;
    // the first that can go through, or what the wire brings
    let through = match (source, target) {
        ("", "") => "geometry".into(),
        ("", target) => {
            let node = edit.node(target)?;
            let into = edit
                .state
                .scene
                .kind(&node)
                .and_then(|k| k.inputs.iter().find(|i| *i.id == *input));
            into.ok_or_else(|| anyhow!("There is no input {input}"))?
                .carries
                .clone()
        }
        (source, _) => edit.carries(source, output)?,
    };
    let through = match &*through {
        "geometry" => "geometry",
        "objects" => "objects",
        other => bail!("A zone takes geometry or objects, and this wire carries {other}"),
    };
    let inner = match (kind, through) {
        ("foreach", "geometry") => "piece",
        ("foreach", _) => "object",
        _ => through,
    };
    edit.connect(&first, inner, &last, inner)?;
    let group = open_group(edit, args);
    for id in [&first, &last] {
        edit.put_into(id, group.as_ref())?;
    }
    if !source.is_empty() {
        edit.connect(source, output, &first, through)?;
    }
    if !target.is_empty() {
        edit.connect(&last, through, target, input)?;
    }
    if let Some((object, _)) = object {
        super::steps::put_on(edit, &object, &first, &last)?;
    }
    edit.state.nodes = [last, first].into();
    Ok(())
}

/// What an asset is written down as.
struct Saved<'a> {
    id: &'a str,
    version: i64,
    name: &'a str,
    help: &'a str,
    /// Of the nodes that an older version has too: in which one they came up, and what they are called there.
    came: Map,
}

/// One input of a group.
struct Input {
    name: String,
    carries: Name,
    to: Vec<Inner>,
    /// The wire that comes in here.
    from: Option<Arc<Wire>>,
}

/// An input of a node inside.
struct Inner {
    node: Name,
    socket: Name,
    /// Which of the wires that end in that node is meant.
    wire: Option<usize>,
    /// When none is: the place among them that the asset keeps for it.
    place: Option<usize>,
}

struct Output {
    name: String,
    carries: Name,
    from: (Name, Name),
}

/// What an object shows of a node: its first output.
pub(super) fn first_output(scene: &Scene, id: &str) -> Option<Name> {
    let kind = scene.nodes().get(id).and_then(|n| scene.kind(n))?;
    Some(kind.outputs.first()?.id.clone())
}

/// The wires that count for an input and come from outside, by their place among all that end in the node.
fn from_outside(scene: &Scene, own: &HashSet<&Name>, id: &str, socket: &Socket) -> Vec<(usize, Arc<Wire>)> {
    let all = scene.wires_in(id).cloned().enumerate();
    let mut all: Vec<_> = all.filter(|(_, w)| w.into == socket.id).collect();
    if !socket.many {
        // only one of them counts
        let counts = all.iter().position(|(_, w)| !w.muted()).unwrap_or(0);
        all = all.into_iter().skip(counts).take(1).collect();
    }
    all.retain(|(_, w)| !own.contains(&w.from));
    all
}

/// What a wire brings.
fn brings(wire: Option<&Arc<Wire>>) -> Value {
    let what = |w: &Arc<Wire>| {
        [
            Value::Text(w.from.clone()),
            Value::Text(w.out.clone()),
            w.muted().into(),
        ]
    };
    wire.map_or(Value::Null, |w| Value::List(what(w).into()))
}

/// Which wire is meant by each of these entries for the same input. After an asset was opened they say what came in then:
/// first each gets that back, then those whose wire is gone get what is left, then those that had none.
fn sorted_out(entries: &[&Map], mut wires: Vec<(usize, Arc<Wire>)>) -> Vec<Option<(usize, Arc<Wire>)>> {
    let mut all: Vec<_> = entries
        .iter()
        .map(|one| {
            let was = one.get("wire")?;
            let at = wires.iter().position(|(_, w)| brings(Some(w)) == *was)?;
            Some(wires.remove(at))
        })
        .collect();
    let mut left = wires.into_iter();
    for had_none in [false, true] {
        for (one, wire) in entries.iter().zip(&mut all) {
            if wire.is_none() && (one.get("wire") == Some(&Value::Null)) == had_none {
                *wire = left.next();
            }
        }
    }
    all
}

/// What goes into a group and comes out: first what its person gave a name, then what is wired across its edge, then ends
/// inside that nothing is wired to.
fn edge(edit: &Edit, group: &Map, nodes: &[Name]) -> (Vec<Input>, Vec<Output>) {
    let scene = &edit.state.scene;
    let own: HashSet<&Name> = nodes.iter().collect();
    let kind = |id: &str| scene.nodes().get(id).and_then(|n| scene.kind(n));
    let takes = |id: &str, socket: &str| kind(id).and_then(|k| k.inputs.iter().find(|s| *s.id == *socket));
    let gives = |id: &str, socket: &str| kind(id).and_then(|k| k.outputs.iter().find(|s| *s.id == *socket));
    let (mut inputs, mut outputs): (Vec<Input>, Vec<Output>) = (vec![], vec![]);
    let mut had: HashSet<(Name, usize)> = HashSet::new(); // wires that have an input
    let named = targets(group, "sockets");
    for (at, (node, socket, one)) in named.iter().enumerate() {
        let (node, socket) = (node.clone(), socket.clone());
        if !own.contains(&node) {
            continue; // it was moved out
        }
        let name = one
            .text("label")
            .filter(|l| !l.is_empty())
            .unwrap_or(&socket)
            .to_string();
        let into = takes(&node, &socket);
        let wires = into.map_or(vec![], |socket| from_outside(scene, &own, &node, socket));
        // a node can have an input and an output of one name; the output of it is meant when nothing inside is wired to it
        let is_input = one
            .text("side")
            .map_or(gives(&node, &socket).is_none() || !wires.is_empty(), |s| {
                **s == *"input"
            });
        if let (true, Some(into)) = (is_input, into) {
            let same = |(n, s, one): &(Name, Name, &Map)| {
                *n == node && *s == socket && one.text("side").is_none_or(|s| **s == *"input")
            };
            let entries: Vec<&Map> = named.iter().filter(|e| same(e)).map(|(.., one)| *one).collect();
            let here = named[..at].iter().filter(|e| same(e)).count();
            let (wire, from) = sorted_out(&entries, wires).swap_remove(here).unzip();
            had.extend(wire.map(|at| (node.clone(), at)));
            let place = one.get("place").and_then(Value::number).map(|n| n as usize);
            let place = place.filter(|_| wire.is_none());
            let to = Inner {
                node,
                socket,
                wire,
                place,
            };
            // one input can go to several nodes, as long as they still get the same
            let same = |i: &&mut Input| {
                i.name == name && i.carries == into.carries && brings(i.from.as_ref()) == brings(from.as_ref())
            };
            match inputs.iter_mut().find(same) {
                Some(input) => input.to.push(to),
                None => inputs.push(Input {
                    name: free(&name, inputs.iter().map(|i| &i.name)),
                    carries: into.carries.clone(),
                    from,
                    to: vec![to],
                }),
            }
        } else if let Some(out) = gives(&node, &socket) {
            outputs.push(Output {
                name: free(&name, outputs.iter().map(|o| &o.name)),
                carries: out.carries.clone(),
                from: (node, socket),
            });
        }
    }
    for id in nodes {
        for socket in kind(id).iter().flat_map(|k| &k.inputs) {
            for (at, wire) in from_outside(scene, &own, id, socket) {
                if !had.insert((id.clone(), at)) {
                    continue;
                }
                let to = Inner {
                    node: id.clone(),
                    socket: socket.id.clone(),
                    wire: Some(at),
                    place: None,
                };
                let twice = |i: &Input| i.to.iter().any(|t| t.node == to.node && t.socket == to.socket);
                match inputs
                    .iter_mut()
                    .find(|i| brings(i.from.as_ref()) == brings(Some(&wire)) && !twice(i))
                {
                    Some(input) => input.to.push(to),
                    None => inputs.push(Input {
                        name: free(&socket.id, inputs.iter().map(|i| &i.name)),
                        carries: socket.carries.clone(),
                        to: vec![to],
                        from: Some(wire),
                    }),
                }
            }
        }
    }
    let whole = |s: &Name| matches!(&**s, "geometry" | "field" | "objects" | "layers");
    for id in nodes {
        for socket in kind(id).iter().flat_map(|k| &k.inputs).filter(|s| whole(&s.carries)) {
            let wired = scene.wires_in(id).any(|w| w.into == socket.id);
            let named = |i: &Input| i.to.iter().any(|t| t.node == *id && t.socket == socket.id);
            if !wired && !inputs.iter().any(named) {
                inputs.push(Input {
                    name: free(&socket.id, inputs.iter().map(|i| &i.name)),
                    carries: socket.carries.clone(),
                    to: vec![Inner {
                        node: id.clone(),
                        socket: socket.id.clone(),
                        wire: None,
                        place: None,
                    }],
                    from: None,
                });
            }
        }
    }
    let mut first = [None, None]; // what an object wears, and what one shows
    for id in nodes {
        let shown = scene.objects_of(id).next().and_then(|_| first_output(scene, id));
        let worn = scene
            .painted_by(id)
            .next()
            .and_then(|_| Some(kind(id)?.paint()?.id.clone()));
        let fed = edit.fed_by(id);
        for socket in kind(id).iter().flat_map(|k| &k.outputs) {
            let from = (id.clone(), socket.id.clone());
            let mut wires = scene.wires_out(id).filter(|w| w.out == socket.id).peekable();
            let open = wires.peek().is_none() && whole(&socket.carries);
            let leaves = wires.any(|w| !own.contains(&w.to));
            let shows = shown.as_ref() == Some(&socket.id);
            let wears = worn.as_ref() == Some(&socket.id);
            let feeds = fed.iter().any(|(.., out)| *out == socket.id);
            if (open || leaves || shows || wears || feeds) && !outputs.iter().any(|o| o.from == from) {
                outputs.push(Output {
                    name: free(&socket.id, outputs.iter().map(|o| &o.name)),
                    carries: socket.carries.clone(),
                    from: from.clone(),
                });
            }
            for (at, is_it) in [wears, shows].into_iter().enumerate() {
                if is_it {
                    first[at] = Some(from.clone());
                }
            }
        }
    }
    // they come first, for of the asset too an object shows the first output and wears the first that is paint; wires go by its name
    for first in first.into_iter().flatten() {
        if let Some(at) = outputs.iter().position(|o| o.from == first) {
            outputs[..=at].rotate_right(1);
        }
    }
    (inputs, outputs)
}

/// An asset is worked out as one node, so nothing outside can stand between two nodes inside: its wires would go in a circle.
fn nothing_between(scene: &Scene, nodes: &[Name]) -> Result<()> {
    let inside: HashSet<&Name> = nodes.iter().collect();
    let after = |id: &Name| scene.wires_out(id).map(|w| &w.to).collect::<Vec<_>>();
    // each with the node by which the way left the group
    let left = nodes.iter().flat_map(after).filter(|to| !inside.contains(to));
    let mut next: Vec<(&Name, &Name)> = left.map(|to| (to, to)).collect();
    let mut seen = HashSet::new();
    while let Some((id, first)) = next.pop() {
        ensure!(
            !inside.contains(id),
            "{} is outside this group, between two nodes in it, so an asset of it would feed itself. Put it into the group first",
            scene.title(first)
        );
        if seen.insert(id) {
            next.extend(after(id).into_iter().map(|to| (to, first)));
        }
    }
    Ok(())
}

/// An asset has one shape and one paint for objects, so they can't show different nodes in it.
fn one_is_shown(scene: &Scene, nodes: &[Name]) -> Result<()> {
    let shown: Vec<&Name> = nodes.iter().filter_map(|id| scene.objects_of(id).next()).collect();
    let worn: Vec<&Name> = nodes.iter().filter_map(|id| scene.painted_by(id).next()).collect();
    for (all, show) in [(shown, "show"), (worn, "are painted with")] {
        if let [one, other, ..] = all[..] {
            bail!(
                "{} and {} {show} different nodes in this group, and an asset is the same for all objects. Take one of these \
                 nodes out of the group first",
                scene.title(one),
                scene.title(other)
            );
        }
    }
    Ok(())
}

fn free<'a>(like: &str, taken: impl Iterator<Item = &'a String> + Clone) -> String {
    let mut name = like.to_owned();
    let mut next = 2;
    while taken.clone().any(|t| *t == name) {
        name = format!("{like} {next}");
        next += 1;
    }
    name
}

/// Whether nodes of these types have one of type `id` inside, however deep.
fn holds<'a>(scene: &Scene, kinds: impl Iterator<Item = &'a Name>, id: &str) -> bool {
    let mut next: Vec<Name> = kinds.cloned().collect();
    let mut seen = HashSet::new();
    while let Some(kind) = next.pop() {
        if *kind == *id {
            return true;
        }
        if kind.starts_with(ASSET) && seen.insert(kind.clone()) {
            let of = scene.assets().into_iter().find(|a| a.kind.id == kind);
            next.extend(of.iter().flat_map(|a| &a.nodes).map(|(_, n)| n.kind.clone()));
        }
    }
    false
}

/// Makes one node of these and of all that they are made of, which is the only one of its type. Each of `ends` is what an output is called,
/// with the node and the output that it comes from.
pub(super) fn into_asset(
    edit: &mut Edit,
    ends: &[(&str, Name, Name)],
    id: &str,
    name: &str,
    node: &Name,
) -> Result<()> {
    let mut nodes: Vec<Name> = vec![];
    let mut next: Vec<Name> = ends.iter().map(|(_, node, _)| node.clone()).collect();
    while let Some(one) = next.pop() {
        if !nodes.contains(&one) {
            next.extend(edit.state.scene.wires_in(&one).map(|w| w.from.clone()));
            nodes.push(one);
        }
    }
    let group = edit.id()?;
    make_group(edit, &group, name, &nodes)?;
    let mut all = edit.group(&group)?;
    let outputs = ends.iter().map(|(name, node, out)| socket_entry(node, out, name));
    all.set("sockets", Value::List(outputs.collect()));
    all.set("params", Value::List([].into()));
    edit.put_group(&group, Some(all));
    let asset = Saved {
        id: &format!("{ASSET}{id}"),
        version: 1,
        name,
        help: "",
        came: Map::default(),
    };
    close(edit, &group, asset, node, None)
}

/// Puts one node of an asset in the place of a group. With `write`, what is in the group becomes this version of the asset.
/// `old` says what the nodes are called in the asset, when it goes back to what it was.
fn close(edit: &mut Edit, group: &Name, asset: Saved, node: &Name, old: Option<&HashMap<Name, Name>>) -> Result<()> {
    let write = old.is_none();
    let of = edit.group(group)?;
    let scene = edit.state.scene.clone();
    let nodes = scene.nodes_within(group);
    ensure!(!nodes.is_empty(), "There is nothing in this group");
    let known = |id: &Name| scene.nodes().get(id);
    let within = holds(&scene, nodes.iter().filter_map(known).map(|n| &n.kind), asset.id);
    ensure!(!within, "{} can't have itself inside", asset.name);
    nothing_between(&scene, &nodes)?;
    // nobody looks for a light or a camera inside an asset, so its object would be nothing from here on
    let lost = |id: &&Name| never_a_shape(&scene, id) && scene.objects_of(id).next().is_some();
    if let Some(lost) = nodes.iter().find(lost) {
        bail!(
            "{} is a light, a camera, smoke or fog, and those don't work inside an asset. Take it out of the group first",
            scene.title(lost)
        );
    }
    let of = if write {
        shows_what_is_read(&scene, of, &nodes)
    } else {
        of
    };
    let (inputs, outputs) = edge(edit, &of, &nodes);
    ensure!(
        !outputs.is_empty(),
        "Nothing comes out of this group, so it would make nothing"
    );

    let mut shown = vec![]; // name, node, setting, label
    let mut taken = HashSet::new();
    for (inner, setting, one) in targets(&of, "params") {
        let is = known(&inner)
            .and_then(|n| scene.kind(n))
            .and_then(|k| k.setting(&setting));
        let name = one.text("name").cloned().unwrap_or(setting.clone());
        if let Some(is) = is
            && nodes.contains(&inner)
            && !names_only(&scene, &inner, is, &nodes)
            && taken.insert(name.clone())
        {
            shown.push((name, inner, setting, one.text("label").unwrap_or(&is.name).clone()));
        }
    }
    if write {
        one_is_shown(&scene, &nodes)?;
        let sockets = |list: Vec<Map>| Value::List(list.into_iter().map(Value::Map).collect());
        let own: HashSet<&Name> = nodes.iter().collect();
        let (mut all, mut actions) = (Map::default(), Map::default());
        for id in &nodes {
            let mut one = edit.bare_node(id)?;
            if let Some((action, keys)) = one.action().and_then(|a| scene.actions().full(a)) {
                actions.set(action, Value::Map(keys.all().clone()));
            }
            if one.all().text(GROUP) == Some(group) {
                one.put(GROUP, Value::Null);
            }
            all.set(id, Value::Map(one.all().clone()));
        }
        let wires = nodes
            .iter()
            .flat_map(|id| scene.wires_in(id))
            .filter(|w| own.contains(&w.from));
        let mut graph = map([
            ("nodes", Value::Map(all)),
            (
                "links",
                Value::List(wires.map(|w| Value::Map(w.all().clone())).collect()),
            ),
        ]);
        if !actions.is_empty() {
            graph.set("actions", Value::Map(actions));
        }
        let inner = scene.groups_within(group);
        let lift = |one: &Map| {
            let mut one = one.clone();
            if one.text(GROUP) == Some(group) {
                one.put(GROUP, Value::Null);
            }
            Value::Map(one)
        };
        let groups = scene.groups().filter(|(id, _)| *id != group && inner.contains(id));
        let groups: Map = groups.map(|(id, one)| (id.clone(), lift(one))).collect();
        if !groups.is_empty() {
            graph.set("nets", Value::Map(groups));
        }
        for list in [FRAMES, NOTES] {
            let of = scene.graph(list).and_then(Value::list).unwrap_or_default();
            let here = of.iter().filter_map(|one| match one {
                Value::Map(one) if one.text(GROUP).is_some_and(|g| inner.contains(g)) => Some(lift(one)),
                _ => None,
            });
            let here: Vec<Value> = here.collect();
            if !here.is_empty() {
                graph.set(list, Value::List(here.into()));
            }
        }
        // the place of a wire among those the asset has, with room for those that nothing is wired to here
        let came = || inputs.iter().flat_map(|i| &i.to);
        let wired: HashSet<_> = came().filter_map(|to| Some((&to.node, to.wire?))).collect();
        let free: HashSet<_> = came().filter_map(|to| Some((&to.node, to.place?))).collect();
        let place = |node: &Name, wire: usize| {
            let before = scene.wires_in(node).take(wire).enumerate();
            let before = before.filter(|(at, w)| own.contains(&w.from) || wired.contains(&(node, *at)));
            let mut places = (0..).filter(|at| !free.contains(&(node, *at)));
            places.nth(before.count())
        };
        let into = |to: &Inner| {
            let mut one = vec![Value::Text(to.node.clone()), Value::Text(to.socket.clone())];
            let place = to.wire.and_then(|wire| place(&to.node, wire)).or(to.place);
            one.extend(place.map(|p| Value::from(p as i64)));
            Value::List(one.into())
        };
        let input = |i: &Input| {
            map([
                ("name", i.name.as_str().into()),
                ("type", Value::Text(i.carries.clone())),
                ("to", Value::List(i.to.iter().map(into).collect())),
            ])
        };
        let output = |o: &Output| {
            map([
                ("name", o.name.as_str().into()),
                ("type", Value::Text(o.carries.clone())),
                ("node", Value::Text(o.from.0.clone())),
                ("socket", Value::Text(o.from.1.clone())),
            ])
        };
        let param = |(name, node, setting, label): &(Name, Name, Name, Name)| {
            map([
                ("name", Value::Text(name.clone())),
                ("target", target(node, setting).as_str().into()),
                ("label", Value::Text(label.clone())),
            ])
        };
        let mut definition = map([
            ("format", "orrun-asset".into()),
            ("format_version", 1.into()),
            ("type", asset.id.into()),
            ("label", asset.name.into()),
            ("help", asset.help.into()),
            ("version", asset.version.into()),
            ("graph", Value::Map(graph)),
            ("inputs", sockets(inputs.iter().map(input).collect())),
            ("outputs", sockets(outputs.iter().map(output).collect())),
            ("params", sockets(shown.iter().map(param).collect())),
        ]);
        if !asset.came.is_empty() {
            definition.set(CAME, Value::Map(asset.came));
        }
        let mut all = match scene.graph("assets") {
            Some(Value::Map(all)) => all.clone(),
            _ => Map::default(),
        };
        let mut versions = all.map(asset.id).cloned().unwrap_or_default();
        versions.set(&asset.version.to_string(), Value::Map(definition));
        all.set(asset.id, Value::Map(versions));
        edit.put_graph("assets", Value::Map(all));
    }

    let at = of.get("pos").and_then(Value::numbers).unwrap_or_default();
    let mut new = Node::new(asset.id, Map::default(), at);
    new.put("version", asset.version.into());
    new.put(GROUP, of.text(GROUP).cloned().map_or(Value::Null, Value::Text));
    let mut keys = None;
    for (name, inner, setting, _) in &shown {
        let one = edit.bare_node(inner)?;
        let default = scene
            .kind(&one)
            .and_then(|k| k.setting(setting))
            .map(|s| s.default.clone());
        new.take_setting(name, &one, setting, &default.unwrap_or(Value::Null));
        let theirs = one.action().and_then(|a| scene.actions().get(a));
        keys = Action::with_setting(keys, name, theirs.map(|a| &**a), setting);
    }
    with_keys(edit, node, new, keys);
    if !write {
        edit.say_who_reads(&nodes);
    }
    point_to(edit, &scene, |id, setting| {
        let (name, ..) = shown.iter().find(|(_, of, s, _)| of == id && **s == *setting)?;
        Some((node.clone(), name.clone()))
    });
    rename_parts(edit, |id, inner| {
        let slash = if inner.is_empty() { "" } else { "/" };
        let id = nodes.iter().find(|n| ***n == *id)?;
        let id = old.and_then(|old| old.get(id)).unwrap_or(id);
        Some(format!("{node}/{id}{slash}{inner}").into())
    });
    // the wires across the edge end at the new node, each in its place among the others
    let of_asset = edit.state.scene.kind_of(asset.id);
    let has = |name: &str| of_asset.is_some_and(|k| k.outputs.iter().any(|o| *o.id == *name));
    for output in outputs.iter().filter(|o| has(&o.name)) {
        let out: Vec<Wire> = scene.wires_out(&output.from.0).map(|w| Wire::clone(w)).collect();
        for wire in out
            .into_iter()
            .filter(|w| w.out == output.from.1 && !nodes.contains(&w.to))
        {
            edit.wires_into(&wire.to, |all| {
                if let Some(at) = all.iter().position(|w| *w == wire) {
                    all[at] = wire.joining((node, &output.name), (&wire.to, &wire.into));
                }
            });
        }
        for (material, to, out) in edit.fed_by(&output.from.0) {
            if out == output.from.1 {
                edit.feed(&material, &to, Some((node, &output.name)));
            }
        }
    }
    for input in &inputs {
        if let Some(wire) = &input.from {
            let wire = wire.joining((&wire.from, &wire.out), (node, &input.name));
            edit.wires_into(node, |all| all.push(wire));
        }
    }
    let paint = of_asset.and_then(|k| k.paint()).map(|_| node);
    for inner in &nodes {
        edit.show_instead(inner, node)?;
        if paint.is_none()
            && let Some(object) = scene.painted_by(inner).next()
        {
            let (object, inner) = (scene.title(object), scene.title(inner));
            edit.say(format!(
                "{object} was painted with {inner}, which {} doesn't give, so it is bare now. Undo brings that back",
                asset.name
            ));
        }
        edit.wear_instead(inner, paint)?;
    }
    let mut gone = vec![];
    let groups: Vec<Name> = scene.groups_within(group).into_iter().cloned().collect();
    for group in &groups {
        gone.extend(inside(&edit.state.scene, group));
    }
    for id in &gone {
        match item(&edit.state.scene, id) {
            Some(Item::Frame) => edit.drop_entry(FRAMES, id),
            Some(Item::Note) => edit.drop_entry(NOTES, id),
            _ => {}
        }
    }
    for inner in &nodes {
        edit.remove_node(inner);
    }
    for group in groups {
        edit.put_group(&group, None);
    }
    edit.state.nodes = [node.clone()].into();
    Ok(())
}

/// Whether all parts that this setting names are of these nodes. In an asset that is nothing to choose on its card, and the nodes of
/// its type all have it.
fn names_only(scene: &Scene, id: &Name, setting: &Setting, nodes: &[Name]) -> bool {
    matches!(setting.kind, Kind::Parts) && !names_others(scene, id, setting, nodes)
}

fn names_others(scene: &Scene, id: &Name, setting: &Setting, nodes: &[Name]) -> bool {
    let makers = scene.nodes().get(id).map(|n| n.makers(&setting.id)).unwrap_or_default();
    makers.iter().any(|by| {
        let by = by.split_once('/').map_or(&**by, |(asset, _)| asset);
        !nodes.iter().any(|n| **n == *by)
    })
}

/// The names of settings in the expressions that a thing has, all of them or those of one setting.
fn read_by(all: &Map, setting: Option<&str>) -> Vec<String> {
    let mut names = vec![];
    let said = all.map("expr").into_iter().flat_map(Map::iter);
    for (_, text) in said.filter(|(channel, _)| setting.is_none_or(|s| setting_of(channel) == s)) {
        replace_names(text.text().unwrap_or_default(), &mut |name| {
            names.push(name.to_owned());
            None
        });
    }
    names
}

/// What says of a group which settings show on its card, with those that an expression outside reads and those whose own
/// expression reads something outside: from inside an asset neither would find the other. What says a setting that shows
/// counts as outside.
fn shows_what_is_read(scene: &Scene, mut group: Map, nodes: &[Name]) -> Map {
    let own: HashSet<&Name> = nodes.iter().collect();
    let mut shown: HashSet<(Name, Name)> = targets(&group, "params").into_iter().map(|(n, s, _)| (n, s)).collect();
    let of = |(node, setting): &(Name, Name)| {
        let node = scene.nodes().get(node).filter(|_| own.contains(node));
        node.map_or(vec![], |node| read_by(node.all(), Some(setting)))
    };
    let mut left: Vec<String> = shown.iter().flat_map(of).collect();
    let outside = scene.nodes().iter().filter(|(id, _)| !own.contains(id));
    left.extend(outside.flat_map(|(_, node)| read_by(node.all(), None)));
    left.extend(
        scene
            .objects()
            .iter()
            .flat_map(|(_, object)| read_by(object.all(), None)),
    );
    let is_outside = |name: &String| {
        let user = looked_at(scene, name).map(|(user, ..)| user);
        user.is_ok_and(|user| !matches!(user, User::Node(id) if own.contains(&id)))
    };
    for (id, node) in nodes.iter().filter_map(|id| scene.nodes().full(id)) {
        // parts of what stays outside: copies of the asset go by other names for them
        for setting in scene.kind(node).iter().flat_map(|k| &k.settings) {
            if matches!(setting.kind, Kind::Parts) && names_others(scene, id, setting, nodes) {
                left.push(format!("{id}.{}", setting.id));
            }
        }
        for (channel, _) in node.all().map("expr").into_iter().flat_map(Map::iter) {
            if read_by(node.all(), Some(setting_of(channel))).iter().any(is_outside) {
                left.push(format!("{id}.{channel}"));
            }
        }
    }
    let mut all = group.get("params").and_then(Value::list).unwrap_or_default().to_vec();
    let names = all.iter().filter_map(|v| v.map()?.text("name"));
    let mut taken = names.map(|name| name.to_string()).collect();
    while let Some(name) = left.pop() {
        let Ok((User::Node(id), Thing::Node(node), channel)) = looked_at(scene, &name) else {
            continue;
        };
        let known = scene.kind(node).and_then(|k| k.setting(setting_of(channel)));
        let Some(setting) = known.filter(|_| own.contains(&id)) else {
            continue;
        };
        let one = (id, setting.id.clone());
        if !shown.contains(&one) {
            all.push(param_entry(&one.0, &one.1, &setting.name, &mut taken));
            left.extend(of(&one));
            shown.insert(one);
        }
    }
    if !all.is_empty() {
        group.set("params", Value::List(all.into()));
    }
    group
}

/// Has expressions read other settings: what `how` gives for the setting of a node. Their names are those of `scene`.
fn point_to(edit: &mut Edit, scene: &Scene, how: impl Fn(&Name, &str) -> Option<(Name, Name)>) {
    let new = |all: &Map| {
        let new = all.map("expr")?.changed(&[], &mut |text| {
            let new = replace_names(text.text()?, &mut |name| {
                let (User::Node(id), _, channel) = looked_at(scene, name).ok()? else {
                    return None;
                };
                let setting = setting_of(channel);
                let (id, other) = how(&id, setting)?;
                Some(format!("{id}.{other}{}", &channel[setting.len()..]))
            });
            Some(Value::Text(new?.into()))
        });
        new.map(Value::Map)
    };
    let now = edit.state.scene.clone();
    for (id, node) in now.nodes().iter() {
        if let Some(new) = new(node.all()) {
            let mut node = Node::clone(node);
            node.put("expr", new);
            edit.put_bare_node(id, node);
        }
    }
    for (id, object) in now.objects().iter() {
        if let Some(new) = new(object.all()) {
            let mut object = Object::clone(object);
            object.put_all("expr", new);
            edit.put_bare_object(id, object);
        }
    }
}

/// Has picked and hidden parts, rulers, and the parts that steps name, go by the new ids of nodes. `new` gets the part of an id before the first `/`, which is
/// how a node inside of an asset is called from outside, and what comes after it.
fn rename_parts(edit: &mut Edit, new: impl Fn(&str, &str) -> Option<Name>) {
    let new = |id: &str| {
        let (first, inner) = id.split_once('/').unwrap_or((id, ""));
        new(first, inner)
    };
    let picked = edit
        .state
        .parts
        .iter()
        .map(|p| p.renamed(new).unwrap_or_else(|| p.clone()));
    let picked: std::sync::Arc<[_]> = picked.collect();
    edit.state.parts = picked;
    super::parts::change_hidden(edit, |was| orrastra_nodes::Anchor::rename_written(was, new));
    crate::rulers::change_parts(edit, |was| orrastra_nodes::Anchor::rename_written(was, new));
    let scene = edit.state.scene.clone();
    for (id, node) in scene.nodes().iter() {
        let settings = scene.kind(node).map_or(&[][..], |k| &k.settings);
        if settings.iter().any(|s| matches!(s.kind, Kind::Parts))
            && let Some(node) = node.with_makers(new)
        {
            edit.put_bare_node(id, node);
        }
    }
}

/// Puts in a node, and keys of its own that it has.
fn with_keys(edit: &mut Edit, id: &str, mut node: Node, keys: Option<Action>) {
    node.put("action", Value::Null);
    if let Some(keys) = keys {
        let action = edit.free_action(id);
        edit.put_action(&action, keys);
        node.put("action", Value::Text(action));
    }
    edit.put_bare_node(id, node);
}

fn open(edit: &mut Edit, args: &Args) -> Result<()> {
    let picked = args
        .given("node")?
        .and_then(|n| n.first().cloned())
        .or(edit.state.nodes.last().cloned());
    let id = picked.ok_or_else(|| anyhow!("No node is picked in the node editor"))?;
    let node = edit.bare_node(&id)?;
    let scene = edit.state.scene.clone();
    let keys = node.action().and_then(|a| scene.actions().get(a));
    let asset = scene
        .asset(&node)
        .ok_or_else(|| anyhow!("{} is no asset", scene.title(&id)))?;
    let all = definition(&scene, &asset.kind.id, asset.version)
        .and_then(|d| d.map("graph"))
        .cloned();
    let all = all.ok_or_else(|| anyhow!("What is in this asset can't be read"))?;
    let group = edit.id()?;

    let mut new: HashMap<Name, Name> = HashMap::new();
    for (inner, _) in &asset.nodes {
        new.insert(inner.clone(), edit.id()?);
    }
    let groups = all.map("nets").cloned().unwrap_or_default();
    for (inner, _) in groups.iter() {
        new.insert(inner.clone(), edit.id()?);
    }
    let renamed = |id: &Name| new.get(id).cloned().unwrap_or(id.clone());
    let moved = |one: &Map| {
        let around = one.text(GROUP).and_then(|g| new.get(g)).unwrap_or(&group);
        let mut one = one.clone();
        one.set(GROUP, Value::Text(around.clone()));
        one
    };
    let entries = |list: Vec<(Name, Name, &Map)>| -> Value {
        let one = |(node, name, one): (Name, Name, &Map)| {
            let mut one = one.clone();
            one.set("target", target(&renamed(&node), &name).as_str().into());
            Value::Map(one)
        };
        Value::List(list.into_iter().map(one).collect())
    };
    let sockets = asset
        .kind
        .inputs
        .iter()
        .zip(&asset.inputs)
        .flat_map(|(s, to)| to.iter().map(move |t| (s, &t.node, &t.socket, Some(t))));
    let sockets = sockets.chain(
        asset
            .kind
            .outputs
            .iter()
            .zip(&asset.outputs)
            .map(|(s, (node, out))| (s, node, out, None)),
    );
    let sockets = sockets.map(|(s, node, socket, input)| {
        let mut one = map([("target", target(&renamed(node), socket).as_str().into())]);
        one.set("label", Value::Text(s.id.clone()));
        one.set("side", if input.is_some() { "input" } else { "output" }.into());
        if let Some(input) = input {
            let mut came = scene.wires_in(&id).filter(|w| w.into == s.id);
            one.set("wire", brings(came.next()));
            one.put("place", input.place.map_or(Value::Null, |p| (p as i64).into()));
        }
        Value::Map(one)
    });
    let params = asset
        .kind
        .settings
        .iter()
        .zip(&asset.settings)
        .map(|(s, (node, setting))| {
            Value::Map(map([
                ("name", Value::Text(s.id.clone())),
                ("target", target(&renamed(node), setting).as_str().into()),
                ("label", Value::Text(s.name.clone())),
            ]))
        });
    // how it was, to put it back
    let mut was = map([
        ("id", Value::Text(id.clone())),
        ("node", Value::Map(node.all().clone())),
        (
            "nodes",
            graph::list_of(asset.nodes.iter().map(|(inner, _)| renamed(inner))),
        ),
    ]);
    was.put("action", keys.map_or(Value::Null, |k| Value::Map(k.all().clone())));
    let mut own = map([
        ("label", scene.title(&id).as_str().into()),
        ("pos", node.at().into()),
        ("params", Value::List(params.collect())),
        ("sockets", Value::List(sockets.collect())),
        ("asset", Value::Map(was)),
    ]);
    own.put(GROUP, scene.group_of(&id).cloned().map_or(Value::Null, Value::Text));
    edit.put_group(&group, Some(own));
    for (inner, one) in groups.iter() {
        if let Value::Map(one) = one {
            let mut one = moved(one);
            for list in ["params", "sockets"] {
                if one.get(list).is_some() {
                    one.set(list, entries(targets(&one.clone(), list)));
                }
            }
            edit.put_group(&renamed(inner), Some(one));
        }
    }
    for (inner, _) in &asset.nodes {
        let Some((mut one, keys)) = asset.inside(inner, &node, keys.map(|k| &**k), &new) else {
            continue;
        };
        let around = one.all().text(GROUP).and_then(|g| new.get(g)).unwrap_or(&group).clone();
        one.put(GROUP, Value::Text(around));
        with_keys(edit, &renamed(inner), one, keys);
    }
    point_to(edit, &scene, |of, setting| {
        let shown = asset
            .kind
            .settings
            .iter()
            .position(|s| *of == id && *s.id == *setting)?;
        let (inner, setting) = &asset.settings[shown];
        Some((renamed(inner), setting.clone()))
    });
    for list in [FRAMES, NOTES] {
        for one in all.get(list).and_then(Value::list).unwrap_or_default() {
            let Value::Map(one) = one else { continue };
            let mut one = moved(one);
            one.set("id", Value::Text(edit.id()?));
            if one.get("nodes").is_some() {
                one.set("nodes", graph::list_of(names(&one, "nodes").iter().map(renamed)));
            }
            edit.list(list, |all| all.push(Value::Map(one)));
        }
    }
    let came: Vec<_> = scene.wires_in(&id).cloned().collect();
    for wire in asset.wires_inside(&came, |inner| renamed(&inner.into())) {
        edit.wires_into(&wire.to.clone(), |all| all.push(wire));
    }
    let went: Vec<Wire> = scene.wires_out(&id).map(|w| Wire::clone(w)).collect();
    for wire in went {
        let of = asset
            .kind
            .outputs
            .iter()
            .position(|o| o.id == wire.out)
            .map(|i| &asset.outputs[i]);
        edit.wires_into(&wire.to, |all| {
            let Some(at) = all.iter().position(|w| *w == wire) else {
                return;
            };
            match of {
                Some((node, out)) => all[at] = wire.joining((&renamed(node), out), (&wire.to, &wire.into)),
                None => drop(all.remove(at)),
            }
        });
    }
    rename_parts(edit, |of, inside| {
        let (inner, deeper) = inside.split_once('/').unwrap_or((inside, ""));
        let slash = if deeper.is_empty() { "" } else { "/" };
        let new = new.get(inner).filter(|_| *of == *id)?;
        Some(format!("{new}{slash}{deeper}").into())
    });
    for (material, to, out) in edit.fed_by(&id) {
        let of = asset.kind.outputs.iter().position(|o| o.id == out);
        let of = of.map(|i| &asset.outputs[i]).map(|(node, out)| (renamed(node), out));
        edit.feed(&material, &to, of.as_ref().map(|(node, out)| (&**node, &***out)));
    }
    let paint = asset
        .kind
        .paint()
        .and_then(|p| asset.kind.outputs.iter().position(|o| o.id == p.id));
    let paint = paint.map(|at| renamed(&asset.outputs[at].0));
    edit.wear_instead(&id, paint.as_ref())?;
    if let Some((first, out)) = asset.outputs.first() {
        let first = renamed(first);
        if let Some(object) = scene.objects_of(&id).next()
            && first_output(&edit.state.scene, &first).as_ref() != Some(out)
        {
            let (object, node) = (scene.title(object), edit.state.scene.title(&first));
            edit.say(format!(
                "While this is open, {object} shows the first output of {node} and not its {out}"
            ));
        }
        edit.show_instead(&id, &first)?;
    }
    edit.remove_node(&id);
    edit.state.nodes = [group].into();
    Ok(())
}

/// The version of an asset where a node in it came up, and what it is called there. Each version has names of its own, and nodes may use
/// any of them. A file from before this was written down says it of itself.
fn first_called(scene: &Scene, asset: &str, version: i64, node: &str) -> (i64, Name) {
    let Some(Value::Map(all)) = scene.graph("assets") else {
        return (version, node.into());
    };
    let of = all.map(asset).and_then(|all| all.map(&version.to_string()));
    let came = of.and_then(|of| of.map(CAME)?.get(node)?.list());
    match came {
        Some([at, Value::Text(name)]) => (at.number().unwrap_or(version as f64) as i64, name.clone()),
        _ => (version, node.into()),
    }
}

fn finish(edit: &mut Edit, args: &Args) -> Result<()> {
    let scene = &edit.state.scene;
    let given = args.given("group")?.and_then(|g| g.first().cloned());
    let opened = |id: &Name| scene.group(id).is_some_and(|g| g.get("asset").is_some());
    let picked = || {
        let around = edit.state.nodes.iter().rev().flat_map(|n| {
            let of = graph::group_of(scene, n);
            let around: Vec<Name> = scene.groups_around(of.as_ref()).into_iter().cloned().collect();
            std::iter::once(n.clone()).chain(around)
        });
        around.into_iter().find(|id| opened(id))
    };
    let group = given
        .or_else(picked)
        .filter(|g| opened(g))
        .ok_or_else(|| anyhow!("This is no opened asset"))?;
    let of = edit.group(&group)?;
    let was = of
        .map("asset")
        .and_then(|a| Some((a.text("id")?.clone(), a.map("node")?.clone())));
    let (id, was) = was.ok_or_else(|| anyhow!("What the asset was is not written down any more"))?;
    let kind = was.text("type").cloned().unwrap_or_default();
    let newest = scene.assets().into_iter().find(|a| a.kind.id == kind);
    let newest = newest.ok_or_else(|| anyhow!("The asset {kind} is gone"))?;
    let back = args.is("back");
    // those in it that are open go back first, or what names parts of them would name nodes that are gone
    let open_inside = |edit: &Edit| -> Option<Name> {
        let scene = &edit.state.scene;
        let mut inside = scene.groups_within(&group);
        inside.retain(|id| **id != group && scene.group(id).is_some_and(|g| g.get("asset").is_some()));
        let deepest = inside.iter().find(|id| {
            let deeper = scene.groups_within(id);
            !inside.iter().any(|other| other != *id && deeper.contains(other))
        });
        deepest.map(|id| (**id).clone())
    };
    while let Some(first) = open_inside(edit).filter(|_| back) {
        let given = [("group".into(), Value::Text(first)), ("back".into(), true.into())];
        finish(edit, &given.into_iter().collect())?;
    }
    let scene = &edit.state.scene;
    let of = edit.group(&group)?;
    ensure!(
        back || !super::tied::has_reader(scene, &scene.nodes_within(&group)),
        READS_OTHERS
    );
    let old = was.get("version").and_then(Value::number).unwrap_or(1.0) as i64;
    let version = if back { old } else { newest.version + 1 };
    let (name, help) = (newest.kind.name.clone(), newest.help.clone());
    // what those inside are called in the version that was opened, and here
    let inner = |a: &orrastra_scene::Asset| a.nodes.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>();
    let mut opened = Node::new(&kind, Map::default(), [0.0; 2]);
    opened.put("version", old.into());
    let before = scene.asset(&opened).map(inner).unwrap_or_default();
    let here = of.map("asset").map(|a| names(a, "nodes")).unwrap_or_default();
    let called: HashMap<Name, Name> = here.iter().cloned().zip(before.iter().cloned()).collect();
    // in their order, so the same command writes the same file
    let came = here
        .iter()
        .zip(&before)
        .map(|(now, was)| (now.clone(), first_called(scene, &kind, old, was)))
        .map(|(now, (version, was))| (now, Value::List([version.into(), Value::Text(was)].into())))
        .collect();
    let saved = Saved {
        id: &kind,
        version,
        name: &name,
        help: &help,
        came,
    };
    if let (true, Some(came)) = (back, of.map("asset").filter(|a| a.get("nodes").is_some())) {
        let came = names(came, "nodes");
        let added = scene.nodes_within(&group).iter().filter(|n| !came.contains(n)).count();
        if added > 0 {
            let went = if added == 1 { "A node" } else { "Nodes" };
            edit.say(format!(
                "{went} put into {name} while it was open went too ({added}). Undo brings that back"
            ));
        }
    }
    close(edit, &group, saved, &id, back.then_some(&called))?;
    // what the group didn't know of the node: its name, color and comment, and its settings when it goes back
    let mut node = edit.bare_node(&id)?;
    for (what, value) in was.iter() {
        let own = ["type", "version", "pos", "action", GROUP].contains(&&**what);
        let driven = ["params", "expr"].contains(&&**what);
        if !own && (back || !driven) {
            node.put(what, value.clone());
        }
    }
    if back {
        node.action()
            .cloned()
            .inspect(|a| edit.put_action(a, Action::default()));
        let keys = of.map("asset").and_then(|a| a.map("action"));
        with_keys(edit, &id, node, keys.map(|k| Action::read(k.clone())));
    } else {
        edit.put_bare_node(&id, node);
    }
    if !back && !args.is("only") {
        let others = edit
            .state
            .scene
            .nodes()
            .iter()
            .filter(|(_, n)| n.kind == kind && n.version() != version);
        let others: Vec<(Name, i64)> = others.map(|(id, n)| (id.clone(), n.version())).collect();
        let now: HashMap<(i64, Name), Name> = edit
            .state
            .scene
            .nodes()
            .get(&id)
            .and_then(|node| edit.state.scene.asset(node))
            .into_iter()
            .flat_map(inner)
            .map(|name| (first_called(&edit.state.scene, &kind, version, &name), name))
            .collect();
        let (at, scene) = (
            others.iter().cloned().collect::<HashMap<_, _>>(),
            edit.state.scene.clone(),
        );
        let others: Vec<Name> = others.into_iter().map(|o| o.0).collect();
        rename_parts(edit, |id, inside| {
            let (inner, deeper) = inside.split_once('/').unwrap_or((inside, ""));
            let slash = if deeper.is_empty() { "" } else { "/" };
            let now = now.get(&first_called(&scene, &kind, *at.get(id)?, inner))?;
            Some(format!("{id}/{now}{slash}{deeper}").into())
        });
        for other in &others {
            let mut node = edit.bare_node(other)?;
            node.put("version", version.into());
            edit.put_bare_node(other, node);
        }
        let mut said = vec![];
        if !others.is_empty() {
            said.push(format!("Saved {name}. {} more changed with it", others.len()));
        }
        // what others had wired to an output that went
        let scene = &edit.state.scene;
        let kind = scene.kind_of(&kind);
        let gives = |w: &Wire| kind.is_some_and(|k| k.outputs.iter().any(|o| o.id == w.out));
        let lost = others.iter().flat_map(|id| scene.wires_out(id));
        if let Some(wire) = lost.into_iter().find(|w| !gives(w)) {
            let (from, to) = (scene.title(&wire.from), scene.title(&wire.to));
            said.push(format!("{from} no longer gives {}, which {to} needs", wire.out));
        }
        let bare = others.iter().filter(|_| kind.is_some_and(|k| k.paint().is_none()));
        if let Some(object) = bare.flat_map(|id| scene.painted_by(id)).next() {
            said.push(format!(
                "{name} no longer gives paint, which {} wears",
                scene.title(object)
            ));
        }
        if old < version - 1 {
            said.push(format!(
                "This was opened at version {old} and takes the place of version {}; Undo brings that back",
                version - 1
            ));
        }
        if !said.is_empty() {
            edit.say(said.join(". "));
        }
    }
    Ok(())
}
