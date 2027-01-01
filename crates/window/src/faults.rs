// SPDX-License-Identifier: GPL-3.0-or-later
//! What Check Shapes found: a list over the view, and where each of it is. A click on one goes there.

use std::sync::Arc;

use orrastra_core::{Camera, Fault, FaultKind, PickParts, Report, command};
use orrastra_scene::{V3, Value, minus};
use orrastra_ui::accesskit::Role;
use orrastra_ui::{Button, Face, Id, Rect, Ui, rect, theme as t};
use orrastra_view::{Part, Parts};

use crate::Inside;
use crate::measuring::small;
use crate::overlays::{line_on_screen, on_screen};
use crate::side::shown_unit;
use crate::strip::turned;

const ROW: f32 = 26.0;
const WIDE: f32 = 380.0;
/// So much of a part is shown around a fault, to each side, as a share of the part's own size.
const SHARE: f64 = 0.1;
/// So many rows show without scrolling.
const ROWS: usize = 8;

/// Which of them the person went to, in which list.
#[derive(Default)]
pub(crate) struct Faults {
    chosen: Option<(Arc<Report>, usize)>,
    /// Other limits than those of the list, the wall first, and whether they are asked for already.
    limits: Option<([f64; 2], bool)>,
}

/// What it is called in the list.
fn title(kind: FaultKind) -> String {
    let word = kind.word();
    let (first, rest) = word.split_at(1);
    first.to_uppercase() + rest
}

impl Inside {
    fn chosen_fault(&self, report: &Arc<Report>) -> Option<usize> {
        let (of, i) = self.faults.chosen.as_ref()?;
        Arc::ptr_eq(of, report).then_some(*i)
    }

    /// The list, at the lower right of the view.
    pub(crate) fn fault_list(&mut self, ui: &mut Ui, view: Rect, parts: &Parts) {
        let Some(report) = self.desk.report() else {
            self.faults.chosen = None;
            return;
        };
        let objects = self.now.scene.objects();
        if report.shapes.iter().all(|s| objects.get(&s.object).is_none()) {
            return; // of a scene that is closed, or of things that are gone, which undo can bring back
        }
        let is_old = report.shapes.iter().any(|s| {
            let part = parts.places.get(&s.object).and_then(|i| parts.all.get(*i as usize));
            objects.get(&s.object).is_none() || part.is_some_and(|p| p.place != s.place || !p.shape.is_of(&s.data))
        });
        let many = report.faults.iter().filter(|f| f.kind != FaultKind::Gap).count();
        let notes = report.notes.len() + usize::from(is_old);
        let lines = report.faults.len().min(ROWS) + notes.min(3);
        let high = 82.0 + lines as f32 * ROW;
        let area = rect(view.right() - WIDE - 14.0, view.bottom() - 72.0 - high, WIDE, high);
        if view.h < high + 150.0 || view.w < WIDE + 60.0 {
            return; // the view is what counts
        }
        let id = Id::of("faults");
        ui.framed(area, t::PANEL.thin(0.94), t::EDGE, t::PANEL_RADIUS);
        let words = match many {
            0 => "Nothing wrong found".to_owned(),
            1 => "1 thing found".to_owned(),
            _ => format!("{many} things found"),
        };
        let old = "Changed since. Check again to see what is true now";
        ui.say(id, Role::Group, &format!("Check Shapes: {words}"), area, |_| {});
        let mut inner = area.shrink(10.0, 8.0);
        let mut head = inner.top(24.0);
        if ui.tool(
            id.and("shut"),
            head.cut_right(24.0),
            "cancel",
            "Close this list",
            false,
            None,
        ) {
            self.desk.put_report(None);
        }
        ui.label(head, &words, Face::Strong, t::BODY, t::TEXT);
        inner.top(4.0);
        self.fault_limits(ui, id, inner.top(24.0), &report);
        inner.top(6.0);
        if is_old {
            let r = inner.top(ROW);
            ui.say(id.and("old"), Role::Label, old, r, |_| {});
            ui.label(r, old, Face::Plain, t::SMALL, t::WARNING);
        }
        for note in report.notes.iter().take(3 - usize::from(is_old)) {
            let r = inner.top(ROW);
            ui.label(r, note, Face::Plain, t::SMALL, t::TEXT_SOFT);
            ui.tip(id.and(note), r, ui.over(r), note);
        }
        let (chosen, mut went) = (self.chosen_fault(&report), None);
        let tall = report.faults.len() as f32 * ROW;
        ui.scroll(id.and("rows"), inner, tall, |ui, top| {
            for (i, fault) in report.faults.iter().enumerate() {
                let r = rect(inner.x, top + i as f32 * ROW, inner.w - 12.0, ROW);
                let seen = ui.clipped();
                if r.bottom() < seen.y || r.y > seen.bottom() {
                    continue;
                }
                if self.fault_row(ui, id.and(i), r, fault, chosen == Some(i)) {
                    went = Some(i);
                }
            }
        });
        let _ = ui.touch(id, area); // a click beside a row is not for what lies under it
        if let Some(i) = went {
            self.go_to_fault(ui, view, &report, i, parts);
        }
    }

    /// The two limits, and what checks the same objects again.
    fn fault_limits(&mut self, ui: &mut Ui, id: Id, mut line: Rect, report: &Arc<Report>) {
        let check = command("check_shapes").expect("it is one of ours");
        let known = [report.limits.wall, report.limits.sliver];
        let (mut limits, asked) = self.faults.limits.take().unwrap_or((known, true));
        let again = ui.button(id.and("again"), line.cut_right(94.0), "Check Again", false);
        line.cut_right(8.0);
        let mut units = self.units.clone();
        if &*units.length == "m" {
            units.length = "mm".into(); // as the sizes in the list
        }
        let mut is_new = false;
        for ((name, short), limit) in [("wall", "Wall"), ("sliver", "Face")].into_iter().zip(&mut limits) {
            let setting = check.inputs.iter().find(|s| &*s.id == name).expect("it has both");
            ui.label(line.left(34.0), short, Face::Plain, t::SMALL, t::TEXT_SOFT);
            let r = line.left(90.0);
            ui.tip(
                id.and(name),
                r,
                ui.over(r),
                &format!("{}\n{}", setting.name, setting.help),
            );
            if let Some(turn) = turned(
                ui,
                id.and(name),
                r,
                setting,
                Some(&(*limit).into()),
                shown_unit(&units, &setting.unit),
            ) {
                *limit = turn.value.number().unwrap_or(*limit);
                is_new = true;
            }
            line.left(8.0);
        }
        let waits = is_new || !asked;
        // not at each step of a drag
        let asks = again || waits && !ui.held(Button::Left);
        if limits != known {
            self.faults.limits = Some((limits, asks || !waits));
        }
        if asks {
            let objects = &self.now.scene.objects();
            let there = report.shapes.iter().filter(|s| objects.get(&s.object).is_some());
            let there = there.map(|s| Value::Text(s.object.clone())).collect();
            let [wall, sliver] = limits;
            self.desk.run(
                "check_shapes",
                [
                    ("objects", Value::List(there)),
                    ("wall", wall.into()),
                    ("sliver", sliver.into()),
                ],
            );
        }
    }

    fn fault_row(&self, ui: &mut Ui, id: Id, mut r: Rect, fault: &Fault, on: bool) -> bool {
        let names: Vec<&str> = fault.objects.iter().map(|o| &**self.now.scene.label(o)).collect();
        let size = match fault.size {
            Some(size) => small(size, &shown_unit(&self.units, "m")),
            None if fault.many > 1 => format!("{}\u{d7}", fault.many),
            None => String::new(),
        };
        let label = format!("{}, {}, {size}", title(fault.kind), names.join(" and "));
        let (touch, pressed) = ui.turn(id, r, on);
        ui.say(id, Role::ListItem, &label, r, |n| n.set_selected(on));
        if on || touch.hover {
            ui.fill(r, if on { t::AMBER.thin(0.18) } else { t::BUTTON }, 4.0);
        }
        ui.tip(
            id,
            r,
            touch.hover,
            &format!("{}\n{}", title(fault.kind), fault.kind.help()),
        );
        r.left(8.0);
        r.cut_right(8.0);
        let color = if fault.kind == FaultKind::Gap {
            t::TEXT_SOFT
        } else {
            t::WARNING
        };
        ui.label(r.left(98.0), &title(fault.kind), Face::Plain, t::BODY, color);
        let wide = ui.width(&size, Face::Mono, t::SMALL);
        ui.label(r.cut_right(wide), &size, Face::Mono, t::SMALL, t::VALUE);
        r.cut_right(8.0);
        ui.label(r, &names.join(", "), Face::Plain, t::BODY, t::TEXT);
        pressed
    }

    /// Shows one of them from near, with its faces picked, or its objects.
    fn go_to_fault(&mut self, ui: &Ui, view: Rect, report: &Arc<Report>, i: usize, parts: &Parts) {
        let fault = &report.faults[i];
        self.faults.chosen = Some((report.clone(), i));
        if fault.parts.is_empty() {
            let objects = fault.objects.iter().cloned().map(Value::Text).collect();
            self.desk.run("select", [("objects", Value::List(objects))]);
        } else {
            let mut what = PickParts::new(fault.parts.clone().into(), "new", false, report.from.clone());
            what.on.clone_from(&report.on);
            self.desk.pick(what);
        }
        let on = fault
            .objects
            .iter()
            .filter_map(|o| parts.all.get(*parts.places.get(o)? as usize));
        let on: Vec<&Arc<Part>> = on.collect();
        let bounds = self.around_fault(ui, view, report, fault, &on);
        self.frame_box(ui, self.look.at, view, Some(bounds));
    }

    /// What to look at to see a fault: so much of the smallest part it is on that one knows where that is, and from outside of
    /// the material. Where two reach into each other, all of the smaller one: near by there is nothing but the side of one of them.
    fn around_fault(&self, ui: &Ui, view: Rect, report: &Report, fault: &Fault, on: &[&Arc<Part>]) -> (V3, V3) {
        let boxes = || {
            on.iter()
                .filter_map(|part| Some((*part, Parts::bounds(std::iter::once(*part))?)))
        };
        let long = |(low, high): (V3, V3)| minus(high, low).iter().map(|x| x * x).sum::<f64>().sqrt();
        let is_overlap = fault.kind == FaultKind::Overlap;
        let smaller = boxes().map(|(_, b)| b).min_by(|a, b| long(*a).total_cmp(&long(*b)));
        let [low, high] = smaller
            .filter(|_| is_overlap)
            .map_or(fault.bounds, |(low, high)| [low, high]);
        let middle: V3 = std::array::from_fn(|k| 0.5 * (low[k] + high[k]));
        let least = boxes().map(|(_, b)| SHARE * long(b)).fold(f64::INFINITY, f64::min);
        let least = if least.is_finite() { least } else { 0.0 };
        let half: V3 = std::array::from_fn(|k| (0.5 * (high[k] - low[k])).max(least));
        let sized = |by: f64| {
            let side = |sign: f64| std::array::from_fn(|k| middle[k] + sign * by * half[k]);
            (side(-1.0), side(1.0))
        };
        let camera = self.framing(ui, self.look.at, view, sized(1.0));
        if camera.flat {
            return sized(1.0); // that sees all from outside
        }
        let (eye, [_, _, back]) = (camera.eye(), camera.axes());
        let is_in = |part: &Part, (low, high): (V3, V3)| {
            let in_box = (0..3).all(|k| (low[k]..=high[k]).contains(&eye[k]));
            let shape = report.on.iter().find(|(o, _)| *o == part.object); // a mesh has none
            in_box && shape.is_none_or(|(_, s)| s.twin.gauge().probe().value(part.back.point(eye)) <= 0.0)
        };
        if is_overlap && boxes().any(|(part, b)| is_in(part, b)) {
            // the other one is around it: both, as just outside of that its side would be all one sees
            let all = boxes().map(|(_, b)| b).reduce(|(a, b), (c, d)| {
                (
                    std::array::from_fn(|k| a[k].min(c[k])),
                    std::array::from_fn(|k| b[k].max(d[k])),
                )
            });
            return all.unwrap_or(sized(1.0));
        }
        // as far beyond where the box of what is in the way ends
        let out = boxes().filter(|(part, b)| is_in(part, *b)).map(|(_, (low, high))| {
            let end = |k: usize| (if back[k] > 0.0 { high[k] } else { low[k] } - middle[k]) / back[k];
            let ends = (0..3).filter(|k| back[*k].abs() > 1e-9).map(end);
            ends.fold(f64::INFINITY, f64::min)
        });
        let out = out.fold(0.0, f64::max);
        sized(1.0 + out / camera.distance)
    }

    /// Where they are: the one the person went to with its lines, the others as dots.
    pub(crate) fn fault_marks(&self, ui: &mut Ui, i: usize, view: Rect, camera: &Camera) {
        let Some(report) = self.desk.report().filter(|_| self.look.views[i].overlays) else {
            return;
        };
        let hidden = self.drawn_in(i, &Parts::default()).1;
        let there = |f: &Fault| {
            let objects = self.now.scene.objects();
            f.objects
                .iter()
                .all(|o| objects.get(o).is_some() && !hidden.contains(o))
        };
        let chosen = self.chosen_fault(&report);
        for (i, fault) in report.faults.iter().enumerate().filter(|(_, f)| there(f)) {
            let is_on = chosen == Some(i);
            let color = if is_on { t::AMBER } else { t::WARNING };
            if is_on {
                for (wide, color) in [(4.0, t::APP.thin(0.6)), (1.75, color)] {
                    for line in fault.lines.iter() {
                        if let Some([a, b]) = line_on_screen(camera, view, *line) {
                            ui.line(a, b, wide, color);
                        }
                    }
                }
            }
            let Some([x, y]) = on_screen(camera, view, fault.at) else {
                continue;
            };
            let r = if is_on { 4.5 } else { 3.0 };
            for (r, color) in [(r + 1.5, t::APP.thin(0.8)), (r, color)] {
                ui.fill(rect(x - r, y - r, 2.0 * r, 2.0 * r), color, r);
            }
        }
    }
}
