// SPDX-License-Identifier: GPL-3.0-or-later
//! Loop Cut before the hand slides: the loops across the edge near the pointer show, and a click takes them.

use std::sync::mpsc::{Receiver, TryRecvError};

use orrastra_core::{Args, Camera, LoopLines, MOST_CUTS, SHAPE, command, loop_lines};
use orrastra_field::Kinds;
use orrastra_scene::{Map, Value, unit};
use orrastra_tools::{Drag, Hold, Input, tool};
use orrastra_ui::{Button, Cursor, Rect, Ui, theme as t};
use orrastra_view::Parts;

use crate::Inside;
use crate::grab::{Found, part_of};
use crate::overlays::line_on_screen;
use crate::picking::Spot;
use crate::pulling::square;

/// The edge needn't be met: the nearest one counts, from so many points around the pointer.
const REACH: f64 = 60.0;
/// So many edges are tried at most, where no loop goes through the nearest.
const TRIED: usize = 6;
const EDGES: Kinds = Kinds {
    points: false,
    edges: true,
    faces: false,
};

pub(crate) struct Looping {
    cuts: usize,
    /// What the wheel turned since its last whole notch.
    wheeled: f64,
    /// The last thing was a digit: another one goes on with the same number.
    typed: bool,
    found: Option<(Asked, Answer)>,
    coming: Option<(Asked, Receiver<Answer>)>,
    /// A click that came before it was known what is there.
    clicked: Option<Box<Spot>>,
}

#[derive(Clone)]
struct Asked {
    spot: Spot,
    cuts: usize,
    version: u64,
}

/// None where no edge is near. An error says why no loop goes there.
type Answer = Option<Result<(Found, LoopLines), String>>;

impl Asked {
    fn same(&self, o: &Asked) -> bool {
        self.spot.same(&o.spot) && (self.cuts, self.version) == (o.cuts, o.version)
    }
}

impl Looping {
    /// Each notch is a loop more or less.
    pub fn wheel(&mut self, by: f64) {
        self.wheeled += by;
        let whole = self.wheeled.trunc();
        self.wheeled -= whole;
        self.typed = false;
        self.cuts = (self.cuts as f64 + whole).clamp(1.0, MOST_CUTS) as usize;
    }

    fn lines(&self) -> Option<&(Found, LoopLines)> {
        self.found.as_ref()?.1.as_ref()?.as_ref().ok()
    }
}

fn args_of(found: &Found, cuts: usize) -> Map {
    let parts = found.grip.iter().map(|grip| grip.anchor.write());
    let mut args = Map::default();
    args.set("parts", Value::List(parts.collect()));
    args.set("cuts", (cuts as i64).into());
    args
}

impl Inside {
    /// Its key again leaves it.
    pub(crate) fn begins_loops(&mut self, ui: &mut Ui) {
        ui.again(0.0);
        if self.loops.take().is_some() {
            return;
        }
        self.sections = None;
        // its edges can be taken hold of afterwards
        self.look.tool = Some(SHAPE);
        self.loops = Some(Looping {
            cuts: 1,
            wheeled: 0.0,
            typed: false,
            found: None,
            coming: None,
            clicked: None,
        });
    }

    /// The keys while it looks: Escape, and how many loops.
    pub(crate) fn loop_keys(&mut self, ui: &mut Ui) {
        if self.look.tool != Some(SHAPE) {
            self.loops = None;
        }
        let Some(loops) = &mut self.loops else { return };
        if ui.key("Escape") {
            self.loops = None;
            return ui.again(0.0);
        }
        for digit in 0..10 {
            if !ui.key(&digit.to_string()) && !ui.key(&format!("Num {digit}")) {
                continue;
            }
            let before = if loops.typed { loops.cuts * 10 } else { 0 };
            loops.cuts = (before + digit).clamp(1, MOST_CUTS as usize);
            loops.typed = digit > 0 || before > 0;
        }
        for (key, by) in [("Up", 1.0), ("Down", -1.0), ("PageUp", 1.0), ("PageDown", -1.0)] {
            if ui.key(key) {
                loops.wheel(by);
            }
        }
    }

    /// Finds the loops under the pointer, and begins to slide them with a click. False when it isn't at it.
    pub(crate) fn looks_for_loops(&mut self, ui: &mut Ui, view: Rect, parts: &Parts) -> bool {
        let Some(mut loops) = self.loops.take() else {
            return false;
        };
        if ui.pressed(Button::Right) {
            ui.again(0.0);
            return true;
        }
        if let Some((_, coming)) = &loops.coming {
            match coming.try_recv() {
                Ok(answer) => loops.found = loops.coming.take().map(|(asked, _)| (asked, answer)),
                Err(TryRecvError::Disconnected) => loops.coming = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        let mouse = ui.mouse().filter(|m| view.has(*m));
        let here = mouse.map(|m| self.spot(ui, view, m, parts).of_all(EDGES));
        if ui.pressed(Button::Left) {
            loops.clicked = here.clone().map(Box::new);
        }
        let Some(spot) = loops.clicked.as_deref().cloned().or(here) else {
            self.loops = Some(loops);
            return true;
        };
        ui.asks.cursor = Cursor::Hand;
        let asked = Asked {
            spot,
            cuts: loops.cuts,
            version: self.now.version,
        };
        let known = loops.found.as_ref().filter(|(of, _)| of.same(&asked));
        if let (Some((_, answer)), Some(_)) = (known, &loops.clicked) {
            match answer.clone() {
                Some(Ok((found, lines))) => {
                    self.slides(ui, &found, &lines, loops.cuts, parts);
                    return true;
                }
                Some(Err(why)) => self.desk.tell(&why, true),
                None => self.desk.note("Point at an edge. The loops go across it"),
            }
            loops.clicked = None;
        } else if known.is_none() && loops.coming.is_none() {
            let (state, of) = (self.now.clone(), asked.clone());
            let coming = self.work_out(move |_| {
                let near = of.spot.handles_within(EDGES, REACH);
                let mut all = near.into_iter().take(TRIED).map(|found| {
                    let args = Args(args_of(&found, of.cuts));
                    let args = command("loop_cut").expect("it is in the list").fill(&args)?;
                    let mut lines = loop_lines(&state, &args)?;
                    if let Some(shape) = part_of(&of.spot.parts, &found.object).and_then(|part| part.shape.shape()) {
                        let on = shape.on_surface(lines.lines.iter().map(|ends| (*ends, ())).collect());
                        // an offset or a twist can have moved all of it: they show where they are cut then
                        if !on.is_empty() {
                            lines.lines = on.into_iter().map(|(ends, ())| ends).collect();
                        }
                    }
                    anyhow::Ok((found, lines))
                });
                let first = all.next();
                let other = match &first {
                    Some(Err(_)) => all.find(Result::is_ok),
                    _ => None,
                };
                Ok(other.or(first).map(|found| found.map_err(|why| format!("{why:#}"))))
            });
            loops.coming = Some((asked, coming));
        }
        self.loops = Some(loops);
        true
    }

    /// The loops are there, and go along the edge with the hand.
    fn slides(&mut self, ui: &mut Ui, found: &Found, lines: &LoopLines, cuts: usize, parts: &Parts) {
        let (Some(grip), Some(part)) = (&found.grip, part_of(parts, &found.object)) else {
            return;
        };
        let [a, b] = lines.edge.map(|p| part.place.point(p));
        let along = unit(std::array::from_fn(|i| b[i] - a[i]));
        let axes = along.and_then(|along| {
            let least = (0..3).min_by(|i, k| along[*i].abs().total_cmp(&along[*k].abs()))?;
            let beside = std::array::from_fn(|i| if i == least { 1.0 } else { 0.0 });
            // the third way is square to the edge
            let z: [f64; 3] = std::array::from_fn(|i| {
                let (j, k) = ((i + 1) % 3, (i + 2) % 3);
                let beside: [f64; 3] = beside;
                along[j] * beside[k] - along[k] * beside[j]
            });
            square(unit(z)?, along)
        });
        let (Some(axes), Some(tool)) = (axes, tool("loop_cut")) else {
            return;
        };
        let hold = Hold {
            given: args_of(found, cuts),
            middle: std::array::from_fn(|i| 0.5 * (a[i] + b[i])),
            axes,
            local: true,
            snapping: self.look.handling.snapping,
            ..Hold::default()
        };
        if !self.takes(ui, tool, hold, grip.anchor.object.iter().cloned().collect(), None) {
            return;
        }
        // they are cut before the hand moves
        if let Some(mut run) = self.drag.take() {
            let camera = self.look.view().camera;
            self.told(&mut run, Input::Typed(0, None), &camera);
            self.drag = Some(run);
        }
    }

    /// Draws what a click would cut.
    pub(crate) fn loop_marks(&self, ui: &mut Ui, view: Rect, camera: &Camera, parts: &Parts) {
        let Some((found, loops)) = self.loops.as_ref().and_then(Looping::lines) else {
            return;
        };
        let Some(part) = part_of(parts, &found.object) else {
            return;
        };
        for (wide, color) in [(4.0, t::APP.thin(0.5)), (2.0, t::VALUE)] {
            for ends in &loops.lines {
                if let Some([a, b]) = line_on_screen(camera, view, ends.map(|p| part.place.point(p))) {
                    ui.line(a, b, wide, color);
                }
            }
        }
    }

    /// What the bar below says while it looks.
    pub(crate) fn loops_say(&self) -> Option<[String; 2]> {
        let loops = self.loops.as_ref()?;
        let cuts = match loops.cuts {
            1 => "1 loop".to_owned(),
            many => format!("{many} loops"),
        };
        let here = match loops.found.as_ref().map(|f| &f.1) {
            Some(Some(Ok(_))) => "Click: cut here, then slide",
            Some(Some(Err(why))) => why,
            _ => "Point at an edge",
        };
        Some([
            format!("Loop Cut   {cuts}"),
            format!("{here}   Wheel, digits: how many   Escape: leave"),
        ])
    }
}

/// What it says while they slide.
pub(crate) fn loop_says(drag: &Drag, typing: bool) -> Option<String> {
    (drag.tool().command.id == "loop_cut").then(|| {
        if typing {
            return "Enter: keep   Escape: back   Tab: how many   -: the other way   Backspace: delete".into();
        }
        let flip = match drag.setting_now("even") == Some(true.into()) {
            true => "E: by share again   F: by the other end",
            false => "E: even",
        };
        format!(
            "Click, Enter: keep   Right-click: in the middle   Escape: back   Wheel: how many   {flip}   Digits: exact   Shift: fine"
        )
    })
}
