// SPDX-License-Identifier: GPL-3.0-or-later
//! What brushes may not touch. A mask is painted with the same strokes as the mask of a layer of paint, and stands among the strokes of a
//! sculpt: it protects from those that come after it.

use std::slice;
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use orrastra_field::{Gauge, Probe, Shape, changed, dot};
use orrastra_geometry::Coat;
use orrastra_jobs::Job;
use orrastra_paint::{CHANNELS, Gathered, Ground, Laid, Look, MASK, Near};
use orrastra_scene::{Map, Turn, Value};
use orrastra_strokes::{Brush, Stroke};

use crate::carry::{CARRIES, Ways};
use crate::clay::P3;

/// What a mask stroke does to all of the object, by its brush's `does`.
pub(crate) const INVERTS: &str = "mask_invert";
pub(crate) const CLEARS: &str = "mask_clear";

/// A mask that is less than this, or that much less than whole, is none, or whole: what is masked holds still to the last bit.
const ENDS: f64 = 0.002;

/// Of a sculpt at one moment. A copy costs next to nothing.
#[derive(Clone, Default)]
pub struct Mask {
    strokes: Arc<[Arc<Laid>]>,
    /// What these strokes left free is masked, and what they masked is free.
    inverted: bool,
}

impl PartialEq for Mask {
    fn eq(&self, o: &Mask) -> bool {
        self.inverted == o.inverted && self.has_strokes_by(o, |a, b| Arc::ptr_eq(a, b) || a == b)
    }
}

/// Whether a stroke of a brush works on all of an object at once: it has no points.
pub fn whole(brush: &Brush) -> bool {
    [INVERTS, CLEARS, CARRIES].contains(&brush.get("does").text().unwrap_or_default())
}

/// Whether strokes of a brush change the mask, and not the shape.
pub fn masks(brush: &Brush) -> bool {
    brush.has("does", INVERTS)
        || brush.has("does", CLEARS)
        || brush.get("paint").map().is_some_and(|all| all.get(MASK).is_some())
}

/// The stroke that masks what is free and frees what is masked, all over an object.
pub fn inverts() -> Stroke {
    all_over(INVERTS)
}

/// The stroke that takes the mask off.
pub fn clears() -> Stroke {
    all_over(CLEARS)
}

fn all_over(does: &str) -> Stroke {
    let mut brush = Brush::default();
    brush.set("does", does.into()).expect("any text will do");
    Stroke::new(brush)
}

impl Mask {
    /// Whether nothing is masked anywhere.
    pub fn is_empty(&self) -> bool {
        self.strokes.is_empty() && !self.inverted
    }

    fn has_strokes_by(&self, o: &Mask, same: impl Fn(&Arc<Laid>, &Arc<Laid>) -> bool) -> bool {
        self.strokes.len() == o.strokes.len() && self.strokes.iter().zip(&*o.strokes).all(|(a, b)| same(a, b))
    }

    /// With one more stroke, for which [`masks`] holds or that carries parts away: the mask lies on them.
    pub(crate) fn with(&self, stroke: &Stroke) -> Result<Mask> {
        let does = stroke.brush.get("does");
        match does.text() {
            Some(CLEARS) => return Ok(Mask::default()),
            Some(INVERTS) => {
                return Ok(Mask {
                    inverted: !self.inverted,
                    ..self.clone()
                });
            }
            Some(CARRIES) => return self.carried(stroke),
            _ => {}
        }
        // to free a place is to paint none there, and where all is turned round the strokes are too
        let erases = (does.text() == Some("erase")) != stroke.invert;
        let paint = stroke.brush.get("paint");
        let much = paint.map().and_then(|all| all.get(MASK)?.number()).unwrap_or(1.0);
        let much = if erases { 0.0 } else { much.clamp(0.0, 1.0) };
        let much = if self.inverted { 1.0 - much } else { much };
        let mut stroke = stroke.clone();
        stroke.invert = false;
        stroke.brush.set("does", "".into())?;
        let paint: Map = [(MASK.into(), much.into())].into_iter().collect();
        stroke.brush.set("paint", Value::Map(paint))?;
        let new = Arc::new(Laid::new(&stroke, 1.0)?);
        Ok(Mask {
            strokes: self.strokes.iter().cloned().chain([new]).collect(),
            inverted: self.inverted,
        })
    }

    /// Where what it lies on went. Each dab goes as its middle does.
    fn carried(&self, stroke: &Stroke) -> Result<Mask> {
        let ways = Ways::seen(slice::from_ref(stroke), [1.0; 3], Turn::clone)?;
        let by = |at: P3, out: P3| ways.at(self.near(at, 0.0).free(at, out, 0.0)).there;
        let strokes = self.strokes.iter().map(|laid| laid.led(by).map(Arc::new));
        let strokes: Option<Vec<_>> = strokes.collect();
        Ok(Mask {
            strokes: strokes.context("A part can't be made flat")?.into(),
            inverted: self.inverted,
        })
    }

    /// What there is of it at most so far from a place.
    pub(crate) fn near(&self, at: P3, far: f64) -> Masked<'_> {
        Masked {
            near: Near::of(&self.strokes, channel(), at, far),
            inverted: self.inverted,
        }
    }

    /// The same as a coat on a shape, for whoever draws it. `before`: what the last call gave, of which all that is the same stays.
    pub fn coat(&self, job: &Arc<Job>, on: &Arc<Shape>, before: Option<&Coated>) -> Result<Coated> {
        let same = before.filter(|b| Arc::ptr_eq(&b.on, on));
        if let Some(known) = same.filter(|k| k.mask.has_strokes_by(self, Arc::ptr_eq)) {
            return Ok(Coated {
                mask: self.clone(),
                ..known.clone()
            });
        }
        let skin = match same {
            Some(known) => known.skin.clone(),
            None => {
                let gauge = Gauge::new(on);
                ensure!(
                    !gauge.is_endless(),
                    "A mask can't lie on a shape without an end. Cut it to a size first"
                );
                Arc::new(Skin(gauge))
            }
        };
        let strokes = &self.strokes;
        let is_next = |to: &Gathered| {
            let is = |(a, b): (&Arc<Laid>, &Arc<Laid>)| Arc::ptr_eq(a, b);
            to.strokes().len() + 1 == strokes.len() && to.strokes().iter().zip(&**strokes).all(is)
        };
        let begun = same.and_then(|known| Some((known, known.begun.as_ref()?)));
        let (gathered, begun) = match (same, begun, before) {
            // a stroke that is being drawn is laid on what was there before it
            (_, Some((last, begun)), _) if is_next(begun) => {
                let now = begun.grown(job, &skin, strokes, &last.gathered)?;
                (now, Some(begun.clone()))
            }
            (Some(known), ..) => {
                let now = known.gathered.with(job, &skin, strokes, None)?;
                (now, Some(known.gathered.clone()).filter(is_next))
            }
            (.., Some(old)) => (old.gathered.with(job, &skin, strokes, changed(&old.on, on))?, None),
            _ => (Gathered::new(job, &skin, strokes)?, None),
        };
        Ok(Coated {
            coat: Arc::new(gathered.coat()),
            mask: self.clone(),
            on: on.clone(),
            skin,
            gathered,
            begun,
        })
    }
}

fn channel() -> usize {
    let all = CHANNELS.iter().position(|(name, _)| *name == MASK);
    all.expect("it is one of them")
}

/// A mask near one place.
pub(crate) struct Masked<'a> {
    near: Near<'a>,
    inverted: bool,
}

impl Masked<'_> {
    /// How much brushes may do here, where that is the same everywhere.
    pub fn same(&self) -> Option<f64> {
        self.near.is_empty().then_some(if self.inverted { 0.0 } else { 1.0 })
    }

    /// Whether it lies only on what faces a brush.
    pub fn asks_out(&self) -> bool {
        self.near.asks_out()
    }

    /// The radius of the smallest dab near here, in the shape's own space.
    pub fn thin(&self) -> f64 {
        self.near.thin()
    }

    /// How much they may do at a place of the surface that faces this way, and as far around it as `cell`: a brush only knows corners that lie
    /// so far apart, and what is masked between them would go along.
    pub fn free(&self, at: P3, out: P3, cell: f64) -> f64 {
        let wider = if self.inverted { -cell } else { cell };
        let masked = ((self.near.at(at, out, wider) - ENDS) / (1.0 - 2.0 * ENDS)).clamp(0.0, 1.0);
        if self.inverted { masked } else { 1.0 - masked }
    }
}

/// A mask as it lies on a shape.
#[derive(Clone)]
pub struct Coated {
    /// It has only the channel [`Coated::channel`].
    pub coat: Arc<Coat>,
    pub mask: Mask,
    on: Arc<Shape>,
    skin: Arc<Skin>,
    gathered: Gathered,
    /// Without its last stroke.
    begun: Option<Gathered>,
}

impl Coated {
    pub fn channel() -> u32 {
        channel() as u32
    }

    /// Masked is what the coat leaves free.
    pub fn is_inverted(&self) -> bool {
        self.mask.inverted
    }
}

struct Skin(Gauge);

impl Ground for Skin {
    fn bounds(&self) -> [P3; 2] {
        self.0.whole()
    }

    fn look(&self) -> Box<dyn Look + '_> {
        let [low, high] = self.0.size();
        let long = (0..3).map(|k| high[k] - low[k]).fold(1e-3, f64::max);
        Box::new(At(self.0.probe(), 1e-6 * long))
    }
}

struct At<'a>(Probe<'a>, f64);

impl Look for At<'_> {
    fn is_near(&mut self, at: P3, far: f64) -> bool {
        let [low, high] = self.0.look(at, far);
        low <= 0.0 && high >= 0.0
    }

    fn out(&mut self, at: P3) -> P3 {
        self.0.normal(at, self.1)
    }
}

/// The nearest place of the surface to one where the distance is `value` and grows like `slope`, and which way it faces there.
pub(crate) fn nearest(p: P3, value: f64, slope: P3) -> [P3; 2] {
    let steep = dot(slope, slope);
    if steep < 0.01 {
        return [p, [0.0, 0.0, 1.0]];
    }
    [std::array::from_fn(|k| p[k] - value * slope[k] / steep), slope]
}
