// SPDX-License-Identifier: GPL-3.0-or-later
//! Steps that can't be done and are left out of a shape: the view says which and why, and a click on that goes to the step.

use orrastra_core::Editor;
use orrastra_scene::Name;
use orrastra_ui::accesskit::{Action, Role};
use orrastra_ui::{Face, Id, Rect, Ui, rect, theme as t};

use crate::{Inside, names};

const ROWS: usize = 4;
const ROW: f32 = 22.0;

impl Inside {
    /// What is missing in the view, under the words in its corner. Before the mouse in the view, since each line can be clicked.
    pub(crate) fn left_out_rows(&mut self, ui: &mut Ui, area: Rect) {
        let told = self.told.get();
        let all = &told.left_out;
        let scene = self.now.scene.clone();
        let many = all.iter().filter(|l| scene.objects().get(&l.object).is_some()).count();
        if many == 0 {
            return;
        }
        let mut y = self.words_end;
        let wide = (area.w - 130.0).min(720.0); // the ball and its buttons are at the right
        if wide < 120.0 {
            return;
        }
        let mut went = None;
        let shown = all.iter().filter(|l| scene.objects().get(&l.object).is_some());
        for (i, left) in shown.take(ROWS).enumerate() {
            let text = left.said(&scene);
            let r = rect(
                area.x + 12.0,
                y,
                (ui.width(&text, Face::Plain, t::SMALL) + 32.0).min(wide),
                ROW,
            );
            y += ROW + 2.0;
            let id = Id::of(("left out", i));
            let touch = ui.press(id, r);
            ui.framed(
                r,
                t::APP.thin(0.85),
                if touch.hover { t::ERROR } else { t::ERROR.thin(0.5) },
                t::RADIUS,
            );
            let mut inner = r.shrink(6.0, 0.0);
            ui.icon(inner.left(16.0), "error", 14.0, t::ERROR);
            inner.left(4.0);
            ui.label(
                inner,
                &text,
                Face::Plain,
                t::SMALL,
                if touch.hover { t::VALUE } else { t::TEXT },
            );
            ui.tip(
                id,
                r,
                touch.hover,
                &format!("{text}\nThe rest is as its other steps make it. Click: go to this step"),
            );
            ui.say(id, Role::Button, &text, r, |n| n.add_action(Action::Click));
            if touch.clicked {
                went = Some((left.object.clone(), left.step.clone()));
            }
        }
        if many > ROWS {
            let text = format!("and {} more steps that can't be done", many - ROWS);
            let r = rect(area.x + 18.0, y, 300.0, 17.0);
            ui.label(r, &text, Face::Plain, t::SMALL, t::ERROR);
            ui.say(Id::of("more left out"), Role::Label, &text, r, |_| {});
        }
        if let Some((object, step)) = went {
            self.go_to_step(ui, &object, &step);
        }
    }

    /// Picks an object and a step of it, and shows that one in the list. Of what is inside an asset, the asset.
    fn go_to_step(&mut self, ui: &mut Ui, object: &Name, step: &Name) {
        let scene = self.now.scene.clone();
        let outer = step.split('/').next().unwrap_or_default();
        let Some((step, node)) = scene.nodes().iter().find(|(id, _)| ***id == *outer) else {
            return;
        };
        let gives = scene.kind(node).and_then(|kind| kind.outputs.first());
        let layers = gives.is_some_and(|out| *out.carries == *"layers");
        let editor = if layers { Editor::Layers } else { Editor::Steps };
        self.layout.show(&[editor], true);
        self.desk
            .run("select", [("objects", names(std::slice::from_ref(object)))]);
        self.desk.run(
            "select_nodes",
            [("nodes", names(std::slice::from_ref(step))), ("how", "new".into())],
        );
        self.made.sought = Some(step.clone());
        ui.again(0.0);
    }
}
