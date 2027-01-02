// SPDX-License-Identifier: GPL-3.0-or-later
//! Lamps placed by a click: what the click asks for, and what then stands between the lamp and the clicked place.

use std::sync::mpsc::{Receiver, TryRecvError};

use orrastra_core::{Args, Ask};
use orrastra_nodes::light::light_of;
use orrastra_nodes::places;
use orrastra_scene::{Name, V3, Value, dot, minus, neat, unit};
use orrastra_tools::Landing;
use orrastra_ui::Ui;

use crate::Inside;
use crate::picking::Spot;
use crate::snapping::By;

/// A light that was just placed: whether something stands in its way is still to be told.
pub(crate) struct Placed {
    spot: Spot,
    at: V3,
    out: V3,
    found: Option<Receiver<Option<Name>>>,
}

impl Inside {
    /// Asks for the picked lights to do `by` at what was clicked.
    pub(crate) fn aim_light(&mut self, drag: u64, by: By, times: f64, landing: Option<Landing>, spot: &Spot) {
        let Some((at, out)) = landing.and_then(|l| Some((l.at, l.out?))) else {
            return self.desk.note("Click a surface: the light goes by what is there");
        };
        let [_, along] = spot.camera.ray(spot.at);
        let toward = unit(along).unwrap_or_default().map(|x| -x);
        let mut args = Args::default();
        args.0.set("at", at.map(neat).into());
        args.0.set("out", out.into());
        args.0.set("toward", toward.into());
        args.0.set("by", Value::Text(by.word().into()));
        args.0.set("times", times.into());
        if let (By::Shadow, Some(caster)) = (by, self.snaps.caster) {
            args.0.set("caster", caster.map(neat).into());
        }
        self.desk.ask(Ask {
            id: "aim_light".into(),
            args,
            drag: Some(drag),
        });
        // what throws a shadow stands in the way on purpose
        self.snaps.lit = (by != By::Shadow).then(|| Placed {
            spot: spot.clone(),
            at,
            out,
            found: None,
        });
    }

    /// Says what stands between the placed light and the place, once the light is where it goes.
    pub(crate) fn tell_what_blocks(&mut self, ui: &mut Ui) {
        if self.snaps.placing_something() {
            return;
        }
        let Some(mut placed) = self.snaps.lit.take() else {
            return;
        };
        match &placed.found {
            Some(found) => match found.try_recv() {
                Ok(Some(object)) => {
                    let label = self.now.scene.label(&object);
                    self.desk.note(&format!(
                        "{label} is between the light and that place. Place it again and turn the wheel toward you to bring the \
                         light nearer"
                    ));
                    return;
                }
                Ok(None) | Err(TryRecvError::Disconnected) => return,
                Err(TryRecvError::Empty) => {}
            },
            None if !self.desk.behind() => {
                let time = self.time();
                let mut frames = places(&self.now.scene, time);
                let scene = &self.now.scene;
                let lamps: Vec<V3> = self
                    .now
                    .picked
                    .iter()
                    .filter(|id| scene.objects().get(id).is_some_and(|o| light_of(scene, o).is_some()))
                    .filter_map(|id| Some(frames.frame(id)?.at))
                    .collect();
                let (spot, at, out) = (placed.spot.clone(), placed.at, placed.out);
                placed.found = Some(self.work_out(move |_| Ok(blocks(&spot, at, out, &lamps))));
            }
            None => {}
        }
        ui.again(0.02);
        self.snaps.lit = Some(placed);
    }
}

/// The first object that lies between a place and one of the lamps.
fn blocks(spot: &Spot, at: V3, out: V3, lamps: &[V3]) -> Option<Name> {
    lamps.iter().find_map(|&lamp| {
        let far = dot(minus(lamp, at), minus(lamp, at)).sqrt();
        // from just above the surface, which would else be in its own way
        let off = far * 1e-4;
        let from: V3 = std::array::from_fn(|k| at[k] + out[k] * off);
        let way = unit(minus(lamp, from))?;
        let (hit, part) = spot.parts.hit_of(from, way, [0.0; 2], |p| !spot.is_hidden(&p.object))?;
        (hit < far - off).then(|| part.object.clone())
    })
}
