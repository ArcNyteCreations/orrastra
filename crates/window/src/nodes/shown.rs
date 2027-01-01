// SPDX-License-Identifier: GPL-3.0-or-later
//! Which nodes the objects show: a tag over the card with the name of the object, and one that says so over a last node that
//! nothing shows yet.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use orrastra_core::{CardKind, NodeCard};
use orrastra_scene::{Name, Scene};
use orrastra_ui::accesskit::{Action, Role};
use orrastra_ui::{Face, Id, Ui, rect, theme as t};

use super::sheet::place;
use crate::{Inside, names};

const HIGH: f32 = 18.0;
/// So many nodes before one are looked at for what an object shows.
const BEFORE: usize = 64;
/// So many nodes of a group.
const MOST: usize = 2_000;

/// What the tag of a card says.
#[derive(Clone)]
pub enum Tag {
    /// These objects show it.
    Shown(Arc<[Name]>),
    /// Nothing does, though these show a node before it.
    NotYet(Arc<[Name]>),
}

/// The tags of the cards that were on screen, for one version of the scene.
#[derive(Default)]
pub struct Tags {
    version: u64,
    all: HashMap<Name, Option<Tag>>,
    /// The groups that are in a group themselves, for each. Found when the first card of a group asks.
    inside: Option<Inner>,
}

type Inner = HashMap<Name, Vec<Name>>;

/// In one go through the groups: asking the scene for each card goes through all of them again.
fn inner(scene: &Scene) -> Inner {
    let mut all = Inner::new();
    for (id, _) in scene.groups() {
        if let Some(around) = scene.group_of(id) {
            all.entry(around.clone()).or_default().push(id.clone());
        }
    }
    all
}

fn tag_of(scene: &Scene, card: &NodeCard, inside: &mut Option<Inner>) -> Option<Tag> {
    let shown = |node: &Name| {
        let all: BTreeSet<&Name> = scene.objects_of(node).chain(scene.painted_by(node)).collect();
        all.into_iter().cloned().collect::<Vec<_>>()
    };
    let own = match card.kind {
        CardKind::Node => shown(&card.id),
        CardKind::Group | CardKind::Frame => {
            let inside = inside.get_or_insert_with(|| inner(scene));
            let (mut groups, mut at) = (vec![&card.id], 0);
            while let Some(group) = groups.get(at) {
                // a broken file may go round in a circle
                let more = inside.get(*group).into_iter().flatten();
                let new: Vec<_> = more.filter(|g| !groups.contains(g)).collect();
                groups.extend(new);
                at += 1;
            }
            let nodes = groups.into_iter().flat_map(|g| scene.nodes_of(g));
            let all: BTreeSet<Name> = nodes.take(MOST).flat_map(shown).collect();
            all.into_iter().collect()
        }
        CardKind::Inputs | CardKind::Outputs => return None,
    };
    if !own.is_empty() {
        return Some(Tag::Shown(own.into()));
    }
    // the end of a chain that an object shows a part of
    let is_last = card.kind == CardKind::Node && scene.wires_out(&card.id).next().is_none();
    let first = card.outputs.first().filter(|_| is_last)?;
    if !matches!(&*first.carries, "geometry" | "field" | "objects" | "layers") {
        return None;
    }
    let (mut next, mut seen) = (vec![card.id.clone()], HashSet::new());
    while let Some(at) = next.pop() {
        if seen.len() == BEFORE || !seen.insert(at.clone()) {
            continue;
        }
        let there = shown(&at);
        if !there.is_empty() {
            return Some(Tag::NotYet(there.into()));
        }
        next.extend(scene.wires_in(&at).filter(|w| !w.muted()).map(|w| w.from.clone()));
    }
    None
}

impl Inside {
    /// Drawn over the cards for each picture, as a click on one has to be seen. Before the canvas gets the mouse.
    pub(super) fn tags(&mut self, ui: &mut Ui, id: Id, cards: &[Arc<NodeCard>], words: bool) {
        let mut tags = std::mem::take(&mut self.nodes.tags);
        if tags.version != self.now.version {
            tags = Tags {
                version: self.now.version,
                ..Tags::default()
            };
        }
        for card in cards {
            let scene = &self.now.scene;
            let (all, inside) = (&mut tags.all, &mut tags.inside);
            let tag = all
                .entry(card.id.clone())
                .or_insert_with(|| tag_of(scene, card, inside));
            let Some(tag) = tag else { continue };
            let (Tag::Shown(objects) | Tag::NotYet(objects)) = &*tag;
            let label = scene.label(&objects[0]);
            let label = match objects.len() {
                1 => label.to_string(),
                many => format!("{label} and {} more", many - 1),
            };
            let r = place(card);
            let shown = matches!(tag, Tag::Shown(_));
            let text = if shown { &label } else { "Not shown yet" };
            let wide = if words {
                (ui.width(text, Face::Plain, 11.0) + 28.0).min(r.w)
            } else {
                40.0
            };
            // left of where the eye of the preview is
            let tab = rect(r.right() - wide - 26.0, r.y - HIGH - 3.0, wide, HIGH);
            let me = id.and(("tag", &*card.id));
            let touch = ui.touch(me, tab);
            let (ground, edge, color) = match (shown, touch.hover) {
                (true, _) => (t::LATCH, t::AMBER, t::TEXT),
                (false, true) => (t::BUTTON_HOVER, t::WARNING, t::TEXT),
                (false, false) => (t::PANEL, t::WARNING, t::WARNING),
            };
            ui.framed(tab, ground, edge, t::RADIUS);
            let mut line = tab.shrink(5.0, 0.0);
            let icon = if shown { "outliner_ob_mesh" } else { "hide_on" };
            ui.icon(line.left(14.0), icon, 13.0, color);
            line.left(4.0);
            if words {
                ui.label(line, text, Face::Plain, 11.0, color);
            }
            if shown {
                let help = format!("Shown by {label}\nThis node is what the object shows, also in renders");
                ui.tip(me, tab, touch.hover, &help);
                ui.say(
                    me,
                    Role::Label,
                    &format!("{} is shown by {label}", card.title),
                    tab,
                    |_| {},
                );
                continue;
            }
            let help = format!("Not shown yet\n{label} shows a node before this one. Click to have it show this one");
            ui.tip(me, tab, touch.hover, &help);
            ui.say(me, Role::Button, &format!("Show {} on {label}", card.title), tab, |n| {
                n.add_action(Action::Click);
            });
            if touch.clicked {
                self.desk.run(
                    "show_node",
                    [
                        ("object", names(objects)),
                        ("node", names(std::slice::from_ref(&card.id))),
                    ],
                );
            }
        }
        self.nodes.tags = tags;
    }
}
