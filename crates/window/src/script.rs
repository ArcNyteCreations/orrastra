// SPDX-License-Identifier: GPL-3.0-or-later
//! The place to write scripts, with what they print, a console, everything that was done as Python, and help for each tool.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use orrastra_core::{
    Allow, CONSOLE, EXAMPLES, Editor, FoundKind, LineKind, Offered, Page, commands, complete, help, lines,
    scene_scripts, search,
};
use orrastra_scene::Name;
use orrastra_ui::accesskit::Role;
use orrastra_ui::{Code, CodeLook, Color, Face, Id, Item, Rect, TextField, Typed, Ui, rect, theme as t};

use crate::panels::LEAD;
use crate::{File, Inside};

const FIRST: &str = "# Runs beside the window. All it does is one step to undo.\nfor i in range(5):\n    app.add_cube()\n    app.move(by=[i * 1.5, 0, 0])\nprint(len(app.list_nodes()), \"nodes\")\n";

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Beside {
    #[default]
    Output,
    /// What was done, as Python.
    Done,
    Help,
}

/// What the window keeps of the scripts. Their texts are kept by the core.
#[derive(Default)]
pub struct Scripting {
    pages: HashMap<u64, (Name, Code)>,
    beside: Beside,
    output: Code,
    only_bad: bool,
    /// How the output was when it was put there.
    printed: u64,
    done: Code,
    /// The version of the scene `done` was made from.
    done_of: Option<(u64, usize)>,
    help: Code,
    help_of: String,
    /// Letters that fit beside each other in it.
    help_wide: usize,
    query: String,
    /// The line of the console, and how far back in what was typed before.
    line: String,
    back: usize,
    find: Option<[String; 2]>,
    looked: Option<Instant>,
    /// What the list of completions is for, and how many letters of it are there.
    offers: Option<(Id, usize, Vec<Offered>)>,
    /// A line to show in the editor, once.
    go_to: Option<usize>,
}

impl Scripting {
    /// What is selected in the page that is open.
    pub fn selected(&self, id: u64) -> String {
        self.pages.get(&id).map(|(_, c)| c.selected()).unwrap_or_default()
    }
}

impl Inside {
    pub fn python(&mut self, ui: &mut Ui, mut area: Rect) {
        ui.fill(area, t::PANEL, t::PANEL_RADIUS);
        let scripts = self.desk.scripts().clone();
        if scripts.fresh() {
            scripts.add("First Script", FIRST);
        }
        // other programs write the same files
        let now = Instant::now();
        if self.scripting.looked.is_none_or(|l| now - l > Duration::from_secs(2)) {
            self.scripting.looked = Some(now);
            if scripts.pages().iter().any(|p| p.file.is_some()) {
                scripts.look(&self.desk);
            }
        }
        if scripts.pages().iter().any(|p| p.file.is_some()) {
            ui.again(2.0);
        }
        let mut bar = area.top(38.0).shrink(8.0, 5.0);
        bar.left(LEAD - 8.0);
        let mut area = area.shrink(8.0, 0.0);
        area.cut_bottom(8.0);
        let (code, mut right);
        if area.w < 600.0 {
            // too narrow for two beside each other
            code = area.top(area.h * 0.55);
            right = area.top(38.0).shrink(0.0, 5.0);
        } else {
            code = area.left(area.w * 0.58);
            area.left(8.0);
            right = bar.cut_right(area.w);
            bar.cut_right(8.0);
        }
        self.pages(ui, bar);
        self.editor(ui, code);

        for (beside, name) in [
            (Beside::Output, "Output"),
            (Beside::Done, "Commands"),
            (Beside::Help, "Tool Help"),
        ] {
            let wide = ui.width(name, Face::Plain, t::BODY) + 24.0;
            if ui.state_button(
                Id::of(("beside", name)),
                right.left(wide),
                name,
                self.scripting.beside == beside,
            ) {
                self.scripting.beside = beside;
            }
            right.left(4.0);
        }
        if right.w < 190.0 {
            // what goes with each of them gets a line of its own
            right = area.top(28.0);
            area.top(5.0);
        }
        match self.scripting.beside {
            Beside::Output => self.output(ui, right, area),
            Beside::Done => self.done(ui, right, area),
            Beside::Help => self.tool_help(ui, right, area),
        }
    }

    /// A tab for each script, and what can be done with them.
    fn pages(&mut self, ui: &mut Ui, mut bar: Rect) {
        let scripts = self.desk.scripts().clone();
        let (pages, active) = (scripts.pages(), scripts.active().map_or(0, |p| p.id));
        let on = self.desk.python().running().is_some();
        if ui.button(Id::of("stop"), bar.cut_right(56.0), "Stop", on) {
            self.go(ui, "stop_script");
        }
        bar.cut_right(4.0);
        let some = !self.scripting.selected(active).is_empty();
        let (name, id) = if some {
            ("Run Selection", "run_selection")
        } else {
            ("Run", "run_script")
        };
        let w = ui.width(name, Face::Plain, t::BODY) + 26.0;
        let r = bar.cut_right(w);
        if ui.button(Id::of("run"), r, name, false) {
            self.go(ui, id);
        }
        let keys = orrastra_core::command(id).map_or("", |c| self.chosen.key(c));
        let help = format!("{name}   {keys}\nEach run begins without the variables of the last");
        ui.tip(Id::of("run"), r, ui.over(r), &help);
        bar.cut_right(8.0);

        let (more, menu) = (bar.cut_right(30.0), Id::of("new script"));
        if ui.button(menu, more, "+", false) {
            ui.open(menu, more);
        }
        let here = scene_scripts(&self.now.scene);
        let mut items = vec![
            ("New Script", false),
            ("Open Script...", false),
            ("From the Console", false),
        ];
        items.extend(EXAMPLES.iter().enumerate().map(|(i, (n, _))| (*n, i == 0)));
        items.extend(here.iter().enumerate().map(|(i, k)| (&*k.name, i == 0)));
        let shown: Vec<Item> = items
            .iter()
            .enumerate()
            .map(|(i, (text, line))| Item {
                text,
                line: *line,
                help: match i {
                    0 | 1 => "",
                    2 => "All the console was given, as a script",
                    i if i < 3 + EXAMPLES.len() => "An example to begin with",
                    i => match &*here[i - 3 - EXAMPLES.len()].when {
                        "opened" => "Kept in this scene, and runs when it is opened",
                        "saved" => "Kept in this scene, and runs when it is saved",
                        "before_render" => "Kept in this scene, and runs before it is rendered",
                        "frame" => "Kept in this scene, and runs before each picture of a render",
                        "after_render" => "Kept in this scene, and runs after it was rendered",
                        _ => "Kept in this scene",
                    },
                },
                ..Item::default()
            })
            .collect();
        match ui.menu(menu, &shown) {
            Some(0) => self.go(ui, "new_script"),
            Some(1) => self.go(ui, "open_script"),
            Some(2) => scripts.add("Console", &scripts.console()),
            Some(i) => match i.checked_sub(3 + EXAMPLES.len()) {
                None => scripts.add(EXAMPLES[i - 3].0, EXAMPLES[i - 3].1),
                Some(i) => scripts.add(&here[i].name, &here[i].code),
            },
            None => {}
        }
        bar.cut_right(6.0);

        let wide = (bar.w / pages.len().max(1) as f32).clamp(40.0, 180.0);
        for page in &pages {
            let r = bar.left(wide);
            let r = rect(r.x, r.y, r.w - 4.0, r.h);
            let me = Id::of(("page", page.id));
            let (mut inner, close) = (r, me.and("close"));
            let shut = inner.cut_right(22.0);
            let touch = ui.press(me, inner);
            let picked = page.id == active;
            match () {
                () if picked => ui.framed(r, t::LATCH, t::AMBER, t::RADIUS),
                () if touch.hover => ui.fill(r, t::BUTTON_HOVER, t::RADIUS),
                () => ui.fill(r, t::BUTTON, t::RADIUS),
            }
            let star = if page.unsaved && page.file.is_some() { "*" } else { "" };
            let name = format!("{star}{}", page.name);
            ui.label(inner.shrink(8.0, 0.0), &name, Face::Plain, t::BODY, t::TEXT);
            let file = page.file.as_ref().map(|f| f.display().to_string());
            let file = file.unwrap_or("It has no file, and is kept until you close it".into());
            ui.tip(me, r, touch.hover, &format!("{}\n{file}", page.name));
            ui.say(me, Role::Tab, &page.name, inner, |n| {
                n.add_action(orrastra_ui::accesskit::Action::Click);
                n.set_selected(picked);
            });
            if touch.clicked {
                scripts.pick(page.id);
            }
            if ui.tool(
                close,
                shut.center(20.0, 20.0),
                "cancel",
                "Close\nOpen Closed Script brings it back",
                false,
                None,
            ) {
                scripts.close(page.id);
            }
        }
    }

    fn editor(&mut self, ui: &mut Ui, mut area: Rect) {
        let scripts = self.desk.scripts().clone();
        let pages = scripts.pages();
        self.scripting.pages.retain(|id, _| pages.iter().any(|p| p.id == *id));
        let Some(page) = scripts.active() else {
            ui.framed(area, t::INPUT, t::EDGE, t::RADIUS);
            let text = "No script is open. + begins one";
            ui.centered(area, text, Face::Plain, t::BODY, t::TEXT_FAINT);
            return;
        };
        if page.other {
            self.changed_elsewhere(ui, area.top(34.0), &page);
            area.top(4.0);
        }
        let id = Id::of(("code", page.id));
        let (find, go) = (ui.key("Ctrl+F"), ui.key("Ctrl+G"));
        if (ui.focus == Some(id) || self.scripting.find.is_some()) && (find || go) {
            let picked = self.scripting.selected(page.id);
            let find = self.scripting.find.get_or_insert_default();
            if go {
                find[0] = ":".into();
            } else if !picked.is_empty() && !picked.contains('\n') {
                find[0] = picked;
            }
            ui.begin_typing(Id::of("find"), &find[0], !go);
        }
        if self.scripting.find.is_some() {
            let bar = area.cut_bottom(34.0);
            area.cut_bottom(4.0);
            self.find_bar(ui, bar, page.id);
        }
        // a text that came from elsewhere is one step to undo, like any other
        let (text, code) = self
            .scripting
            .pages
            .entry(page.id)
            .or_insert_with(|| (page.text.clone(), Code::new(&page.text)));
        if !std::sync::Arc::ptr_eq(text, &page.text) {
            if *code.text() != *page.text {
                code.set(&page.text);
            }
            *text = page.text.clone();
        }
        let mistake = self.desk.python().mistake().filter(|m| *m.file == *page.name);
        let wrong = mistake.as_ref().map(|m| m.line).filter(|l| *l > 0);
        if let Some(line) = self.scripting.go_to.take() {
            code.go_to(line);
            ui.focus = Some(id);
        }
        let how = CodeLook {
            label: "Python code",
            numbers: true,
            wrong,
            fixed: false,
        };
        let did = ui.code(id, area, code, how);
        if did.changed {
            let new: Name = code.text().into();
            *text = new.clone();
            scripts.write(page.id, new);
        }
        if let (Some(m), true) = (mistake, ui.over(area)) {
            ui.tip(
                id.and("wrong"),
                area,
                wrong.is_some(),
                &format!("Line {}\n{}", m.line, m.why),
            );
        }
        if ui.focus == Some(id) && ui.key("Ctrl+Space") {
            let at = code.cursor();
            let before = code.lines()[at.line][..at.at].to_owned();
            self.offer(ui, id, &before, area);
        }
        if let Some((typed, text)) = self.chosen_offer(ui, id)
            && let Some((held, code)) = self.scripting.pages.get_mut(&page.id)
        {
            code.complete(typed, &text);
            let new: Name = code.text().into();
            *held = new.clone();
            scripts.write(page.id, new);
        }
    }

    fn changed_elsewhere(&mut self, ui: &mut Ui, bar: Rect, page: &Page) {
        ui.framed(bar, t::LATCH, t::AMBER, t::RADIUS);
        let mut bar = bar.shrink(8.0, 4.0);
        let scripts = self.desk.scripts().clone();
        let id = Id::of("elsewhere");
        if ui.button(id.and("mine"), bar.cut_right(130.0), "Save Mine Over It", false)
            && let Err(e) = scripts.save(&self.desk, page.id, None, true)
        {
            self.desk.tell(&format!("{e:#}"), true);
        }
        bar.cut_right(4.0);
        if ui.button(id.and("theirs"), bar.cut_right(110.0), "Take the File", false) {
            scripts.take_file(&self.desk, page.id);
        }
        bar.cut_right(8.0);
        let text = format!("Another program has changed {}, and so did you", page.name);
        ui.label(bar, &text, Face::Plain, t::BODY, t::TEXT);
        ui.say(id, Role::Alert, &text, bar, |_| {});
    }

    fn find_bar(&mut self, ui: &mut Ui, mut bar: Rect, page: u64) {
        let Some([mut what, mut with]) = self.scripting.find.clone() else {
            return;
        };
        ui.framed(bar, t::CARD, t::EDGE, t::RADIUS);
        bar = bar.shrink(4.0, 4.0);
        let (mut next, mut back, mut one, mut all, mut over) = (ui.key("F3"), ui.key("Shift+F3"), false, false, false);
        let wide = (bar.w - 330.0).max(60.0) / 2.0;
        match ui.text_field(
            Id::of("find"),
            bar.left(wide),
            &what,
            TextField::code("Find, or :12 for a line"),
        ) {
            Some(Typed::Now(text) | Typed::Done(text)) => what = text,
            Some(Typed::Enter(text)) => {
                what = text;
                next = true;
            }
            Some(Typed::Back(_)) => over = true,
            None => {}
        }
        bar.left(4.0);
        match ui.text_field(
            Id::of("replace"),
            bar.left(wide),
            &with,
            TextField::code("Replace with"),
        ) {
            Some(Typed::Now(text) | Typed::Done(text)) => with = text,
            Some(Typed::Enter(text)) => {
                with = text;
                one = true;
            }
            Some(Typed::Back(_)) => over = true,
            None => {}
        }
        for (name, w, on) in [
            ("Back", 50.0, &mut back),
            ("Next", 50.0, &mut next),
            ("Replace", 70.0, &mut one),
            ("Replace All", 90.0, &mut all),
            ("Close", 50.0, &mut over),
        ] {
            bar.left(4.0);
            *on |= ui.button(Id::of(("find", name)), bar.left(w), name, false);
        }
        let desk = self.desk.clone();
        if let Some((held, code)) = self.scripting.pages.get_mut(&page) {
            let mut found = true;
            let line = what.strip_prefix(':').and_then(|l| l.trim().parse().ok());
            match () {
                () if next && line.is_some() => {
                    code.go_to(line.unwrap_or(1));
                    over = true;
                }
                () if all => desk.tell(&format!("Replaced {}", code.replace_all(&what, &with)), false),
                () if one => drop(code.replace_next(&what, &with)),
                () if back => found = code.find(&what, true),
                () if next => found = code.find(&what, false),
                () => {}
            }
            if !found {
                desk.tell(&format!("There is no {what} in this script"), true);
            }
            if one || all {
                let new: Name = code.text().into();
                *held = new.clone();
                desk.scripts().write(page, new);
            }
        }
        if (next || back || one) && !over {
            ui.begin_typing(
                Id::of(if one { "replace" } else { "find" }),
                if one { &with } else { &what },
                true,
            );
        }
        self.scripting.find = (!over).then_some([what, with]);
        if over {
            ui.focus = Some(Id::of(("code", page)));
        }
    }

    fn output(&mut self, ui: &mut Ui, mut bar: Rect, mut area: Rect) {
        if ui.button(Id::of("clear output"), bar.cut_right(52.0), "Clear", false) {
            self.go(ui, "clear_output");
        }
        bar.cut_right(4.0);
        if ui.button(Id::of("copy output"), bar.cut_right(66.0), "Copy All", false) {
            ui.asks.copy = Some(self.desk.python().output());
        }
        bar.cut_right(4.0);
        let bad = self.scripting.only_bad;
        if ui.state_button(Id::of("only errors"), bar.cut_right(56.0), "Errors", bad) {
            self.scripting.only_bad = !bad;
            self.scripting.printed = u64::MAX;
            ui.again(0.0);
        }
        self.console(ui, area.cut_bottom(30.0));
        area.cut_bottom(4.0);

        let changes = self.desk.python().changes();
        let id = Id::of("log");
        if self.scripting.printed != changes {
            self.scripting.printed = changes;
            let (mut lines, left_out) = self.desk.python().log();
            if self.scripting.only_bad {
                lines.retain(|l| l.kind == LineKind::Bad);
            }
            let color = |k: LineKind| match k {
                LineKind::Printed => t::TEXT_SOFT,
                LineKind::Bad => t::ERROR,
                LineKind::Begin => t::CYAN,
                LineKind::Note => t::TEXT_OFF,
            };
            let last = lines.len();
            let top = (left_out > 0).then(|| (format!("{left_out} older lines are gone"), t::TEXT_OFF));
            let lines = lines.into_iter().map(|l| (l.text.to_string(), color(l.kind)));
            self.scripting.output = Code::read(top.into_iter().chain(lines));
            self.scripting.output.go_to(last + usize::from(left_out > 0));
        }
        let how = CodeLook {
            label: "What Python printed",
            fixed: true,
            ..CodeLook::default()
        };
        let did = ui.code(id, area, &mut self.scripting.output, how);
        // a line of a trace leads to where it was
        if let Some(line) = did.twice.and_then(|i| self.scripting.output.lines().get(i))
            && let Some((file, line)) = place_in(line)
        {
            let scripts = self.desk.scripts().clone();
            if let Some(page) = scripts.pages().iter().find(|p| *p.name == *file) {
                scripts.pick(page.id);
                self.scripting.go_to = Some(line);
                ui.again(0.0);
            }
        }
        if self.desk.python().running().is_some() {
            ui.again(0.1);
        }
    }

    /// One line of Python at a time, with the variables of the lines before.
    fn console(&mut self, ui: &mut Ui, mut bar: Rect) {
        let id = Id::of("console");
        ui.label(bar.left(28.0), ">>>", Face::Mono, t::BODY, t::CYAN);
        let scripts = self.desk.scripts().clone();
        let typing = ui.typing(id);
        if typing && !ui.something_open() {
            let all = scripts.lines();
            for (key, by) in [("Up", 1i32), ("Down", -1)] {
                if ui.key(key) && !all.is_empty() {
                    let back = (self.scripting.back as i32 + by).clamp(0, all.len() as i32) as usize;
                    self.scripting.back = back;
                    self.scripting.line = if back == 0 {
                        String::new()
                    } else {
                        all[all.len() - back].to_string()
                    };
                    ui.begin_typing(id, &self.scripting.line, false);
                }
            }
            if ui.key("Tab") || ui.key("Ctrl+Space") {
                let line = self.scripting.line.clone();
                self.offer(ui, id, &line, bar);
            }
        }
        let how = TextField::code("A line of Python. Tab completes, Up brings back");
        match ui.text_field(id, bar, &self.scripting.line, how) {
            Some(Typed::Now(text) | Typed::Done(text)) => self.scripting.line = text,
            Some(Typed::Back(_)) => self.scripting.line.clear(),
            Some(Typed::Enter(text)) => {
                self.scripting.back = 0;
                if self.desk.python().running().is_some() {
                    self.desk.tell("A script is still running. Stop it first", true);
                    self.scripting.line = text;
                } else if !text.trim().is_empty() {
                    scripts.remember(&text);
                    self.desk.run(
                        "run_script",
                        [
                            ("code", text.as_str().into()),
                            ("name", CONSOLE.into()),
                            ("keep", true.into()),
                        ],
                    );
                    self.scripting.line.clear();
                }
                ui.begin_typing(id, &self.scripting.line, false);
            }
            None => {}
        }
        if let Some((typed, text)) = self.chosen_offer(ui, id) {
            let line = &mut self.scripting.line;
            line.truncate(line.len() - typed);
            line.push_str(&text);
            ui.begin_typing(id, line, false);
        }
    }

    /// Opens the list of what this line, up to the cursor, can go on with.
    fn offer(&mut self, ui: &mut Ui, id: Id, before: &str, by: Rect) {
        let (typed, all) = complete(before, &self.now.scene);
        if all.is_empty() {
            self.desk.note("Nothing fits here");
            return;
        }
        ui.open(id.and("offers"), rect(by.x + 8.0, by.y, 0.0, by.h.min(30.0)));
        self.scripting.offers = Some((id, typed, all));
    }

    /// How many letters go, and what comes in their place.
    fn chosen_offer(&mut self, ui: &mut Ui, id: Id) -> Option<(usize, String)> {
        let (of, typed, all) = self.scripting.offers.as_ref().filter(|o| o.0 == id)?;
        let items: Vec<Item> = all
            .iter()
            .map(|c| Item {
                text: c.text.trim_end_matches(['(', '\'', '"']),
                help: &c.help,
                ..Item::default()
            })
            .collect();
        let menu = of.and("offers");
        let chosen = ui.menu(menu, &items).map(|i| (*typed, all[i].text.clone()));
        if !ui.is_open(menu) {
            self.scripting.offers = None;
        }
        chosen
    }

    /// The history as Python, to copy or to make a script of.
    fn done(&mut self, ui: &mut Ui, mut bar: Rect, area: Rect) {
        let history = self.desk.history();
        let version = (self.now.version, history.done.len());
        if self.scripting.done_of != Some(version) {
            self.scripting.done_of = Some(version);
            let all = lines(&history, &self.now.scene);
            let last = all.len();
            self.scripting.done = Code::new(&all.join("\n"));
            self.scripting.done.go_to(last);
        }
        let picked = self.scripting.done.selected();
        let text = if picked.is_empty() {
            self.scripting.done.text()
        } else {
            picked
        };
        if ui.button(Id::of("done to script"), bar.cut_right(86.0), "New Script", false) && !text.is_empty() {
            self.desk.scripts().add("What I Did", &format!("{text}\n"));
        }
        bar.cut_right(4.0);
        if ui.button(Id::of("copy done"), bar.cut_right(52.0), "Copy", false) {
            ui.asks.copy = Some(text);
        }
        let how = CodeLook {
            label: "What was done, as Python",
            fixed: true,
            ..CodeLook::default()
        };
        ui.code(Id::of("done"), area, &mut self.scripting.done, how);
    }

    /// What each tool does and takes.
    fn tool_help(&mut self, ui: &mut Ui, bar: Rect, mut area: Rect) {
        if let Some(Typed::Now(text) | Typed::Done(text) | Typed::Enter(text)) = ui.text_field(
            Id::of("help query"),
            bar,
            &self.scripting.query,
            TextField::code("Search the tools"),
        ) {
            self.scripting.query = text;
        }
        let query = self.scripting.query.to_lowercase();
        // by what scripts call them first, then by the words people use
        let mut all: Vec<_> = commands().iter().filter(|c| c.id.contains(&query)).copied().collect();
        for (_, found) in search(&self.scripting.query, &self.chosen) {
            if let FoundKind::Command(command) = found.what
                && all.iter().all(|c| c.id != command.id)
            {
                all.push(command);
            }
        }
        let list = area.left(area.w * 0.4);
        area.left(6.0);
        ui.framed(list, t::INPUT, t::EDGE, t::RADIUS);
        let inner = list.inside(3.0);
        if all.is_empty() {
            ui.centered(list, "No tool fits", Face::Plain, t::BODY, t::TEXT_OFF);
        }
        ui.scroll(Id::of("help list"), inner, all.len() as f32 * 22.0, |ui, top| {
            for (i, c) in all.iter().enumerate() {
                let r = rect(inner.x, top + i as f32 * 22.0, inner.w - 8.0, 22.0);
                if r.bottom() < inner.y || r.y > inner.bottom() {
                    continue;
                }
                let me = Id::of(("help", c.id));
                let touch = ui.touch(me, r);
                let on = self.scripting.help_of == c.id;
                if on || touch.hover {
                    ui.fill(r, if on { t::ROW_PICKED } else { t::ROW_HOVER }, t::RADIUS);
                }
                ui.label(r.shrink(6.0, 0.0), c.id, Face::Mono, t::SMALL, t::TEXT);
                ui.say(me, Role::ListItem, c.id, r, |_| {});
                if touch.clicked {
                    self.show_help(c.id);
                }
            }
        });
        let wide = (area.w / ui.width("m", Face::Mono, t::BODY)) as usize;
        let wide = wide.saturating_sub(3).max(20);
        if self.scripting.help_wide != wide {
            self.scripting.help_wide = wide;
            let command = orrastra_core::command(&self.scripting.help_of);
            self.scripting.help = Code::read(command.map(|c| folded(&help(c), wide)).unwrap_or_default().into_iter());
        }
        let how = CodeLook {
            label: "What the tool does",
            fixed: true,
            ..CodeLook::default()
        };
        ui.code(Id::of("help text"), area, &mut self.scripting.help, how);
    }

    pub fn show_help(&mut self, id: &str) {
        self.scripting.help_of = id.into();
        self.scripting.help_wide = 0;
        self.scripting.beside = Beside::Help;
    }

    /// Says that the scene has scripts that would run by themselves, and asks.
    pub fn trust_bar(&mut self, ui: &mut Ui, rest: &mut Rect) {
        let waiting = self.desk.waiting();
        if waiting.is_empty() {
            return;
        }
        let bar = rest.top(38.0);
        rest.top(3.0);
        ui.framed(bar, t::LATCH, t::AMBER, t::PANEL_RADIUS);
        let mut bar = bar.shrink(8.0, 5.0);
        let id = Id::of("trust");
        for (name, w, how) in [
            ("Keep Off", 76.0, Allow::No),
            ("Always Allow", 104.0, Allow::Always),
            ("Allow This Time", 122.0, Allow::Once),
        ] {
            if ui.button(id.and(name), bar.cut_right(w), name, false) {
                self.desk.allow(how);
            }
            bar.cut_right(4.0);
        }
        if ui.button(id.and("read"), bar.cut_right(60.0), "Read", false) {
            for script in waiting.iter() {
                self.desk.scripts().add(&script.name, &script.code);
            }
            self.layout.show(&[Editor::Python], true);
        }
        bar.cut_right(8.0);
        ui.icon(bar.left(24.0), "error", 16.0, t::WARNING);
        let names: Vec<&str> = waiting.iter().map(|k| &*k.name).collect();
        let text = match names.len() {
            1 => format!(
                "This scene has a script that runs by itself: {}. It does not run yet",
                names[0]
            ),
            n => format!(
                "This scene has {n} scripts that run by themselves: {}. They do not run yet",
                names.join(", ")
            ),
        };
        ui.label(bar, &text, Face::Plain, t::BODY, t::TEXT);
        ui.say(id, Role::Alert, &text, bar, |_| {});
    }

    /// Runs the page that is open, or what is selected in it.
    pub fn run_page(&mut self, selection: bool) {
        let Some(page) = self.desk.scripts().active() else {
            self.desk.tell("No script is open", true);
            return;
        };
        let mut code = page.text.to_string();
        if selection {
            code = self.scripting.selected(page.id);
            if code.is_empty()
                && let Some((_, open)) = self.scripting.pages.get(&page.id)
            {
                code = open.lines()[open.cursor().line].clone();
            }
            // lines from the middle of something are moved to the edge
            let full = code.lines().filter(|l| !l.trim().is_empty());
            let least = full.map(|l| l.len() - l.trim_start().len()).min().unwrap_or(0);
            let cut: Vec<&str> = code.lines().map(|l| l.get(least..).unwrap_or("")).collect();
            code = cut.join("\n");
        }
        self.scripting.beside = Beside::Output;
        let name = if selection {
            format!("{}, selection", page.name)
        } else {
            page.name.to_string()
        };
        self.desk.run(
            "run_script",
            [("code", code.as_str().into()), ("name", name.as_str().into())],
        );
    }

    /// A command about scripts that needs something of this window first.
    pub fn go_script(&mut self, id: &str) -> bool {
        match id {
            "run_script" => self.run_page(false),
            "open_script" => self.file = Some(File::OpenScript),
            "save_script_as" => self.file = Some(File::SaveScript),
            "save_script" if self.desk.scripts().active().is_some_and(|p| p.file.is_none()) => {
                self.file = Some(File::SaveScript)
            }
            "save_output" => self.file = Some(File::SaveOutput),
            "install_addon" => self.file = Some(File::Addon),
            "new_script" | "open_closed_script" => {
                self.layout.show(&[Editor::Python], true);
                return false;
            }
            _ => return false,
        }
        true
    }
}

/// Text in lines no longer than this many letters. The first line is Python.
fn folded(text: &str, wide: usize) -> Vec<(String, Color)> {
    let mut all = vec![];
    for (i, line) in text.lines().enumerate() {
        let color = if i == 0 { t::CODE_APP } else { t::TEXT_SOFT };
        let room = line.len() - line.trim_start().len();
        let mut now = String::new();
        for word in line.split_inclusive(' ') {
            if now.chars().count() + word.trim_end().chars().count() > wide && !now.trim().is_empty() {
                all.push((std::mem::replace(&mut now, " ".repeat(room + 2)), color));
            }
            now.push_str(word);
        }
        all.push((now, color));
    }
    all
}

/// `File "name", line 3` of a trace.
fn place_in(line: &str) -> Option<(&str, usize)> {
    let (file, rest) = line.trim().strip_prefix("File \"")?.split_once("\", line ")?;
    let number: String = rest.chars().take_while(char::is_ascii_digit).collect();
    Some((file, number.parse().ok()?))
}
