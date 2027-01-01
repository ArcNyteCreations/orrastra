// SPDX-License-Identifier: GPL-3.0-or-later
//! How shapes look in Solid and Color: the box with its settings, and what the engine gets of them.

use orrastra_core::{Shading, SolidLook, solid_settings};
use orrastra_render::{Cavity, MATCAPS, MatCap, Shine};
use orrastra_scene::{Setting, Value};
use orrastra_ui::accesskit::Role;
use orrastra_ui::{Color, Face, Id, Rect, Ui, rect, theme as t};

use crate::Inside;
use crate::side::shown_unit;
use crate::strip::turned;

const WIDE: f32 = 340.0;
const ROW: f32 = 34.0;

/// What is drawn of a setting depends on others.
fn counts(look: &SolidLook, shading: Shading, id: &str) -> bool {
    match id {
        "color_by" => shading == Shading::Color,
        "light_turn" | "light_stays" => look.has("light", "studio"),
        "matcap" | "flip" => look.has("light", "matcap"),
        "cavity_kind" | "ridge" | "valley" => look.is("cavity"),
        "reach" => look.is("cavity") && !look.has("cavity_kind", "screen"),
        "wires_opacity" => look.is("wires"),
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

pub(crate) fn shine(look: &SolidLook) -> Shine {
    let of = look.get("matcap").text().and_then(MatCap::named);
    match look.get("light").text() {
        Some("matcap") => Shine::Ball {
            of: of.unwrap_or(&MATCAPS[0]),
            flipped: look.is("flip"),
        },
        Some("flat") => Shine::Flat,
        _ => Shine::Studio {
            turned: look.number("light_turn").to_radians() as f32,
            stays: look.is("light_stays"),
        },
    }
}

/// A ball to press for each, and the one that was pressed.
fn balls(ui: &mut Ui, id: Id, mut row: Rect, now: &Value) -> Option<&'static str> {
    const DOTS: usize = 24;
    let wide = row.w / MATCAPS.len() as f32;
    let mut new = None;
    for ball in &MATCAPS {
        let r = row.left(wide);
        let of = id.and(ball.name);
        if ui.toggle(
            of,
            r,
            "",
            &format!("MatCap {}", ball.name),
            now.text() == Some(ball.name),
        ) {
            new = Some(ball.name);
        }
        ui.tip(of, r, ui.over(r), ball.name);
        let side = r.h - 6.0;
        let (left, top, dot) = (r.x + (r.w - side) / 2.0, r.y + 3.0, side / DOTS as f32);
        let at = |i: usize| (i as f32 + 0.5) / DOTS as f32 * 2.0 - 1.0;
        for (x, y) in (0..DOTS).flat_map(|y| (0..DOTS).map(move |x| (x, y))) {
            if at(x).hypot(at(y)) < 1.0 {
                let [r, g, b] = ball.at([at(x), -at(y)]).map(|c| (c * 255.0) as u32);
                let spot = rect(left + x as f32 * dot, top + y as f32 * dot, dot, dot);
                ui.fill(spot, Color::hex(r << 16 | g << 8 | b), 0.0);
            }
        }
    }
    new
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
                if &*setting.id != "matcap" {
                    ui.label(row.left(150.0), &setting.name, Face::Plain, t::BODY, t::TEXT_SOFT);
                }
                let now = look.get(&setting.id);
                if &*setting.id == "matcap" {
                    new.extend(balls(ui, id, row, &now).map(|name| (setting, name.into())));
                    continue;
                }
                let turn = turned(
                    ui,
                    id.and(&*setting.id),
                    row,
                    setting,
                    Some(&now),
                    shown_unit(&units, &setting.unit),
                );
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
