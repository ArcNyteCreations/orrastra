// SPDX-License-Identifier: GPL-3.0-or-later
//! Nodes: the recipe of a shape, step by step.

use anyhow::{Result, anyhow};
use orrastra_scene::{Name, Setting, Value};

use super::{Args, Command, NODES_PICKED, Run, Where, how, maybe, new, nodes, plain, text, three};
use crate::Edit;

pub(super) fn list() -> Vec<Command> {
    let (change, answer) = (Run::Change, Run::Answer);
    vec![
        Command {
            inputs: vec![
                text("type", "Type", "Which node"),
                text("at", "Place", "Where its card goes"),
                new(),
            ],
            words: "create new",
            ..plain(
                "add_node",
                "Node...",
                ("Add", 9),
                "Add any node by its type",
                change(add_node),
            )
        },
        Command {
            words: "pick",
            inputs: vec![nodes(), how()],
            ..plain(
                "select_nodes",
                "Select Nodes...",
                ("Node", 2),
                "Pick nodes in the node editor. What is picked in the view stays",
                change(|e, a| {
                    let given = a.given("nodes")?.unwrap_or_default();
                    e.state.nodes = super::select::picked(&e.state.nodes, given, a.text("how"));
                    Ok(())
                }),
            )
        },
        Command {
            words: "node value",
            inputs: vec![
                text("node", "Node", ""),
                text("param", "Setting", ""),
                text("value", "Value", ""),
            ],
            ..plain(
                "set_node_param",
                "Set a Setting...",
                ("Node", 0),
                "Change one setting of a node",
                change(|e, a| {
                    let value = a.0.get("value").cloned().unwrap_or(Value::Null);
                    e.set(a.text("node"), a.text("param"), value)
                }),
            )
        },
        Command {
            words: "wire link",
            inputs: ends(),
            ..plain(
                "connect",
                "Connect...",
                ("Node", 1),
                "Wire an output into an input",
                change(|e, a| {
                    let end = |n| a.text(n);
                    e.connect(end("source"), end("output"), end("target"), end("input"))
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
                    if e.state.scene.wires_in(node).any(|w| *w.into == *into) {
                        e.scene().unplug(node, into);
                    }
                    Ok(())
                }),
            )
        },
        Command {
            words: "position card",
            inputs: vec![nodes(), three("by", "By", "", 100.0)],
            refuses: NODES_PICKED,
            ..plain(
                "move_nodes",
                "Move Cards...",
                ("Node", 2),
                "Move the cards of nodes in the editor",
                change(move_nodes),
            )
        },
        Command {
            keys: &["X", "Delete"],
            words: "remove erase",
            at: Where::Nodes,
            inputs: vec![nodes()],
            refuses: NODES_PICKED,
            long: true,
            ..plain(
                "delete_nodes",
                "Delete Nodes",
                ("Node", 3),
                "Remove the nodes that are picked in the node editor, and what only they were made of",
                change(delete),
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

fn ends() -> Vec<Setting> {
    vec![
        text("source", "From", "The node it starts at"),
        text("output", "Output", ""),
        text("target", "To", "The node it ends in"),
        text("input", "Input", ""),
    ]
}

fn add_node(edit: &mut Edit, args: &Args) -> Result<()> {
    let at = args.0.get("at").and_then(Value::numbers).unwrap_or_default();
    let node = edit.add_node(args.text("type"), at)?;
    edit.state.nodes = [node].into();
    Ok(())
}

fn move_nodes(edit: &mut Edit, args: &Args) -> Result<()> {
    let by = args.three("by");
    for name in args.nodes(&edit.state)? {
        let mut node = edit.node(&name)?;
        let [x, y] = node.at();
        node.put_at([x + by[0], y + by[1]]);
        edit.put_node(&name, node);
    }
    Ok(())
}

fn delete(edit: &mut Edit, args: &Args) -> Result<()> {
    for node in args.nodes(&edit.state)? {
        let shown: Vec<_> = edit.state.scene.objects_of(&node).cloned().collect();
        if shown.is_empty() && edit.state.scene.nodes().get(&node).is_some() {
            edit.scene().remove_node(&node);
        }
        super::objects::delete_all(edit, &shown)?; // an object without its last step is nothing
    }
    edit.pick_what_is_left();
    Ok(())
}
