// SPDX-License-Identifier: GPL-3.0-or-later
//! The add-ons that are installed: what each one is and wants, and its settings.

use orrastra_core::{Addon, Offer};
use orrastra_ui::accesskit::{Action, Role};
use orrastra_ui::{Color, Face, Id, Rect, Ui, rect, theme as t};

use crate::Inside;
use crate::panels::LEAD;
use crate::side::{Of, fitted};

impl Inside {
    pub fn addons(&mut self, ui: &mut Ui, mut area: Rect) {
        ui.fill(area, t::PANEL, t::PANEL_RADIUS);
        let addons = self.desk.addons().clone();
        let all = addons.all();
        let mut bar = area.top(38.0).shrink(8.0, 5.0);
        bar.left(LEAD - 8.0);
        ui.label(bar.left(80.0), "Add-ons", Face::Strong, t::BODY, t::TEXT);
        for (id, name, w) in [
            ("install_addon", "Install...", 80.0),
            ("read_addons", "Read Again", 90.0),
        ] {
            if ui.button(Id::of(id), bar.left(w), name, false) {
                self.go(ui, id);
            }
            bar.left(4.0);
        }
        bar.left(8.0);
        let id = Id::of("online");
        let online = addons.online();
        if ui.check(id, bar.left(24.0), "Add-ons may go online", online) {
            addons.set_online(&self.desk, !online);
        }
        ui.label(bar, "Add-ons may go online", Face::Plain, t::BODY, t::TEXT_SOFT);
        area = area.shrink(8.0, 0.0);
        area.cut_bottom(8.0);
        let list = area.left((area.w * 0.3).clamp(160.0, 320.0));
        area.left(8.0);
        ui.framed(list, t::INPUT, t::EDGE, t::RADIUS);

        if let Some(offer) = addons.offer() {
            self.offer_page(ui, area, &offer);
        } else if let Some(addon) = all.iter().find(|a| Some(&a.id) == self.addon.as_ref()).or(all.first()) {
            self.addon_page(ui, area, addon);
        } else {
            let text = "No add-on is installed. An add-on is a zip file or a folder with an addon.json";
            ui.centered(area, text, Face::Plain, t::BODY, t::TEXT_FAINT);
        }
        let shown = self.addon.clone().or(all.first().map(|a| a.id.clone()));
        let inner = list.inside(3.0);
        ui.scroll(Id::of("addon list"), inner, all.len() as f32 * 30.0, |ui, top| {
            for (i, a) in all.iter().enumerate() {
                let mut r = rect(inner.x, top + i as f32 * 30.0, inner.w - 8.0, 30.0);
                let me = Id::of(("addon", &*a.id));
                let mut row = r;
                let check = r.left(30.0).center(22.0, 22.0);
                let touch = ui.press(me, r);
                if shown.as_ref() == Some(&a.id) || touch.hover {
                    ui.fill(row, t::ROW_PICKED, t::RADIUS);
                }
                let label = format!("{} is on", a.name);
                if ui.check(me.and("on"), check, &label, a.wanted) {
                    addons.turn(&self.desk, &a.id, !a.wanted);
                }
                row.left(30.0);
                let version = ui.width(&a.version, Face::Plain, t::SMALL);
                ui.label(
                    row.cut_right(version + 8.0),
                    &a.version,
                    Face::Plain,
                    t::SMALL,
                    t::TEXT_FAINT,
                );
                let color = match () {
                    () if a.broken.is_some() => t::ERROR,
                    () if a.on => t::TEXT,
                    () => t::TEXT_FAINT,
                };
                ui.label(row, &a.name, Face::Plain, t::BODY, color);
                ui.say(me, Role::ListItem, &a.name, r, |n| n.add_action(Action::Click));
                if touch.clicked {
                    self.addon = Some(a.id.clone());
                }
            }
        });
    }

    fn addon_page(&mut self, ui: &mut Ui, mut area: Rect, a: &Addon) {
        let addons = self.desk.addons().clone();
        let mut bar = area.top(32.0);
        let me = Id::of(("addon page", &*a.id));
        if ui.button(me.and("remove"), bar.cut_right(76.0), "Remove", false) {
            addons.remove(&self.desk, &a.id);
        }
        bar.cut_right(4.0);
        if ui.button(me.and("report"), bar.cut_right(100.0), "Copy Report", false) {
            ui.asks.copy = Some(addons.report(&self.desk, &a.id));
            self.desk
                .tell("Copied. It has the last lines of the output in it", false);
        }
        bar.cut_right(4.0);
        let set = a.set.iter().next().is_some();
        if set && ui.button(me.and("reset"), bar.cut_right(116.0), "Reset Settings", false) {
            for s in &a.settings {
                addons.set_setting(&self.desk, &a.id, &s.id, s.default.clone());
            }
        }
        bar.cut_right(4.0);
        if let Some(before) = &a.before {
            let name = format!("Put Back {before}");
            let w = ui.width(&name, Face::Plain, t::BODY) + 24.0;
            if ui.button(me.and("before"), bar.cut_right(w), &name, false) {
                addons.put_back(&self.desk, &a.id);
            }
            bar.cut_right(8.0);
        }
        ui.label(bar, &a.name, Face::Strong, t::TITLE, t::TEXT);
        area.top(4.0);

        let wide = area.w - 30.0;
        let mut words: Vec<(String, Color)> = vec![];
        if let Some(why) = &a.broken {
            words.extend(fitted(ui, why, wide).into_iter().map(|l| (l, t::ERROR)));
        }
        if a.wanted && !a.on {
            let text = "Off until the next start: this one goes without add-ons";
            words.push((text.into(), t::WARNING));
        }
        words.extend(about(ui, a, wide));
        if let Some(did) = &a.last {
            let ms = did.took.as_secs_f64() * 1000.0;
            let how = if did.good { "" } else { ", and it failed" };
            words.push((format!("Last used for {ms:.0} ms{how}"), t::TEXT_FAINT));
        }
        words.extend(a.taken.iter().map(|k| (k.clone(), t::WARNING)));
        let height = words.len() as f32 * 20.0 + 8.0 + a.settings.len() as f32 * 28.0;
        ui.scroll(me, area, height, |ui, top| {
            let mut y = top;
            for (text, color) in &words {
                ui.label(rect(area.x, y, wide, 20.0), text, Face::Plain, t::BODY, *color);
                y += 20.0;
            }
            y += 8.0;
            for s in &a.settings {
                let r = rect(area.x, y, wide.min(520.0), 28.0);
                self.setting(ui, r, Id::of("addon settings"), Of::Addon(a), s, None);
                y += 28.0;
            }
        });
    }

    /// What is about to be installed, to read before it is.
    fn offer_page(&mut self, ui: &mut Ui, mut area: Rect, offer: &Offer) {
        let (a, addons) = (&offer.addon, self.desk.addons().clone());
        let mut bar = area.top(32.0);
        let verb = if offer.instead.is_some() { "Update" } else { "Install" };
        if ui.button(Id::of("offer yes"), bar.cut_right(90.0), verb, true) {
            self.addon = Some(a.id.clone());
            addons.answer(&self.desk, true);
        }
        bar.cut_right(4.0);
        if ui.button(Id::of("offer no"), bar.cut_right(80.0), "Cancel", false) {
            addons.answer(&self.desk, false);
        }
        bar.cut_right(8.0);
        let name = match &offer.instead {
            Some(old) => format!("{} {}, in place of {old}", a.name, a.version),
            None => format!("{} {}", a.name, a.version),
        };
        ui.label(bar, &name, Face::Strong, t::TITLE, t::TEXT);
        area.top(4.0);
        let trust = "An add-on can do anything you can do on this computer. Install only what you trust";
        let mut words = vec![(trust.to_owned(), t::WARNING)];
        let wide = area.w - 20.0;
        words.extend(about(ui, a, wide));
        for (text, color) in words {
            ui.label(area.top(20.0), &text, Face::Plain, t::BODY, color);
        }
    }
}

/// What an add-on says about itself.
fn about(ui: &mut Ui, a: &Addon, wide: f32) -> Vec<(String, Color)> {
    let mut words: Vec<_> = fitted(ui, &a.help, wide)
        .into_iter()
        .map(|l| (l, t::TEXT_SOFT))
        .collect();
    if !a.uses.is_empty() {
        let uses = format!("It says it uses: {}", a.uses.join(", "));
        words.extend(fitted(ui, &uses, wide).into_iter().map(|l| (l, t::TEXT_SOFT)));
    }
    if !a.licence.is_empty() {
        words.push((format!("Licence: {}", a.licence), t::TEXT_FAINT));
    }
    words
}
