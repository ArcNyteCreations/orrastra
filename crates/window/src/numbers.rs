// SPDX-License-Identifier: GPL-3.0-or-later
//! The numbers of what is picked, for Statistics in the view: points, edges and faces, space, skin and weight. Counted by a job.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::Result;
use orrastra_core::{Job, Nets, State, Urgency};
use orrastra_field::Shape;
use orrastra_nodes::{Data, Engine, Measure, Results, Time, Want, at, places, weight};
use orrastra_scene::{Name, Turn};
use orrastra_ui::{Button, Ui};

use crate::Inside;
use crate::material::in_kilos;
use crate::side::{grouped, shown_unit};
use crate::version_of;

/// With more picked objects than this only how many there are is said.
const MOST: usize = 500;

/// What is picked, and what each of it came to. That is kept while its shape and size stay.
#[derive(Default)]
pub(crate) struct Numbers {
    known: HashMap<Name, (Arc<[Data]>, Turn, One)>,
    all: One,
    kilos: f64,
    about: bool,
    /// So many of them are not worked out, or have no numbers.
    left: usize,
    /// So many have no weight of their own, such as an open surface.
    weightless: usize,
}

#[derive(Clone, Default)]
struct One {
    /// Points, edges, faces, triangles. A solid has none of the last.
    counts: [u64; 4],
    /// Some of a solid is not counted: it has too many parts.
    partly: bool,
    measure: Option<Arc<Measure>>,
    volume: f64,
    area: f64,
}

fn count(data: &Data, turn: &Turn, engine: &Engine, nets: &Nets, job: &Arc<Job>) -> Result<One> {
    let bench = engine.bench(job);
    let mut one = One::default();
    match data {
        Data::Field(shape) => {
            let shape: &Arc<Shape> = shape;
            let known = nets.of(shape, job)?;
            let net = &known.net;
            // a ball has no faces that a person would count, though the shape it is made of has three
            let faces = net.faces.iter().filter(|f| !f.covered).count();
            let edges = net.edges.iter();
            let edges = edges
                .filter(|e| !e.faces.iter().all(|f| net.faces[*f as usize].covered))
                .count();
            one.counts = [net.points.len(), edges, faces, 0].map(|n| n as u64);
            one.partly = net.partly;
        }
        Data::Geometry(geometry) => {
            let geometry = geometry.real(&bench)?;
            bench.needs(geometry.held_needs(4))?;
            let held = geometry.held(&bench)?;
            let sides = held.start.windows(2).zip(&held.closed).filter(|(_, closed)| **closed);
            let sides = sides.map(|(ends, _)| (ends[1] - ends[0]) as u64);
            let (faces, triangles) = sides.fold((0, 0), |(n, all), many| (n + 1, all + many.saturating_sub(2)));
            one.counts = [
                held.place.len() as u64,
                held.edges().ends.len() as u64,
                faces,
                triangles,
            ];
        }
        _ => return Ok(one),
    }
    job.check()?;
    let measure = Arc::new(Measure::of(data, turn, &bench)?);
    (one.area, one.volume) = (
        measure.area(),
        if measure.open.is_some() { 0.0 } else { measure.volume() },
    );
    one.measure = Some(measure);
    Ok(one)
}

impl Numbers {
    fn of(
        old: &Numbers,
        state: &State,
        time: Time,
        results: &Results,
        engine: &Engine,
        nets: &Nets,
        job: &Arc<Job>,
    ) -> Result<Numbers> {
        let scene = &state.scene;
        let (mut new, mut places) = (Numbers::default(), places(scene, time));
        for id in state.picked.iter() {
            job.check()?;
            let Some((id, object)) = scene.objects().full(id) else {
                continue;
            };
            let now = (at(time).object)(scene, id, object, time);
            let Some(node) = now.node().cloned() else { continue }; // a light or an empty
            let outcome = results
                .all
                .get(&Want { node, facts: false })
                .filter(|outcome| !outcome.old);
            let data = outcome.and_then(|outcome| outcome.data.clone());
            let (Some(data), Some(place)) = (data, places.world(id)) else {
                new.left += 1;
                continue;
            };
            let known = old
                .known
                .get(id)
                .filter(|(d, t, _)| Arc::ptr_eq(d, &data) && *t == place.turn);
            let one = match known {
                Some((.., one)) => one.clone(),
                None => match data.first().map(|data| count(data, &place.turn, engine, nets, job)) {
                    Some(Ok(one)) => one,
                    _ => {
                        job.check()?; // stopped is not wrong
                        new.left += 1;
                        continue;
                    }
                },
            };
            for (all, more) in new.all.counts.iter_mut().zip(one.counts) {
                *all += more;
            }
            new.all.partly |= one.partly;
            new.all.volume += one.volume;
            new.all.area += one.area;
            let measure = one.measure.clone();
            match weight(scene, &now, || {
                measure.ok_or_else(|| anyhow::anyhow!("It has no shape"))
            }) {
                Ok(weight) => {
                    new.kilos += weight.kilos;
                    new.about |= weight.about;
                }
                Err(_) => new.weightless += 1,
            }
            new.known.insert(id.clone(), (data, place.turn, one));
        }
        Ok(new)
    }
}

impl Inside {
    /// The numbers of what is picked, a line each, as far as they are known. Has them counted anew after a change, but not while the
    /// mouse makes it.
    pub(crate) fn numbers_say(&mut self, ui: &mut Ui) -> Vec<String> {
        let picked = &self.now.picked;
        if picked.is_empty() || picked.len() > MOST {
            return vec![];
        }
        if !self.look.plays && !ui.held(Button::Left) && !self.is_sculpting(ui) {
            let (time, number) = (self.time(), self.results_number());
            let version = (self.now.version, number, version_of((time.frame.to_bits(), picked)));
            let (engine, nets, state) = (self.desk.engine().clone(), self.desk.nets().clone(), self.now.clone());
            self.numbers
                .keep_up_at(Urgency::Panel, &self.desk, "Statistics", version, move |old, job| {
                    Numbers::of(old, &state, time, &engine.results("view"), &engine, &nets, job)
                });
        }
        let known = self.numbers.get();
        if known.known.is_empty() {
            return vec![];
        }
        let about = if known.all.partly { "more than " } else { "" };
        let mut lines = vec![];
        for (name, many) in ["Points", "Edges", "Faces", "Triangles"].iter().zip(known.all.counts) {
            if many > 0 {
                lines.push(format!("{name} {about}{}", grouped(many)));
            }
        }
        let unit = shown_unit(&self.units, "m");
        let side = unit.back(1.0);
        for (name, much, sign, power) in [
            ("Area", known.all.area, '\u{b2}', 2),
            ("Volume", known.all.volume, '\u{b3}', 3),
        ] {
            if much > 0.0 {
                lines.push(format!(
                    "{name} {} {}{sign}",
                    digits(much / side.powi(power)),
                    unit.shown
                ));
            }
        }
        if known.weightless < known.known.len() {
            let weight = orrastra_nodes::Weight {
                kilos: known.kilos,
                about: known.about,
            };
            lines.push(format!("Weight {}", in_kilos(weight)));
        }
        if known.left > 0 {
            lines.push(format!("Without {} that can't be counted yet", known.left));
        }
        lines
    }
}

/// Three digits that count: a solid is not measured more exactly.
fn digits(x: f64) -> String {
    let more = (2.0 - x.abs().max(1e-12).log10().floor()).clamp(0.0, 12.0) as usize;
    crate::measuring::short(&format!("{x:.more$}")).to_owned()
}
