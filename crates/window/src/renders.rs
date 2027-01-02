// SPDX-License-Identifier: GPL-3.0-or-later
//! What the window says of renders into files: how far the one is that is at work, the list of all, and what can be done with them.

use orrastra_core::{Eye, FinalNow, Stage, long};
use orrastra_scene::Value;
use orrastra_ui::accesskit::Role;
use orrastra_ui::{Face, Id, Rect, Ui, rect, theme as t};

use crate::Inside;
use crate::form::middle;
use crate::messages::head;

const ROW: f32 = 58.0;

impl Inside {
    /// Renders what this view shows, from where it looks.
    pub(crate) fn render_view(&mut self) {
        let camera = &self.look.view().camera;
        let eye = Eye {
            at: camera.eye(),
            axes: camera.axes(),
            half: if camera.flat { camera.half() } else { camera.spread },
            flat: camera.flat,
        };
        self.desk.run("render_view", [("eye", eye.write())]);
    }

    /// Whether one is at work or waits its turn.
    pub(crate) fn is_rendering(&self) -> bool {
        let all = self.desk.finals();
        all.iter().any(|f| matches!(f.now.stage, Stage::Renders | Stage::Waits))
    }

    /// In the bar at the bottom: the render that is at work or stands, with what can be done. Says whether there is anything.
    pub(crate) fn rendering_now(&mut self, ui: &mut Ui, left: &mut Rect) -> bool {
        let all = self.desk.finals();
        let at_work = |f: &&FinalNow| matches!(f.now.stage, Stage::Renders | Stage::Waits);
        let stands = |f: &&FinalNow| matches!(f.now.stage, Stage::Paused | Stage::BrokenOff);
        let Some(one) = all.iter().find(at_work).or_else(|| all.iter().find(stands)) else {
            return false;
        };
        let goes = at_work(&one);
        // before the text, which gets longer and shorter: a button that moves can't be clicked
        let (id, icon) = if goes {
            ("pause_render", "pause")
        } else {
            ("resume_render", "play")
        };
        self.tool_button(ui, left.left(28.0).center(26.0, 26.0), id, icon);
        self.tool_button(ui, left.left(28.0).center(26.0, 26.0), "stop_render", "cancel");
        let mut text = said(one);
        let more = all
            .iter()
            .filter(|f| f.now.stage == Stage::Waits && f.of.id != one.of.id)
            .count();
        if more > 0 {
            text += &format!("  {more} more in line");
        }
        let r = left.left((ui.width(&text, Face::Plain, t::SMALL) + 20.0).min(left.w));
        let me = Id::of("rendering");
        let touch = ui.touch(me, r);
        ui.fill(
            rect(r.x, r.middle()[1] - 4.0, 8.0, 8.0),
            if goes { t::GOOD } else { t::WARNING },
            4.0,
        );
        let light = if touch.hover { t::TEXT } else { t::TEXT_SOFT };
        ui.label(rect(r.x + 13.0, r.y, r.w, r.h), &text, Face::Plain, t::SMALL, light);
        ui.tip(me, r, touch.hover, "Renders\nClick to see all of them");
        ui.say(me, Role::Status, &text, r, |_| {});
        if touch.clicked {
            self.go(ui, "show_renders");
        }
        left.left(10.0);
        goes
    }

    /// All renders, the newest last, with what can be done with each.
    pub(crate) fn renders_box(&mut self, ui: &mut Ui, whole: Rect) {
        let id = Id::of("renders");
        if !ui.is_open(id) {
            return;
        }
        let all = self.desk.finals();
        let area = middle(whole, 720.0, 60.0 + all.len().clamp(2, 9) as f32 * ROW);
        let mut does = None;
        ui.above(area, |ui| {
            let inner = head(ui, area, "Renders");
            if all.is_empty() {
                let text = "Nothing was rendered yet. F12 renders the frame you are at";
                ui.centered(inner, text, Face::Plain, t::BODY, t::TEXT_OFF);
                return;
            }
            let high = all.len() as f32 * ROW;
            ui.scroll(id, inner, high, |ui, top| {
                let mut rest = rect(inner.x, top, inner.w - 14.0, high);
                for (i, one) in all.iter().enumerate() {
                    // the first of those that wait can't come sooner
                    let behind = i > 0 && all[i - 1].now.stage == Stage::Waits;
                    if let Some(command) = row(ui, id.and(&*one.of.id), rest.top(ROW), one, behind) {
                        does = Some((command, one.of.id.clone()));
                    }
                }
            });
        });
        ui.again(0.5);
        if let Some((command, id)) = does {
            self.desk.run(command, [("render", Value::Text(id))]);
        }
    }

    /// What there is to know before the window closes. None when nothing is under way.
    pub(crate) fn renders_go_on(&self) -> Option<String> {
        let all = self.desk.finals();
        let mut going = all
            .iter()
            .filter(|f| matches!(f.now.stage, Stage::Renders | Stage::Waits));
        let one = going.next()?;
        let left = one
            .now
            .left
            .map_or(String::new(), |left| format!(", about {} left", long(left)));
        Some(match going.count() {
            0 => format!("Rendering {} goes on after closing{left}.", one.of.title),
            more => format!("Rendering {} and {more} more goes on after closing.", one.of.title),
        })
    }
}

/// One render. The command that a person wants done with it.
fn row(ui: &mut Ui, id: Id, r: Rect, one: &FinalNow, behind: bool) -> Option<&'static str> {
    let mut row = r.shrink(0.0, 5.0);
    let stage = one.now.stage;
    let mut does = None;
    let buttons: &[(&str, &str)] = match stage {
        Stage::Renders => &[("stop_render", "Stop"), ("pause_render", "Pause")],
        Stage::Waits if behind => &[
            ("remove_render", "Remove"),
            ("pause_render", "Pause"),
            ("render_sooner", "Sooner"),
        ],
        Stage::Waits => &[("remove_render", "Remove"), ("pause_render", "Pause")],
        Stage::Paused | Stage::BrokenOff | Stage::Stopped | Stage::Failed => {
            &[("remove_render", "Remove"), ("resume_render", "Go On")]
        }
        Stage::Done => &[("remove_render", "Remove")],
    };
    for (command, name) in buttons {
        if ui.button(id.and(command), row.cut_right(78.0).center(78.0, 28.0), name, false) {
            does = Some(*command);
        }
        row.cut_right(6.0);
    }
    let many = one.of.frames.len() > 1 && one.of.renders && one.now.done + one.now.skipped > 0;
    if many && stage.is_over() {
        let r = row.cut_right(98.0).center(98.0, 28.0);
        if ui.button(id.and("make_video"), r, "Make Video", false) {
            does = Some("make_video");
        }
        row.cut_right(6.0);
    }
    row.cut_right(6.0);
    // an animation is named for all its pictures, not for the newest, unless it became a video
    let file = one.now.file.as_ref();
    let file = file.filter(|f| one.of.frames.len() == 1 || one.of.video.as_ref() == Some(*f));
    let place = file.unwrap_or(&one.of.output).clone();
    // a video that is still to come has no file to name
    let place = one.of.video.clone().filter(|_| !one.of.renders).unwrap_or(place);
    let name = place.file_name().unwrap_or_default().to_string_lossy();
    let me = id.and("name");
    let line = row.top(20.0);
    ui.label(
        line,
        &format!("{}  {name}", one.of.title),
        Face::Plain,
        t::BODY,
        t::TEXT,
    );
    let hover = ui.over(line);
    ui.tip(me, line, hover, &place.to_string_lossy());
    let bar = rect(row.x, row.y + 2.0, row.w, 3.0);
    ui.fill(bar, t::INPUT, 1.5);
    let lacks = one.lacks();
    let color = match stage {
        Stage::Done if lacks.is_some() => t::ERROR,
        Stage::Done => t::GOOD,
        Stage::Failed | Stage::BrokenOff => t::WARNING,
        _ => t::FILL,
    };
    ui.fill(rect(bar.x, bar.y, bar.w * one.part() as f32, bar.h), color, 1.5);
    row.top(6.0);
    let text = said(one);
    let light = if lacks.is_some() { t::ERROR } else { t::TEXT_FAINT };
    ui.label(row, &text, Face::Plain, t::SMALL, light);
    ui.tip(id.and("text"), row, ui.over(row) && lacks.is_some(), &text);
    ui.say(
        me,
        Role::ListItem,
        &format!("{} {name}  {text}", one.of.title),
        r,
        |_| {},
    );
    does
}

/// Rendering shot  frame 34, 12 of 48  25 %  3 min left
fn said(one: &FinalNow) -> String {
    let (of, now) = (&one.of, &one.now);
    if now.stage.is_over() {
        return one.ended();
    }
    let mut parts = vec![match now.stage {
        Stage::Renders if one.wanted.stop => "Stops".into(),
        Stage::Renders if one.wanted.pause => "Pauses".into(),
        Stage::Renders if now.does == "Renders" => format!("Rendering {}", of.title),
        Stage::Renders if now.does.is_empty() => format!("Begins {}", of.title),
        Stage::Renders => now.does.clone(),
        stage => format!("{} {}", of.title, stage.word()),
    }];
    if of.frames.len() > 1 {
        let at = (now.done + now.skipped + now.failed.len() + 1).min(of.frames.len());
        parts.extend(
            now.frame
                .map(|frame| format!("frame {frame}, {at} of {}", of.frames.len())),
        );
    }
    if now.stage != Stage::Waits {
        parts.push(format!("{:.0} %", (one.part() * 100.0).floor()));
    }
    if now.stage == Stage::Renders {
        parts.extend(now.left.map(|left| format!("{} left", long(left))));
        if !now.failed.is_empty() {
            parts.push(format!("{} failed", now.failed.len()));
        }
    }
    parts.extend(one.lacks());
    parts.join("  ")
}
