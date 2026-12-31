// SPDX-License-Identifier: GPL-3.0-or-later
//! How the canvas of the node editor looks and is tidied: names, colors and widths of cards, frames, notes, bookmarks, and
//! picking.

use std::collections::{HashMap, HashSet};

use anyhow::{Result, bail, ensure};
use orrastra_scene::{GROUP, Name, Setting, Value};

use super::nodes::STEP;
use super::{
    Args, Command, NODES_PICKED, Run, Where, how, maybe, new, nodes, number, one_of, plain, switch, text, three,
};
use crate::Edit;
use crate::canvas::{CARD_WIDTH, CARD_WIDTHS, NodeCard, SPREAD, names};
use crate::graph::{self, FRAMES, Item, NOTES, entry, item, map};

/// The colors a card or a frame can have.
const COLORS: [&str; 8] = [
    "none", "geometry", "objects", "solver", "field", "coupling", "amber", "red",
];
const PAPERS: [&str; 4] = ["paper", "amber", "cyan", "grey"];

pub(super) fn list() -> Vec<Command> {
    let change = Run::Change;
    let look = |id, name, help, keys, words, run| Command {
        keys,
        words,
        at: Where::Nodes,
        inputs: vec![nodes()],
        refuses: NODES_PICKED,
        ..plain(id, name, ("Node", 5), help, Run::Change(run))
    };
    vec![
        Command {
            words: "pick",
            inputs: vec![nodes(), how()],
            ..plain(
                "select_nodes",
                "By Name...",
                ("Node Select", 9),
                "Pick nodes in the node editor. What is picked in the view stays",
                change(|e, a| {
                    let given = a.given("nodes")?.unwrap_or_default();
                    e.state.nodes = super::select::picked(&e.state.nodes, &given, a.text("how"), |n| n).into();
                    Ok(())
                }),
            )
        },
        Command {
            keys: &["A"],
            at: Where::Nodes,
            words: "everything pick",
            inputs: vec![shown()],
            long: true,
            ..plain(
                "select_all_nodes",
                "All",
                ("Node Select", 0),
                "Pick all nodes at the top, or in the group that is open",
                change(|e, a| {
                    e.state.nodes = on_canvas(e, a).into();
                    Ok(())
                }),
            )
        },
        Command {
            keys: &["Alt+A"],
            at: Where::Nodes,
            words: "nothing deselect",
            ..plain(
                "select_no_nodes",
                "None",
                ("Node Select", 0),
                "Pick no node",
                change(|e, _| {
                    e.state.nodes = [].into();
                    Ok(())
                }),
            )
        },
        Command {
            keys: &["Ctrl+I"],
            at: Where::Nodes,
            words: "invert other",
            inputs: vec![shown()],
            long: true,
            ..plain(
                "invert_nodes",
                "Invert",
                ("Node Select", 0),
                "Pick the nodes that are not picked",
                change(|e, a| {
                    let old: HashSet<Name> = e.state.nodes.iter().cloned().collect();
                    e.state.nodes = on_canvas(e, a).into_iter().filter(|n| !old.contains(n)).collect();
                    Ok(())
                }),
            )
        },
        Command {
            keys: &["L"],
            at: Where::Nodes,
            words: "upstream before inputs",
            refuses: NODES_PICKED,
            long: true,
            ..plain(
                "select_upstream",
                "What Goes Into It",
                ("Node Select", 1),
                "Pick also all that the picked nodes are made from",
                change(|e, _| linked(e, true)),
            )
        },
        Command {
            keys: &["Shift+L"],
            at: Where::Nodes,
            words: "downstream after outputs",
            refuses: NODES_PICKED,
            long: true,
            ..plain(
                "select_downstream",
                "What Comes of It",
                ("Node Select", 1),
                "Pick also all that is made from the picked nodes",
                change(|e, _| linked(e, false)),
            )
        },
        Command {
            keys: &["Shift+G"],
            at: Where::Nodes,
            words: "similar same kind",
            refuses: NODES_PICKED,
            long: true,
            ..plain(
                "select_same_nodes",
                "Same Type",
                ("Node Select", 1),
                "Pick all nodes of the type of the one picked last",
                change(|e, _| {
                    let scene = &e.state.scene;
                    let Some(last) = e.state.nodes.last().and_then(|n| scene.nodes().get(n)) else {
                        bail!("What was picked last is no node");
                    };
                    let group = e.state.nodes.last().and_then(|n| scene.group_of(n));
                    let same = |(id, n): &(&Name, &std::sync::Arc<orrastra_scene::Node>)| {
                        n.kind == last.kind && scene.group_of(id) == group
                    };
                    let all: Vec<Name> = scene.nodes().iter().filter(same).map(|(id, _)| id.clone()).collect();
                    e.state.nodes = super::select::picked(&e.state.nodes, &all, "more", |n| n).into();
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
                ("Node", 6),
                "Move what is picked in the node editor. A frame takes along what is in it",
                change(|e, a| {
                    let by = a.three("by");
                    for id in with_frames(e, &a.nodes(&e.state)?) {
                        e.shift(&id, [by[0], by[1]])?;
                    }
                    Ok(())
                }),
            )
        },
        Command {
            words: "line up distribute straighten tidy",
            inputs: vec![
                nodes(),
                one_of(
                    "where",
                    "Where",
                    "Where they line up, or are spaced evenly",
                    &[
                        "left",
                        "center",
                        "right",
                        "top",
                        "middle",
                        "bottom",
                        "space across",
                        "space down",
                    ],
                ),
            ],
            refuses: NODES_PICKED,
            ..plain(
                "align_nodes",
                "Line Up...",
                ("Node", 6),
                "Line up the picked cards, or space them evenly",
                change(align),
            )
        },
        Command {
            keys: &["Ctrl+L"],
            at: Where::Nodes,
            words: "auto layout tidy clean sort",
            inputs: vec![nodes(), shown()],
            long: true,
            ..plain(
                "arrange_nodes",
                "Arrange",
                ("Node", 6),
                "Lay the picked nodes out from left to right with no card on another; all when none is picked",
                change(arrange),
            )
        },
        Command {
            keys: &["F2"],
            at: Where::Nodes,
            words: "name label title",
            inputs: vec![nodes(), text("label", "Name", "Empty: called by its type again")],
            refuses: NODES_PICKED,
            ..plain(
                "rename_nodes",
                "Rename...",
                ("Node", 5),
                "Give nodes, groups or frames a name. Expressions that read from them go on",
                change(|e, a| {
                    let label = a.text("label").trim();
                    let label = if label.is_empty() { Value::Null } else { label.into() };
                    for id in a.nodes(&e.state)? {
                        let name = match item(&e.state.scene, &id) {
                            Some(Item::Frame) => "title",
                            Some(Item::Note) => "text",
                            Some(Item::Group) if label == Value::Null => bail!("A group needs a name"),
                            _ => "label",
                        };
                        e.note_down(&id, name, label.clone())?;
                    }
                    Ok(())
                }),
            )
        },
        Command {
            words: "colour tint",
            inputs: vec![
                nodes(),
                one_of("color", "Color", "None: the color of its family", &COLORS),
            ],
            refuses: NODES_PICKED,
            ..plain(
                "color_nodes",
                "Color...",
                ("Node", 5),
                "Give nodes, groups, frames or notes a color",
                change(|e, a| {
                    let color = a.text("color");
                    for id in a.nodes(&e.state)? {
                        let what = item(&e.state.scene, &id);
                        let name = if matches!(what, Some(Item::Frame | Item::Note)) {
                            "colour"
                        } else {
                            "color"
                        };
                        let value = if color == "none" { Value::Null } else { color.into() };
                        e.note_down(&id, name, value)?;
                    }
                    Ok(())
                }),
            )
        },
        Command {
            words: "remark text describe",
            inputs: vec![
                nodes(),
                text("comment", "Comment", "Stands above the card. Empty: none"),
            ],
            refuses: NODES_PICKED,
            ..plain(
                "comment_nodes",
                "Comment...",
                ("Node", 5),
                "Write a comment that stands above a node's card",
                change(|e, a| {
                    let text = a.text("comment");
                    let text = if text.is_empty() { Value::Null } else { text.into() };
                    a.nodes(&e.state)?
                        .iter()
                        .try_for_each(|id| e.note_down(id, "comment", text.clone()))
                }),
            )
        },
        Command {
            words: "wide size resize",
            inputs: vec![
                nodes(),
                number("width", "Width", "", f64::from(CARD_WIDTH)),
                switch("left", "On the Left", "Their right edges stay where they are"),
            ],
            refuses: NODES_PICKED,
            ..plain(
                "widen_nodes",
                "Width...",
                ("Node", 5),
                "Make cards wider, to read long names and values",
                change(|e, a| {
                    let width = a.0.get("width").and_then(Value::number).unwrap_or_default();
                    let width = width.clamp(CARD_WIDTHS[0].into(), CARD_WIDTHS[1].into()).round();
                    for id in a.nodes(&e.state)? {
                        if a.is("left") {
                            let old = size(e, &id)[0];
                            e.shift(&id, [old - width / f64::from(SPREAD[0]), 0.0])?;
                        }
                        e.note_down(&id, "width", width.into())?;
                    }
                    Ok(())
                }),
            )
        },
        look(
            "fold_nodes",
            "Fold",
            "Show only the title of a card, or all of it again",
            &["H"],
            "collapse hide minimize",
            |e, a| turn(e, a, "folded"),
        ),
        look(
            "hide_sockets",
            "Hide Unused Sockets",
            "Leave out the inputs and outputs without a wire, or show them again",
            &["Ctrl+H"],
            "toggle unused",
            |e, a| turn(e, a, "hides"),
        ),
        look(
            "show_all_settings",
            "Show All Settings",
            "Show also the settings that are folded away on the card, or fold them again",
            &["Shift+H"],
            "more expand",
            |e, a| turn(e, a, "open"),
        ),
        look(
            "show_pictures",
            "Picture on the Card",
            "Show a small picture of what a node makes on its card, or take it away",
            &["Ctrl+Shift+P"],
            "preview thumbnail",
            |e, a| turn(e, a, "picture"),
        ),
        Command {
            keys: &["Ctrl+J"],
            at: Where::Nodes,
            words: "box around join organize",
            inputs: vec![nodes(), maybe(text("title", "Title", "")), new()],
            refuses: NODES_PICKED,
            ..plain(
                "frame_nodes",
                "Frame Around Them",
                ("Node", 7),
                "Put a frame around the picked nodes. It has a name and a color, and moves them together",
                change(|e, a| {
                    let nodes = graph::nodes_of(&e.state.scene, &a.nodes(&e.state)?);
                    ensure!(!nodes.is_empty(), "Pick the nodes that go into the frame");
                    let id = e.id()?;
                    let around = graph::group_of(&e.state.scene, &nodes[0]);
                    out_of_frames(e, &nodes);
                    let mut frame = map([
                        ("id", Value::Text(id.clone())),
                        ("title", a.text("title").into()),
                        ("nodes", graph::list_of(nodes)),
                        ("colour", "geometry".into()),
                    ]);
                    frame.put(GROUP, around.map_or(Value::Null, Value::Text));
                    e.list(FRAMES, |all| all.push(Value::Map(frame)));
                    e.state.nodes = [id].into();
                    Ok(())
                }),
            )
        },
        Command {
            words: "box add join",
            inputs: vec![
                nodes(),
                maybe(text("frame", "Frame", "Its id; none takes them out of theirs")),
                three("by", "By", "How far they go", 100.0),
            ],
            refuses: NODES_PICKED,
            ..plain(
                "put_in_frame",
                "Put into a Frame...",
                ("Node", 7),
                "Put nodes into a frame, or out of the one they are in",
                change(|e, a| {
                    let picked = a.nodes(&e.state)?;
                    let frame = a.text("frame");
                    let picked: Vec<Name> = picked.into_iter().filter(|p| **p != *frame).collect();
                    let nodes = graph::nodes_of(&e.state.scene, &picked);
                    out_of_frames(e, &nodes);
                    let [x, y, _] = a.three("by");
                    picked.iter().try_for_each(|id| e.shift(id, [x, y]))?;
                    if frame.is_empty() {
                        return Ok(());
                    }
                    e.entry(FRAMES, frame, |f| {
                        let all = names(f, "nodes").into_iter().chain(nodes);
                        f.set("nodes", graph::list_of(all));
                    })
                }),
            )
        },
        Command {
            keys: &["Alt+P"],
            at: Where::Nodes,
            words: "box remove leave",
            inputs: vec![nodes()],
            refuses: NODES_PICKED,
            ..plain(
                "leave_frame",
                "Take out of the Frame",
                ("Node", 7),
                "Take the picked nodes out of the frame they are in. They stay where they are",
                change(|e, a| {
                    let nodes = graph::nodes_of(&e.state.scene, &a.nodes(&e.state)?);
                    out_of_frames(e, &nodes);
                    Ok(())
                }),
            )
        },
        Command {
            words: "box size resize shrink fit",
            inputs: vec![
                text("frame", "Frame", "Its id"),
                maybe(text(
                    "rect",
                    "Place",
                    "[left, top, width, height]; as big as what is in it when left out",
                )),
            ],
            ..plain(
                "size_frame",
                "Size a Frame...",
                ("Node", 7),
                "Make a frame bigger than what is in it, or fit it again",
                change(|e, a| {
                    let rect = a.0.get("rect").and_then(Value::numbers::<4>);
                    e.entry(FRAMES, a.text("frame"), |f| {
                        f.put("rect", rect.map_or(Value::Null, Value::from));
                        f.put("sized", rect.map_or(Value::Null, |_| true.into()));
                    })
                }),
            )
        },
        Command {
            words: "sticky text write",
            inputs: vec![
                text("text", "Text", ""),
                maybe(text("rect", "Place", "[left, top, width, height]")),
                one_of("color", "Color", "", &PAPERS),
                shown(),
                new(),
            ],
            ..plain(
                "add_note",
                "Note...",
                ("Add", 9),
                "Put a note on the canvas of the node editor",
                change(|e, a| {
                    let id = e.id()?;
                    let beside = e.state.nodes.last().map(|n| e.place(n)).unwrap_or_default();
                    let usual = [beside[0], beside[1] - 26.0, 110.0, 22.0];
                    let rect = a.0.get("rect").and_then(Value::numbers::<4>).unwrap_or(usual);
                    let mut note = map([
                        ("id", Value::Text(id.clone())),
                        ("text", a.text("text").into()),
                        ("rect", rect.into()),
                        ("colour", a.text("color").into()),
                    ]);
                    note.put(GROUP, open_group(e, a).map_or(Value::Null, Value::Text));
                    e.list(NOTES, |all| all.push(Value::Map(note)));
                    e.state.nodes = [id].into();
                    Ok(())
                }),
            )
        },
        Command {
            words: "sticky text size edit",
            inputs: vec![
                text("note", "Note", "Its id"),
                maybe(text("text", "Text", "")),
                maybe(text("rect", "Place", "[left, top, width, height]")),
            ],
            ..plain(
                "set_sticky_note",
                "Change a Note...",
                ("Node", 7),
                "Write something else on a note, or give it another size",
                change(|e, a| {
                    let (text, rect) = (a.0.get("text"), a.0.get("rect").and_then(Value::numbers::<4>));
                    e.entry(NOTES, a.text("note"), |n| {
                        text.and_then(Value::text)
                            .into_iter()
                            .for_each(|t| n.set("text", t.into()));
                        rect.into_iter().for_each(|r| n.set("rect", r.into()));
                    })
                }),
            )
        },
        Command {
            words: "mark place remember",
            inputs: vec![
                text("name", "Name", ""),
                text("at", "Place", "The middle of what is seen: [x, y]"),
                number("zoom", "Zoom", "", 1.0),
                shown(),
            ],
            ..plain(
                "bookmark_nodes",
                "Bookmark...",
                ("Node", 8),
                "Remember a place on the canvas by a name. No place: forget it",
                change(|e, a| {
                    let name = a.text("name").trim();
                    ensure!(!name.is_empty(), "A bookmark needs a name");
                    let mut mark = map([("id", name.into())]);
                    let at = a.0.get("at").and_then(Value::numbers::<2>);
                    mark.put("at", at.map_or(Value::Null, Value::from));
                    mark.put("zoom", a.0.get("zoom").cloned().unwrap_or(Value::Null));
                    mark.put(GROUP, open_group(e, a).map_or(Value::Null, Value::Text));
                    e.drop_entry("bookmarks", name);
                    if at.is_some() {
                        e.list("bookmarks", |all| all.push(Value::Map(mark)));
                    }
                    Ok(())
                }),
            )
        },
    ]
}

/// The group that is meant: the one whose canvas is shown.
pub(super) fn shown() -> Setting {
    maybe(text("group", "Group", "The top of the scene when left out"))
}

pub(super) fn open_group(edit: &Edit, args: &Args) -> Option<Name> {
    let group = args.text("group");
    edit.state.scene.group(group).map(|_| group.into())
}

/// The nodes and groups on a canvas.
fn on_canvas(edit: &Edit, args: &Args) -> Vec<Name> {
    let (scene, group) = (&edit.state.scene, open_group(edit, args));
    let groups = scene
        .groups()
        .map(|(id, _)| id)
        .filter(|id| scene.group_of(id) == group.as_ref());
    match &group {
        Some(group) => scene.nodes_of(group).chain(groups).cloned().collect(),
        None => {
            let nodes = scene
                .nodes()
                .iter()
                .map(|(id, _)| id)
                .filter(|id| scene.group_of(id).is_none());
            nodes.chain(groups).cloned().collect()
        }
    }
}

fn turn(edit: &mut Edit, args: &Args, what: &str) -> Result<()> {
    let picked = args.nodes(&edit.state)?;
    let scene = &edit.state.scene;
    let is = |id: &Name| {
        let all = match item(scene, id) {
            Some(Item::Node) => scene.nodes().get(id).map(|n| n.all()),
            Some(Item::Group) => scene.group(id),
            Some(Item::Frame) => entry(scene, FRAMES, id),
            _ => None,
        };
        all.and_then(|all| all.get(what)) == Some(&Value::Bool(true))
    };
    let on = !picked.iter().all(is);
    for id in picked {
        if what == "folded" || item(&edit.state.scene, &id) == Some(Item::Node) {
            edit.note_down(&id, what, if on { true.into() } else { Value::Null })?;
        }
    }
    Ok(())
}

fn linked(edit: &mut Edit, before: bool) -> Result<()> {
    let scene = &edit.state.scene;
    let mut next = graph::nodes_of(scene, &edit.state.nodes);
    let shown = edit.state.nodes.last().and_then(|n| graph::group_of(scene, n));
    let mut seen: HashSet<Name> = next.iter().cloned().collect();
    let mut found = vec![];
    while let Some(id) = next.pop() {
        let ends: Vec<&Name> = if before {
            scene.wires_in(&id).map(|w| &w.from).collect()
        } else {
            scene.wires_out(&id).map(|w| &w.to).collect()
        };
        for end in ends {
            if seen.insert(end.clone()) {
                next.push(end.clone());
                found.extend(scene.stands_for(end, shown.as_ref()).cloned());
            }
        }
    }
    let mut each = HashSet::new();
    found.retain(|n| each.insert(n.clone()));
    let picked = edit.state.nodes.to_vec();
    let last = picked.last().cloned();
    let all = found.into_iter().filter(|n| !picked.contains(n)).chain(picked.clone());
    // what was picked last stays the last
    let all: Vec<Name> = all.filter(|n| Some(n) != last.as_ref()).chain(last.clone()).collect();
    edit.state.nodes = all.into();
    Ok(())
}

fn out_of_frames(edit: &mut Edit, nodes: &[Name]) {
    let nodes: HashSet<&Name> = nodes.iter().collect();
    edit.list(FRAMES, |all| {
        for frame in all {
            let Value::Map(frame) = frame else { continue };
            let old = names(frame, "nodes");
            if old.iter().any(|n| nodes.contains(n)) {
                frame.set("nodes", graph::list_of(old.into_iter().filter(|n| !nodes.contains(n))));
            }
        }
    });
}

/// What moves when these are moved: frames take along what is in them.
fn with_frames(edit: &Edit, picked: &[Name]) -> Vec<Name> {
    let scene = &edit.state.scene;
    let mut seen = HashSet::new();
    let all = picked.iter().flat_map(|id| {
        let inside = entry(scene, FRAMES, id).filter(|_| item(scene, id) == Some(Item::Frame));
        let inside = inside.map(|f| names(f, "nodes")).unwrap_or_default();
        inside
            .into_iter()
            .filter(|n| scene.nodes().get(n).is_some())
            .chain([id.clone()])
    });
    all.filter(|id| seen.insert(id.clone())).collect()
}

/// How big a card is, as places are in the file.
fn size(edit: &Edit, id: &Name) -> [f64; 2] {
    let scene = &edit.state.scene;
    let [w, h] = match scene.nodes().get(id) {
        Some(node) => {
            let card = NodeCard::of_node(scene, id, node);
            [card.width, card.height]
        }
        None => [CARD_WIDTH, 160.0],
    };
    [f64::from(w / SPREAD[0]), f64::from(h / SPREAD[1])]
}

fn align(edit: &mut Edit, args: &Args) -> Result<()> {
    let mut picked = args.nodes(&edit.state)?;
    picked.retain(|id| matches!(item(&edit.state.scene, id), Some(Item::Node | Item::Group)));
    ensure!(picked.len() > 1, "Pick two or more nodes first");
    let to = args.text("where");
    let axis = usize::from(!["left", "center", "right", "space across"].contains(&to));
    let mut all: Vec<(Name, f64, f64)> = picked
        .into_iter()
        .map(|id| {
            let (at, size) = (edit.place(&id)[axis], size(edit, &id)[axis]);
            (id, at, size)
        })
        .collect();
    let low = all.iter().map(|a| a.1).fold(f64::MAX, f64::min);
    let high = all.iter().map(|a| a.1 + a.2).fold(f64::MIN, f64::max);
    let target: Vec<f64> = match to {
        "left" | "top" => all.iter().map(|_| low).collect(),
        "right" | "bottom" => all.iter().map(|a| high - a.2).collect(),
        "center" | "middle" => all.iter().map(|a| (low + high - a.2) / 2.0).collect(),
        _ => {
            all.sort_by(|a, b| a.1.total_cmp(&b.1));
            let least = 20.0 / f64::from(SPREAD[axis]);
            let room = high - low - all.iter().map(|a| a.2).sum::<f64>();
            let room = (room / (all.len() - 1) as f64).max(least);
            let mut next = low;
            let place = |a: &(Name, f64, f64)| {
                let at = next;
                next += a.2 + room;
                at
            };
            all.iter().map(place).collect()
        }
    };
    for ((id, at, _), to) in all.into_iter().zip(target) {
        let mut by = [0.0; 2];
        by[axis] = (to - at).round();
        edit.shift(&id, by)?;
    }
    Ok(())
}

/// Columns from left to right, each as far from the end as its longest way there; in a column each card is near what it is wired
/// to. The frames follow what is in them.
fn arrange(edit: &mut Edit, args: &Args) -> Result<()> {
    let mut picked = args.nodes(&edit.state)?;
    if picked.len() < 2 {
        picked = on_canvas(edit, args);
    }
    let scene = &edit.state.scene;
    let whole: Vec<Name> = picked
        .iter()
        .flat_map(|id| match item(scene, id) {
            Some(Item::Frame) => entry(scene, FRAMES, id).map_or(vec![], |f| names(f, "nodes")),
            Some(Item::Note) | None => vec![],
            _ => vec![id.clone()],
        })
        .collect();
    let index: HashMap<&Name, usize> = whole.iter().enumerate().map(|(i, id)| (id, i)).collect();
    let shown = whole.first().and_then(|id| graph::group_of(scene, id));
    let mut after: Vec<Vec<usize>> = vec![vec![]; whole.len()];
    for (i, id) in whole.iter().enumerate() {
        for node in graph::nodes_of(scene, std::slice::from_ref(id)) {
            for wire in scene.wires_out(&node) {
                let to = scene.stands_for(&wire.to, shown.as_ref()).and_then(|to| index.get(to));
                after[i].extend(to.filter(|to| **to != i));
            }
        }
    }
    // the last ones first, so that all that comes after a card has its column
    let mut order = vec![];
    let mut state = vec![0u8; whole.len()];
    for start in 0..whole.len() {
        let mut stack = vec![(start, 0)];
        while let Some((at, next)) = stack.pop() {
            if next == 0 && std::mem::replace(&mut state[at], 1) != 0 {
                continue;
            }
            match after[at].get(next) {
                Some(to) => {
                    stack.push((at, next + 1));
                    if state[*to] == 0 {
                        stack.push((*to, 0));
                    }
                }
                None => order.push(at),
            }
        }
    }
    let mut column = vec![0; whole.len()];
    let mut columns: Vec<Vec<usize>> = vec![];
    for at in &order {
        column[*at] = after[*at].iter().map(|to| column[*to] + 1).max().unwrap_or(0);
        if columns.len() <= column[*at] {
            columns.resize(column[*at] + 1, vec![]);
        }
        columns[column[*at]].push(*at);
    }
    let sizes: Vec<[f64; 2]> = whole.iter().map(|id| size(edit, id)).collect();
    let old: Vec<[f64; 2]> = whole.iter().map(|id| edit.place(id)).collect();
    let low = |axis: usize| old.iter().map(|p| p[axis]).fold(f64::MAX, f64::min);
    let (left, top) = (low(0), low(1));
    let (gap, room) = (80.0 / f64::from(SPREAD[0]), 30.0 / f64::from(SPREAD[1]));
    let mut to = vec![[0.0; 2]; whole.len()];
    let mut x = 0.0;
    for all in &mut columns {
        // each beside the middle of what it goes to
        let wish = |i: usize, to: &Vec<[f64; 2]>| match after[i].len() {
            0 => old[i][1] - top,
            n => after[i].iter().map(|a| to[*a][1]).sum::<f64>() / n as f64,
        };
        all.sort_by(|a, b| {
            wish(*a, &to)
                .total_cmp(&wish(*b, &to))
                .then(old[*a][1].total_cmp(&old[*b][1]))
        });
        let wide = all.iter().map(|i| sizes[*i][0]).fold(STEP - gap, f64::max);
        x -= wide + gap;
        let mut free = f64::MIN;
        for i in all.iter() {
            let y = wish(*i, &to).max(free);
            to[*i] = [x, y];
            free = y + sizes[*i][1] + room;
        }
    }
    let up = to.iter().map(|p| p[1]).fold(f64::MAX, f64::min);
    for (i, id) in whole.iter().enumerate() {
        let new = [to[i][0] - x + left, to[i][1] - up + top];
        edit.shift(id, [(new[0] - old[i][0]).round(), (new[1] - old[i][1]).round()])?;
    }
    Ok(())
}
