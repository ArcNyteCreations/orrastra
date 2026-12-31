// SPDX-License-Identifier: GPL-3.0-or-later
//! The page with the preferences, the keys and the favorites. It takes the place of the scene until it is left, and is made from
//! the lists in `orrastra_core`: a new preference or command shows here with no code of its own.

use orrastra_core::{Command, Kept, Preference, PreferenceChange, Preferences, commands, plain_name, preferences};
use orrastra_scene::{Kind, Value};
use orrastra_ui::accesskit::Role;
use orrastra_ui::{Face, Id, Item, Rect, TextField, Typed, Ui, half_width, theme as t};

use crate::bars::place_of;
use crate::form::{after, middle, numeric};
use crate::messages::{head, wrapped};
use crate::side::shown_unit;
use crate::{File, Inside};

/// What the page is in the middle of.
#[derive(Default)]
pub struct Page {
    query: String,
    /// Only commands with this key.
    key: Option<String>,
    catches: Option<Catch>,
    /// Why the key that was pressed can't be one.
    why: String,
    /// The command that gets a key, its place among the command's, the key, and all that have it.
    clash: Option<(&'static Command, usize, String, Vec<&'static Command>)>,
    resets: Option<Reset>,
}

/// What the next key is for.
#[derive(Clone, Copy)]
enum Catch {
    Find,
    For(&'static Command, usize),
}

#[derive(Clone, Copy, PartialEq)]
enum Reset {
    All,
    Part(&'static str),
    Keys,
}

enum Line {
    Head(&'static str, Option<Reset>),
    Preference(&'static Preference),
    Command(&'static Command),
    Favorite(&'static Command),
    Note(&'static str),
    /// Which program opens scenes.
    Opens,
    /// Where unsaved work is kept.
    Recovery,
}

const KEYS: &str = "Keys";
const FAVORITES: &str = "Quick Favorites";
const LINE: f32 = 34.0;

/// Whether the page stays when this is done, because it has nothing to do with the scene.
pub fn stays(command: &Command) -> bool {
    let menu = command.menu.map_or("", |m| m.0);
    ["File", "Help"].contains(&menu) || ["preferences", "favorites", "search"].contains(&command.id)
}

/// The sections, in their order.
fn parts() -> Vec<&'static str> {
    let mut all: Vec<&str> = vec![];
    for p in preferences() {
        if !all.contains(&p.part) {
            all.push(p.part);
        }
    }
    all.extend([KEYS, FAVORITES]);
    all
}

impl Inside {
    /// Opens the page where this is.
    pub fn page_for(&mut self, ui: &mut Ui, query: &str) {
        self.look.preferences = true;
        self.page = Page {
            query: query.into(),
            ..Page::default()
        };
        ui.scroll_to(Id::of("preferences"), Rect::default(), 0.0, 0.0);
        ui.again(0.0);
    }

    /// Asks for a key for this command at once.
    pub fn page_for_key(&mut self, ui: &mut Ui, command: &'static Command) {
        self.page_for(ui, plain_name(command));
        self.catch(ui, Catch::For(command, 0));
    }

    fn catch(&mut self, ui: &mut Ui, what: Catch) {
        self.page.catches = Some(what);
        self.page.why.clear();
        ui.focus = None;
        ui.ids_of(0, |ui| ui.open(Id::of("catch key"), Rect::default()));
    }

    pub fn preferences_page(&mut self, ui: &mut Ui, mut area: Rect) {
        ui.fill(area, t::PANEL, t::PANEL_RADIUS);
        let id = Id::of("preferences");
        let mut bar = area.top(52.0).shrink(14.0, 10.0);
        let w = ui.label(bar, "Preferences", Face::Strong, t::TITLE, t::TEXT);
        bar.left(w + 20.0);
        let mut close = false;
        for (name, wide, help) in [
            ("Close", 70.0, ""),
            ("Reset All", 90.0, "Everything as it comes with Orrastra. Asks first"),
            ("Export", 74.0, "Writes them into a file, to take to another PC"),
            (
                "Import",
                74.0,
                "Takes them from a file. What you have now is kept beside it",
            ),
        ] {
            let r = bar.cut_right(wide);
            bar.cut_right(6.0);
            let me = id.and(name);
            let clicked = ui.button(me, r, name, false);
            ui.tip(me, r, ui.over(r), &format!("{name}\n{help}"));
            match name {
                _ if !clicked => {}
                "Close" => close = true,
                "Reset All" => self.ask_reset(ui, Reset::All),
                "Export" => self.file = Some(File::Export),
                _ => self.file = Some(File::Import),
            }
        }
        if bar.w < 330.0 {
            bar = area.top(42.0).shrink(14.0, 0.0);
            bar.cut_bottom(10.0);
        }
        let by_key = bar.cut_right(120.0);
        bar.cut_right(6.0);
        let text = self
            .page
            .key
            .as_ref()
            .map_or("Find by Key".into(), |k| format!("Key: {k}"));
        let me = id.and("by key");
        if ui.button(me, by_key, &text, self.page.key.is_some()) {
            match self.page.key.take() {
                Some(_) => {}
                None => self.catch(ui, Catch::Find),
            }
        }
        ui.tip(
            me,
            by_key,
            ui.over(by_key),
            "Find by Key\nPress a key to see what it does",
        );
        let how = TextField {
            label: "Search preferences and keys",
            face: Face::Plain,
            lines: false,
            framed: true,
        };
        let field = bar.left(bar.w.min(420.0));
        match ui.text_field(id.and("query"), field, &self.page.query, how) {
            Some(Typed::Now(text)) => {
                self.page.query = text;
                self.page.key = None;
                ui.scroll_to(id, area, 0.0, 0.0);
            }
            Some(Typed::Back(_)) => self.page.query.clear(),
            _ => {}
        }

        area.cut_bottom(8.0);
        let lines = self.lines_of_page();
        let mut column = area.left(160.0).shrink(8.0, 0.0);
        for part in parts() {
            let there = lines.iter().position(|l| matches!(l, Line::Head(p, _) if *p == part));
            if ui.button(id.and(("part", part)), column.top(30.0), part, false) {
                if there.is_none() {
                    (self.page.query, self.page.key) = (String::new(), None);
                }
                let place = |l: &Line| matches!(l, Line::Head(p, _) if *p == part);
                let y = self.lines_of_page().iter().position(place).unwrap_or(0) as f32 * LINE;
                ui.scroll_to(id, area, y, y + area.h);
            }
            column.top(4.0);
        }
        area.left(8.0);
        area.cut_right(6.0);
        ui.scroll(id, area, lines.len() as f32 * LINE, |ui, top| {
            for (i, line) in lines.iter().enumerate() {
                let r = Rect {
                    y: top + i as f32 * LINE,
                    h: LINE,
                    w: area.w - 12.0,
                    ..area
                };
                if r.bottom() >= area.y && r.y <= area.bottom() {
                    self.page_line(ui, r, line);
                }
            }
        });
        if close || !ui.something_open() && !ui.is_typing() && ui.key("Escape") {
            self.look.preferences = false;
            ui.again(0.0);
        }
    }

    fn lines_of_page(&self) -> Vec<Line> {
        let query = half_width(&self.page.query);
        let search = orrastra_core::Search::new(&query);
        let fits = |name: &str, more: &str| search.is_empty() || search.rate(name, more).is_some();
        let (chosen, by_key) = (&self.chosen, self.page.key.as_deref());
        let mut lines = vec![];
        for part in parts() {
            let before = lines.len();
            let reset = match part {
                KEYS => {
                    let menus: Vec<&str> = commands().iter().filter_map(|c| c.menu.map(|m| m.0)).collect();
                    let mut all: Vec<_> = commands()
                        .iter()
                        .copied()
                        .filter(|c| c.menu.is_some())
                        .filter(|c| by_key.is_none_or(|k| chosen.keys(c).iter().any(|own| **own == *k)))
                        .filter(|c| fits(c.name, &format!("{} {}", place_of(c).unwrap_or_default(), c.words)))
                        .collect();
                    all.sort_by_key(|c| c.menu.map(|m| (menus.iter().position(|name| *name == m.0), m.1)));
                    lines.extend(all.into_iter().map(Line::Command));
                    let own = commands().iter().any(|c| chosen.has_own_keys(c));
                    own.then_some(Reset::Keys)
                }
                _ if by_key.is_some() => continue,
                FAVORITES => {
                    let all = chosen.favorites();
                    if all.is_empty() && search.is_empty() {
                        let how = "Empty. Right-click any tool or line of a menu to put it in";
                        lines.push(Line::Note(how));
                    }
                    lines.extend(all.into_iter().filter(|c| fits(c.name, FAVORITES)).map(Line::Favorite));
                    None
                }
                _ => {
                    let ours = preferences().iter().filter(|p| p.part == part);
                    let changed = ours.clone().any(|p| chosen.is_changed(&p.setting.id));
                    let more = |p: &Preference| format!("{part} {} {}", p.words, p.setting.help);
                    let ours = ours.filter(|p| fits(&p.setting.name, &more(p)));
                    lines.extend(ours.map(Line::Preference));
                    if cfg!(windows) && part == "System" && fits("Scene Files", "open double click association windows")
                    {
                        lines.push(Line::Opens);
                    }
                    if part == "Files" && fits("Recovery Files", "crash autosave backup folder unsaved") {
                        lines.push(Line::Recovery);
                    }
                    changed.then_some(Reset::Part(part))
                }
            };
            if lines.len() > before {
                lines.insert(before, Line::Head(part, reset));
            }
        }
        if lines.is_empty() {
            lines.push(Line::Note(
                "Nothing fits. A tool can be found by its name, or by its key with the button above",
            ));
        }
        lines
    }

    fn page_line(&mut self, ui: &mut Ui, r: Rect, line: &Line) {
        let id = Id::of("preferences");
        let mut row = r.shrink(8.0, 3.0);
        match line {
            Line::Head(part, reset) => {
                ui.fill(
                    Rect {
                        y: r.bottom() - 2.0,
                        h: 1.0,
                        ..r
                    },
                    t::EDGE,
                    0.0,
                );
                ui.label(row, part, Face::Strong, t::BODY, t::TEXT);
                if let Some(reset) = reset
                    && ui.button(
                        id.and(("reset", part)),
                        row.cut_right(130.0),
                        &format!("Reset {part}"),
                        false,
                    )
                {
                    self.ask_reset(ui, *reset);
                }
            }
            Line::Note(text) => {
                ui.label(row, text, Face::Plain, t::BODY, t::TEXT_FAINT);
            }
            Line::Favorite(c) => {
                let out = row.cut_right(30.0);
                if ui.tool(
                    id.and(("out", c.id)),
                    out,
                    "cancel",
                    "Remove from Quick Favorites",
                    false,
                    None,
                ) {
                    self.favorite(c, false);
                }
                ui.label(row.left(260.0), plain_name(c), Face::Plain, t::BODY, t::TEXT_SOFT);
                ui.label(row, c.help, Face::Plain, t::SMALL, t::TEXT_OFF);
            }
            Line::Preference(p) => self.preference_line(ui, row, p),
            Line::Command(c) => self.keys_line(ui, row, c),
            Line::Recovery => {
                let Some(folders) = self.desk.folders() else { return };
                let folder = folders.local.join("sessions");
                row.left(14.0);
                ui.label(row.left(246.0), "Recovery Files", Face::Plain, t::BODY, t::TEXT_SOFT);
                if ui.button(id.and("recovery"), row.left(140.0), "Show in Folder", false) {
                    self.with_file("show_in_folder", &folder);
                }
                row.left(8.0);
                let text = format!("Unsaved work is kept as you go, in {}", folder.display());
                ui.label(row, &text, Face::Plain, t::SMALL, t::TEXT_OFF);
            }
            Line::Opens => {
                row.left(14.0);
                ui.label(row.left(246.0), "Scene Files", Face::Plain, t::BODY, t::TEXT_SOFT);
                let help = "Double-clicking a scene in Windows opens it in this Orrastra";
                for (name, on) in [("Open Here", true), ("Don't", false)] {
                    if ui.button(id.and(("opens", on)), row.left(110.0), name, false) {
                        self.opens_files = Some(on);
                    }
                    row.left(6.0);
                }
                row.left(8.0);
                ui.label(row, help, Face::Plain, t::SMALL, t::TEXT_OFF);
            }
        }
    }

    fn preference_line(&mut self, ui: &mut Ui, mut row: Rect, p: &'static Preference) {
        let s = &p.setting;
        let me = Id::of("preferences").and(&*s.id);
        let whole = row;
        let changed = self.chosen.is_changed(&s.id);
        self.changed_mark(ui, row.left(14.0), changed);
        ui.label(row.left(246.0), &s.name, Face::Plain, t::BODY, t::TEXT_SOFT);
        let mut field = row.left(row.w.min(240.0));
        let back = field.cut_right(30.0);
        let now = self.chosen.get(&s.id);
        let mut new = None;
        match &s.kind {
            Kind::Switch => {
                let on = now == Value::Bool(true);
                if ui.check(me, field, &s.name, on) {
                    new = Some((!on).into());
                }
            }
            Kind::Number(range) => {
                let x = now.number().unwrap_or_default();
                let how = numeric(range, shown_unit(&self.units, &s.unit));
                if let Some(change) = ui.number(me, field, &s.name, x, &how) {
                    let x = after(x, s.default.number().unwrap_or_default(), change);
                    new = Some(if range.whole { Value::Int(x as i64) } else { x.into() });
                }
            }
            Kind::Choice(all) => {
                let at = all.iter().position(|c| now.text() == Some(c)).unwrap_or(0);
                let items: Vec<Item> = all
                    .iter()
                    .map(|text| Item {
                        text,
                        ..Item::default()
                    })
                    .collect();
                new = ui
                    .choice(me, field, &s.name, &items, at)
                    .map(|i| Value::Text(all[i].clone()));
            }
            Kind::Switches => {
                let mut all = now.list().unwrap_or_default().to_vec();
                let w = (field.w - 8.0) / 3.0;
                for (i, name) in ["X", "Y", "Z"].into_iter().enumerate().take(all.len()) {
                    let on = all[i] == Value::Bool(true);
                    if ui.toggle(me.and(i), field.left(w), name, &format!("{} {name}", s.name), on) {
                        all[i] = (!on).into();
                        new = Some(Value::List(all.as_slice().into()));
                    }
                    field.left(4.0);
                }
            }
            _ if *s.id == *"graphics_card" => new = self.card_choice(ui, me, field, now.text().unwrap_or_default()),
            _ => {
                let how = TextField {
                    label: &s.name,
                    face: Face::Plain,
                    lines: false,
                    framed: true,
                };
                let typed = ui.text_field(me, field, now.text().unwrap_or_default(), how);
                if let Some(Typed::Done(text) | Typed::Enter(text)) = typed {
                    new = Some(text.as_str().into());
                }
            }
        }
        if changed
            && ui.tool(
                me.and("back"),
                back,
                "loop_back",
                "As it comes with Orrastra",
                false,
                None,
            )
        {
            new = Some(s.default.clone());
        }
        row.left(10.0);
        ui.label(row, &s.help, Face::Plain, t::SMALL, t::TEXT_OFF);
        let help = wrapped(ui, &s.help, 420.0).join("\n");
        ui.tip(me, whole, ui.over(whole), &format!("{}\n{help}", s.name));
        // the same as with any setting
        let menu = me.and("menu");
        if !matches!(s.kind, Kind::Number(_)) || !ui.over(field) {
            ui.asks_menu(menu, whole);
        }
        let reset = Item {
            text: "Reset to Default",
            off: (!changed).then_some("It is as it comes with Orrastra"),
            ..Item::default()
        };
        if ui.menu(menu, &[reset]).is_some() {
            new = Some(s.default.clone());
        }
        if let Some(value) = new.filter(|v| s.refuses(v).is_none()) {
            self.desk.prefer([Preferences::set(&s.id, value)]);
        }
    }

    fn card_choice(&mut self, ui: &mut Ui, id: Id, r: Rect, now: &str) -> Option<Value> {
        let automatic = match self.cards.name.as_str() {
            name if now.is_empty() && !name.is_empty() => format!("Automatic: {name}"),
            _ => "Automatic".into(),
        };
        let mut names = vec![automatic.as_str()];
        names.extend(self.cards.all.iter().map(String::as_str));
        let gone = format!("{now} (not here)");
        let at = match now {
            "" => 0,
            _ => names
                .iter()
                .skip(1)
                .position(|n| *n == now)
                .map_or(names.len(), |i| i + 1),
        };
        if at == names.len() {
            names.push(&gone);
        }
        let items: Vec<Item> = names
            .iter()
            .map(|text| Item {
                text,
                ..Item::default()
            })
            .collect();
        let i = ui.choice(id, r, "Graphics Card", &items, at).filter(|i| *i != at)?;
        self.desk
            .note("The graphics card changes when Orrastra is started again");
        Some(if i == 0 {
            "".into()
        } else {
            self.cards.all[i - 1].as_str().into()
        })
    }

    fn changed_mark(&self, ui: &mut Ui, r: Rect, changed: bool) {
        if changed {
            ui.fill(Rect { w: 10.0, ..r }.center(6.0, 6.0), t::AMBER, 3.0);
        }
    }

    fn keys_line(&mut self, ui: &mut Ui, mut row: Rect, c: &'static Command) {
        let me = Id::of("preferences").and(("keys of", c.id));
        let (over, end) = (ui.over(row), row.right());
        if over {
            self.over = Some(c);
            if ui.pressed(orrastra_ui::Button::Right) {
                self.open_own_menu(ui, c);
            }
        }
        let own = self.chosen.has_own_keys(c);
        self.changed_mark(ui, row.left(14.0), own);
        ui.label(row.left(246.0), plain_name(c), Face::Plain, t::BODY, t::TEXT_SOFT);
        if own {
            let back = row.cut_right(30.0);
            if ui.tool(
                me.and("back"),
                back,
                "loop_back",
                "The keys that come with Orrastra",
                false,
                None,
            ) {
                self.usual_keys(c);
            }
        } else {
            row.cut_right(30.0);
        }
        let start = row.x;
        let chosen = self.chosen.clone();
        let keys = chosen.keys(c);
        for (place, key) in keys.iter().enumerate().filter(|(_, k)| !k.is_empty()) {
            let r = row.left((ui.width(key, Face::Plain, t::BODY) + 20.0).max(40.0));
            row.left(4.0);
            let mine = me.and(place);
            if ui.button(mine, r, key, false) {
                self.catch(ui, Catch::For(c, place));
            }
            ui.tip(
                mine,
                r,
                ui.over(r),
                &format!("{}: {key}\nClick to change it or take it away", plain_name(c)),
            );
        }
        let free = keys.iter().position(|k| k.is_empty()).unwrap_or(keys.len());
        let add = row.left(if keys.iter().all(|k| k.is_empty()) { 76.0 } else { 28.0 });
        let text = if add.w > 30.0 { "Add Key" } else { "+" };
        if (over || add.w > 30.0) && ui.button(me.and("add"), add, text, false) {
            self.catch(ui, Catch::For(c, free));
        }
        // under each other, but for commands with many keys
        let x = (start + 250.0).max(row.x + 12.0);
        let row = Rect {
            x,
            w: (end - 30.0 - x).max(0.0),
            ..row
        };
        ui.label(
            row,
            &place_of(c).unwrap_or_default(),
            Face::Plain,
            t::SMALL,
            t::TEXT_OFF,
        );
        ui.say(me, Role::Row, &format!("Keys of {}", plain_name(c)), row, |n| {
            n.set_value(keys.join(" "))
        });
    }

    /// Gives a command the keys that come with Orrastra, but for those the person gave to another one.
    fn usual_keys(&self, c: &'static Command) {
        self.desk.prefer([PreferenceChange::Set(Kept::Keys, c.id.into(), None)]);
        let now = self.desk.preferences();
        for key in c.keys.iter().filter(|k| !now.keys(c).iter().any(|own| **own == ***k)) {
            let mut others = now.with_key(key).map(plain_name);
            if let Some(other) = others.next() {
                let text = format!("{key} stays with {other}, as you gave it that key");
                self.desk.note(&text);
            }
        }
    }

    /// Puts a command among the favorites, or takes it out.
    pub fn favorite(&self, c: &Command, on: bool) {
        let value = on.then_some(Value::Bool(true));
        self.desk
            .prefer([PreferenceChange::Set(Kept::Favorites, c.id.into(), value)]);
    }

    fn ask_reset(&mut self, ui: &mut Ui, what: Reset) {
        self.page.resets = Some(what);
        ui.open(Id::of("reset"), Rect::default());
    }

    /// The boxes over the page.
    pub fn page_boxes(&mut self, ui: &mut Ui, whole: Rect) {
        self.catch_box(ui, whole);
        self.clash_box(ui, whole);
        self.reset_box(ui, whole);
    }

    fn catch_box(&mut self, ui: &mut Ui, whole: Rect) {
        let id = Id::of("catch key");
        let Some(what) = self.page.catches.filter(|_| ui.is_open(id)) else {
            return self.page.catches = None;
        };
        let pressed = ui.keys.iter().position(|k| k.key != "Escape" && !k.is_held());
        if let Some(stroke) = pressed.map(|i| ui.keys.remove(i)) {
            ui.keys.clear();
            let key = stroke.name();
            match what {
                Catch::Find => {
                    self.page.key = Some(key);
                    self.page.query.clear();
                    ui.scroll_to(Id::of("preferences"), Rect::default(), 0.0, 0.0);
                    return ui.shut();
                }
                Catch::For(command, place) => match self.chosen.bind(command, place, &key) {
                    Ok(Ok(change)) => {
                        self.desk.prefer([change]);
                        return ui.shut();
                    }
                    Ok(Err(owners)) => {
                        self.page.clash = Some((command, place, key, owners));
                        return ui.open(Id::of("key clash"), Rect::default());
                    }
                    Err(e) => self.page.why = e.to_string(),
                },
            }
        }
        let (title, now) = match what {
            Catch::Find => ("Press a key to see what it does".into(), String::new()),
            Catch::For(c, place) => {
                let now = self.chosen.keys(c).get(place).cloned().unwrap_or_default();
                (format!("Press the new key for {}", plain_name(c)), now.to_string())
            }
        };
        let area = middle(whole, 460.0, 128.0);
        let mut take = false;
        ui.above(area, |ui| {
            let mut inner = head(ui, area, &title);
            let (text, color) = match self.page.why.as_str() {
                "" if now.is_empty() => (
                    "With Ctrl, Shift or Alt if you like. Escape leaves it".to_owned(),
                    t::TEXT_FAINT,
                ),
                "" => (format!("Now {now}. Escape leaves it so"), t::TEXT_FAINT),
                why => (why.to_owned(), t::WARNING),
            };
            ui.label(inner.top(24.0), &text, Face::Plain, t::BODY, color);
            let mut row = inner.cut_bottom(30.0);
            if ui.button(id.and("cancel"), row.cut_right(90.0), "Cancel", false) {
                ui.shut();
            }
            row.cut_right(8.0);
            take = !now.is_empty() && ui.button(id.and("take"), row.cut_right(150.0), "Take This Key Away", false);
        });
        if let (true, Catch::For(command, place)) = (take, what) {
            ui.shut();
            if let Ok(Ok(change)) = self.chosen.bind(command, place, "") {
                self.desk.prefer([change]);
            }
        }
    }

    fn clash_box(&mut self, ui: &mut Ui, whole: Rect) {
        let id = Id::of("key clash");
        if !ui.is_open(id) {
            self.page.clash = None;
            return;
        }
        let Some((to, place, key, owners)) = &self.page.clash else {
            return;
        };
        let called = |all: &[&Command]| all.iter().map(|c| plain_name(c)).collect::<Vec<_>>().join(" and ");
        let old = self.chosen.keys(to).get(*place).cloned().unwrap_or_default();
        let (gets, loses): (Vec<&Command>, Vec<&Command>) =
            owners.iter().partition(|c| self.chosen.gets_old(c, to, &old));
        let mut then = vec![format!("{} has it then", plain_name(to))];
        if !gets.is_empty() {
            let get = if gets.len() == 1 { "gets" } else { "get" };
            then.push(format!("{} {get} {old}", called(&gets)));
        }
        if !loses.is_empty() {
            let lose = if loses.len() == 1 { "loses" } else { "lose" };
            then.push(format!("{} {lose} it", called(&loses)));
        }
        let does = if gets.is_empty() { "Take It" } else { "Swap" };
        let title = format!("{key} is the key of {}", called(owners));
        let lines = wrapped(ui, &(then.join(", ") + "."), 480.0);
        let area = middle(whole, 500.0, 104.0 + 24.0 * lines.len() as f32);
        let mut swap = None;
        ui.above(area, |ui| {
            let mut inner = head(ui, area, &title);
            for line in &lines {
                ui.label(inner.top(24.0), line, Face::Plain, t::BODY, t::TEXT_FAINT);
            }
            let mut row = inner.cut_bottom(30.0);
            for (name, yes) in [(does, true), ("Cancel", false)] {
                if ui.button(id.and(yes), row.cut_right(100.0), name, yes) {
                    swap = Some(yes);
                }
                row.cut_right(8.0);
            }
        });
        if swap == Some(true) {
            self.desk.prefer(self.chosen.swap(to, *place, key));
        }
        if swap.is_some() {
            ui.shut();
        }
    }

    fn reset_box(&mut self, ui: &mut Ui, whole: Rect) {
        let id = Id::of("reset");
        let Some(what) = self.page.resets.filter(|_| ui.is_open(id)) else {
            return self.page.resets = None;
        };
        let (title, text) = match what {
            Reset::All => (
                "Reset everything?".into(),
                "All preferences, keys and favorites. A copy of what you have now is kept beside the file.",
            ),
            Reset::Keys => (
                "Reset all keys?".into(),
                "Every tool gets the keys that come with Orrastra.",
            ),
            Reset::Part(part) => (
                format!("Reset {part}?"),
                "This section is as it comes with Orrastra then.",
            ),
        };
        const WIDE: f32 = 560.0;
        let lines = wrapped(ui, text, WIDE.min(whole.w - 20.0) - 28.0);
        let area = middle(whole, WIDE, 104.0 + 24.0 * lines.len() as f32);
        let mut answer = None;
        ui.above(area, |ui| {
            let mut inner = head(ui, area, &title);
            for line in &lines {
                ui.label(inner.top(24.0), line, Face::Plain, t::BODY, t::TEXT_FAINT);
            }
            let mut row = inner.cut_bottom(30.0);
            for (name, yes) in [("Reset", true), ("Cancel", false)] {
                if ui.button(id.and(yes), row.cut_right(100.0), name, false) {
                    answer = Some(yes);
                }
                row.cut_right(8.0);
            }
        });
        if answer == Some(true) {
            let changes = match what {
                Reset::All => vec![PreferenceChange::All(Default::default())],
                Reset::Keys => self.chosen.reset(Kept::Keys, None),
                Reset::Part(part) => self.chosen.reset(Kept::Settings, Some(part)),
            };
            self.desk.prefer(changes);
        }
        if answer.is_some() {
            ui.shut();
        }
    }

    /// Takes preferences from a file, or writes them into one.
    pub fn preferences_file(&self, file: File, path: &std::path::Path) {
        let (path, desk) = (path.to_owned(), self.desk.clone());
        let own = self.chosen.clone();
        let text = own.write();
        let said = desk.clone();
        let urgency = orrastra_core::Urgency::Window;
        desk.jobs().start(
            "",
            "Preferences file",
            urgency,
            move |_| {
                if file == File::Export {
                    std::fs::write(&path, text)?;
                    return Ok(None);
                }
                orrastra_core::import(&path, &own).map(Some)
            },
            move |did| match did {
                Ok(None) => said.tell("Your preferences are written into the file", false),
                Ok(Some((change, wrong))) => {
                    said.prefer([change]);
                    said.tell("The preferences of the file are yours now", false);
                    wrong.iter().for_each(|w| said.tell(&format!("Left out: {w}"), true));
                }
                Err(e) => said.tell(&format!("{e:#}"), true),
            },
        );
    }
}

/// What a key did in Blender, for those that do nothing here yet: where it is now, or when it comes.
pub fn blender_key(key: &str) -> Option<&'static str> {
    Some(match key {
        "Tab" => "Edit Mode is not here yet. It comes with editing points and faces",
        "E" | "K" | "Ctrl+B" | "Ctrl+R" => "Editing faces and edges is not here yet",
        "Z" => "The shading is in the Overlays menu, and at the right above the view",
        "P" => "There is no separating yet",
        "Shift+S" => "The 3D cursor is in the View menu: Set 3D Cursor",
        _ => return None,
    })
}
