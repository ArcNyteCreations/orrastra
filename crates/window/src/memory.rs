// SPDX-License-Identifier: GPL-3.0-or-later
//! What Orrastra uses of memory and disk: a word in the bar at the bottom, and a box to see more, set limits and clear.

use orrastra_core::{Job, Limits, size};
use orrastra_nodes::Engine;
use orrastra_scene::{Name, Scene};
use orrastra_ui::accesskit::Role;
use orrastra_ui::{Button, Face, Id, Numeric, Rect, Ui, Unit, What, rect, theme as t};

use crate::form::middle;
use crate::side::title;
use crate::{Inside, Worked};

const GB: f64 = (1u64 << 30) as f64;
const ROWS: usize = 50;

/// What the box with memory and disk holds between pictures.
#[derive(Default)]
pub(crate) struct Memory {
    is_open: bool,
    /// Limits that are being dragged. They count once the mouse lets go, or a drag past little would empty the memory.
    draft: Option<Limits>,
    heavy: Worked<Vec<Heavy>>,
}

/// A result that takes much, in words.
struct Heavy {
    name: String,
    node: Name,
    object: Option<Name>,
    bytes: u64,
    in_memory: u64,
}

/// The results the view needs that take the most.
fn heaviest(scene: &Scene, engine: &Engine) -> Vec<Heavy> {
    let all = engine.biggest("view", ROWS).into_iter().map(|big| {
        let mut objects = scene.objects_of(&big.wanted);
        let object = objects.next().cloned();
        let more = match objects.count() {
            0 => String::new(),
            more => format!(" and {more} more"),
        };
        let made = scene.nodes().get(&big.node).map_or("", |node| title(node));
        let of = object
            .as_ref()
            .map_or(big.wanted.to_string(), |o| scene.label(o).to_string());
        Heavy {
            name: format!("{of}{more}: {made}"),
            node: big.node,
            object,
            bytes: big.bytes,
            in_memory: big.in_memory,
        }
    });
    all.collect()
}

impl Inside {
    /// At the right end of the bar. A click opens the box.
    pub(crate) fn memory_button(&mut self, ui: &mut Ui, bar: &mut Rect) {
        let used = self.desk.use_now();
        let text = format!(
            "memory {} of {}   disk {} of {}",
            size(used.memory),
            size(used.most_memory),
            size(used.disk),
            size(used.most_disk)
        );
        let r = bar.cut_right(ui.width(&text, Face::Mono, t::SMALL) + 16.0);
        let id = Id::of("memory button");
        let touch = ui.press(id, r);
        if touch.hover {
            ui.fill(r.shrink(0.0, 8.0), t::BUTTON, t::RADIUS);
        }
        ui.centered(r, &text, Face::Mono, t::SMALL, t::TEXT_FAINT);
        ui.tip(
            id,
            r,
            touch.hover,
            "Memory and Disk\nWhat Orrastra uses, how much it may, and what takes the most",
        );
        ui.say(id, Role::Button, "Memory and Disk", r, |n| {
            n.add_action(orrastra_ui::accesskit::Action::Click);
        });
        if touch.clicked {
            self.go(ui, "memory_and_disk");
        }
        bar.cut_right(8.0);
    }

    pub(crate) fn memory_box(&mut self, ui: &mut Ui, whole: Rect) {
        let id = Id::of("memory");
        if !self.look.memory {
            self.memory.is_open = false;
            return;
        }
        if !ui.is_open(id) {
            if std::mem::take(&mut self.memory.is_open) {
                self.look.memory = false; // Escape, or a click beside it
                self.set_limits();
                return;
            }
            self.memory.is_open = true;
            ui.open(id, whole);
        }
        ui.again(0.5);
        let (scene, engine) = (self.now.scene.clone(), self.desk.engine().clone());
        let version = (self.now.version, engine.number());
        let work = move |_: &_, _: &Job| Ok(heaviest(&scene, &engine));
        self.memory.heavy.keep_up(&self.desk, "Biggest results", version, work);
        let heavy = self.memory.heavy.get();
        let (used, limits) = (self.desk.use_now(), self.desk.limits());
        let [undo, undo_most] = self.desk.undo_use();
        let mut draft = self.memory.draft.unwrap_or(limits);

        let rows = heavy.len().clamp(1, 8) as f32 * t::ROW;
        let area = middle(whole, 560.0, 262.0 + rows);
        let (mut done, mut clear, mut chosen) = (false, false, None);
        ui.above(area, |ui| {
            ui.framed(area, t::PANEL, t::EDGE, t::PANEL_RADIUS);
            let mut inner = area.inside(14.0);
            ui.label(inner.top(28.0), "Memory and Disk", Face::Strong, t::TITLE, t::TEXT);
            let (least, most, usual) = (Limits::LEAST, Limits::most(), Limits::usual());
            let lines = [
                (
                    "Memory",
                    used.memory,
                    &mut draft.memory,
                    [least.memory, most.memory, usual.memory, limits.memory],
                ),
                (
                    "Disk",
                    used.disk,
                    &mut draft.disk,
                    [least.disk, most.disk, usual.disk, limits.disk],
                ),
            ];
            for (name, used, limit, [low, high, usual, set]) in lines {
                let mut row = inner.top(30.0);
                inner.top(6.0);
                let how = Numeric {
                    low: low as f64 / GB,
                    high: high as f64 / GB,
                    usual: None,
                    step: 1.0,
                    decimals: 2,
                    whole: false,
                    stops: false,
                    unit: Unit {
                        kept: "GB",
                        shown: "GB",
                        scale: 1.0,
                        split: false,
                    },
                    mixed: false,
                    off: None,
                    name: None,
                    along: &[],
                    group: None,
                };
                let label = format!("{name} limit");
                let field = row.cut_right(130.0);
                let gb = *limit as f64 / GB;
                if let Some(change) = ui.number(id.and(name), field, &label, gb, &how) {
                    *limit = match change.what {
                        What::To(gb) | What::Slide { to: gb, .. } => (gb * GB) as u64,
                        What::Add(more) => ((gb + more) * GB) as u64,
                        What::Times(by) => (gb * by * GB) as u64,
                        What::Row(all) => all.first().map_or(*limit, |gb| (gb * GB) as u64),
                        What::Default => usual,
                        What::Back => set,
                    }
                    .clamp(low, high);
                }
                ui.label(row.cut_right(66.0), "may be", Face::Plain, t::SMALL, t::TEXT_FAINT);
                level(ui, row, name, used, *limit);
            }
            let mut row = inner.top(30.0);
            row.cut_right(196.0);
            level(ui, row, "Undo", undo, undo_most);
            let help = "Results beyond the memory go to the disk. Those that took long stay there for the next time.";
            let (text, color) = match used.short {
                None => (help.into(), t::TEXT_FAINT),
                Some(short) => {
                    let short = size(short);
                    let why = format!("Nothing is kept for the next time: less than {short} are free on the drive");
                    (why, t::WARNING)
                }
            };
            ui.label(inner.top(26.0), &text, Face::Plain, t::SMALL, color);
            inner.top(8.0);
            let head = "What takes the most. Click one to pick it and change its settings";
            ui.label(inner.top(22.0), head, Face::Plain, t::BODY, t::TEXT_SOFT);
            let list = inner.top(rows);
            if heavy.is_empty() {
                let none = "Nothing in this scene takes much";
                ui.label(list.shrink(8.0, 0.0), none, Face::Plain, t::SMALL, t::TEXT_OFF);
            }
            ui.scroll(id.and("list"), list, heavy.len() as f32 * t::ROW, |ui, top| {
                for (i, one) in heavy.iter().enumerate() {
                    let r = rect(list.x, top + i as f32 * t::ROW, list.w - 8.0, t::ROW);
                    let me = id.and(("heavy", i));
                    let touch = ui.press(me, r);
                    if touch.hover {
                        ui.fill(r, t::ROW_HOVER, t::RADIUS);
                    }
                    let mut line = r.shrink(8.0, 0.0);
                    let where_now = match one.in_memory {
                        0 => "on the disk",
                        some if some == one.bytes => "in memory",
                        _ => "part in memory",
                    };
                    ui.label(line.cut_right(96.0), where_now, Face::Plain, t::SMALL, t::TEXT_FAINT);
                    ui.label(line.cut_right(76.0), &size(one.bytes), Face::Mono, t::SMALL, t::VALUE);
                    ui.label(line, &one.name, Face::Plain, t::BODY, t::TEXT);
                    let said = format!("{}, {}", one.name, size(one.bytes));
                    ui.say(me, Role::MenuItem, &said, r, |_| {});
                    if touch.clicked {
                        chosen = Some(i);
                    }
                }
            });
            let mut row = inner.cut_bottom(30.0);
            done = ui.button(id.and("close"), row.cut_right(90.0), "Close", true);
            row.cut_right(8.0);
            clear = ui.button(id.and("clear"), row.cut_right(110.0), "Clear Cache", false);
        });
        self.memory.draft = Some(draft).filter(|draft| *draft != limits);
        if !ui.held(Button::Left) {
            self.set_limits();
        }
        if clear {
            self.go(ui, "clear_cache");
        }
        if let Some(one) = chosen.map(|i| &heavy[i]) {
            if let Some(object) = &one.object {
                self.select(std::slice::from_ref(object), "new");
            }
            self.select_nodes(std::slice::from_ref(&one.node), "new");
        }
        if done || chosen.is_some() {
            self.look.memory = false;
            ui.shut();
        }
    }

    fn set_limits(&mut self) {
        if let Some(limits) = self.memory.draft.take() {
            self.desk.limit(limits);
        }
    }
}

/// A line with how full something is.
fn level(ui: &mut Ui, mut row: Rect, name: &str, used: u64, most: u64) {
    ui.label(row.left(70.0), name, Face::Plain, t::BODY, t::TEXT_SOFT);
    let text = format!("{} of {}", size(used), size(most));
    ui.label(row.cut_right(140.0), &text, Face::Mono, t::SMALL, t::TEXT);
    let full = (used as f64 / most.max(1) as f64).min(1.0) as f32;
    let bar = rect(row.x, row.middle()[1] - 4.0, row.w - 12.0, 8.0);
    ui.fill(bar, t::BUTTON, 4.0);
    ui.fill(rect(bar.x, bar.y, bar.w * full, bar.h), t::CYAN, 4.0);
}
