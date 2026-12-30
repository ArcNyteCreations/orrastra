// SPDX-License-Identifier: GPL-3.0-or-later
//! What the panels show of the whole scene, worked out beside the window for each version. Only what is new since the last one
//! is looked at closely.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use orrastra_scene::{Map, Name, Node, Value, kind};

use crate::{Job, State};

pub const CARD_WIDTH: f32 = 190.0;
/// The height of a line on a card.
pub const LINE: f32 = 20.0;
/// Scene files keep places for the small boxes of the old app's first editor; cards stand this much further apart.
pub const SPREAD: [f32; 2] = [2.0, 3.7];
const SHOWN: usize = 3; // settings on a card

#[derive(Clone, Default)]
pub struct Reading {
    pub version: u64,
    /// The object list, as far as the query lets it through.
    pub rows: Arc<[Row]>,
    /// How many there are without the query.
    pub objects: usize,
    /// Every node, in the order of the file.
    pub cards: Arc<[Arc<NodeCard>]>,
    /// Where in `cards` a node is.
    pub places: Arc<HashMap<Name, u32>>,
    /// Card, output, card, input.
    pub wires: Arc<[[u32; 4]]>,
}

/// One line of the object list.
#[derive(Clone, Debug)]
pub struct Row {
    pub kind: RowKind,
    /// Its id; for a light its name.
    pub name: Name,
    pub label: Name,
    pub view: bool,
    pub render: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Object,
    /// An object without a shape.
    Empty,
    Light,
}

/// How a node looks in the editor: its card. Not the graphics card, which is `orrastra_gpu::Card`.
#[derive(Debug)]
pub struct NodeCard {
    pub name: Name,
    pub title: Name,
    pub group: Name,
    pub at: [f32; 2],
    pub inputs: Vec<Name>,
    pub outputs: Vec<Name>,
    /// Its first settings and their values, as text.
    pub settings: Vec<(Name, String)>,
    node: Arc<Node>,
}

impl NodeCard {
    /// The title, a line for each plug, and one for each setting.
    pub fn height(&self) -> f32 {
        LINE * (1 + self.inputs.len().max(self.outputs.len()) + self.settings.len()) as f32 + 12.0
    }

    /// The middle of a plug, from the card's corner.
    pub fn plug(&self, output: bool, place: u32) -> [f32; 2] {
        [if output { CARD_WIDTH } else { 0.0 }, LINE * (place as f32 + 1.5) + 4.0]
    }

    fn new(name: &Name, node: &Arc<Node>) -> NodeCard {
        let kind = kind(&node.kind);
        let names = |all: Option<&Vec<orrastra_scene::Socket>>| {
            all.map_or(vec![], |all| all.iter().map(|s| s.id.clone()).collect())
        };
        let settings = kind.iter().flat_map(|k| &k.settings).take(SHOWN);
        let at = node.at();
        NodeCard {
            name: name.clone(),
            title: kind.map_or(node.kind.clone(), |k| k.name.clone()),
            group: kind.map_or("".into(), |k| k.group.clone()),
            at: std::array::from_fn(|i| at[i] as f32 * SPREAD[i]),
            inputs: names(kind.map(|k| &k.inputs)),
            outputs: names(kind.map(|k| &k.outputs)),
            settings: settings
                .map(|s| {
                    (
                        s.name.clone(),
                        short(node.setting(&s.id).unwrap_or(&s.default), &s.unit),
                    )
                })
                .collect(),
            node: node.clone(),
        }
    }
}

/// A value in few letters.
pub(crate) fn short(value: &Value, unit: &str) -> String {
    let number = |x: f64| {
        let text = format!("{x:.3}");
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    };
    let text = match value {
        Value::Bool(true) => "on".into(),
        Value::Bool(false) => "off".into(),
        Value::Text(t) => return t.chars().take(24).collect(),
        Value::List(l) => {
            let all: Vec<_> = l.iter().take(4).filter_map(Value::number).map(number).collect();
            all.join("  ")
        }
        Value::Null | Value::Map(_) => return String::new(),
        v => v.number().map_or(String::new(), number),
    };
    if unit.is_empty() {
        text
    } else {
        format!("{text} {unit}")
    }
}

pub(crate) fn read(state: &State, old: &Reading, query: &str, job: &Job) -> Result<Reading> {
    let scene = &state.scene;
    let mut new = Reading {
        version: state.version,
        objects: scene.objects().len(),
        ..old.clone()
    };
    // the object list
    let wanted = query.to_lowercase();
    let mut rows = vec![];
    let fits = |row: &Row| wanted.is_empty() || row.label.to_lowercase().contains(&wanted);
    let mut add = |row: Row| {
        if fits(&row) {
            rows.push(row);
        }
    };
    for (i, (id, object)) in scene.objects().iter().enumerate() {
        if i % 4096 == 0 {
            job.check()?;
        }
        add(Row {
            kind: if object.node().is_some() {
                RowKind::Object
            } else {
                RowKind::Empty
            },
            name: id.clone(),
            label: scene.label(id).clone(),
            view: object.is("view"),
            render: object.is("render"),
        });
    }
    job.check()?;
    rows.sort_by_cached_key(|r| natural(&r.label));
    let mut add = |row: Row| {
        if fits(&row) {
            rows.push(row);
        }
    };
    let on = |m: &Map, name| m.get(name) != Some(&Value::Bool(false));
    let lights = scene.top("lighting").and_then(|l| match l {
        Value::Map(l) => l.get("lights")?.list(),
        _ => None,
    });
    for light in lights.unwrap_or_default() {
        let Value::Map(light) = light else { continue };
        let name = light.text("name").cloned().unwrap_or_default();
        add(Row {
            kind: RowKind::Light,
            label: name.clone(),
            name,
            view: on(light, "enabled"),
            render: on(light, "enabled"),
        });
    }
    new.rows = rows.into();
    if old.version == state.version {
        return Ok(new); // only the query is new
    }
    // the cards: those whose node is the same one as before are kept
    let mut cards = Vec::with_capacity(scene.nodes().len());
    let mut same = old.cards.len() == scene.nodes().len();
    for (i, (name, node)) in scene.nodes().in_order().into_iter().enumerate() {
        if i % 4096 == 0 {
            job.check()?;
        }
        let kept = old.cards.get(i).filter(|c| c.name == *name).or_else(|| {
            same = false;
            old.cards.get(*old.places.get(name)? as usize)
        });
        cards.push(match kept.filter(|c| Arc::ptr_eq(&c.node, node)) {
            Some(card) => card.clone(),
            None => Arc::new(NodeCard::new(name, node)),
        });
    }
    if !same {
        new.places = Arc::new(cards.iter().zip(0..).map(|(c, i)| (c.name.clone(), i)).collect());
    }
    new.cards = cards.into();
    job.check()?;
    let place = |all: &[Name], name: &Name| all.iter().position(|n| n == name).unwrap_or(0) as u32;
    let wires = scene.wires().filter_map(|w| {
        let (from, to) = (*new.places.get(&w.from)?, *new.places.get(&w.to)?);
        let (a, b) = (&new.cards[from as usize], &new.cards[to as usize]);
        Some([from, place(&a.outputs, &w.out), to, place(&b.inputs, &w.into)])
    });
    new.wires = wires.collect();
    Ok(new)
}

/// Sorts `bolt2` before `bolt10`, and `Leg` beside `leg`.
fn natural(name: &str) -> Vec<(u64, String)> {
    let mut all = vec![];
    let mut rest = name;
    while !rest.is_empty() {
        let words = rest.find(|c: char| c.is_ascii_digit()).unwrap_or(rest.len());
        let digits = rest[words..]
            .find(|c: char| !c.is_ascii_digit())
            .map_or(rest.len(), |n| words + n);
        let number = rest[words..digits].parse().unwrap_or(u64::MAX);
        all.push((0, rest[..words].to_lowercase()));
        all.push((number, String::new()));
        rest = &rest[digits..];
    }
    all.push((0, name.to_owned())); // so the order is always the same
    all
}
