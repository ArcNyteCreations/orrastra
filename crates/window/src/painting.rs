// SPDX-License-Identifier: GPL-3.0-or-later
//! What a brush for paint does to an object, and what it paints.

use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use orrastra_core::{Brushes, Desk, Job, Kit, chance, painted_by};
use orrastra_field::{Shape, Stands, Twin};
use orrastra_nodes::hang;
use orrastra_paint::{CHANNELS, MASK};
use orrastra_scene::{Map, Name, Setting, Value, kinds, new_id};
use orrastra_strokes::Brush;
use orrastra_view::Part;

use crate::Inside;
use crate::brushing::{Drawn, End, Hand, Lays, Reached};

/// A stroke that goes into a layer of strokes.
struct Paint {
    node: Name,
    id: Name,
    /// The object as it is shown.
    on: Arc<Shape>,
    laid: Option<(Twin, Hand)>,
    /// What the scene has of it.
    told: String,
}

impl Lays for Paint {
    fn go_on(&mut self, drawn: &Drawn, _: &Arc<Job>, desk: &Desk) -> Result<Reached> {
        let (twin, hand) = self
            .laid
            .get_or_insert_with(|| (Twin::new(&self.on), Hand::new(&drawn.begins)));
        if hand.follow(drawn, twin.gauge())? && !hand.stroke.points.is_empty() {
            let text = Value::Map(hand.stroke.write()).write_short();
            if text == self.told {
                return Ok(hand.reached(drawn)); // the hand moved, but not far enough for another dab
            }
            self.told.clone_from(&text);
            let args = [
                ("stroke", text.as_str().into()),
                ("on", hang(twin, &mut Stands::new(&self.on), &hand.stroke)),
                ("id", Value::Text(self.id.clone())),
                ("new", Value::Text(self.node.clone())),
            ];
            drawn.ask(desk, "paint_stroke", args, None);
        }
        Ok(hand.reached(drawn))
    }

    fn end(&self) -> Option<End> {
        let (node, id) = (self.node.clone(), self.id.clone());
        let at = self.laid.as_ref()?.1.stroke.points.last()?.at;
        Some(End { node, id, at })
    }
}

impl Inside {
    /// Whether a stroke now would go on a mask.
    fn paints_mask(&self) -> bool {
        let scene = &self.now.scene;
        let on = self
            .now
            .active
            .as_ref()
            .and_then(|a| painted_by(scene, a, &self.now.nodes));
        on.and_then(|id| scene.nodes().get(&id).cloned())
            .is_some_and(|node| *node.kind == *"mask_painted")
    }

    /// The brush in the hand, or the one that Shift brings, with what it does to what is picked.
    pub(crate) fn brush_now(&self, other: bool) -> Brush {
        let mut brush = self.look.brushes().brush(other);
        if self.look.brushes().kit() == Kit::Paint {
            for_mask(&mut brush, self.paints_mask());
        }
        brush
    }

    /// A stroke that goes into the layer it is for, or into a new one. None while the view shows another shape.
    pub(crate) fn paints(&self, object: &Name, part: &Part, brush: &Brush) -> Result<Option<Box<dyn Lays>>> {
        let scene = &self.now.scene;
        let node = scene.objects().get(object).and_then(|o| o.node());
        let Some(on) = part.shape.shape().filter(|_| node == Some(&part.node)) else {
            return Ok(None);
        };
        let layer = painted_by(scene, object, &self.now.nodes);
        if brush.has("does", "erase") {
            ensure!(
                layer.is_some(),
                "There is no layer of strokes to erase from. Pick one in the list of layers"
            );
        } else {
            let paint = brush.get("paint");
            let some = paint.map().is_some_and(|all| all.iter().next().is_some());
            ensure!(
                some,
                "This brush paints nothing. Turn on a color or something else for it"
            );
        }
        Ok(Some(Box::new(Paint {
            node: layer.unwrap_or_else(|| new_id(chance())),
            id: new_id(chance()),
            on: on.clone(),
            laid: None,
            told: String::new(),
        })))
    }
}

/// What lies on a mask is how much shows, and no color.
fn for_mask(brush: &mut Brush, is_mask: bool) {
    let mut all: Map = brush.get("paint").map().cloned().unwrap_or_default();
    let much = all.take(MASK).unwrap_or(1.0.into());
    if is_mask {
        all = [(MASK.into(), much)].into_iter().collect();
    }
    let _ = brush.set("paint", Value::Map(all));
}

/// The settings of a layer that fills say how each thing is called, and its numbers.
fn of_fill(id: &str) -> Option<&'static Setting> {
    kinds().iter().find(|k| *k.id == *"paint_fill")?.setting(id)
}

/// For each thing that paint can change a switch, and how it will be.
pub(crate) fn paint_settings(brush: &Brush) -> Vec<(Setting, Value)> {
    let paint = brush.get("paint");
    let mut all = vec![];
    if let Some(much) = paint.map().and_then(|all| all.get(MASK)) {
        let like = kinds().iter().find(|k| *k.id == *"mask_painted");
        let like = like.and_then(|k| k.setting("start")).expect("it has one");
        let setting = Setting {
            id: format!("{SHOWS}{MASK}").into(),
            name: "Mask".into(),
            help: "How much of the layer shows where the brush goes: 0 none, 1 all".into(),
            default: 1.0.into(),
            ..like.clone()
        };
        return vec![(setting, much.clone())];
    }
    for (channel, _) in CHANNELS {
        // a layer has an opacity of its own, so that of the surface has another name there
        let name = if channel == "opacity" { "see_through" } else { channel };
        let (Some(switch), Some(setting)) = (of_fill(&format!("set_{channel}")), of_fill(name)) else {
            continue;
        };
        let now = paint.map().and_then(|all| all.get(channel));
        let named = |like: &Setting, before: &str| Setting {
            id: format!("{before}{channel}").into(),
            name: setting.name.clone(),
            ..like.clone()
        };
        all.push((named(switch, SWITCH), now.is_some().into()));
        if let Some(now) = now {
            all.push((named(setting, VALUE), now.clone()));
        }
    }
    all
}

const SWITCH: &str = "paints ";
const SHOWS: &str = "shows ";
/// This one stands right beside its switch.
pub(crate) const VALUE: &str = "paint ";

/// Sets one of [`paint_settings`]. False when it is another setting.
pub(crate) fn set_paint(brushes: &mut Brushes, id: &str, value: &Value) -> Result<bool> {
    let set = id.strip_prefix(VALUE).or(id.strip_prefix(SHOWS));
    let (channel, on) = match (id.strip_prefix(SWITCH), set) {
        (Some(channel), _) => (channel, *value == Value::Bool(true)),
        (_, Some(channel)) => (channel, true),
        _ => return Ok(false),
    };
    let mut all: Map = brushes.brush(false).get("paint").map().cloned().unwrap_or_default();
    if !on {
        all.take(channel);
    } else if set.is_some() {
        all.set(channel, value.clone());
    } else {
        let name = if channel == "opacity" { "see_through" } else { channel };
        let setting = of_fill(name).context("a brush can't paint this")?;
        all.set(channel, setting.default.clone());
    }
    brushes.set("paint", Value::Map(all))?;
    Ok(true)
}
