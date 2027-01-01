// SPDX-License-Identifier: GPL-3.0-or-later
//! How shapes look in Solid and Color: the box with its settings, and what the engine gets of them.

use orrastra_core::{Shading, SolidLook, solid_settings};
use orrastra_render::Cavity;
use orrastra_scene::Setting;
use orrastra_ui::accesskit::Role;
use orrastra_ui::{Face, Id, Rect, Ui, rect, theme as t};

use crate::Inside;
use crate::strip::turned;

const WIDE: f32 = 300.0;
const ROW: f32 = 34.0;

/// What is drawn of a setting depends on others.
fn counts(look: &SolidLook, shading: Shading, id: &str) -> bool {
    match id {
        "color_by" => shading == Shading::Color,
        "cavity_kind" | "ridge" | "valley" => look.is("cavity"),
        "reach" => look.is("cavity") && !look.has("cavity_kind", "screen"),
        _ => true,
    }
}

pub(crate) fn cavity(look: &SolidLook) -> Option<Cavity> {
    look.is("cavity").then(|| Cavity {
        ridge: look.number("ridge") as f32,
        valley: look.number("valley") as f32,
        fine: !look.has("cavity_kind", "world"),
        reach: (!look.has("cavity_kind", "screen")).then(|| look.number("reach") as f32),
    })
}

impl Inside {
    /// Where it was opened, over everything.
    pub(crate) fn solid_box(&mut self, ui: &mut Ui, whole: Rect) {
        let id = Id::of("solid options");
        if !ui.is_open(id) {
            return;
        }
        let view = self.look.view();
        let (look, shading) = (view.solid.clone(), view.shading);
        let shown = |s: &&Setting| counts(&look, shading, &s.id);
        let rows: Vec<&Setting> = solid_settings().iter().filter(shown).collect();
        let [x, y] = ui.anchor();
        let (w, h) = (WIDE, 46.0 + rows.len() as f32 * ROW);
        let area = rect(
            (x - w + 20.0).min(whole.right() - w - 8.0).max(whole.x + 8.0),
            (y + 12.0).min(whole.bottom() - h - 8.0).max(whole.y + 8.0),
            w,
            h,
        );
        let units = self.units.clone();
        let mut new = vec![];
        ui.above(area, |ui| {
            ui.framed(area, t::PANEL, t::EDGE, t::PANEL_RADIUS);
            ui.say(id, Role::Group, "Solid Options", area, |_| {});
            let mut inner = area.inside(12.0);
            ui.label(inner.top(26.0), "Solid", Face::Strong, t::TITLE, t::TEXT);
            for setting in rows {
                let mut row = inner.top(ROW).shrink(0.0, 3.0);
                ui.label(row.left(110.0), &setting.name, Face::Plain, t::BODY, t::TEXT_SOFT);
                let now = look.get(&setting.id);
                let turn = turned(ui, id.and(&*setting.id), row, setting, Some(&now), &units);
                new.extend(turn.map(|turn| (setting, turn.value)));
            }
        });
        for (setting, value) in new {
            if let Err(why) = self.look.view_mut().solid.set(&setting.id, value) {
                self.desk.tell(&format!("{why:#}"), true);
            }
            ui.again(0.0);
        }
    }
}
