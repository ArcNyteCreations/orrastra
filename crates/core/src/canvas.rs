// SPDX-License-Identifier: GPL-3.0-or-later
//! What the node editor shows of the top of a scene or of one group: cards, wires, frames and notes, with their places and
//! sizes. Worked out beside the window for each version; what is still the same is taken from the last one.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use anyhow::Result;
use orrastra_scene::{GROUP, Kind, Map, Name, Node, Scene, Setting, Socket, Value, Wire};

use crate::Job;

/// How wide a card is that nobody made wider.
pub const CARD_WIDTH: f32 = 260.0;
pub const CARD_WIDTHS: [f32; 2] = [140.0, 700.0];
/// The height of a line with words on a card, of one with a setting, and of its title.
pub const LINE: f32 = 20.0;
pub const ROW: f32 = 28.0;
pub const TITLE: f32 = 24.0;
/// Scene files keep places for the small boxes of the old app's first editor; cards stand this much further apart.
pub const SPREAD: [f32; 2] = [2.4, 6.5];
/// So many lines of settings are on a card; the others are folded away under them.
const SHOWN: usize = 8;
const FRAME_ROOM: f32 = 24.0; // around the cards in a frame
const NOTE: [f32; 2] = [220.0, 120.0];
const CELL: f32 = 1024.0; // of the grid that finds what is near

/// Everything on the node editor's canvas.
#[derive(Clone, Default)]
pub struct Canvas {
    pub version: u64,
    /// The version since which it looks the same from far away, where cards are only boxes in their colors.
    pub same_since: u64,
    /// The group that is open. None is the top of the scene.
    pub group: Option<Name>,
    /// The groups around it, the outermost first and itself last: their ids and names.
    pub path: Vec<(Name, String)>,
    pub cards: Arc<[Arc<NodeCard>]>,
    /// Where in `cards` a node is, or what stands for it.
    pub places: Arc<HashMap<Name, u32>>,
    pub wires: Arc<[CardWire]>,
    pub frames: Vec<NodeFrame>,
    pub notes: Vec<CanvasNote>,
    near: Grid,
    /// What it was made of. None before the first.
    scene: Option<Scene>,
}

/// What a card stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardKind {
    Node,
    /// A group, which opens.
    Group,
    /// The wires that come into the open group, or leave it.
    Inputs,
    Outputs,
    /// A folded frame.
    Frame,
}

/// How a node looks in the editor: its card. Not the graphics card, which is `orrastra_gpu::Card`.
#[derive(Debug)]
pub struct NodeCard {
    pub kind: CardKind,
    /// Of the node, the group or the frame.
    pub id: Name,
    pub title: String,
    /// What type of node it is, where the title doesn't say it.
    pub of: String,
    /// The family of its type, which gives its color, unless it was given one.
    pub family: Name,
    pub color: Option<Name>,
    pub at: [f32; 2],
    pub width: f32,
    pub height: f32,
    pub folded: bool,
    pub muted: bool,
    pub inputs: Vec<Plug>,
    pub outputs: Vec<Plug>,
    pub rows: Vec<CardRow>,
    /// Settings beyond the first ones, and whether they are shown.
    pub more: usize,
    pub open: bool,
    /// The number that shows it in the view.
    pub number: Option<u8>,
    pub comment: String,
    /// Shows a small picture of what it makes.
    pub picture: bool,
    /// Lines at its bottom for what it made.
    pub facts: usize,
    from: Option<Arc<Node>>,
    wired: u64,
}

/// Where a wire goes into a card or comes out.
#[derive(Clone, Debug, PartialEq)]
pub struct Plug {
    pub label: Name,
    pub carries: Name,
    /// The node it belongs to and its socket. On a node's own card that is the node itself.
    pub node: Name,
    pub socket: Name,
    /// For an input that takes many wires, which of them ends here; one past the last is free.
    pub place: Option<u32>,
    /// What the node was called that was wired in here and is gone.
    pub lost: Option<Name>,
    /// How far down the card its middle is. An input that a setting stands for has no line of its own: it is on that one's.
    pub down: f32,
}

/// One line with a setting on a card.
#[derive(Clone, Debug)]
pub struct CardRow {
    /// Whose setting it is: on the card of a group that of a node inside.
    pub node: Name,
    pub setting: &'static Setting,
    /// Which of its numbers, when each has a line.
    pub part: Option<usize>,
    /// What it is called there, on the card of a group.
    pub label: Option<Name>,
}

pub struct CardWire {
    /// Card and plug at each end.
    pub from: [u32; 2],
    pub to: [u32; 2],
    /// Places it is led over.
    pub dots: Vec<[f32; 2]>,
    pub wire: Arc<Wire>,
}

/// A frame around some nodes.
#[derive(Clone, Debug)]
pub struct NodeFrame {
    pub id: Name,
    pub title: Name,
    pub color: Name,
    /// Left, top, width and height.
    pub area: [f32; 4],
    pub nodes: Vec<Name>,
}

/// Text on the canvas.
#[derive(Clone, Debug)]
pub struct CanvasNote {
    pub id: Name,
    pub text: Name,
    pub color: Name,
    pub area: [f32; 4],
}

impl NodeCard {
    /// The middle of a plug, on the canvas.
    pub fn plug(&self, output: bool, place: u32) -> [f32; 2] {
        let all = if output { &self.outputs } else { &self.inputs };
        let down = all.get(place as usize).map_or(TITLE / 2.0, |p| p.down);
        [self.at[0] + if output { self.width } else { 0.0 }, self.at[1] + down]
    }

    /// Where the first line with a setting is, from the top of the card.
    pub fn rows_at(&self) -> f32 {
        let lines = |all: &[Plug]| all.iter().filter(|p| self.row_of(p).is_none()).count();
        TITLE + 4.0 + LINE * lines(&self.inputs).max(self.outputs.len()) as f32
    }

    /// The setting that counts while nothing is wired into an input.
    fn row_of(&self, plug: &Plug) -> Option<usize> {
        let mut rows = self.rows.iter();
        rows.position(|r| self.kind == CardKind::Node && r.setting.id == plug.socket)
    }

    /// The input on the line of a setting.
    pub fn plug_on(&self, row: &CardRow) -> Option<&Plug> {
        let on = |p: &&Plug| p.socket == row.setting.id && row.part.is_none_or(|p| p == 0);
        self.inputs.iter().find(on).filter(|_| self.kind == CardKind::Node)
    }

    pub fn picture_height(&self) -> f32 {
        (self.width - 16.0) * 0.6
    }

    fn measured(mut self) -> NodeCard {
        if self.folded {
            self.height = TITLE;
            self.inputs
                .iter_mut()
                .chain(&mut self.outputs)
                .for_each(|p| p.down = TITLE / 2.0);
            return self;
        }
        let (top, rows_at) = (TITLE + 4.0 + LINE / 2.0, self.rows_at());
        for (i, plug) in self.outputs.iter_mut().enumerate() {
            plug.down = top + LINE * i as f32;
        }
        let on: Vec<Option<usize>> = self.inputs.iter().map(|p| self.row_of(p)).collect();
        let mut line = 0;
        for (plug, row) in self.inputs.iter_mut().zip(on) {
            plug.down = match row {
                Some(row) => rows_at + ROW * (row as f32 + 0.5),
                None => {
                    line += 1;
                    top + LINE * (line - 1) as f32
                }
            };
        }
        let lines = usize::from(self.more > 0) + self.facts;
        let picture = if self.picture { self.picture_height() + 8.0 } else { 0.0 };
        self.height = rows_at + ROW * self.rows.len() as f32 + LINE * lines as f32 + picture + 6.0;
        self
    }

    fn blank(kind: CardKind, id: &Name, title: String) -> NodeCard {
        NodeCard {
            kind,
            id: id.clone(),
            title,
            of: String::new(),
            family: "".into(),
            color: None,
            at: [0.0; 2],
            width: CARD_WIDTH,
            height: 0.0,
            folded: false,
            muted: false,
            inputs: vec![],
            outputs: vec![],
            rows: vec![],
            more: 0,
            open: false,
            number: None,
            comment: String::new(),
            picture: false,
            facts: 0,
            from: None,
            wired: 0,
        }
    }

    pub fn of_node(scene: &Scene, id: &Name, node: &Arc<Node>) -> NodeCard {
        let kind = scene.kind(node);
        let all = node.all();
        let is = |name: &str| all.get(name) == Some(&Value::Bool(true));
        let title = scene.title(id);
        let of = kind.map_or(&*node.kind, |k| &*k.name);
        let plug = |s: &Socket, place| Plug {
            label: s.id.clone(),
            carries: s.carries.clone(),
            node: id.clone(),
            socket: s.id.clone(),
            place,
            lost: None,
            down: 0.0,
        };
        let hides = is("hides");
        let (mut inputs, mut outputs) = (vec![], vec![]);
        for input in kind.iter().flat_map(|k| &k.inputs) {
            let many = scene.wires_in(id).filter(|w| w.into == input.id).count() as u32;
            if hides && many == 0 {
                continue;
            }
            let all = scene.wires_in(id).filter(|w| w.into == input.id);
            let gone = |w: &Arc<Wire>| scene.nodes().get(&w.from).is_none();
            let lost = all.map(|w| w.lost().filter(|_| gone(w)).cloned()).chain([None]);
            // one that takes many has a free place after the last
            let places = if input.many { many as usize + 1 } else { 1 };
            inputs.extend(lost.take(places).enumerate().map(|(i, lost)| Plug {
                lost,
                ..plug(input, input.many.then_some(i as u32))
            }));
        }
        for output in kind.iter().flat_map(|k| &k.outputs) {
            if !hides || scene.wires_out(id).any(|w| w.out == output.id) {
                outputs.push(plug(output, None));
            }
        }
        let mut rows: Vec<CardRow> = kind.iter().flat_map(|k| rows(id, &k.settings, None)).collect();
        rows.retain(|row| scene.reads(node, &row.setting.id));
        let (open, more) = (is("open"), rows.len().saturating_sub(SHOWN));
        if more > 0 && !open {
            rows.truncate(SHOWN);
        }
        let makes = |what: &[&str]| kind.is_some_and(|k| k.outputs.iter().any(|o| what.contains(&&*o.carries)));
        let width = all
            .get("width")
            .and_then(Value::number)
            .unwrap_or(f64::from(CARD_WIDTH));
        let text = |name: &str| all.text(name).map(|t| t.to_string()).unwrap_or_default();
        NodeCard {
            of: if title == of { String::new() } else { of.to_owned() },
            family: kind.map_or("".into(), |k| k.group.clone()),
            color: all.text("color").cloned(),
            at: on_canvas(node.at()),
            width: (width as f32).clamp(CARD_WIDTHS[0], CARD_WIDTHS[1]),
            folded: is("folded"),
            muted: node.muted(),
            inputs,
            outputs,
            rows,
            more,
            open,
            number: number(scene, id),
            comment: text("comment"),
            picture: is("picture") && makes(&["geometry", "field"]),
            facts: match (makes(&["geometry", "field"]), makes(&["value"])) {
                (true, _) => 2,
                (false, true) => 1,
                _ => 0,
            },
            from: Some(node.clone()),
            wired: wired(scene, id),
            ..NodeCard::blank(CardKind::Node, id, title)
        }
        .measured()
    }
}

/// The number key that shows what a node makes.
fn number(scene: &Scene, id: &Name) -> Option<u8> {
    let Some(Value::Map(all)) = scene.graph("numbers") else {
        return None;
    };
    let (key, _) = all.iter().find(|(_, v)| v.text() == Some(&**id))?;
    key.parse().ok()
}

/// Another number when other wires end at a node or start from it.
fn wired(scene: &Scene, id: &Name) -> u64 {
    let all = scene.wires_in(id).chain(scene.wires_out(id));
    all.fold(0, |sum: u64, w| {
        sum.wrapping_mul(31).wrapping_add(Arc::as_ptr(w) as usize as u64)
    })
}

/// The lines for some settings: one for each, and three numbers beside each other. Other numbers of numbers have a line each.
fn rows<'a>(
    node: &'a Name,
    settings: impl IntoIterator<Item = &'static Setting> + 'a,
    label: Option<&'a Name>,
) -> impl Iterator<Item = CardRow> + 'a {
    let shown = settings.into_iter().filter(|s| !matches!(s.kind, Kind::Made));
    shown.flat_map(move |setting| {
        let parts = match setting.kind {
            Kind::Numbers(_) if setting.wide() != 3 => (0..setting.wide()).map(Some).collect(),
            _ => vec![None],
        };
        parts.into_iter().map(move |part| CardRow {
            node: node.clone(),
            setting,
            part,
            label: label.cloned(),
        })
    })
}

/// From places in the file to places on the canvas.
pub fn on_canvas(at: [f64; 2]) -> [f32; 2] {
    std::array::from_fn(|i| at[i] as f32 * SPREAD[i])
}

/// And back.
pub fn in_file(at: [f32; 2]) -> [f64; 2] {
    std::array::from_fn(|i| f64::from(at[i] / SPREAD[i]))
}

/// The settings of nodes inside that a group shows on its card: node, setting, and what it is called there. Each once, and none
/// of a node that has left the group, though the file may say so: it shows again when the node comes back.
pub fn shown_settings(scene: &Scene, group: &Name) -> Vec<(Name, Name, Option<Name>)> {
    let all = scene
        .group(group)
        .and_then(|g| g.get("params")?.list())
        .unwrap_or_default();
    let mut seen = HashSet::new();
    let read = |one: &Value| {
        let Value::Map(one) = one else { return None };
        let target = one.text("target").filter(|t| seen.insert(Name::clone(t)))?;
        let (node, setting) = target.split_once('.')?;
        let within = scene.groups_around(scene.group_of(node)).contains(&group);
        within.then(|| (node.into(), setting.into(), one.text("label").cloned()))
    };
    all.iter().filter_map(read).collect()
}

/// The items of "boxes" or "notes" that lie on what is shown.
pub(crate) fn items<'a>(scene: &'a Scene, of: &str, group: Option<&'a Name>) -> impl Iterator<Item = &'a Map> {
    let all = scene.graph(of).and_then(Value::list).unwrap_or_default();
    all.iter().filter_map(move |one| match one {
        Value::Map(one) => (one.text(GROUP).filter(|g| scene.group(g).is_some()) == group).then_some(one),
        _ => None,
    })
}

pub(crate) fn names(of: &Map, list: &str) -> Vec<Name> {
    let all = of.get(list).and_then(Value::list).unwrap_or_default();
    all.iter().filter_map(|n| n.text().map(Name::from)).collect()
}

impl Canvas {
    pub fn card(&self, id: &str) -> Option<&Arc<NodeCard>> {
        self.places.get(id).map(|i| &self.cards[*i as usize])
    }

    /// The cards that may touch an area. Looks only near there.
    pub fn cards_in(&self, area: [f32; 4]) -> Vec<&Arc<NodeCard>> {
        let mut all = self.near.cards(area);
        all.retain(|i| {
            let c = &self.cards[*i as usize];
            let [x, y, w, h] = area;
            c.at[0] < x + w && c.at[1] < y + h && c.at[0] + c.width > x && c.at[1] + c.height > y
        });
        all.into_iter().map(|i| &self.cards[i as usize]).collect()
    }

    /// The wires that may cross an area.
    pub fn wires_in(&self, area: [f32; 4]) -> Vec<&CardWire> {
        self.near
            .wires(area)
            .into_iter()
            .map(|i| &self.wires[i as usize])
            .collect()
    }

    /// The points a wire goes through, its ends too.
    pub fn way(&self, wire: &CardWire) -> Vec<[f32; 2]> {
        let end = |[card, plug]: [u32; 2], output| self.cards[card as usize].plug(output, plug);
        let mut way = vec![end(wire.from, true)];
        way.extend(&wire.dots);
        way.push(end(wire.to, false));
        way
    }

    /// A place near `at` where a card of this size lies on no other.
    pub fn free(&self, at: [f32; 2], [w, h]: [f32; 2]) -> [f32; 2] {
        let mut at = at;
        for _ in 0..200 {
            let near = self.cards_in([at[0] - 10.0, at[1] - 10.0, w + 20.0, h + 20.0]);
            match near.iter().map(|c| c.at[1] + c.height + 20.0).reduce(f32::max) {
                Some(under) => at[1] = under,
                None => break,
            }
        }
        at
    }

    /// The canvas for another version of its scene in which only settings of nodes are others, as at each step of a drag. That
    /// needs a look at those nodes alone. None when more is.
    fn with_settings(&self, scene: &Scene, version: u64, group: Option<&Name>) -> Option<Canvas> {
        let was = self.scene.as_ref().filter(|_| self.group.as_ref() == group)?;
        let parts = ["assets", "nets", "boxes", "notes", "numbers"];
        if parts.iter().any(|part| scene.graph(part) != was.graph(part)) {
            return None;
        }
        let (mut cards, mut same_since) = (None, self.same_since);
        for id in scene.differs(was) {
            let (now, old) = (scene.nodes().get(&id)?, was.nodes().get(&id)?);
            let alike = scene.kind(now).map(|k| &*k.id) == was.kind(old).map(|k| &*k.id)
                && now.kind == old.kind
                && now.version() == old.version()
                && now.at() == old.at()
                && now.muted() == old.muted()
                && now.all().text(GROUP) == old.all().text(GROUP)
                && scene.title(&id) == was.title(&id)
                && wired(scene, &id) == wired(was, &id);
            if !alike {
                return None;
            }
            // on the card of a group is nothing of a node inside but what was looked at above
            let Some(place) = self.places.get(&id).map(|i| *i as usize) else {
                continue;
            };
            let card = &self.cards[place];
            if card.kind != CardKind::Node {
                continue;
            }
            let new = NodeCard::of_node(scene, &card.id, now);
            let fits = [new.width, new.height] == [card.width, card.height]
                && new.inputs == card.inputs
                && new.outputs == card.outputs;
            if !fits {
                return None;
            }
            if (&new.color, new.folded) != (&card.color, card.folded) {
                same_since = version;
            }
            cards.get_or_insert_with(|| self.cards.to_vec())[place] = new.into();
        }
        Some(Canvas {
            version,
            same_since,
            cards: cards.map_or_else(|| self.cards.clone(), Arc::from),
            scene: Some(scene.clone()),
            ..self.clone()
        })
    }

    /// Works out the canvas for a version of a scene. `group` that is gone is the top. What this comes to read of another part of
    /// the graph has to be looked at in `with_settings` too.
    pub fn of(scene: &Scene, version: u64, group: Option<&Name>, old: &Canvas, job: &Job) -> Result<Canvas> {
        let group = group
            .and_then(|g| scene.groups().find(|(id, _)| *id == g))
            .map(|(id, _)| id);
        if let Some(new) = old.with_settings(scene, version, group) {
            return Ok(new);
        }
        let path = scene.groups_around(group).into_iter().rev();
        let mut new = Canvas {
            version,
            same_since: version,
            scene: Some(scene.clone()),
            group: group.cloned(),
            path: path.map(|g| (g.clone(), scene.title(g))).collect(),
            ..Canvas::default()
        };
        // what stands for the nodes of each group: its own card, the card of a group around it, or nothing
        let mut stand: HashMap<&Name, &Name> = HashMap::new();
        for (id, _) in scene.groups() {
            let mut line = scene.groups_around(Some(id));
            let end = match group {
                Some(group) => line.iter().position(|g| *g == group),
                None => Some(line.len()),
            };
            line.truncate(end.unwrap_or(0));
            if let Some(last) = line.last() {
                stand.insert(id, last);
            }
        }
        // folded frames stand for the nodes in them
        let mut folded: HashMap<Name, Name> = HashMap::new();
        for frame in items(scene, "boxes", group) {
            if frame.get("folded") == Some(&Value::Bool(true))
                && let Some(id) = frame.text("id")
            {
                folded.extend(names(frame, "nodes").into_iter().map(|n| (n, id.clone())));
            }
        }

        let groups: HashSet<&Name> = scene.groups().map(|(id, _)| id).collect();
        let mut cards: Vec<Arc<NodeCard>> = vec![];
        let mut places: HashMap<Name, u32> = HashMap::with_capacity(scene.nodes().len());
        // nodes whose card is another one's
        let mut others: Vec<(&Name, &Name)> = vec![];
        for (i, (id, node)) in scene.nodes().in_order().into_iter().enumerate() {
            if i % 4096 == 0 {
                job.check()?;
            }
            let own = node.all().text(GROUP).and_then(|g| groups.get(g)).copied();
            if own != group {
                if let Some(stand) = own.and_then(|own| stand.get(own)) {
                    others.push((id, stand));
                }
                continue;
            }
            if let Some(frame) = folded.get(id) {
                others.push((id, frame));
                continue;
            }
            let kept = old
                .cards
                .get(cards.len())
                .filter(|c| c.id == *id)
                .or_else(|| old.card(id));
            let same = |c: &&Arc<NodeCard>| {
                let node = c.from.as_ref().is_some_and(|from| Arc::ptr_eq(from, node));
                node && c.id == *id && c.wired == wired(scene, id) && c.number == number(scene, id)
            };
            places.insert(id.clone(), cards.len() as u32);
            cards.push(match kept.filter(same) {
                Some(card) => card.clone(),
                None => Arc::new(NodeCard::of_node(scene, id, node)),
            });
        }
        let mut inside: HashMap<&Name, Vec<&Name>> = HashMap::new();
        for (id, stand) in &others {
            inside.entry(stand).or_default().push(id);
        }
        // the cards that stand for others get their plugs from the wires, so they are not in `cards` yet
        let mut open: Vec<NodeCard> = vec![];
        for (id, all) in scene.groups() {
            if scene.group_of(id) == group && stand.contains_key(id) {
                let mut card = NodeCard::blank(CardKind::Group, id, scene.title(id));
                card.of = "Group".into();
                card.at = on_canvas(all.get("pos").and_then(Value::numbers).unwrap_or_default());
                card.color = all.text("color").cloned();
                card.comment = all.text("comment").map(|t| t.to_string()).unwrap_or_default();
                let width = all.get("width").and_then(Value::number);
                card.width = width.map_or(CARD_WIDTH, |w| (w as f32).clamp(CARD_WIDTHS[0], CARD_WIDTHS[1]));
                card.folded = all.get("folded") == Some(&Value::Bool(true));
                let within = inside.get(id).map_or(&[][..], |all| all);
                let is_muted = |id: &&Name| scene.nodes().get(id).is_some_and(|n| n.muted());
                card.muted = !within.is_empty() && within.iter().all(is_muted);
                for (node, setting, label) in shown_settings(scene, id) {
                    let kind = scene.nodes().get(&node).and_then(|n| scene.kind(n));
                    let setting = kind.and_then(|k| k.setting(&setting));
                    card.rows.extend(rows(&node, setting, label.as_ref()));
                }
                open.push(card);
            }
        }
        for frame in items(scene, "boxes", group) {
            let Some(id) = frame.text("id").filter(|id| inside.contains_key(id)) else {
                continue;
            };
            let title = frame.text("title").filter(|t| !t.is_empty());
            let mut card = NodeCard::blank(CardKind::Frame, id, title.map_or("Frame".into(), |t| t.to_string()));
            let first = inside[id]
                .iter()
                .filter_map(|n| scene.nodes().get(n))
                .map(|n| on_canvas(n.at()));
            card.at = first
                .reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1])])
                .unwrap_or_default();
            card.color = frame.text("colour").cloned();
            card.folded = true;
            open.push(card);
        }
        for (i, card) in open.iter().enumerate() {
            let place = (cards.len() + i) as u32;
            places.insert(card.id.clone(), place);
            for id in inside.get(&card.id).into_iter().flatten() {
                places.insert(Name::clone(id), place);
            }
        }
        job.check()?;

        let first = cards.len() as u32;
        let rails = [first + open.len() as u32, first + open.len() as u32 + 1];
        let in_name: Name = "inputs".into();
        open.push(NodeCard::blank(CardKind::Inputs, &in_name, "Group Inputs".into()));
        open.push(NodeCard::blank(
            CardKind::Outputs,
            &"outputs".into(),
            "Group Outputs".into(),
        ));
        let mut plugs = Plugs::default();
        // the wires into an input that takes many are told by their place among them
        let mut among: HashMap<(&Name, &Name), u32> = HashMap::new();
        let mut wires = vec![];
        let mut used: HashSet<(&Name, &Name)> = HashSet::new();
        for (i, wire) in scene.wires().enumerate() {
            if i % 4096 == 0 {
                job.check()?;
            }
            let place = among.entry((&wire.to, &wire.into)).or_insert(0);
            let place = std::mem::replace(place, *place + 1);
            if first as usize != scene.nodes().len() {
                used.insert((&wire.from, &wire.out));
            }
            let (from, to) = (places.get(&wire.from).copied(), places.get(&wire.to).copied());
            if from.is_none() && to.is_none() || from == to {
                continue;
            }
            // a wire from a node that is gone leads nowhere; one from another group comes from the edge
            let known = |id: &Name| scene.nodes().get(id).is_some();
            if !known(&wire.from) || !known(&wire.to) {
                continue;
            }
            let (from, to) = (from.unwrap_or(rails[0]), to.unwrap_or(rails[1]));
            let mut end = |card: u32, output: bool| {
                let (node, socket) = if output {
                    (&wire.from, &wire.out)
                } else {
                    (&wire.to, &wire.into)
                };
                let plug = match cards.get(card as usize) {
                    Some(card) => {
                        let all = if output { &card.outputs } else { &card.inputs };
                        let mine = |p: &Plug| p.socket == *socket && p.place.is_none_or(|p| p == place);
                        all.iter().position(mine).unwrap_or(0) as u32
                    }
                    None => plugs.of(scene, &mut open[(card - first) as usize], output, node, socket),
                };
                [card, plug]
            };
            let dots = wire.all().get("via").and_then(Value::list).unwrap_or_default();
            let dots = dots.iter().filter_map(Value::numbers).map(on_canvas);
            wires.push(CardWire {
                from: end(from, true),
                to: end(to, false),
                dots: dots.collect(),
                wire: wire.clone(),
            });
        }
        // what nothing inside a group uses can be wired on from its card
        for (id, stand) in &others {
            let card = &mut open[(places[*stand] - first) as usize];
            if card.kind != CardKind::Group {
                continue;
            }
            for output in scene
                .nodes()
                .get(id)
                .and_then(|n| scene.kind(n))
                .iter()
                .flat_map(|k| &k.outputs)
            {
                if matches!(&*output.carries, "geometry" | "field" | "objects") && !used.contains(&(*id, &output.id)) {
                    plugs.of(scene, card, true, id, &output.id);
                }
            }
        }
        for card in &mut open {
            order(scene, card, &mut wires, places.get(&card.id).copied());
        }
        let (mut low, mut high, mut middle) = ([f32::MAX; 2], [f32::MIN; 2], 0.0);
        let own: Vec<NodeCard> = open.into_iter().map(NodeCard::measured).collect();
        for card in cards.iter().map(|c| &**c).chain(&own[..own.len() - 2]) {
            low = [low[0].min(card.at[0]), low[1].min(card.at[1])];
            high = [
                high[0].max(card.at[0] + card.width),
                high[1].max(card.at[1] + card.height),
            ];
            middle = (low[1] + high[1]) / 2.0;
        }
        for mut card in own {
            match card.kind {
                CardKind::Inputs | CardKind::Outputs if low[0] > high[0] => card.at = [0.0; 2],
                CardKind::Inputs => card.at = [low[0] - card.width - 120.0, middle - card.height / 2.0],
                CardKind::Outputs => card.at = [high[0] + 120.0, middle - card.height / 2.0],
                _ => {}
            }
            let rail = matches!(card.kind, CardKind::Inputs | CardKind::Outputs);
            if !rail || !(card.inputs.is_empty() && card.outputs.is_empty()) {
                cards.push(card.into());
            } else if card.kind == CardKind::Inputs {
                // the other one moves up
                for wire in &mut wires {
                    if wire.to[0] == rails[1] {
                        wire.to[0] = rails[0];
                    }
                }
            }
        }
        for one in items(scene, "boxes", group) {
            if one.get("folded") != Some(&Value::Bool(true)) {
                new.frames
                    .extend(frame(one, |id| places.get(id).map(|i| &*cards[*i as usize])));
            }
        }
        for note in items(scene, "notes", group) {
            let Some(id) = note.text("id") else { continue };
            let text = |name: &str| note.text(name).cloned().unwrap_or_default();
            new.notes.push(CanvasNote {
                id: id.clone(),
                text: text("text"),
                color: text("colour"),
                area: area(note).unwrap_or([0.0, 0.0, NOTE[0], NOTE[1]]),
            });
        }
        new.cards = cards.into();
        new.wires = wires.into();
        new.places = places.into();
        new.near = Grid::of(&new, job)?;
        Ok(new)
    }
}

/// The plugs of a card that stands for several nodes: one for each socket that a wire crosses its edge at.
#[derive(Default)]
struct Plugs(HashMap<(Name, bool, Name, Name), u32>);

impl Plugs {
    fn of(&mut self, scene: &Scene, card: &mut NodeCard, output: bool, node: &Name, socket: &Name) -> u32 {
        if card.kind == CardKind::Frame {
            return 0;
        }
        let key = (card.id.clone(), output, node.clone(), socket.clone());
        if let Some(known) = self.0.get(&key) {
            return *known;
        }
        // a rail stands for what is on the other side of the edge
        let sockets = scene.nodes().get(node).and_then(|n| scene.kind(n));
        let sockets = sockets.map(|k| if output { &k.outputs } else { &k.inputs });
        let carries = sockets.and_then(|all| all.iter().find(|s| s.id == *socket));
        let all = if output { &mut card.outputs } else { &mut card.inputs };
        all.push(Plug {
            label: socket.clone(),
            carries: carries.map_or("".into(), |s| s.carries.clone()),
            node: node.clone(),
            socket: socket.clone(),
            place: None,
            lost: None,
            down: 0.0,
        });
        let place = all.len() as u32 - 1;
        self.0.insert(key, place);
        place
    }
}

/// Puts the plugs of a group in the order its person gave them, with the names they gave them; two with the same name say of what
/// they are.
fn order(scene: &Scene, card: &mut NodeCard, wires: &mut [CardWire], at: Option<u32>) {
    let titles = |all: &mut Vec<Plug>| {
        let labels: Vec<Name> = all.iter().map(|p| p.label.clone()).collect();
        for plug in all {
            if labels.iter().filter(|l| **l == plug.label).count() > 1 {
                plug.label = format!("{} of {}", plug.label, scene.title(&plug.node)).into();
            }
        }
    };
    titles(&mut card.inputs);
    titles(&mut card.outputs);
    let (Some(at), Some(group)) = (at, scene.group(&card.id)) else {
        return;
    };
    let known = group.get("sockets").and_then(Value::list).unwrap_or_default();
    if known.is_empty() {
        return;
    }
    for output in [false, true] {
        let all = if output { &mut card.outputs } else { &mut card.inputs };
        let entry = |plug: &Plug| {
            let of = format!("{}.{}", plug.node, plug.socket);
            known.iter().enumerate().find_map(|(i, one)| match one {
                Value::Map(one) if one.text("target").is_some_and(|t| **t == *of) => Some((i, one)),
                _ => None,
            })
        };
        let mut order: Vec<usize> = (0..all.len()).collect();
        order.sort_by_key(|i| entry(&all[*i]).map_or(usize::MAX, |(place, _)| place));
        let mut to = vec![0; all.len()];
        order.iter().enumerate().for_each(|(new, old)| to[*old] = new as u32);
        let named = order.iter().map(|i| {
            let mut plug = all[*i].clone();
            if let Some(label) = entry(&plug)
                .and_then(|(_, one)| one.text("label"))
                .filter(|l| !l.is_empty())
            {
                plug.label = label.clone();
            }
            plug
        });
        *all = named.collect();
        for wire in &mut *wires {
            let end = if output { &mut wire.from } else { &mut wire.to };
            if end[0] == at {
                end[1] = to[end[1] as usize];
            }
        }
    }
}

fn area(of: &Map) -> Option<[f32; 4]> {
    let [x, y, w, h] = of.get("rect")?.numbers()?;
    let ([x, y], [w, h]) = (on_canvas([x, y]), on_canvas([w, h]));
    Some([x, y, w.max(40.0), h.max(40.0)])
}

/// A frame lies around its cards, and is as big as it was made.
fn frame<'a>(one: &Map, card: impl Fn(&Name) -> Option<&'a NodeCard>) -> Option<NodeFrame> {
    let nodes = names(one, "nodes");
    let mut around: Option<[f32; 4]> = None;
    for card in nodes.iter().filter_map(card) {
        let [a, b, c, d] = around.unwrap_or([f32::MAX, f32::MAX, f32::MIN, f32::MIN]);
        around = Some([
            a.min(card.at[0]),
            b.min(card.at[1]),
            c.max(card.at[0] + card.width),
            d.max(card.at[1] + card.height),
        ]);
    }
    let around = around.map(|[a, b, c, d]| {
        let room = FRAME_ROOM;
        [
            a - room,
            b - room - TITLE,
            c - a + 2.0 * room,
            d - b + 2.0 * room + TITLE,
        ]
    });
    let own = area(one).filter(|_| around.is_none() || one.get("sized") == Some(&Value::Bool(true)));
    let area = match (own, around) {
        (Some([x, y, w, h]), Some([a, b, c, d])) => {
            let (left, top) = (x.min(a), y.min(b));
            [left, top, (x + w).max(a + c) - left, (y + h).max(b + d) - top]
        }
        (own, around) => own.or(around)?,
    };
    Some(NodeFrame {
        id: one.text("id")?.clone(),
        title: one.text("title").cloned().unwrap_or_default(),
        color: one.text("colour").cloned().unwrap_or_default(),
        area,
        nodes,
    })
}

/// Finds what lies near a place without going through all.
#[derive(Clone, Default)]
struct Grid {
    cards: Arc<HashMap<[i32; 2], Vec<u32>>>,
    wires: Arc<HashMap<[i32; 2], Vec<u32>>>,
    /// Wires that go through too many cells to be in each.
    long: Arc<[u32]>,
}

impl Grid {
    fn of(canvas: &Canvas, job: &Job) -> Result<Grid> {
        let (mut cards, mut wires, mut long) = (HashMap::new(), HashMap::new(), vec![]);
        for (i, card) in canvas.cards.iter().enumerate() {
            for cell in cells([card.at[0], card.at[1], card.width, card.height]) {
                cards.entry(cell).or_insert_with(Vec::new).push(i as u32);
            }
        }
        job.check()?;
        for (i, wire) in canvas.wires.iter().enumerate() {
            if i % 4096 == 0 {
                job.check()?;
            }
            let way = canvas.way(wire);
            let around = |axis: usize| {
                let all = way.iter().map(|p| p[axis]);
                (all.clone().fold(f32::MAX, f32::min), all.fold(f32::MIN, f32::max))
            };
            let ((left, right), (top, bottom)) = (around(0), around(1));
            let area = [left - 130.0, top - 10.0, right - left + 260.0, bottom - top + 20.0];
            if (area[2] / CELL + 1.0) * (area[3] / CELL + 1.0) > 64.0 {
                long.push(i as u32);
                continue;
            }
            for cell in cells(area) {
                wires.entry(cell).or_insert_with(Vec::new).push(i as u32);
            }
        }
        Ok(Grid {
            cards: cards.into(),
            wires: wires.into(),
            long: long.into(),
        })
    }

    fn cards(&self, area: [f32; 4]) -> Vec<u32> {
        found(&self.cards, area)
    }

    fn wires(&self, area: [f32; 4]) -> Vec<u32> {
        let mut all = found(&self.wires, area);
        all.extend(self.long.iter());
        all
    }
}

fn cells([x, y, w, h]: [f32; 4]) -> impl Iterator<Item = [i32; 2]> {
    let cell = |x: f32| (x / CELL).floor() as i32;
    let (across, down) = (cell(x)..=cell(x + w), cell(y)..=cell(y + h));
    down.flat_map(move |y| across.clone().map(move |x| [x, y]))
}

fn found(grid: &HashMap<[i32; 2], Vec<u32>>, area: [f32; 4]) -> Vec<u32> {
    let wanted = (area[2] / CELL + 2.0) * (area[3] / CELL + 2.0);
    let mut all: Vec<u32> = if wanted > grid.len() as f32 {
        grid.values().flatten().copied().collect()
    } else {
        cells(area).filter_map(|c| grid.get(&c)).flatten().copied().collect()
    };
    all.sort(); // each cell is in order already, which this kind of sorting makes use of
    all.dedup();
    all
}
