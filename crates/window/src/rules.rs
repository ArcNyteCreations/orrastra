// SPDX-License-Identifier: GPL-3.0-or-later
//! The constraints of the active object, among its settings: a card for each, from first to last.

use orrastra_scene::{Constraint, Name, Value, constraint_kinds};
use orrastra_ui::accesskit::{Action, Role};
use orrastra_ui::{Face, Id, Item, Rect, Ui, theme as t};

use crate::Inside;

/// What can be done with one, by its buttons from the right.
const DOES: [(&str, &str, &str); 4] = [
    (
        "remove",
        "cancel",
        "Remove Constraint\nIt goes back to where it is without",
    ),
    (
        "apply",
        "checkmark",
        "Apply Constraint\nTake it off, and let the object stay where it had put it",
    ),
    ("down", "tria_down", "Move Down\nConstraints work from first to last"),
    ("up", "tria_up", "Move Up\nConstraints work from first to last"),
];

impl Inside {
    /// The head of a constraint. Gives whether it was folded or unfolded.
    pub(crate) fn rule_head(&mut self, ui: &mut Ui, r: Rect, object: &Name, c: &Constraint, open: bool) -> bool {
        let me = rule_id(object, c);
        let name = c.kind().map_or("Not here yet", |k| k.name);
        let mut inner = r.shrink(8.0, 0.0);
        let mut buttons = inner.cut_right(24.0 * 5.0);
        let touch = ui.press(me, inner);
        ui.fill(
            r.shrink(0.0, 2.0),
            if touch.hover { t::ROW_PICKED } else { t::CARD },
            t::RADIUS,
        );
        let run = |inside: &Inside, id: &str, more: Option<(&str, Value)>| {
            let args = [("object", Value::Text(object.clone())), ("constraint", c.id().into())];
            let args = args.into_iter().chain(more).map(|(n, v)| (n.into(), v)).collect();
            inside.desk.ask(orrastra_core::Ask {
                id: id.into(),
                args,
                drag: None,
            });
        };
        for (what, icon, tip) in DOES {
            let at = buttons.cut_right(24.0).center(22.0, 22.0);
            if ui.tool(me.and(what), at, icon, tip, false, None) {
                match what {
                    "remove" => run(self, "remove_constraint", None),
                    "apply" => run(self, "apply_constraint", None),
                    way => run(self, "move_constraint", Some(("way", way.into()))),
                }
            }
        }
        let at = buttons.cut_right(24.0).center(22.0, 22.0);
        let eye = if c.muted() { "hide_on" } else { "hide_off" };
        if ui.tool(
            me.and("mute"),
            at,
            eye,
            "Mute Constraint\nTurn it off, or on again",
            false,
            None,
        ) {
            run(self, "mute_constraint", None);
        }
        ui.icon(
            inner.left(14.0),
            if open { "tria_down" } else { "tria_right" },
            14.0,
            t::TEXT,
        );
        inner.left(5.0);
        let color = if c.muted() { t::TEXT_OFF } else { t::TEXT };
        ui.label(inner, name, Face::Strong, t::BODY, color);
        ui.say(me, Role::Button, name, r, |n| {
            n.set_expanded(open);
            n.add_action(Action::Click);
        });
        touch.clicked
    }

    /// Under the last one: a button for another.
    pub(crate) fn rule_add(&mut self, ui: &mut Ui, r: Rect, c: Option<&Constraint>, object: &Name) {
        let mut row = r.shrink(8.0, 2.0);
        if let Some(c) = c {
            for (id, label) in [("set_inverse", "Set Inverse"), ("clear_inverse", "Clear Inverse")] {
                if ui.button(rule_id(object, c).and(id), row.left(110.0), label, false) {
                    self.desk.run(
                        id,
                        [("object", Value::Text(object.clone())), ("constraint", c.id().into())],
                    );
                }
                row.left(6.0);
            }
            return;
        }
        let (id, button) = (Id::of("add constraint"), row.left(140.0));
        if ui.button(id, button, "Add Constraint", false) {
            ui.open(id, button);
        }
        let kinds = constraint_kinds();
        let items: Vec<Item> = kinds
            .iter()
            .map(|k| Item {
                text: k.name,
                ..Item::default()
            })
            .collect();
        if let Some(i) = ui.menu(id, &items) {
            let has = self
                .now
                .scene
                .objects()
                .get(object)
                .map_or(0, |o| o.constraints().count());
            self.sheet.adding = Some((object.clone(), has));
            self.desk.run(
                "add_constraint",
                [("object", Value::Text(object.clone())), ("type", kinds[i].id.into())],
            );
        }
    }
}

pub(crate) fn rule_id(object: &Name, c: &Constraint) -> Id {
    Id::of(("constraint", &**object, c.id()))
}
