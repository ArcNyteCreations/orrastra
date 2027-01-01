// SPDX-License-Identifier: GPL-3.0-or-later
//! Nodes: the recipe of a shape, step by step. Here: making them, their settings and the wires between them.

use std::collections::{HashMap, HashSet};

use anyhow::{Result, anyhow, bail, ensure};
use orrastra_scene::{Name, Node, Object, Setting, Value, Wire, setting_of};

use super::{Args, Command, NODES_PICKED, Run, Where, is_off, maybe, new, nodes, number, plain, switch, text, three};
use crate::Edit;
use crate::canvas::{CARD_WIDTH, SPREAD};
use crate::graph::{self, Item, item};

/// From one card to the next, as places are in the file.
pub(super) const STEP: f64 = (CARD_WIDTH + 80.0) as f64 / SPREAD[0] as f64;

pub(super) fn list() -> Vec<Command> {
    let (change, answer) = (Run::Change, Run::Answer);
    vec![
        Command {
            inputs: vec![
                text("type", "Type", "Which node"),
                text(
                    "at",
                    "Place",
                    "Where its card goes; beside what is picked when left out",
                ),
                maybe(text("group", "Group", "The group it goes into")),
                maybe(text("source", "From", "A node to wire it to")),
                maybe(text("output", "Output", "The output there")),
                maybe(text("target", "To", "A node that gets what it makes")),
                maybe(text("input", "Input", "The input there")),
                maybe(text(
                    "socket",
                    "Socket",
                    "Its own input or output for the wire; the first that fits when left out",
                )),
                new(),
            ],
            words: "create new",
            long: true, // on a wire, all that comes after moves aside
            ..plain(
                "add_node",
                "Node...",
                ("Add", 9),
                "Add any node by its type, also wired to another or put on a wire",
                change(add_node),
            )
        },
        Command {
            words: "wire link",
            inputs: [ends(), vec![among()]].concat(),
            ..plain(
                "connect",
                "Connect...",
                ("Node", 1),
                "Wire an output into an input",
                change(|e, a| {
                    let [from, out, to, into] = ["source", "output", "target", "input"].map(|n| a.text(n));
                    connect(e, &Wire::new(from, out, to, into), a)
                }),
            )
        },
        Command {
            words: "unwire unlink",
            inputs: ends().split_off(2),
            ..plain(
                "disconnect",
                "Disconnect...",
                ("Node", 1),
                "Take the wires out of an input",
                change(|e, a| {
                    let (node, into) = (a.text("target"), a.text("input"));
                    e.node(node)?;
                    e.wires_into(node, |all| all.retain(|w| *w.into != *into));
                    Ok(())
                }),
            )
        },
        Command {
            words: "wire on splice",
            long: true,
            inputs: [vec![text("node", "Node", "")], ends(), vec![place()]].concat(),
            ..plain(
                "insert_node",
                "Put on a Wire...",
                ("Node", 1),
                "Put a node on a wire: what went through the wire goes through the node",
                change(|e, a| {
                    if let Some([x, y]) = a.0.get("at").and_then(Value::numbers) {
                        let [was_x, was_y] = e.place(a.text("node"));
                        e.shift(a.text("node"), [x - was_x, y - was_y])?;
                    }
                    insert(e, a.text("node"), &wire(e, a)?)
                }),
            )
        },
        Command {
            words: "pull out extract",
            inputs: vec![nodes(), three("by", "By", "", 100.0)],
            refuses: NODES_PICKED,
            ..plain(
                "detach_nodes",
                "Take off Its Wires",
                ("Node", 1),
                "Take nodes off their wires, and join what was before them with what came after",
                change(|e, a| {
                    let [x, y, _] = a.three("by");
                    a.nodes(&e.state)?.iter().try_for_each(|n| {
                        e.bridge(n)?;
                        e.shift(n, [x, y])
                    })
                }),
            )
        },
        Command {
            keys: &["J"],
            at: Where::Nodes,
            words: "wire connect join make links",
            inputs: vec![
                nodes(),
                switch("replace", "Replace", "Also where a wire goes in already"),
            ],
            refuses: NODES_PICKED,
            ..plain(
                "link_nodes",
                "Join Picked",
                ("Node", 1),
                "Wire the picked nodes one after the other, in the order they were picked",
                change(link),
            )
        },
        Command {
            words: "remove unplug",
            inputs: vec![wires()],
            ..plain(
                "cut_wires",
                "Cut Wires...",
                ("Node", 1),
                "Take these wires out",
                change(|e, a| each_wire(e, a, |all, at| drop(all.remove(at)))),
            )
        },
        Command {
            words: "rewire reconnect other end",
            inputs: vec![
                wires(),
                maybe(text("source", "From", "The node they start at from now on")),
                maybe(text("output", "Output", "The output there")),
                maybe(text("target", "To", "The node they end in from now on")),
                maybe(text("input", "Input", "The input there")),
                among(),
            ],
            ..plain(
                "move_wires",
                "Move Wires...",
                ("Node", 1),
                "Let wires start at another output, or end in another input",
                change(move_wires),
            )
        },
        Command {
            words: "bypass off",
            inputs: vec![wires()],
            ..plain(
                "mute_wires",
                "Mute Wires...",
                ("Node", 1),
                "Let wires count as unplugged, or no longer",
                change(|e, a| {
                    each_wire(e, a, |all, at| {
                        let muted = if all[at].muted() { Value::Null } else { true.into() };
                        all[at].put("muted", muted);
                    })
                }),
            )
        },
        Command {
            words: "reroute points",
            inputs: vec![
                wires(),
                text(
                    "dots",
                    "Dots",
                    "For each wire, the places it goes over: [[[x, y], ...], ...]",
                ),
            ],
            ..plain(
                "set_wire_dots",
                "Lead Wires...",
                ("Node", 1),
                "Lead wires over places of your choice. No places: straight again",
                change(|e, a| {
                    let all = a.0.get("dots").and_then(Value::list).unwrap_or_default();
                    for (i, wire) in named_wires(e, a)?.into_iter().enumerate() {
                        let dots = all.get(i).and_then(Value::list).unwrap_or_default();
                        ensure!(dots.len() <= 64, "A wire goes over 64 dots at most");
                        let whole = dots.iter().all(|d| d.numbers::<2>().is_some());
                        ensure!(whole, "A dot is [x, y]");
                        let dots = if dots.is_empty() {
                            Value::Null
                        } else {
                            Value::List(dots.into())
                        };
                        e.wires_into(&wire.to, |all| {
                            all.iter_mut()
                                .filter(|w| **w == wire)
                                .for_each(|w| w.put("via", dots.clone()));
                        });
                    }
                    Ok(())
                }),
            )
        },
        Command {
            words: "order sort reorder",
            inputs: [ends(), vec![number("place", "Place", "1 is the first", 1.0)]].concat(),
            ..plain(
                "order_wire",
                "Order a Wire...",
                ("Node", 1),
                "Give a wire another place among those into the same input",
                change(|e, a| {
                    let wire = wire(e, a)?;
                    order(e, &wire, a);
                    Ok(())
                }),
            )
        },
        Command {
            keys: &["Shift+S"],
            at: Where::Nodes,
            words: "replace change type switch",
            inputs: vec![nodes(), text("type", "Type", "What they become")],
            refuses: NODES_PICKED,
            ..plain(
                "swap_node",
                "Swap...",
                ("Node", 0),
                "Make nodes another type. Settings with the same name and wires that fit stay",
                change(|e, a| {
                    let nodes = a.nodes(&e.state)?;
                    nodes.iter().try_for_each(|n| swap(e, n, a.text("type")))
                }),
            )
        },
        Command {
            keys: &["M"],
            at: Where::Nodes,
            words: "bypass disable off skip",
            inputs: vec![nodes()],
            refuses: NODES_PICKED,
            ..plain(
                "mute_nodes",
                "Mute",
                ("Node", 0),
                "Leave nodes out: what comes in goes on as it is. Again: back",
                change(mute),
            )
        },
        Command {
            words: "viewer shortcut preview",
            inputs: vec![
                maybe(text("node", "Node", "The node; the one picked last when left out")),
                number("number", "Number", "1 to 9", 1.0),
            ],
            refuses: NODES_PICKED,
            ..plain(
                "number_node",
                "Give a Number...",
                ("Node", 4),
                "Give a node a number from 1 to 9. The number key then shows what the node makes",
                change(|e, a| {
                    let picked = || e.state.nodes.last().cloned();
                    let node = a.given("node")?.and_then(|n| n.first().cloned()).or_else(picked);
                    let node = node.ok_or_else(|| anyhow!("No node is picked in the node editor"))?;
                    e.node(&node)?;
                    let n = a.0.get("number").and_then(Value::number).unwrap_or(1.0);
                    ensure!((1.0..=9.0).contains(&n), "A number from 1 to 9");
                    let old = match e.state.scene.graph("numbers") {
                        Some(Value::Map(old)) => old.clone(),
                        _ => Default::default(),
                    };
                    let (key, node) = (n.to_string(), Value::Text(node));
                    let again = old.get(&key) == Some(&node);
                    let mut all: orrastra_scene::Map = old
                        .iter()
                        .filter(|(_, v)| **v != node)
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect();
                    all.put(&key, if again { Value::Null } else { node });
                    if all != old {
                        e.put_graph("numbers", if all.is_empty() { Value::Null } else { Value::Map(all) });
                    }
                    Ok(())
                }),
            )
        },
        Command {
            words: "display output final",
            inputs: vec![
                maybe(text("object", "Object", "Or several; the active one when left out")),
                maybe(text("node", "Node", "The one picked last when left out")),
            ],
            refuses: |s| match (s.active.is_none(), s.nodes.is_empty()) {
                (true, _) => Some("No object is active"),
                (_, true) => Some("No node is picked in the node editor"),
                _ => None,
            },
            ..plain(
                "show_node",
                "Make It the Object's Shape",
                ("Node", 4),
                "Let the active object show what this node makes, from now on and in renders",
                change(|e, a| {
                    let one = |name| a.given(name).map(|n| n.and_then(|n| n.first().cloned()));
                    let objects = a.given("object")?.or(e.state.active.clone().map(|o| vec![o]));
                    let objects = objects.filter(|o| !o.is_empty());
                    let objects = objects.ok_or_else(|| anyhow!("No object is active"))?;
                    let node = one("node")?.or(e.state.nodes.last().cloned());
                    let node = node.ok_or_else(|| anyhow!("No node is picked in the node editor"))?;
                    let of = e.node(&node)?;
                    let kind = e.state.scene.kind(&of);
                    let shape = |k: &orrastra_scene::NodeKind| k.outputs.iter().any(super::steps::is_shape);
                    ensure!(kind.is_none_or(shape), "{} makes no shape", e.state.scene.title(&node));
                    for object in objects {
                        let mut new = e.object(&object)?;
                        if new.node().is_some_and(|old| *old != node) {
                            let (label, title) = (e.label(&object), e.state.scene.title(&node));
                            e.say_done(format!("The object {label} shows what the node {title} makes now"));
                        }
                        new.set("node", Value::Text(node.clone()));
                        e.put_object(&object, new);
                    }
                    Ok(())
                }),
            )
        },
        Command {
            words: "effect output display show result add",
            inputs: vec![nodes(), new()],
            refuses: NODES_PICKED,
            long: true,
            ..plain(
                "object_from_nodes",
                "New Object from It",
                ("Node", 4),
                "Add an object that shows what a node makes, where it makes it; one for each that is picked. A Material Output before it gives \
                 the object its look",
                change(objects_from),
            )
        },
        Command {
            keys: &["X", "Delete"],
            words: "remove erase",
            at: Where::Nodes,
            inputs: vec![nodes(), new()],
            refuses: NODES_PICKED,
            long: true,
            ..plain(
                "delete_nodes",
                "Delete Nodes",
                ("Node", 9),
                "Remove what is picked in the node editor. An object shows the step before; one with no step left goes too",
                change(|e, a| delete(e, a, false)),
            )
        },
        Command {
            keys: &["Ctrl+X"],
            words: "remove erase dissolve reconnect",
            at: Where::Nodes,
            inputs: vec![nodes()],
            refuses: NODES_PICKED,
            long: true,
            ..plain(
                "dissolve_nodes",
                "Delete with Reconnect",
                ("Node", 9),
                "Remove nodes, and join what was before them with what came after",
                change(|e, a| delete(e, a, true)),
            )
        },
        Command {
            menu: None,
            ..plain(
                "list_nodes",
                "Nodes",
                ("", 0),
                "The names of all nodes",
                answer(|s, _| {
                    Ok(Value::List(
                        s.scene.nodes().iter().map(|(n, _)| Value::Text(n.clone())).collect(),
                    ))
                }),
            )
        },
        Command {
            menu: None,
            inputs: vec![maybe(text(
                "names",
                "Names",
                "The nodes to ask about; all when left out",
            ))],
            ..plain(
                "get_nodes",
                "Nodes in full",
                ("", 0),
                "Everything about many nodes at once",
                answer(|s, a| {
                    let one = |(name, node): (&Name, &std::sync::Arc<orrastra_scene::Node>)| {
                        (name.clone(), Value::Map(node.all().clone()))
                    };
                    let nodes = s.scene.nodes();
                    let Some(names) = a.given("names")? else {
                        return Ok(Value::Map(nodes.iter().map(one).collect()));
                    };
                    let get = |n: &Name| {
                        nodes
                            .get(n)
                            .map(|node| one((n, node)))
                            .ok_or_else(|| anyhow!("There is no node {n}"))
                    };
                    Ok(Value::Map(names.iter().map(get).collect::<Result<_>>()?))
                }),
            )
        },
    ]
}

fn among() -> Setting {
    let help = "Among the wires into the same input, where 1 is the first; the last when left out";
    maybe(number("place", "Place", help, 1.0))
}

fn place() -> Setting {
    maybe(text("at", "Place", "Where its card goes; where it is when left out"))
}

fn ends() -> Vec<Setting> {
    vec![
        text("source", "From", "The node it starts at"),
        text("output", "Output", ""),
        text("target", "To", "The node it ends in"),
        text("input", "Input", ""),
    ]
}

fn wires() -> Setting {
    text("wires", "Wires", "[[from, output, to, input], ...]")
}

/// The wire that the four inputs name.
fn wire(edit: &Edit, args: &Args) -> Result<Wire> {
    let [from, out, to, into] = ["source", "output", "target", "input"].map(|n| args.text(n));
    find(edit, [from, out, to, into])
}

fn find(edit: &Edit, [from, out, to, into]: [&str; 4]) -> Result<Wire> {
    let same = |w: &&std::sync::Arc<Wire>| *w.from == *from && *w.out == *out && *w.into == *into;
    let wire = edit.state.scene.wires_in(to).find(same);
    let wire = wire.ok_or_else(|| anyhow!("There is no wire from {out} of {from} to {into} of {to}"))?;
    Ok(Wire::clone(wire))
}

/// The wires that `wires` names.
fn named_wires(edit: &Edit, args: &Args) -> Result<Vec<Wire>> {
    let all = args.0.get("wires").and_then(Value::list).unwrap_or_default();
    let one = |ends: &Value| {
        let ends: Vec<&str> = ends.list().unwrap_or_default().iter().filter_map(Value::text).collect();
        let ends = <[&str; 4]>::try_from(ends).map_err(|_| anyhow!("A wire is [from, output, to, input]"))?;
        find(edit, ends)
    };
    all.iter().map(one).collect()
}

fn each_wire(edit: &mut Edit, args: &Args, change: impl Fn(&mut Vec<Wire>, usize)) -> Result<()> {
    for wire in named_wires(edit, args)? {
        edit.wires_into(&wire.to, |all| {
            if let Some(at) = all.iter().position(|w| *w == wire) {
                change(all, at);
            }
        });
    }
    Ok(())
}

/// Puts in a wire, at the place the arguments say, counted from 1. One behind the last is as if it said none.
fn connect(edit: &mut Edit, wire: &Wire, args: &Args) -> Result<()> {
    let there = edit
        .state
        .scene
        .wires_in(&wire.to)
        .filter(|w| w.into == wire.into)
        .count();
    let place = args.0.get("place").and_then(Value::number);
    let place = place
        .map(|place| place.max(1.0) as usize - 1)
        .filter(|place| *place < there);
    edit.connect_at(&wire.from, &wire.out, &wire.to, &wire.into, place)?;
    if place.is_some() {
        order(edit, wire, args);
    }
    Ok(())
}

/// Puts a wire at the place that is asked for, among those into the same input.
fn order(edit: &mut Edit, wire: &Wire, args: &Args) {
    let Some(place) = args.0.get("place").and_then(Value::number) else {
        return;
    };
    let place = place.max(1.0) as usize - 1;
    edit.wires_into(&wire.to, |all| {
        let Some(at) = all.iter().position(|w| w == wire) else {
            return;
        };
        let wire = all.remove(at);
        let same = all.iter().enumerate().filter(|(_, w)| w.into == wire.into);
        let at = same.map(|(i, _)| i).nth(place).unwrap_or(all.len());
        all.insert(at, wire);
    });
}

fn move_wires(edit: &mut Edit, args: &Args) -> Result<()> {
    let old = named_wires(edit, args)?;
    for wire in &old {
        edit.wires_into(&wire.to, |all| all.retain(|w| w != wire));
    }
    let or = |name, old: &Name| match args.text(name) {
        "" => old.clone(),
        new => new.into(),
    };
    for wire in &old {
        let (from, out) = (or("source", &wire.from), or("output", &wire.out));
        let (to, into) = (or("target", &wire.to), or("input", &wire.into));
        connect(edit, &Wire::new(&from, &out, &to, &into), args)?;
    }
    Ok(())
}

fn add_node(edit: &mut Edit, args: &Args) -> Result<()> {
    let [source, output, target, input] = ["source", "output", "target", "input"].map(|n| args.text(n));
    let beside = match (source, target) {
        ("", "") => edit.state.nodes.last().map(|n| (n.to_string(), STEP)),
        ("", target) => Some((target.to_owned(), -STEP)),
        (source, _) => Some((source.to_owned(), STEP)),
    };
    let beside = beside.map(|(near, step)| {
        let [x, y] = edit.place(&near);
        ([x + step, y], graph::group_of(&edit.state.scene, &near))
    });
    let (near, around) = beside.unwrap_or_default();
    let at = args.0.get("at").and_then(Value::numbers).unwrap_or(near);
    let group = match args.0.get("group").and_then(Value::text) {
        None => around,
        Some("") => None,
        Some(group) => {
            edit.group(group)?;
            Some(group.into())
        }
    };
    let id = edit.add_node(args.text("type"), at)?;
    if group.is_some() {
        edit.put_into(&id, group.as_ref())?;
    }
    let kind = edit.state.scene.kind_of(args.text("type"));
    let socket = args.text("socket");
    match (source, target) {
        ("", "") => {}
        (source, "") => {
            let into = match socket {
                "" => {
                    let from = edit.carries(source, output)?;
                    let fits = kind.and_then(|k| k.inputs.iter().find(|i| i.carries == from));
                    fits.map(|i| &*i.id).ok_or_else(|| anyhow!("It takes no {from}"))?
                }
                into => into,
            };
            edit.connect(source, output, &id, into)?;
        }
        ("", target) => {
            let out = match socket {
                "" => {
                    let node = edit.node(target)?;
                    let into = edit
                        .state
                        .scene
                        .kind(&node)
                        .and_then(|k| k.inputs.iter().find(|i| *i.id == *input));
                    let into = &into.ok_or_else(|| anyhow!("There is no input {input}"))?.carries;
                    let fits = kind.and_then(|k| k.outputs.iter().find(|o| o.carries == *into));
                    fits.map(|o| &*o.id).ok_or_else(|| anyhow!("It gives no {into}"))?
                }
                out => out,
            };
            edit.connect(&id, out, target, input)?;
        }
        (source, target) => {
            let wire = find(edit, [source, output, target, input])?;
            insert(edit, &id, &wire)?;
        }
    }
    edit.state.nodes = [id].into();
    Ok(())
}

/// Puts a node on a wire, by its first input and output that fit.
pub(super) fn insert(edit: &mut Edit, id: &str, wire: &Wire) -> Result<()> {
    let title = edit.state.scene.title(id);
    let node = edit.node(id)?;
    let carries = edit.carries(&wire.from, &wire.out)?;
    let kind = edit.state.scene.kind(&node);
    let kind = kind.ok_or_else(|| anyhow!("{title} is of a type Orrastra doesn't have"))?;
    let into = kind.inputs.iter().find(|i| i.carries == carries);
    let out = kind.outputs.iter().find(|o| o.carries == carries);
    let (Some(into), Some(out)) = (into, out) else {
        bail!("{title} doesn't both take and give {carries}, so it can't go on this wire");
    };
    ensure!(*wire.from != *id && *wire.to != *id, "The wire is one of its own");
    edit.connect(&wire.from, &wire.out, id, &into.id)?;
    ensure!(!edit.leads_to(&wire.to, id), "This wire would make a loop");
    edit.wires_into(&wire.to, |all| {
        if let Some(at) = all.iter().position(|w| w == wire) {
            all[at] = Wire::new(id, &out.id, &wire.to, &wire.into); // in its place among the others
        }
    });
    // what comes after moves aside
    let (at, next) = (edit.place(id), edit.place(&wire.to));
    let by = at[0] + STEP - next[0];
    if by > 0.0 && next[0] >= at[0] - STEP / 2.0 {
        let around = graph::group_of(&edit.state.scene, id);
        let mut seen = HashSet::from([Name::from(id)]);
        let mut all = vec![wire.to.clone()];
        while let Some(one) = all.pop() {
            if seen.insert(one.clone()) && graph::group_of(&edit.state.scene, &one) == around {
                all.extend(edit.state.scene.wires_out(&one).map(|w| w.to.clone()));
                edit.shift(&one, [by, 0.0])?;
            }
        }
    }
    Ok(())
}

fn link(edit: &mut Edit, args: &Args) -> Result<()> {
    let nodes = args.nodes(&edit.state)?;
    ensure!(nodes.len() > 1, "Pick two or more nodes first");
    for pair in nodes.windows(2) {
        let [from, to] = pair else { continue };
        let scene = &edit.state.scene;
        let (a, b) = (edit.node(from)?, edit.node(to)?);
        let (Some(a), Some(b)) = (scene.kind(&a), scene.kind(&b)) else {
            continue;
        };
        let free = |i: &str| args.is("replace") || !scene.wires_in(to).any(|w| *w.into == *i);
        let fits = a.outputs.iter().find_map(|o| {
            let all = b.inputs.iter().filter(|i| i.carries == o.carries);
            Some((o, all.clone().find(|i| i.many || free(&i.id))?))
        });
        let (out, into) = fits.ok_or_else(|| {
            let [from, to] = [from, to].map(|n| scene.title(n));
            anyhow!("{to} has no free input for what {from} makes")
        })?;
        edit.connect(from, &out.id, to, &into.id)?;
    }
    Ok(())
}

/// Another type in the place of a node. Its wires go to the socket of the same name, else to the first free one that takes the
/// same.
fn swap(edit: &mut Edit, id: &str, to: &str) -> Result<()> {
    let scene = &edit.state.scene;
    let old = edit.bare_node(id)?;
    let new = scene.kind_of(to).ok_or_else(|| anyhow!("There is no node type {to}"))?;
    let was = scene.kind(&old);
    let mut left = vec![];
    let mut node = Node::new(to, Default::default(), old.at());
    for (name, value) in old
        .all()
        .iter()
        .filter(|(n, _)| !["type", "version", "params", "pos"].contains(&&***n))
    {
        node.put(name, value.clone());
    }
    if let Some(asset) = scene.assets().iter().find(|a| *a.kind.id == *to) {
        node.put("version", asset.version.into());
    }
    for setting in &new.settings {
        let kept = old.setting(&setting.id).filter(|v| setting.refuses(v).is_none());
        node.set(&setting.id, kept.unwrap_or(&setting.default).clone());
    }
    let changed = was.iter().flat_map(|k| &k.settings).filter(|s| {
        let gone = new.setting(&s.id).is_none();
        gone && old.setting(&s.id).is_some_and(|v| *v != s.default)
    });
    left.extend(changed.map(|s| s.name.to_string()));
    let there = |channel: &str| new.setting(setting_of(channel)).is_some();
    if let Some(all) = old.all().map("expr") {
        let all = all.iter().filter(|(c, _)| there(c));
        node.put("expr", Value::Map(all.map(|(c, v)| (c.clone(), v.clone())).collect()));
    }
    let came: Vec<Wire> = scene.wires_in(id).map(|w| Wire::clone(w)).collect();
    let went: Vec<Wire> = scene.wires_out(id).map(|w| Wire::clone(w)).collect();
    let mut taken = HashSet::new();
    let mut wires = vec![];
    for wire in came {
        let carries = edit.carries(&wire.from, &wire.out).ok();
        let mut fits = new
            .inputs
            .iter()
            .filter(|i| Some(&i.carries) == carries.as_ref() && (i.many || !taken.contains(&i.id)));
        match fits.clone().find(|i| i.id == wire.into).or_else(|| fits.next()) {
            Some(input) => {
                taken.insert(input.id.clone());
                wires.push(Wire::new(&wire.from, &wire.out, id, &input.id));
            }
            None => left.push(format!("the wire into {}", wire.into)),
        }
    }
    if node.action().is_some() {
        edit.own_action_if_shared(id, &mut node);
        edit.keys_of(id, &mut node, &new.name, |keys| {
            keys.change_channels(|channel, all| there(channel).then(|| (channel.clone(), all.clone())));
            Ok(())
        })?;
        if node
            .action()
            .is_some_and(|a| edit.state.scene.actions().get(a).is_none())
        {
            node.put("action", Value::Null); // no keys are left
        }
    }
    edit.put_bare_node(id, node);
    edit.wires_into(id, |all| *all = wires);
    for wire in went {
        let carries = was
            .and_then(|k| k.outputs.iter().find(|o| o.id == wire.out))
            .map(|o| &o.carries);
        let mut fits = new.outputs.iter().filter(|o| Some(&o.carries) == carries);
        let out = fits.clone().find(|o| o.id == wire.out).or_else(|| fits.next());
        edit.wires_into(&wire.to, |all| {
            let Some(at) = all.iter().position(|w| *w == wire) else {
                return;
            };
            match out {
                Some(out) => all[at] = Wire::new(id, &out.id, &wire.to, &wire.into),
                None => drop(all.remove(at)),
            }
        });
        if out.is_none() {
            left.push(format!("the wire from {}", wire.out));
        }
    }
    for (material, to, was_out) in edit.fed_by(id) {
        let carries = was.and_then(|k| k.outputs.iter().find(|o| o.id == was_out));
        let mut fits = new
            .outputs
            .iter()
            .filter(|o| Some(&o.carries) == carries.map(|o| &o.carries));
        let out = fits.clone().find(|o| o.id == was_out).or_else(|| fits.next());
        edit.feed(&material, &to, out.map(|o| (id, &*o.id)));
        if out.is_none() {
            left.push(format!("the look of {}", edit.material_label(&material)));
        }
    }
    if !left.is_empty() {
        edit.say(format!("{} has no place for: {}", new.name, left.join(", ")));
    }
    Ok(())
}

fn mute(edit: &mut Edit, args: &Args) -> Result<()> {
    let nodes = graph::nodes_of(&edit.state.scene, &args.nodes(&edit.state)?);
    let all: Vec<Node> = nodes.iter().map(|n| edit.node(n)).collect::<Result<_>>()?;
    let on = !all.iter().all(is_off);
    let mut refused = None;
    for (id, mut node) in nodes.iter().zip(all) {
        if on && let Some(kind) = edit.state.scene.kind(&node) {
            let passes = |o: &orrastra_scene::Socket| kind.inputs.iter().any(|i| i.carries == o.carries);
            let zone = kind.inputs.iter().chain(&kind.outputs).any(|s| *s.carries == *"zone");
            let why = match kind.outputs.iter().any(passes) {
                _ if zone => "is the edge of a zone",
                true => "",
                false if kind.outputs.is_empty() => "gives nothing on",
                false => "has nothing coming in that it could hand on",
            };
            if !why.is_empty() {
                refused = Some(format!("{} can't be muted: it {why}", edit.state.scene.title(id)));
                continue;
            }
        }
        let mut flags = node.all().map("flags").cloned().unwrap_or_default();
        flags.put("bypass", if on { true.into() } else { Value::Null });
        node.put(
            "flags",
            if flags.is_empty() {
                Value::Null
            } else {
                Value::Map(flags)
            },
        );
        if !on && is_off(&node) {
            node.set("enabled", true.into()); // a layer's own switch
        }
        edit.put_node(id, node);
    }
    match refused {
        Some(why) if nodes.len() == 1 => bail!(why),
        Some(why) => edit.say(why),
        None => {}
    }
    Ok(())
}

/// The step before a node, by its first output, that is not one of these.
fn before(edit: &Edit, node: &Name, gone: &HashSet<&Name>) -> Option<Name> {
    let scene = &edit.state.scene;
    let mut at = node.clone();
    for _ in 0..=gone.len() {
        let kind = scene.kind(scene.nodes().get(&at)?)?;
        let gives = &kind.outputs.first()?.carries;
        let mut into = kind.inputs.iter().filter(|i| i.carries == *gives);
        at = into
            .find_map(|i| scene.wires_in(&at).find(|w| w.into == i.id && !w.muted()))?
            .from
            .clone();
        if !gone.contains(&at) {
            return Some(at);
        }
    }
    None
}

fn delete(edit: &mut Edit, args: &Args, join: bool) -> Result<()> {
    let picked = args.nodes(&edit.state)?;
    let is = |id: &Name, what| item(&edit.state.scene, id) == Some(what);
    let frames: Vec<&Name> = picked.iter().filter(|id| is(id, Item::Frame)).collect();
    let notes: Vec<&Name> = picked.iter().filter(|id| is(id, Item::Note)).collect();
    let rest: Vec<Name> = picked
        .iter()
        .filter(|id| !frames.contains(id) && !notes.contains(id))
        .cloned()
        .collect();
    let groups: Vec<Name> = rest.iter().filter(|id| is(id, Item::Group)).cloned().collect();
    let groups: Vec<Name> = groups
        .iter()
        .flat_map(|g| edit.state.scene.groups_within(g))
        .cloned()
        .collect();
    let nodes = graph::nodes_of(&edit.state.scene, &rest);
    let gone: HashSet<&Name> = nodes.iter().collect();
    let mut lost = vec![];
    let feeds = |edit: &Edit| -> HashMap<Name, usize> {
        let all = edit.state.scene.materials().iter();
        all.map(|(id, m)| (id.clone(), m.feeds().count())).collect()
    };
    let fed = feeds(edit);
    for node in &nodes {
        // an object goes on with the last step that stays; one that has none left is nothing
        let shown: Vec<Name> = edit.state.scene.objects_of(node).cloned().collect();
        match before(edit, node, &gone).filter(|_| !shown.is_empty()) {
            Some(stays) => edit.show_instead(node, &stays)?,
            None => lost.extend(shown),
        }
        // and its paint with the layer below
        if edit.state.scene.painted_by(node).next().is_some() {
            let below = before(edit, node, &gone);
            edit.wear_instead(node, below.as_ref())?;
        }
        if join {
            edit.bridge(node)?;
        } else {
            for (material, to, _) in edit.fed_by(node) {
                edit.feed(&material, &to, None);
            }
        }
    }
    // a material that goes on with the step before has lost nothing
    let mut dull = feeds(edit);
    dull.retain(|id, many| *many < fed[id]);
    if let Some(first) = dull.keys().min() {
        let more = if dull.len() > 1 {
            format!(" and {} more", dull.len() - 1)
        } else {
            String::new()
        };
        let first = edit.material_label(first);
        edit.say(format!(
            "{first}{more} lost what nodes gave, and goes by the numbers of the material there"
        ));
    }
    if let Some(first) = lost.first() {
        let first = edit.label(first);
        let more = if lost.len() > 1 {
            format!(" and {} more", lost.len() - 1)
        } else {
            String::new()
        };
        edit.say(format!(
            "Deleted with it: {first}{more}. No step was left of what it shows"
        ));
    }
    super::objects::delete_all(edit, &lost)?;
    edit.take_out(&nodes);
    for id in frames {
        edit.drop_entry(graph::FRAMES, id);
    }
    for id in notes {
        edit.drop_entry(graph::NOTES, id);
    }
    for id in &groups {
        edit.put_group(id, None);
        for list in [graph::FRAMES, graph::NOTES] {
            edit.list(list, |all| {
                all.retain(|v| !matches!(v, Value::Map(m) if m.text(orrastra_scene::GROUP) == Some(id)));
            });
        }
    }
    edit.pick_what_is_left();
    Ok(())
}

fn objects_from(edit: &mut Edit, args: &Args) -> Result<()> {
    let mut made = vec![];
    for node in args.nodes(&edit.state)? {
        let scene = &edit.state.scene;
        // one of the old app's stands at the end of what it shows, which here the object does itself
        let is_end = |node: &Name| scene.nodes().get(node).is_some_and(|n| *n.kind == *"effect_output");
        let before = scene.wires_in(&node).next().filter(|_| is_end(&node));
        let node = before.map_or(node, |wire| wire.from.clone());
        let kind = scene.kind(&edit.node(&node)?);
        let title = scene.title(&node);
        let is_shape = kind.is_none_or(|k| k.outputs.iter().any(super::steps::is_shape));
        ensure!(is_shape, "{title} makes no shape");
        let mut object = Object::new(&scene.free_label(&title), Some(&node));
        super::collections::into_active(edit, &mut object);
        let id = edit.id()?;
        edit.put_object(&id, object);
        made.push(id);
    }
    edit.pick(made);
    Ok(())
}
