// SPDX-License-Identifier: GPL-3.0-or-later
//! Add a Section before the hand moves it: the ring round the part under the pointer shows, and a click takes hold of it.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use orrastra_core::{AXES, Camera, sections_of};
use orrastra_field::{Gauge, ring};
use orrastra_scene::{Map, Name, V3, Value, neat, unit};
use orrastra_tools::{Drag, Hold, Input, tool};
use orrastra_ui::{Button, Cursor, Rect, Ui, theme as t};
use orrastra_view::Parts;

use crate::Inside;
use crate::grab::part_of;
use crate::overlays::line_on_screen;
use crate::picking::Spot;
use crate::pulling::square;
use crate::view::pointer;

/// So near to a section, as a part of the whole length, the pointer means that one.
const NEAR: f64 = 0.03;

#[derive(Default)]
pub(crate) struct Sectioning {
    /// The axis that a key chose.
    axis: Option<usize>,
    found: Option<(Asked, Answer)>,
    coming: Option<(Asked, Receiver<Answer>)>,
    /// A click that came before it was known what is there.
    clicked: Option<Box<(Spot, [f32; 2])>>,
}

#[derive(Clone)]
struct Asked {
    spot: Spot,
    axis: Option<usize>,
    version: u64,
}

/// None where no part is. An error says why there is no ring.
type Answer = Option<Result<Found, String>>;

#[derive(Clone)]
struct Found {
    object: Name,
    axis: usize,
    /// In the space of the shape, as all of it.
    at: f64,
    ends: [f64; 2],
    middle: V3,
    line: Arc<[V3]>,
    /// Those that are there already.
    others: Vec<Arc<[V3]>>,
    /// The ring is one of them.
    is_there: bool,
}

impl Sectioning {
    fn ring(&self) -> Option<&Found> {
        self.found.as_ref()?.1.as_ref()?.as_ref().ok()
    }
}

impl Asked {
    fn same(&self, o: &Asked) -> bool {
        self.spot.same(&o.spot) && (self.axis, self.version) == (o.axis, o.version)
    }
}

/// The ring at a height, from a place on the surface near it.
fn ring_at(gauge: &Gauge, axis: usize, on: V3, height: f64) -> Option<Arc<[V3]>> {
    let on = std::array::from_fn(|k| if k == axis { height } else { on[k] });
    ring(gauge, axis, on).map(Arc::from)
}

/// The middle of the box around it, in round numbers: the line is only nearly exact.
fn middle_of(line: &[V3]) -> V3 {
    let ends = |k: usize| {
        let all = line.iter().map(|p| p[k]);
        [
            all.clone().fold(f64::INFINITY, f64::min),
            all.fold(f64::NEG_INFINITY, f64::max),
        ]
    };
    let wide = (0..3).map(|k| ends(k)[1] - ends(k)[0]).fold(0.0, f64::max);
    let round = 10f64.powf((1e-3 * wide).log10().floor());
    std::array::from_fn(|k| {
        let [low, high] = ends(k);
        if low == high {
            low
        } else {
            neat((0.5 * (low + high) / round).round() * round)
        }
    })
}

/// The axes that a ring here can go round, the best first: what the surface runs along, and of these the one the part is longest in.
fn axes_here(gauge: &Gauge, p: V3, has: Option<usize>) -> Vec<usize> {
    let [low, high] = gauge.tight();
    let small = 1e-6 * (0..3).map(|k| high[k] - low[k]).fold(0.0, f64::max);
    let mut probe = gauge.probe();
    let out = unit(std::array::from_fn(|k| {
        let mut by = |by: f64| {
            let mut q = p;
            q[k] += by;
            probe.value(q)
        };
        by(small) - by(-small)
    }));
    let out = out.unwrap_or_default();
    let mut all: Vec<usize> = (0..3).filter(|k| out[*k].abs() < 0.9).collect();
    all.sort_by(|a, b| {
        let worth = |k: usize| {
            if has == Some(k) {
                f64::INFINITY
            } else {
                high[k] - low[k]
            }
        };
        worth(*b).total_cmp(&worth(*a))
    });
    all
}

impl Inside {
    /// Its key again leaves it.
    pub(crate) fn begins_sections(&mut self, ui: &mut Ui) {
        ui.again(0.0);
        self.loops = None;
        self.sections = match self.sections {
            Some(_) => None,
            None => Some(Sectioning::default()),
        };
    }

    /// The keys while it looks: Escape, and round which axis.
    pub(crate) fn section_keys(&mut self, ui: &mut Ui) {
        let Some(now) = &mut self.sections else { return };
        if ui.key("Escape") {
            self.sections = None;
            return ui.again(0.0);
        }
        for (k, key) in ["X", "Y", "Z"].into_iter().enumerate() {
            if ui.key(key) {
                now.axis = (now.axis != Some(k)).then_some(k);
            }
        }
        if let Some(there) = now.ring().filter(|f| f.is_there)
            && ui.key("Delete")
        {
            let args = [("object", Value::Text(there.object.clone())), ("at", there.at.into())];
            self.desk.run("remove_section", args);
        }
    }

    /// Finds the ring under the pointer, and takes hold of it with a click. False when it isn't at it.
    pub(crate) fn looks_for_sections(&mut self, ui: &mut Ui, view: Rect, parts: &Parts) -> bool {
        let Some(mut now) = self.sections.take() else {
            return false;
        };
        if ui.pressed(Button::Right) {
            ui.again(0.0);
            return true;
        }
        if let Some((_, coming)) = &now.coming {
            match coming.try_recv() {
                Ok(answer) => now.found = now.coming.take().map(|(asked, _)| (asked, answer)),
                Err(TryRecvError::Disconnected) => now.coming = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        let mouse = ui.mouse().filter(|m| view.has(*m));
        let here = mouse.map(|m| self.spot(ui, view, m, parts));
        if ui.pressed(Button::Left) {
            now.clicked = here.clone().zip(mouse).map(Box::new);
        }
        let Some(spot) = now.clicked.as_deref().map(|(spot, _)| spot.clone()).or(here) else {
            self.sections = Some(now);
            return true;
        };
        ui.asks.cursor = Cursor::Hand;
        let asked = Asked {
            spot,
            axis: now.axis,
            version: self.now.version,
        };
        let known = now.found.as_ref().filter(|(of, _)| of.same(&asked));
        if let (Some((_, answer)), Some((_, from))) = (known, now.clicked.as_deref()) {
            match answer.clone() {
                Some(Ok(found)) => {
                    self.takes_section(ui, &found, *from, parts);
                    return true;
                }
                Some(Err(why)) => self.desk.tell(&why, true),
                None => self.desk.note("Point at a part. The ring goes round it"),
            }
            now.clicked = None;
        } else if known.is_none() && now.coming.is_none() {
            let (state, of) = (self.now.clone(), asked.clone());
            let coming = self.work_out(move |_| Ok(look(&state, &of)));
            now.coming = Some((asked, coming));
        }
        self.sections = Some(now);
        true
    }

    fn takes_section(&mut self, ui: &mut Ui, found: &Found, from: [f32; 2], parts: &Parts) {
        let (Some(part), Some(tool)) = (part_of(parts, &found.object), tool("add_section")) else {
            return;
        };
        let way = |k: usize| unit(part.place.way(std::array::from_fn(|i| if i == k { 1.0 } else { 0.0 })));
        let axes = way(found.axis).and_then(|z| square(z, way((found.axis + 1) % 3)?));
        let Some(axes) = axes else { return };
        let mut given = Map::default();
        given.set("object", Value::Text(found.object.clone()));
        given.set("axis", AXES[found.axis].into());
        given.set("at", found.at.into());
        given.set("middle", found.middle.into());
        given.set("ends", found.ends.into());
        let hold = Hold {
            given,
            middle: part.place.point(found.middle),
            axes,
            local: true,
            snapping: self.look.handling.snapping,
            ..Hold::default()
        };
        if !self.takes(ui, tool, hold, vec![], Some(from)) {
            return;
        }
        if let Some(mut run) = self.drag.take() {
            run.held = Arc::new([found.object.clone()].into());
            // it was a click, and the hand may have gone on since
            run.pressed = false;
            let camera = self.look.view().camera;
            if let Some(mouse) = ui.mouse() {
                let here = pointer(ui, self.view_area, mouse);
                self.told(&mut run, Input::Pointer(here), &camera);
            }
            self.drag = Some(run);
        }
    }

    /// Draws what a click would take hold of.
    pub(crate) fn section_marks(&self, ui: &mut Ui, view: Rect, camera: &Camera, parts: &Parts) {
        let found = self.sections.as_ref().and_then(Sectioning::ring);
        let Some((found, part)) = found.and_then(|f| Some((f, part_of(parts, &f.object)?))) else {
            return;
        };
        let mut draw = |line: &[V3], wide: f32, color| {
            for ends in line.windows(2) {
                let ends = [ends[0], ends[1]].map(|p| part.place.point(p));
                if let Some([a, b]) = line_on_screen(camera, view, ends) {
                    ui.line(a, b, wide, color);
                }
            }
        };
        for other in &found.others {
            draw(other, 1.5, t::VALUE.thin(0.5));
        }
        draw(&found.line, 4.0, t::APP.thin(0.5));
        draw(&found.line, if found.is_there { 3.0 } else { 2.0 }, t::VALUE);
    }

    /// What the bar below says while it looks.
    pub(crate) fn sections_say(&self) -> Option<[String; 2]> {
        let now = self.sections.as_ref()?;
        let (what, here) = match now.found.as_ref().map(|f| &f.1) {
            Some(Some(Ok(f))) if f.is_there => ("Change a Section", "Click: take hold of it   Delete: take it away"),
            Some(Some(Ok(_))) => ("Add a Section", "Click: take hold of this ring"),
            Some(Some(Err(why))) => ("Add a Section", &**why),
            _ => ("Add a Section", "Point at a part"),
        };
        Some([what.into(), format!("{here}   X Y Z: round that axis   Escape: leave")])
    }
}

fn look(state: &orrastra_core::State, of: &Asked) -> Answer {
    let [from, way] = of.spot.camera.ray(of.spot.at);
    let (far, part) = of.spot.parts.hit_of(from, way, [0.0; 2], |p| of.spot.counts(p))?;
    let shape = part.shape.shape();
    let Some(shape) = shape else {
        return Some(Err(
            "This is a mesh or a curve. A section goes round a shape of solids".into()
        ));
    };
    let p = part.back.point(std::array::from_fn(|k| from[k] + far * way[k]));
    let has = sections_of(state, &part.object);
    of.spot.twins.with(shape, |twin| {
        let gauge = twin.gauge();
        let axes = match of.axis {
            Some(axis) => vec![axis],
            None => axes_here(gauge, p, has.as_ref().map(|has| has.axis)),
        };
        let [low, high] = gauge.tight();
        for axis in axes {
            let long = high[axis] - low[axis];
            let there: Vec<f64> = match &has {
                Some(has) if has.axis == axis => has.all.iter().map(|s| s.section.at).collect(),
                _ => vec![],
            };
            let near = there.iter().copied().filter(|at| (at - p[axis]).abs() < NEAR * long);
            let near = near.min_by(|a, b| (a - p[axis]).abs().total_cmp(&(b - p[axis]).abs()));
            // right at an end the surface turns away from under the ring
            let inside = |at: f64| at.clamp(low[axis] + 1e-4 * long, high[axis] - 1e-4 * long);
            let at = near.unwrap_or(p[axis]);
            let Some(line) = ring_at(gauge, axis, p, inside(at)) else {
                continue;
            };
            let others = there.iter().filter(|other| **other != at);
            return Some(Ok(Found {
                object: part.object.clone(),
                axis,
                at,
                ends: [low[axis], high[axis]],
                middle: middle_of(&line),
                others: others.filter_map(|at| ring_at(gauge, axis, p, inside(*at))).collect(),
                line,
                is_there: near.is_some(),
            }));
        }
        Some(Err("No ring goes round here. X, Y and Z try another axis".into()))
    })
}

/// What it says while the hand has it.
pub(crate) fn section_says(drag: &Drag, typing: bool) -> Option<String> {
    (drag.tool().command.id == "add_section").then(|| match typing {
        true => "Enter: keep   Escape: back   Tab: next   -: minus   Backspace: delete".into(),
        false => "Click, Enter: keep   Escape: back   G: move, and back to the size   R: turn   D: along   X Y: one way   Wheel: how far it reaches   \
                  Digits: exact   Shift: fine"
            .into(),
    })
}
