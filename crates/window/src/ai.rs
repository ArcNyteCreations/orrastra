// SPDX-License-Identifier: GPL-3.0-or-later
//! AI programs and the person: whether they can connect, how much each may do, what they did, and the way back.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use orrastra_core::Desk;
use orrastra_core::ai::{Agent, Call, CallNow, Level, bridge};
use orrastra_scene::{Name, Value};
use orrastra_ui::accesskit::{Action, Role};
use orrastra_ui::{Button, Code, CodeLook, Color, Face, Id, Item, Rect, Ui, rect, theme as t};

use crate::messages::{ago, wrapped};
use crate::panels::LEAD;
use crate::{Inside, ai_eyes};

/// What the panel remembers.
pub struct Page {
    /// The script that is shown whole, and what of it is written there.
    shown: Option<u64>,
    written: Option<(u64, bool)>,
    text: Code,
    /// These were picked to be looked at, and the view goes there as soon as they are.
    goes: bool,
    /// The mouse button is down in this window.
    held: Option<u32>,
    /// The graphics card the window draws on.
    card: Arc<Mutex<String>>,
}

impl Page {
    pub fn new(desk: &Desk) -> Page {
        let card = Arc::default();
        ai_eyes::open(desk, &card);
        Page {
            shown: None,
            written: None,
            text: Code::default(),
            goes: false,
            held: None,
            card,
        }
    }

    pub fn draws_on(&self, name: &str) {
        *self.card.lock().unwrap_or_else(PoisonError::into_inner) = name.into();
    }
}

/// One line of the list.
enum Row {
    /// All an AI did for one request of the person: its last script.
    Turn(Arc<Call>),
    One(Arc<Call>),
}

const HOW: &str = "An AI program on this PC can work on the scene beside you: read it, change it with scripts, and look at \
    pictures of it. Each script is one step you can undo. It can't open, save or delete files, go online or start programs, and \
    files outside the scene's folder need your yes each time. Other users of this PC and the network can't connect.\n\nTo set \
    it up once: turn it on here, press Copy for Claude Code and paste that into a terminal, or press Copy for Other Programs and \
    put that into the settings of your AI program for MCP servers.";

impl Inside {
    /// What goes on between the window and AI programs, each time a picture is made.
    pub fn ai_goes_on(&mut self, ui: &mut Ui) {
        if ui.held(Button::Left) {
            self.ai.held = Some(self.window);
        } else if self
            .ai
            .held
            .is_some_and(|w| w == self.window || self.layout.room(w).is_none())
        {
            self.ai.held = None;
        }
        let held = self.drag.is_some() || self.ai.held.is_some();
        self.desk.hold(held);
        if held || ui.held(Button::Middle) || ui.held(Button::Right) {
            self.desk.hand_moves();
        }
        let look = &self.look.views[self.look.at];
        let colors = look.shading == orrastra_core::Shading::Color;
        self.desk.ai().view(look.camera, colors);
        if self.ai.goes && !self.desk.behind() {
            self.ai.goes = false;
            self.go(ui, "frame_picked");
        }
    }

    /// While AI programs can connect, the window says so. A click opens the panel.
    pub fn ai_mark(&mut self, ui: &mut Ui, bar: &mut Rect) {
        let ai = self.desk.ai();
        if !ai.on() {
            return;
        }
        let here = ai.agents().iter().filter(|a| a.here > 0).count();
        let (color, how) = match (ai.running(), here) {
            (Some(_), _) => (t::CYAN, "An AI program changes the scene now".into()),
            (None, 0) => (t::TEXT_OFF, "AI programs can connect. None is there".into()),
            (None, 1) => (t::GOOD, "One AI program is connected".into()),
            (None, n) => (t::GOOD, format!("{n} AI programs are connected")),
        };
        let r = bar.cut_right(52.0).center(48.0, 28.0);
        let id = Id::of("ai mark");
        let touch = ui.press(id, r);
        ui.fill(r, if touch.hover { t::BUTTON_HOVER } else { t::BUTTON }, t::RADIUS);
        let mut inner = r.shrink(8.0, 0.0);
        ui.fill(inner.left(8.0).center(8.0, 8.0), color, 4.0);
        ui.centered(inner, "AI", Face::Plain, t::BODY, t::TEXT);
        ui.tip(id, r, touch.hover, &format!("AI\n{how}"));
        ui.say(id, Role::Button, &how, r, |n| n.add_action(Action::Click));
        if touch.clicked {
            self.go(ui, "toggle_ai");
        }
    }

    /// What only the person can allow, above everything else.
    pub fn ai_asks(&mut self, ui: &mut Ui, rest: &mut Rect) {
        let ai = self.desk.ai().clone();
        let Some(question) = ai.question() else { return };
        const MOST: usize = 6;
        let wide = rest.w - 60.0;
        let mut lines = vec![];
        for name in question.names.iter().take(MOST) {
            lines.extend(wrapped(ui, name, wide));
        }
        if question.names.len() > MOST {
            lines.push(format!("and {} more", question.names.len() - MOST));
        }
        let bar = rest.top(38.0 + lines.len() as f32 * 20.0 + 4.0);
        rest.top(3.0);
        ui.framed(bar, t::LATCH, t::AMBER, t::PANEL_RADIUS);
        let mut inner = bar.shrink(8.0, 5.0);
        let mut top = inner.top(28.0);
        let id = Id::of("ai asks");
        let left = question.until.saturating_duration_since(Instant::now()).as_secs();
        let no = format!("No ({left})");
        for (yes, name, says) in [(false, &*no, "No"), (true, "Allow Once", "Allow Once")] {
            let r = top.cut_right(96.0);
            if ui.button(id.and(says), r, name, false) && !(yes && question.is_new()) {
                ai.answer(yes);
            }
            top.cut_right(4.0);
        }
        ui.icon(top.left(24.0), "error", 16.0, t::WARNING);
        let text = format!("{} wants to {}", question.agent, question.what);
        ui.label(top, &text, Face::Plain, t::BODY, t::TEXT);
        inner.left(24.0);
        for line in &lines {
            ui.label(inner.top(20.0), line, Face::Mono, t::BODY, t::VALUE);
        }
        ui.say(id, Role::Alert, &format!("{text} {}", lines.join(" ")), bar, |_| {});
        ui.again(1.0);
    }

    pub fn ai_panel(&mut self, ui: &mut Ui, mut area: Rect) {
        ui.fill(area, t::PANEL, t::PANEL_RADIUS);
        let ai = self.desk.ai().clone();
        let on = ai.on();
        let mut bar = area.top(38.0).shrink(8.0, 5.0);
        bar.left(LEAD - 8.0);
        let id = Id::of("ai on");
        if ui.check(id, bar.left(24.0), "AI programs can connect", on) {
            ai.turn(&self.desk, !on);
        }
        let text = "AI programs can connect";
        bar.left(ui.label(bar, text, Face::Plain, t::BODY, t::TEXT) + 16.0);
        let buttons = [
            ("Copy for Claude Code", 158.0, "A line for a terminal, to paste once"),
            (
                "Copy for Other Programs",
                176.0,
                "For the settings of an AI program, where its MCP servers are",
            ),
            (
                "Test",
                56.0,
                "Starts what an AI program would start, and sees whether it gets here",
            ),
        ];
        for (i, (name, w, help)) in buttons.into_iter().enumerate() {
            let (me, r) = (Id::of(("ai", name)), bar.left(w));
            bar.left(4.0);
            if ui.button(me, r, name, false) {
                match i {
                    0 | 1 => self.copy_setup(ui, i == 0),
                    _ => ai.test(&self.desk),
                }
            }
            ui.tip(me, r, ui.over(r), &format!("{name}\n{help}"));
        }
        area = area.shrink(8.0, 0.0);
        area.cut_bottom(8.0);
        let (agents, calls) = (ai.agents(), ai.calls());
        if agents.is_empty() && calls.is_empty() {
            let mut inner = area.shrink(8.0, 8.0);
            for part in HOW.split('\n') {
                for line in wrapped(ui, part, inner.w.min(900.0)) {
                    ui.label(inner.top(20.0), &line, Face::Plain, t::BODY, t::TEXT_SOFT);
                }
            }
            return;
        }
        let (programs, list);
        if area.w < 760.0 {
            // too narrow for three beside each other
            programs = area.top(area.h * 0.24);
            area.top(8.0);
            list = area.top(area.h * 0.6);
            area.top(8.0);
        } else {
            programs = area.left((area.w * 0.24).clamp(200.0, 380.0));
            area.left(8.0);
            list = area.left(area.w * 0.54);
            area.left(8.0);
        }
        self.ai_programs(ui, programs, &agents);
        self.ai_did(ui, list, &calls);
        self.ai_script(ui, area, &calls);
        ui.again(5.0); // "2 min ago" goes on
    }

    fn copy_setup(&self, ui: &mut Ui, claude: bool) {
        let path = match bridge() {
            Ok(path) => path.to_string_lossy().into_owned(),
            Err(e) => return self.desk.tell(&format!("{e:#}"), true),
        };
        ui.asks.copy = Some(match claude {
            true => format!("claude mcp add --scope user orrastra -- \"{path}\""),
            false => {
                let one = |name: &str, value| Value::Map([(name.into(), value)].into_iter().collect());
                one("mcpServers", one("orrastra", one("command", path.as_str().into()))).write_short()
            }
        });
        let to = if claude {
            "a terminal"
        } else {
            "the settings of your AI program"
        };
        self.desk.tell(&format!("Copied. Paste it into {to}, once"), false);
    }

    /// Who is or was there, and how much each may do.
    fn ai_programs(&mut self, ui: &mut Ui, area: Rect, agents: &[Agent]) {
        ui.framed(area, t::INPUT, t::EDGE, t::RADIUS);
        let inner = area.inside(3.0);
        const TALL: f32 = 60.0;
        ui.scroll(Id::of("ai programs"), inner, agents.len() as f32 * TALL, |ui, top| {
            for (i, a) in agents.iter().enumerate() {
                let r = rect(inner.x, top + i as f32 * TALL, inner.w - 8.0, TALL);
                let id = Id::of(("ai program", &*a.name));
                let mut row = r.shrink(6.0, 3.0);
                let mut line = row.top(24.0);
                let here = a.here > 0;
                let color = if here { t::GOOD } else { t::TEXT_OFF };
                ui.fill(line.left(8.0).center(8.0, 8.0), color, 4.0);
                line.left(6.0);
                let how = match (here, a.calls) {
                    (false, _) => "gone".to_owned(),
                    (true, 1) => "1 script".into(),
                    (true, n) => format!("{n} scripts"),
                };
                let w = ui.width(&how, Face::Plain, t::SMALL);
                ui.label(line.cut_right(w), &how, Face::Plain, t::SMALL, t::TEXT_FAINT);
                ui.label(line, &a.name, Face::Plain, t::BODY, t::TEXT);
                ui.say(id, Role::ListItem, &a.name, r, |n| n.set_value(how));
                let helps = [
                    "Reads the scene and gets pictures of it",
                    "Changes the scene, each script one step to undo",
                    "Also uses the tools of add-ons, which can do whatever their add-on can: files and network too",
                ];
                let items: Vec<Item> = Level::ALL
                    .iter()
                    .zip(helps)
                    .map(|((_, _, text), help)| Item {
                        text,
                        help,
                        ..Item::default()
                    })
                    .collect();
                let now = Level::ALL.iter().position(|l| l.0 == a.level).unwrap_or(0);
                let label = format!("What {} may do", a.name);
                if let Some(new) = ui.choice(id.and("level"), row.top(26.0), &label, &items, now) {
                    self.desk.ai().set_level(&a.name, Level::ALL[new].0);
                    ui.again(0.0);
                }
            }
        });
    }

    /// What was done, the newest first.
    fn ai_did(&mut self, ui: &mut Ui, area: Rect, calls: &[Arc<Call>]) {
        ui.framed(area, t::INPUT, t::EDGE, t::RADIUS);
        let inner = area.inside(3.0);
        let history = self.desk.history();
        let steps: Vec<u64> = history.done.iter().filter_map(|(_, who)| who.call()).collect();
        // the request stands above its scripts, also when another AI worked between two of them
        let last: HashMap<u64, u64> = calls.iter().map(|c| (c.turn, c.number)).collect();
        let mut sorted: Vec<&Arc<Call>> = calls.iter().collect();
        sorted.sort_by_key(|c| Reverse((last[&c.turn], c.number)));
        let mut rows = vec![];
        for (i, call) in sorted.iter().enumerate() {
            if i == 0 || sorted[i - 1].turn != call.turn {
                rows.push(Row::Turn(Arc::clone(call)));
            }
            rows.push(Row::One(Arc::clone(call)));
        }
        // what came after goes along, so the button says how many steps that is
        let goes = |from: u64| steps.iter().filter(|n| **n >= from).count();
        let mut back = None;
        ui.scroll(Id::of("ai did"), inner, rows.len() as f32 * t::ROW, |ui, top| {
            let seen = ui.clipped();
            for (i, row) in rows.iter().enumerate() {
                let r = rect(inner.x, top + i as f32 * t::ROW, inner.w - 8.0, t::ROW);
                if r.bottom() < seen.y || r.y > seen.bottom() {
                    continue;
                }
                let mut line = r.shrink(6.0, 0.0);
                match row {
                    Row::Turn(call) => {
                        let ours = |c: &&Arc<Call>| c.turn == call.turn && steps.contains(&c.number);
                        let of: Vec<u64> = calls.iter().filter(ours).map(|c| c.number).collect();
                        if of.len() > 1 {
                            let me = Id::of(("undo turn", call.turn));
                            let all = goes(of[0]);
                            let name = if all == of.len() {
                                "Undo All".into()
                            } else {
                                format!("Undo {all}")
                            };
                            if ui.button(me, line.cut_right(72.0).shrink(0.0, 2.0), &name, false) {
                                back = Some(of[0]);
                            }
                            line.cut_right(8.0);
                        }
                        let when = format!("{}   {}", call.agent, ago(call.began.elapsed()));
                        let w = ui.width(&when, Face::Plain, t::SMALL);
                        ui.label(line.cut_right(w), &when, Face::Plain, t::SMALL, t::TEXT_FAINT);
                        line.cut_right(12.0);
                        let request = match &*call.request {
                            "" => "Without saying what for",
                            request => request,
                        };
                        ui.label(line, request, Face::Strong, t::BODY, t::TEXT);
                    }
                    Row::One(call) => {
                        let now = call.now.lock().unwrap_or_else(PoisonError::into_inner).clone();
                        let step = steps.contains(&call.number).then(|| goes(call.number));
                        if self.ai_row(ui, r, call, &now, step) {
                            back = Some(call.number);
                        }
                    }
                }
            }
        });
        if let Some(from) = back {
            self.desk.ai().take_back(&self.desk, from);
        }
    }

    /// One script; `step`: how many steps go when it is taken back, if it can be. True: it is to be taken back.
    fn ai_row(&mut self, ui: &mut Ui, r: Rect, call: &Arc<Call>, now: &CallNow, step: Option<usize>) -> bool {
        let id = Id::of(("ai call", call.number));
        let mut line = r.shrink(6.0, 0.0);
        line.left(10.0);
        let touch = ui.press(id, rect(r.x, r.y, r.w - 130.0, r.h));
        if self.ai.shown == Some(call.number) || touch.hover {
            ui.fill(r, t::ROW_PICKED, t::RADIUS);
        }
        let mut buttons = line.cut_right(118.0).shrink(0.0, 2.0);
        let undo = step.is_some_and(|goes| {
            let name = if goes > 1 {
                format!("Undo {goes}")
            } else {
                "Undo".into()
            };
            ui.button(id.and("undo"), buttons.cut_right(56.0), &name, false)
        });
        buttons.cut_right(4.0);
        let changes = &now.changes;
        let there = |id: &&Name| self.now.scene.objects().get(id).is_some();
        let all = changes.made.iter().chain(&changes.changed).map(|(id, _)| id);
        let all: Vec<Name> = all.filter(there).cloned().collect();
        if !now.dry && !all.is_empty() && ui.button(id.and("show"), buttons.cut_right(56.0), "Show", false) {
            self.desk.run(
                "select",
                [("objects", Value::List(all.into_iter().map(Value::Text).collect()))],
            );
            self.ai.goes = true;
        }
        let (color, how): (Color, String) = match () {
            () if !now.done => (t::CYAN, "at work".into()),
            () if now.wrong.is_some() => (t::ERROR, "failed, nothing changed".into()),
            () if now.dry => (t::TEXT_OFF, "only tried out".into()),
            () if changes.is_empty() => (t::TEXT_OFF, "changed nothing".into()),
            () if step.is_none() => (t::TEXT_OFF, "taken back".into()),
            () => (t::GOOD, changes.line()),
        };
        ui.fill(line.left(8.0).center(8.0, 8.0), color, 4.0);
        line.left(6.0);
        let label = match &*now.label {
            "" => format!("Script {}", call.number),
            label => label.to_owned(),
        };
        let w = ui.label(line, &label, Face::Plain, t::BODY, t::TEXT);
        line.left(w + 10.0);
        ui.label(line, &how, Face::Plain, t::SMALL, t::TEXT_FAINT);
        ui.say(id, Role::ListItem, &label, r, |n| {
            n.set_value(how.as_str());
            n.add_action(Action::Click);
        });
        if touch.clicked {
            self.ai.shown = Some(call.number);
        }
        undo
    }

    /// The script that was clicked, or the last: its code, what it printed and why it failed.
    fn ai_script(&mut self, ui: &mut Ui, area: Rect, calls: &[Arc<Call>]) {
        let picked = calls.iter().find(|c| Some(c.number) == self.ai.shown);
        let Some(call) = picked.or(calls.last()) else {
            ui.framed(area, t::INPUT, t::EDGE, t::RADIUS);
            return;
        };
        let now = call.now.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if self.ai.written != Some((call.number, now.done)) {
            self.ai.written = Some((call.number, now.done));
            let mut lines: Vec<(String, Color)> = vec![];
            let mut part = |title: &str, text: &str, color| {
                if !text.trim().is_empty() {
                    lines.extend((!lines.is_empty()).then(|| (String::new(), color)));
                    lines.push((title.into(), t::CYAN));
                    lines.extend(text.trim_end().lines().map(|l| (l.to_owned(), color)));
                }
            };
            part("What went wrong", now.wrong.as_deref().unwrap_or_default(), t::ERROR);
            part("Script", &call.code, t::TEXT);
            part("What it printed", &now.printed, t::TEXT_SOFT);
            self.ai.text = Code::read(lines.into_iter());
        }
        let how = CodeLook {
            label: "What the AI's script was",
            fixed: true,
            ..CodeLook::default()
        };
        ui.code(Id::of("ai script"), area, &mut self.ai.text, how);
    }
}
