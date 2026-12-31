// SPDX-License-Identifier: GPL-3.0-or-later
//! The place to write Python, with what it prints beside it.

use orrastra_core::command;
use orrastra_ui::accesskit::Role;
use orrastra_ui::{Face, Id, Rect, TextField, Typed, Ui, theme as t};

use crate::Inside;

pub const FIRST: &str = "# Runs beside the window. All it does is one step to undo.\nfor i in range(5):\n    app.add_cube()\n    app.move(by=[i * 1.5, 0, 0])\nprint(len(app.list_nodes()), \"nodes\")\n";

impl Inside {
    pub fn python(&mut self, ui: &mut Ui, mut area: Rect) {
        ui.fill(area, t::PANEL, t::PANEL_RADIUS);
        let mut bar = area.top(38.0).shrink(10.0, 4.0);
        bar.left(crate::panels::LEAD - 10.0);
        let w = ui.label(bar, "Python", Face::Strong, t::BODY, t::TEXT);
        bar.left(w + 16.0);
        let on = self.desk.python().running();
        if ui.button(Id::of("run"), bar.left(70.0), "Run", false) {
            self.go(ui, "run_script");
        }
        bar.left(6.0);
        if ui.button(Id::of("stop"), bar.left(70.0), "Stop", on) {
            self.go(ui, "stop_script");
        }
        bar.left(12.0);
        let runs = match command("run_script").map_or("", |c| self.chosen.key(c)) {
            "" => String::new(),
            key => format!("{} runs it. ", key.replace("Return", "Enter")),
        };
        let help = format!("{runs}Every tool is app.its_name(); its settings are named as in the scene file");
        ui.label(bar, &help, Face::Plain, t::SMALL, t::TEXT_FAINT);
        let mut area = area.shrink(8.0, 0.0);
        area.cut_bottom(8.0);
        let code = area.left(area.w * 0.58);
        area.left(8.0);
        let how = TextField {
            label: "Python code",
            face: Face::Mono,
            lines: true,
            framed: true,
        };
        if let Some(Typed::Now(text) | Typed::Done(text)) = ui.text_field(Id::of("code"), code, &self.script, how) {
            self.script = text;
        }

        ui.fill(area, t::INPUT, t::RADIUS);
        let (lines, count) = self.desk.python().log();
        let (id, line) = (Id::of("log"), Face::Mono.line(t::SMALL) + 2.0);
        let inner = area.inside(6.0);
        let height = lines.len() as f32 * line;
        if std::mem::replace(&mut self.printed, count) != count {
            ui.scroll_to(id, inner, height - line, height);
        }
        ui.scroll(id, inner, height, |ui, top| {
            let seen = ui.clipped();
            let first = ((seen.y - top) / line).max(0.0) as usize;
            for (i, text) in lines.iter().enumerate().skip(first) {
                let y = top + (i as f32 + 0.5) * line;
                if y - line > seen.bottom() {
                    break;
                }
                ui.write(inner.x, y, text, Face::Mono, t::SMALL, t::TEXT_SOFT);
            }
        });
        let last = lines.last().map_or("", |l| &**l);
        ui.say(id, Role::Log, "What Python printed", area, |n| n.set_value(last));
        if on {
            ui.again(0.1);
        }
    }
}
