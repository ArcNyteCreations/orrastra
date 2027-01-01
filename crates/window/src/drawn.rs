// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings that are drawn by hand: ramps of colors and curves. They are kept as text, and `nodes` knows how it reads.

use orrastra_nodes::{Curve, CurvePoint, Handle, Ramp, RampStop};
use orrastra_scene::{DrawnAs, Kind, Setting, Value};
use orrastra_ui::{Button, CurvePoint as Point, Drawing, Drawn, Id, Rect, Rgb, Ui};

use crate::Inside;
use crate::side::Of;

const HANDLES: [(Handle, &str); 3] = [
    (Handle::Smooth, "Auto"),
    (Handle::Flat, "Auto Clamped"),
    (Handle::Corner, "Vector"),
];

/// Curves to begin with, as Blender's menu has them.
const READY: [(&str, &str); 5] = [
    ("Line", "0,0 1,1"),
    ("Smooth", "0,0 0.25,0.1 0.75,0.9 1,1"),
    ("Sharp", "0,0 0.25,0.0625 0.5,0.25 0.75,0.5625 1,1"),
    ("Root", "0,0 0.25,0.5 0.5,0.7071 0.75,0.866 1,1"),
    ("Falling", "0,1 1,0"),
];

/// How a ramp looked at even places, kept with what it was made of: it is the same in most pictures.
#[derive(Default)]
pub(crate) struct ShownRamp {
    of: (String, String),
    colors: Vec<Rgb>,
}

fn text_of<'a>(of: Of<'a>, s: &'a Setting) -> &'a str {
    let own = match of {
        Of::Node(_, node, _) => node.setting(&s.id).and_then(Value::text),
        _ => None,
    };
    own.or(s.default.text()).unwrap_or_default()
}

/// Whether it has a field to draw in. What can't be read is shown as the text it is.
pub(crate) fn is_drawn(of: Of, s: &Setting) -> bool {
    match s.kind {
        Kind::Drawn(DrawnAs::Ramp) => Ramp::read(text_of(of, s)).is_ok(),
        Kind::Drawn(DrawnAs::Curve) => Curve::read(text_of(of, s)).is_ok(),
        _ => false,
    }
}

/// What the field needs under its title.
pub(crate) fn tall_drawn(s: &Setting) -> f32 {
    match s.kind {
        Kind::Drawn(DrawnAs::Ramp) => 70.0,
        _ => 184.0,
    }
}

fn points(curve: &Curve) -> Vec<Point> {
    let way = |handle| HANDLES.iter().position(|(h, _)| *h == handle).unwrap_or_default();
    curve.0.iter().map(|p| (p.at, way(p.handle))).collect()
}

impl Inside {
    #[allow(clippy::too_many_arguments)] // it is one of the fields of a setting
    pub(crate) fn drawn_field(
        &mut self,
        ui: &mut Ui,
        id: Id,
        [head, body]: [Rect; 2],
        of: Of,
        s: &Setting,
        what: DrawnAs,
        now: &Value,
        off: Option<&str>,
    ) {
        if ui.over(head) && !ui.is_typing() && !ui.something_open() || ui.focus == Some(id) && !ui.held(Button::Left) {
            if ui.key("Backspace") && off.is_none() {
                self.set(of, &[of.path(&s.id)], Value::Null, "default", None, !ui.input.alt);
            }
            if ui.key("Ctrl+C") {
                ui.asks.copy = now.text().map(str::to_owned);
            }
            if ui.key("Ctrl+V") && off.is_none() {
                ui.paste_into(id);
            }
        }
        if let Some(text) = ui.pasted_text(id) {
            let wrong = match what {
                DrawnAs::Ramp => Ramp::read(&text).err(),
                DrawnAs::Curve => Curve::read(&text).err(),
            };
            match wrong {
                Some(why) => ui.remark(id, &format!("What was copied is something else: {why}")),
                None => self.paste(ui, id, of, s, &text),
            }
        }
        let text = now.text().unwrap_or_default();
        // as text again, and which gesture it is; or a gesture that is taken back
        let done = match what {
            DrawnAs::Ramp => {
                let Ok(ramp) = Ramp::read(text) else { return };
                let how = match of {
                    Of::Node(_, node, _) => node.setting("how").and_then(Value::text).unwrap_or("linear"),
                    _ => "linear",
                };
                if self.shown_ramp.of != (text.to_owned(), how.to_owned()) {
                    self.shown_ramp = ShownRamp {
                        of: (text.into(), how.into()),
                        colors: ramp.shown(how, 129),
                    };
                }
                let all: Vec<_> = ramp.0.iter().map(|s| (s.at, s.color)).collect();
                let field = Drawing {
                    label: &s.name,
                    all: &all,
                    most: Ramp::MOST,
                    off,
                };
                match ui.ramp(id, head, body, &field, &self.shown_ramp.colors) {
                    Some(Drawn::To(all, drag)) => {
                        let stops = all.into_iter().map(|(at, color)| RampStop { at, color });
                        Ok((Ramp(stops.collect()).to_string(), drag))
                    }
                    Some(Drawn::Back(drag)) => Err(drag),
                    None => return,
                }
            }
            DrawnAs::Curve => {
                let Ok(curve) = Curve::read(text) else { return };
                let all = points(&curve);
                let field = Drawing {
                    label: &s.name,
                    all: &all,
                    most: Curve::MOST,
                    off,
                };
                let ready = READY.map(|(name, text)| (name, Curve::read(text).map(|c| points(&c)).unwrap_or_default()));
                let ready: Vec<(&str, &[Point])> = ready.iter().map(|(name, all)| (*name, &all[..])).collect();
                match ui.curve(id, head, body, &field, &curve.heights(), &HANDLES.map(|h| h.1), &ready) {
                    Some(Drawn::To(all, drag)) => {
                        let point = |(at, way): Point| CurvePoint {
                            at,
                            handle: HANDLES[way].0,
                        };
                        Ok((Curve(all.into_iter().map(point).collect()).to_string(), drag))
                    }
                    Some(Drawn::Back(drag)) => Err(drag),
                    None => return,
                }
            }
        };
        match done {
            Ok((text, drag)) => self.set(of, &[of.path(&s.id)], text.as_str().into(), "set", drag, !ui.input.alt),
            Err(drag) => self.desk.take_back(drag),
        }
    }
}
