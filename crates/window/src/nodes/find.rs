// SPDX-License-Identifier: GPL-3.0-or-later
//! The list that opens in the node editor: nodes to add, types to change into, or the nodes that are there.

use std::sync::Arc;

use orrastra_core::{Canvas, Search, in_file, more_words, zone_of};
use orrastra_nodes::codes;
use orrastra_scene::{Name, NodeKind, Scene, Value, kinds};
use orrastra_ui::accesskit::{Action, Role};
use orrastra_ui::{Face, Id, TextField, Typed, Ui, rect, theme as t};

use super::hands::Pull;
use crate::{Inside, Worked, names};

/// So many are listed. Typing more finds the others.
const MOST: usize = 300;
/// The types used last come first, so many of them.
const RECENT: usize = 8;

pub enum What {
    /// A new node, wired to what the mouse held.
    Add(Option<Pull>),
    /// Another type for what is picked.
    Swap,
    /// One that is there.
    Node,
}

pub struct Finder {
    pub what: What,
    /// Where on the canvas a new one goes.
    at: [f32; 2],
    text: String,
    row: usize,
    shown: bool,
    lines: Arc<[Line]>,
    /// What the lines are for.
    listed: Option<(u64, String)>,
    found: Worked<Found>,
}

#[derive(Default)]
struct Found {
    text: String,
    lines: Arc<[Line]>,
}

struct Line {
    name: String,
    more: String,
    makes: Makes,
    /// Orrastra can't work it out yet.
    later: bool,
}

#[derive(Clone)]
enum Makes {
    Type(Name),
    Zone(&'static str),
    Note,
    /// Goes to this node.
    Goes(Name),
}

impl Finder {
    pub fn new(what: What, at: [f32; 2]) -> Finder {
        Finder {
            what,
            at,
            text: String::new(),
            row: 0,
            shown: false,
            lines: [].into(),
            listed: None,
            found: Worked::default(),
        }
    }
}

/// Whether a type has a socket that a held wire can go into.
fn takes(kind: &NodeKind, pull: &Pull) -> bool {
    let all = if pull.output { &kind.inputs } else { &kind.outputs };
    all.iter().any(|s| s.carries == pull.carries)
}

/// Where a held wire goes, as commands take it.
fn ends(pull: &Pull) -> [(&'static str, Value); 2] {
    let [node, socket] = [&pull.node, &pull.socket].map(|n| Value::Text(n.clone()));
    match pull.output {
        true => [("source", node), ("output", socket)],
        false => [("target", node), ("input", socket)],
    }
}

/// The types that fit, best first.
fn types(scene: &Scene, search: &Search, pull: Option<&Pull>, recent: &[Name], more: bool) -> Vec<Line> {
    let assets = scene.assets();
    let own = assets.iter().map(|a| (&a.kind, &*a.help, true));
    let all = own.chain(kinds().iter().map(|k| (k, "", false)));
    let ready = |id: &str| codes().any(|c| c.of == id);
    let mut found: Vec<(usize, Line)> = vec![];
    // both ends of a zone come together, unless only one is missing
    let one_end = pull.is_some_and(|p| *p.carries == *"zone");
    let all = all.filter(|(k, ..)| one_end || zone_of(&k.id).is_none());
    for (kind, help, asset) in all.filter(|(k, ..)| pull.is_none_or(|p| takes(k, p))) {
        let later = !asset && !ready(&kind.id);
        let of = if asset {
            "asset".to_owned()
        } else {
            kind.group.replace('_', " ")
        };
        let Some(mut rate) = search.rate(&kind.name, &format!("{of} {} {help} {}", kind.id, more_words(&kind.id)))
        else {
            continue;
        };
        if search.is_empty() {
            rate = recent.iter().position(|r| *r == kind.id).unwrap_or(RECENT + rate);
        }
        rate += if later { 10_000 } else { 0 };
        let more = match (later, help.is_empty()) {
            (true, _) => format!("{of}, not here yet"),
            (false, true) => of,
            (false, false) => format!("{of}: {help}"),
        };
        let line = Line {
            name: kind.name.to_string(),
            more,
            makes: Makes::Type(kind.id.clone()),
            later,
        };
        found.push((rate, line));
    }
    if more {
        let others = [
            (
                "Simulation Zone",
                "simulate: zone, from frame to frame",
                Makes::Zone("simulation"),
            ),
            ("For Each Zone", "loop: zone, once for each piece", Makes::Zone("each")),
            ("Repeat Zone", "loop: zone, many times", Makes::Zone("repeat")),
            ("Note", "a text on the canvas", Makes::Note),
        ];
        let fits = |makes: &Makes| match pull {
            None => true,
            Some(pull) => matches!(makes, Makes::Zone(_)) && matches!(&*pull.carries, "geometry" | "objects"),
        };
        for (name, more, makes) in others.into_iter().filter(|o| fits(&o.2)) {
            let line = Line {
                name: name.into(),
                more: more.into(),
                makes,
                later: false,
            };
            found.extend(search.rate(name, more).map(|r| (r + RECENT, line)));
        }
    }
    found.sort_by(|a, b| (a.0, &a.1.name).cmp(&(b.0, &b.1.name)));
    found.into_iter().map(|(_, line)| line).take(MOST).collect()
}

/// The nodes with this in their name, type, comment, id or settings, also those in groups.
fn nodes(scene: &Scene, text: &str, job: &orrastra_core::Job) -> anyhow::Result<Vec<Line>> {
    let (search, mut found) = (Search::new(text), vec![]);
    for (i, (id, node)) in scene.nodes().iter().enumerate() {
        if i % 1024 == 0 {
            job.check()?;
        }
        let title = scene.title(id);
        let mut more = format!("{} {id}", scene.kind(node).map_or(&*node.kind, |k| &*k.name));
        if let Some(comment) = node.all().text("comment") {
            more += &format!(" {comment}");
        }
        if let Some(Value::Map(all)) = node.all().get("params") {
            all.iter()
                .filter_map(|(_, v)| v.text())
                .for_each(|text| more += &format!(" {text}"));
        }
        let Some(rate) = search.rate(&title, &more) else {
            continue;
        };
        let of = scene.kind(node).map_or(String::new(), |k| k.name.to_string());
        let inside = scene.group_of(id).map(|g| format!("in {}", scene.title(g)));
        let more = [Some(of).filter(|of| *of != title), inside];
        found.push((
            rate,
            Line {
                name: title,
                more: more.into_iter().flatten().collect::<Vec<_>>().join(", "),
                makes: Makes::Goes(id.clone()),
                later: false,
            },
        ));
    }
    found.sort_by(|a, b| (a.0, &a.1.name).cmp(&(b.0, &b.1.name)));
    Ok(found.into_iter().map(|(_, line)| line).collect())
}

impl Inside {
    pub(super) fn finder(&mut self, ui: &mut Ui, canvas: &Canvas) {
        let Some(mut finder) = self.nodes.finder.take() else {
            return;
        };
        let (id, field) = (Id::of("find nodes"), Id::of("find nodes field"));
        let whole = self.nodes.area;
        if !ui.is_open(id) {
            if finder.shown {
                return; // a click beside it
            }
            finder.shown = true;
            let area = rect(whole.x, whole.y, 0.0, 0.0);
            ui.open(id, area);
            ui.begin_typing(field, "", true);
        }
        let listed = (self.now.version, finder.text.clone());
        let scene = &self.now.scene;
        match &finder.what {
            What::Node => {
                let (scene, text) = (scene.clone(), finder.text.clone());
                let hash = Id::of(&text).0;
                let work = move |_: &Found, job: &Arc<orrastra_core::Job>| {
                    let lines = nodes(&scene, &text, job)?.into();
                    Ok(Found { text, lines })
                };
                finder.found.keep_up(&self.desk, "Find", (listed.0, hash, 0), work);
                finder.lines = finder.found.get().lines.clone();
            }
            _ if finder.listed.as_ref() == Some(&listed) => {}
            What::Add(pull) => {
                finder.lines = types(
                    scene,
                    &Search::new(&finder.text),
                    pull.as_ref(),
                    &self.canvases.recent,
                    true,
                )
                .into();
                finder.listed = Some(listed);
            }
            What::Swap => {
                finder.lines = types(scene, &Search::new(&finder.text), None, &self.canvases.recent, false).into();
                finder.listed = Some(listed);
            }
        }
        let rows = finder.lines.len();
        finder.row = finder.row.min(rows.saturating_sub(1));
        for (key, by) in [("Down", 1), ("Up", rows.saturating_sub(1))] {
            if rows > 0 && ui.key(key) {
                finder.row = (finder.row + by) % rows;
                let at = finder.row as f32 * t::ROW;
                ui.scroll_to(id, rect(0.0, 0.0, 0.0, 12.0 * t::ROW), at, at + t::ROW);
            }
        }
        let is_find = matches!(finder.what, What::Node);
        let [x, y] = if is_find {
            [whole.right() - 440.0, whole.y + 8.0]
        } else {
            self.nodes.in_window(finder.at)
        };
        let (w, h) = (420.0, (76.0 + 12.0 * t::ROW).min(ui.input.size[1] - 8.0));
        let [ww, wh] = ui.input.size;
        let area = rect(x.min(ww - w - 4.0).max(4.0), y.min(wh - h - 4.0).max(4.0), w, h);
        let title = match &finder.what {
            What::Add(None) => "Add a node",
            What::Add(Some(_)) => "Add a node on this wire",
            What::Swap => "Change into",
            What::Node => "Find nodes",
        };
        let mut chosen = None;
        ui.above(area, |ui| {
            ui.framed(area, t::PANEL, t::EDGE, t::PANEL_RADIUS);
            let mut inner = area.inside(8.0);
            let how = TextField {
                label: title,
                face: Face::Plain,
                lines: false,
                framed: true,
            };
            let typed = ui.text_field(field, inner.top(34.0), &finder.text, how);
            let head = inner.top(26.0).shrink(4.0, 0.0);
            let count = match (is_find, rows) {
                (true, _) if finder.found.get().text != finder.text => String::new(),
                (true, 1) => "1 node".into(),
                (true, _) => format!("{} nodes", crate::side::grouped(rows as u64)),
                _ => String::new(),
            };
            let w = ui.width(&count, Face::Plain, t::SMALL);
            ui.label(
                rect(head.right() - w, head.y, w, head.h),
                &count,
                Face::Plain,
                t::SMALL,
                t::TEXT_FAINT,
            );
            ui.label(head, title, Face::Strong, t::SMALL, t::TEXT_FAINT);
            match typed {
                Some(Typed::Now(text)) => {
                    (finder.text, finder.row) = (text, 0);
                    ui.scroll_to(id, inner, 0.0, 0.0);
                    ui.again(0.0);
                }
                Some(Typed::Enter(_)) => chosen = Some(finder.row),
                Some(Typed::Back(_)) => chosen = Some(usize::MAX),
                Some(Typed::Done(_)) | None => {}
            }
            if rows == 0 {
                ui.centered(inner, "Nothing has this in its name", Face::Plain, t::BODY, t::TEXT_OFF);
            }
            ui.scroll(id, inner, rows as f32 * t::ROW, |ui, top| {
                for (i, one) in finder.lines.iter().enumerate() {
                    let r = rect(inner.x, top + i as f32 * t::ROW, inner.w - 8.0, t::ROW);
                    if r.bottom() < inner.y || r.y > inner.bottom() {
                        continue;
                    }
                    let me = id.and(i);
                    let touch = ui.touch(me, r);
                    if i == finder.row || touch.hover {
                        ui.fill(r, t::ROW_PICKED, t::RADIUS);
                    }
                    let mut line = r.shrink(8.0, 0.0);
                    let color = if one.later { t::TEXT_OFF } else { t::TEXT };
                    let w = ui.label(line, &one.name, Face::Plain, t::BODY, color);
                    line.left(w + 10.0);
                    ui.label(line, &one.more, Face::Plain, t::SMALL, t::TEXT_OFF);
                    ui.say(me, Role::MenuItem, &one.name, r, |n| n.add_action(Action::Click));
                    if touch.clicked {
                        chosen = Some(i);
                    }
                }
            });
        });
        let Some(row) = chosen else {
            self.nodes.finder = Some(finder);
            return;
        };
        ui.focus = None;
        ui.shut();
        if let Some(line) = finder.lines.get(row) {
            let makes = line.makes.clone();
            self.take_node(ui, canvas, finder, makes);
        }
    }

    /// Does what a line of the list stands for.
    fn take_node(&mut self, ui: &mut Ui, canvas: &Canvas, finder: Finder, makes: Makes) {
        let text = |n: &Name| Value::Text(n.clone());
        let group = self.group_shown();
        match (makes, finder.what) {
            (Makes::Goes(id), _) => {
                self.select_nodes(&[id], "new");
                self.nodes.follow = true;
            }
            (Makes::Type(of), What::Swap) => {
                self.used(&of);
                self.desk.run(
                    "swap_node",
                    [("nodes", names(&self.now.nodes)), ("type", Value::Text(of))],
                );
            }
            (Makes::Type(of), What::Add(pull)) => {
                self.used(&of);
                let mut args = vec![("type", text(&of)), ("group", group)];
                args.extend(pull.iter().flat_map(ends));
                self.carry_new(ui, "add_node", args, finder.at);
            }
            (Makes::Zone(kind), what) => {
                let mut args = vec![("kind", kind.into()), ("group", group)];
                if let What::Add(Some(pull)) = &what {
                    args.extend(ends(pull));
                }
                self.carry_new(ui, "create_zone", args, finder.at);
            }
            (Makes::Note, _) => {
                let [x, y] = canvas.free(finder.at, [220.0, 120.0]);
                let ([x, y], [w, h]) = (in_file([x, y]), in_file([220.0, 120.0]));
                let place = [x, y, w, h].map(f64::round);
                let args = [("text", "Note".into()), ("rect", place.into()), ("group", group)];
                self.desk.run("add_note", args);
            }
            (Makes::Type(_), What::Node) => {}
        }
        ui.again(0.0);
    }

    fn used(&mut self, of: &Name) {
        self.canvases.recent.retain(|r| r != of);
        self.canvases.recent.insert(0, of.clone());
        self.canvases.recent.truncate(RECENT);
    }
}
