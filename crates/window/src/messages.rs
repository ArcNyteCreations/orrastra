// SPDX-License-Identifier: GPL-3.0-or-later
//! What the person was told, what is being worked on, and help for what is under the mouse.

use std::sync::Arc;
use std::time::{Duration, Instant};

use orrastra_core::{Command, Editor, Job, Notice, Run, Running, plain_name};
use orrastra_scene::Name;
use orrastra_ui::accesskit::Role;
use orrastra_ui::{Color, Face, Id, Rect, Ui, rect, theme as t};

use crate::Inside;
use crate::bars::place_of;
use crate::form::middle;

/// Where the messages stand.
#[derive(Default)]
pub struct Said {
    /// The one on screen, for clicks.
    area: Rect,
    /// The last one that was sent away by hand.
    shut: Option<Instant>,
    /// When the list was looked at last.
    read: Option<Instant>,
    /// Errors since then, counted at the newest of them.
    errors: (Option<Instant>, usize),
}

/// Whose script runs.
#[derive(Clone, PartialEq, Eq, Hash)]
pub enum Whose {
    Person,
    Addon(Name),
    Ai,
}

/// What the box with help is about.
pub enum Help {
    Command(&'static Command),
    /// In the words of its tooltip: the first line is its name.
    Text(String),
}

/// What draws, for the preferences and for reports.
#[derive(Clone, Debug, Default)]
pub struct Cards {
    pub name: String,
    pub driver: String,
    /// All that could draw, the best first.
    pub all: Vec<String>,
}

const LONGEST: usize = 14; // lines of a message in the list

/// How long a message stays: long enough to read it twice.
fn stays(notice: &Notice) -> f64 {
    let read = notice.text.chars().count() as f64 / 12.0;
    if notice.bad { (8.0 + read).max(12.0) } else { 2.5 + read }
}

impl Inside {
    /// The newest message, for a while, at the bottom of the view.
    pub fn messages(&mut self, ui: &mut Ui, view: Rect) {
        self.said.area = Rect::default();
        let Some(notice) = self.desk.notice() else { return };
        if self.said.errors.0 != Some(notice.at) {
            self.count_errors(notice.at);
        }
        let left = stays(&notice) - notice.at.elapsed().as_secs_f64();
        if left <= 0.0 || self.said.shut == Some(notice.at) || ui.is_open(Id::of("messages")) {
            return;
        }
        ui.again(left);
        let most = (view.w - 24.0).min(900.0);
        let lines = wrapped(ui, &notice.text, most - 78.0);
        let wide = lines
            .iter()
            .map(|l| ui.width(l, Face::Plain, t::BODY))
            .fold(0.0, f32::max);
        let (w, h) = ((wide + 78.0).min(most), lines.len() as f32 * 20.0 + 16.0);
        let r = rect(view.x + (view.w - w) / 2.0, view.bottom() - 14.0 - h, w, h);
        self.said.area = r;
        ui.framed(r, t::PANEL, t::EDGE, t::PANEL_RADIUS);
        let mut inner = r.shrink(10.0, 8.0);
        let (icon, color) = mark(&notice);
        ui.icon(inner.left(24.0).top(20.0), icon, 16.0, color);
        ui.icon(inner.cut_right(24.0).top(20.0), "cancel", 14.0, t::TEXT_FAINT);
        for line in &lines {
            ui.label(inner.top(20.0), line, Face::Plain, t::BODY, t::TEXT);
        }
        ui.say(Id::of("message"), Role::Alert, &notice.text, r, |_| {});
    }

    /// A click on the message sends it away. Asked before the view, which lies under it.
    pub fn message_clicked(&mut self, ui: &mut Ui) {
        let touch = ui.touch(Id::of("message"), self.said.area);
        if touch.clicked {
            self.said.shut = self.desk.notice().map(|n| n.at);
            ui.again(0.0);
        }
    }

    /// The message that shows is of the scene before this one, or told elsewhere.
    pub(crate) fn message_is_old(&mut self) {
        self.said.shut = self.said.errors.0;
    }

    fn count_errors(&mut self, newest: Instant) {
        let read = self.said.read;
        let is_new = |n: &&Notice| n.bad && read.is_none_or(|read| n.at > read);
        let count = self.desk.messages().iter().filter(is_new).count();
        self.said.errors = (Some(newest), count);
    }

    /// How many errors nobody has looked up yet: a button that opens the list.
    pub fn errors_button(&mut self, ui: &mut Ui, bar: &mut Rect) {
        let count = self.said.errors.1;
        if count == 0 {
            return;
        }
        let text = count.to_string();
        let r = bar.cut_right(ui.width(&text, Face::Plain, t::SMALL) + 34.0);
        bar.cut_right(8.0);
        let r = r.center(r.w, 28.0);
        let id = Id::of("errors");
        let touch = ui.press(id, r);
        ui.fill(r, if touch.hover { t::BUTTON_HOVER } else { t::BUTTON }, t::RADIUS);
        let mut inner = r.shrink(6.0, 0.0);
        ui.icon(inner.left(18.0), "error", 16.0, t::WARNING);
        ui.label(inner, &text, Face::Plain, t::SMALL, t::TEXT);
        let help = "Messages\nWhat went wrong since you last looked. Click to read it";
        ui.tip(id, r, touch.hover, help);
        ui.say(id, Role::Button, "Errors to read", r, |n| {
            n.add_action(orrastra_ui::accesskit::Action::Click);
        });
        if touch.clicked {
            self.go(ui, "messages");
        }
    }

    /// Everything that was said, the newest first. A click copies one.
    pub fn messages_box(&mut self, ui: &mut Ui, whole: Rect) {
        let id = Id::of("messages");
        if !ui.is_open(id) {
            return;
        }
        self.said.read = Some(Instant::now());
        self.said.errors.1 = 0;
        let all = self.desk.messages();
        let texts: Vec<Vec<String>> = all
            .iter()
            .rev()
            .map(|n| {
                let mut lines = wrapped(ui, &n.text, 760.0f32.min(whole.w - 20.0) - 178.0);
                lines.truncate(LONGEST);
                lines
            })
            .collect();
        let high = |lines: &Vec<String>| lines.len() as f32 * 19.0 + 9.0;
        let height: f32 = texts.iter().map(high).sum();
        let area = middle(whole, 760.0, 96.0 + height.clamp(120.0, 480.0));
        let mut copy = None;
        ui.above(area, |ui| {
            let mut inner = head(ui, area, "Messages");
            let mut row = inner.cut_bottom(30.0);
            inner.cut_bottom(8.0);
            if ui.button(id.and("copy"), row.cut_right(100.0), "Copy All", false) && !all.is_empty() {
                copy = Some(all.iter().map(line_of).collect::<Vec<_>>().join("\n"));
            }
            ui.label(row, "Click a message to copy it", Face::Plain, t::SMALL, t::TEXT_FAINT);
            if all.is_empty() {
                ui.centered(inner, "Nothing was said yet", Face::Plain, t::BODY, t::TEXT_OFF);
                return;
            }
            ui.scroll(id, inner, height, |ui, mut y| {
                for (i, (notice, lines)) in all.iter().rev().zip(&texts).enumerate() {
                    let r = rect(inner.x, y, inner.w - 12.0, high(lines));
                    y += r.h;
                    if r.bottom() < inner.y || r.y > inner.bottom() {
                        continue;
                    }
                    let me = id.and(i);
                    let touch = ui.touch(me, r);
                    if touch.hover {
                        ui.fill(r, t::ROW_HOVER, t::RADIUS);
                    }
                    let mut part = r.shrink(6.0, 4.0);
                    let (icon, color) = mark(notice);
                    ui.icon(part.left(24.0).top(19.0), icon, 15.0, color);
                    let times = if notice.times > 1 {
                        format!("{} times, ", notice.times)
                    } else {
                        String::new()
                    };
                    let when = format!("{times}{}", ago(notice.at.elapsed()));
                    let w = ui.width(&when, Face::Plain, t::SMALL);
                    ui.label(
                        part.cut_right(110.0).top(19.0).cut_right(w),
                        &when,
                        Face::Plain,
                        t::SMALL,
                        t::TEXT_OFF,
                    );
                    for line in lines {
                        ui.label(part.top(19.0), line, Face::Plain, t::BODY, t::TEXT_SOFT);
                    }
                    ui.say(me, Role::ListItem, &notice.text, r, |_| {});
                    if touch.clicked {
                        copy = Some(notice.text.to_string());
                    }
                }
            });
        });
        ui.again(5.0); // "2 min ago" goes on
        ui.asks.copy = copy.or(ui.asks.copy.take());
    }

    /// Everything that is being worked on, with a way to stop each.
    pub fn jobs_box(&mut self, ui: &mut Ui, whole: Rect) {
        let id = Id::of("jobs");
        if !ui.is_open(id) {
            return;
        }
        const MOST: usize = 100;
        let mut jobs = self.desk.jobs().oldest(MOST + 1);
        let more = jobs.len() > MOST;
        jobs.truncate(MOST);
        let scripts = self.running();
        let simulates = self.desk.simulating().now;
        let rows = jobs.len() + scripts.len() + usize::from(more) + usize::from(simulates.is_some());
        let area = middle(whole, 560.0, 60.0 + rows.clamp(2, 12) as f32 * 38.0);
        let mut stop_script = None;
        let mut stop = None;
        ui.above(area, |ui| {
            let mut inner = head(ui, area, "Running Jobs");
            if rows == 0 {
                ui.centered(inner, "Nothing is being worked on", Face::Plain, t::BODY, t::TEXT_OFF);
                return;
            }
            inner.h -= 2.0;
            ui.scroll(id, inner, rows as f32 * 38.0, |ui, top| {
                let mut rest = rect(inner.x, top, inner.w - 12.0, rows as f32 * 38.0);
                if let Some(now) = &simulates {
                    let frames = (now.run.last() - now.run.first).max(1) as f32;
                    let much = now.frame.map(|frame| (frame - now.run.first) as f32 / frames);
                    let (name, since) = (crate::simulations::name(now), Some(now.since.elapsed()));
                    if job_row(ui, id.and("simulation"), rest.top(38.0), &name, much, since, true) {
                        self.desk.run("stop_simulating", []);
                    }
                }
                for (whose, run) in &scripts {
                    let much = run.progress.filter(|p| p[1] > 0.0).map(|[at, of]| (at / of) as f32);
                    let (me, since) = (id.and(("script", whose)), Some(run.since.elapsed()));
                    if job_row(ui, me, rest.top(38.0), &run.name, much, since, true) {
                        stop_script = Some(whose.clone());
                    }
                }
                for (i, job) in jobs.iter().enumerate() {
                    let r = rest.top(38.0);
                    let since = Some(job.since());
                    if job_row(ui, id.and(i), r, &job.name, job.progress(), since, !job.must) {
                        stop = Some(job.clone());
                    }
                }
                if more {
                    ui.label(
                        rest.top(38.0),
                        "And more that wait",
                        Face::Plain,
                        t::BODY,
                        t::TEXT_FAINT,
                    );
                }
            });
        });
        ui.again(0.2);
        if let Some(whose) = stop_script {
            self.stop_running(&whose);
        }
        if let Some(job) = stop {
            self.stop_job(&job);
        }
    }

    /// The scripts and add-ons that do something now.
    pub fn running(&self) -> Vec<(Whose, Running)> {
        let script = self.desk.python().running().map(|r| (Whose::Person, r));
        let ai = self.desk.ai().at_work().map(|r| (Whose::Ai, r));
        let addons = self.desk.addons().running().into_iter();
        let addons = addons.map(|(id, r)| (Whose::Addon(id), r));
        script.into_iter().chain(ai).chain(addons).collect()
    }

    pub fn stop_running(&self, whose: &Whose) {
        match whose {
            Whose::Person => self.desk.python().stop(),
            Whose::Addon(id) => self.desk.addons().stop(id),
            Whose::Ai => self.desk.ai().stop(),
        }
    }

    pub fn stop_job(&self, job: &Arc<Job>) {
        job.stop();
        self.desk.tell(&format!("Stopped: {}", job.name), false);
    }

    /// Opens help for what the mouse is on.
    pub fn help(&mut self, ui: &mut Ui) {
        let told = ui.told().map(str::to_owned);
        self.help = match (self.over, told) {
            (Some(command), _) => Some(Help::Command(command)),
            (None, Some(text)) => Some(Help::Text(text)),
            (None, None) => {
                let mut found = None;
                self.in_each(ui, Editor::Nodes, |all, ui, _| {
                    found = found.take().or_else(|| all.node_help(ui))
                });
                found.map(Help::Text)
            }
        };
        if self.help.is_some() {
            ui.ids_of(0, |ui| ui.open_at_mouse(Id::of("help")));
        } else {
            let key = match self
                .chosen
                .key(orrastra_core::command("search").expect("it is in the list"))
            {
                "" => "Search".to_owned(),
                key => format!("Search ({key})"),
            };
            let text =
                format!("Put the mouse on a tool, a node or a setting for help on it. {key} finds everything by name");
            self.desk.note(&text);
        }
    }

    pub fn help_box(&mut self, ui: &mut Ui, whole: Rect) {
        let id = Id::of("help");
        if !ui.is_open(id) {
            self.help = None;
            return;
        }
        let Some(help) = &self.help else { return };
        let (title, lines, command) = match help {
            Help::Text(text) => {
                let mut lines = text.lines().map(str::to_owned);
                (lines.next().unwrap_or_default(), lines.collect(), None)
            }
            Help::Command(c) => {
                let keys: Vec<&str> = self
                    .chosen
                    .keys(c)
                    .iter()
                    .map(|k| &**k)
                    .filter(|k| !k.is_empty())
                    .collect();
                let mut lines = vec![c.help.to_owned()];
                if let Run::Addon(id) = c.run {
                    lines.push(format!("From the add-on {}", self.desk.addons().name(id)));
                }
                lines.extend((c.refuses)(&self.now).map(|why| format!("Not now: {why}")));
                lines.push(match keys.is_empty() {
                    true => "It has no key".to_owned(),
                    false => format!("Key: {}", keys.join(" or ")),
                });
                lines.extend(place_of(c).map(|place| format!("In the menus: {place}")));
                if !c.words.is_empty() {
                    lines.push(format!(
                        "Also found as: {}",
                        c.words.split(' ').collect::<Vec<_>>().join(", ")
                    ));
                }
                lines.push(format!("In scripts: app.{}()", c.id));
                (plain_name(c).to_owned(), lines, Some(*c))
            }
        };
        let w = 420.0f32.min(whole.w - 16.0);
        let lines: Vec<String> = lines.iter().flat_map(|l| wrapped(ui, l, w - 28.0)).collect();
        let h = 62.0 + lines.len() as f32 * 20.0 + if command.is_some() { 38.0 } else { 0.0 };
        let [x, y] = ui.anchor();
        let area = rect(
            (x + 12.0).min(whole.right() - w - 8.0).max(8.0),
            (y + 12.0).min(whole.bottom() - h - 8.0).max(8.0),
            w,
            h,
        );
        let mut change = false;
        ui.above(area, |ui| {
            let mut inner = head(ui, area, &title);
            for line in &lines {
                ui.label(inner.top(20.0), line, Face::Plain, t::BODY, t::TEXT_SOFT);
            }
            if command.is_some() {
                let mut row = inner.cut_bottom(28.0);
                change = ui.button(id.and("key"), row.cut_right(110.0), "Change Key", false);
            }
            ui.say(id, Role::Dialog, &format!("Help: {title}"), area, |n| {
                n.set_value(lines.join("\n"))
            });
        });
        if let (true, Some(command)) = (change, command) {
            self.page_for_key(ui, command);
        }
    }

    /// Which Orrastra this is and on what it runs, for About and for reports.
    fn facts(&self) -> Vec<[String; 2]> {
        let system = format!("{} {}", std::env::consts::OS, std::env::consts::ARCH);
        let card = |text: &str| {
            if text.is_empty() {
                "unknown".to_owned()
            } else {
                text.to_owned()
            }
        };
        vec![
            ["Version".into(), env!("CARGO_PKG_VERSION").into()],
            ["System".into(), system],
            ["Graphics card".into(), card(&self.cards.name)],
            ["Driver".into(), card(&self.cards.driver)],
            ["Work on".into(), format!("{} threads", self.desk.jobs().threads())],
        ]
    }

    /// What someone who looks for a mistake needs. The person's own folder is not named in it.
    pub fn report_text(&self) -> String {
        let mut text = String::from("Orrastra report\n");
        for [name, value] in self.facts() {
            text += &format!("{name}: {value}\n");
        }
        if let Some(broke) = &self.broke {
            text += &format!("\nHow it broke last time:\n{broke}\n");
        }
        text += "\nThe last messages:\n";
        let all = self.desk.messages();
        for notice in &all[all.len().saturating_sub(30)..] {
            text += &format!("{}\n", line_of(notice));
        }
        let log = self.desk.performance();
        text += &format!("\nHow busy the PC was:\n{}", log.text());
        if self.broke.is_some() {
            text += &format!("\nBefore it broke:\n{}\n", log.before());
        }
        match std::env::home_dir().filter(|h| h.components().count() > 1) {
            Some(home) => text.replace(&*home.to_string_lossy(), "(home)"),
            None => text,
        }
    }

    pub fn copy_report(&mut self, ui: &mut Ui) {
        ui.asks.copy = Some(self.report_text());
        self.desk
            .tell("The report is on the clipboard. Nothing was sent", false);
    }

    pub fn about_box(&mut self, ui: &mut Ui, whole: Rect) {
        let id = Id::of("about");
        if !ui.is_open(id) {
            return;
        }
        let facts = self.facts();
        let area = middle(whole, 520.0, 150.0 + facts.len() as f32 * 22.0);
        let mut copy = false;
        ui.above(area, |ui| {
            let mut inner = head(ui, area, "Orrastra");
            for [name, value] in &facts {
                let mut row = inner.top(22.0);
                ui.label(row.left(120.0), name, Face::Plain, t::BODY, t::TEXT_FAINT);
                ui.label(row, value, Face::Plain, t::BODY, t::TEXT);
                ui.say(id.and(name), Role::Label, &format!("{name}: {value}"), row, |_| {});
            }
            inner.top(6.0);
            let free = "Free software, GPL-3.0 or later: github.com/ArcNyteCreations/orrastra";
            ui.label(inner.top(22.0), free, Face::Plain, t::SMALL, t::TEXT_FAINT);
            copy = ui.button(
                id.and("copy"),
                inner.cut_bottom(30.0).cut_right(120.0),
                "Copy Report",
                false,
            );
        });
        if copy {
            ui.shut();
            self.copy_report(ui);
        }
    }

    /// At the start after Orrastra broke.
    pub fn broke_box(&mut self, ui: &mut Ui, whole: Rect) {
        let id = Id::of("broke");
        if self.broke_new && !ui.something_open() {
            self.broke_new = false;
            ui.open(id, whole);
        }
        if !ui.is_open(id) {
            return;
        }
        let area = middle(whole, 520.0, 136.0);
        let mut answer = None;
        ui.above(area, |ui| {
            let mut inner = head(ui, area, "Orrastra broke last time");
            let more = "A report says how. It helps to find the mistake. Nothing is sent by itself.";
            ui.label(inner.top(22.0), more, Face::Plain, t::BODY, t::TEXT_FAINT);
            let mut row = inner.cut_bottom(30.0);
            if ui.button(id.and("copy"), row.cut_right(120.0), "Copy Report", true) || ui.key("Return") {
                answer = Some(true);
            }
            row.cut_right(8.0);
            if ui.button(id.and("close"), row.cut_right(90.0), "Close", false) {
                answer = Some(false);
            }
        });
        if let Some(copy) = answer {
            ui.shut();
            if copy {
                self.copy_report(ui);
            }
        }
    }
}

/// The frame of a box and its title. Gives what is left inside.
pub fn head(ui: &mut Ui, area: Rect, title: &str) -> Rect {
    ui.framed(area, t::PANEL, t::EDGE, t::PANEL_RADIUS);
    let mut inner = area.inside(14.0);
    ui.label(inner.top(24.0), title, Face::Strong, t::TITLE, t::TEXT);
    inner.top(4.0);
    inner
}

/// One job. True when it is to stop.
fn job_row(ui: &mut Ui, id: Id, r: Rect, name: &str, much: Option<f32>, since: Option<Duration>, stops: bool) -> bool {
    let mut row = r.shrink(0.0, 4.0);
    let stop = row.cut_right(70.0);
    row.cut_right(10.0);
    let mut line = row.top(20.0);
    let much = much.map(|m| m.clamp(0.0, 1.0));
    let told = much.map_or(String::new(), |m| format!("{:.0} %   ", (m * 100.0).floor()));
    let told = told + &since.map_or(String::new(), time);
    let w = ui.width(&told, Face::Plain, t::SMALL);
    ui.label(line.cut_right(w), &told, Face::Plain, t::SMALL, t::TEXT_FAINT);
    ui.label(line, name, Face::Plain, t::BODY, t::TEXT);
    let bar = rect(row.x, row.y + 3.0, row.w, 3.0);
    ui.fill(bar, t::INPUT, 1.5);
    if let Some(much) = much {
        ui.fill(rect(bar.x, bar.y, bar.w * much, bar.h), t::FILL, 1.5);
    }
    if stops {
        return ui.button(id, stop, "Stop", false);
    }
    ui.centered(stop, "Has to end", Face::Plain, t::SMALL, t::TEXT_OFF);
    false
}

/// "1:05"
pub fn time(d: Duration) -> String {
    match d.as_secs() {
        s @ 0..60 => format!("{s} s"),
        s => format!("{}:{:02} min", s / 60, s % 60),
    }
}

pub fn ago(d: Duration) -> String {
    match d.as_secs() {
        0..10 => "now".into(),
        s @ 10..60 => format!("{} s ago", s / 10 * 10),
        s @ 60..3600 => format!("{} min ago", s / 60),
        s => format!("{} h ago", s / 3600),
    }
}

fn line_of(notice: &Notice) -> String {
    let bad = if notice.bad { "Error: " } else { "" };
    let times = if notice.times > 1 {
        format!(" ({} times)", notice.times)
    } else {
        String::new()
    };
    format!("{}: {bad}{}{times}", ago(notice.at.elapsed()), notice.text)
}

fn mark(notice: &Notice) -> (&'static str, Color) {
    match () {
        () if notice.bad => ("error", t::WARNING),
        () if notice.note => ("info", t::TEXT_SOFT),
        () => ("checkmark", t::GOOD),
    }
}

/// Text in lines no wider than this.
pub fn wrapped(ui: &mut Ui, text: &str, width: f32) -> Vec<String> {
    let mut lines = vec![];
    for part in text.lines() {
        let mut line = String::new();
        for word in part.split(' ') {
            let longer = if line.is_empty() {
                word.to_owned()
            } else {
                format!("{line} {word}")
            };
            if !line.is_empty() && ui.width(&longer, Face::Plain, t::BODY) > width {
                lines.push(std::mem::replace(&mut line, word.to_owned()));
            } else {
                line = longer;
            }
        }
        lines.push(line);
    }
    lines
}
